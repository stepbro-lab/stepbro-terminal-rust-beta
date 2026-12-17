use std::io::Read;

use serde_json::Value;
use tiny_http::{Header, Method, Response, Server};

use crate::{core, mcp};

const MAX_BODY: u64 = 1024 * 1024;

pub struct Endpoints {
    pub hooks: String,
    pub mcp: String,
}

fn json_header() -> Header {
    Header::from_bytes("Content-Type", "application/json").expect("static header")
}

/// Local HTTP server for Claude Code's hooks and for stepbro's MCP tools.
pub fn start() -> anyhow::Result<Endpoints> {
    let server = Server::http("127.0.0.1:0").map_err(|e| anyhow::anyhow!("{e}"))?;
    let port = server.server_addr().to_ip().map(|a| a.port()).unwrap_or(0);
    let token = crate::random_hex::<16>();
    let hooks_prefix = format!("/hooks/{token}/");
    let mcp_prefix = format!("/mcp/{token}/");
    let endpoints = Endpoints {
        hooks: format!("http://127.0.0.1:{port}{hooks_prefix}"),
        mcp: format!("http://127.0.0.1:{port}{mcp_prefix}"),
    };
    std::thread::Builder::new().name("http".into()).spawn(move || {
        for mut request in server.incoming_requests() {
            let url = request.url().to_string();
            let path = url.split('?').next().unwrap_or_default().to_string();
            let (hooks_prefix, mcp_prefix) = (hooks_prefix.clone(), mcp_prefix.clone());
            std::thread::spawn(move || {
                let mut body = Vec::new();
                let _ = request.as_reader().take(MAX_BODY).read_to_end(&mut body);
                if let Some(session) = path.strip_prefix(&hooks_prefix) {
                    if *request.method() == Method::Post
                        && let Ok(payload) = serde_json::from_slice::<Value>(&body)
                    {
                        let name = payload.get("hook_event_name").and_then(Value::as_str).unwrap_or_default().to_string();
                        core().apply_hook(session, &name, &payload);
                    }
                    let _ = request.respond(Response::from_string("{}").with_header(json_header()));
                } else if let Some(session) = path.strip_prefix(&mcp_prefix) {
                    if *request.method() != Method::Post {
                        let _ = request.respond(Response::empty(405));
                        return;
                    }
                    match mcp::handle(session, &body) {
                        Some(reply) => {
                            let _ = request.respond(Response::from_string(reply.to_string()).with_header(json_header()));
                        }
                        None => {
                            let _ = request.respond(Response::empty(202));
                        }
                    }
                } else {
                    let _ = request.respond(Response::empty(404));
                }
            });
        }
    })?;
    Ok(endpoints)
}
