//! Removes credentials from text before it reaches the model.
//!
//! Ported from the k0rdent console's `internal/redaction` (the same patterns, so
//! k0an and the console agree on what counts as a secret). Pattern-based
//! redaction is best effort: the hard rule is that no tool reads Secrets.

use std::sync::LazyLock;

use regex::Regex;
use serde_json::Value;

pub const MASK: &str = "[redacted]";

static PATTERNS: LazyLock<Vec<Regex>> = LazyLock::new(|| {
    [
        // PEM blocks: certificates, private keys.
        r"(?s)-----BEGIN [A-Z0-9 ]+-----.*?(?:-----END [A-Z0-9 ]+-----|$)",
        // kubeconfig credential fields.
        r"(?i)\b(?:client-key-data|client-certificate-data|certificate-authority-data|token|id-token|refresh-token)\s*:\s*\S+",
        // HTTP auth headers.
        r"(?i)\b(?:authorization|x-api-key|cookie|set-cookie)\s*[:=]\s*[^\r\n]+",
        // key=value / key: value where the key names a secret.
        r#"(?i)["']?\b[\w.-]*(?:password|passwd|secret|token|api[_-]?key|access[_-]?key|private[_-]?key)[\w.-]*["']?\s*[:=]\s*(?:"[^"]*"|'[^']*'|\S+)"#,
        // JWTs.
        r"\beyJ[A-Za-z0-9_-]{8,}\.[A-Za-z0-9_-]{8,}\.[A-Za-z0-9_-]{8,}\b",
        // AWS access key ids.
        r"\b(?:AKIA|ASIA)[A-Z0-9]{16}\b",
        // Bearer tokens.
        r"(?i)\bbearer\s+[A-Za-z0-9._~+/=-]{16,}",
    ]
    .iter()
    .map(|p| Regex::new(p).expect("redaction pattern"))
    .collect()
});

/// Field names whose values are always masked in structured data.
static SECRET_FIELD: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(
        r"(?i)(password|passwd|secret|token|api[_-]?key|access[_-]?key|private[_-]?key|^client-key-data$|^client-certificate-data$|^certificate-authority-data$|^authorization$|^x-api-key$|^cookie$|^set-cookie$)",
    )
    .expect("secret field pattern")
});

/// Field names that only *reference* a secret (a name, not a value) stay visible,
/// so the agent can say which Secret a workload is missing.
fn is_reference_field(key: &str) -> bool {
    let k = key.to_ascii_lowercase();
    k.ends_with("ref")
        || k.ends_with("refs")
        || k.ends_with("name")
        || k == "secretname"
        || k == "imagepullsecrets"
        || k == "secrets"
}

/// Masks credentials in free text such as logs and messages.
pub fn text(input: &str) -> String {
    let mut out = input.to_string();
    for re in PATTERNS.iter() {
        out = re.replace_all(&out, MASK).into_owned();
    }
    out
}

/// Masks credential-named fields and credential-looking strings in a JSON value.
pub fn value(v: &mut Value) {
    match v {
        Value::Object(map) => {
            for (k, child) in map.iter_mut() {
                if SECRET_FIELD.is_match(k)
                    && !is_reference_field(k)
                    && !child.is_object()
                    && !child.is_array()
                {
                    if !child.is_null() {
                        *child = Value::String(MASK.into());
                    }
                } else {
                    value(child);
                }
            }
        }
        Value::Array(items) => items.iter_mut().for_each(value),
        Value::String(s) => {
            let red = text(s);
            if red != *s {
                *s = red;
            }
        }
        _ => {}
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn masks_pem_and_tokens_in_text() {
        let log = "starting\n-----BEGIN RSA PRIVATE KEY-----\nMIIE\n-----END RSA PRIVATE KEY-----\nAuthorization: Bearer abcdefghijklmnopqrstuvwxyz\npassword=hunter2 ok";
        let out = text(log);
        assert!(!out.contains("MIIE"));
        assert!(!out.contains("abcdefghijklmnop"));
        assert!(!out.contains("hunter2"));
        assert!(out.contains("starting"));
        assert!(out.ends_with("ok"));
    }

    #[test]
    fn masks_jwt_and_aws_keys() {
        let out =
            text("t=eyJhbGciOiJIUzI1.eyJzdWIiOiIxMjM0.SflKxwRJSMeKKF2Q key AKIAABCDEFGHIJKLMNOP");
        assert!(!out.contains("eyJhbGciOiJIUzI1"));
        assert!(!out.contains("AKIAABCDEFGHIJKLMNOP"));
    }

    #[test]
    fn masks_secret_fields_but_keeps_references() {
        let mut v = json!({
            "spec": {
                "password": "p", "apiKey": "k",
                "passwordSecretRef": {"name": "db-creds"},
                "tokenSecretName": "my-token",
                "values": {"auth": {"adminPassword": "x"}}
            },
            "message": "connect failed: token: abc123"
        });
        value(&mut v);
        assert_eq!(v["spec"]["password"], MASK);
        assert_eq!(v["spec"]["apiKey"], MASK);
        assert_eq!(v["spec"]["passwordSecretRef"]["name"], "db-creds");
        assert_eq!(v["spec"]["tokenSecretName"], "my-token");
        assert_eq!(v["spec"]["values"]["auth"]["adminPassword"], MASK);
        assert!(!v["message"].as_str().unwrap().contains("abc123"));
    }
}
