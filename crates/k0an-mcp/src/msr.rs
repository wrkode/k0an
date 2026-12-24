//! Mirantis Secure Registry 4 (Harbor v2.0 API): health without credentials,
//! and with a read-only robot account the storage, quotas, replication, garbage
//! collection, job queues and replication endpoints.
//!
//! Credentials come from the environment and only ever travel in the
//! Authorization header: on MAP the value can be a `__nexus_cred:<id>__`
//! placeholder, which the platform swaps in headers only.
//!   K0AN_MSR_URL       default registry URL
//!   K0AN_MSR_AUTH      the whole Authorization value ("Basic …", or a placeholder)
//!   K0AN_MSR_USERNAME / K0AN_MSR_PASSWORD   a robot account, sent as Basic
//!   K0AN_MSR_CA_FILE   a PEM bundle to trust (a private CA)

use std::time::Duration;

use serde_json::Value;

use crate::output::table;
use crate::status::{age, one_line, str_at};

pub const SECTIONS: &[&str] = &[
    "health",
    "storage",
    "quotas",
    "replication",
    "gc",
    "jobs",
    "endpoints",
];

pub fn default_url() -> Option<String> {
    std::env::var("K0AN_MSR_URL")
        .ok()
        .filter(|u| !u.trim().is_empty())
}

fn authorization() -> Option<String> {
    if let Ok(a) = std::env::var("K0AN_MSR_AUTH")
        && !a.trim().is_empty()
    {
        return Some(a);
    }
    let user = std::env::var("K0AN_MSR_USERNAME").ok()?;
    let pass = std::env::var("K0AN_MSR_PASSWORD").ok()?;
    Some(format!("Basic {}", base64(&format!("{user}:{pass}"))))
}

fn base64(s: &str) -> String {
    const T: &[u8] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
    let b = s.as_bytes();
    let mut out = String::new();
    for chunk in b.chunks(3) {
        let n = (chunk[0] as u32) << 16
            | (*chunk.get(1).unwrap_or(&0) as u32) << 8
            | *chunk.get(2).unwrap_or(&0) as u32;
        for i in 0..4 {
            if i <= chunk.len() {
                out.push(T[(n >> (18 - 6 * i) & 63) as usize] as char);
            } else {
                out.push('=');
            }
        }
    }
    out
}

pub fn client() -> Result<reqwest::Client, String> {
    let mut b = reqwest::Client::builder()
        .timeout(Duration::from_secs(15))
        .redirect(reqwest::redirect::Policy::none())
        .user_agent(concat!("k0an/", env!("CARGO_PKG_VERSION")));
    if let Ok(path) = std::env::var("K0AN_MSR_CA_FILE")
        && !path.is_empty()
    {
        let pem = std::fs::read(&path).map_err(|e| format!("K0AN_MSR_CA_FILE {path}: {e}"))?;
        for cert in reqwest::Certificate::from_pem_bundle(&pem)
            .map_err(|e| format!("K0AN_MSR_CA_FILE {path}: {e}"))?
        {
            b = b.add_root_certificate(cert);
        }
    }
    b.build().map_err(|e| e.to_string())
}

pub fn base(url: &str) -> Result<String, String> {
    let base = url.trim().trim_end_matches('/').to_string();
    if !base.starts_with("https://") && !base.starts_with("http://") {
        return Err("url must start with https://".into());
    }
    Ok(base)
}

enum Got {
    Json(Value),
    Denied(u16),
    Failed(String),
}

async fn get(c: &reqwest::Client, base: &str, path: &str, auth: Option<&str>) -> Got {
    let mut r = c.get(format!("{base}/api/v2.0{path}"));
    if let Some(a) = auth {
        r = r.header(reqwest::header::AUTHORIZATION, a);
    }
    match r.send().await {
        Ok(resp) if resp.status().is_success() => match resp.json::<Value>().await {
            Ok(v) => Got::Json(v),
            Err(e) => Got::Failed(format!("not JSON: {e}")),
        },
        Ok(resp) if matches!(resp.status().as_u16(), 401 | 403) => {
            Got::Denied(resp.status().as_u16())
        }
        Ok(resp) => Got::Failed(format!("HTTP {}", resp.status())),
        Err(e) => Got::Failed(describe(&e)),
    }
}

fn describe(e: &reqwest::Error) -> String {
    let s = format!("{e:?}");
    if s.contains("certificate") || s.contains("Certificate") || s.contains("UnknownIssuer") {
        format!(
            "TLS failed: the certificate is not trusted from here ({e}). Set K0AN_MSR_CA_FILE for a private CA; nodes pulling with the same trust store fail with x509 errors too."
        )
    } else if e.is_connect() || e.is_timeout() {
        format!("unreachable: {e} (DNS, network policy or the registry is down)")
    } else {
        format!("request failed: {e}")
    }
}

fn gib(bytes: f64) -> String {
    if bytes < 0.0 {
        return "unlimited".into();
    }
    let g = bytes / 1024f64.powi(3);
    if g >= 1024.0 {
        format!("{:.1} TiB", g / 1024.0)
    } else {
        format!("{g:.1} GiB")
    }
}

fn num(v: &Value, ptr: &str) -> f64 {
    v.pointer(ptr).and_then(Value::as_f64).unwrap_or(0.0)
}

pub fn render_health(v: &Value) -> Vec<String> {
    let mut out = vec![format!("overall: {}", str_at(v, "/status"))];
    for c in v
        .get("components")
        .and_then(Value::as_array)
        .into_iter()
        .flatten()
    {
        let st = str_at(c, "/status");
        let err = str_at(c, "/error");
        out.push(format!(
            "  {} {}: {st}{}",
            if st == "healthy" { "✓" } else { "✗" },
            str_at(c, "/name"),
            if err.is_empty() {
                String::new()
            } else {
                format!(" — {}", one_line(err, 200))
            }
        ));
    }
    out
}

/// Storage of the registry's volume and in total; a problem above 85% used.
pub fn render_storage(volumes: Option<&Value>, stats: Option<&Value>) -> (Vec<String>, bool) {
    let mut out = Vec::new();
    let mut bad = false;
    if let Some(v) = volumes {
        for s in v
            .get("storage")
            .and_then(Value::as_array)
            .into_iter()
            .flatten()
        {
            let (total, free) = (num(s, "/total"), num(s, "/free"));
            if total > 0.0 {
                let used = 100.0 * (total - free) / total;
                bad |= used >= 85.0;
                out.push(format!(
                    "volume: {:.0}% used ({} free of {}){}",
                    used,
                    gib(free),
                    gib(total),
                    if used >= 85.0 {
                        " — PROBLEM: run garbage collection or grow the volume before pushes fail"
                    } else {
                        ""
                    }
                ));
            }
        }
    }
    if let Some(s) = stats {
        out.push(format!(
            "content: {} projects, {} repositories, {} stored",
            num(s, "/total_project_count"),
            num(s, "/total_repo_count"),
            gib(num(s, "/total_storage_consumption"))
        ));
    }
    (out, bad)
}

/// Projects at or above 80% of their storage quota.
pub fn render_quotas(quotas: &Value) -> (Vec<String>, bool) {
    let mut rows = Vec::new();
    for q in quotas.as_array().into_iter().flatten() {
        let hard = num(q, "/hard/storage");
        let used = num(q, "/used/storage");
        if hard > 0.0 && used / hard >= 0.8 {
            rows.push(vec![
                str_at(q, "/ref/name").to_string(),
                format!("{:.0}%", 100.0 * used / hard),
                gib(used),
                gib(hard),
            ]);
        }
    }
    if rows.is_empty() {
        return (vec!["no project is above 80% of its quota".into()], false);
    }
    (
        vec![table(&["PROJECT", "USED", "STORED", "QUOTA"], &rows)],
        true,
    )
}

/// The latest replication runs: every failure, and a count of the rest.
pub fn render_replication(executions: &Value, policies: Option<&Value>) -> (Vec<String>, bool) {
    let name_of = |id: &Value| {
        policies
            .and_then(Value::as_array)
            .and_then(|ps| ps.iter().find(|p| p.get("id") == Some(id)))
            .map(|p| str_at(p, "/name").to_string())
            .unwrap_or_else(|| format!("policy {id}"))
    };
    let runs: Vec<&Value> = executions.as_array().into_iter().flatten().collect();
    if runs.is_empty() {
        return (vec!["no replication runs".into()], false);
    }
    let failed: Vec<&&Value> = runs
        .iter()
        .filter(|r| matches!(str_at(r, "/status"), "Failed" | "Stopped"))
        .collect();
    let mut out = vec![format!(
        "last {} runs: {} failed, {} in progress, {} succeeded",
        runs.len(),
        failed.len(),
        runs.iter()
            .filter(|r| str_at(r, "/status") == "InProgress")
            .count(),
        runs.iter()
            .filter(|r| str_at(r, "/status") == "Succeed")
            .count()
    )];
    if !failed.is_empty() {
        let rows: Vec<Vec<String>> = failed
            .iter()
            .map(|r| {
                vec![
                    name_of(r.get("policy_id").unwrap_or(&Value::Null)),
                    str_at(r, "/status").to_string(),
                    age(str_at(r, "/start_time")),
                    format!("{}/{}", num(r, "/failed"), num(r, "/total")),
                    one_line(str_at(r, "/status_text"), 160),
                ]
            })
            .collect();
        out.push(table(
            &["POLICY", "STATUS", "STARTED", "FAILED TASKS", "MESSAGE"],
            &rows,
        ));
        out.push("Task logs: GET /api/v2.0/replication/executions/<id>/tasks, or the jobservice pod log.".into());
    }
    (out, !failed.is_empty())
}

/// Garbage collection: the schedule and the latest runs.
pub fn render_gc(history: &Value, schedule: Option<&Value>) -> (Vec<String>, bool) {
    let mut out = Vec::new();
    let sched = schedule
        .map(|s| {
            let t = str_at(s, "/schedule/type");
            let cron = str_at(s, "/schedule/cron");
            if t.is_empty() || t == "None" {
                "not scheduled".to_string()
            } else {
                format!("{t} {cron}").trim().to_string()
            }
        })
        .unwrap_or_else(|| "unknown".into());
    out.push(format!("schedule: {sched}"));
    let runs: Vec<&Value> = history.as_array().into_iter().flatten().collect();
    let bad;
    match runs.first() {
        None => {
            out.push("no garbage collection has run".into());
            bad = sched == "not scheduled";
        }
        Some(last) => {
            let st = str_at(last, "/job_status");
            bad = matches!(st, "Error" | "Stopped");
            out.push(format!(
                "last run: {st}, {} ago{}",
                age(str_at(last, "/creation_time")),
                if bad {
                    " — PROBLEM: read its log (GET /api/v2.0/system/gc/<id>/log)"
                } else {
                    ""
                }
            ));
            let failed = runs
                .iter()
                .filter(|r| matches!(str_at(r, "/job_status"), "Error" | "Stopped"))
                .count();
            if failed > 0 && runs.len() > 1 {
                out.push(format!("{failed} of the last {} runs failed", runs.len()));
            }
        }
    }
    (out, bad)
}

/// jobservice queues with a backlog or paused.
pub fn render_jobs(queues: &Value) -> (Vec<String>, bool) {
    let rows: Vec<Vec<String>> = queues
        .as_array()
        .into_iter()
        .flatten()
        .filter(|q| num(q, "/count") >= 100.0 || q.get("paused") == Some(&Value::Bool(true)))
        .map(|q| {
            vec![
                str_at(q, "/job_type").to_string(),
                num(q, "/count").to_string(),
                format!("{}s", num(q, "/latency")),
                if q.get("paused") == Some(&Value::Bool(true)) {
                    "yes".into()
                } else {
                    String::new()
                },
            ]
        })
        .collect();
    if rows.is_empty() {
        return (vec!["no job queue is backed up or paused".into()], false);
    }
    (
        vec![table(&["JOB TYPE", "PENDING", "LATENCY", "PAUSED"], &rows)],
        true,
    )
}

/// Replication endpoints (registries) that MSR reports unhealthy.
pub fn render_endpoints(registries: &Value) -> (Vec<String>, bool) {
    let all: Vec<&Value> = registries.as_array().into_iter().flatten().collect();
    let bad: Vec<Vec<String>> = all
        .iter()
        .filter(|r| {
            let s = str_at(r, "/status");
            !s.is_empty() && s != "healthy"
        })
        .map(|r| {
            vec![
                str_at(r, "/name").to_string(),
                str_at(r, "/type").to_string(),
                str_at(r, "/url").to_string(),
                str_at(r, "/status").to_string(),
            ]
        })
        .collect();
    if bad.is_empty() {
        return (
            vec![format!("{} endpoints, none unhealthy", all.len())],
            false,
        );
    }
    (
        vec![table(&["ENDPOINT", "TYPE", "URL", "STATUS"], &bad)],
        true,
    )
}

/// The whole report.
pub async fn status(url: &str, sections: &[String]) -> Result<String, String> {
    let base = base(url)?;
    let c = client()?;
    let auth = authorization();
    let want = |s: &str| sections.is_empty() || sections.iter().any(|x| x == s);
    let mut out = vec![format!("MSR {base}")];
    let mut problems = Vec::new();
    let mut denied = Vec::new();

    if want("health") {
        match get(&c, &base, "/health", None).await {
            Got::Json(v) => {
                if str_at(&v, "/status") != "healthy" {
                    problems.push("health");
                }
                out.extend(render_health(&v));
            }
            Got::Denied(code) => out.push(format!("health: HTTP {code}")),
            Got::Failed(e) => {
                out.push(format!("health: {e}"));
                return Ok(out.join("\n"));
            }
        }
        if let Got::Json(info) = get(&c, &base, "/systeminfo", auth.as_deref()).await {
            let v = str_at(&info, "/harbor_version");
            if !v.is_empty() {
                out.push(format!("version: {v}"));
            }
        }
    }

    let Some(auth) = auth else {
        out.push("\nStorage, quotas, replication, garbage collection and job queues need a read-only robot account: set K0AN_MSR_AUTH (or K0AN_MSR_USERNAME/K0AN_MSR_PASSWORD) for k0an. Never ask for it in the chat.".into());
        return Ok(out.join("\n"));
    };
    let a = Some(auth.as_str());

    macro_rules! section {
        ($name:literal, $title:literal, $body:expr) => {
            if want($name) {
                out.push(format!("\n{}:", $title));
                match $body {
                    Ok((lines, bad)) => {
                        if bad {
                            problems.push($name);
                        }
                        out.extend(lines);
                    }
                    Err(Got::Denied(code)) => {
                        denied.push($name);
                        out.push(format!("  not allowed (HTTP {code}) for this account"));
                    }
                    Err(Got::Failed(e)) => out.push(format!("  {e}")),
                    Err(Got::Json(_)) => {}
                }
            }
        };
    }
    let opt = |g: Got| match g {
        Got::Json(v) => Some(v),
        _ => None,
    };

    section!("storage", "Storage", {
        let vols = get(&c, &base, "/systeminfo/volumes", a).await;
        let stats = get(&c, &base, "/statistics", a).await;
        match (&vols, &stats) {
            (Got::Denied(code), Got::Denied(_)) => Err(Got::Denied(*code)),
            _ => Ok(render_storage(opt(vols).as_ref(), opt(stats).as_ref())),
        }
    });
    section!("quotas", "Project quotas", {
        match get(&c, &base, "/quotas?page_size=100", a).await {
            Got::Json(v) => Ok(render_quotas(&v)),
            other => Err(other),
        }
    });
    section!("replication", "Replication", {
        match get(
            &c,
            &base,
            "/replication/executions?page_size=20&sort=-start_time",
            a,
        )
        .await
        {
            Got::Json(v) => {
                let policies = opt(get(&c, &base, "/replication/policies?page_size=100", a).await);
                Ok(render_replication(&v, policies.as_ref()))
            }
            other => Err(other),
        }
    });
    section!("gc", "Garbage collection", {
        match get(&c, &base, "/system/gc?page_size=5&sort=-creation_time", a).await {
            Got::Json(v) => {
                let sched = opt(get(&c, &base, "/system/gc/schedule", a).await);
                Ok(render_gc(&v, sched.as_ref()))
            }
            other => Err(other),
        }
    });
    section!("jobs", "Job queues", {
        match get(&c, &base, "/jobservice/queues", a).await {
            Got::Json(v) => Ok(render_jobs(&v)),
            other => Err(other),
        }
    });
    section!("endpoints", "Replication endpoints", {
        match get(&c, &base, "/registries?page_size=100", a).await {
            Got::Json(v) => Ok(render_endpoints(&v)),
            other => Err(other),
        }
    });

    out.insert(
        1,
        if problems.is_empty() {
            "summary: no problems found".to_string()
        } else {
            format!("summary: problems in {}", problems.join(", "))
        },
    );
    if !denied.is_empty() {
        out.push(format!(
            "\nThe account may not read {}: give the robot account system-level read access (or skip these sections).",
            denied.join(", ")
        ));
    }
    Ok(out.join("\n"))
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn storage_above_85_percent_is_a_problem() {
        let vols =
            json!({"storage": [{"total": 100.0 * 1073741824.0, "free": 10.0 * 1073741824.0}]});
        let (lines, bad) = render_storage(Some(&vols), None);
        assert!(bad);
        assert!(lines[0].starts_with("volume: 90% used (10.0 GiB free of 100.0 GiB)"));
        let ok = json!({"storage": [{"total": 100.0, "free": 50.0}]});
        assert!(!render_storage(Some(&ok), None).1);
    }

    #[test]
    fn quotas_report_projects_near_their_limit() {
        let q = json!([
            {"ref": {"name": "team-a"}, "hard": {"storage": 100}, "used": {"storage": 95}},
            {"ref": {"name": "team-b"}, "hard": {"storage": -1}, "used": {"storage": 95}},
            {"ref": {"name": "team-c"}, "hard": {"storage": 100}, "used": {"storage": 10}}
        ]);
        let (lines, bad) = render_quotas(&q);
        assert!(bad);
        assert!(lines[0].contains("team-a") && lines[0].contains("95%"));
        assert!(!lines[0].contains("team-b") && !lines[0].contains("team-c"));
    }

    #[test]
    fn failed_replications_are_listed_with_their_policy() {
        let ex = json!([
            {"id": 9, "policy_id": 2, "status": "Failed", "start_time": "2026-12-23T10:00:00Z", "failed": 3, "total": 10, "status_text": "pull image failed: unauthorized"},
            {"id": 8, "policy_id": 1, "status": "Succeed", "start_time": "2026-12-23T09:00:00Z"}
        ]);
        let pol = json!([{"id": 1, "name": "to-dr"}, {"id": 2, "name": "from-hub"}]);
        let (lines, bad) = render_replication(&ex, Some(&pol));
        assert!(bad);
        assert!(lines[0].contains("1 failed") && lines[0].contains("1 succeeded"));
        assert!(lines[1].contains("from-hub") && lines[1].contains("unauthorized"));
    }

    #[test]
    fn a_failed_gc_or_none_scheduled_is_a_problem() {
        let (lines, bad) = render_gc(
            &json!([{"id": 4, "job_status": "Error", "creation_time": "2026-12-22T00:00:00Z"}]),
            Some(&json!({"schedule": {"type": "Daily", "cron": "0 0 0 * * *"}})),
        );
        assert!(bad);
        assert!(lines[0].contains("Daily"));
        assert!(lines[1].contains("Error"));
        let (_, bad) = render_gc(&json!([]), Some(&json!({"schedule": {"type": "None"}})));
        assert!(bad);
    }

    #[test]
    fn backed_up_queues_and_unhealthy_endpoints() {
        let (l, bad) = render_jobs(&json!([
            {"job_type": "REPLICATION", "count": 500, "latency": 900, "paused": false},
            {"job_type": "GARBAGE_COLLECTION", "count": 0, "latency": 0, "paused": false}
        ]));
        assert!(bad && l[0].contains("REPLICATION") && !l[0].contains("GARBAGE"));
        let (l, bad) = render_endpoints(&json!([
            {"name": "dr", "type": "harbor", "url": "https://dr.example.test", "status": "unhealthy"},
            {"name": "hub", "type": "docker-hub", "url": "https://hub.docker.com", "status": "healthy"}
        ]));
        assert!(bad && l[0].contains("dr.example.test") && !l[0].contains("docker-hub"));
    }

    #[test]
    fn basic_auth_is_base64() {
        assert_eq!(base64("robot$k0an:pw"), "cm9ib3QkazBhbjpwdw==");
        assert_eq!(base64("ab"), "YWI=");
    }
}
