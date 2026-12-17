use std::collections::HashMap;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::mpsc;
use std::time::Duration;

use parking_lot::Mutex;
use serde_json::{Value, json};
use stepbro_proto::CoreMsg;

use crate::core;

const LIB: &str = include_str!("../../../assets/web/preview-lib.js");
const CLIP: usize = 40_000;

static NEXT: AtomicU64 = AtomicU64::new(1);
static PENDING: Mutex<Option<HashMap<u64, mpsc::Sender<Result<String, String>>>>> = Mutex::new(None);

pub fn wrap(body: &str) -> String {
    format!("(async () => {{{LIB}\n{body}\n}})()")
}

fn arg(value: impl serde::Serialize) -> String {
    serde_json::to_string(&value).unwrap_or_else(|_| "null".into())
}

/// Runs a script in the preview beside `session`, in the user's window, and waits for its answer.
pub fn run(session: &str, script: String) -> Result<String, String> {
    let session = session.to_string();
    ask(move |req| CoreMsg::Browser { req, session, script })
}

/// A PNG of the preview beside `session`, base64-encoded.
pub fn screenshot(session: &str) -> Result<String, String> {
    let session = session.to_string();
    ask(move |req| CoreMsg::PreviewShot { req, session })
}

fn ask(message: impl FnOnce(u64) -> CoreMsg) -> Result<String, String> {
    let req = NEXT.fetch_add(1, Ordering::Relaxed);
    let (tx, rx) = mpsc::channel();
    PENDING.lock().get_or_insert_with(HashMap::new).insert(req, tx);
    core().broadcast((message(req), Vec::new()));
    let answer = rx.recv_timeout(Duration::from_secs(25)).unwrap_or_else(|_| Err("The preview did not answer. Is stepbro terminal open?".into()));
    PENDING.lock().get_or_insert_with(HashMap::new).remove(&req);
    answer
}

pub fn answered(req: u64, ok: bool, result: String) {
    if let Some(tx) = PENDING.lock().get_or_insert_with(HashMap::new).remove(&req) {
        let _ = tx.send(if ok { Ok(result) } else { Err(result) });
    }
}

pub fn outline(target: Option<&str>, settle: bool) -> String {
    wrap(&format!(
        "const target = {}\n{}\nif (!window.__stepRefN) window.__stepRefN = 1\nreturn snapshot(target ? must(target) : (document.body || document.documentElement), {CLIP})",
        arg(target),
        if settle { "await quiet(120, 1500)" } else { "" }
    ))
}

pub fn read(what: &str, target: Option<&str>) -> String {
    match what {
        "html" => wrap(&format!("const target = {}\nconst el = target ? must(target) : document.documentElement\nreturn clip(el.outerHTML, {CLIP})", arg(target))),
        "text" => wrap(&format!("const target = {}\nconst el = target ? must(target) : document.body\nreturn clip(words(el), {CLIP})", arg(target))),
        _ => outline(target, false),
    }
}

pub fn scroll(to: &Value, target: Option<&str>, who: &Value) -> String {
    wrap(&format!(
        r#"const target = {}
const to = {}
const agent = presence({})
const max = () => Math.max(0, document.documentElement.scrollHeight - window.innerHeight)
const still = () => new Promise((res) => {{ let last = -1, same = 0; const t0 = performance.now(); const tick = () => {{ const y = window.scrollY; same = y === last ? same + 1 : 0; last = y; if (same >= 2 || performance.now() - t0 > 900) res(); else requestAnimationFrame(tick) }}; requestAnimationFrame(tick) }})
const by = (px) => {{ window.scrollBy({{ top: px, behavior: 'smooth' }}); return Promise.all([agent.drift(px > 0 ? 40 : -40), still()]) }}
if (target) {{ const el = must(target); el.scrollIntoView({{ block: 'center', inline: 'nearest', behavior: 'smooth' }}); await still(); await Promise.race([agent.moveTo(el), pause(900)]); agent.ring(el) }}
else if (to === 'top') {{ window.scrollTo({{ top: 0, behavior: 'smooth' }}); await Promise.all([agent.drift(-40), still()]) }}
else if (to === 'bottom') {{ window.scrollTo({{ top: max(), behavior: 'smooth' }}); await Promise.all([agent.drift(40), still()]) }}
else if (to === 'up') await by(-Math.round(window.innerHeight * 0.85))
else if (typeof to === 'number') await by(to)
else await by(Math.round(window.innerHeight * 0.85))
return 'Scrolled to ' + Math.round(window.scrollY) + ' of ' + max() + ' (viewport ' + window.innerWidth + 'x' + window.innerHeight + ').'"#,
        arg(target),
        to,
        who
    ))
}

pub fn click(target: &str, who: &Value) -> String {
    wrap(&format!(
        r#"const el = must({t})
el.scrollIntoView({{ block: 'center', inline: 'nearest' }})
const agent = presence({who})
await Promise.race([agent.moveTo(el), pause(900)])
agent.ring(el)
await Promise.race([agent.press(), pause(400)])
if (typeof el.focus === 'function') el.focus()
el.click()
await quiet(150, 1500)
if (!window.__stepRefN) window.__stepRefN = 1
return 'Clicked <' + el.tagName.toLowerCase() + '> "' + words(el).slice(0, 80) + '".\n\n' + snapshot(document.body || document.documentElement, {CLIP})"#,
        t = arg(target)
    ))
}

pub fn type_into(target: &str, text: &str, submit: bool, who: &Value) -> String {
    wrap(&format!(
        r#"const el = must({t})
el.scrollIntoView({{ block: 'center', inline: 'nearest' }})
const agent = presence({who})
await Promise.race([agent.moveTo(el), pause(900)])
agent.ring(el, 2000)
await Promise.race([agent.press(), pause(400)])
el.focus()
const text = {text}
if ('value' in el && (el.tagName === 'INPUT' || el.tagName === 'TEXTAREA')) {{
  const proto = el.tagName === 'INPUT' ? HTMLInputElement.prototype : HTMLTextAreaElement.prototype
  Object.getOwnPropertyDescriptor(proto, 'value').set.call(el, text)
  el.dispatchEvent(new Event('input', {{ bubbles: true }}))
  el.dispatchEvent(new Event('change', {{ bubbles: true }}))
}} else if (el.isContentEditable) {{
  const r = document.createRange(); r.selectNodeContents(el); const s = window.getSelection(); s.removeAllRanges(); s.addRange(r)
  document.execCommand('insertText', false, text)
}} else throw new Error('"' + {t} + '" is a <' + el.tagName.toLowerCase() + '>, not a field to type into.')
if ({submit}) {{
  const opts = {{ key: 'Enter', code: 'Enter', keyCode: 13, which: 13, bubbles: true }}
  el.dispatchEvent(new KeyboardEvent('keydown', opts))
  el.dispatchEvent(new KeyboardEvent('keypress', opts))
  el.dispatchEvent(new KeyboardEvent('keyup', opts))
  if (el.form && typeof el.form.requestSubmit === 'function') el.form.requestSubmit()
}}
await quiet(150, 1500)
if (!window.__stepRefN) window.__stepRefN = 1
return 'Typed into <' + el.tagName.toLowerCase() + '>.\n\n' + snapshot(document.body || document.documentElement, {CLIP})"#,
        t = arg(target),
        text = arg(text),
        submit = submit
    ))
}

pub fn eval(js: &str) -> String {
    format!(
        "(async () => {{ const v = await (async () => {{ return eval({}) }})(); if (typeof v === 'string') return v; if (v === undefined) return '(undefined)'; try {{ return JSON.stringify(v, null, 1) }} catch {{ return String(v) }} }})()",
        arg(js)
    )
}

pub fn console(clear: bool) -> String {
    format!(
        "(async () => {{ const log = window.__stepLog || []; const out = log.length ? log.join('\\n') : '(nothing logged since the page loaded)'; if ({clear}) window.__stepLog = []; return out }})()"
    )
}

pub fn who(agent: &str) -> Value {
    let color = match agent {
        "claude" => "#d97757",
        "codex" => "#7aa2ff",
        "gemini" => "#4c8bf5",
        "opencode" => "#c9a227",
        _ => "#8a8a90",
    };
    let name = crate::workspaces::AGENTS.iter().find(|(id, _)| *id == agent).map(|(_, n)| *n).unwrap_or("Agent");
    json!({ "name": name, "color": color })
}
