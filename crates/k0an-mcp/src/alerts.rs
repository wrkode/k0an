//! Firing alerts from an Alertmanager (API v2): KOF's, or any other the team
//! runs. Read-only: k0an never silences or posts alerts.
//!
//!   K0AN_ALERTMANAGER_URL    default Alertmanager URL
//!   K0AN_ALERTMANAGER_TOKEN  a bearer token, if the Alertmanager needs one (on
//!                            MAP it can be a placeholder; it only travels in
//!                            the Authorization header)

use std::time::Duration;

use serde_json::Value;

use crate::output::table;
use crate::status::{age, one_line, str_at};

pub fn default_url() -> Option<String> {
    std::env::var("K0AN_ALERTMANAGER_URL")
        .ok()
        .filter(|u| !u.trim().is_empty())
}

/// Active alerts (not silenced, not inhibited). `matchers` are Alertmanager
/// filter matchers such as `severity="critical"`.
pub async fn active(url: &str, matchers: &[String]) -> Result<Vec<Value>, String> {
    let base = url.trim().trim_end_matches('/');
    if !base.starts_with("https://") && !base.starts_with("http://") {
        return Err("the Alertmanager url must start with https:// or http://".into());
    }
    let c = reqwest::Client::builder()
        .timeout(Duration::from_secs(10))
        .redirect(reqwest::redirect::Policy::none())
        .user_agent(concat!("k0an/", env!("CARGO_PKG_VERSION")))
        .build()
        .map_err(|e| e.to_string())?;
    let mut q: Vec<(&str, &str)> = vec![
        ("active", "true"),
        ("silenced", "false"),
        ("inhibited", "false"),
    ];
    for m in matchers {
        q.push(("filter", m.as_str()));
    }
    let mut r = c.get(format!("{base}/api/v2/alerts")).query(&q);
    if let Ok(t) = std::env::var("K0AN_ALERTMANAGER_TOKEN")
        && !t.trim().is_empty()
    {
        r = r.bearer_auth(t.trim());
    }
    let resp = r.send().await.map_err(|e| {
        if e.is_connect() || e.is_timeout() {
            format!("Alertmanager unreachable: {e}")
        } else {
            format!("Alertmanager request failed: {e}")
        }
    })?;
    if !resp.status().is_success() {
        return Err(format!("Alertmanager answered HTTP {}", resp.status()));
    }
    match resp.json::<Value>().await {
        Ok(Value::Array(a)) => Ok(a),
        Ok(_) => Err("Alertmanager answered something that is not a list of alerts".into()),
        Err(e) => Err(format!(
            "Alertmanager answered something that is not JSON: {e}"
        )),
    }
}

/// Turns `key=value` / `key!=value` / `key=~re` into Alertmanager matchers,
/// quoting the value.
pub fn matchers(given: &[String]) -> Result<Vec<String>, String> {
    let mut out = vec![];
    for g in given {
        let ops = ["!~", "=~", "!=", "="];
        let Some((i, op)) = ops
            .iter()
            .filter_map(|op| g.find(op).map(|i| (i, *op)))
            .min_by_key(|(i, op)| (*i, std::cmp::Reverse(op.len())))
        else {
            return Err(format!("{g:?} is not a matcher like severity=critical"));
        };
        let key = g[..i].trim();
        let val = g[i + op.len()..].trim().trim_matches('"');
        if key.is_empty() || !key.chars().all(|c| c.is_ascii_alphanumeric() || c == '_') {
            return Err(format!("{g:?}: label names are letters, digits and _"));
        }
        out.push(format!("{key}{op}\"{}\"", val.replace('"', "\\\"")));
    }
    Ok(out)
}

pub fn label<'a>(a: &'a Value, k: &str) -> &'a str {
    a.pointer(&format!("/labels/{k}"))
        .and_then(Value::as_str)
        .unwrap_or("")
}

/// Where an alert is: the cluster and namespace labels KOF and kube-prometheus
/// rules carry, when they are there.
pub fn place(a: &Value) -> String {
    let mut parts = vec![];
    for k in ["cluster", "clusterName", "namespace"] {
        let v = label(a, k);
        if !v.is_empty() && !parts.contains(&v) {
            parts.push(v);
        }
    }
    parts.join("/")
}

pub fn summary(a: &Value) -> String {
    for k in ["summary", "description", "message"] {
        let v = str_at(a, &format!("/annotations/{k}"));
        if !v.is_empty() {
            return one_line(v, 200);
        }
    }
    String::new()
}

pub fn render(alerts: &[Value]) -> String {
    if alerts.is_empty() {
        return "No active alerts.".into();
    }
    let mut sorted: Vec<&Value> = alerts.iter().collect();
    let rank = |a: &Value| match label(a, "severity") {
        "critical" => 0,
        "warning" => 1,
        _ => 2,
    };
    sorted.sort_by(|a, b| {
        rank(a)
            .cmp(&rank(b))
            .then(str_at(a, "/startsAt").cmp(str_at(b, "/startsAt")))
    });
    let rows: Vec<Vec<String>> = sorted
        .iter()
        .map(|a| {
            vec![
                label(a, "severity").to_string(),
                label(a, "alertname").to_string(),
                place(a),
                age(str_at(a, "/startsAt")),
                summary(a),
            ]
        })
        .collect();
    table(&["SEVERITY", "ALERT", "WHERE", "FIRING", "SUMMARY"], &rows)
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn matchers_are_quoted() {
        let m = matchers(&[
            "severity=critical".into(),
            "alertname!=\"Watchdog\"".into(),
            "namespace=~kcm-.*".into(),
        ])
        .unwrap();
        assert_eq!(
            m,
            vec![
                "severity=\"critical\"",
                "alertname!=\"Watchdog\"",
                "namespace=~\"kcm-.*\""
            ]
        );
        assert!(matchers(&["no operator".into()]).is_err());
        assert!(matchers(&["bad key=1".into()]).is_err());
    }

    #[test]
    fn renders_critical_first_with_place() {
        let a = vec![
            json!({"labels": {"alertname": "DiskSlow", "severity": "warning"}, "annotations": {}, "startsAt": "2026-12-24T00:00:00Z"}),
            json!({"labels": {"alertname": "KubeAPIDown", "severity": "critical", "cluster": "prod-eu", "namespace": "kube-system"},
                   "annotations": {"summary": "API server down"}, "startsAt": "2026-12-24T01:00:00Z"}),
        ];
        let out = render(&a);
        let crit = out.find("KubeAPIDown").unwrap();
        assert!(crit < out.find("DiskSlow").unwrap());
        assert!(out.contains("prod-eu/kube-system"));
        assert!(out.contains("API server down"));
        assert_eq!(render(&[]), "No active alerts.");
    }
}
