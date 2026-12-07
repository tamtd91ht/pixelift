//! Claude through the Claude Code CLI.
//!
//! Pixelift runs `claude -p` (print mode) with the token from `claude setup-token`
//! (`sk-ant-oat…`, passed as `CLAUDE_CODE_OAUTH_TOKEN`) or a Console API key (`sk-ant-api…`,
//! passed as `ANTHROPIC_API_KEY`). With no token the CLI uses its own sign-in on this machine.
//!
//! Each run gets a clean environment and its own temporary folder: no built-in tools, no MCP
//! servers, no settings or CLAUDE.md files, no saved session. The request is one stream-json user
//! message (images as base64 blocks), and the answer is constrained by `--json-schema`. Anything
//! that looks like a key is removed from text shown to the user.

use std::io::{Read, Write};
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::time::{Duration, Instant};

use serde_json::{Value, json};

use crate::claude::{self, Plan, PlanContext, PlanInput, Review, ReviewInput};
use crate::{Error, Result};

pub const SERVICE: &str = "Claude Code";

/// Model aliases the CLI understands; each points at the newest model of that line.
pub const MODELS: &[(&str, &str)] = &[
    ("opus", "Opus: phân tích ảnh sâu, cân bằng tốt (khuyên dùng)"),
    ("sonnet", "Sonnet: nhanh hơn, tốn ít hạn mức hơn"),
    ("haiku", "Haiku: nhanh nhất, kế hoạch đơn giản"),
    ("fable", "Fable: mạnh nhất, chậm và tốn hạn mức nhất"),
];
pub const DEFAULT_MODEL: &str = "opus";

/// Environment variables the CLI needs to run; everything else is left out.
const PASSTHROUGH: &[&str] = &[
    "PATH",
    "HOME",
    "USERPROFILE",
    "APPDATA",
    "LOCALAPPDATA",
    "PROGRAMDATA",
    "SYSTEMROOT",
    "SYSTEMDRIVE",
    "COMSPEC",
    "PATHEXT",
    "TEMP",
    "TMP",
    "TMPDIR",
    "LANG",
    "LC_ALL",
    "HTTPS_PROXY",
    "HTTP_PROXY",
    "NO_PROXY",
];

pub fn is_subscription_token(t: &str) -> bool {
    t.starts_with("sk-ant-oat")
}

/// A token from `claude setup-token` or a Console API key.
pub fn looks_like_token(t: &str) -> bool {
    let Some(rest) = t.strip_prefix("sk-ant-") else { return false };
    let Some((family, body)) = rest.split_once('-') else { return false };
    family.chars().all(|c| c.is_ascii_alphanumeric())
        && body.len() >= 20
        && body.chars().all(|c| c.is_ascii_alphanumeric() || c == '-' || c == '_')
}

/// `sk-ant-oat01-…AbCd`: enough to tell tokens apart without revealing one.
pub fn mask_token(t: &str) -> String {
    let prefix: String = t.splitn(4, '-').take(3).collect::<Vec<_>>().join("-");
    let tail: String = if t.len() >= 20 { t[t.len() - 4..].to_string() } else { String::new() };
    format!("{prefix}-…{tail}")
}

/// Replace anything that looks like an Anthropic key or token.
pub fn scrub(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    let mut rest = text;
    while let Some(i) = rest.find("sk-ant-") {
        out.push_str(&rest[..i]);
        let tail = &rest[i..];
        let end = tail.find(|c: char| !(c.is_ascii_alphanumeric() || c == '-' || c == '_')).unwrap_or(tail.len());
        out.push_str("sk-ant-***");
        rest = &tail[end..];
    }
    out.push_str(rest);
    out
}

/// Find the `claude` executable: `claude.exe` first, then the npm shim `claude.cmd`.
pub fn find_claude() -> Option<PathBuf> {
    let mut dirs: Vec<PathBuf> =
        std::env::var_os("PATH").map(|p| std::env::split_paths(&p).collect()).unwrap_or_default();
    if let Some(home) = std::env::var_os("USERPROFILE").or_else(|| std::env::var_os("HOME")) {
        dirs.push(Path::new(&home).join(".local").join("bin"));
    }
    if let Some(appdata) = std::env::var_os("APPDATA") {
        dirs.push(Path::new(&appdata).join("npm"));
    }
    let names: &[&str] = if cfg!(windows) { &["claude.exe", "claude.cmd"] } else { &["claude"] };
    names.iter().find_map(|n| dirs.iter().map(|d| d.join(n)).find(|p| p.is_file()))
}

pub const NO_CLI: &str = "Chưa tìm thấy Claude Code trên máy này. Cài Claude Code (https://claude.com/claude-code), \
                          rồi mở lại Pixelift.";

fn command(bin: &Path) -> Command {
    let is_cmd = bin.extension().is_some_and(|e| e.eq_ignore_ascii_case("cmd") || e.eq_ignore_ascii_case("bat"));
    let mut cmd = if is_cmd {
        let mut c = Command::new("cmd");
        c.arg("/c").arg(bin);
        c
    } else {
        Command::new(bin)
    };
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        cmd.creation_flags(0x0800_0000); // CREATE_NO_WINDOW
    }
    cmd
}

fn clean_env(cmd: &mut Command, token: &str) {
    cmd.env_clear();
    for (k, v) in std::env::vars_os() {
        if PASSTHROUGH.iter().any(|p| k.to_string_lossy().eq_ignore_ascii_case(p)) {
            cmd.env(k, v);
        }
    }
    if !token.is_empty() {
        cmd.env(if is_subscription_token(token) { "CLAUDE_CODE_OAUTH_TOKEN" } else { "ANTHROPIC_API_KEY" }, token);
    }
}

/// Flags for one planning run.
pub fn plan_args(model: &str) -> Vec<String> {
    json_args(model, &claude::output_schema())
}

/// Flags for one run whose answer must follow `schema`, with the system prompt in `system.md`.
fn json_args(model: &str, schema: &Value) -> Vec<String> {
    let mut a: Vec<String> = [
        "-p",
        "--input-format",
        "stream-json",
        "--output-format",
        "stream-json",
        "--verbose",
        "--tools",
        "",
        "--strict-mcp-config",
        "--setting-sources",
        "",
        "--no-session-persistence",
        "--system-prompt-file",
        "system.md",
        "--json-schema",
    ]
    .iter()
    .map(|s| s.to_string())
    .collect();
    a.push(schema.to_string());
    let model = model.trim();
    a.push("--model".into());
    a.push(if model.is_empty() { DEFAULT_MODEL.into() } else { model.into() });
    a
}

/// The single stream-json line sent on stdin.
pub fn build_input(input: &PlanInput) -> String {
    user_line(claude::user_content(input))
}

/// The stream-json line for a placement review.
pub fn build_review_input(input: &ReviewInput) -> String {
    user_line(claude::review_content(input))
}

fn user_line(content: Vec<Value>) -> String {
    let msg = json!({"type": "user", "message": {"role": "user", "content": content}});
    format!("{msg}\n")
}

/// What the CLI said, from its stream-json output.
#[derive(Debug, Default)]
pub struct Outcome {
    pub ok: bool,
    pub text: String,
    pub structured: Option<Value>,
    pub model: String,
    pub api_status: Option<u16>,
}

pub fn parse_stream(stdout: &str) -> Option<Outcome> {
    let mut model = String::new();
    let mut result = None;
    for line in stdout.lines() {
        let Ok(o) = serde_json::from_str::<Value>(line.trim()) else { continue };
        match o["type"].as_str() {
            Some("system") if o["subtype"] == "init" => model = o["model"].as_str().unwrap_or("").to_string(),
            Some("assistant") => {
                if let Some(m) = o["message"]["model"].as_str() {
                    model = m.to_string();
                }
            }
            Some("result") => {
                result = Some(Outcome {
                    ok: o["is_error"] != true && o["subtype"] == "success",
                    text: o["result"].as_str().unwrap_or("").to_string(),
                    structured: o.get("structured_output").filter(|v| v.is_object()).cloned(),
                    model: String::new(),
                    api_status: o["api_error_status"].as_u64().map(|s| s as u16),
                })
            }
            _ => {}
        }
    }
    result.map(|mut r| {
        r.model = model;
        r
    })
}

fn outcome_error(o: &Outcome) -> Error {
    let text = scrub(o.text.trim());
    let lower = text.to_lowercase();
    if o.api_status == Some(401)
        || lower.contains("invalid api key")
        || lower.contains("/login")
        || lower.contains("oauth token")
        || lower.contains("authentication")
    {
        return Error::BadKey(SERVICE.into());
    }
    if o.api_status == Some(429) || lower.contains("usage limit") || lower.contains("rate limit") {
        return Error::RateLimited(SERVICE.into(), text);
    }
    if lower.contains("refus") || lower.contains("usage policy") {
        return Error::Refused(SERVICE.into(), text);
    }
    Error::Api(SERVICE.into(), o.api_status.unwrap_or(0), if text.is_empty() { "không rõ lỗi".into() } else { text })
}

/// The structured answer in the CLI's output, and the model that gave it.
fn structured_answer(stdout: &str) -> Result<(Value, String)> {
    let o = parse_stream(stdout).ok_or_else(|| Error::BadResponse(SERVICE.into(), "không có kết quả".into()))?;
    if !o.ok {
        return Err(outcome_error(&o));
    }
    let answer = match o.structured.clone() {
        Some(v) => v,
        None => serde_json::from_str::<Value>(o.text.trim())
            .map_err(|_| Error::BadResponse(SERVICE.into(), "câu trả lời không đúng cấu trúc".into()))?,
    };
    Ok((answer, o.model))
}

/// Turn the CLI's output into a plan. Pure.
pub fn parse_plan_output(stdout: &str, instruction: &str, seed: u32, ctx: PlanContext) -> Result<Plan> {
    let (answer, model) = structured_answer(stdout)?;
    claude::parse_plan(&answer, instruction, seed, &model, ctx)
}

/// Turn the CLI's output into a placement verdict. Pure.
pub fn parse_review_output(stdout: &str, current: pixelift_core::layer::Placement) -> Result<Review> {
    let (answer, _) = structured_answer(stdout)?;
    claude::parse_review(&answer, current)
}

struct Output {
    status: Option<i32>,
    stdout: String,
    stderr: String,
}

/// Run the CLI in a fresh temporary folder, feed `input` on stdin, kill it after `timeout`.
fn run(
    bin: &Path,
    token: &str,
    args: &[String],
    input: &str,
    files: &[(&str, &str)],
    timeout: Duration,
) -> Result<Output> {
    let nanos = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(0, |d| d.as_nanos());
    let dir = std::env::temp_dir().join(format!("pixelift-claude-{}-{nanos}", std::process::id()));
    std::fs::create_dir_all(&dir).map_err(|e| Error::Api(SERVICE.into(), 0, e.to_string()))?;
    let result = (|| {
        for (name, content) in files {
            std::fs::write(dir.join(name), content).map_err(|e| Error::Api(SERVICE.into(), 0, e.to_string()))?;
        }
        let mut cmd = command(bin);
        cmd.args(args).current_dir(&dir).stdin(Stdio::piped()).stdout(Stdio::piped()).stderr(Stdio::piped());
        clean_env(&mut cmd, token);
        let mut child =
            cmd.spawn().map_err(|e| Error::Api(SERVICE.into(), 0, format!("không chạy được Claude Code: {e}")))?;
        wait_with_timeout(&mut child, input, timeout)
    })();
    let _ = std::fs::remove_dir_all(&dir);
    result
}

fn wait_with_timeout(child: &mut Child, input: &str, timeout: Duration) -> Result<Output> {
    let mut stdin = child.stdin.take();
    let data = input.as_bytes().to_vec();
    let writer = std::thread::spawn(move || {
        if let Some(s) = stdin.as_mut() {
            let _ = s.write_all(&data);
        }
        drop(stdin);
    });
    let reader = |pipe: Option<Box<dyn Read + Send>>| {
        std::thread::spawn(move || {
            let mut buf = Vec::new();
            if let Some(mut p) = pipe {
                let _ = p.read_to_end(&mut buf);
            }
            String::from_utf8_lossy(&buf).into_owned()
        })
    };
    let out_t = reader(child.stdout.take().map(|p| Box::new(p) as Box<dyn Read + Send>));
    let err_t = reader(child.stderr.take().map(|p| Box::new(p) as Box<dyn Read + Send>));
    let started = Instant::now();
    let status = loop {
        match child.try_wait() {
            Ok(Some(s)) => break s.code(),
            Ok(None) if started.elapsed() > timeout => {
                kill_tree(child);
                let _ = writer.join();
                return Err(Error::Timeout(SERVICE.into()));
            }
            Ok(None) => std::thread::sleep(Duration::from_millis(100)),
            Err(e) => return Err(Error::Api(SERVICE.into(), 0, e.to_string())),
        }
    };
    let _ = writer.join();
    Ok(Output { status, stdout: out_t.join().unwrap_or_default(), stderr: err_t.join().unwrap_or_default() })
}

/// Stop the CLI and anything it started (through `cmd /c` a plain kill only stops the shell).
fn kill_tree(child: &mut Child) {
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        let _ = Command::new("taskkill")
            .args(["/PID", &child.id().to_string(), "/T", "/F"])
            .creation_flags(0x0800_0000)
            .status();
    }
    let _ = child.kill();
    let _ = child.wait();
}

fn no_result(out: &Output) -> Error {
    let why = scrub(out.stderr.trim());
    let why: String = why.chars().take(400).collect();
    Error::Api(
        SERVICE.into(),
        0,
        if why.is_empty() {
            format!("Claude Code dừng mà không trả kết quả (mã {:?})", out.status)
        } else {
            why
        },
    )
}

/// Ask Claude for a plan. `input_line` comes from [`build_input`]. Blocks for 10 to 120 seconds.
pub fn plan(
    bin: &Path,
    token: &str,
    model: &str,
    input_line: &str,
    instruction: &str,
    seed: u32,
    ctx: PlanContext,
) -> Result<Plan> {
    let system = claude::system_prompt();
    let out = run(bin, token, &plan_args(model), input_line, &[("system.md", &system)], Duration::from_secs(300))?;
    if parse_stream(&out.stdout).is_none() {
        return Err(no_result(&out));
    }
    parse_plan_output(&out.stdout, instruction, seed, ctx)
}

/// Ask Claude to look at an inserted subject and accept it or move it. `input_line` comes from
/// [`build_review_input`]. Blocks for 10 to 90 seconds.
pub fn review(
    bin: &Path,
    token: &str,
    model: &str,
    input_line: &str,
    current: pixelift_core::layer::Placement,
) -> Result<Review> {
    let system = claude::review_prompt();
    let args = json_args(model, &claude::review_schema());
    let out = run(bin, token, &args, input_line, &[("system.md", &system)], Duration::from_secs(240))?;
    if parse_stream(&out.stdout).is_none() {
        return Err(no_result(&out));
    }
    parse_review_output(&out.stdout, current)
}

/// A tiny request that proves the token works. Returns the model that answered.
pub fn check(bin: &Path, token: &str, model: &str) -> Result<String> {
    let mut args: Vec<String> = [
        "-p",
        "--output-format",
        "stream-json",
        "--verbose",
        "--tools",
        "",
        "--strict-mcp-config",
        "--setting-sources",
        "",
        "--no-session-persistence",
        "--model",
    ]
    .iter()
    .map(|s| s.to_string())
    .collect();
    args.push(if model.trim().is_empty() { DEFAULT_MODEL.into() } else { model.trim().into() });
    let out = run(bin, token, &args, "Reply with the single word: ok", &[], Duration::from_secs(90))?;
    let o = parse_stream(&out.stdout).ok_or_else(|| no_result(&out))?;
    if o.ok { Ok(o.model) } else { Err(outcome_error(&o)) }
}

/// Open a terminal window running `claude setup-token`; the user signs in with their Claude plan
/// in the browser, and the terminal prints the token to paste into Settings.
pub fn open_setup_token(bin: &Path) -> std::result::Result<(), String> {
    #[cfg(windows)]
    let spawned = Command::new("cmd")
        .args(["/c", "start", "Pixelift - claude setup-token", "cmd", "/k"])
        .arg(bin)
        .arg("setup-token")
        .spawn();
    #[cfg(not(windows))]
    let spawned = Command::new(bin).arg("setup-token").spawn();
    spawned.map(|_| ()).map_err(|e| format!("Không mở được cửa sổ lấy token: {e}"))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn tokens_are_routed_masked_and_scrubbed() {
        let oat = "sk-ant-oat01-abcdefghijklmnopqrstuvwxyz0123";
        let api = "sk-ant-api03-abcdefghijklmnopqrstuvwxyz0123";
        assert!(looks_like_token(oat) && looks_like_token(api));
        assert!(!looks_like_token("sk-ant-oat01-short") && !looks_like_token("hello"));
        assert!(is_subscription_token(oat) && !is_subscription_token(api));
        assert_eq!(mask_token(oat), "sk-ant-oat01-…0123");
        assert_eq!(scrub(&format!("bad token {oat}, try again")), "bad token sk-ant-***, try again");
    }

    #[test]
    fn the_missing_cli_message_is_one_clean_line() {
        assert!(!NO_CLI.contains("  ") && !NO_CLI.contains('\n'), "{NO_CLI:?}");
    }

    #[test]
    fn plan_args_constrain_the_cli() {
        let a = plan_args("");
        for f in ["-p", "--no-session-persistence", "--strict-mcp-config", "--json-schema", "--system-prompt-file"] {
            assert!(a.iter().any(|x| x == f), "{f}");
        }
        let tools = a.iter().position(|x| x == "--tools").expect("tools");
        assert_eq!(a[tools + 1], "", "no built-in tools");
        assert_eq!(a.last().map(String::as_str), Some(DEFAULT_MODEL));
        assert_eq!(plan_args(" sonnet ").last().map(String::as_str), Some("sonnet"));
    }

    // Shape recorded from a real `claude -p --output-format stream-json --json-schema` run.
    const OK_STREAM: &str = r#"{"type":"system","subtype":"init","model":"claude-opus-5-5","tools":[]}
{"type":"assistant","message":{"model":"claude-opus-5-5","content":[{"type":"tool_use","name":"StructuredOutput","input":{}}]}}
{"type":"result","subtype":"success","is_error":false,"api_error_status":null,"result":"{}","structured_output":{"kind":"adjust","message":"Ảnh tối.","summary":"Tăng sáng.","cannot_fix":[],"steps":[{"op":"exposure","params":[{"name":"ev","value":0.5}],"strength":1,"why":"Tối"}],"generate_prompt":""}}"#;

    #[test]
    fn parses_a_successful_run() {
        let p = parse_plan_output(OK_STREAM, "tăng sáng", 3, PlanContext::default()).expect("plan");
        assert_eq!(p.kind, claude::Kind::Adjust);
        assert_eq!(p.model, "claude-opus-5-5");
        let ev = p.recipe.steps.iter().find(|s| s.op == "exposure").expect("ev");
        assert_eq!(ev.params["ev"], 0.5);
    }

    #[test]
    fn failed_runs_become_plain_errors() {
        let auth = r#"{"type":"result","subtype":"success","is_error":true,"api_error_status":401,"result":"Invalid API key · Please run /login"}"#;
        assert!(matches!(parse_plan_output(auth, "x", 1, PlanContext::default()), Err(Error::BadKey(_))));
        let limit = r#"{"type":"result","subtype":"success","is_error":true,"api_error_status":429,"result":"Claude AI usage limit reached"}"#;
        assert!(matches!(parse_plan_output(limit, "x", 1, PlanContext::default()), Err(Error::RateLimited(..))));
        assert!(matches!(parse_plan_output("not json", "x", 1, PlanContext::default()), Err(Error::BadResponse(..))));
        // A text answer without structured output still parses when it is the JSON itself.
        let text = r#"{"type":"result","subtype":"success","is_error":false,"result":"{\"kind\":\"none\",\"message\":\"Ảnh đã ổn.\",\"summary\":\"\",\"cannot_fix\":[],\"steps\":[],\"generate_prompt\":\"\"}"}"#;
        assert_eq!(parse_plan_output(text, "x", 1, PlanContext::default()).expect("plan").kind, claude::Kind::None);
    }

    #[test]
    fn input_is_one_stream_json_user_message() {
        let photo = crate::ImageBytes { mime: "image/jpeg", bytes: vec![1, 2, 3], width: 10, height: 10 };
        let facts = std::collections::BTreeMap::new();
        let current = pixelift_core::recipe::Recipe::neutral(1);
        let input = PlanInput {
            instruction: "tăng sáng",
            photo: &photo,
            references: &[],
            facts: &facts,
            current: &current,
            has_mask: false,
            image_provider: None,
            local_models: &[],
            history: &[],
        };
        let line = build_input(&input);
        assert!(line.ends_with('\n') && line.matches('\n').count() == 1);
        let v: Value = serde_json::from_str(line.trim()).expect("json");
        assert_eq!(v["type"], "user");
        assert_eq!(v["message"]["content"][1]["type"], "image");
    }
}
