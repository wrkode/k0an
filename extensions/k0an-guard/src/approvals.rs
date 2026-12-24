//! The approval gate for k0an's write tools, decided without a model.
//!
//! 1. A `*_check` tool returns a plan id (`k0an-plan-xxxxxxxx`): the guard
//!    remembers that the plan was offered in this conversation.
//! 2. The agent asks with `ask_questions`, the question's header being the plan
//!    id. Prism turns the person's answer into a message of theirs, one line per
//!    question: `1. k0an-plan-xxxxxxxx: Apply`. The guard sees it in
//!    `prompt-submit`, only from the person (never another agent, a task or a
//!    tool result), and records the approval.
//! 3. `apply_change` passes only with an approval of that plan, in that
//!    conversation, at most 30 minutes old, never from an unattended run; the
//!    approval is used up.

use std::sync::LazyLock;

use regex::Regex;

/// How long an approval or an offered plan stays good, in seconds.
pub const TTL: u64 = 30 * 60;

/// What the guard keeps, in Prism's per-extension store.
pub trait Store {
    fn get(&self, key: &str) -> Option<Vec<u8>>;
    fn set(&self, key: &str, value: &[u8]);
    fn delete(&self, key: &str);
    fn keys(&self, prefix: &str) -> Vec<String>;
}

static PLAN: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"k0an-plan-[0-9a-f]{8}").expect("plan pattern"));
static ANSWER: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r"(?m)^\s*\d+\.\s+(k0an-plan-[0-9a-f]{8}):\s*(.+?)\s*$").expect("answer pattern")
});

fn offered_key(conversation: &str, plan: &str) -> String {
    format!("offered:{conversation}:{plan}")
}

fn approved_key(conversation: &str, plan: &str) -> String {
    format!("approved:{conversation}:{plan}")
}

fn stamp(now: u64) -> Vec<u8> {
    now.to_string().into_bytes()
}

fn fresh(store: &dyn Store, key: &str, now: u64) -> bool {
    store
        .get(key)
        .and_then(|v| String::from_utf8(v).ok())
        .and_then(|s| s.parse::<u64>().ok())
        .is_some_and(|at| now.saturating_sub(at) <= TTL)
}

/// Removes what is past its time, so the store stays small.
fn sweep(store: &dyn Store, now: u64) {
    for prefix in ["offered:", "approved:"] {
        for key in store.keys(prefix) {
            if !fresh(store, &key, now) {
                store.delete(&key);
            }
        }
    }
}

/// Whether a tool is one of k0an's plan-making checks.
pub fn is_check(tool: &str) -> bool {
    tool.starts_with("k0an__") && tool.ends_with("_check")
}

/// Whether a tool carries out a plan.
pub fn is_apply(tool: &str) -> bool {
    tool == "apply_change" || tool.ends_with("__apply_change")
}

/// After a check: remember every plan its result offered.
pub fn offered(store: &dyn Store, conversation: &str, result: &str, now: u64) {
    if conversation.is_empty() {
        return;
    }
    sweep(store, now);
    for m in PLAN.find_iter(result) {
        store.set(&offered_key(conversation, m.as_str()), &stamp(now));
    }
}

/// A message from the person: record each plan they answered "Apply" to.
/// Returns the plans approved, for the context the model reads.
pub fn answered(store: &dyn Store, conversation: &str, text: &str, now: u64) -> Vec<String> {
    let mut approved = Vec::new();
    for c in ANSWER.captures_iter(text) {
        let plan = &c[1];
        let choice = c[2].trim().trim_end_matches('.');
        if !choice.eq_ignore_ascii_case("apply") {
            // "Don't apply", or anything else: take back an earlier approval.
            store.delete(&approved_key(conversation, plan));
            continue;
        }
        if fresh(store, &offered_key(conversation, plan), now) {
            store.set(&approved_key(conversation, plan), &stamp(now));
            approved.push(plan.to_string());
        }
    }
    approved
}

/// Before `apply_change`: pass with a fresh approval of the plan in this
/// conversation (and use it up), refuse otherwise.
pub fn may_apply(
    store: &dyn Store,
    conversation: &str,
    arguments: &str,
    unattended: bool,
    now: u64,
) -> Result<(), String> {
    if unattended {
        return Err("k0an guard: refused — changes are never applied in a heartbeat, scheduled task, goal or webhook run. Report the plan and recommend it for a person to approve.".into());
    }
    let plan = serde_json::from_str::<serde_json::Value>(arguments)
        .ok()
        .and_then(|a| {
            a.get("plan_id")
                .and_then(|p| p.as_str())
                .map(str::to_string)
        })
        .unwrap_or_default();
    let plan = plan.trim();
    if !PLAN.is_match(plan) || plan.len() != 18 {
        return Err(
            "k0an guard: refused — apply_change needs the plan_id a *_check tool returned.".into(),
        );
    }
    let key = approved_key(conversation, plan);
    if !fresh(store, &key, now) {
        return Err(format!(
            "k0an guard: refused — the person has not approved {plan} in this conversation (or the approval is older than 30 minutes). Ask with ask_questions: one question whose header is exactly {plan}, with the options \"Apply\" and \"Don't apply\"; apply only after they choose Apply."
        ));
    }
    store.delete(&key);
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::cell::RefCell;
    use std::collections::BTreeMap;

    #[derive(Default)]
    struct Mem(RefCell<BTreeMap<String, Vec<u8>>>);

    impl Store for Mem {
        fn get(&self, key: &str) -> Option<Vec<u8>> {
            self.0.borrow().get(key).cloned()
        }
        fn set(&self, key: &str, value: &[u8]) {
            self.0.borrow_mut().insert(key.into(), value.into());
        }
        fn delete(&self, key: &str) {
            self.0.borrow_mut().remove(key);
        }
        fn keys(&self, prefix: &str) -> Vec<String> {
            self.0
                .borrow()
                .keys()
                .filter(|k| k.starts_with(prefix))
                .cloned()
                .collect()
        }
    }

    const PLAN_ID: &str = "k0an-plan-3f9a2c1d";
    const ARGS: &str = r#"{"plan_id":"k0an-plan-3f9a2c1d"}"#;

    fn offered_plan(s: &Mem) {
        offered(
            s,
            "c1",
            "Plan k0an-plan-3f9a2c1d\nChange: restart Deployment a/b",
            1000,
        );
    }

    #[test]
    fn apply_needs_the_persons_apply_to_that_plan() {
        let s = Mem::default();
        offered_plan(&s);
        assert!(may_apply(&s, "c1", ARGS, false, 1001).is_err());
        let approved = answered(&s, "c1", "1. k0an-plan-3f9a2c1d: Apply", 1010);
        assert_eq!(approved, vec![PLAN_ID]);
        assert!(may_apply(&s, "c1", ARGS, false, 1020).is_ok());
        // Used up.
        assert!(may_apply(&s, "c1", ARGS, false, 1021).is_err());
    }

    #[test]
    fn dont_apply_or_another_answer_approves_nothing() {
        let s = Mem::default();
        offered_plan(&s);
        assert!(answered(&s, "c1", "1. k0an-plan-3f9a2c1d: Don't apply", 1010).is_empty());
        assert!(answered(&s, "c1", "1. k0an-plan-3f9a2c1d: apply it later", 1010).is_empty());
        assert!(may_apply(&s, "c1", ARGS, false, 1020).is_err());
    }

    #[test]
    fn a_plan_not_offered_here_or_too_old_is_not_approved() {
        let s = Mem::default();
        // Never offered in c1.
        assert!(answered(&s, "c1", "1. k0an-plan-3f9a2c1d: Apply", 1010).is_empty());
        offered_plan(&s);
        // Offered in c1, answered in c2.
        assert!(answered(&s, "c2", "1. k0an-plan-3f9a2c1d: Apply", 1010).is_empty());
        // Approved, then applied too late.
        answered(&s, "c1", "1. k0an-plan-3f9a2c1d: Apply", 1010);
        assert!(may_apply(&s, "c1", ARGS, false, 1010 + TTL + 1).is_err());
        // Approved in c1, applied from c2.
        offered_plan(&s);
        answered(&s, "c1", "1. k0an-plan-3f9a2c1d: Apply", 1010);
        assert!(may_apply(&s, "c2", ARGS, false, 1020).is_err());
    }

    #[test]
    fn never_in_an_unattended_run() {
        let s = Mem::default();
        offered_plan(&s);
        answered(&s, "c1", "1. k0an-plan-3f9a2c1d: Apply", 1010);
        assert!(may_apply(&s, "c1", ARGS, true, 1020).is_err());
    }

    #[test]
    fn an_answer_among_others_counts_and_old_entries_are_swept() {
        let s = Mem::default();
        offered_plan(&s);
        let text = "1. Which cluster? team-a\n2. k0an-plan-3f9a2c1d: Apply\n3. Notify Slack? No";
        assert_eq!(answered(&s, "c1", text, 1010), vec![PLAN_ID]);
        offered(&s, "c1", "nothing", 1010 + 2 * TTL);
        assert!(s.keys("").is_empty());
    }

    #[test]
    fn names() {
        assert!(is_check("k0an__cluster__restart_workload_check"));
        assert!(!is_check("shell_exec"));
        assert!(is_apply("k0an__cluster__apply_change"));
        assert!(!is_apply("k0an__cluster__apply_changes"));
    }
}
