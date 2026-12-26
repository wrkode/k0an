//! Clients for the management clusters in the kubeconfig and, through them, for
//! the workload clusters they manage.
//!
//! Identity is whatever the kubeconfig (or in-cluster ServiceAccount) gives k0an;
//! nothing here escalates. A workload cluster is reached with the
//! `<cluster>-kubeconfig` Secret Cluster API writes next to it, which needs the
//! opt-in `k0an-child-access` role; the kubeconfig is used in memory only and
//! never returned. A kubeconfig context named exactly `<namespace>/<name>` wins
//! over the Secret: on Mirantis Agent Platform each cluster is reached through
//! its own relay, so the entrypoint writes one such context per workload cluster.

use std::collections::HashMap;
use std::sync::Arc;

use anyhow::{Context, Result, anyhow, bail};
use kube::api::{Api, DynamicObject};
use kube::config::{KubeConfigOptions, Kubeconfig};
use kube::discovery::{ApiCapabilities, ApiResource, Discovery, Scope};
use kube::{Client, Config};
use tokio::sync::Mutex;

/// Kinds a tool may never read, whatever the caller asks.
const FORBIDDEN: &[&str] = &[
    "secrets",
    "tokenreviews",
    "tokenrequests",
    "serviceaccounts/token",
];

/// Short names people and models use, mapped to plural resource names.
const ALIASES: &[(&str, &str)] = &[
    ("cd", "clusterdeployments"),
    ("cld", "clusterdeployments"),
    ("clusterdeployment", "clusterdeployments"),
    ("ct", "clustertemplates"),
    ("st", "servicetemplates"),
    ("mcs", "multiclusterservices"),
    ("cred", "credentials"),
    ("mgmt", "managements"),
    ("cs", "clustersummaries"),
    ("cp", "clusterprofiles"),
    ("md", "machinedeployments"),
    ("ms", "machinesets"),
    ("ma", "machines"),
    ("mhc", "machinehealthchecks"),
    ("kcp", "k0scontrolplanes"),
    ("hr", "helmreleases"),
    ("po", "pods"),
    ("no", "nodes"),
    ("ns", "namespaces"),
    ("ev", "events"),
    ("deploy", "deployments"),
    ("sts", "statefulsets"),
    ("ds", "daemonsets"),
    ("svc", "services"),
    ("cm", "configmaps"),
    ("pvc", "persistentvolumeclaims"),
    ("pv", "persistentvolumes"),
    ("cert", "certificates"),
    ("crd", "customresourcedefinitions"),
];

#[derive(Clone)]
pub struct Target {
    pub client: Client,
    pub label: String,
    discovery: Arc<Discovery>,
}

pub struct Clusters {
    kubeconfig: Option<Kubeconfig>,
    cache: Mutex<HashMap<String, Target>>,
}

impl Clusters {
    pub fn new() -> Self {
        let kubeconfig = Kubeconfig::read().ok();
        Self {
            kubeconfig,
            cache: Mutex::new(HashMap::new()),
        }
    }

    /// Management cluster context names in the kubeconfig; empty when running
    /// in-cluster. Contexts named `<namespace>/<name>` are workload clusters and
    /// are left out (see `workload_contexts`).
    pub fn contexts(&self) -> (Vec<String>, Option<String>) {
        match &self.kubeconfig {
            Some(kc) => (
                kc.contexts
                    .iter()
                    .map(|c| c.name.clone())
                    .filter(|n| !is_workload_context(n))
                    .collect(),
                self.default_context(),
            ),
            None => (vec![], None),
        }
    }

    /// The management cluster used when a tool names none: the kubeconfig's
    /// current context, unless that is a workload cluster (Mirantis Agent
    /// Platform may pick any registered cluster as current), then the first
    /// management context.
    fn default_context(&self) -> Option<String> {
        let kc = self.kubeconfig.as_ref()?;
        match &kc.current_context {
            Some(c) if !is_workload_context(c) => Some(c.clone()),
            other => kc
                .contexts
                .iter()
                .map(|c| c.name.clone())
                .find(|n| !is_workload_context(n))
                .or_else(|| other.clone()),
        }
    }

    /// Workload clusters with a context of their own, as `<namespace>/<name>`.
    pub fn workload_contexts(&self) -> Vec<String> {
        self.kubeconfig
            .as_ref()
            .map(|kc| {
                kc.contexts
                    .iter()
                    .map(|c| c.name.clone())
                    .filter(|n| is_workload_context(n))
                    .collect()
            })
            .unwrap_or_default()
    }

    /// The management cluster for `context` (default: current context, or
    /// in-cluster), or a workload cluster `<namespace>/<name>` reached through it.
    pub async fn target(&self, context: Option<&str>, cluster: Option<&str>) -> Result<Target> {
        let default = if context.is_none() {
            self.default_context()
        } else {
            None
        };
        let context = context.or(default.as_deref());
        let key = format!("{}|{}", context.unwrap_or(""), cluster.unwrap_or(""));
        if let Some(t) = self.cache.lock().await.get(&key) {
            return Ok(t.clone());
        }
        let mgmt_config = match (context, &self.kubeconfig) {
            (Some(ctx), Some(kc)) => Config::from_custom_kubeconfig(
                kc.clone(),
                &KubeConfigOptions {
                    context: Some(ctx.to_string()),
                    ..Default::default()
                },
            )
            .await
            .with_context(|| format!("kubeconfig context {ctx:?}"))?,
            (Some(ctx), None) => bail!(
                "no kubeconfig, so there is no context {ctx:?}; omit context to use the in-cluster identity"
            ),
            (None, _) => Config::infer()
                .await
                .context("no kubeconfig and not running in a cluster")?,
        };
        let mgmt_label = context
            .map(str::to_string)
            .unwrap_or_else(|| "in-cluster".into());

        let own_context = cluster.filter(|c| {
            self.kubeconfig
                .as_ref()
                .is_some_and(|kc| kc.contexts.iter().any(|x| x.name == *c))
        });
        let (client, label) = match (cluster, own_context) {
            (None, _) => (Client::try_from(mgmt_config)?, mgmt_label),
            (Some(c), Some(_)) => {
                let kc = self.kubeconfig.clone().expect("checked above");
                let config = Config::from_custom_kubeconfig(
                    kc,
                    &KubeConfigOptions {
                        context: Some(c.to_string()),
                        ..Default::default()
                    },
                )
                .await
                .with_context(|| format!("kubeconfig context {c:?}"))?;
                (Client::try_from(config)?, c.to_string())
            }
            (Some(c), None) => {
                let (ns, name) = c.split_once('/').ok_or_else(|| {
                    anyhow!(
                        "cluster must be <namespace>/<name> of the ClusterDeployment, got {c:?}"
                    )
                })?;
                let mgmt = Client::try_from(mgmt_config)?;
                let config = workload_config(&mgmt, ns, name).await?;
                (
                    Client::try_from(config)?,
                    format!("{mgmt_label} → {ns}/{name}"),
                )
            }
        };
        let discovery = Discovery::new(client.clone())
            .run_aggregated()
            .await
            .map_err(|e| anyhow!("API discovery failed on {label}: {e}"))?;
        let t = Target {
            client,
            label,
            discovery: Arc::new(discovery),
        };
        self.cache.lock().await.insert(key, t.clone());
        Ok(t)
    }
}

/// A context named `<namespace>/<name>` stands for that workload cluster.
fn is_workload_context(name: &str) -> bool {
    matches!(name.split_once('/'), Some((ns, n)) if !ns.is_empty() && !n.is_empty() && !n.contains('/'))
}

/// Builds a client config for a workload cluster from its CAPI kubeconfig Secret.
async fn workload_config(mgmt: &Client, ns: &str, name: &str) -> Result<Config> {
    use k8s_openapi::api::core::v1::Secret;
    let secrets: Api<Secret> = Api::namespaced(mgmt.clone(), ns);
    let secret = secrets.get(&format!("{name}-kubeconfig")).await.map_err(|e| match e {
        kube::Error::Api(s) if s.code == 403 => anyhow!(
            "k0an may not read the kubeconfig Secret of {ns}/{name}: bind the k0an-child-access role in namespace {ns} to reach workload clusters there"
        ),
        kube::Error::Api(s) if s.code == 404 => anyhow!("{ns}/{name} has no {name}-kubeconfig Secret: the cluster is not provisioned yet, or is not a Cluster API cluster"),
        other => anyhow!(other),
    })?;
    let data = secret
        .data
        .as_ref()
        .and_then(|d| d.get("value").or_else(|| d.values().next()))
        .ok_or_else(|| anyhow!("the {name}-kubeconfig Secret holds no kubeconfig"))?;
    let text = String::from_utf8(data.0.clone()).context("kubeconfig is not UTF-8")?;
    let kc = Kubeconfig::from_yaml(&text).context("kubeconfig in Secret does not parse")?;
    Ok(Config::from_custom_kubeconfig(kc, &KubeConfigOptions::default()).await?)
}

impl Target {
    /// Resolves what a person or model calls a kind ("ClusterDeployment",
    /// "clusterdeployments", "cd", "machines.cluster.x-k8s.io") to an API resource.
    pub fn resolve(&self, kind: &str) -> Result<(ApiResource, ApiCapabilities)> {
        let raw = kind.trim().to_ascii_lowercase();
        let (name, group) = match raw.split_once('.') {
            Some((n, g)) => (n.to_string(), Some(g.to_string())),
            None => (raw.clone(), None),
        };
        let name = ALIASES
            .iter()
            .find(|(a, _)| *a == name)
            .map(|(_, p)| p.to_string())
            .unwrap_or(name);
        if FORBIDDEN.contains(&name.as_str()) {
            bail!(
                "k0an does not read {name}: Secret and token contents never enter the conversation. To check that a Secret exists, look for it in the events or ask a person."
            );
        }
        let mut found: Vec<(ApiResource, ApiCapabilities)> = Vec::new();
        for g in self.discovery.groups() {
            if let Some(want) = &group
                && g.name() != want
            {
                continue;
            }
            for (ar, caps) in g.recommended_resources() {
                let plural = ar.plural.to_ascii_lowercase();
                let k = ar.kind.to_ascii_lowercase();
                if plural == name || k == name || plural.trim_end_matches('s') == name {
                    found.push((ar, caps));
                }
            }
        }
        match found.len() {
            0 => bail!(
                "no kind {kind:?} on {} (is its CRD installed? try list_api_kinds)",
                self.label
            ),
            1 => Ok(found.remove(0)),
            _ => {
                // Prefer the product groups k0an knows when a short name is ambiguous.
                const PREFERRED: &[&str] = &[
                    "",
                    "apps",
                    "k0rdent.mirantis.com",
                    "cluster.x-k8s.io",
                    "config.projectsveltos.io",
                    "helm.toolkit.fluxcd.io",
                    "cert-manager.io",
                    "velero.io",
                ];
                for p in PREFERRED {
                    if let Some(i) = found.iter().position(|(ar, _)| ar.group == *p) {
                        return Ok(found.remove(i));
                    }
                }
                let names: Vec<String> = found
                    .iter()
                    .map(|(ar, _)| format!("{}.{}", ar.plural, ar.group))
                    .collect();
                bail!(
                    "{kind:?} is ambiguous on {}: {}; name the group",
                    self.label,
                    names.join(", ")
                )
            }
        }
    }

    /// Kinds whose group or name matches `filter` (all when empty).
    pub fn kinds(&self, filter: &str) -> Vec<(String, String, bool)> {
        let f = filter.to_ascii_lowercase();
        let mut out = vec![];
        for g in self.discovery.groups() {
            for (ar, caps) in g.recommended_resources() {
                let full = format!("{}.{}", ar.plural, ar.group);
                if f.is_empty() || full.contains(&f) || ar.kind.to_ascii_lowercase().contains(&f) {
                    out.push((ar.kind.clone(), full, caps.scope == Scope::Namespaced));
                }
            }
        }
        out.sort();
        out
    }

    pub fn api(
        &self,
        ar: &ApiResource,
        caps: &ApiCapabilities,
        namespace: Option<&str>,
    ) -> Api<DynamicObject> {
        match (caps.scope == Scope::Namespaced, namespace) {
            (true, Some(ns)) => Api::namespaced_with(self.client.clone(), ns, ar),
            _ => Api::all_with(self.client.clone(), ar),
        }
    }

    /// An Api for a kind by name, or None when the kind is not installed.
    pub fn api_for(&self, kind: &str, namespace: Option<&str>) -> Option<Api<DynamicObject>> {
        self.resolve(kind)
            .ok()
            .map(|(ar, caps)| self.api(&ar, &caps, namespace))
    }
}

/// Turns a kube error into a sentence the model can act on.
pub fn explain(e: &kube::Error, what: &str) -> String {
    match e {
        kube::Error::Api(s) if s.code == 403 => format!(
            "permission denied reading {what}: {}. k0an's identity lacks this right; report it, do not work around it.",
            s.message
        ),
        kube::Error::Api(s) if s.code == 404 => format!("{what} not found"),
        other => format!("reading {what} failed: {other}"),
    }
}

#[cfg(test)]
mod tests {
    use super::{Clusters, is_workload_context};
    use kube::config::Kubeconfig;
    use std::collections::HashMap;
    use tokio::sync::Mutex;

    fn clusters(yaml: &str) -> Clusters {
        Clusters {
            kubeconfig: Some(Kubeconfig::from_yaml(yaml).unwrap()),
            cache: Mutex::new(HashMap::new()),
        }
    }

    const MAP_KUBECONFIG: &str = r#"{"apiVersion":"v1","kind":"Config","clusters":[],"users":[],
"contexts":[{"name":"kcm-system/map","context":{"cluster":"a","user":"a"}},
{"name":"mgmt","context":{"cluster":"b","user":"b"}},
{"name":"kcm-system/gpu-k0s","context":{"cluster":"c","user":"c"}}],
"current-context":"kcm-system/map"}"#;

    #[test]
    fn default_skips_a_workload_current_context() {
        let c = clusters(MAP_KUBECONFIG);
        assert_eq!(c.default_context().as_deref(), Some("mgmt"));
        assert_eq!(
            c.contexts(),
            (vec!["mgmt".to_string()], Some("mgmt".to_string()))
        );
        assert_eq!(
            c.workload_contexts(),
            vec!["kcm-system/map", "kcm-system/gpu-k0s"]
        );
    }

    #[test]
    fn default_keeps_a_management_current_context() {
        let c = clusters(&MAP_KUBECONFIG.replace(
            r#""current-context":"kcm-system/map""#,
            r#""current-context":"mgmt""#,
        ));
        assert_eq!(c.default_context().as_deref(), Some("mgmt"));
    }

    #[test]
    fn default_falls_back_to_a_workload_context_when_alone() {
        let c = clusters(
            r#"{"apiVersion":"v1","kind":"Config","clusters":[],"users":[],
"contexts":[{"name":"kcm-system/map","context":{"cluster":"a","user":"a"}}],
"current-context":"kcm-system/map"}"#,
        );
        assert_eq!(c.default_context().as_deref(), Some("kcm-system/map"));
    }

    #[test]
    fn workload_context_names() {
        assert!(is_workload_context("kcm-system/gpu-k0s"));
        assert!(!is_workload_context("mgmt"));
        assert!(!is_workload_context("/x"));
        assert!(!is_workload_context("a/"));
        assert!(!is_workload_context("a/b/c"));
    }
}
