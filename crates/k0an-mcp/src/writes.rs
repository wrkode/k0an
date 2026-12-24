//! Changes, always in two steps. A `*_check` tool works out one change, has the
//! API server dry-run it, and keeps it as a plan with an id. `apply_change`
//! carries out a plan, once, if the object has not changed since the check.
//!
//! Between the two the agent asks the person with `ask_questions`, the
//! question's header being the plan id; the k0an-guard extension lets
//! `apply_change` through only after a person answered "Apply" to that plan in
//! the same conversation, and never in an unattended run. RBAC (the opt-in
//! k0an-operator role) is what makes any of it possible.
//!
//! The tools exist only when K0AN_WRITE_TOOLS is on.

use std::collections::HashMap;
use std::sync::Mutex;
use std::time::{Duration, Instant};

use kube::api::{DeleteParams, Patch, PatchParams, Preconditions};
use serde_json::{Value, json};

use crate::kube_access::{Clusters, Target};
use crate::status::{ready, str_at};
use k0an_policy::PROTECTED_NAMESPACES;

/// How long a plan may wait for its approval.
pub const PLAN_TTL: Duration = Duration::from_secs(30 * 60);

pub fn enabled() -> bool {
    matches!(
        std::env::var("K0AN_WRITE_TOOLS")
            .unwrap_or_default()
            .to_ascii_lowercase()
            .as_str(),
        "1" | "on" | "true" | "yes"
    )
}

#[derive(Debug, Clone)]
pub enum Action {
    Merge(Value),
    Delete,
}

#[derive(Debug, Clone)]
pub struct Plan {
    pub id: String,
    pub context: Option<String>,
    pub cluster: Option<String>,
    pub kind: String,
    pub namespace: Option<String>,
    pub name: String,
    pub action: Action,
    pub resource_version: String,
    pub change: String,
    pub created: Instant,
}

#[derive(Default)]
pub struct Plans(Mutex<HashMap<String, Plan>>);

impl Plans {
    fn put(&self, plan: Plan) {
        let mut m = self.0.lock().expect("plans");
        m.retain(|_, p| p.created.elapsed() < PLAN_TTL);
        m.insert(plan.id.clone(), plan);
    }

    /// Takes a plan out: a plan is carried out once.
    pub fn take(&self, id: &str) -> Result<Plan, String> {
        let mut m = self.0.lock().expect("plans");
        let plan = m.remove(id.trim()).ok_or_else(|| {
            format!("no plan {id}: it was carried out already, expired, or k0an's tool server restarted. Run the check again and ask again.")
        })?;
        if plan.created.elapsed() >= PLAN_TTL {
            return Err(format!(
                "plan {id} expired (plans last 30 minutes). Run the check again and ask again."
            ));
        }
        Ok(plan)
    }
}

pub fn plan_id() -> String {
    use std::hash::{BuildHasher, Hasher};
    let mut h = std::collections::hash_map::RandomState::new().build_hasher();
    h.write_u128(
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map(|d| d.as_nanos())
            .unwrap_or(0),
    );
    format!("k0an-plan-{:08x}", h.finish() as u32)
}

fn now() -> String {
    chrono::Utc::now().to_rfc3339_opts(chrono::SecondsFormat::Secs, true)
}

/// Refuses a change in a namespace the platform itself runs in.
pub fn not_protected(namespace: &str, what: &str) -> Result<(), String> {
    if PROTECTED_NAMESPACES.contains(&namespace) {
        return Err(format!(
            "k0an does not {what} in {namespace}: the platform runs there (k0rdent, Sveltos, Flux, cert-manager, Velero, MKE). Recommend the change for a person to make."
        ));
    }
    Ok(())
}

/// What one check works out before it is dry-run.
#[derive(Debug)]
pub struct Proposal {
    pub kind: String,
    pub namespace: Option<String>,
    pub name: String,
    pub action: Action,
    /// One line: what will change.
    pub change: String,
    /// What the person should know: effect, risk, how to undo.
    pub details: Vec<String>,
}

/// Dry-runs a proposal on the API server and keeps it as a plan.
pub async fn propose(
    plans: &Plans,
    t: &Target,
    context: Option<String>,
    cluster: Option<String>,
    object: &Value,
    p: Proposal,
) -> Result<String, String> {
    let (ar, caps) = t.resolve(&p.kind).map_err(|e| format!("{e:#}"))?;
    let api = t.api(&ar, &caps, p.namespace.as_deref());
    let rv = str_at(object, "/metadata/resourceVersion").to_string();
    let dry = match &p.action {
        Action::Merge(patch) => api
            .patch(
                &p.name,
                &PatchParams {
                    dry_run: true,
                    field_manager: Some("k0an".into()),
                    ..Default::default()
                },
                &Patch::Merge(patch),
            )
            .await
            .map(|_| ()),
        Action::Delete => api
            .delete(
                &p.name,
                &DeleteParams {
                    dry_run: true,
                    ..Default::default()
                },
            )
            .await
            .map(|_| ()),
    };
    if let Err(e) = dry {
        return Err(match &e {
            kube::Error::Api(s) if s.code == 403 => format!(
                "the API server refused the dry run: k0an's identity may not do this ({}). It needs the k0an-operator role in this namespace; tell the person, do not work around it.",
                s.message
            ),
            kube::Error::Api(s) => format!(
                "the API server refused the change in a dry run: {}",
                s.message
            ),
            other => format!("the dry run failed: {other}"),
        });
    }
    let id = plan_id();
    let where_ = match (&cluster, &p.namespace) {
        (Some(c), _) => format!(" on workload cluster {c}"),
        _ => format!(" on {}", t.label),
    };
    let text = format!(
        "Plan {id}\nChange: {}{where_}\n{}\nDry run on the API server: accepted.\n\n\
To carry it out, ask the person with ask_questions: one question whose header is exactly {id}, \
saying what will change and its effect and naming {id} in the question's text too (a card with one question \
does not show its header), with the options \"Apply\" and \"Don't apply\". \
When they choose Apply, call apply_change with plan_id {id}. Never apply without that answer, \
and in a heartbeat, scheduled task, goal or webhook run report the plan instead. \
The plan expires in 30 minutes, and is refused if the object changes before then.",
        p.change,
        p.details
            .iter()
            .map(|d| format!("- {d}"))
            .collect::<Vec<_>>()
            .join("\n"),
    );
    plans.put(Plan {
        id,
        context,
        cluster,
        kind: p.kind,
        namespace: p.namespace,
        name: p.name,
        action: p.action,
        resource_version: rv,
        change: p.change,
        created: Instant::now(),
    });
    Ok(text)
}

/// Carries out a plan if its object is as it was at the check.
pub async fn apply(plans: &Plans, clusters: &Clusters, id: &str) -> Result<String, String> {
    let plan = plans.take(id)?;
    let t = clusters
        .target(plan.context.as_deref(), plan.cluster.as_deref())
        .await
        .map_err(|e| format!("{e:#}"))?;
    let (ar, caps) = t.resolve(&plan.kind).map_err(|e| format!("{e:#}"))?;
    let api = t.api(&ar, &caps, plan.namespace.as_deref());
    let what = format!(
        "{} {}{}",
        plan.kind,
        plan.namespace
            .as_deref()
            .map(|n| format!("{n}/"))
            .unwrap_or_default(),
        plan.name
    );
    let conflict = |e: &kube::Error| match e {
        kube::Error::Api(s) if s.code == 409 => format!(
            "{what} changed after the check, so plan {} was not applied. Run the check again and ask again.",
            plan.id
        ),
        kube::Error::Api(s) if s.code == 403 => format!(
            "permission denied: k0an's identity may not change {what} ({}).",
            s.message
        ),
        kube::Error::Api(s) if s.code == 404 => format!("{what} no longer exists."),
        other => format!("applying plan {} failed: {other}", plan.id),
    };
    match &plan.action {
        Action::Merge(patch) => {
            // The resourceVersion makes the API server refuse the patch if the
            // object changed since the check.
            let mut patch = patch.clone();
            patch["metadata"]["resourceVersion"] = json!(plan.resource_version);
            api.patch(
                &plan.name,
                &PatchParams {
                    field_manager: Some("k0an".into()),
                    ..Default::default()
                },
                &Patch::Merge(&patch),
            )
            .await
            .map_err(|e| conflict(&e))?;
        }
        Action::Delete => {
            api.delete(
                &plan.name,
                &DeleteParams {
                    preconditions: Some(Preconditions {
                        resource_version: Some(plan.resource_version.clone()),
                        uid: None,
                    }),
                    ..Default::default()
                },
            )
            .await
            .map_err(|e| conflict(&e))?;
        }
    }
    Ok(format!(
        "Applied {}: {}. Check the result (get_resource, get_events, list_problems) and tell the person what happened.",
        plan.id, plan.change
    ))
}

// ---------------------------------------------------------------------------
// The checks: each works out one Proposal from the object as it is.
// ---------------------------------------------------------------------------

fn kind_of(given: &str, allowed: &[&str]) -> Result<String, String> {
    allowed
        .iter()
        .find(|k| k.eq_ignore_ascii_case(given.trim()))
        .map(|k| k.to_string())
        .ok_or_else(|| format!("kind must be one of {}", allowed.join(", ")))
}

pub fn restart(kind: &str, ns: &str, name: &str, obj: &Value) -> Result<Proposal, String> {
    let kind = kind_of(kind, &["Deployment", "StatefulSet", "DaemonSet"])?;
    not_protected(ns, "restart workloads")?;
    let desired = obj
        .pointer("/spec/replicas")
        .and_then(Value::as_i64)
        .unwrap_or(1);
    let ready_n = obj
        .pointer("/status/readyReplicas")
        .or_else(|| obj.pointer("/status/numberReady"))
        .and_then(Value::as_i64)
        .unwrap_or(0);
    let strategy = str_at(obj, "/spec/strategy/type");
    let strategy = if strategy.is_empty() {
        str_at(obj, "/spec/updateStrategy/type")
    } else {
        strategy
    };
    Ok(Proposal {
        change: format!("restart {kind} {ns}/{name} (replace every pod)"),
        details: vec![
            format!(
                "Pods are replaced by the {} strategy; ready now: {ready_n}/{desired}.",
                if strategy.is_empty() {
                    "default"
                } else {
                    strategy
                }
            ),
            if desired <= 1 && kind != "DaemonSet" {
                "With one replica the workload is briefly unavailable.".into()
            } else {
                "Capacity dips while pods are replaced.".into()
            },
            "Undo: none needed; a restart changes no configuration.".into(),
        ],
        action: Action::Merge(json!({"spec": {"template": {"metadata": {"annotations": {
            "kubectl.kubernetes.io/restartedAt": now()
        }}}}})),
        kind,
        namespace: Some(ns.into()),
        name: name.into(),
    })
}

pub fn scale(
    kind: &str,
    ns: &str,
    name: &str,
    replicas: i64,
    obj: &Value,
) -> Result<Proposal, String> {
    let kind = kind_of(kind, &["Deployment", "StatefulSet", "MachineDeployment"])?;
    not_protected(ns, "scale workloads")?;
    if !(0..=100).contains(&replicas) {
        return Err("replicas must be between 0 and 100".into());
    }
    let current = obj
        .pointer("/spec/replicas")
        .and_then(Value::as_i64)
        .unwrap_or(1);
    if current == replicas {
        return Err(format!(
            "{kind} {ns}/{name} already has {replicas} replicas"
        ));
    }
    let mut details = vec![format!("Replicas {current} → {replicas}.")];
    if replicas == 0 {
        details.push("Zero replicas stops the workload entirely.".into());
    }
    if kind == "MachineDeployment" {
        details.push(if replicas > current {
            "Cluster API creates new machines (infrastructure cost, minutes to join).".into()
        } else {
            "Cluster API drains and deletes machines; their pods move to the others.".into()
        });
    }
    details.push(format!("Undo: scale back to {current}."));
    Ok(Proposal {
        change: format!("scale {kind} {ns}/{name} from {current} to {replicas} replicas"),
        details,
        action: Action::Merge(json!({"spec": {"replicas": replicas}})),
        kind,
        namespace: Some(ns.into()),
        name: name.into(),
    })
}

pub const FLUX_KINDS: &[&str] = &[
    "HelmRelease",
    "Kustomization",
    "GitRepository",
    "HelmRepository",
    "OCIRepository",
    "HelmChart",
];

pub fn flux_reconcile(kind: &str, ns: &str, name: &str, obj: &Value) -> Result<Proposal, String> {
    let kind = kind_of(kind, FLUX_KINDS)?;
    let mut details = vec![
        "Flux reconciles it now instead of at its next interval; it changes no configuration."
            .to_string(),
    ];
    if obj.pointer("/spec/suspend").and_then(Value::as_bool) == Some(true) {
        details.push("It is suspended: nothing happens until it is resumed.".into());
    }
    Ok(Proposal {
        change: format!("ask Flux to reconcile {kind} {ns}/{name} now"),
        details,
        action: Action::Merge(json!({"metadata": {"annotations": {
            "reconcile.fluxcd.io/requestedAt": now()
        }}})),
        kind,
        namespace: Some(ns.into()),
        name: name.into(),
    })
}

pub fn flux_suspend(
    kind: &str,
    ns: &str,
    name: &str,
    suspend: bool,
    obj: &Value,
) -> Result<Proposal, String> {
    let kind = kind_of(kind, FLUX_KINDS)?;
    not_protected(ns, "suspend or resume Flux objects")?;
    let now_suspended = obj.pointer("/spec/suspend").and_then(Value::as_bool) == Some(true);
    if now_suspended == suspend {
        return Err(format!(
            "{kind} {ns}/{name} is already {}",
            if suspend { "suspended" } else { "running" }
        ));
    }
    Ok(Proposal {
        change: format!(
            "{} {kind} {ns}/{name}",
            if suspend { "suspend" } else { "resume" }
        ),
        details: vec![
            if suspend {
                "Flux stops reconciling it: drift and new versions are not applied until it is resumed.".into()
            } else {
                "Flux reconciles it again and applies whatever changed while it was suspended."
                    .into()
            },
            format!("Undo: {} it.", if suspend { "resume" } else { "suspend" }),
        ],
        action: Action::Merge(json!({"spec": {"suspend": suspend}})),
        kind,
        namespace: Some(ns.into()),
        name: name.into(),
    })
}

pub fn delete_pod(ns: &str, name: &str, obj: &Value) -> Result<Proposal, String> {
    not_protected(ns, "delete pods")?;
    let owner = obj
        .pointer("/metadata/ownerReferences")
        .and_then(Value::as_array)
        .and_then(|os| {
            os.iter()
                .find(|o| o.get("controller").and_then(Value::as_bool) == Some(true))
        })
        .map(|o| format!("{} {}", str_at(o, "/kind"), str_at(o, "/name")));
    let Some(owner) = owner else {
        return Err(format!(
            "pod {ns}/{name} has no controller, so deleting it would remove it for good. Recommend it for a person instead."
        ));
    };
    Ok(Proposal {
        change: format!("delete pod {ns}/{name} so its {owner} replaces it"),
        details: vec![
            format!("Its controller ({owner}) creates a new pod, possibly on another node."),
            "The pod's logs go with it: read them first (get_pod_logs, previous=true for a crash)."
                .into(),
        ],
        action: Action::Delete,
        kind: "Pod".into(),
        namespace: Some(ns.into()),
        name: name.into(),
    })
}

pub fn cordon(node: &str, on: bool, obj: &Value, pods_on_node: usize) -> Result<Proposal, String> {
    let now_cordoned = obj.pointer("/spec/unschedulable").and_then(Value::as_bool) == Some(true);
    if now_cordoned == on {
        return Err(format!(
            "node {node} is already {}",
            if on { "cordoned" } else { "schedulable" }
        ));
    }
    Ok(Proposal {
        change: format!("{} node {node}", if on { "cordon" } else { "uncordon" }),
        details: vec![
            if on {
                format!(
                    "No new pods are scheduled on it; its {pods_on_node} pods keep running (cordon does not drain)."
                )
            } else {
                "New pods may be scheduled on it again.".into()
            },
            format!("Undo: {} it.", if on { "uncordon" } else { "cordon" }),
        ],
        action: Action::Merge(json!({"spec": {"unschedulable": on}})),
        kind: "Node".into(),
        namespace: None,
        name: node.into(),
    })
}

/// Moves a ClusterDeployment to one of its available upgrades.
pub fn cd_upgrade(
    ns: &str,
    name: &str,
    template: &str,
    cd: &Value,
    tpl: Option<&Value>,
) -> Result<Proposal, String> {
    let current = str_at(cd, "/spec/template").to_string();
    if current == template {
        return Err(format!("{ns}/{name} already uses {template}"));
    }
    let available: Vec<&str> = cd
        .pointer("/status/availableUpgrades")
        .and_then(Value::as_array)
        .into_iter()
        .flatten()
        .filter_map(Value::as_str)
        .collect();
    if !available.contains(&template) {
        return Err(format!(
            "{template} is not an available upgrade of {ns}/{name}{}. k0rdent allows only the upgrades its ClusterTemplateChain lists.",
            if available.is_empty() {
                " (it has none)".to_string()
            } else {
                format!(" (available: {})", available.join(", "))
            }
        ));
    }
    let Some(tpl) = tpl else {
        return Err(format!("ClusterTemplate {ns}/{template} does not exist"));
    };
    if tpl.pointer("/status/valid").and_then(Value::as_bool) != Some(true) {
        return Err(format!(
            "ClusterTemplate {ns}/{template} is not valid: {}",
            str_at(tpl, "/status/validationError")
        ));
    }
    if ready(cd) != Some(true) {
        return Err(format!(
            "{ns}/{name} is not Ready; fix that first (clusterdeployment_status). Upgrading a cluster that is not healthy makes both problems harder."
        ));
    }
    let from_k8s = str_at(cd, "/status/k8sVersion");
    let to_k8s = str_at(tpl, "/status/k8sVersion");
    Ok(Proposal {
        change: format!("upgrade ClusterDeployment {ns}/{name} from template {current} to {template}"),
        details: vec![
            format!(
                "Kubernetes {} → {}.",
                if from_k8s.is_empty() { "?" } else { from_k8s },
                if to_k8s.is_empty() { "?" } else { to_k8s }
            ),
            "Cluster API rolls the control plane, then the workers, one machine at a time; workloads move as nodes drain.".into(),
            "Run upgrade-readiness (k0an-upgrade-readiness skill) first; back up if a backup is configured.".into(),
            format!("Undo: there is no automatic downgrade; set the template back to {current} only if the chain allows it."),
        ],
        action: Action::Merge(json!({"spec": {"template": template}})),
        kind: "ClusterDeployment".into(),
        namespace: Some(ns.into()),
        name: name.into(),
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn protected_namespaces_are_refused() {
        let obj = json!({"spec": {"replicas": 2}});
        assert!(restart("Deployment", "kcm-system", "x", &obj).is_err());
        assert!(scale("Deployment", "kube-system", "x", 3, &obj).is_err());
        assert!(restart("Deployment", "team-a", "x", &obj).is_ok());
        // Asking Flux to reconcile changes nothing, so it is allowed anywhere.
        assert!(flux_reconcile("HelmRelease", "kcm-system", "x", &obj).is_ok());
    }

    #[test]
    fn a_pod_without_a_controller_is_not_deleted() {
        let bare = json!({"metadata": {}});
        assert!(delete_pod("team-a", "p", &bare).is_err());
        let owned = json!({"metadata": {"ownerReferences": [{"kind": "ReplicaSet", "name": "web-7d", "controller": true}]}});
        let p = delete_pod("team-a", "p", &owned).unwrap();
        assert!(p.change.contains("ReplicaSet web-7d"));
    }

    #[test]
    fn scale_says_what_changes_and_how_to_undo() {
        let obj = json!({"spec": {"replicas": 3}});
        let p = scale("deployment", "team-a", "web", 0, &obj).unwrap();
        assert_eq!(p.kind, "Deployment");
        assert!(p.details.iter().any(|d| d.contains("stops the workload")));
        assert!(p.details.iter().any(|d| d.contains("scale back to 3")));
        assert!(scale("Deployment", "team-a", "web", 3, &obj).is_err());
        assert!(scale("Pod", "team-a", "web", 1, &obj).is_err());
    }

    #[test]
    fn a_clusterdeployment_upgrades_only_to_an_available_valid_template() {
        let cd = json!({"spec": {"template": "aws-1-32-0"}, "status": {
            "availableUpgrades": ["aws-1-33-1"], "k8sVersion": "v1.32.0",
            "conditions": [{"type": "Ready", "status": "True"}]}});
        let good = json!({"status": {"valid": true, "k8sVersion": "v1.33.1"}});
        let bad = json!({"status": {"valid": false, "validationError": "chart not found"}});
        assert!(
            cd_upgrade("t", "c", "aws-1-34-0", &cd, Some(&good))
                .unwrap_err()
                .contains("available: aws-1-33-1")
        );
        assert!(
            cd_upgrade("t", "c", "aws-1-33-1", &cd, Some(&bad))
                .unwrap_err()
                .contains("chart not found")
        );
        assert!(cd_upgrade("t", "c", "aws-1-33-1", &cd, None).is_err());
        let p = cd_upgrade("t", "c", "aws-1-33-1", &cd, Some(&good)).unwrap();
        assert!(p.details[0].contains("v1.32.0 → v1.33.1"));
    }

    #[test]
    fn plans_are_taken_once() {
        let plans = Plans::default();
        let id = plan_id();
        assert!(id.starts_with("k0an-plan-") && id.len() == 18);
        plans.put(Plan {
            id: id.clone(),
            context: None,
            cluster: None,
            kind: "Node".into(),
            namespace: None,
            name: "n".into(),
            action: Action::Delete,
            resource_version: "1".into(),
            change: "x".into(),
            created: Instant::now(),
        });
        assert!(plans.take(&id).is_ok());
        assert!(plans.take(&id).unwrap_err().contains("carried out already"));
    }
}
