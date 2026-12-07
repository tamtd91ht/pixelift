//! Signing in to the Claude API with a Claude Console account instead of an API key.
//!
//! Anthropic's `ant` CLI does the browser sign-in (`ant auth login`) and keeps the tokens in its
//! own store. Pixelift never reads that store: before each request it asks
//! `ant auth print-credentials --access-token` for a fresh access token (the CLI renews it when
//! needed) and sends it as `Authorization: Bearer`. The token stays on this side of the app.

use std::path::{Path, PathBuf};
use std::process::Command;

use serde::Serialize;

fn quiet(cmd: &mut Command) -> &mut Command {
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        cmd.creation_flags(0x0800_0000); // CREATE_NO_WINDOW
    }
    // An exported key or token would override the sign-in inside `ant`.
    cmd.env_remove("ANTHROPIC_API_KEY").env_remove("ANTHROPIC_AUTH_TOKEN")
}

/// Find Anthropic's `ant.exe`. Only the `.exe` counts: Apache Ant installs `ant.bat`/`ant.cmd`.
pub fn find_ant() -> Option<PathBuf> {
    let exe = if cfg!(windows) { "ant.exe" } else { "ant" };
    let mut dirs: Vec<PathBuf> =
        std::env::var_os("PATH").map(|p| std::env::split_paths(&p).collect()).unwrap_or_default();
    if let Some(gopath) = std::env::var_os("GOPATH") {
        dirs.extend(std::env::split_paths(&gopath).map(|p| p.join("bin")));
    }
    if let Some(home) = std::env::var_os("USERPROFILE").or_else(|| std::env::var_os("HOME")) {
        dirs.push(Path::new(&home).join("go").join("bin"));
    }
    if let Some(local) = std::env::var_os("LOCALAPPDATA") {
        dirs.push(Path::new(&local).join("Programs").join("ant"));
    }
    dirs.into_iter().map(|d| d.join(exe)).find(|p| p.is_file())
}

pub const NO_ANT: &str = "Chưa cài công cụ dòng lệnh “ant” của Anthropic. Cài từ https://github.com/anthropics/anthropic-cli/releases (bản Windows) hoặc bằng lệnh: go install github.com/anthropics/anthropic-cli/v2/cmd/ant@latest";

/// A fresh access token from the active `ant` profile.
pub fn access_token() -> Result<String, String> {
    let ant = find_ant().ok_or(NO_ANT)?;
    let out = quiet(&mut Command::new(&ant))
        .args(["auth", "print-credentials", "--access-token"])
        .output()
        .map_err(|e| format!("Không chạy được “ant”: {e}"))?;
    let token = String::from_utf8_lossy(&out.stdout).trim().to_string();
    if out.status.success() && !token.is_empty() && !token.contains(char::is_whitespace) && !token.starts_with('{') {
        return Ok(token);
    }
    let stderr = String::from_utf8_lossy(&out.stderr);
    // "not logged in" is already what the message says; anything else is worth showing.
    let why: String =
        if stderr.contains("not logged in") { String::new() } else { stderr.trim().chars().take(240).collect() };
    Err(format!(
        "Chưa đăng nhập Claude Console, hoặc phiên đăng nhập đã hết hạn. Bấm “Đăng nhập” trong Cài đặt để đăng nhập lại.{}",
        if why.is_empty() { String::new() } else { format!(" (ant: {why})") }
    ))
}

#[derive(Serialize)]
pub struct ConsoleStatus {
    pub ant_path: Option<String>,
    pub signed_in: bool,
    pub detail: String,
}

/// Is `ant` installed and signed in? Asking for a token is the real test (and renews it).
pub fn status() -> ConsoleStatus {
    let Some(ant) = find_ant() else {
        return ConsoleStatus { ant_path: None, signed_in: false, detail: NO_ANT.into() };
    };
    let ant_path = Some(ant.to_string_lossy().into_owned());
    match access_token() {
        Ok(_) => ConsoleStatus { ant_path, signed_in: true, detail: "Đã đăng nhập Claude Console.".into() },
        Err(e) => ConsoleStatus { ant_path, signed_in: false, detail: e },
    }
}

/// Open a terminal window running `ant auth login`; the sign-in finishes in the browser.
pub fn open_login() -> Result<(), String> {
    let ant = find_ant().ok_or(NO_ANT)?;
    #[cfg(windows)]
    let spawned = Command::new("cmd")
        .args(["/c", "start", "Pixelift - đăng nhập Claude Console"])
        .arg(&ant)
        .args(["auth", "login"])
        .env_remove("ANTHROPIC_API_KEY")
        .env_remove("ANTHROPIC_AUTH_TOKEN")
        .spawn();
    #[cfg(not(windows))]
    let spawned = Command::new(&ant).args(["auth", "login"]).spawn();
    spawned.map(|_| ()).map_err(|e| format!("Không mở được cửa sổ đăng nhập: {e}"))
}
