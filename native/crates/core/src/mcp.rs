use serde_json::{Value, json};
use stepbro_proto::{SessionInfo, Status, VERSION};

use crate::core;

const TARGET: &str = "A ref from the page outline (e12: the surest), a CSS selector, or text=… for the visible text of a link, button or other element (a partial match will do).";

const INSTRUCTIONS: &str = "You are running inside stepbro terminal, next to other sessions, and this server lets you work with them. \
Sessions are terminals: list_sessions shows them, read_screen shows what is on one, send_to_session types into one as if the user had. \
Agents talk to each other with report: a message you send shows up in the other agent's conversation as soon as it is free. \
To delegate, send_to_session the task and end your turn; the answer arrives in your conversation as a message. \
When someone hands you work, report back to them when you finish. \
The person's notes are kept here too: when they ask you to note, write down, remember or keep something (in Spanish: anota, apunta, guárdame, acuérdate), call save_note right away with the note in their own words.";

fn short(id: &str) -> &str {
    &id[..id.len().min(8)]
}

fn agent_of(info: &SessionInfo) -> &str {
    &info.preset
}

fn label(info: &SessionInfo) -> String {
    info.name.clone().or_else(|| info.title.clone()).filter(|t| !t.is_empty()).unwrap_or_else(|| "(untitled)".into())
}

fn status_word(status: Status) -> &'static str {
    match status {
        Status::Idle => "idle",
        Status::Working => "working",
        Status::NeedsYou => "attention",
        Status::Done => "done",
    }
}

fn line(info: &SessionInfo) -> String {
    format!("[{}] {} — {}, {}, {}", short(&info.id), label(info), agent_of(info), status_word(info.status), info.project.display())
}

pub fn pick(sessions: &[SessionInfo], query: &str, me: &str) -> Option<SessionInfo> {
    let q = query.trim().to_lowercase();
    if q.is_empty() {
        return None;
    }
    let others: Vec<&SessionInfo> = sessions.iter().filter(|s| s.id != me).collect();
    let best = |list: Vec<&SessionInfo>| list.into_iter().max_by_key(|s| s.last_output_ms.max(s.created_ms)).cloned();
    let by_id: Vec<_> = others.iter().copied().filter(|s| s.id.to_lowercase().starts_with(&q)).collect();
    if !by_id.is_empty() {
        return best(by_id);
    }
    let by_agent: Vec<_> = others.iter().copied().filter(|s| agent_of(s).to_lowercase() == q).collect();
    if !by_agent.is_empty() {
        return best(by_agent);
    }
    let by_title: Vec<_> = others.iter().copied().filter(|s| label(s).to_lowercase().contains(&q)).collect();
    if !by_title.is_empty() {
        return best(by_title);
    }
    let word = q.split(|c: char| !c.is_alphanumeric()).find(|w| others.iter().any(|s| agent_of(s).to_lowercase() == *w))?;
    best(others.iter().copied().filter(|s| agent_of(s).to_lowercase() == word).collect())
}

fn tool(name: &str, title: &str, description: &str, properties: Value, required: &[&str]) -> Value {
    json!({
        "name": name,
        "title": title,
        "description": description,
        "inputSchema": { "type": "object", "properties": properties, "required": required },
    })
}

fn tools() -> Value {
    let mut list = base_tools();
    if core().topito.load(std::sync::atomic::Ordering::Relaxed)
        && let Value::Array(items) = &mut list
    {
        items.insert(0, tool("topito", "Tell the person something through Topito",
            "Topito is the little mole mascot in the user's stepbro terminal window. This has him pop out at the corner of their terminal with a short message from you, which they see even while looking at another session, and a click on it takes them to yours. Use it sparingly, for what they should notice now: you finished something they are waiting on, you need a decision from them, something worth celebrating, or something went wrong. Not for progress updates. One short sentence, in the language they use with you.",
            json!({
                "message": { "type": "string", "description": "What Topito says. One short sentence." },
                "mood": { "type": "string", "enum": ["done", "needs_you", "happy", "thinking", "oops", "hello", "surprised", "coffee"], "description": "How he looks while he says it. hello when left out." }
            }), &["message"]));
    }
    list
}

fn base_tools() -> Value {
    json!([
        tool("list_sessions", "List sessions",
            "The sessions open in this terminal, yours first: id, title, which agent or shell is in front, status (working, idle, attention = waiting for a person) and folder.",
            json!({}), &[]),
        tool("read_screen", "Read a session's screen",
            "The last lines on another session's screen: what an agent there printed, test output, a prompt it is stuck on.",
            json!({
                "to": { "type": "string", "description": "Agent name (codex, claude, gemini, opencode), part of the session title, or an id from list_sessions" },
                "lines": { "type": "integer", "minimum": 5, "maximum": 200, "description": "How many lines from the bottom. 40 by default." }
            }), &["to"]),
        tool("send_to_session", "Send text to another session",
            "Type text into another session of this terminal and press Enter, as if the user had written it there. Unless expect_reply is false, the text ends with a request to report back to you.",
            json!({
                "to": { "type": "string", "description": "Agent name, title fragment or session id" },
                "text": { "type": "string", "description": "What to type there. Complete and self-contained." },
                "submit": { "type": "boolean", "description": "Press Enter after typing. On by default." },
                "expect_reply": { "type": "boolean", "description": "Ask the other agent to report back to you when done. On by default." }
            }), &["to", "text"]),
        tool("report", "Message another agent",
            "Send a message to the agent in another session: results, a summary, a question, an answer. It appears in their conversation as soon as they are free. Without `to` it goes to whoever last sent you work.",
            json!({
                "to": { "type": "string", "description": "Agent name, title fragment or session id. Defaults to the session that last sent you work." },
                "text": { "type": "string", "description": "What to tell them. Complete and self-contained." }
            }), &["text"]),
        tool("wait", "Block until a message arrives or a session goes quiet",
            "Only for when you must block: messages reach your conversation on their own, so normally you just end your turn. Returns as soon as a message arrives for you. With `for`, also returns when that session stops working (idle, or waiting for a person), with its last screen lines. Times out after timeout_s (45 by default, 120 at most) saying so; call it again if you still need to block.",
            json!({
                "for": { "type": "string", "description": "A session to watch: agent name, title fragment or id. Without it, only your inbox is watched." },
                "timeout_s": { "type": "integer", "minimum": 1, "maximum": 120, "description": "Seconds to wait before giving up. 45 by default." }
            }), &[]),
        tool("list_workspaces", "List workspaces",
            "The user's saved workspaces in stepbro terminal. A workspace opens a set of panes in one go, side by side or stacked, each in its own folder running the shell or an agent, and types a start command in each once it is ready. Shows each one's name, layout, link and panes.",
            json!({}), &[]),
        tool("create_workspace", "Create a workspace",
            "Saves a new workspace in stepbro terminal. Use it when the user asks to create, set up or save a workspace, a project layout, or a set of terminals or agents to open together. Every pane needs a folder that exists, and runs the shell unless you name an agent.",
            json!({
                "name": { "type": "string", "description": "What to call it. It also makes its link: \"Demo stack\" opens with step://workspace/demo-stack." },
                "layout": { "type": "string", "enum": ["side_by_side", "stacked"], "description": "side_by_side (the default) or stacked." },
                "panes": { "type": "array", "description": "The panes, in order: left to right, or top to bottom.", "items": pane_schema() }
            }), &["name", "panes"]),
        tool("update_workspace", "Change a workspace",
            "Changes a saved workspace: its name, its layout, and its panes. Panes are numbered from 1, as list_workspaces shows them.",
            json!({
                "workspace": { "type": "string", "description": "The workspace: its name, its link (step://workspace/…) or its id." },
                "name": { "type": "string" },
                "layout": { "type": "string", "enum": ["side_by_side", "stacked"] },
                "panes": { "type": "array", "items": pane_schema(), "description": "Every pane anew, replacing the ones there are." },
                "add": { "type": "array", "items": pane_schema(), "description": "Panes to add at the end." },
                "remove": { "type": "array", "items": { "type": "integer", "minimum": 1 }, "description": "Numbers of the panes to take out." }
            }), &["workspace"]),
        tool("delete_workspace", "Delete a workspace",
            "Deletes a saved workspace for good. Only when the user asks to delete or remove that workspace. Terminals it opened earlier stay open. The answer has everything it held, so it can be made again.",
            json!({ "workspace": { "type": "string" } }), &["workspace"]),
        tool("open_workspace", "Open a workspace",
            "Opens a saved workspace: a new session for each pane, arranged in a view of its own, each typing its start command once it is ready. The user's window switches to it.",
            json!({ "workspace": { "type": "string" } }), &["workspace"]),
        tool("preview_screenshot", "See the preview pane",
            "A picture of the page in the preview pane, as it looks right now. Scroll first to see further down.",
            json!({}), &[]),
        tool("preview_read", "Read the page in the preview pane",
            "What the page in the preview pane says. \"outline\" is the page in reading order: headings, its text, and every link, button and field with a ref ([e12]) to pass as the target of preview_click, preview_type and preview_scroll. \"text\" is everything readable on it; \"html\" is its markup. A target narrows any of them to one element.",
            json!({ "what": { "type": "string", "enum": ["outline", "text", "html"] }, "target": { "type": "string", "description": TARGET } }), &[]),
        tool("preview_scroll", "Scroll the preview pane",
            "Scrolls the page: a screen down or up, to the top or bottom, by a number of pixels, or to bring a target into view.",
            json!({ "to": { "description": "down, up, top, bottom, or a number of pixels" }, "target": { "type": "string", "description": TARGET } }), &[]),
        tool("preview_click", "Click something in the preview pane",
            "Clicks a link, button or other element on the page, then returns the page outline as it is once the click has had its effect, with fresh refs.",
            json!({ "target": { "type": "string", "description": TARGET } }), &["target"]),
        tool("preview_type", "Type into a field in the preview pane",
            "Puts text into an input, textarea or editable element, replacing what was there; with submit, presses Enter afterwards. Returns the page outline as it is afterwards.",
            json!({ "target": { "type": "string", "description": TARGET }, "text": { "type": "string" }, "submit": { "type": "boolean" } }), &["target", "text"]),
        tool("preview_eval", "Run JavaScript in the preview pane",
            "Runs JavaScript in the page and returns the value of the last expression (as JSON when it is not a string). For anything the other preview tools do not cover.",
            json!({ "js": { "type": "string" } }), &["js"]),
        tool("preview_console", "Read the console of the preview pane",
            "What the page logged to its console since it loaded: errors, warnings and logs, newest last. Clear it to read only what comes next.",
            json!({ "clear": { "type": "boolean" } }), &[]),
        tool("open_preview", "Show a page beside your session",
            "Open a web page in the preview pane next to your session in stepbro terminal: the dev server you started, or a site the user names. localhost addresses can be given as :3000.",
            json!({ "url": { "type": "string", "description": "The address, e.g. http://localhost:3000 or :5173" } }), &["url"]),
        tool("close_preview", "Close the preview pane", "Close the preview pane next to your session.", json!({}), &[]),
        tool("save_note", "Save a note",
            "Save a note in the Notes panel of the user's terminal. Use it whenever they ask you to note, remember, write down or keep something for later.",
            json!({ "text": { "type": "string", "description": "The note itself. One idea per note." } }), &["text"]),
        tool("list_notes", "List notes",
            "Read the notes the user and their agents have saved. Open notes come first, newest first.",
            json!({ "include_done": { "type": "boolean", "description": "Also include notes marked as done." } }), &[]),
        tool("update_note", "Update a note",
            "Change the text of a note or mark it done or open again. Use the id from list_notes.",
            json!({
                "id": { "type": "string" },
                "text": { "type": "string", "description": "New text" },
                "done": { "type": "boolean", "description": "true to mark done, false to reopen" }
            }), &["id"]),
        tool("delete_note", "Delete a note",
            "Remove a note for good. Prefer marking it done unless the user asks to delete it.",
            json!({ "id": { "type": "string" } }), &["id"]),
    ])
}

/// One Topito message per session every 20 seconds; returns the seconds left to wait.
fn topito_gate(session: &str) -> Option<u64> {
    use std::collections::HashMap;
    use std::sync::Mutex;
    use std::time::{Duration, Instant};
    static LAST: Mutex<Option<HashMap<String, Instant>>> = Mutex::new(None);
    let mut guard = LAST.lock().ok()?;
    let map = guard.get_or_insert_with(HashMap::new);
    let gap = Duration::from_secs(20);
    if let Some(at) = map.get(session)
        && at.elapsed() < gap
    {
        return Some((gap - at.elapsed()).as_secs() + 1);
    }
    map.insert(session.to_string(), Instant::now());
    None
}

fn pane_schema() -> Value {
    json!({
        "type": "object",
        "properties": {
            "folder": { "type": "string", "description": "The folder the pane opens in: absolute, ~/…, or relative to the folder you are in. It has to exist." },
            "run": { "type": "string", "description": "What runs in it: shell (the default), or an agent such as claude, codex, gemini or opencode." },
            "start_command": { "type": "string", "description": "Typed once the pane is ready, line by line, each line followed by Enter." }
        },
        "required": ["folder"]
    })
}

fn panes_from(value: Option<&Value>, base: &std::path::Path) -> Result<Vec<stepbro_proto::WorkspacePane>, String> {
    value
        .and_then(Value::as_array)
        .map(|items| items.iter().map(|p| crate::workspaces::pane_from(p, base)).collect())
        .unwrap_or_else(|| Ok(Vec::new()))
}

fn text_result(text: impl Into<String>) -> Value {
    json!({ "content": [{ "type": "text", "text": text.into() }] })
}

fn call(me: &str, name: &str, args: &Value) -> Value {
    let core = core();
    let arg = |k: &str| args.get(k).and_then(Value::as_str).unwrap_or_default().to_string();
    let sessions = core.infos();
    let no_match = |to: &str| {
        let names: Vec<String> =
            sessions.iter().filter(|s| s.id != me).map(|s| format!("{} ({}, {})", label(s), agent_of(s), short(&s.id))).collect();
        if names.is_empty() {
            "No other sessions are open.".to_string()
        } else {
            format!("No session matches \"{to}\". Open sessions: {}.", names.join("; "))
        }
    };
    match name {
        "list_sessions" => {
            let head = sessions.iter().find(|s| s.id == me).map(|s| format!("You are {}", line(s))).unwrap_or_else(|| format!("You are session {}", short(me)));
            let rest: Vec<String> = sessions.iter().filter(|s| s.id != me).map(line).collect();
            if rest.is_empty() {
                text_result(format!("{head}\nNo other sessions are open."))
            } else {
                text_result(format!("{head}\nOther sessions:\n{}", rest.join("\n")))
            }
        }
        "read_screen" => {
            let to = arg("to");
            let Some(target) = pick(&sessions, &to, me) else { return text_result(no_match(&to)) };
            let lines = args.get("lines").and_then(Value::as_u64).unwrap_or(40).clamp(5, 200) as usize;
            let rows = core.screen(&target.id, lines);
            if rows.iter().all(|r| r.trim().is_empty()) {
                return text_result(format!("{}\n(nothing on screen)", line(&target)));
            }
            text_result(format!("{}\n--- last {} lines ---\n{}", line(&target), rows.len(), rows.join("\n")))
        }
        "send_to_session" => {
            let to = arg("to");
            let Some(target) = pick(&sessions, &to, me) else { return text_result(no_match(&to)) };
            let body = arg("text");
            let submit = args.get("submit").and_then(Value::as_bool).unwrap_or(true);
            let expect = args.get("expect_reply").and_then(Value::as_bool).unwrap_or(true);
            let suffix = if expect { format!(" — when you are done, call the stepbro tool \"report\" with to: \"{}\".", short(me)) } else { String::new() };
            core.note_sender(&target.id, me);
            core.type_into(&target.id, &format!("{body}{suffix}"), submit);
            core.broadcast((stepbro_proto::CoreMsg::Handoff { from: me.to_string(), to: target.id.clone(), text: body.clone() }, Vec::new()));
            text_result(format!(
                "Sent to \"{}\" ({}). Their answer will arrive in your conversation as a message, so you can end your turn now; read_screen shows what they are doing meanwhile.",
                label(&target),
                agent_of(&target)
            ))
        }
        "report" => {
            let to = arg("to");
            let target = if to.is_empty() {
                match core.reply_target(me).and_then(|id| sessions.iter().find(|s| s.id == id).cloned()) {
                    Some(t) => t,
                    None => return text_result("Nobody to report to: no session handed you work, and no \"to\" was given."),
                }
            } else {
                match pick(&sessions, &to, me) {
                    Some(t) => t,
                    None => return text_result(no_match(&to)),
                }
            };
            let delivered = core.post(me, &target.id, &arg("text"));
            core.broadcast((stepbro_proto::CoreMsg::Handoff { from: me.to_string(), to: target.id.clone(), text: arg("text") }, Vec::new()));
            text_result(if delivered {
                format!("Message delivered to \"{}\" ({}); it is in their conversation now.", label(&target), agent_of(&target))
            } else {
                format!("Message for \"{}\" ({}) is held until they are free.", label(&target), agent_of(&target))
            })
        }
        "topito" => {
            if !core.topito.load(std::sync::atomic::Ordering::Relaxed) {
                return text_result("Topito has just been turned off in stepbro terminal, so nothing was shown.");
            }
            if let Some(wait) = topito_gate(me) {
                return text_result(format!("Topito passed on a message from you a moment ago; he can take another in {wait} s."));
            }
            let message: String = arg("message").chars().take(140).collect();
            let mood = args.get("mood").and_then(Value::as_str).unwrap_or("hello").to_string();
            core.broadcast((stepbro_proto::CoreMsg::Topito { session: me.to_string(), message, mood }, Vec::new()));
            text_result("Topito came out at the corner of their terminal and said it.")
        }
        "wait" => {
            let seconds = args.get("timeout_s").and_then(Value::as_u64).unwrap_or(45).clamp(1, 120);
            let watch = arg("for");
            let watched = if watch.is_empty() {
                None
            } else {
                match pick(&sessions, &watch, me) {
                    Some(s) => Some(s),
                    None => return text_result(no_match(&watch)),
                }
            };
            core.set_waiting(me, true);
            let deadline = std::time::Instant::now() + std::time::Duration::from_secs(seconds);
            let started = stepbro_proto::now_ms();
            let result = loop {
                let messages = core.take_messages(me);
                if !messages.is_empty() {
                    let infos = core.infos();
                    let who = |id: &str| infos.iter().find(|s| s.id == id).map(|s| format!("{} ({}, {})", label(s), agent_of(s), short(&s.id))).unwrap_or_else(|| short(id).to_string());
                    break text_result(messages.iter().map(|(from, text)| format!("Report from {}:\n{}", who(from), text)).collect::<Vec<_>>().join("\n\n"));
                }
                if let Some(target) = &watched {
                    let infos = core.infos();
                    let Some(now) = infos.iter().find(|s| s.id == target.id) else {
                        break text_result(format!("Session \"{}\" was closed.", label(target)));
                    };
                    let quiet = now.status != Status::Working && stepbro_proto::now_ms().saturating_sub(started) > 1500;
                    if quiet {
                        let rows = core.screen(&now.id, 12);
                        let waiting = now.status == Status::NeedsYou;
                        break text_result(format!(
                            "\"{}\" is {} and has not reported{}.\n--- its last lines ---\n{}",
                            label(now),
                            status_word(now.status),
                            if waiting { "; it is waiting for a person" } else { "" },
                            rows.join("\n")
                        ));
                    }
                }
                if std::time::Instant::now() >= deadline {
                    break text_result(format!("Nothing arrived in {seconds} s. Call wait again if you still need to block."));
                }
                std::thread::sleep(std::time::Duration::from_millis(250));
            };
            core.set_waiting(me, false);
            result
        }
        "list_workspaces" => {
            let all = core.workspaces().all();
            if all.is_empty() {
                return text_result("There are no workspaces yet. create_workspace makes one.");
            }
            text_result(all.iter().map(crate::workspaces::describe).collect::<Vec<_>>().join("\n\n"))
        }
        "create_workspace" | "update_workspace" => {
            let base = sessions.iter().find(|s| s.id == me).map(|s| s.cwd.clone()).unwrap_or_default();
            let creating = name == "create_workspace";
            let mut workspace = if creating {
                stepbro_proto::Workspace { id: String::new(), name: String::new(), stacked: false, panes: Vec::new() }
            } else {
                match core.workspaces().find(&arg("workspace")) {
                    Some(w) => w,
                    None => return text_result(format!("No workspace matches \"{}\". list_workspaces shows them.", arg("workspace"))),
                }
            };
            if let Some(n) = args.get("name").and_then(Value::as_str).filter(|n| !n.trim().is_empty()) {
                workspace.name = n.trim().to_string();
            }
            if let Some(layout) = args.get("layout").and_then(Value::as_str) {
                workspace.stacked = layout == "stacked";
            }
            match panes_from(args.get("panes"), &base) {
                Ok(panes) if !panes.is_empty() => workspace.panes = panes,
                Ok(_) => {}
                Err(e) => return text_result(e),
            }
            if let Some(remove) = args.get("remove").and_then(Value::as_array) {
                let mut numbers: Vec<usize> = remove.iter().filter_map(Value::as_u64).map(|n| n as usize).collect();
                numbers.sort_unstable_by(|a, b| b.cmp(a));
                for n in numbers {
                    if n >= 1 && n <= workspace.panes.len() {
                        workspace.panes.remove(n - 1);
                    }
                }
            }
            match panes_from(args.get("add"), &base) {
                Ok(add) => workspace.panes.extend(add),
                Err(e) => return text_result(e),
            }
            if workspace.name.is_empty() {
                return text_result("A workspace needs a name.");
            }
            if workspace.panes.is_empty() {
                return text_result("A workspace needs at least one pane.");
            }
            let saved = core.workspaces().put(workspace);
            core.workspaces_changed();
            text_result(format!("{} It is in Settings → Workspaces now.\n{}", if creating { "Created." } else { "Changed." }, crate::workspaces::describe(&saved)))
        }
        "delete_workspace" => match core.workspaces().find(&arg("workspace")) {
            Some(w) => {
                core.workspaces().delete(&w.id);
                core.workspaces_changed();
                text_result(format!("Deleted. It held:\n{}", crate::workspaces::describe(&w)))
            }
            None => text_result(format!("No workspace matches \"{}\".", arg("workspace"))),
        },
        "open_workspace" => match core.workspaces().find(&arg("workspace")) {
            Some(w) => {
                core.broadcast((stepbro_proto::CoreMsg::OpenWorkspace { id: w.id.clone() }, Vec::new()));
                text_result(format!("Opening {} in the user's window.", w.name))
            }
            None => text_result(format!("No workspace matches \"{}\".", arg("workspace"))),
        },
        "preview_screenshot" => match crate::browser::screenshot(me) {
            Ok(png) => json!({ "content": [{ "type": "image", "data": png, "mimeType": "image/png" }] }),
            Err(e) => json!({ "content": [{ "type": "text", "text": e }], "isError": true }),
        },
        name if name.starts_with("preview_") => {
            let agent = sessions.iter().find(|s| s.id == me).map(|s| s.preset.clone()).unwrap_or_default();
            let who = crate::browser::who(&agent);
            let target = args.get("target").and_then(Value::as_str).filter(|t| !t.trim().is_empty());
            let script = match name {
                "preview_read" => crate::browser::read(args.get("what").and_then(Value::as_str).unwrap_or("outline"), target),
                "preview_scroll" => crate::browser::scroll(args.get("to").unwrap_or(&json!("down")), target, &who),
                "preview_click" => match target {
                    Some(t) => crate::browser::click(t, &who),
                    None => return text_result("Say what to click: a ref from preview_read, a CSS selector or text=…"),
                },
                "preview_type" => match target {
                    Some(t) => crate::browser::type_into(t, &arg("text"), args.get("submit").and_then(Value::as_bool).unwrap_or(false), &who),
                    None => return text_result("Say which field to type into."),
                },
                "preview_eval" => crate::browser::eval(&arg("js")),
                "preview_console" => crate::browser::console(args.get("clear").and_then(Value::as_bool).unwrap_or(false)),
                _ => return text_result(format!("Unknown tool {name}")),
            };
            match crate::browser::run(me, script) {
                Ok(out) => text_result(out),
                Err(e) => json!({ "content": [{ "type": "text", "text": e }], "isError": true }),
            }
        }
        "open_preview" => {
            let url = arg("url");
            if url.trim().is_empty() {
                return text_result("Give the address to show.");
            }
            core.broadcast((stepbro_proto::CoreMsg::Preview { session: me.to_string(), url: Some(url.clone()) }, Vec::new()));
            text_result(format!("Opened {url} in the preview pane beside your session."))
        }
        "close_preview" => {
            core.broadcast((stepbro_proto::CoreMsg::Preview { session: me.to_string(), url: None }, Vec::new()));
            text_result("Closed the preview pane.")
        }
        "save_note" => {
            let who = sessions.iter().find(|s| s.id == me);
            let note = core.notes().add(&arg("text"), who.map(|s| s.preset.clone()), who.map(label), Some(me.to_string()));
            core.notes_changed(Some(note.id.clone()));
            text_result(format!("Saved as note {}. The user can see it in their Notes panel.", note.id))
        }
        "list_notes" => {
            let include = args.get("include_done").and_then(Value::as_bool).unwrap_or(false);
            let notes = core.notes().list(include);
            if notes.is_empty() {
                return text_result("No notes yet.");
            }
            text_result(notes.iter().map(|n| format!("[{}]{} {}", n.id, if n.done { " (done)" } else { "" }, n.text)).collect::<Vec<_>>().join("\n"))
        }
        "update_note" => {
            let text = args.get("text").and_then(Value::as_str);
            let done = args.get("done").and_then(Value::as_bool);
            if core.notes().update(&arg("id"), text, done) {
                core.notes_changed(None);
                text_result("Updated.")
            } else {
                text_result("No note with that id.")
            }
        }
        "delete_note" => {
            if core.notes().delete(&arg("id")) {
                core.notes_changed(None);
                text_result("Deleted.")
            } else {
                text_result("No note with that id.")
            }
        }
        _ => json!({ "content": [{ "type": "text", "text": format!("Unknown tool {name}") }], "isError": true }),
    }
}

fn respond(me: &str, request: &Value) -> Option<Value> {
    let id = request.get("id")?.clone();
    let method = request.get("method").and_then(Value::as_str).unwrap_or_default();
    let result = match method {
        "initialize" => {
            let version = request.pointer("/params/protocolVersion").and_then(Value::as_str).unwrap_or("2025-06-18");
            json!({
                "protocolVersion": version,
                "capabilities": { "tools": { "listChanged": false } },
                "serverInfo": { "name": "stepbro-terminal", "version": VERSION },
                "instructions": INSTRUCTIONS,
            })
        }
        "ping" => json!({}),
        "tools/list" => json!({ "tools": tools() }),
        "tools/call" => {
            let name = request.pointer("/params/name").and_then(Value::as_str).unwrap_or_default();
            let args = request.pointer("/params/arguments").cloned().unwrap_or(json!({}));
            call(me, name, &args)
        }
        _ => return Some(json!({ "jsonrpc": "2.0", "id": id, "error": { "code": -32601, "message": "Method not found" } })),
    };
    Some(json!({ "jsonrpc": "2.0", "id": id, "result": result }))
}

/// Handles one JSON-RPC message or batch. None means "accepted, nothing to send back".
pub fn handle(me: &str, body: &[u8]) -> Option<Value> {
    let Ok(message) = serde_json::from_slice::<Value>(body) else {
        return Some(json!({ "jsonrpc": "2.0", "id": null, "error": { "code": -32700, "message": "Parse error" } }));
    };
    match message {
        Value::Array(batch) => {
            let out: Vec<Value> = batch.iter().filter_map(|m| respond(me, m)).collect();
            (!out.is_empty()).then(|| Value::Array(out))
        }
        single => respond(me, &single),
    }
}
