//! The loopback listener's hold on its port (#288, DESIGN v2.68).
//!
//! On every OS: the bind can't be shared, the listener lets the peer close
//! first, the relay doesn't wait for it, and the port binds again at once
//! after a served post, a protocol client or a bare stop. On Windows only:
//! a raw `SO_REUSEADDR` bind can't take the port while PowerUp holds it
//! (`SO_EXCLUSIVEADDRUSE`).
//!
//! Hermetic: every listener is on a free port that is never PowerUp's
//! default, and no settings file is read or written.

use std::io::{ErrorKind, Read, Write};
use std::net::{TcpListener, TcpStream};
use std::time::{Duration, Instant};

use powerup_core::config::DEFAULT_LISTENER_PORT;
use powerup_core::platform::drive::{carry_out_listener_effects, listener_step};
use powerup_core::platform::{SocketEvent, SocketHost};
use powerup_core::protocol::listener::{
    HookPost, Listener, ListenerEffect, BIND_RETRY_STEP_SECONDS, MAX_BIND_RETRIES,
};
use powerup_core::session::HookKind;
use powerup_platform_windows::hook_relay;
use powerup_platform_windows::sockets::CLOSE_GRACE;
use powerup_platform_windows::LoopbackSockets;

const TOKEN: &str = "s3cret";

const UPGRADE: &str = "GET /ws HTTP/1.1\r\nHost: 127.0.0.1\r\nUpgrade: websocket\r\nConnection: Upgrade\r\nSec-WebSocket-Key: dGhlIHNhbXBsZSBub25jZQ==\r\nSec-WebSocket-Version: 13\r\n\r\n";

fn free_port() -> u16 {
    loop {
        let port = TcpListener::bind(("127.0.0.1", 0))
            .and_then(|listener| listener.local_addr())
            .map(|address| address.port())
            .unwrap_or_else(|error| panic!("{error}"));
        if i64::from(port) != DEFAULT_LISTENER_PORT {
            return port;
        }
    }
}

/// The policy's whole retry window: 2 + 4 + 6 seconds.
fn retry_window() -> Duration {
    let steps: u32 = (1..=MAX_BIND_RETRIES).sum();
    Duration::from_secs_f64(f64::from(steps) * BIND_RETRY_STEP_SECONDS)
}

/// One poll of the sockets through the policy: the hooks it delivered and
/// the events the sockets reported.
fn step(
    listener: &mut Listener,
    sockets: &mut LoopbackSockets,
) -> (Vec<HookPost>, Vec<SocketEvent>) {
    let mut hooks = Vec::new();
    let events = sockets.poll();
    for event in events.clone() {
        let effects = listener_step(listener, event);
        for effect in carry_out_listener_effects(sockets, effects) {
            if let ListenerEffect::DeliverHook { hook, .. } = effect {
                hooks.push(hook);
            }
        }
    }
    (hooks, events)
}

/// Starts the policy on `port` and polls until it runs, within `within`.
/// Returns how long that took.
fn start(
    listener: &mut Listener,
    sockets: &mut LoopbackSockets,
    port: u16,
    within: Duration,
) -> Duration {
    let started = Instant::now();
    carry_out_listener_effects(sockets, listener.start(port, TOKEN));
    while !listener.status().running {
        assert!(
            started.elapsed() < within,
            "port {port} didn't bind again within {within:?}: {:?}",
            listener.status()
        );
        step(listener, sockets);
        std::thread::sleep(Duration::from_millis(5));
    }
    started.elapsed()
}

/// Polls until a hook arrives, within `within`.
fn until_hook(
    listener: &mut Listener,
    sockets: &mut LoopbackSockets,
    within: Duration,
) -> HookPost {
    let deadline = Instant::now() + within;
    while Instant::now() < deadline {
        if let Some(hook) = step(listener, sockets).0.into_iter().next() {
            return hook;
        }
        std::thread::sleep(Duration::from_millis(5));
    }
    panic!("no hook event arrived");
}

/// Polls for `long`, so the sockets see a peer's close.
fn settle(
    listener: &mut Listener,
    sockets: &mut LoopbackSockets,
    long: Duration,
) -> Vec<SocketEvent> {
    let deadline = Instant::now() + long;
    let mut seen = Vec::new();
    while Instant::now() < deadline {
        seen.extend(step(listener, sockets).1);
        std::thread::sleep(Duration::from_millis(5));
    }
    seen
}

fn stop_event() -> Vec<u8> {
    br#"{"hook_event_name":"Stop","session_id":"s1","cwd":"C:/work","last_assistant_message":"Done."}"#.to_vec()
}

/// Reads up to the end of an answer's head.
fn read_head(stream: &mut TcpStream) -> String {
    let mut bytes = Vec::new();
    let mut chunk = [0u8; 256];
    while !bytes.windows(4).any(|four| four == b"\r\n\r\n") {
        match stream.read(&mut chunk) {
            Ok(0) | Err(_) => break,
            Ok(read) => bytes.extend_from_slice(&chunk[..read]),
        }
    }
    String::from_utf8_lossy(&bytes).into_owned()
}

#[test]
fn a_plain_bind_cannot_share_the_port() {
    let port = free_port();
    let mut listener = Listener::new();
    let mut sockets = LoopbackSockets::new();
    start(&mut listener, &mut sockets, port, Duration::from_secs(5));
    let second = TcpListener::bind(("127.0.0.1", port));
    assert_eq!(
        second.as_ref().err().map(std::io::Error::kind),
        Some(ErrorKind::AddrInUse),
        "{second:?}"
    );
    carry_out_listener_effects(&mut sockets, listener.stop());
}

#[test]
fn the_relay_doesnt_wait_for_the_listener_to_close() {
    let port = free_port();
    let mut listener = Listener::new();
    let mut sockets = LoopbackSockets::new();
    start(&mut listener, &mut sockets, port, Duration::from_secs(5));
    let poster = std::thread::spawn(move || {
        let started = Instant::now();
        let posted = hook_relay::post(port, TOKEN, &stop_event());
        (posted.is_ok(), started.elapsed())
    });
    let hook = until_hook(&mut listener, &mut sockets, Duration::from_secs(5));
    assert_eq!(hook.kind, HookKind::Stop);
    // The listener waits for the relay to close; the relay doesn't wait
    // for the listener, so it returns well before the grace runs out.
    let deadline = Instant::now() + Duration::from_secs(5);
    while !poster.is_finished() {
        assert!(Instant::now() < deadline, "the relay never returned");
        step(&mut listener, &mut sockets);
        std::thread::sleep(Duration::from_millis(5));
    }
    let (posted, took) = poster
        .join()
        .unwrap_or_else(|_| panic!("the poster panicked"));
    assert!(posted);
    assert!(took < CLOSE_GRACE, "the relay took {took:?}");
    carry_out_listener_effects(&mut sockets, listener.stop());
}

#[test]
fn the_listener_lets_the_peer_close_first() {
    let port = free_port();
    let mut listener = Listener::new();
    let mut sockets = LoopbackSockets::new();
    start(&mut listener, &mut sockets, port, Duration::from_secs(5));
    let client = std::thread::spawn(move || {
        let mut stream = TcpStream::connect(("127.0.0.1", port)).unwrap_or_else(|e| panic!("{e}"));
        stream
            .write_all(&hook_relay::event_request(port, TOKEN, &stop_event()))
            .unwrap_or_else(|e| panic!("{e}"));
        let head = read_head(&mut stream);
        // Well inside the grace, the listener hasn't closed its side.
        stream
            .set_read_timeout(Some(Duration::from_millis(300)))
            .unwrap_or_else(|e| panic!("{e}"));
        let mut byte = [0u8; 1];
        let early = stream.read(&mut byte);
        (head, early.map_err(|error| error.kind()))
    });
    until_hook(&mut listener, &mut sockets, Duration::from_secs(5));
    let deadline = Instant::now() + Duration::from_secs(5);
    while !client.is_finished() {
        assert!(Instant::now() < deadline, "the client never finished");
        step(&mut listener, &mut sockets);
        std::thread::sleep(Duration::from_millis(5));
    }
    let (head, early) = client
        .join()
        .unwrap_or_else(|_| panic!("the client panicked"));
    assert!(head.starts_with("HTTP/1.1 204"), "{head}");
    assert!(
        matches!(early, Err(ErrorKind::WouldBlock | ErrorKind::TimedOut)),
        "the listener closed before the peer: {early:?}"
    );
    // The client is gone now (its stream dropped): the listener lets go.
    let seen = settle(&mut listener, &mut sockets, CLOSE_GRACE / 2);
    assert!(
        seen.iter()
            .any(|event| matches!(event, SocketEvent::Closed { .. })),
        "{seen:?}"
    );
    carry_out_listener_effects(&mut sockets, listener.stop());
}

#[test]
fn a_peer_that_never_closes_is_let_go_after_the_grace() {
    let port = free_port();
    let mut listener = Listener::new();
    let mut sockets = LoopbackSockets::new();
    start(&mut listener, &mut sockets, port, Duration::from_secs(5));
    let client = std::thread::spawn(move || {
        let mut stream = TcpStream::connect(("127.0.0.1", port)).unwrap_or_else(|e| panic!("{e}"));
        stream
            .write_all(&hook_relay::event_request(port, TOKEN, &stop_event()))
            .unwrap_or_else(|e| panic!("{e}"));
        let head = read_head(&mut stream);
        let answered = Instant::now();
        stream
            .set_read_timeout(Some(Duration::from_secs(10)))
            .unwrap_or_else(|e| panic!("{e}"));
        let mut byte = [0u8; 1];
        // The end of the stream elsewhere, a reset on Windows.
        let end = stream.read(&mut byte).map_err(|error| error.kind());
        (head, end, answered.elapsed())
    });
    until_hook(&mut listener, &mut sockets, Duration::from_secs(5));
    let deadline = Instant::now() + Duration::from_secs(10);
    while !client.is_finished() {
        assert!(Instant::now() < deadline, "the listener never let go");
        step(&mut listener, &mut sockets);
        std::thread::sleep(Duration::from_millis(5));
    }
    let (head, end, waited) = client
        .join()
        .unwrap_or_else(|_| panic!("the client panicked"));
    assert!(head.starts_with("HTTP/1.1 204"), "{head}");
    assert!(
        !matches!(end, Err(ErrorKind::WouldBlock | ErrorKind::TimedOut)),
        "{end:?}"
    );
    assert!(
        waited + Duration::from_millis(100) >= CLOSE_GRACE && waited < Duration::from_secs(5),
        "let go after {waited:?}"
    );
    carry_out_listener_effects(&mut sockets, listener.stop());
}

/// The quick-restart promise (HK-290, HK-446): a post served, the
/// listener stopped and started again on the same port, and it runs
/// within the policy's retry window. On Windows this pins that no
/// TIME_WAIT on the listener's side blocks the exclusive bind.
#[test]
fn the_port_binds_again_after_a_served_post() {
    let port = free_port();
    let mut listener = Listener::new();
    let mut sockets = LoopbackSockets::new();
    start(&mut listener, &mut sockets, port, Duration::from_secs(5));
    let poster = std::thread::spawn(move || hook_relay::post(port, TOKEN, &stop_event()));
    let hook = until_hook(&mut listener, &mut sockets, Duration::from_secs(5));
    assert_eq!(hook.kind, HookKind::Stop);
    let deadline = Instant::now() + Duration::from_secs(5);
    while !poster.is_finished() {
        assert!(Instant::now() < deadline, "the relay never returned");
        step(&mut listener, &mut sockets);
        std::thread::sleep(Duration::from_millis(5));
    }
    let _ = poster.join();
    settle(&mut listener, &mut sockets, Duration::from_millis(100));
    carry_out_listener_effects(&mut sockets, listener.stop());

    let took = start(&mut listener, &mut sockets, port, retry_window());
    eprintln!("bound again after {took:?}");
    let hook = {
        let poster = std::thread::spawn(move || hook_relay::post(port, TOKEN, &stop_event()));
        let hook = until_hook(&mut listener, &mut sockets, Duration::from_secs(5));
        let _ = poster.join();
        hook
    };
    assert_eq!(hook.kind, HookKind::Stop, "and serves again");
    carry_out_listener_effects(&mut sockets, listener.stop());
}

/// The same with a protocol client still connected at the stop: the
/// listener closes first there, so on Windows the stream is reset.
#[test]
fn the_port_binds_again_after_a_protocol_client_was_connected() {
    let port = free_port();
    let mut listener = Listener::new();
    let mut sockets = LoopbackSockets::new();
    start(&mut listener, &mut sockets, port, Duration::from_secs(5));
    let client = std::thread::spawn(move || {
        let mut stream = TcpStream::connect(("127.0.0.1", port)).unwrap_or_else(|e| panic!("{e}"));
        stream
            .write_all(UPGRADE.as_bytes())
            .unwrap_or_else(|e| panic!("{e}"));
        let head = read_head(&mut stream);
        (stream, head)
    });
    let deadline = Instant::now() + Duration::from_secs(5);
    while !client.is_finished() {
        assert!(Instant::now() < deadline, "no upgrade answer");
        step(&mut listener, &mut sockets);
        std::thread::sleep(Duration::from_millis(5));
    }
    let (stream, head) = client
        .join()
        .unwrap_or_else(|_| panic!("the client panicked"));
    assert!(head.starts_with("HTTP/1.1 101"), "{head}");
    carry_out_listener_effects(&mut sockets, listener.stop());

    // The client keeps its end open across the restart.
    let took = start(&mut listener, &mut sockets, port, retry_window());
    eprintln!("bound again after {took:?}");
    drop(stream);
    carry_out_listener_effects(&mut sockets, listener.stop());
}

#[test]
fn the_port_binds_again_after_a_bare_stop() {
    let port = free_port();
    let mut listener = Listener::new();
    let mut sockets = LoopbackSockets::new();
    start(&mut listener, &mut sockets, port, Duration::from_secs(5));
    carry_out_listener_effects(&mut sockets, listener.stop());
    // No connection was ever accepted: the first bind is ready.
    sockets.listen(9, port);
    assert_eq!(sockets.poll(), [SocketEvent::Ready { generation: 9 }]);
    sockets.stop_listening();
}

/// The hijack #288 is about: another program of the same user binds the
/// port with `SO_REUSEADDR` beside PowerUp's listener. With a plain bind
/// Windows allows it; with `SO_EXCLUSIVEADDRUSE` it fails.
#[cfg(windows)]
#[test]
fn a_reuseaddr_bind_cannot_take_the_listeners_port() {
    use windows_sys::Win32::Networking::WinSock::{
        bind, closesocket, setsockopt, socket, WSAGetLastError, AF_INET, INVALID_SOCKET,
        IPPROTO_TCP, SOCKADDR, SOCKADDR_IN, SOCKET_ERROR, SOCK_STREAM, SOL_SOCKET, SO_REUSEADDR,
    };
    let port = free_port();
    let mut listener = Listener::new();
    let mut sockets = LoopbackSockets::new();
    start(&mut listener, &mut sockets, port, Duration::from_secs(5));

    // SAFETY: plain values; WinSock is started (std and the listener did).
    let raw = unsafe { socket(i32::from(AF_INET), SOCK_STREAM, IPPROTO_TCP) };
    assert_ne!(raw, INVALID_SOCKET, "{}", std::io::Error::last_os_error());
    let reuse: i32 = 1;
    // SAFETY: `raw` is open; the value is an i32 passed with its size.
    let set = unsafe {
        setsockopt(
            raw,
            SOL_SOCKET,
            SO_REUSEADDR,
            std::ptr::from_ref(&reuse).cast(),
            size_of::<i32>() as i32,
        )
    };
    assert_ne!(set, SOCKET_ERROR, "SO_REUSEADDR itself is allowed");
    let mut address = SOCKADDR_IN {
        sin_family: AF_INET,
        sin_port: port.to_be(),
        ..SOCKADDR_IN::default()
    };
    address.sin_addr.S_un.S_addr = u32::from(std::net::Ipv4Addr::LOCALHOST).to_be();
    // SAFETY: `raw` is open; a SOCKADDR_IN with its own size.
    let bound = unsafe {
        bind(
            raw,
            std::ptr::from_ref(&address).cast::<SOCKADDR>(),
            size_of::<SOCKADDR_IN>() as i32,
        )
    };
    // SAFETY: no arguments.
    let code = unsafe { WSAGetLastError() };
    // SAFETY: `raw` is open and closed only here.
    unsafe { closesocket(raw) };
    assert_eq!(
        bound, SOCKET_ERROR,
        "a SO_REUSEADDR bind took port {port} beside the listener"
    );
    eprintln!("the second bind failed with WinSock error {code}");

    // The listener still has the port: a hook post still arrives.
    let poster = std::thread::spawn(move || hook_relay::post(port, TOKEN, &stop_event()));
    let hook = until_hook(&mut listener, &mut sockets, Duration::from_secs(5));
    assert_eq!(hook.kind, HookKind::Stop);
    let _ = poster.join();
    carry_out_listener_effects(&mut sockets, listener.stop());
}
