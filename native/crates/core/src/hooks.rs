use serde_json::Value;
use stepbro_proto::{SessionInfo, Status};

pub const EVENTS: &[&str] = &[
    "SessionStart",
    "UserPromptSubmit",
    "PreToolUse",
    "PostToolUse",
    "PostToolUseFailure",
    "Notification",
    "Elicitation",
    "ElicitationResult",
    "Stop",
    "StopFailure",
    "PostModelSwitch",
    "SessionEnd",
];

const ATTENTION: &[&str] = &["permission_prompt", "agent_needs_input", "elicitation_dialog", "elicitation_url_dialog"];
const WORKING: &[&str] = &["UserPromptSubmit", "PreToolUse", "PostToolUse", "PostToolBatch", "PostToolUseFailure"];

fn text(payload: &Value, key: &str) -> Option<String> {
    payload.get(key).and_then(Value::as_str).filter(|s| !s.is_empty()).map(str::to_string)
}

fn one_line(text: &str) -> String {
    let joined = text.split_whitespace().collect::<Vec<_>>().join(" ");
    joined.chars().take(200).collect()
}

/// Applies one Claude Code hook to a session. Returns true when something visible changed.
/// The file an Edit, Write or NotebookEdit call touched.
fn edited_file(payload: &Value) -> Option<String> {
    let tool = payload.get("tool_name")?.as_str()?;
    if !matches!(tool, "Edit" | "Write" | "MultiEdit" | "NotebookEdit") {
        return None;
    }
    let input = payload.get("tool_input")?;
    input.get("file_path").or_else(|| input.get("notebook_path"))?.as_str().filter(|f| !f.is_empty()).map(str::to_string)
}

pub fn apply(info: &mut SessionInfo, name: &str, payload: &Value) -> bool {
    let before = (info.status, info.last_message.clone(), info.tool.clone(), info.changed_files.len());
    info.hooked = true;
    if name == "PostToolUse"
        && let Some(file) = edited_file(payload)
    {
        info.changed_files.retain(|f| f != &file);
        info.changed_files.push(file);
        let extra = info.changed_files.len().saturating_sub(200);
        info.changed_files.drain(..extra);
    }
    match name {
        "SessionStart" => info.status = Status::Idle,
        "Notification" => {
            let kind = text(payload, "notification_type").unwrap_or_default();
            if ATTENTION.contains(&kind.as_str()) {
                info.status = Status::NeedsYou;
                info.last_message = text(payload, "message").map(|m| one_line(&m));
            }
        }
        "PermissionRequest" => info.status = Status::NeedsYou,
        "Elicitation" => {
            info.status = Status::NeedsYou;
            let message = text(payload, "message");
            let server = text(payload, "mcp_server_name");
            info.last_message = message.map(|m| one_line(&server.map(|s| format!("{s}: {m}")).unwrap_or(m)));
        }
        "ElicitationResult" => {
            info.last_message = None;
            if info.status == Status::NeedsYou {
                info.status = if info.tool.is_some() { Status::Working } else { Status::Idle };
            }
        }
        "Stop" => {
            info.status = Status::Done;
            info.unread = true;
            info.tool = None;
            info.last_message = text(payload, "last_assistant_message").map(|m| one_line(&m));
        }
        "StopFailure" => {
            info.status = Status::Done;
            info.unread = true;
            let reason = text(payload, "error").or_else(|| text(payload, "reason")).unwrap_or_else(|| "Turn ended with an API error".into());
            info.last_message = Some(one_line(&reason));
        }
        "SessionEnd" => {
            info.status = Status::Idle;
            info.tool = None;
        }
        name if WORKING.contains(&name) => {
            info.status = Status::Working;
            match name {
                "PreToolUse" => info.tool = text(payload, "tool_name"),
                "UserPromptSubmit" => {
                    info.tool = None;
                    info.last_message = None;
                }
                _ => {}
            }
        }
        _ => {}
    }
    before != (info.status, info.last_message.clone(), info.tool.clone(), info.changed_files.len())
}
