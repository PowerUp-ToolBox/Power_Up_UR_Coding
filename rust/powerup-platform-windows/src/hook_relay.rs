//! The hook relay (#167, DESIGN v2.33, v2.58): what a Claude Code hook
//! runs on Windows and Linux, `"<powerup>" hook-relay`.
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
    // Its own process group, so a hook runner that kills the hook's group
    // when the hook returns can't take the post with it.
    #[cfg(unix)]
    {
        use std::os::unix::process::CommandExt;
        command.process_group(0);
    }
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

/// 16 bytes from the operating system's secure random source:
/// `BCryptGenRandom` with the system-preferred generator on Windows,
/// `/dev/urandom` on unix. `None` when the source fails.
fn random_bytes() -> Option<[u8; 16]> {
    let mut bytes = [0u8; 16];
    #[cfg(windows)]
    {
        use windows_sys::Win32::Security::Cryptography::{
            BCryptGenRandom, BCRYPT_USE_SYSTEM_PREFERRED_RNG,
        };
        // SAFETY: the buffer is 16 writable bytes and its length is passed;
        // a null algorithm handle is what the system-preferred flag asks for.
        let status = unsafe {
            BCryptGenRandom(
                std::ptr::null_mut(),
                bytes.as_mut_ptr(),
                bytes.len() as u32,
                BCRYPT_USE_SYSTEM_PREFERRED_RNG,
            )
        };
        (status >= 0).then_some(bytes)
    }
    #[cfg(unix)]
    {
        let mut source = std::fs::File::open("/dev/urandom").ok()?;
        source.read_exact(&mut bytes).ok()?;
        Some(bytes)
    }
    #[cfg(not(any(windows, unix)))]
    {
        let _ = &mut bytes;
        None
    }
}

/// A fresh listener token (DESIGN v2.58 A): a version-4 UUID in upper
/// case, as macOS `UUID().uuidString` spells it, from the system's secure
/// random source. `None` when that source fails: the app then has no
/// token, no listener and says why, rather than mint a guessable one.
pub fn new_token() -> Option<String> {
    let mut bytes = random_bytes()?;
    bytes[6] = (bytes[6] & 0x0F) | 0x40;
    bytes[8] = (bytes[8] & 0x3F) | 0x80;
    let hex: String = bytes.iter().map(|byte| format!("{byte:02X}")).collect();
    Some(format!(
        "{}-{}-{}-{}-{}",
        &hex[..8],
        &hex[8..12],
        &hex[12..16],
        &hex[16..20],
        &hex[20..]
    ))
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
    fn new_token_is_a_random_v4_uuid() {
        let token = new_token().unwrap_or_default();
        assert_eq!(token.len(), 36, "{token}");
        let parts: Vec<&str> = token.split('-').collect();
        assert_eq!(
            parts.iter().map(|part| part.len()).collect::<Vec<_>>(),
            [8, 4, 4, 4, 12]
        );
        assert!(token.chars().all(|c| c == '-'
            || c.is_ascii_digit()
            || c.is_ascii_uppercase() && c.is_ascii_hexdigit()));
        assert_eq!(&token[14..15], "4", "version 4");
        assert!(matches!(&token[19..20], "8" | "9" | "A" | "B"), "{token}");
        assert_ne!(new_token(), new_token());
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
