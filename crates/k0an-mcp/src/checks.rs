//! Health checks across the products a k0rdent management cluster runs.
//! Each check skips quietly when its kind is not installed.

use kube::api::ListParams;
use serde_json::Value;

use crate::kube_access::{Target, explain};
use crate::output::{MAX_ITEMS, table};
use crate::status::{age, bad_conditions, days_until, minutes_since, one_line, ready, str_at};
use k0an_policy::redact;

#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord)]
pub enum Severity {
    Critical,
    Warning,
    Info,
}

#[derive(Debug, Clone)]
pub struct Finding {
    pub severity: Severity,
    pub area: &'static str,
    pub object: String,
    pub message: String,
    pub since: String,
}

/// Lists `kind` as JSON values; Ok(None) when the kind is not installed.
async fn list(
    t: &Target,
    kind: &str,
    ns: Option<&str>,
    lp: &ListParams,
) -> Result<Option<Vec<Value>>, String> {
    let Some(api) = t.api_for(kind, ns) else {
        return Ok(None);
    };
    match api.list(lp).await {
        Ok(l) => Ok(Some(
            l.items
                .iter()
                .map(|o| serde_json::to_value(o).unwrap_or_default())
                .collect(),
        )),
        Err(e) => Err(explain(&e, kind)),
    }
}

/// Lists `kind` with default parameters; Ok(None) when the kind is not installed.
pub async fn list_values(
    t: &Target,
    kind: &str,
    ns: Option<&str>,
) -> Result<Option<Vec<Value>>, String> {
    list(t, kind, ns, &ListParams::default().limit(50)).await
}

/// Reads one object; Ok(None) when the kind is not installed or the object does
/// not exist.
pub async fn get_value(
    t: &Target,
    kind: &str,
    ns: Option<&str>,
    name: &str,
) -> Result<Option<Value>, String> {
    let Some(api) = t.api_for(kind, ns) else {
        return Ok(None);
    };
    match api.get_opt(name).await {
        Ok(o) => Ok(o.map(|o| serde_json::to_value(o).unwrap_or_default())),
        Err(e) => Err(explain(&e, kind)),
    }
}

fn obj_name(v: &Value) -> String {
    let ns = str_at(v, "/metadata/namespace");
    let n = str_at(v, "/metadata/name");
    if ns.is_empty() {
        n.to_string()
    } else {
        format!("{ns}/{n}")
    }
}

fn ready_since(v: &Value) -> String {
    v.pointer("/status/conditions")
        .and_then(Value::as_array)
        .and_then(|cs| {
            cs.iter()
                .find(|c| c.get("type").and_then(Value::as_str) == Some("Ready"))
        })
        .and_then(|c| c.get("lastTransitionTime").and_then(Value::as_str))
        .map(age)
        .unwrap_or_default()
}

macro_rules! push {
    ($out:expr, $sev:expr, $area:expr, $obj:expr, $msg:expr, $since:expr) => {{
        let msg: String = $msg.into();
        $out.push(Finding {
            severity: $sev,
            area: $area,
            object: $obj,
            message: redact::text(&one_line(&msg, 400)),
            since: $since,
        })
    }};
}

/// A kind the sweep could not read, named in the object.
/// A denial or a missing kind is "access" and stays the same from one sweep to
/// the next; anything else (timeouts, connection errors, 5xx) is "unreachable",
/// and the Fleet page keeps the problems it did not see that time.
fn unreadable_finding(kind: &str, e: String) -> Finding {
    let stable = e.starts_with("permission denied") || e.ends_with("not found");
    Finding {
        severity: Severity::Info,
        area: if stable { "access" } else { "unreachable" },
        object: format!("read {kind}"),
        message: redact::text(&one_line(&e, 400)),
        since: String::new(),
    }
}

/// The items of a list, or None, noting a kind that could not be read.
fn noted(
    out: &mut Vec<Finding>,
    r: Result<Option<Vec<Value>>, String>,
    kind: &str,
) -> Option<Vec<Value>> {
    match r {
        Ok(items) => items,
        Err(e) => {
            out.push(unreadable_finding(kind, e));
            None
        }
    }
}

pub async fn sweep(t: &Target, ns: Option<&str>) -> Vec<Finding> {
    let mut out: Vec<Finding> = vec![];
    let lp = ListParams::default();
    let unreadable =
        |out: &mut Vec<Finding>, kind: &str, e: String| out.push(unreadable_finding(kind, e));

    // k0rdent management
    match list(t, "managements.k0rdent.mirantis.com", None, &lp).await {
        Ok(Some(items)) => {
            for m in items {
                let bad = bad_conditions(&m);
                if !bad.is_empty() {
                    push!(
                        out,
                        Severity::Critical,
                        "k0rdent",
                        format!("Management/{}", obj_name(&m)),
                        bad.join("; "),
                        ready_since(&m)
                    );
                }
                if let Some(comps) = m.pointer("/status/components").and_then(Value::as_object) {
                    for (name, c) in comps {
                        if c.get("success").and_then(Value::as_bool) == Some(false) {
                            push!(
                                out,
                                Severity::Critical,
                                "k0rdent",
                                format!("component {name}"),
                                str_at(c, "/error").to_string(),
                                String::new()
                            );
                        }
                    }
                }
            }
        }
        Ok(None) => {}
        Err(e) => unreadable(&mut out, "managements.k0rdent.mirantis.com", e),
    }

    // k0rdent Releases: a Release that is not ready blocks upgrades to it, and
    // usually names the templates that are missing or invalid.
    if ns.is_none()
        && let Some(items) = noted(
            &mut out,
            list(t, "releases.k0rdent.mirantis.com", None, &lp).await,
            "releases.k0rdent.mirantis.com",
        )
    {
        for r in items {
            if r.pointer("/status/ready").and_then(Value::as_bool) == Some(false) {
                let bad = bad_conditions(&r);
                push!(
                    out,
                    Severity::Warning,
                    "k0rdent",
                    format!("Release/{}", obj_name(&r)),
                    if bad.is_empty() {
                        "not ready".to_string()
                    } else {
                        bad.join("; ")
                    },
                    String::new()
                );
            }
        }
    }

    // ClusterDeployments
    let mut cd_names: std::collections::BTreeSet<String> = Default::default();
    match list(t, "clusterdeployments.k0rdent.mirantis.com", ns, &lp).await {
        Ok(Some(items)) => {
            for cd in items {
                cd_names.insert(obj_name(&cd));
                let bad = bad_conditions(&cd);
                if bad.is_empty() {
                    continue;
                }
                let stuck = cd
                    .pointer("/status/conditions")
                    .and_then(Value::as_array)
                    .and_then(|cs| {
                        cs.iter()
                            .find(|c| c.get("type").and_then(Value::as_str) == Some("Ready"))
                    })
                    .and_then(|c| c.get("lastTransitionTime").and_then(Value::as_str))
                    .and_then(minutes_since)
                    .is_some_and(|m| m > 30);
                let sev = if stuck {
                    Severity::Critical
                } else {
                    Severity::Warning
                };
                push!(
                    out,
                    sev,
                    "cluster",
                    format!("ClusterDeployment/{}", obj_name(&cd)),
                    bad.join("; "),
                    ready_since(&cd)
                );
                if let Some(svcs) = cd.pointer("/status/services").and_then(Value::as_array) {
                    for s in svcs {
                        let state = str_at(s, "/state");
                        if !state.is_empty() && state != "Deployed" && state != "Provisioned" {
                            push!(
                                out,
                                Severity::Warning,
                                "service",
                                format!("{} service {}", obj_name(&cd), str_at(s, "/name")),
                                format!("{state}: {}", str_at(s, "/failureMessage")),
                                age(str_at(s, "/lastStateTransitionTime"))
                            );
                        }
                    }
                }
            }
        }
        Ok(None) => {}
        Err(e) => unreadable(&mut out, "clusterdeployments.k0rdent.mirantis.com", e),
    }

    // Templates that cannot be used
    for kind in [
        "clustertemplates.k0rdent.mirantis.com",
        "servicetemplates.k0rdent.mirantis.com",
    ] {
        if let Some(items) = noted(&mut out, list(t, kind, ns, &lp).await, kind) {
            for o in items {
                if o.pointer("/status/valid").and_then(Value::as_bool) == Some(false) {
                    let k = if kind.starts_with("cluster") {
                        "ClusterTemplate"
                    } else {
                        "ServiceTemplate"
                    };
                    push!(
                        out,
                        Severity::Warning,
                        "template",
                        format!("{k}/{}", obj_name(&o)),
                        format!("invalid: {}", str_at(&o, "/status/validationError")),
                        String::new()
                    );
                }
            }
        }
    }

    // Sveltos
    match sveltos_rows(t, ns, None, false).await {
        Ok(rows) => {
            for r in rows {
                let sev = if r[3].starts_with("Failed") {
                    Severity::Warning
                } else {
                    Severity::Info
                };
                push!(
                    out,
                    sev,
                    "sveltos",
                    format!("{} {} {}", r[0], r[1], r[2]),
                    format!("{}: {}", r[3], r[5]),
                    String::new()
                );
            }
        }
        Err(e) => unreadable(&mut out, "clustersummaries.config.projectsveltos.io", e),
    }
    // Sveltos' view of each cluster it manages: a cluster Sveltos cannot reach
    // gets nothing deployed, whatever the ClusterSummaries say.
    if let Some(items) = noted(
        &mut out,
        list(t, "sveltosclusters.lib.projectsveltos.io", ns, &lp).await,
        "sveltosclusters.lib.projectsveltos.io",
    ) {
        for sc in items {
            if let Some(why) = sveltos_cluster_problem(&sc) {
                push!(
                    out,
                    Severity::Warning,
                    "sveltos",
                    format!("SveltosCluster/{}", obj_name(&sc)),
                    why,
                    String::new()
                );
            }
        }
    }

    // Cluster API Clusters that no ClusterDeployment stands for (those are
    // reported above, with their services).
    if let Some(items) = noted(
        &mut out,
        list(t, "clusters.cluster.x-k8s.io", ns, &lp).await,
        "clusters.cluster.x-k8s.io",
    ) {
        for c in items {
            if cd_names.contains(&obj_name(&c)) {
                continue;
            }
            let bad = bad_conditions(&c);
            let not_ready = ready(&c) == Some(false)
                || c.pointer("/status/conditions")
                    .and_then(Value::as_array)
                    .is_some_and(|cs| {
                        cs.iter().any(|x| {
                            str_at(x, "/type") == "Available" && str_at(x, "/status") == "False"
                        })
                    });
            if not_ready && !bad.is_empty() {
                push!(
                    out,
                    Severity::Warning,
                    "capi",
                    format!("Cluster/{}", obj_name(&c)),
                    bad.join("; "),
                    ready_since(&c)
                );
            }
        }
    }

    // Cluster API
    if let Some(items) = noted(
        &mut out,
        list(t, "machines.cluster.x-k8s.io", ns, &lp).await,
        "machines.cluster.x-k8s.io",
    ) {
        for m in items {
            let phase = str_at(&m, "/status/phase");
            if phase != "Running" && !phase.is_empty()
                || phase.is_empty() && ready(&m) == Some(false)
            {
                let mut msg = format!("phase {}", if phase.is_empty() { "?" } else { phase });
                let bad = bad_conditions(&m);
                if !bad.is_empty() {
                    msg.push_str(&format!(": {}", bad.join("; ")));
                }
                let created = str_at(&m, "/metadata/creationTimestamp");
                let sev = if phase == "Failed" || minutes_since(created).is_some_and(|x| x > 30) {
                    Severity::Warning
                } else {
                    Severity::Info
                };
                push!(
                    out,
                    sev,
                    "capi",
                    format!("Machine/{}", obj_name(&m)),
                    msg,
                    age(created)
                );
            }
        }
    }
    if let Some(items) = noted(
        &mut out,
        list(t, "machinedeployments.cluster.x-k8s.io", ns, &lp).await,
        "machinedeployments.cluster.x-k8s.io",
    ) {
        for md in items {
            let want = md
                .pointer("/spec/replicas")
                .and_then(Value::as_i64)
                .unwrap_or(0);
            let have = md
                .pointer("/status/readyReplicas")
                .and_then(Value::as_i64)
                .unwrap_or(0);
            if have < want {
                push!(
                    out,
                    Severity::Warning,
                    "capi",
                    format!("MachineDeployment/{}", obj_name(&md)),
                    format!("{have}/{want} replicas ready"),
                    String::new()
                );
            }
        }
    }

    // Flux (k0rdent's own components and template sources)
    for kind in [
        "helmreleases.helm.toolkit.fluxcd.io",
        "helmrepositories.source.toolkit.fluxcd.io",
        "ocirepositories.source.toolkit.fluxcd.io",
        "gitrepositories.source.toolkit.fluxcd.io",
        "helmcharts.source.toolkit.fluxcd.io",
    ] {
        if let Some(items) = noted(&mut out, list(t, kind, ns, &lp).await, kind) {
            for o in items {
                if ready(&o) == Some(false)
                    || o.pointer("/spec/suspend").and_then(Value::as_bool) == Some(true)
                {
                    let sev = if str_at(&o, "/metadata/namespace") == "kcm-system" {
                        Severity::Critical
                    } else {
                        Severity::Warning
                    };
                    let mut msg = bad_conditions(&o).join("; ");
                    if o.pointer("/spec/suspend").and_then(Value::as_bool) == Some(true) {
                        msg = format!("suspended. {msg}");
                    }
                    let k = kind.split('.').next().unwrap_or(kind);
                    push!(
                        out,
                        sev,
                        "flux",
                        format!("{k}/{}", obj_name(&o)),
                        msg,
                        ready_since(&o)
                    );
                } else if let Some(msg) = never_reconciled(&o) {
                    let k = kind.split('.').next().unwrap_or(kind);
                    push!(
                        out,
                        Severity::Warning,
                        "flux",
                        format!("{k}/{}", obj_name(&o)),
                        msg,
                        age(str_at(&o, "/metadata/creationTimestamp"))
                    );
                }
            }
        }
    }

    // Certificates
    let certs = cert_rows(t, 21).await.unwrap_or_else(|e| {
        out.push(unreadable_finding("certificates.cert-manager.io", e));
        vec![]
    });
    {
        for r in certs {
            if ns.is_some_and(|n| n != r[0]) {
                continue;
            }
            let days: i64 = r[3].trim_end_matches('d').parse().unwrap_or(999);
            let sev = if r[2] != "True" || days < 7 {
                Severity::Critical
            } else {
                Severity::Warning
            };
            push!(
                out,
                sev,
                "certs",
                format!("Certificate/{}/{}", r[0], r[1]),
                format!("ready={} expires in {}: {}", r[2], r[3], r[5]),
                String::new()
            );
        }
    }

    // Backups
    if let Some(items) = noted(
        &mut out,
        list(t, "managementbackups.k0rdent.mirantis.com", None, &lp).await,
        "managementbackups.k0rdent.mirantis.com",
    ) {
        for b in items {
            let err = str_at(&b, "/status/error");
            if !err.is_empty() {
                push!(
                    out,
                    Severity::Warning,
                    "backup",
                    format!("ManagementBackup/{}", obj_name(&b)),
                    err.to_string(),
                    String::new()
                );
            }
        }
    }
    if let Some(items) = noted(
        &mut out,
        list(t, "backups.velero.io", None, &lp).await,
        "backups.velero.io",
    ) {
        let mut latest: std::collections::BTreeMap<String, Value> = Default::default();
        for b in items {
            let sched = b
                .pointer("/metadata/labels/velero.io~1schedule-name")
                .and_then(Value::as_str)
                .unwrap_or("(manual)")
                .to_string();
            let ts = str_at(&b, "/metadata/creationTimestamp").to_string();
            let newer = latest
                .get(&sched)
                .is_none_or(|o| str_at(o, "/metadata/creationTimestamp") < ts.as_str());
            if newer {
                latest.insert(sched, b);
            }
        }
        for (sched, b) in latest {
            let phase = str_at(&b, "/status/phase");
            if matches!(phase, "Failed" | "PartiallyFailed" | "FailedValidation") {
                push!(
                    out,
                    Severity::Warning,
                    "backup",
                    format!("velero Backup/{} (schedule {sched})", obj_name(&b)),
                    format!("{phase}: {}", str_at(&b, "/status/failureReason")),
                    age(str_at(&b, "/metadata/creationTimestamp"))
                );
            }
        }
    }

    if let Some(items) = noted(
        &mut out,
        list(t, "schedules.velero.io", ns, &lp).await,
        "schedules.velero.io",
    ) {
        for s in items {
            if let Some(why) = stale_schedule(&s) {
                push!(
                    out,
                    Severity::Warning,
                    "backup",
                    format!("velero Schedule/{}", obj_name(&s)),
                    why,
                    age(str_at(&s, "/status/lastBackup"))
                );
            }
        }
    }

    // MKE 4
    if let Some(items) = noted(
        &mut out,
        list(t, "mkeconfigs.mke.mirantis.com", None, &lp).await,
        "mkeconfigs.mke.mirantis.com",
    ) {
        for m in items {
            let bad = bad_conditions(&m);
            if !bad.is_empty() {
                push!(
                    out,
                    Severity::Critical,
                    "mke",
                    format!("MkeConfig/{}", obj_name(&m)),
                    bad.join("; "),
                    ready_since(&m)
                );
            }
        }
    }

    // Nodes
    if ns.is_none()
        && let Some(items) = noted(&mut out, list(t, "nodes", None, &lp).await, "nodes")
    {
        for n in items {
            let bad = bad_conditions(&n);
            if !bad.is_empty() {
                push!(
                    out,
                    Severity::Critical,
                    "node",
                    format!("Node/{}", obj_name(&n)),
                    bad.join("; "),
                    ready_since(&n)
                );
            }
        }
    }

    // Pods that are failing
    let pod_lp = ListParams::default().fields("status.phase!=Succeeded");
    if let Some(items) = noted(&mut out, list(t, "pods", ns, &pod_lp).await, "pods") {
        for p in items {
            if let Some(reason) = pod_problem(&p) {
                let ns = str_at(&p, "/metadata/namespace");
                let sev = if ns == "kcm-system" || ns == "kube-system" || ns == "projectsveltos" {
                    Severity::Critical
                } else {
                    Severity::Warning
                };
                push!(
                    out,
                    sev,
                    "pod",
                    format!("Pod/{}", obj_name(&p)),
                    reason,
                    age(str_at(&p, "/metadata/creationTimestamp"))
                );
            }
        }
    }

    // Platform controllers that are stopped: a Deployment scaled to zero has no
    // pods to fail, so the pod check above never sees it.
    if let Some(items) = noted(
        &mut out,
        list(t, "deployments", ns, &lp).await,
        "deployments",
    ) {
        for d in items {
            if let Some(reason) = stopped_platform_deployment(&d) {
                push!(
                    out,
                    Severity::Critical,
                    "platform",
                    format!("Deployment/{}", obj_name(&d)),
                    reason,
                    String::new()
                );
            }
        }
    }

    // Critical alerts firing in the team's Alertmanager (KOF's, or another).
    // Alerts are fleet-wide, not per context; with a namespace only that
    // namespace's alerts are kept.
    if let Some(url) = crate::alerts::default_url() {
        match crate::alerts::active(&url, &["severity=\"critical\"".to_string()]).await {
            Ok(alerts) => {
                for a in alerts {
                    if ns.is_some_and(|n| crate::alerts::label(&a, "namespace") != n) {
                        continue;
                    }
                    push!(
                        out,
                        Severity::Critical,
                        "alert",
                        alert_object(&a),
                        crate::alerts::summary(&a),
                        age(str_at(&a, "/startsAt"))
                    );
                }
            }
            Err(e) => unreadable(&mut out, "alertmanager", e),
        }
    }

    out.sort_by(|a, b| {
        a.severity
            .cmp(&b.severity)
            .then(a.area.cmp(b.area))
            .then(a.object.cmp(&b.object))
    });
    out
}

/// An alert as a Fleet object: its name and where it fires, so the same alert
/// on two clusters is two problems and a re-fired alert is the same one.
pub fn alert_object(a: &Value) -> String {
    let place = crate::alerts::place(a);
    let name = crate::alerts::label(a, "alertname");
    if place.is_empty() {
        format!("alert/{name}")
    } else {
        format!("alert/{name} {place}")
    }
}

/// A SveltosCluster that Sveltos cannot reach or has not marked ready.
pub fn sveltos_cluster_problem(sc: &Value) -> Option<String> {
    if sc.pointer("/spec/paused").and_then(Value::as_bool) == Some(true) {
        return None;
    }
    let status = str_at(sc, "/status/connectionStatus");
    let fails = sc
        .pointer("/status/connectionFailures")
        .and_then(Value::as_i64)
        .unwrap_or(0);
    let err = str_at(sc, "/status/failureMessage");
    if status == "Down" || fails > 0 {
        let mut msg = format!(
            "connection {} ({fails} failed attempts)",
            if status.is_empty() { "?" } else { status }
        );
        if !err.is_empty() {
            msg.push_str(&format!(": {err}"));
        }
        return Some(msg);
    }
    let created = minutes_since(str_at(sc, "/metadata/creationTimestamp")).unwrap_or(0);
    if sc.pointer("/status/ready").and_then(Value::as_bool) != Some(true) && created > 10 {
        let mut msg = format!("not ready after {created}m");
        if !err.is_empty() {
            msg.push_str(&format!(": {err}"));
        }
        return Some(msg);
    }
    None
}

/// A Velero Schedule that is invalid, or whose last backup is more than two
/// intervals old (or that never backed up, a day after it was created).
pub fn stale_schedule(s: &Value) -> Option<String> {
    if s.pointer("/spec/paused").and_then(Value::as_bool) == Some(true) {
        return None;
    }
    let phase = str_at(s, "/status/phase");
    if phase == "FailedValidation" {
        let errs: Vec<&str> = s
            .pointer("/status/validationErrors")
            .and_then(Value::as_array)
            .map(|a| a.iter().filter_map(Value::as_str).collect())
            .unwrap_or_default();
        return Some(format!("FailedValidation: {}", errs.join("; ")));
    }
    let cron = str_at(s, "/spec/schedule");
    let interval = cron_interval_minutes(cron)?;
    let last = str_at(s, "/status/lastBackup");
    if last.is_empty() {
        let created = minutes_since(str_at(s, "/metadata/creationTimestamp"))?;
        return (created > interval.max(24 * 60)).then(|| {
            format!(
                "no backup yet, {}h after it was created ({cron})",
                created / 60
            )
        });
    }
    let since = minutes_since(last)?;
    (since > 2 * interval).then(|| {
        format!(
            "last backup {}h ago, schedule \"{cron}\" runs every {}",
            since / 60,
            human_minutes(interval)
        )
    })
}

fn human_minutes(m: i64) -> String {
    match m {
        m if m % (7 * 24 * 60) == 0 => format!("{}w", m / (7 * 24 * 60)),
        m if m % (24 * 60) == 0 => format!("{}d", m / (24 * 60)),
        m if m % 60 == 0 => format!("{}h", m / 60),
        m => format!("{m}m"),
    }
}

/// The longest gap between runs of a cron schedule, roughly: enough to tell a
/// stale backup from a recent one. Handles the forms Velero schedules use
/// (`@every 6h`, `@daily`, five-field cron with `*`, `*/n`, lists).
pub fn cron_interval_minutes(expr: &str) -> Option<i64> {
    let e = expr.trim();
    if let Some(d) = e.strip_prefix("@every ") {
        let mut total = 0i64;
        let mut num = String::new();
        for c in d.trim().chars() {
            if c.is_ascii_digit() {
                num.push(c);
            } else {
                let n: i64 = num.parse().ok()?;
                num.clear();
                total += match c {
                    'h' => n * 60,
                    'm' => n,
                    's' => 0,
                    _ => return None,
                };
            }
        }
        return (total > 0 && num.is_empty()).then_some(total);
    }
    match e {
        "@hourly" => return Some(60),
        "@daily" | "@midnight" => return Some(24 * 60),
        "@weekly" => return Some(7 * 24 * 60),
        "@monthly" => return Some(31 * 24 * 60),
        "@yearly" | "@annually" => return Some(366 * 24 * 60),
        _ => {}
    }
    let f: Vec<&str> = e.split_whitespace().collect();
    // Some tools put a seconds field first; Velero takes five fields.
    let f = if f.len() == 6 { &f[1..] } else { &f[..] };
    if f.len() != 5 {
        return None;
    }
    // How many times a field fires within its range; None for '*'.
    let count = |field: &str, range: i64| -> Option<i64> {
        if field == "*" || field == "?" {
            return None;
        }
        if let Some(step) = field.strip_prefix("*/") {
            let s: i64 = step.parse().ok()?;
            return Some((range / s.max(1)).max(1));
        }
        Some(field.split(',').count() as i64)
    };
    let (min, hour, dom, month, dow) = (f[0], f[1], f[2], f[3], f[4]);
    if month != "*" {
        return Some(366 * 24 * 60 / count(month, 12).unwrap_or(1));
    }
    if dom != "*" && dom != "?" {
        return Some(31 * 24 * 60 / count(dom, 31).unwrap_or(1));
    }
    if dow != "*" && dow != "?" {
        return Some(7 * 24 * 60 / count(dow, 7).unwrap_or(1));
    }
    if hour != "*" {
        return Some(24 * 60 / count(hour, 24).unwrap_or(1));
    }
    Some(60 / count(min, 60).unwrap_or(60))
}

/// A Flux object no controller has picked up: no Ready condition five minutes
/// after it was created, and not suspended. k0rdent runs Flux with a label
/// selector, so an object without that label is silently ignored.
pub fn never_reconciled(o: &Value) -> Option<String> {
    if ready(o).is_some() || o.pointer("/spec/suspend").and_then(Value::as_bool) == Some(true) {
        return None;
    }
    let mins = minutes_since(str_at(o, "/metadata/creationTimestamp"))?;
    if mins < 5 {
        return None;
    }
    let labelled = o
        .pointer("/metadata/labels/k0rdent.mirantis.com~1managed")
        .and_then(Value::as_str)
        == Some("true");
    let mut msg =
        format!("never reconciled: no status after {mins}m, so no Flux controller watches it");
    if !labelled {
        msg.push_str(". k0rdent's Flux only reconciles objects labelled k0rdent.mirantis.com/managed=true, and this one has no such label");
    }
    Some(msg)
}

/// A Deployment in a platform namespace (k0rdent, Sveltos, Flux, cert-manager,
/// MKE, ...) scaled to zero replicas, or None.
pub fn stopped_platform_deployment(d: &Value) -> Option<String> {
    let ns = str_at(d, "/metadata/namespace");
    if ns == "k0an" || !k0an_policy::PROTECTED_NAMESPACES.contains(&ns) {
        return None;
    }
    let replicas = d
        .pointer("/spec/replicas")
        .and_then(Value::as_i64)
        .unwrap_or(1);
    (replicas == 0).then(|| {
        "scaled to 0 replicas: this platform controller is stopped and reconciles nothing"
            .to_string()
    })
}

/// Why a pod is unhealthy, or None.
pub fn pod_problem(p: &Value) -> Option<String> {
    let phase = str_at(p, "/status/phase");
    let created = str_at(p, "/metadata/creationTimestamp");
    if phase == "Failed" {
        return Some(format!(
            "Failed: {} {}",
            str_at(p, "/status/reason"),
            str_at(p, "/status/message")
        ));
    }
    if phase == "Pending" && minutes_since(created).is_some_and(|m| m > 10) {
        let why = p
            .pointer("/status/conditions")
            .and_then(Value::as_array)
            .and_then(|cs| {
                cs.iter()
                    .find(|c| c.get("status").and_then(Value::as_str) == Some("False"))
            })
            .map(|c| format!("{} {}", str_at(c, "/reason"), str_at(c, "/message")))
            .unwrap_or_default();
        let waiting = container_waiting(p);
        return Some(
            format!("Pending for {}: {} {}", age(created), waiting, why)
                .trim()
                .to_string(),
        );
    }
    let waiting = container_waiting(p);
    if !waiting.is_empty() {
        return Some(waiting);
    }
    // A container that keeps exiting non-zero, between back-offs.
    if let Some(cs) = p
        .pointer("/status/containerStatuses")
        .and_then(Value::as_array)
    {
        for c in cs {
            let restarts = c.get("restartCount").and_then(Value::as_i64).unwrap_or(0);
            let ready = c.get("ready").and_then(Value::as_bool).unwrap_or(false);
            let term = c
                .pointer("/state/terminated")
                .or_else(|| c.pointer("/lastState/terminated"));
            let code = term
                .and_then(|t| t.get("exitCode"))
                .and_then(Value::as_i64)
                .unwrap_or(0);
            if !ready && (restarts >= 2 || code != 0) && (code != 0 || restarts >= 5) {
                return Some(format!(
                    "{} not ready, {restarts} restarts (last exit: {} {code})",
                    str_at(c, "/name"),
                    term.map(|t| str_at(t, "/reason")).unwrap_or("")
                ));
            }
        }
    }
    None
}

fn container_waiting(p: &Value) -> String {
    let mut out = vec![];
    for key in ["/status/initContainerStatuses", "/status/containerStatuses"] {
        if let Some(cs) = p.pointer(key).and_then(Value::as_array) {
            for c in cs {
                let reason = str_at(c, "/state/waiting/reason");
                if matches!(
                    reason,
                    "CrashLoopBackOff"
                        | "ImagePullBackOff"
                        | "ErrImagePull"
                        | "CreateContainerConfigError"
                        | "CreateContainerError"
                        | "InvalidImageName"
                        | "RunContainerError"
                ) {
                    let last = str_at(c, "/lastState/terminated/reason");
                    let code = c
                        .pointer("/lastState/terminated/exitCode")
                        .and_then(Value::as_i64);
                    let mut s = format!("{} {}", str_at(c, "/name"), reason);
                    if !last.is_empty() {
                        s.push_str(&format!(
                            " (last exit: {last}{})",
                            code.map(|x| format!(" {x}")).unwrap_or_default()
                        ));
                    }
                    let msg = str_at(c, "/state/waiting/message");
                    if !msg.is_empty() {
                        s.push_str(&format!(": {}", one_line(msg, 200)));
                    }
                    out.push(s);
                }
            }
        }
    }
    out.join("; ")
}

pub fn render(findings: &[Finding]) -> String {
    if findings.is_empty() {
        return "No problems found: k0rdent, clusters, services, Cluster API, Flux, certificates, backups, nodes and pods all look healthy (only installed products were checked).".into();
    }
    let crit = findings
        .iter()
        .filter(|f| f.severity == Severity::Critical)
        .count();
    let warn = findings
        .iter()
        .filter(|f| f.severity == Severity::Warning)
        .count();
    let rows: Vec<Vec<String>> = findings
        .iter()
        .take(MAX_ITEMS)
        .map(|f| {
            vec![
                format!("{:?}", f.severity).to_lowercase(),
                f.area.to_string(),
                f.object.clone(),
                f.since.clone(),
                f.message.clone(),
            ]
        })
        .collect();
    format!(
        "{} problems ({crit} critical, {warn} warning):\n{}{}",
        findings.len(),
        table(&["SEVERITY", "AREA", "OBJECT", "SINCE", "WHAT"], &rows),
        crate::output::more(findings.len())
    )
}

pub async fn sveltos_rows(
    t: &Target,
    ns: Option<&str>,
    cluster: Option<&str>,
    all: bool,
) -> Result<Vec<Vec<String>>, String> {
    let Some(items) = list(
        t,
        "clustersummaries.config.projectsveltos.io",
        ns,
        &ListParams::default(),
    )
    .await?
    else {
        return Ok(vec![]);
    };
    let mut rows = vec![];
    for cs in items {
        let cname = str_at(&cs, "/spec/clusterName");
        if cluster.is_some_and(|c| c != cname) {
            continue;
        }
        if let Some(fs) = cs
            .pointer("/status/featureSummaries")
            .and_then(Value::as_array)
        {
            for f in fs {
                let st = str_at(f, "/status");
                if !all && st == "Provisioned" {
                    continue;
                }
                rows.push(vec![
                    format!("{}/{}", str_at(&cs, "/spec/clusterNamespace"), cname),
                    str_at(&cs, "/metadata/name").to_string(),
                    str_at(f, "/featureID").to_string(),
                    st.to_string(),
                    f.get("consecutiveFailures")
                        .and_then(Value::as_i64)
                        .map(|x| x.to_string())
                        .unwrap_or_default(),
                    redact::text(&one_line(
                        &format!(
                            "{} {}",
                            str_at(f, "/failureReason"),
                            str_at(f, "/failureMessage")
                        ),
                        300,
                    )),
                ]);
            }
        }
    }
    Ok(rows)
}

pub async fn cert_rows(t: &Target, days: i64) -> Result<Vec<Vec<String>>, String> {
    let Some(items) = list(
        t,
        "certificates.cert-manager.io",
        None,
        &ListParams::default(),
    )
    .await?
    else {
        return Ok(vec![]);
    };
    let mut rows = vec![];
    for c in items {
        let not_after = str_at(&c, "/status/notAfter");
        let left = days_until(not_after);
        let rdy = ready(&c).unwrap_or(false);
        if rdy && left.is_none_or(|d| d > days) {
            continue;
        }
        rows.push(vec![
            str_at(&c, "/metadata/namespace").to_string(),
            str_at(&c, "/metadata/name").to_string(),
            if rdy { "True".into() } else { "False".into() },
            left.map(|d| format!("{d}d")).unwrap_or_else(|| "?".into()),
            not_after.to_string(),
            one_line(&bad_conditions(&c).join("; "), 200),
        ]);
    }
    rows.sort_by(|a, b| a[3].cmp(&b[3]));
    Ok(rows)
}

pub async fn clusterdeployment(t: &Target, ns: &str, name: &str) -> Result<String, String> {
    let api = t
        .api_for("clusterdeployments.k0rdent.mirantis.com", Some(ns))
        .ok_or("k0rdent is not installed on this cluster (no ClusterDeployment kind)")?;
    let cd = api
        .get(name)
        .await
        .map_err(|e| explain(&e, &format!("ClusterDeployment {ns}/{name}")))?;
    let cd = serde_json::to_value(&cd).unwrap_or_default();
    let mut out = vec![format!("ClusterDeployment {ns}/{name}")];
    let bad = bad_conditions(&cd);
    out.push(if bad.is_empty() {
        "conditions: all OK".into()
    } else {
        format!("conditions NOT OK:\n  - {}", bad.join("\n  - "))
    });

    let template = str_at(&cd, "/spec/template");
    let mut tline = format!("template: {template}");
    if let Some(ct) = t.api_for("clustertemplates.k0rdent.mirantis.com", Some(ns)) {
        match ct.get(template).await {
            Ok(o) => {
                let o = serde_json::to_value(&o).unwrap_or_default();
                let valid = o
                    .pointer("/status/valid")
                    .and_then(Value::as_bool)
                    .unwrap_or(false);
                tline.push_str(&format!(
                    " (valid={valid}, k8s {}, providers {}){}",
                    str_at(&o, "/status/k8sVersion"),
                    o.pointer("/status/providers")
                        .map(|p| p.to_string())
                        .unwrap_or_default(),
                    if valid {
                        String::new()
                    } else {
                        format!(" — {}", str_at(&o, "/status/validationError"))
                    }
                ));
            }
            Err(e) => tline.push_str(&format!(" — {}", explain(&e, "its ClusterTemplate"))),
        }
    }
    out.push(tline);
    out.push(format!(
        "available upgrades: {}",
        cd.pointer("/status/availableUpgrades")
            .and_then(Value::as_array)
            .map(|a| a
                .iter()
                .filter_map(Value::as_str)
                .collect::<Vec<_>>()
                .join(", "))
            .filter(|s| !s.is_empty())
            .unwrap_or_else(|| "none".into())
    ));
    if !str_at(&cd, "/status/k8sVersion").is_empty() {
        out.push(format!("kubernetes: {}", str_at(&cd, "/status/k8sVersion")));
    }

    let cred = str_at(&cd, "/spec/credential");
    if let Some(api) = t.api_for("credentials.k0rdent.mirantis.com", Some(ns)) {
        match api.get(cred).await {
            Ok(o) => {
                let o = serde_json::to_value(&o).unwrap_or_default();
                let ok = o
                    .pointer("/status/ready")
                    .and_then(Value::as_bool)
                    .unwrap_or(false);
                out.push(format!(
                    "credential: {cred} (ready={ok}){}",
                    if ok {
                        String::new()
                    } else {
                        format!(" — {}", bad_conditions(&o).join("; "))
                    }
                ));
            }
            Err(e) => out.push(format!(
                "credential: {cred} — {}",
                explain(&e, "its Credential")
            )),
        }
    }

    match cd.pointer("/status/services").and_then(Value::as_array) {
        Some(svcs) if !svcs.is_empty() => {
            let rows: Vec<Vec<String>> = svcs
                .iter()
                .map(|s| {
                    vec![
                        str_at(s, "/name").into(),
                        str_at(s, "/namespace").into(),
                        str_at(s, "/template").into(),
                        str_at(s, "/state").into(),
                        redact::text(&one_line(str_at(s, "/failureMessage"), 200)),
                    ]
                })
                .collect();
            out.push(format!(
                "services:\n{}",
                table(
                    &["SERVICE", "NAMESPACE", "TEMPLATE", "STATE", "FAILURE"],
                    &rows
                )
            ));
        }
        _ => out.push("services: none attached".into()),
    }

    if let Ok(rows) = sveltos_rows(t, Some(ns), Some(name), false).await
        && !rows.is_empty()
    {
        out.push(format!(
            "sveltos features not provisioned:\n{}",
            table(
                &[
                    "CLUSTER", "SUMMARY", "FEATURE", "STATUS", "FAILURES", "MESSAGE"
                ],
                &rows
            )
        ));
    }
    if let Ok(tree) = capi_tree(t, ns, name).await {
        out.push(tree);
    }
    Ok(out.join("\n"))
}

pub async fn capi_tree(t: &Target, ns: &str, name: &str) -> Result<String, String> {
    let capi = t
        .api_for("clusters.cluster.x-k8s.io", Some(ns))
        .ok_or("Cluster API is not installed on this cluster")?;
    let cluster = capi
        .get(name)
        .await
        .map_err(|e| explain(&e, &format!("CAPI Cluster {ns}/{name}")))?;
    let cluster = serde_json::to_value(&cluster).unwrap_or_default();
    let line = |label: String, v: &Value| -> String {
        let bad = bad_conditions(v);
        let phase = str_at(v, "/status/phase");
        let p = if phase.is_empty() {
            String::new()
        } else {
            format!(" [{phase}]")
        };
        if bad.is_empty() {
            format!("{label}{p}: OK")
        } else {
            format!("{label}{p}: {}", bad.join("; "))
        }
    };
    let mut out = vec!["Cluster API:".to_string(), format!("Cluster {ns}/{name}")];
    out[1] = line(format!("Cluster {ns}/{name}"), &cluster);
    if cluster.pointer("/spec/paused").and_then(Value::as_bool) == Some(true) {
        out.push("  ! spec.paused is true: nothing reconciles this cluster".into());
    }
    for (refp, label) in [
        ("/spec/controlPlaneRef", "control plane"),
        ("/spec/infrastructureRef", "infrastructure"),
    ] {
        if let Some(r) = cluster.pointer(refp) {
            let kind = str_at(r, "/kind");
            let rname = str_at(r, "/name");
            let group = str_at(r, "/apiGroup");
            let group = if group.is_empty() {
                str_at(r, "/apiVersion").split('/').next().unwrap_or("")
            } else {
                group
            };
            let plural = t
                .resolve(&format!("{kind}.{group}"))
                .map(|(ar, _)| ar.plural);
            match plural
                .ok()
                .and_then(|p| t.api_for(&format!("{p}.{group}"), Some(ns)))
            {
                Some(api) => match api.get(rname).await {
                    Ok(o) => out.push(format!(
                        "  ├ {}",
                        line(
                            format!("{label} {kind}/{rname}"),
                            &serde_json::to_value(&o).unwrap_or_default()
                        )
                    )),
                    Err(e) => {
                        out.push(format!("  ├ {label} {kind}/{rname}: {}", explain(&e, kind)))
                    }
                },
                None => out.push(format!("  ├ {label} {kind}/{rname}: kind not readable")),
            }
        }
    }
    let lp = ListParams::default().labels(&format!("cluster.x-k8s.io/cluster-name={name}"));
    if let Ok(Some(mds)) = list(t, "machinedeployments.cluster.x-k8s.io", Some(ns), &lp).await {
        for md in mds {
            let want = md
                .pointer("/spec/replicas")
                .and_then(Value::as_i64)
                .unwrap_or(0);
            let have = md
                .pointer("/status/readyReplicas")
                .and_then(Value::as_i64)
                .unwrap_or(0);
            out.push(format!(
                "  ├ {} ({have}/{want} ready)",
                line(
                    format!("MachineDeployment {}", str_at(&md, "/metadata/name")),
                    &md
                )
            ));
        }
    }
    if let Ok(Some(ms)) = list(t, "machines.cluster.x-k8s.io", Some(ns), &lp).await {
        for m in ms {
            let node = str_at(&m, "/status/nodeRef/name");
            let ver = str_at(&m, "/spec/version");
            out.push(format!(
                "  │  └ {}{}{}",
                line(format!("Machine {}", str_at(&m, "/metadata/name")), &m),
                if node.is_empty() {
                    " (no node yet)".to_string()
                } else {
                    format!(" node={node}")
                },
                if ver.is_empty() {
                    String::new()
                } else {
                    format!(" {ver}")
                }
            ));
        }
    }
    Ok(out.join("\n"))
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn cron_intervals() {
        for (e, m) in [
            ("0 1 * * *", 1440),
            ("0 */6 * * *", 360),
            ("*/15 * * * *", 15),
            ("30 * * * *", 60),
            ("0 2 * * 0", 7 * 1440),
            ("0 0 1 * *", 31 * 1440),
            ("0 3 * * 1,4", 7 * 1440 / 2),
            ("0 0 0 * * *", 1440),
            ("@daily", 1440),
            ("@every 6h", 360),
            ("@every 1h30m", 90),
        ] {
            assert_eq!(cron_interval_minutes(e), Some(m), "{e}");
        }
        assert_eq!(cron_interval_minutes("nonsense"), None);
        assert_eq!(cron_interval_minutes("@every x"), None);
    }

    #[test]
    fn velero_schedules() {
        let ago = |h: i64| (chrono::Utc::now() - chrono::Duration::hours(h)).to_rfc3339();
        let s = |sched: &str, last: Option<String>, created: String| {
            let mut v = json!({"metadata": {"name": "nightly", "namespace": "velero", "creationTimestamp": created},
                               "spec": {"schedule": sched}, "status": {"phase": "Enabled"}});
            if let Some(l) = last {
                v["status"]["lastBackup"] = json!(l);
            }
            v
        };
        assert!(stale_schedule(&s("0 1 * * *", Some(ago(20)), ago(100))).is_none());
        let why = stale_schedule(&s("0 1 * * *", Some(ago(72)), ago(100))).unwrap();
        assert!(
            why.contains("last backup 72h ago") && why.contains("every 1d"),
            "{why}"
        );
        assert!(stale_schedule(&s("0 1 * * *", None, ago(2))).is_none());
        assert!(
            stale_schedule(&s("0 1 * * *", None, ago(30)))
                .unwrap()
                .contains("no backup yet")
        );
        let mut bad = s("0 1 * * *", None, ago(1));
        bad["status"] = json!({"phase": "FailedValidation", "validationErrors": ["backup storage location 'default' not found"]});
        assert!(stale_schedule(&bad).unwrap().contains("not found"));
        let mut paused = s("0 1 * * *", Some(ago(500)), ago(600));
        paused["spec"]["paused"] = json!(true);
        assert!(stale_schedule(&paused).is_none());
    }

    #[test]
    fn sveltos_clusters() {
        let healthy = json!({"metadata": {"creationTimestamp": "2026-01-01T00:00:00Z"},
                             "status": {"connectionStatus": "Healthy", "connectionFailures": 0, "ready": true}});
        assert!(sveltos_cluster_problem(&healthy).is_none());
        let down = json!({"metadata": {"creationTimestamp": "2026-01-01T00:00:00Z"},
                          "status": {"connectionStatus": "Down", "connectionFailures": 4, "failureMessage": "dial tcp: i/o timeout"}});
        let why = sveltos_cluster_problem(&down).unwrap();
        assert!(
            why.contains("connection Down (4 failed attempts): dial tcp"),
            "{why}"
        );
        let never =
            json!({"metadata": {"creationTimestamp": "2026-01-01T00:00:00Z"}, "status": {}});
        assert!(
            sveltos_cluster_problem(&never)
                .unwrap()
                .starts_with("not ready after")
        );
        let mut paused = down.clone();
        paused["spec"] = json!({"paused": true});
        assert!(sveltos_cluster_problem(&paused).is_none());
    }

    #[test]
    fn unreadable_kinds() {
        let denied = unreadable_finding("schedules.velero.io", "permission denied reading schedules.velero.io: forbidden. k0an's identity lacks this right; report it, do not work around it.".into());
        assert_eq!(
            (denied.area, denied.object.as_str()),
            ("access", "read schedules.velero.io")
        );
        let down = unreadable_finding(
            "pods",
            "reading pods failed: HyperError: operation timed out".into(),
        );
        assert_eq!(down.area, "unreachable");
    }

    #[test]
    fn alert_objects() {
        let a = json!({"labels": {"alertname": "KubeAPIDown", "cluster": "prod-eu", "namespace": "kube-system"}});
        assert_eq!(alert_object(&a), "alert/KubeAPIDown prod-eu/kube-system");
        assert_eq!(
            alert_object(&json!({"labels": {"alertname": "Watchdog"}})),
            "alert/Watchdog"
        );
    }

    #[test]
    fn crashloop_pod_is_a_problem() {
        let p = json!({"metadata": {"creationTimestamp": "2026-01-01T00:00:00Z"}, "status": {"phase": "Running",
            "containerStatuses": [{"name": "app", "restartCount": 7, "ready": false,
              "state": {"waiting": {"reason": "CrashLoopBackOff", "message": "back-off"}},
              "lastState": {"terminated": {"reason": "Error", "exitCode": 1}}}]}});
        let why = pod_problem(&p).unwrap();
        assert!(why.contains("app CrashLoopBackOff"));
        assert!(why.contains("last exit: Error 1"));
    }

    #[test]
    fn healthy_pod_is_not_a_problem() {
        let p = json!({"metadata": {"creationTimestamp": "2026-01-01T00:00:00Z"}, "status": {"phase": "Running",
            "containerStatuses": [{"name": "app", "restartCount": 0, "ready": true, "state": {"running": {}}}]}});
        assert!(pod_problem(&p).is_none());
    }

    #[test]
    fn render_counts_severities() {
        let f = vec![
            Finding {
                severity: Severity::Critical,
                area: "node",
                object: "Node/a".into(),
                message: "Ready=False".into(),
                since: "3m".into(),
            },
            Finding {
                severity: Severity::Warning,
                area: "pod",
                object: "Pod/x/y".into(),
                message: "CrashLoopBackOff".into(),
                since: String::new(),
            },
        ];
        let r = render(&f);
        assert!(r.starts_with("2 problems (1 critical, 1 warning)"));
    }

    #[test]
    fn stopped_platform_deployments() {
        let d = |ns: &str, r: i64| serde_json::json!({"metadata": {"namespace": ns, "name": "c"}, "spec": {"replicas": r}});
        assert!(stopped_platform_deployment(&d("projectsveltos", 0)).is_some());
        assert!(stopped_platform_deployment(&d("kcm-system", 1)).is_none());
        assert!(stopped_platform_deployment(&d("payments", 0)).is_none());
        assert!(stopped_platform_deployment(&d("k0an", 0)).is_none());
    }

    #[test]
    fn flux_objects_never_reconciled() {
        let old = "2020-01-01T00:00:00Z";
        let o = serde_json::json!({"metadata": {"creationTimestamp": old}, "status": {"observedGeneration": -1}});
        assert!(
            never_reconciled(&o)
                .unwrap()
                .contains("k0rdent.mirantis.com/managed=true")
        );
        let labelled = serde_json::json!({"metadata": {"creationTimestamp": old, "labels": {"k0rdent.mirantis.com/managed": "true"}}});
        assert!(
            !never_reconciled(&labelled)
                .unwrap()
                .contains("no such label")
        );
        let ready = serde_json::json!({"metadata": {"creationTimestamp": old}, "status": {"conditions": [{"type": "Ready", "status": "True"}]}});
        assert!(never_reconciled(&ready).is_none());
        let suspended =
            serde_json::json!({"metadata": {"creationTimestamp": old}, "spec": {"suspend": true}});
        assert!(never_reconciled(&suspended).is_none());
    }
}
