//! A scripted "model" for end-to-end tests. The person's last message lists
//! the calls to make, one per line:
//!
//!     CALL k0an__cluster__list_problems {"context":"kind-k0an-mgmt"}
//!
//! It makes them in order, one per model turn (`$PLAN` in a call's arguments is
//! the last plan id a tool returned), then answers with one line per result:
//! `RESULT <tool> ok|error: <first 400 characters>`. Every other model call
//! (titles, summaries, classification) gets a short fixed answer. A heartbeat
//! turn also reads CALL lines from the system prompt, where Prism puts the
//! heartbeat's checks.

use prism_extension::llm::{
    ChatEvent, ChatRequest, ChatStream, Finish, FinishReason, Message, Part, Provider,
    ResponseFormat, Role, ToolCall, Usage,
};
use prism_extension::{Error, Extension};

struct Scripted;

fn usage() -> Usage {
    Usage {
        input_tokens: 1,
        output_tokens: 1,
        cache_read_tokens: 0,
        cache_write_tokens: 0,
        reasoning_tokens: 0,
    }
}

fn text_of(m: &Message) -> String {
    m.parts
        .iter()
        .filter_map(|p| match p {
            Part::Text(t) => Some(t.as_str()),
            _ => None,
        })
        .collect::<Vec<_>>()
        .join("\n")
}

fn plan_in(s: &str) -> Option<String> {
    let at = s.find("k0an-plan-")?;
    let id: String = s[at..].chars().take(18).collect();
    (id.len() == 18 && id[10..].chars().all(|c| c.is_ascii_hexdigit())).then_some(id)
}

fn reply(text: String, calls: Vec<ToolCall>) -> ChatStream {
    let mut events = Vec::new();
    if !text.is_empty() {
        events.push(Ok(ChatEvent::TextDelta(text)));
    }
    let reason = if calls.is_empty() {
        FinishReason::Stop
    } else {
        FinishReason::ToolCalls
    };
    events.extend(calls.into_iter().map(|c| Ok(ChatEvent::ToolCall(c))));
    events.push(Ok(ChatEvent::Finish(Finish {
        reason,
        usage: usage(),
    })));
    ChatStream::new(events.into_iter())
}

/// The next step for a conversation.
fn next(request: &ChatRequest) -> (String, Vec<ToolCall>) {
    if matches!(request.response_format, ResponseFormat::Json(_)) {
        return ("{}".into(), vec![]);
    }
    // The turn so far: everything after the model's last final answer (an
    // assistant message without tool calls). Prism may add a hook's context as
    // a message of its own after the person's, so read every user message of
    // the turn for CALL lines.
    let start = request
        .messages
        .iter()
        .rposition(|m| {
            m.role == Role::Assistant && !m.parts.iter().any(|p| matches!(p, Part::ToolCall(_)))
        })
        .map(|i| i + 1)
        .unwrap_or(0);
    let turn = &request.messages[start..];
    // A heartbeat's checks are in the system prompt, and its user message is
    // only "Perform your heartbeat check now.": read CALL lines from there too.
    let heartbeat = turn.iter().any(|m| {
        m.role == Role::User
            && text_of(m)
                .trim_start()
                .starts_with("Perform your heartbeat check now")
    });
    let script: Vec<(String, String)> = request
        .messages
        .iter()
        .filter(|m| m.role == Role::System && heartbeat)
        .chain(turn.iter().filter(|m| m.role == Role::User))
        .flat_map(|m| {
            text_of(m)
                .lines()
                .filter_map(|l| l.trim().strip_prefix("CALL ").map(str::to_string))
                .collect::<Vec<_>>()
        })
        .map(|rest| match rest.split_once(' ') {
            Some((tool, args)) => (tool.to_string(), args.trim().to_string()),
            None => (rest.to_string(), "{}".into()),
        })
        .collect();
    if script.is_empty() {
        return ("ok".into(), vec![]);
    }
    let results: Vec<(String, String, bool)> = turn
        .iter()
        .flat_map(|m| m.parts.iter())
        .filter_map(|p| match p {
            Part::ToolResult(r) => Some((r.name.clone(), r.output.clone(), r.is_error)),
            _ => None,
        })
        .collect();
    if results.len() < script.len() {
        let (tool, args) = &script[results.len()];
        let plan = results
            .iter()
            .rev()
            .find_map(|(_, out, _)| plan_in(out))
            .unwrap_or_default();
        return (
            String::new(),
            vec![ToolCall {
                id: format!("call-{}", results.len() + 1),
                name: tool.clone(),
                arguments: args.replace("$PLAN", &plan),
            }],
        );
    }
    let lines: Vec<String> = results
        .iter()
        .map(|(name, out, err)| {
            let out: String = out.chars().take(400).collect();
            format!(
                "RESULT {name} {}: {}",
                if *err { "error" } else { "ok" },
                out.replace('\n', " ")
            )
        })
        .collect();
    (lines.join("\n"), vec![])
}

impl Extension for Scripted {
    fn llm_providers() -> Vec<Provider> {
        vec![Provider {
            name: "scripted".into(),
            models: vec!["scripted-1".into()],
            default_model: "scripted-1".into(),
            classification_model: "scripted-1".into(),
        }]
    }

    fn chat(request: ChatRequest) -> Result<ChatStream, Error> {
        let (text, calls) = next(&request);
        Ok(reply(text, calls))
    }
}

prism_extension::export!(Scripted, name = "Scripted test model");
