//! Reading status from any Kubernetes object, the way every product here writes it.

use chrono::{DateTime, Utc};
use serde_json::Value;

/// Conditions that are not as they should be: `status != True`, except kinds of
/// condition where True is the bad state (pressure, Stalled, Degraded, ...).
pub fn bad_conditions(obj: &Value) -> Vec<String> {
    let Some(conds) = obj.pointer("/status/conditions").and_then(Value::as_array) else {
        return vec![];
    };
    conds
        .iter()
        .filter_map(|c| {
            let t = c.get("type")?.as_str()?;
            if is_activity_condition(t) {
                return None;
            }
            let s = c.get("status").and_then(Value::as_str).unwrap_or("Unknown");
            let negative = is_negative_condition(t);
            let bad = if negative { s == "True" } else { s != "True" };
            if !bad {
                return None;
            }
            let msg = c
                .get("message")
                .and_then(Value::as_str)
                .unwrap_or("")
                .trim();
            let reason = c.get("reason").and_then(Value::as_str).unwrap_or("");
            let since = c
                .get("lastTransitionTime")
                .and_then(Value::as_str)
                .map(age)
                .unwrap_or_default();
            let mut out = format!("{t}={s}");
            if !reason.is_empty() {
                out.push_str(&format!(" ({reason})"));
            }
            if !msg.is_empty() {
                out.push_str(&format!(": {}", one_line(msg, 300)));
            }
            if !since.is_empty() {
                out.push_str(&format!(" [{since}]"));
            }
            Some(out)
        })
        .collect()
}

/// Conditions that describe ongoing activity (Cluster API v1beta2, Flux): either
/// value is normal, so they are never a finding by themselves.
pub fn is_activity_condition(t: &str) -> bool {
    matches!(
        t,
        "Reconciling" | "RollingOut" | "ScalingUp" | "ScalingDown" | "Remediating" | "Updating"
    )
}

pub fn is_negative_condition(t: &str) -> bool {
    matches!(
        t,
        "MemoryPressure"
            | "DiskPressure"
            | "PIDPressure"
            | "NetworkUnavailable"
            | "Stalled"
            | "Degraded"
            | "Paused"
            | "Deleting"
    )
}

/// Whether the object reports Ready (or has no Ready condition at all).
pub fn ready(obj: &Value) -> Option<bool> {
    let conds = obj
        .pointer("/status/conditions")
        .and_then(Value::as_array)?;
    conds
        .iter()
        .find(|c| c.get("type").and_then(Value::as_str) == Some("Ready"))
        .map(|c| c.get("status").and_then(Value::as_str) == Some("True"))
}

/// "3h", "2d" since an RFC 3339 timestamp.
pub fn age(ts: &str) -> String {
    let Ok(t) = DateTime::parse_from_rfc3339(ts) else {
        return String::new();
    };
    let d = Utc::now().signed_duration_since(t.with_timezone(&Utc));
    let s = d.num_seconds();
    if s < 0 {
        "future".into()
    } else if s < 120 {
        format!("{s}s")
    } else if s < 7200 {
        format!("{}m", s / 60)
    } else if s < 172_800 {
        format!("{}h", s / 3600)
    } else {
        format!("{}d", s / 86_400)
    }
}

pub fn minutes_since(ts: &str) -> Option<i64> {
    let t = DateTime::parse_from_rfc3339(ts).ok()?;
    Some(
        Utc::now()
            .signed_duration_since(t.with_timezone(&Utc))
            .num_minutes(),
    )
}

pub fn days_until(ts: &str) -> Option<i64> {
    let t = DateTime::parse_from_rfc3339(ts).ok()?;
    Some(
        t.with_timezone(&Utc)
            .signed_duration_since(Utc::now())
            .num_days(),
    )
}

pub fn one_line(s: &str, max: usize) -> String {
    let flat: String = s.split_whitespace().collect::<Vec<_>>().join(" ");
    if flat.chars().count() > max {
        format!("{}…", flat.chars().take(max).collect::<String>())
    } else {
        flat
    }
}

pub fn str_at<'a>(v: &'a Value, ptr: &str) -> &'a str {
    v.pointer(ptr).and_then(Value::as_str).unwrap_or("")
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn finds_false_ready_and_true_pressure() {
        let o = json!({"status": {"conditions": [
            {"type": "Ready", "status": "False", "reason": "X", "message": "template invalid"},
            {"type": "MemoryPressure", "status": "True"},
            {"type": "DiskPressure", "status": "False"},
            {"type": "Available", "status": "True"}
        ]}});
        let bad = bad_conditions(&o);
        assert_eq!(bad.len(), 2);
        assert!(bad[0].starts_with("Ready=False (X): template invalid"));
        assert!(bad[1].starts_with("MemoryPressure=True"));
        assert_eq!(ready(&o), Some(false));
    }

    #[test]
    fn one_line_flattens_and_cuts() {
        assert_eq!(one_line("a\n  b", 10), "a b");
        assert_eq!(one_line("abcdef", 3), "abc…");
    }
}
