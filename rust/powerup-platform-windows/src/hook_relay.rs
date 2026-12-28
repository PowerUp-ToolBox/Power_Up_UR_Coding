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

/// The most of an answer the relay reads; PowerUp's are a few bytes.
const MAX_ANSWER_BYTES: usize = 64 * 1024;

/// Reads one HTTP answer: its head (after any `1xx` interim answers) and
/// then its `Content-Length` body, and nothing more. It never waits for the
/// server to close: the relay closes first (DESIGN v2.68 B). Stops early
/// at the end of the stream, an error or [`MAX_ANSWER_BYTES`].
fn read_answer(stream: &mut impl Read) -> Vec<u8> {
    let mut answer = Vec::new();
    let mut chunk = [0u8; 1024];
    loop {
        if let Some(end) = answer.windows(4).position(|four| four == b"\r\n\r\n") {
            let head = String::from_utf8_lossy(&answer[..end]).into_owned();
            if head.starts_with("HTTP/1.1 1") || head.starts_with("HTTP/1.0 1") {
                answer.drain(..end + 4);
                continue;
            }
            let length = head
                .split("\r\n")
                .skip(1)
                .find_map(|line| {
                    let (name, value) = line.split_once(':')?;
                    name.trim()
                        .eq_ignore_ascii_case("content-length")
                        .then(|| value.trim().parse::<usize>().ok())
                        .flatten()
                })
                .unwrap_or(0);
            if answer.len() >= end.saturating_add(4).saturating_add(length) {
                return answer;
            }
        }
        if answer.len() >= MAX_ANSWER_BYTES {
            return answer;
        }
        match stream.read(&mut chunk) {
            Ok(0) => return answer,
            Ok(read) => answer.extend_from_slice(&chunk[..read]),
            Err(error) if error.kind() == io::ErrorKind::Interrupted => {}
            Err(_) => return answer,
        }
    }
}

/// Posts one event and reads (and ignores) the answer. The relay closes
/// as soon as it has the answer, before PowerUp does, so the TIME_WAIT is
/// on this passing port and never on the listener's (DESIGN v2.68 B): on
/// Windows one there would keep PowerUp's exclusive bind from coming back
/// after a quick restart.
pub fn post(port: u16, token: &str, payload: &[u8]) -> io::Result<()> {
    let address = SocketAddr::from((Ipv4Addr::LOCALHOST, port));
    let mut stream = TcpStream::connect_timeout(&address, POST_TIMEOUT)?;
    stream.set_write_timeout(Some(POST_TIMEOUT))?;
    stream.set_read_timeout(Some(POST_TIMEOUT))?;
    // A token with a line break would split the header; the config
    // parser already refuses an empty one.
    let token: String = token.chars().filter(|c| *c != '\r' && *c != '\n').collect();
    stream.write_all(&event_request(port, &token, payload))?;
    let _ = read_answer(&mut stream);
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

    /// A reader that hands out its pieces one read at a time and records
    /// a read past the last one (which would block on a socket).
    struct Pieces {
        pieces: std::collections::VecDeque<Vec<u8>>,
        read_past: bool,
    }

    impl Pieces {
        fn new(pieces: &[&[u8]]) -> Pieces {
            Pieces {
                pieces: pieces.iter().map(|piece| piece.to_vec()).collect(),
                read_past: false,
            }
        }
    }

    impl Read for Pieces {
        fn read(&mut self, buffer: &mut [u8]) -> io::Result<usize> {
            let Some(mut piece) = self.pieces.pop_front() else {
                self.read_past = true;
                return Err(io::ErrorKind::WouldBlock.into());
            };
            let count = piece.len().min(buffer.len());
            buffer[..count].copy_from_slice(&piece[..count]);
            if count < piece.len() {
                self.pieces.push_front(piece.split_off(count));
            }
            Ok(count)
        }
    }

    #[test]
    fn the_relay_stops_reading_at_the_end_of_a_204() {
        let mut stream =
            Pieces::new(&[b"HTTP/1.1 204 No Content\r\nConn", b"ection: close\r\n\r\n"]);
        let answer = read_answer(&mut stream);
        assert_eq!(
            answer,
            b"HTTP/1.1 204 No Content\r\nConnection: close\r\n\r\n"
        );
        assert!(!stream.read_past, "it never waits for the server to close");
    }

    #[test]
    fn the_relay_reads_a_body_by_its_length_and_skips_a_continue() {
        let mut stream = Pieces::new(&[
            b"HTTP/1.1 100 Continue\r\n\r\n",
            b"HTTP/1.1 401 Unauthorized\r\ncontent-length: 4\r\n\r\nno",
            b"pe",
        ]);
        let answer = read_answer(&mut stream);
        assert!(answer.ends_with(b"\r\n\r\nnope"), "{answer:?}");
        assert!(!stream.read_past);
        // A server that closes early ends the read too.
        let mut short = Pieces::new(&[b"HTTP/1.1 200 OK\r\nContent-Length: 9\r\n\r\nab"]);
        assert!(read_answer(&mut short).ends_with(b"ab"));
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
