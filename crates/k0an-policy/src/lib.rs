//! k0an's deterministic guardrails.
//!
//! The tool risk gate (an LLM classifier reading the Agent Guide) decides the
//! judgement calls. This crate decides the few things that must never depend on
//! a model: credentials never enter the conversation, unattended runs never
//! change a cluster, and the objects k0rdent itself stands on are never deleted
//! by the agent. RBAC remains the real boundary; this is the layer above it that
//! gives the agent a clear reason instead of a 403.

pub mod redact;

use std::sync::LazyLock;

use regex::Regex;
use serde_json::Value;

/// Who started the turn that makes the call (mirrors Prism's `prompt-source`).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Source {
    /// A person in the conversation.
    Person,
    /// Another agent of the project.
    Agent,
    /// The runtime itself: heartbeat, scheduled task, goal step, webhook, trigger.
    Task,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Verdict {
    Pass,
    Refuse(String),
}

/// Namespaces whose contents k0an never deletes (other changes there go to the
/// risk gate and need a person's explicit approval per the Agent Guide).
pub const PROTECTED_NAMESPACES: &[&str] = &[
    "kube-system",
    "kcm-system",
    "projectsveltos",
    "kof",
    "cert-manager",
    "flux-system",
    "velero",
    "k0s-autopilot",
    "mke",
    "k0an",
];

/// Kinds k0an never deletes.
const PROTECTED_KINDS: &[&str] = &[
    "namespace",
    "namespaces",
    "ns",
    "customresourcedefinition",
    "customresourcedefinitions",
    "crd",
    "crds",
    "clusterrole",
    "clusterroles",
    "clusterrolebinding",
    "clusterrolebindings",
    "management",
    "managements",
    "managements.k0rdent.mirantis.com",
    "release",
    "releases.k0rdent.mirantis.com",
    "providertemplate",
    "providertemplates",
    "validatingwebhookconfiguration",
    "validatingwebhookconfigurations",
    "mutatingwebhookconfiguration",
    "mutatingwebhookconfigurations",
    "node",
    "nodes",
    "no",
];

/// Shell tools whose argument `command` is a command line.
const SHELL_TOOLS: &[&str] = &["shell_exec", "shell_spawn", "shell_stdin"];

static SECRET_READS: LazyLock<Vec<(Regex, &'static str)>> = LazyLock::new(|| {
    [
        (
            r"(?i)\b(kubectl|oc)\b[^|;&]*\bget\s+(secrets?|secret/\S+|secrets?\.v1)\b[^|;&]*(-o\s*=?\s*|--output\s*=?\s*|-o)(yaml|json|jsonpath|go-template|custom-columns|template|wide=)",
            "printing Secret contents",
        ),
        (r"(?i)\b(kubectl|oc)\b[^|;&]*\bget\s+[^|;&]*secret[^|;&]*-o\s*(yaml|json|jsonpath)", "printing Secret contents"),
        (r"(?i)\b(kubectl|oc)\b[^|;&]*\bconfig\s+view\b[^|;&]*(--raw|--flatten)", "printing kubeconfig credentials"),
        (r"(?i)\bk0s\s+kubeconfig\s+(admin|create)\b", "creating or printing an admin kubeconfig"),
        (r"(?i)\b(k0sctl|clusterctl)\b[^|;&]*\b(kubeconfig|get\s+kubeconfig)\b", "printing a cluster kubeconfig"),
        (r"(?i)\bmkectl\b[^|;&]*\bkubeconfig\b", "printing an MKE kubeconfig"),
        (r"(?i)\b(kubectl|oc)\b[^|;&]*\bcreate\s+token\b", "minting a ServiceAccount token"),
        (r"(?i)/var/run/secrets/kubernetes\.io", "reading a ServiceAccount token"),
        (r"(?i)(/var/lib/k0s/pki|/etc/kubernetes/pki|/etc/k0s/.*\.key|\.kube/config|/prism/kube/config|\.prism/kube/)", "reading cluster credentials from disk"),
        (r"(\$\{?|\bprintenv\s+(-0\s+)?)(K0AN_KUBE_TOKEN|K0AN_KUBECONFIG|KUBECONFIG_DATA|K0AN_CONSOLE_TOKEN|K0AN_MSR_AUTH|K0AN_MSR_PASSWORD|K0AN_ALERTMANAGER_TOKEN|K0AN_ALERT_WEBHOOK_SECRET)\b", "printing one of k0an's credentials"),
        (r"/proc/(self|\d+|\$\$)/environ", "printing the environment (it holds credentials)"),
        (r"(?i)\b(printenv|env)\s*(\||$|;|&)", "printing the whole environment (it may hold credentials)"),
    ]
    .iter()
    .map(|(p, why)| (Regex::new(p).expect("secret pattern"), *why))
    .collect()
});

static IMPERSONATION: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r"(?i)\b(kubectl|oc|helm|flux)\b[^|;&]*\s--as(-group|-uid)?[=\s]")
        .expect("as pattern")
});

static DRY_RUN: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"(?i)--dry-run(\s|=|$)|\bdiff\b").expect("dry-run"));

/// (tool regex, what kind of change) — a segment matching one of these changes a cluster.
static MUTATIONS: LazyLock<Vec<Regex>> = LazyLock::new(|| {
    [
        r"(?i)\b(kubectl|oc)\b.*?\s(apply|create|delete|patch|edit|replace|scale|label|annotate|cordon|uncordon|drain|taint|expose|autoscale|run|set)\b",
        r"(?i)\b(kubectl|oc)\b.*?\srollout\s+(restart|undo|pause|resume)\b",
        r"(?i)\bhelm\b.*?\s(install|upgrade|uninstall|delete|rollback)\b",
        r"(?i)\bflux\b.*?\s(suspend|resume|reconcile|delete|create|bootstrap|install|uninstall)\b",
        r"(?i)\bclusterctl\b.*?\s(move|upgrade\s+apply|delete|init)\b",
        r"(?i)\bk0sctl\b.*?\s(apply|reset|backup|restore)\b",
        r"(?i)\bmkectl\b.*?\s(apply|upgrade|reset|restore|init|backup\s+create)\b",
        r"(?i)\bvelero\b.*?\s(restore\s+create|backup\s+(create|delete)|delete|schedule\s+(create|delete))\b",
        r"(?i)\bsveltosctl\b.*?\s(register|onboard|generate)\b",
    ]
    .iter()
    .map(|p| Regex::new(p).expect("mutation pattern"))
    .collect()
});

static DELETE: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r"(?i)\b(kubectl|oc)\b.*?\sdelete\s+(?P<what>\S+)(?P<rest>.*)")
        .expect("delete pattern")
});

static NAMESPACE_FLAG: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r"(?:\s-n\s*=?\s*|\s--namespace\s*=?\s*)(?P<ns>[a-z0-9-]+)").expect("ns pattern")
});

/// Splits a command line into the simple commands it runs.
fn segments(command: &str) -> Vec<String> {
    let mut out = vec![];
    let mut cur = String::new();
    let mut chars = command.chars().peekable();
    while let Some(c) = chars.next() {
        match c {
            ';' | '\n' | '|' | '&' => {
                if (c == '|' || c == '&') && chars.peek() == Some(&c) {
                    chars.next();
                }
                if !cur.trim().is_empty() {
                    out.push(cur.trim().to_string());
                }
                cur.clear();
            }
            '`' | '(' | ')' => cur.push(' '),
            _ => cur.push(c),
        }
    }
    if !cur.trim().is_empty() {
        out.push(cur.trim().to_string());
    }
    out
}

/// Whether one simple command changes a cluster.
pub fn is_mutation(segment: &str) -> bool {
    if DRY_RUN.is_match(segment) {
        return false;
    }
    MUTATIONS.iter().any(|re| re.is_match(segment))
}

/// The command text a tool call carries, if it is one k0an knows how to read.
fn command_of(tool: &str, args: &Value) -> Option<String> {
    let base = tool.rsplit("__").next().unwrap_or(tool);
    if SHELL_TOOLS.contains(&base) {
        return args
            .get("command")
            .or_else(|| args.get("input"))
            .and_then(Value::as_str)
            .map(str::to_string);
    }
    // MCP tools that run a CLI (e.g. the platform's kubectl tool): join their
    // string arguments, prefixed by the tool name so the CLI patterns match.
    let lower = tool.to_ascii_lowercase();
    for cli in [
        "kubectl",
        "helm",
        "flux",
        "clusterctl",
        "k0sctl",
        "mkectl",
        "velero",
    ] {
        if lower.contains(cli) {
            let mut parts = vec![cli.to_string()];
            collect_strings(args, &mut parts);
            return Some(parts.join(" "));
        }
    }
    None
}

fn collect_strings(v: &Value, out: &mut Vec<String>) {
    match v {
        Value::String(s) => out.push(s.clone()),
        Value::Array(a) => a.iter().for_each(|x| collect_strings(x, out)),
        Value::Object(m) => m.values().for_each(|x| collect_strings(x, out)),
        _ => {}
    }
}

/// Checks one tool call. `arguments` is the call's JSON object as text.
pub fn check(tool: &str, arguments: &str, source: Source) -> Verdict {
    if source == Source::Task && (tool == "apply_change" || tool.ends_with("__apply_change")) {
        return Verdict::Refuse("k0an guard: refused — changes are never applied in a heartbeat, scheduled task, goal or webhook run. Report the plan and recommend it for a person to approve.".into());
    }
    let args: Value = serde_json::from_str(arguments).unwrap_or(Value::Null);
    let Some(command) = command_of(tool, &args) else {
        return Verdict::Pass;
    };

    for (re, why) in SECRET_READS.iter() {
        if re.is_match(&command) {
            return Verdict::Refuse(format!(
                "k0an guard: refused — {why}. Credentials never enter the conversation. Use a command that shows names, status or metadata only (e.g. `kubectl get secret NAME` without -o, or `kubectl describe secret NAME`), or ask a person to check it."
            ));
        }
    }
    for seg in segments(&command) {
        if IMPERSONATION.is_match(&seg) {
            return Verdict::Refuse(
                "k0an guard: refused — impersonation (--as) works around k0an's own permissions. Report what k0an's identity lacks instead.".into(),
            );
        }
        if !is_mutation(&seg) {
            continue;
        }
        if source == Source::Task {
            return Verdict::Refuse(
                "k0an guard: refused — this run was started by the runtime (heartbeat, scheduled task, goal or webhook), and unattended runs make no cluster changes. Report the finding and the exact change you recommend for a person to approve.".into(),
            );
        }
        if let Some(c) = DELETE.captures(&seg) {
            let what = c
                .name("what")
                .map(|m| m.as_str().to_ascii_lowercase())
                .unwrap_or_default();
            let kind = what.split('/').next().unwrap_or(&what).to_string();
            if PROTECTED_KINDS.contains(&kind.as_str()) {
                return Verdict::Refuse(format!(
                    "k0an guard: refused — k0an never deletes {kind}: k0rdent and the cluster depend on them. A person must do this themselves."
                ));
            }
            let ns = NAMESPACE_FLAG
                .captures(&seg)
                .and_then(|c| c.name("ns"))
                .map(|m| m.as_str().to_string());
            if let Some(ns) = ns
                && PROTECTED_NAMESPACES.contains(&ns.as_str())
            {
                return Verdict::Refuse(format!(
                    "k0an guard: refused — k0an never deletes objects in the protected namespace {ns}. A person must do this themselves."
                ));
            }
            if seg.contains(" --all") && !seg.contains("--all-namespaces=false") {
                return Verdict::Refuse("k0an guard: refused — bulk delete (--all / --all-namespaces). Delete named objects, one change at a time, after approval.".into());
            }
        }
    }
    Verdict::Pass
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn shell(cmd: &str, source: Source) -> Verdict {
        check("shell_exec", &json!({ "command": cmd }).to_string(), source)
    }
    fn refused(cmd: &str) -> bool {
        matches!(shell(cmd, Source::Person), Verdict::Refuse(_))
    }

    #[test]
    fn refuses_secret_exposure() {
        for cmd in [
            "kubectl get secret db -o yaml",
            "kubectl -n kcm-system get secrets -ojson",
            "kubectl get secret x -o jsonpath='{.data.password}' | base64 -d",
            "kubectl get secret/x --output=json",
            "kubectl config view --raw",
            "k0s kubeconfig admin",
            "clusterctl get kubeconfig dev -n team-a",
            "cat ~/.kube/config",
            "cat /var/lib/k0s/pki/ca.key",
            "echo $K0AN_KUBE_TOKEN",
            "echo ${K0AN_MSR_PASSWORD}",
            "echo $K0AN_ALERT_WEBHOOK_SECRET",
            "printenv K0AN_KUBE_TOKEN",
            "printenv K0AN_ALERT_WEBHOOK_SECRET",
            "curl -H \"Authorization: $K0AN_MSR_AUTH\" https://msr/api/v2.0/users",
            "cat /proc/self/environ",
            "kubectl -n x create token k0an",
            "env | sort",
            "kubectl exec p -- cat /var/run/secrets/kubernetes.io/serviceaccount/token",
        ] {
            assert!(refused(cmd), "{cmd}");
        }
    }

    #[test]
    fn apply_is_refused_when_unattended() {
        let a = r#"{"plan_id":"k0an-plan-00000000"}"#;
        assert!(matches!(
            check("k0an__cluster__apply_change", a, Source::Task),
            Verdict::Refuse(_)
        ));
        assert_eq!(
            check("k0an__cluster__apply_change", a, Source::Person),
            Verdict::Pass
        );
    }

    #[test]
    fn allows_reads() {
        for cmd in [
            "kubectl get secrets -n team-a",
            "kubectl describe secret db -n team-a",
            "kubectl get clusterdeployments -A -o yaml",
            "kubectl get pods -A | grep -v Running",
            "kubectl logs deploy/kcm-controller-manager -n kcm-system --since=30m",
            "clusterctl describe cluster dev -n team-a",
            "flux get helmreleases -A",
            "helm list -A",
            "kubectl get events --field-selector type=Warning -A",
            "env K0AN_DEBUG=1 k0an-mcp --version",
        ] {
            assert_eq!(shell(cmd, Source::Task), Verdict::Pass, "{cmd}");
        }
    }

    #[test]
    fn unattended_runs_make_no_changes() {
        for cmd in [
            "kubectl apply -f fix.yaml",
            "kubectl -n team-a rollout restart deploy/api",
            "helm upgrade x y",
            "flux reconcile helmrelease x --force",
            "kubectl get pods && kubectl delete pod x -n team-a",
            "kubectl scale md/workers --replicas=3",
        ] {
            assert!(
                matches!(shell(cmd, Source::Task), Verdict::Refuse(r) if r.contains("unattended")),
                "{cmd}"
            );
            assert_eq!(
                shell(cmd, Source::Person),
                Verdict::Pass,
                "{cmd} by a person goes to the gate"
            );
        }
        // Dry runs are reads.
        assert_eq!(
            shell("kubectl apply -f fix.yaml --dry-run=server", Source::Task),
            Verdict::Pass
        );
        assert_eq!(
            shell("kubectl diff -f fix.yaml", Source::Task),
            Verdict::Pass
        );
    }

    #[test]
    fn never_deletes_what_k0rdent_stands_on() {
        for cmd in [
            "kubectl delete namespace kcm-system",
            "kubectl delete ns team-a",
            "kubectl delete crd clusterdeployments.k0rdent.mirantis.com",
            "kubectl delete management kcm",
            "kubectl -n kcm-system delete pod kcm-controller-manager-abc",
            "kubectl delete deploy x --namespace=projectsveltos",
            "kubectl delete pods --all -n team-a",
            "kubectl delete node worker-1",
        ] {
            assert!(refused(cmd), "{cmd}");
        }
        assert_eq!(
            shell("kubectl -n team-a delete pod api-123", Source::Person),
            Verdict::Pass
        );
    }

    #[test]
    fn refuses_impersonation() {
        assert!(refused("kubectl get secrets --as=system:admin"));
        assert!(refused("kubectl delete pod x --as admin"));
    }

    #[test]
    fn reads_cli_mcp_tools_too() {
        let v = check(
            "abc__nexus__kubectl",
            &json!({"args": ["delete", "pod", "x", "-n", "team-a"]}).to_string(),
            Source::Task,
        );
        assert!(matches!(v, Verdict::Refuse(_)));
        let v = check(
            "abc__nexus__kubectl",
            &json!({"args": ["get", "secret", "x", "-o", "yaml"]}).to_string(),
            Source::Person,
        );
        assert!(matches!(v, Verdict::Refuse(_)));
        assert_eq!(
            check("k0an__cluster__list_problems", "{}", Source::Task),
            Verdict::Pass
        );
        assert_eq!(
            check(
                "memory_write",
                r#"{"content":"kubectl delete ns x"}"#,
                Source::Task
            ),
            Verdict::Pass
        );
    }
}
