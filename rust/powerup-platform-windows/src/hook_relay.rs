//! The hook relay (#167, DESIGN v2.33): what a Claude Code hook runs on
//! Windows, `powerup.exe hook-relay`.
//!
//! It reads the event from stdin, starts a detached copy of itself to post
//! it, and exits 0 at once, so Claude never waits for PowerUp and a closed
//! or busy app costs nothing. The copy posts `POST /event` to 127.0.0.1
//! with the `X-PowerUp-Token` header, as the macOS hook script's curl does,
//! and gives up after a second.

use std::io::{self, Read, Write};
use std::net::{Ipv4Addr, SocketAddr, TcpStream};
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::time::Duration;

use powerup_core::hooks::parse_relay_config;

/// How long a post may take, connecting and answering each.
pub const POST_TIMEOUT: Duration = Duration::from_secs(1);

/// Where the relay configuration lives: `%LOCALAPPDATA%\PowerUp` on
/// Windows (the token is per machine), the platform's local data folder
/// elsewhere.
pub fn default_config_path() -> PathBuf {
    let base = std::env::var_os("LOCALAPPDATA")
        .or_else(|| std::env::var_os("XDG_DATA_HOME"))
        .map(PathBuf::from)
        .or_else(|| {
            std::env::var_os("HOME").map(|home| PathBuf::from(home).join(".local").join("share"))
        })
        .unwrap_or_default();
    base.join("PowerUp").join("hook-relay.json")
}

/// The request the relay sends, as the hook script's curl sends it.
pub fn event_request(port: u16, token: &str, payload: &[u8]) -> Vec<u8> {
    let mut request = format!(
        "POST /event HTTP/1.1\r\nHost: 127.0.0.1:{port}\r\nContent-Type: application/json\r\nX-PowerUp-Token: {token}\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
        payload.len()
    )
    .into_bytes();
    request.extend_from_slice(payload);
    request
}

/// Posts one event and reads (and ignores) the answer.
pub fn post(port: u16, token: &str, payload: &[u8]) -> io::Result<()> {
    let address = SocketAddr::from((Ipv4Addr::LOCALHOST, port));
    let mut stream = TcpStream::connect_timeout(&address, POST_TIMEOUT)?;
    stream.set_write_timeout(Some(POST_TIMEOUT))?;
    stream.set_read_timeout(Some(POST_TIMEOUT))?;
    // A token with a line break would split the header; the config
    // parser already refuses an empty one.
    let token: String = token.chars().filter(|c| *c != '\r' && *c != '\n').collect();
    stream.write_all(&event_request(port, &token, payload))?;
    let mut answer = Vec::new();
    let _ = stream.read_to_end(&mut answer);
    Ok(())
}

/// The posting half, run by the detached copy: stdin is the payload.
pub fn post_from_stdin(config_path: &Path) {
    let mut payload = Vec::new();
    if io::stdin().read_to_end(&mut payload).is_err() {
        return;
    }
    let Some((port, token)) = std::fs::read(config_path)
        .ok()
        .and_then(|bytes| parse_relay_config(&bytes))
    else {
        return;
    };
    let _ = post(port, &token, &payload);
}

/// The hook's half: read the event, hand it to a detached copy of this
/// program (`<program> hook-relay --post --config <path>`), return. Every
/// failure is silent: a hook must never disturb Claude.
pub fn relay(program: &Path, config_path: &Path) {
    let mut payload = Vec::new();
    if io::stdin().read_to_end(&mut payload).is_err() || payload.is_empty() {
        return;
    }
    let mut command = Command::new(program);
    command
        .arg("hook-relay")
        .arg("--post")
        .arg("--config")
        .arg(config_path)
        .stdin(Stdio::piped())
        // Never Claude's pipes: it waits for every holder of them to close.
        .stdout(Stdio::null())
        .stderr(Stdio::null());
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        const DETACHED_PROCESS: u32 = 0x0000_0008;
        const CREATE_NEW_PROCESS_GROUP: u32 = 0x0000_0200;
        const CREATE_NO_WINDOW: u32 = 0x0800_0000;
        command.creation_flags(DETACHED_PROCESS | CREATE_NEW_PROCESS_GROUP | CREATE_NO_WINDOW);
    }
    let Ok(mut child) = command.spawn() else {
        return;
    };
    if let Some(mut stdin) = child.stdin.take() {
        let _ = stdin.write_all(&payload);
    }
    // Not waited for: the copy outlives this process.
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_request_is_what_curl_sends() {
        let request =
            String::from_utf8(event_request(48738, "tok", b"{\"a\":1}")).unwrap_or_default();
        assert!(request.starts_with("POST /event HTTP/1.1\r\n"));
        assert!(request.contains("\r\nX-PowerUp-Token: tok\r\n"));
        assert!(request.contains("\r\nContent-Length: 7\r\n"));
        assert!(request.ends_with("\r\n\r\n{\"a\":1}"));
    }

    #[test]
    fn the_config_lives_under_powerup() {
        let path = default_config_path();
        assert!(
            path.ends_with(Path::new("PowerUp").join("hook-relay.json")),
            "{path:?}"
        );
    }
}
