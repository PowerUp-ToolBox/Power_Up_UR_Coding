//! The loopback socket host (#167, DESIGN v2.33, v2.68): the listener
//! policy's sockets and timers on 127.0.0.1. It runs on every OS, so the
//! same host runs the end-to-end test everywhere and serves Linux too.
//!
//! Two things are Windows-specific (DESIGN v2.68). The bind there is made
//! with WinSock calls and `SO_EXCLUSIVEADDRUSE`, so no other program can
//! bind the port beside PowerUp's listener (std's `TcpListener::bind`
//! elsewhere, where ports aren't shared that way). And an accepted stream
//! is reset rather than closed when PowerUp lets go of it before its peer
//! has closed, so the port is never held by a TIME_WAIT on PowerUp's side.
//!
//! Everything is non-blocking and driven by [`SocketHost::poll`]: accept,
//! read, flush, deadlines and the bind retry. The policy decides; this
//! file only moves bytes and reports.

use std::collections::{BTreeMap, VecDeque};
use std::io::{self, ErrorKind, Read, Write};
#[cfg(not(windows))]
use std::net::SocketAddr;
use std::net::{Ipv4Addr, Shutdown, TcpListener, TcpStream};
use std::time::{Duration, Instant};

use powerup_core::platform::{SocketEvent, SocketHost};
use powerup_core::protocol::listener::{BindError, ConnectionId};

/// How long a connection the policy closed waits, once everything it was
/// sent is flushed, for its peer to close first (DESIGN v2.68 B). The side
/// that closes first keeps the TIME_WAIT; it should be the client's
/// passing port, not the listener's. A peer still open after this is let
/// go anyway (reset on Windows).
pub const CLOSE_GRACE: Duration = Duration::from_secs(1);

/// `WSAEACCES`: on Windows a bind to a port in a reserved or excluded
/// range (Hyper-V, WSL, Docker), or to one another socket holds
/// exclusively, fails with it.
const WSAEACCES: i32 = 10013;
/// `WSAEADDRINUSE`: std already reads it as [`ErrorKind::AddrInUse`].
const WSAEADDRINUSE: i32 = 10048;

struct Connection {
    stream: TcpStream,
    outbox: Vec<u8>,
    /// Close once the outbox is empty and the peer has closed, or
    /// [`CLOSE_GRACE`] after the outbox emptied.
    closing: bool,
    /// When a closing connection with nothing left to send stops waiting
    /// for its peer.
    grace: Option<Instant>,
    /// A read returned the end of the stream: the peer closed first.
    peer_ended: bool,
    deadline: Option<Instant>,
}

/// Whether a failed bind means "this port is taken" (DESIGN v2.68 C):
/// `AddrInUse` on every OS, and on Windows also `WSAEACCES` (or a raw
/// `WSAEADDRINUSE`) from the bind call itself. `windows_bind` is true only
/// for an error of WinSock's `bind`, never of the socket, option or
/// listen calls before and after it. Pure, so its table runs on every OS.
fn port_taken(kind: ErrorKind, raw: Option<i32>, windows_bind: bool) -> bool {
    kind == ErrorKind::AddrInUse || windows_bind && matches!(raw, Some(WSAEACCES | WSAEADDRINUSE))
}

/// A failed bind as the policy reads it: a taken port is
/// [`BindError::AddressInUse`], which it retries and Settings words as
/// "Port N is already in use"; anything else is the OS's own text.
fn bind_error(error: &io::Error, windows_bind: bool) -> BindError {
    if port_taken(error.kind(), error.raw_os_error(), windows_bind) {
        BindError::AddressInUse
    } else {
        BindError::Other(error.to_string())
    }
}

/// The listening socket on 127.0.0.1:`port`, everywhere but Windows:
/// std's bind, unchanged.
#[cfg(not(windows))]
fn bind_loopback(port: u16) -> Result<TcpListener, BindError> {
    TcpListener::bind(SocketAddr::from((Ipv4Addr::LOCALHOST, port)))
        .map_err(|error| bind_error(&error, false))
}

/// The listening socket on 127.0.0.1:`port` on Windows (DESIGN v2.68 B),
/// held with `SO_EXCLUSIVEADDRUSE`: a second socket can't bind the port,
/// `SO_REUSEADDR` or not. Made as std makes one (not inherited by child
/// processes, overlapped, a backlog of 128), then handed to std.
#[cfg(windows)]
fn bind_loopback(port: u16) -> Result<TcpListener, BindError> {
    use std::os::windows::io::{FromRawSocket, OwnedSocket, RawSocket};
    use std::sync::Once;
    use windows_sys::Win32::Networking::WinSock::{
        bind, listen, setsockopt, WSAGetLastError, WSASocketW, WSAStartup, AF_INET, INVALID_SOCKET,
        IPPROTO_TCP, SOCKADDR, SOCKADDR_IN, SOCKET_ERROR, SOCK_STREAM, SOL_SOCKET,
        SO_EXCLUSIVEADDRUSE, WSADATA, WSA_FLAG_NO_HANDLE_INHERIT, WSA_FLAG_OVERLAPPED,
    };

    // WinSock must be started before its first call; std starts it lazily,
    // only for its own sockets. Never cleaned up: it is counted per
    // process, and the process keeps using sockets.
    static STARTUP: Once = Once::new();
    STARTUP.call_once(|| {
        let mut data = WSADATA::default();
        // SAFETY: `data` is a writable WSADATA; 2.2 is the version std asks
        // for. A failure shows as the next call's error.
        let _ = unsafe { WSAStartup(0x0202, &mut data) };
    });
    // Read before the socket below is dropped, which could overwrite it.
    let last_error = |windows_bind: bool| {
        // SAFETY: no arguments; it reads this thread's last WinSock error.
        let code = unsafe { WSAGetLastError() };
        bind_error(&io::Error::from_raw_os_error(code), windows_bind)
    };

    // SAFETY: plain values and a null protocol info, as the call allows.
    let raw = unsafe {
        WSASocketW(
            i32::from(AF_INET),
            SOCK_STREAM,
            IPPROTO_TCP,
            std::ptr::null(),
            0,
            WSA_FLAG_OVERLAPPED | WSA_FLAG_NO_HANDLE_INHERIT,
        )
    };
    if raw == INVALID_SOCKET {
        return Err(last_error(false));
    }
    // Owned at once, so every return below closes it.
    // SAFETY: `raw` is a fresh, valid socket nothing else owns.
    let socket = unsafe { OwnedSocket::from_raw_socket(raw as RawSocket) };

    let exclusive: i32 = 1;
    // SAFETY: `raw` is open (owned above); the option value is an i32
    // passed by pointer with its size.
    let set = unsafe {
        setsockopt(
            raw,
            SOL_SOCKET,
            SO_EXCLUSIVEADDRUSE,
            std::ptr::from_ref(&exclusive).cast(),
            size_of::<i32>() as i32,
        )
    };
    if set == SOCKET_ERROR {
        return Err(last_error(false));
    }

    let mut address = SOCKADDR_IN {
        sin_family: AF_INET,
        sin_port: port.to_be(),
        ..SOCKADDR_IN::default()
    };
    address.sin_addr.S_un.S_addr = u32::from(Ipv4Addr::LOCALHOST).to_be();
    // SAFETY: `raw` is open; the address is a SOCKADDR_IN passed with its
    // own size, as an AF_INET bind takes it.
    let bound = unsafe {
        bind(
            raw,
            std::ptr::from_ref(&address).cast::<SOCKADDR>(),
            size_of::<SOCKADDR_IN>() as i32,
        )
    };
    if bound == SOCKET_ERROR {
        return Err(last_error(true));
    }
    // std's backlog; WinSock's own SOMAXCONN constant is the old value 5.
    // SAFETY: `raw` is open and bound.
    if unsafe { listen(raw, 128) } == SOCKET_ERROR {
        return Err(last_error(false));
    }
    Ok(TcpListener::from(socket))
}

/// On Windows, whether closing `stream` resets it (a zero linger) instead
/// of closing it gracefully (DESIGN v2.68 B). Every accepted stream starts
/// as a reset, so one PowerUp lets go of before its peer has closed (a
/// cancel, a refusal, a stop, a quit, the grace running out) leaves no
/// TIME_WAIT that would keep the exclusive bind from coming back. Once the
/// peer has closed, the stream closes gracefully: what was sent still
/// arrives, and the TIME_WAIT is the peer's. Nothing elsewhere: std's bind
/// sets `SO_REUSEADDR` there, so a TIME_WAIT never blocks it.
#[cfg(windows)]
fn reset_on_close(stream: &TcpStream, reset: bool) {
    use std::os::windows::io::AsRawSocket;
    use windows_sys::Win32::Networking::WinSock::{setsockopt, LINGER, SOL_SOCKET, SO_LINGER};
    let linger = LINGER {
        l_onoff: u16::from(reset),
        l_linger: 0,
    };
    // SAFETY: the stream's socket is open while it is borrowed; the option
    // value is a LINGER passed by pointer with its size. A failure keeps
    // the graceful close, which is only slower to rebind.
    let _ = unsafe {
        setsockopt(
            stream.as_raw_socket() as usize,
            SOL_SOCKET,
            SO_LINGER,
            std::ptr::from_ref(&linger).cast(),
            size_of::<LINGER>() as i32,
        )
    };
}

#[cfg(not(windows))]
fn reset_on_close(_stream: &TcpStream, _reset: bool) {}

/// Lets go of a stream: on Windows one whose peer hasn't closed is reset
/// (its zero linger, set at accept), so it isn't shut down first;
/// everything else is shut down and closed.
fn release(stream: TcpStream, peer_ended: bool) {
    if cfg!(windows) && !peer_ended {
        drop(stream);
    } else {
        let _ = stream.shutdown(Shutdown::Both);
    }
}

/// The listener's sockets on 127.0.0.1.
#[derive(Default)]
pub struct LoopbackSockets {
    listener: Option<(u64, TcpListener)>,
    /// Accepted streams waiting for the policy's admit or refuse, oldest
    /// first.
    pending: VecDeque<TcpStream>,
    connections: BTreeMap<ConnectionId, Connection>,
    retry: Option<(u64, Instant)>,
    events: Vec<SocketEvent>,
}

impl LoopbackSockets {
    pub fn new() -> Self {
        Self::default()
    }

    /// The port bound now, for a test that asked for port 0... the policy
    /// never does; a test binds a free port first and passes it.
    pub fn local_port(&self) -> Option<u16> {
        let (_, listener) = self.listener.as_ref()?;
        listener.local_addr().ok().map(|address| address.port())
    }

    fn flush(connection: &mut Connection) -> bool {
        while !connection.outbox.is_empty() {
            match connection.stream.write(&connection.outbox) {
                Ok(0) => return false,
                Ok(written) => {
                    connection.outbox.drain(..written);
                }
                Err(error) if error.kind() == ErrorKind::WouldBlock => return true,
                Err(error) if error.kind() == ErrorKind::Interrupted => {}
                Err(_) => return false,
            }
        }
        true
    }

    fn drop_connection(&mut self, connection: ConnectionId) {
        if let Some(gone) = self.connections.remove(&connection) {
            release(gone.stream, gone.peer_ended);
            self.events.push(SocketEvent::Closed { connection });
        }
    }
}

impl SocketHost for LoopbackSockets {
    fn listen(&mut self, generation: u64, port: u16) {
        self.listener = None;
        match bind_loopback(port).and_then(|listener| {
            listener
                .set_nonblocking(true)
                .map_err(|error| bind_error(&error, false))?;
            Ok(listener)
        }) {
            Ok(listener) => {
                self.listener = Some((generation, listener));
                self.events.push(SocketEvent::Ready { generation });
            }
            Err(error) => {
                self.events.push(SocketEvent::Failed { generation, error });
            }
        }
    }

    fn stop_listening(&mut self) {
        self.listener = None;
        self.retry = None;
        self.pending.clear();
    }

    fn admit(&mut self, connection: ConnectionId) {
        let Some(stream) = self.pending.pop_front() else {
            return;
        };
        if stream.set_nonblocking(true).is_err() {
            self.events.push(SocketEvent::Closed { connection });
            return;
        }
        let _ = stream.set_nodelay(true);
        self.connections.insert(
            connection,
            Connection {
                stream,
                outbox: Vec::new(),
                closing: false,
                grace: None,
                peer_ended: false,
                deadline: None,
            },
        );
    }

    fn refuse(&mut self) {
        if let Some(stream) = self.pending.pop_front() {
            release(stream, false);
        }
    }

    fn send(&mut self, connection: ConnectionId, bytes: &[u8]) {
        if let Some(open) = self.connections.get_mut(&connection) {
            open.outbox.extend_from_slice(bytes);
            if !Self::flush(open) {
                self.drop_connection(connection);
            }
        }
    }

    fn close(&mut self, connection: ConnectionId) {
        if let Some(open) = self.connections.get_mut(&connection) {
            open.closing = true;
        }
    }

    fn cancel(&mut self, connection: ConnectionId) {
        self.drop_connection(connection);
    }

    fn arm_deadline(&mut self, connection: ConnectionId, seconds: f64) {
        if let Some(open) = self.connections.get_mut(&connection) {
            open.deadline =
                Some(Instant::now() + Duration::from_secs_f64(seconds.clamp(0.0, 86_400.0)));
        }
    }

    fn schedule_retry(&mut self, generation: u64, seconds: f64) {
        self.retry = Some((
            generation,
            Instant::now() + Duration::from_secs_f64(seconds.clamp(0.0, 3_600.0)),
        ));
    }

    fn poll(&mut self) -> Vec<SocketEvent> {
        let now = Instant::now();
        if let Some((generation, due)) = self.retry {
            if due <= now {
                self.retry = None;
                self.events.push(SocketEvent::RetryFired { generation });
            }
        }
        if let Some((generation, listener)) = &self.listener {
            loop {
                match listener.accept() {
                    Ok((stream, peer)) => {
                        // 127.0.0.1 only: the bind already makes it so.
                        if !peer.ip().is_loopback() {
                            continue;
                        }
                        reset_on_close(&stream, true);
                        self.pending.push_back(stream);
                        self.events.push(SocketEvent::Accepted {
                            generation: *generation,
                        });
                    }
                    Err(error) if error.kind() == ErrorKind::Interrupted => {}
                    Err(_) => break,
                }
            }
        }
        let ids: Vec<ConnectionId> = self.connections.keys().copied().collect();
        for id in ids {
            let mut gone = false;
            let mut ended = false;
            if let Some(open) = self.connections.get_mut(&id) {
                let mut buffer = [0u8; 16 * 1024];
                loop {
                    match open.stream.read(&mut buffer) {
                        Ok(0) => {
                            ended = true;
                            if !open.peer_ended {
                                open.peer_ended = true;
                                reset_on_close(&open.stream, false);
                            }
                            break;
                        }
                        Ok(read) => self.events.push(SocketEvent::Received {
                            connection: id,
                            bytes: buffer[..read].to_vec(),
                        }),
                        Err(error) if error.kind() == ErrorKind::WouldBlock => break,
                        Err(error) if error.kind() == ErrorKind::Interrupted => {}
                        Err(_) => {
                            gone = true;
                            break;
                        }
                    }
                }
                if !gone && !Self::flush(open) {
                    gone = true;
                }
                // Closing: let go once the peer has closed too, or when the
                // grace runs out (DESIGN v2.68 B).
                if !gone && open.closing && open.outbox.is_empty() {
                    if open.peer_ended {
                        gone = true;
                    } else {
                        match open.grace {
                            None => open.grace = Some(now + CLOSE_GRACE),
                            Some(due) if due <= now => gone = true,
                            Some(_) => {}
                        }
                    }
                }
                if !gone && open.deadline.is_some_and(|due| due <= now) {
                    open.deadline = None;
                    self.events
                        .push(SocketEvent::DeadlineFired { connection: id });
                }
            }
            if ended {
                self.events
                    .push(SocketEvent::EndOfStream { connection: id });
            }
            if gone {
                self.drop_connection(id);
            }
        }
        std::mem::take(&mut self.events)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_taken_port_is_addr_in_use_everywhere_and_wsaeacces_from_a_windows_bind() {
        let table: [(ErrorKind, Option<i32>, bool, bool); 8] = [
            (ErrorKind::AddrInUse, None, false, true),
            (ErrorKind::AddrInUse, Some(WSAEADDRINUSE), true, true),
            (ErrorKind::Other, Some(WSAEADDRINUSE), true, true),
            (ErrorKind::PermissionDenied, Some(WSAEACCES), true, true),
            // Not from the bind call, or not on Windows: the OS's text.
            (ErrorKind::PermissionDenied, Some(WSAEACCES), false, false),
            (ErrorKind::PermissionDenied, Some(13), false, false),
            // WSAEINVAL
            (ErrorKind::InvalidInput, Some(10022), true, false),
            (ErrorKind::Other, None, true, false),
        ];
        for (kind, raw, windows_bind, taken) in table {
            assert_eq!(
                port_taken(kind, raw, windows_bind),
                taken,
                "{kind:?} {raw:?} {windows_bind}"
            );
        }
    }

    #[test]
    fn any_other_failure_keeps_the_os_text() {
        let error = io::Error::new(ErrorKind::PermissionDenied, "denied");
        assert_eq!(
            bind_error(&error, false),
            BindError::Other(String::from("denied"))
        );
        let taken = io::Error::new(ErrorKind::AddrInUse, "in use");
        assert_eq!(bind_error(&taken, false), BindError::AddressInUse);
    }

    #[test]
    fn the_bind_is_on_loopback() {
        let listener = bind_loopback(0).unwrap_or_else(|error| panic!("{error:?}"));
        let address = listener
            .local_addr()
            .unwrap_or_else(|error| panic!("{error}"));
        assert_eq!(address.ip(), Ipv4Addr::LOCALHOST);
        assert_ne!(address.port(), 0);
    }

    #[cfg(windows)]
    #[test]
    fn the_windows_codes_are_read_as_a_taken_port() {
        for code in [WSAEADDRINUSE, WSAEACCES] {
            assert_eq!(
                bind_error(&io::Error::from_raw_os_error(code), true),
                BindError::AddressInUse,
                "{code}"
            );
        }
        assert!(matches!(
            bind_error(&io::Error::from_raw_os_error(10022), true),
            BindError::Other(_)
        ));
    }

    /// Spawned claude and ACP children must not inherit the listener, or
    /// one could keep the port after PowerUp quits.
    #[cfg(windows)]
    #[test]
    fn the_listening_socket_is_not_inherited() {
        use std::os::windows::io::AsRawSocket;
        use windows_sys::Win32::Foundation::{GetHandleInformation, HANDLE, HANDLE_FLAG_INHERIT};
        let listener = bind_loopback(0).unwrap_or_else(|error| panic!("{error:?}"));
        let mut flags = 0u32;
        // SAFETY: the socket is open while `listener` lives; a socket is a
        // kernel handle, and `flags` is writable.
        let read = unsafe { GetHandleInformation(listener.as_raw_socket() as HANDLE, &mut flags) };
        assert_ne!(read, 0, "{}", io::Error::last_os_error());
        assert_eq!(flags & HANDLE_FLAG_INHERIT, 0, "flags {flags:#x}");
    }
}
