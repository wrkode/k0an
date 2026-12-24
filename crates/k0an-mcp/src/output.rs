//! Shapes tool results: bounded size, no noise, no credentials.

use serde_json::Value;

/// A tool result is cut at this many bytes (the console's limit), so one large
/// object cannot crowd out the conversation. Prism caps results at 30k chars.
pub const MAX_BYTES: usize = 24 * 1024;
/// Lists stop at this many rows; the result says how many were left out.
pub const MAX_ITEMS: usize = 50;

/// Cuts `s` to `MAX_BYTES` on a char boundary and says so.
pub fn bounded(s: String) -> String {
    if s.len() <= MAX_BYTES {
        return s;
    }
    let mut end = MAX_BYTES;
    while !s.is_char_boundary(end) {
        end -= 1;
    }
    let cut = s[..end].rfind('\n').unwrap_or(end);
    format!(
        "{}\n… [cut: {} of {} bytes shown; narrow the request, e.g. a namespace, a name or fewer lines]",
        &s[..cut],
        cut,
        s.len()
    )
}

/// Removes fields that carry no diagnostic value and much noise.
pub fn strip_noise(obj: &mut Value) {
    if let Some(meta) = obj.get_mut("metadata").and_then(Value::as_object_mut) {
        meta.remove("managedFields");
        meta.remove("uid");
        meta.remove("selfLink");
        if let Some(ann) = meta.get_mut("annotations").and_then(Value::as_object_mut) {
            ann.remove("kubectl.kubernetes.io/last-applied-configuration");
            ann.retain(|k, _| !k.starts_with("meta.helm.sh/") || k == "meta.helm.sh/release-name");
            if ann.is_empty() {
                meta.remove("annotations");
            }
        }
    }
}

/// Removes null fields, recursively.
pub fn drop_nulls(v: &mut Value) {
    match v {
        Value::Object(m) => {
            m.retain(|_, c| !c.is_null());
            m.values_mut().for_each(drop_nulls);
        }
        Value::Array(a) => a.iter_mut().for_each(drop_nulls),
        _ => {}
    }
}

/// Renders a JSON value as YAML for the model (more compact than JSON).
pub fn yaml(v: &Value) -> String {
    serde_yaml::to_string(v).unwrap_or_else(|_| v.to_string())
}

/// A plain text table with aligned columns.
pub fn table(headers: &[&str], rows: &[Vec<String>]) -> String {
    let mut widths: Vec<usize> = headers.iter().map(|h| h.len()).collect();
    for r in rows {
        for (i, c) in r.iter().enumerate() {
            if i < widths.len() {
                widths[i] = widths[i].max(c.chars().count().min(80));
            }
        }
    }
    let line = |cells: Vec<String>| {
        cells
            .iter()
            .enumerate()
            .map(|(i, c)| {
                let c: String = c.chars().take(200).collect();
                if i + 1 == cells.len() {
                    c
                } else {
                    format!("{:w$}", c, w = widths[i])
                }
            })
            .collect::<Vec<_>>()
            .join("  ")
            .trim_end()
            .to_string()
    };
    let mut out = vec![line(headers.iter().map(|h| h.to_string()).collect())];
    out.extend(rows.iter().map(|r| line(r.clone())));
    out.join("\n")
}

/// "N more not shown" when a list was cut at `MAX_ITEMS`.
pub fn more(total: usize) -> String {
    if total > MAX_ITEMS {
        format!(
            "\n… {} more not shown (filter by namespace or label to see them)",
            total - MAX_ITEMS
        )
    } else {
        String::new()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn bounded_cuts_long_text_on_a_line() {
        let s = "line\n".repeat(10_000);
        let out = bounded(s);
        assert!(out.len() < MAX_BYTES + 200);
        assert!(out.contains("[cut:"));
    }

    #[test]
    fn strip_noise_removes_managed_fields_and_last_applied() {
        let mut o = json!({"metadata": {"name": "a", "managedFields": [1],
            "annotations": {"kubectl.kubernetes.io/last-applied-configuration": "{}"}}});
        strip_noise(&mut o);
        assert_eq!(o, json!({"metadata": {"name": "a"}}));
    }

    #[test]
    fn table_aligns_columns() {
        let t = table(
            &["A", "B"],
            &[
                vec!["x".into(), "y".into()],
                vec!["long".into(), "z".into()],
            ],
        );
        assert_eq!(t, "A     B\nx     y\nlong  z");
    }
}
