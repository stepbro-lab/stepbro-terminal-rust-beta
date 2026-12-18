//! Shell sessions: the files that make `claude` and `codex` typed by hand report to the app,
//! the shell arguments that load them, and what the shell tells us back at each prompt.

use std::path::{Path, PathBuf};

// Functions beat PATH: macOS's login zsh runs path_helper, which reorders it.
// --mcp-config takes several files; with "=" it stops at one and leaves `claude mcp add` and the like alone.
const POSIX_FUNCTIONS: &str = r#"if [ -n "$STEP_REAL_CLAUDE" ]; then claude() { "$STEP_REAL_CLAUDE" --settings "$STEP_HOOKS_SETTINGS" --mcp-config="$STEP_MCP_CONFIG" "$@"; }; fi
if [ -n "$STEP_REAL_CODEX" ]; then codex() { "$STEP_REAL_CODEX" -c "mcp_servers.stepbro.url=\"$STEP_MCP_URL\"" "$@"; }; fi
"#;

const ZSH_CWD: &str = r#"_step_report_cwd() { printf '\e]7;file://%s%s\a' "$HOST" "${PWD//\%/%25}"; }
autoload -Uz add-zsh-hook 2>/dev/null && add-zsh-hook precmd _step_report_cwd
"#;

const BASH_CWD: &str = r#"_step_report_cwd() { printf '\e]7;file://%s%s\a' "$HOSTNAME" "${PWD//\%/%25}"; }
PROMPT_COMMAND="_step_report_cwd${PROMPT_COMMAND:+;$PROMPT_COMMAND}"
"#;

const FISH_CWD: &str = r#"function __step_report_cwd --on-event fish_prompt
    printf '\e]7;file://%s%s\a' $hostname (string replace -a '%' '%25' -- $PWD)
end
"#;

const POWERSHELL_CWD: &str = "$global:__stepPrompt = $function:prompt; function global:prompt { $s = & $global:__stepPrompt; $l = $executionContext.SessionState.Path.CurrentLocation; if ($l.Provider.Name -eq 'FileSystem') { [Console]::Write([char]27 + ']9;9;' + $l.ProviderPath + [char]27 + [char]92) }; $s }";

const ZSH_MARK: &str = "# stepbro terminal:";

fn zsh_file(name: &str, tail: &str) -> String {
    format!(
        r#"{ZSH_MARK} your own {name} runs first; this only adds the agent commands.
_step_zdotdir="$ZDOTDIR"
ZDOTDIR="${{STEP_USER_ZDOTDIR:-$HOME}}"
# Never this very file again: that would load itself until zsh gave up.
if [ "$ZDOTDIR" != "$_step_zdotdir" ] && [ -f "$ZDOTDIR/{name}" ]; then . "$ZDOTDIR/{name}"; fi
ZDOTDIR="$_step_zdotdir"
unset _step_zdotdir
{tail}"#
    )
}

pub fn bin_dir() -> PathBuf {
    stepbro_proto::core_dir().join("bin")
}

/// Writes the shims and shell start-up files every shell session loads.
pub fn write_shims(dir: &Path) -> std::io::Result<()> {
    let write = |name: &str, body: &str, exec: bool| -> std::io::Result<()> {
        let file = dir.join(name);
        if let Some(parent) = file.parent() {
            std::fs::create_dir_all(parent)?;
        }
        std::fs::write(&file, body)?;
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            std::fs::set_permissions(&file, std::fs::Permissions::from_mode(if exec { 0o755 } else { 0o644 }))?;
        }
        let _ = exec;
        Ok(())
    };
    write(
        "claude",
        "#!/bin/sh\nif [ -z \"$STEP_REAL_CLAUDE\" ]; then echo \"claude: not found\" >&2; exit 127; fi\nexec \"$STEP_REAL_CLAUDE\" --settings \"$STEP_HOOKS_SETTINGS\" --mcp-config=\"$STEP_MCP_CONFIG\" \"$@\"\n",
        true,
    )?;
    write(
        "codex",
        "#!/bin/sh\nif [ -z \"$STEP_REAL_CODEX\" ]; then echo \"codex: not found\" >&2; exit 127; fi\nexec \"$STEP_REAL_CODEX\" -c \"mcp_servers.stepbro.url=\\\"$STEP_MCP_URL\\\"\" \"$@\"\n",
        true,
    )?;
    write("zsh/.zshenv", &zsh_file(".zshenv", ""), false)?;
    write("zsh/.zprofile", &zsh_file(".zprofile", ""), false)?;
    write("zsh/.zshrc", &zsh_file(".zshrc", &format!("{POSIX_FUNCTIONS}{ZSH_CWD}")), false)?;
    write("zsh/.zlogin", &zsh_file(".zlogin", ""), false)?;
    write(
        "bash/rc",
        &format!(
            r#"# stepbro terminal: what your login bash reads runs first; this only adds the agent commands.
if [ -f /etc/profile ]; then . /etc/profile; fi
for _step_f in "$HOME/.bash_profile" "$HOME/.bash_login" "$HOME/.profile"; do
  if [ -f "$_step_f" ]; then . "$_step_f"; break; fi
done
unset _step_f
{POSIX_FUNCTIONS}{BASH_CWD}"#
        ),
        false,
    )?;
    write(
        "fish/init.fish",
        &format!(
            r#"# stepbro terminal: the agent commands for this session.
if set -q STEP_REAL_CLAUDE
    function claude; "$STEP_REAL_CLAUDE" --settings "$STEP_HOOKS_SETTINGS" --mcp-config="$STEP_MCP_CONFIG" $argv; end
end
if set -q STEP_REAL_CODEX
    function codex; "$STEP_REAL_CODEX" -c "mcp_servers.stepbro.url=\"$STEP_MCP_URL\"" $argv; end
end
{FISH_CWD}"#
        ),
        false,
    )?;
    Ok(())
}

fn is_ours(zdotdir: &str) -> bool {
    std::fs::read_to_string(Path::new(zdotdir).join(".zshenv")).is_ok_and(|text| text.starts_with(ZSH_MARK))
}

fn base_name(program: &str) -> String {
    let name = program.rsplit(['/', '\\']).next().unwrap_or(program).to_lowercase();
    name.strip_suffix(".exe").map(str::to_string).unwrap_or(name)
}

/// The arguments and environment that make a shell load the agent commands.
/// `env` is what the session adds to the core's own environment.
pub fn wrap(program: &str, args: Vec<String>, env: &mut Vec<(String, String)>, dir: &Path) -> Vec<String> {
    let base = base_name(program);
    let get = |env: &[(String, String)], key: &str| env.iter().rev().find(|(k, _)| k == key).map(|(_, v)| v.clone()).or_else(|| std::env::var(key).ok());
    match base.as_str() {
        "zsh" if !args.iter().any(|a| a == "-c") => {
            // Started from another stepbro shell, ZDOTDIR points at our files instead of the user's.
            match get(env, "ZDOTDIR") {
                Some(own) if !is_ours(&own) => env.push(("STEP_USER_ZDOTDIR".into(), own)),
                _ => {
                    if get(env, "STEP_USER_ZDOTDIR").is_some_and(|d| is_ours(&d)) {
                        env.push(("STEP_USER_ZDOTDIR".into(), String::new()));
                    }
                }
            }
            env.push(("ZDOTDIR".into(), dir.join("zsh").to_string_lossy().into_owned()));
            args
        }
        "bash" if !args.iter().any(|a| a == "-c") => {
            let mut out = vec!["--rcfile".to_string(), dir.join("bash").join("rc").to_string_lossy().into_owned(), "-i".into()];
            out.extend(args.into_iter().filter(|a| a != "-l" && a != "--login"));
            out
        }
        "fish" if !args.iter().any(|a| a == "-c" || a == "--command" || a == "-C") => {
            let mut out = args;
            out.extend(["-C".to_string(), format!("source \"{}\"", dir.join("fish").join("init.fish").display())]);
            out
        }
        "pwsh" | "powershell" if !args.iter().any(|a| matches!(a.to_lowercase().as_str(), "-c" | "-command" | "-f" | "-file" | "-encodedcommand")) => {
            let mut defs = vec![POWERSHELL_CWD.to_string()];
            if get(env, "STEP_REAL_CLAUDE").is_some() {
                defs.push("function claude { & $env:STEP_REAL_CLAUDE --settings $env:STEP_HOOKS_SETTINGS \"--mcp-config=$env:STEP_MCP_CONFIG\" @args }".into());
            }
            if get(env, "STEP_REAL_CODEX").is_some() {
                defs.push("function codex { & $env:STEP_REAL_CODEX -c $env:STEP_CODEX_MCP_ARG @args }".into());
            }
            let mut out = args;
            out.extend(["-NoExit".to_string(), "-Command".into(), defs.join("; ")]);
            out
        }
        "cmd" if cfg!(windows) && !args.iter().any(|a| a.eq_ignore_ascii_case("/k") || a.eq_ignore_ascii_case("/c")) => {
            let prompt = get(env, "PROMPT").unwrap_or_else(|| "$P$G".into());
            env.push(("PROMPT".into(), format!("$E]9;9;$P$E\\{prompt}")));
            let mut macros = Vec::new();
            if get(env, "STEP_REAL_CLAUDE").is_some() {
                macros.push("doskey claude=\"%STEP_REAL_CLAUDE%\" --settings \"%STEP_HOOKS_SETTINGS%\" --mcp-config=\"%STEP_MCP_CONFIG%\" $*");
            }
            if get(env, "STEP_REAL_CODEX").is_some() {
                macros.push("doskey codex=\"%STEP_REAL_CODEX%\" -c %STEP_CODEX_MCP_ARG% $*");
            }
            let mut out = args;
            if !macros.is_empty() {
                out.extend(["/k".to_string(), macros.join(" & ")]);
            }
            out
        }
        _ => args,
    }
}

/// The folder a shell reports when it draws its prompt (OSC 7 or OSC 9;9), which also means
/// whatever ran before it has ended.
pub fn prompt_mark(bytes: &[u8]) -> Option<PathBuf> {
    let (start, file_url) = if let Some(at) = find(bytes, b"\x1b]7;") {
        (at + 4, true)
    } else {
        (find(bytes, b"\x1b]9;9;")? + 6, false)
    };
    let rest = &bytes[start..];
    let end = rest.iter().position(|&b| b == 0x07 || b == 0x1b).unwrap_or(rest.len());
    let text = String::from_utf8_lossy(&rest[..end]).into_owned();
    if !file_url {
        let path = text.trim_matches('"');
        return Some(PathBuf::from(path));
    }
    let after = text.strip_prefix("file://")?;
    let path = &after[after.find('/')?..];
    Some(PathBuf::from(percent_decode(path)))
}

fn find(haystack: &[u8], needle: &[u8]) -> Option<usize> {
    haystack.windows(needle.len()).position(|w| w == needle)
}

fn percent_decode(text: &str) -> String {
    let bytes = text.as_bytes();
    let mut out = Vec::with_capacity(bytes.len());
    let mut i = 0;
    while i < bytes.len() {
        if bytes[i] == b'%'
            && let Some(value) = text.get(i + 1..i + 3).and_then(|h| u8::from_str_radix(h, 16).ok())
        {
            out.push(value);
            i += 3;
            continue;
        }
        out.push(bytes[i]);
        i += 1;
    }
    String::from_utf8_lossy(&out).into_owned()
}

/// The agent a command line starts, by the name of its program.
pub fn agent_of(line: &str) -> Option<&'static str> {
    let first = line.split_whitespace().next()?;
    let name = first.rsplit(['/', '\\']).next().unwrap_or(first).to_lowercase();
    let name = [".exe", ".cmd", ".bat", ".ps1"].iter().find_map(|ext| name.strip_suffix(ext)).unwrap_or(&name).to_string();
    Some(match name.as_str() {
        "claude" => "claude",
        "codex" => "codex",
        "gemini" => "gemini",
        "cursor-agent" | "agent" => "cursor",
        "opencode" => "opencode",
        "clyra" => "clyra",
        "kimi" => "kimi",
        "deepcode" => "deepcode",
        "codewhale" | "codew" => "codewhale",
        _ => return None,
    })
}

/// Follows what is typed into a shell, a key at a time, and hands back each line sent with Enter.
#[derive(Default)]
pub struct Line {
    text: String,
    escape: bool,
    csi: bool,
    osc: bool,
}

impl Line {
    pub fn feed(&mut self, input: &[u8]) -> Option<String> {
        let text = String::from_utf8_lossy(input);
        let mut sent = None;
        let mut prev = '\0';
        for ch in text.chars() {
            let last = std::mem::replace(&mut prev, ch);
            if self.osc {
                if ch == '\x07' || (ch == '\\' && last == '\x1b') {
                    self.osc = false;
                }
                continue;
            }
            if self.csi {
                if ('\x40'..='\x7e').contains(&ch) {
                    self.csi = false;
                }
                continue;
            }
            if self.escape {
                self.escape = false;
                match ch {
                    '\x7f' => self.drop_word(),
                    '[' => self.csi = true,
                    ']' => self.osc = true,
                    _ => {}
                }
                continue;
            }
            match ch {
                '\x1b' => self.escape = true,
                '\r' | '\n' => {
                    let line = self.text.trim().to_string();
                    self.text.clear();
                    if !line.is_empty() && sent.is_none() {
                        sent = Some(line);
                    }
                }
                '\x7f' | '\x08' => {
                    self.text.pop();
                }
                '\x03' | '\x15' => self.text.clear(),
                '\x17' => self.drop_word(),
                c if (c as u32) < 0x20 => {}
                c => {
                    if self.text.len() < 512 {
                        self.text.push(c);
                    }
                }
            }
        }
        self.escape = false;
        sent
    }

    fn drop_word(&mut self) {
        let trimmed = self.text.trim_end().len();
        let start = self.text[..trimmed].rfind(char::is_whitespace).map_or(0, |i| i + 1);
        self.text.truncate(start);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reads_the_prompt_folder() {
        assert_eq!(prompt_mark(b"\x1b]7;file://mac.local/Users/me/my%20app\x07$ "), Some(PathBuf::from("/Users/me/my app")));
        assert_eq!(prompt_mark(b"\x1b]9;9;C:\\Users\\me\x1b\\PS> "), Some(PathBuf::from("C:\\Users\\me")));
        assert_eq!(prompt_mark(b"plain output"), None);
    }

    #[test]
    fn spots_agents_typed_by_hand() {
        let mut line = Line::default();
        assert_eq!(line.feed(b"cla"), None);
        assert_eq!(line.feed(b"ude --resume\r").as_deref(), Some("claude --resume"));
        assert_eq!(agent_of("claude --resume"), Some("claude"));
        assert_eq!(agent_of("C:\\tools\\codex.exe"), Some("codex"));
        assert_eq!(agent_of("ls -la"), None);
        assert_eq!(line.feed(b"gemini\x7f\x7f\x7f\x7f\x7f\x7fls\r").as_deref(), Some("ls"));
        assert_eq!(line.feed(b"\x1b[200~codex\x1b[201~\r").as_deref(), Some("codex"));
    }

    #[test]
    fn loads_the_agent_commands_in_each_shell() {
        let dir = Path::new("/step/bin");
        let path = |p: PathBuf| p.to_string_lossy().into_owned();
        let mut env = Vec::new();
        assert_eq!(wrap("/bin/bash", vec!["-l".into()], &mut env, dir), ["--rcfile".to_string(), path(dir.join("bash").join("rc")), "-i".into()]);
        let mut env = Vec::new();
        assert_eq!(wrap("/bin/zsh", vec!["-l".into()], &mut env, dir), ["-l"]);
        assert!(env.iter().any(|(k, v)| k == "ZDOTDIR" && *v == path(dir.join("zsh"))));
        let mut env = vec![("STEP_REAL_CLAUDE".into(), "claude.cmd".into())];
        let args = wrap("pwsh.exe", vec!["-NoLogo".into()], &mut env, dir);
        assert_eq!(&args[..3], ["-NoLogo", "-NoExit", "-Command"]);
        assert!(args[3].contains("function claude"));
        assert_eq!(wrap("/bin/zsh", vec!["-c".into(), "exec claude".into()], &mut Vec::new(), dir), ["-c", "exec claude"]);
    }
}
