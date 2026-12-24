//! k0an's PreToolUse hook (Agent Plugins 1.1.0), run by Prism before each tool call.
//!
//! Reads the event from stdin and prints `{"decision":"deny","reason":...}` to
//! refuse the call, or nothing to leave it to the agent's other checks. A hook
//! does not learn who started the turn, so it applies the rules that hold for
//! everyone; the k0an-guard extension adds the unattended-run rule.

use std::io::Read;

use k0an_policy::{Source, Verdict, check};
use serde_json::{Value, json};

fn main() {
    let mut input = String::new();
    if std::io::stdin().read_to_string(&mut input).is_err() {
        return;
    }
    let Ok(event) = serde_json::from_str::<Value>(&input) else {
        return;
    };
    if event.get("hook_event_name").and_then(Value::as_str) != Some("PreToolUse") {
        return;
    }
    let tool = event.get("tool_name").and_then(Value::as_str).unwrap_or("");
    let args = event
        .get("tool_input")
        .map(Value::to_string)
        .unwrap_or_else(|| "{}".into());
    if let Verdict::Refuse(reason) = check(tool, &args, Source::Person) {
        println!("{}", json!({ "decision": "deny", "reason": reason }));
    }
}
