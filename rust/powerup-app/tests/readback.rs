//! Hook read-back through the runtime (#266, DESIGN v2.58), against the
//! core's mocks: the listener's port and token, hook posts driving the
//! status, the light, the spoken reply and the feed in remote mode,
//! Install and Remove Hooks, the welcome a protocol client gets, and the
//! app binary as the hook relay. Protocol clients' intents, devices and
//! broadcasts are `tests/protocol.rs` (#273).
//!
//! Hermetic: every settings file, relay configuration and command record
//! is under a fresh temporary folder and never the real
//! `~/.claude/settings.json`; listeners use mock sockets, or the loopback
//! host on a free port that is never PowerUp's default; no real claude,
//! cmux or running PowerUp is touched, and no remote worker is set, so
//! remote jobs only queue.

use std::collections::BTreeMap;
use std::io::{Read, Write};
use std::net::TcpListener;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use powerup_app::ipc::{Setting, UiCommand, UiEvent};
use powerup_app::readback::ReadBack;
use powerup_app::runtime::{
    hooks_removed_from, placed_folder, Platform, Runtime, HOOKS_INSTALLED, HOOKS_REMOVED,
    NO_LISTENER_TOKEN,
};
use powerup_core::config::{AppConfig, DEFAULT_LISTENER_PORT};
use powerup_core::hooks::{relay_config_body, HOOK_EVENTS};
use powerup_core::platform::drive::light_color;
use powerup_core::platform::mock::{
    Call, MockAudioInput, MockControllers, MockInputMeter, MockProcesses, MockSockets,
    MockSynthesizer,
};
use powerup_core::platform::{ConnectedDevice, ControllerEvent, SocketEvent, SocketHost};
use powerup_core::protocol::listener::{BindError, ConnectionId};
use powerup_core::status::AppStatus;
use powerup_platform_windows::hook_relay::event_request;
use powerup_platform_windows::hooks::real_settings_path;
use powerup_platform_windows::{LoopbackSockets, WindowsHookHost};
use serde_json::{json, Value};

type Test =
    Runtime<MockProcesses, MockAudioInput, MockControllers, MockSynthesizer, MockInputMeter>;

const PAD: &str = "dualsense/DualSense";
const TOKEN: &str = "0F1E2D3C-4B5A-4978-8877-665544332211";

/// The core's mock sockets, shared: the runtime holds one handle, the
/// test the other, to push socket events and read what was asked for.
#[derive(Clone, Default)]
struct SharedSockets(Arc<Mutex<MockSockets>>);

impl SharedSockets {
    fn push(&self, event: SocketEvent) {
        self.with(|sockets| sockets.events.push_back(event));
    }

    fn calls(&self) -> Vec<Call> {
        self.with(|sockets| sockets.calls.clone())
    }

    fn clear(&self) {
        self.with(|sockets| sockets.calls.clear());
    }

    fn with<T>(&self, f: impl FnOnce(&mut MockSockets) -> T) -> T {
        let mut sockets = self.0.lock().unwrap_or_else(|e| e.into_inner());
        f(&mut sockets)
    }

    /// The generation and port of the last Listen.
    fn listening(&self) -> Option<(u64, u16)> {
        self.calls().iter().rev().find_map(|call| match call {
            Call::Listen { generation, port } => Some((*generation, *port)),
            _ => None,
        })
    }

    /// Every byte sent to `connection`, in order.
    fn sent(&self, connection: ConnectionId) -> Vec<u8> {
        self.calls()
            .iter()
            .filter_map(|call| match call {
                Call::Send {
                    connection: to,
                    bytes,
                } if *to == connection => Some(bytes.clone()),
                _ => None,
            })
            .flatten()
            .collect()
    }
}

impl SocketHost for SharedSockets {
    fn listen(&mut self, generation: u64, port: u16) {
        self.with(|sockets| sockets.listen(generation, port));
    }
    fn stop_listening(&mut self) {
        self.with(|sockets| sockets.stop_listening());
    }
    fn admit(&mut self, connection: ConnectionId) {
        self.with(|sockets| sockets.admit(connection));
    }
    fn refuse(&mut self) {
        self.with(|sockets| sockets.refuse());
    }
    fn send(&mut self, connection: ConnectionId, bytes: &[u8]) {
        self.with(|sockets| sockets.send(connection, bytes));
    }
    fn close(&mut self, connection: ConnectionId) {
        self.with(|sockets| sockets.close(connection));
    }
    fn cancel(&mut self, connection: ConnectionId) {
        self.with(|sockets| sockets.cancel(connection));
    }
    fn arm_deadline(&mut self, connection: ConnectionId, seconds: f64) {
        self.with(|sockets| sockets.arm_deadline(connection, seconds));
    }
    fn schedule_retry(&mut self, generation: u64, seconds: f64) {
        self.with(|sockets| sockets.schedule_retry(generation, seconds));
    }
    fn poll(&mut self) -> Vec<SocketEvent> {
        self.with(|sockets| sockets.poll())
    }
}

struct Sandbox(PathBuf);

impl Sandbox {
    fn new(name: &str) -> Sandbox {
        let nanos = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map_or(0, |since| since.as_nanos());
        let folder = std::env::temp_dir().join(format!(
            "powerup-app-readback-{name}-{}-{nanos}",
            std::process::id()
        ));
        std::fs::create_dir_all(folder.join("project")).unwrap_or_else(|e| panic!("{e}"));
        Sandbox(folder)
    }

    fn project(&self) -> String {
        placed_folder(&self.0.join("project").to_string_lossy()).unwrap_or_default()
    }

    /// A hooks host whose every path is here.
    fn hooks(&self) -> WindowsHookHost {
        let host = WindowsHookHost {
            settings: self.0.join(".claude").join("settings.json"),
            relay_config: self.0.join("PowerUp").join("hook-relay.json"),
            program: self.0.join("Power Up").join("powerup.exe"),
            command_record: self.0.join("PowerUp").join("hook-command.txt"),
        };
        assert_ne!(host.settings, real_settings_path(), "never the real file");
        host
    }
}

impl Drop for Sandbox {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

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

/// A runtime with the core's mocks and a read-back over `sockets` and
/// the sandbox's hooks host, launched.
fn runtime_with(
    sandbox: &Sandbox,
    sockets: Box<dyn SocketHost + Send>,
    configure: impl FnOnce(&mut AppConfig),
) -> Test {
    let mut config = AppConfig {
        project_dir: Some(sandbox.project()),
        tts_enabled: false,
        listener_port: 4242,
        listener_token: TOKEN.to_owned(),
        control_mode: String::from("remote"),
        remote_target_kind: String::from("cmux"),
        remote_cmux_workspace: Some(String::from("workspace:3")),
        ..AppConfig::default()
    };
    configure(&mut config);
    let platform = Platform {
        processes: MockProcesses {
            programs: BTreeMap::from([(String::from("claude"), PathBuf::from("/fake/claude"))]),
            ..Default::default()
        },
        audio: MockAudioInput::default(),
        controllers: MockControllers::default(),
        speech: MockSynthesizer::default(),
        meter: MockInputMeter::default(),
    };
    let mut runtime = Runtime::with_platform(platform, config, None);
    runtime.set_read_back(ReadBack::new(sandbox.hooks(), sockets));
    runtime.launch();
    runtime
}

fn make(
    sandbox: &Sandbox,
    sockets: &SharedSockets,
    configure: impl FnOnce(&mut AppConfig),
) -> Test {
    runtime_with(sandbox, Box::new(sockets.clone()), configure)
}

/// The mock bind is ready.
fn ready(runtime: &mut Test, sockets: &SharedSockets) -> Vec<Value> {
    let (generation, _) = sockets.listening().unwrap_or_else(|| panic!("no Listen"));
    sockets.push(SocketEvent::Ready { generation });
    wire(&runtime.poll())
}

fn wire(events: &[UiEvent]) -> Vec<Value> {
    events
        .iter()
        .map(|event| serde_json::to_value(event).unwrap_or_else(|e| panic!("{e}")))
        .collect()
}

fn command(runtime: &mut Test, json: Value) -> Vec<Value> {
    let command: UiCommand = serde_json::from_value(json).unwrap_or_else(|e| panic!("{e}"));
    wire(&runtime.command(command))
}

/// One connection that sends `bytes`; returns its id and what polling
/// gave the window.
fn connect_and_send(
    runtime: &mut Test,
    sockets: &SharedSockets,
    bytes: Vec<u8>,
) -> (ConnectionId, Vec<Value>) {
    let (generation, _) = sockets.listening().unwrap_or_else(|| panic!("no Listen"));
    sockets.push(SocketEvent::Accepted { generation });
    let mut events = wire(&runtime.poll());
    let connection = sockets
        .calls()
        .iter()
        .rev()
        .find_map(|call| match call {
            Call::Admit(connection) => Some(*connection),
            _ => None,
        })
        .unwrap_or_else(|| panic!("not admitted"));
    sockets.push(SocketEvent::Received { connection, bytes });
    events.extend(wire(&runtime.poll()));
    (connection, events)
}

/// A hook post the way the relay sends it.
fn post(
    runtime: &mut Test,
    sockets: &SharedSockets,
    token: &str,
    body: Value,
) -> (ConnectionId, Vec<Value>) {
    let request = event_request(4242, token, body.to_string().as_bytes());
    connect_and_send(runtime, sockets, request)
}

fn hook(kind: &str, cwd: &str, extra: Value) -> Value {
    let mut body = json!({"hook_event_name": kind, "session_id": "term-1", "cwd": cwd});
    if let (Some(body), Some(extra)) = (body.as_object_mut(), extra.as_object()) {
        body.extend(extra.clone());
    }
    body
}

fn connect_pad(runtime: &mut Test) {
    let pad = ConnectedDevice {
        id: PAD.to_owned(),
        profile_id: String::from("dualsense"),
        display_name: String::from("DualSense"),
        ..Default::default()
    };
    runtime.controllers.devices.insert(0, pad.clone());
    runtime
        .controllers
        .events
        .push_back(ControllerEvent::Connected(pad));
    runtime.poll();
}

fn last_light(runtime: &Test) -> Option<[f64; 3]> {
    runtime
        .controllers
        .calls
        .iter()
        .rev()
        .find_map(|call| match call {
            Call::Light { device, rgb } if device == PAD => Some(*rgb),
            _ => None,
        })
}

fn entries(events: &[Value], kind: &str) -> Vec<String> {
    events
        .iter()
        .filter(|event| event["type"] == "entry" && event["entry"]["kind"] == kind)
        .map(|event| {
            event["entry"]["text"]
                .as_str()
                .unwrap_or_default()
                .to_owned()
        })
        .collect()
}

fn activity_lines(events: &[Value]) -> Vec<String> {
    events
        .iter()
        .filter(|event| event["type"] == "activity")
        .flat_map(|event| event["entries"].as_array().cloned().unwrap_or_default())
        .filter_map(|entry| entry["line"].as_str().map(str::to_owned))
        .collect()
}

fn spoken(runtime: &Test) -> Vec<String> {
    runtime
        .speech
        .calls
        .iter()
        .filter_map(|call| match call {
            Call::Speak { text, .. } => Some(text.clone()),
            _ => None,
        })
        .collect()
}

fn read_back(runtime: &mut Test) -> Value {
    serde_json::to_value(runtime.settings(Vec::new()).remote.read_back)
        .unwrap_or_else(|e| panic!("{e}"))
}

#[test]
fn the_listener_starts_on_the_configured_port() {
    let sandbox = Sandbox::new("port");
    let sockets = SharedSockets::default();
    let mut runtime = make(&sandbox, &sockets, |_| {});
    assert_eq!(sockets.listening().map(|(_, port)| port), Some(4242));
    let events = ready(&mut runtime, &sockets);
    assert!(events
        .iter()
        .any(|event| event["type"] == "settingsChanged"));
    let view = read_back(&mut runtime);
    assert_eq!(view["supported"], true);
    assert_eq!(view["listening"], true);
    assert_eq!(view["port"], 4242);
    assert_eq!(view["hooks"], "notInstalled");

    // A port that needs root listens on the default instead (HK-245).
    let low = SharedSockets::default();
    let _runtime = make(&sandbox, &low, |config| config.listener_port = 80);
    assert_eq!(
        low.listening().map(|(_, port)| i64::from(port)),
        Some(DEFAULT_LISTENER_PORT)
    );

    // No token, no listener: hook posts would go unauthenticated.
    let none = SharedSockets::default();
    let mut empty = make(&sandbox, &none, |config| config.listener_token.clear());
    assert_eq!(none.listening(), None);
    assert_eq!(read_back(&mut empty)["problem"], NO_LISTENER_TOKEN);
}

#[test]
fn a_taken_port_is_shown_in_settings() {
    let sandbox = Sandbox::new("taken");
    let sockets = SharedSockets::default();
    let mut runtime = make(&sandbox, &sockets, |_| {});
    let (generation, _) = sockets.listening().unwrap_or_else(|| panic!("no Listen"));
    sockets.push(SocketEvent::Failed {
        generation,
        error: BindError::Other(String::from("denied")),
    });
    runtime.poll();
    let view = read_back(&mut runtime);
    assert_eq!(view["listening"], false);
    assert!(
        view["problem"]
            .as_str()
            .unwrap_or_default()
            .contains("4242"),
        "{view}"
    );
}

#[test]
fn a_hook_post_in_remote_mode_drives_the_status_and_the_light() {
    let sandbox = Sandbox::new("drives");
    let sockets = SharedSockets::default();
    let mut runtime = make(&sandbox, &sockets, |config| config.tts_enabled = true);
    ready(&mut runtime, &sockets);
    connect_pad(&mut runtime);
    assert_eq!(runtime.status().status, "idle");
    let inside = Path::new(&sandbox.project()).join("api");
    std::fs::create_dir_all(&inside).unwrap_or_else(|e| panic!("{e}"));
    let cwd = inside.to_string_lossy().into_owned();

    let (connection, _) = post(
        &mut runtime,
        &sockets,
        TOKEN,
        hook("UserPromptSubmit", &cwd, json!({"prompt": "fix the build"})),
    );
    assert_eq!(runtime.status().status, "thinking");
    assert_eq!(
        last_light(&runtime),
        Some(light_color(AppStatus::Thinking, true)),
        "the bar goes amber"
    );
    let answer = String::from_utf8_lossy(&sockets.sent(connection)).into_owned();
    assert!(answer.starts_with("HTTP/1.1 204"), "{answer}");

    let (_, events) = post(
        &mut runtime,
        &sockets,
        TOKEN,
        hook("Stop", &cwd, json!({"last_assistant_message": "All done."})),
    );
    assert_eq!(entries(&events, "assistant"), ["[api] All done."]);
    assert_eq!(spoken(&runtime), ["All done."], "the reply is spoken");
    assert_eq!(runtime.last_reply(), "All done.");
    assert_eq!(runtime.status().status, "speaking");
    runtime.speech.speaking = false;
    runtime.poll();
    assert_eq!(runtime.status().status, "idle");
    assert_eq!(
        last_light(&runtime),
        Some(light_color(AppStatus::Idle, true))
    );
}

#[test]
fn hooks_in_built_in_mode_are_ignored() {
    let sandbox = Sandbox::new("builtin");
    let sockets = SharedSockets::default();
    let mut runtime = make(&sandbox, &sockets, |config| {
        config.control_mode = String::from("builtin")
    });
    ready(&mut runtime, &sockets);
    let before = runtime.status();
    let project = sandbox.project();
    let (connection, events) = post(
        &mut runtime,
        &sockets,
        TOKEN,
        hook("Stop", &project, json!({"last_assistant_message": "Hi"})),
    );
    assert!(entries(&events, "assistant").is_empty(), "{events:?}");
    assert!(activity_lines(&events).is_empty());
    assert_eq!(runtime.status(), before);
    let answer = String::from_utf8_lossy(&sockets.sent(connection)).into_owned();
    assert!(answer.starts_with("HTTP/1.1 204"), "answered all the same");
}

#[test]
fn a_hook_from_another_folder_is_ignored() {
    let sandbox = Sandbox::new("elsewhere");
    let sockets = SharedSockets::default();
    let mut runtime = make(&sandbox, &sockets, |_| {});
    ready(&mut runtime, &sockets);
    let elsewhere = sandbox.0.join("project-old");
    std::fs::create_dir_all(&elsewhere).unwrap_or_else(|e| panic!("{e}"));
    let (_, events) = post(
        &mut runtime,
        &sockets,
        TOKEN,
        hook(
            "UserPromptSubmit",
            &elsewhere.to_string_lossy(),
            json!({"prompt": "x"}),
        ),
    );
    assert_eq!(runtime.status().status, "noController");
    assert!(activity_lines(&events).is_empty());
    // No folder in the hook can't be placed in the project either.
    let (_, events) = post(
        &mut runtime,
        &sockets,
        TOKEN,
        json!({"hook_event_name": "Stop", "last_assistant_message": "Hi"}),
    );
    assert!(entries(&events, "assistant").is_empty());
}

#[test]
fn a_notification_is_a_note_and_a_spoken_cue() {
    let sandbox = Sandbox::new("notification");
    let sockets = SharedSockets::default();
    let mut runtime = make(&sandbox, &sockets, |config| config.tts_enabled = true);
    ready(&mut runtime, &sockets);
    let project = sandbox.project();
    let (_, events) = post(
        &mut runtime,
        &sockets,
        TOKEN,
        hook(
            "Notification",
            &project,
            json!({"message": "Claude needs your permission to use Bash"}),
        ),
    );
    assert_eq!(
        entries(&events, "system"),
        ["Claude needs your permission to use Bash"]
    );
    assert_eq!(spoken(&runtime), ["Claude needs your attention"]);
}

#[test]
fn an_accepted_hook_is_an_activity_line() {
    let sandbox = Sandbox::new("activity");
    let sockets = SharedSockets::default();
    let mut runtime = make(&sandbox, &sockets, |_| {});
    ready(&mut runtime, &sockets);
    let project = sandbox.project();
    let (_, events) = post(
        &mut runtime,
        &sockets,
        TOKEN,
        hook("PostToolUse", &project, json!({"tool_name": "Bash"})),
    );
    assert!(
        activity_lines(&events).is_empty(),
        "the heartbeat makes none"
    );
    let (_, events) = post(
        &mut runtime,
        &sockets,
        TOKEN,
        hook("Stop", &project, json!({"last_assistant_message": "Done"})),
    );
    assert_eq!(
        activity_lines(&events).first().map(String::as_str),
        Some("Claude Code · project → finished")
    );
}

#[test]
fn a_wrong_token_is_never_delivered() {
    let sandbox = Sandbox::new("wrong-token");
    let sockets = SharedSockets::default();
    let mut runtime = make(&sandbox, &sockets, |_| {});
    ready(&mut runtime, &sockets);
    let project = sandbox.project();
    let (connection, events) = post(
        &mut runtime,
        &sockets,
        "not-the-token",
        hook("UserPromptSubmit", &project, json!({"prompt": "x"})),
    );
    let answer = String::from_utf8_lossy(&sockets.sent(connection)).into_owned();
    assert!(answer.starts_with("HTTP/1.1 403"), "refused: {answer}");
    assert!(activity_lines(&events).is_empty());
    assert_eq!(runtime.status().status, "noController");
}

/// A text frame from a client, masked with a zero key.
fn client_frame(text: &str) -> Vec<u8> {
    let payload = text.as_bytes();
    let mut frame = vec![0x81, 0x80 | payload.len() as u8, 0, 0, 0, 0];
    frame.extend_from_slice(payload);
    frame
}

/// Since #273 (ADR 0017) a protocol client's intents run; the rest of
/// what clients can do is `tests/protocol.rs`.
#[test]
fn a_protocol_client_is_welcomed_and_its_intents_run() {
    let sandbox = Sandbox::new("protocol");
    let sockets = SharedSockets::default();
    let mut runtime = make(&sandbox, &sockets, |_| {});
    ready(&mut runtime, &sockets);
    runtime.take_remote_jobs();
    let mut hello = b"GET /ws HTTP/1.1\r\nHost: 127.0.0.1\r\nUpgrade: websocket\r\nConnection: Upgrade\r\nSec-WebSocket-Key: dGhlIHNhbXBsZSBub25jZQ==\r\nSec-WebSocket-Version: 13\r\n\r\n".to_vec();
    hello.extend(client_frame(&format!(
        r#"{{"type":"hello","token":"{TOKEN}"}}"#
    )));
    let (connection, _) = connect_and_send(&mut runtime, &sockets, hello);
    let sent = String::from_utf8_lossy(&sockets.sent(connection)).into_owned();
    assert!(sent.starts_with("HTTP/1.1 101"), "{sent}");
    assert!(sent.contains(r#""type":"welcome""#), "{sent}");
    assert!(
        sent.contains(r#""type":"status""#),
        "the status follows: {sent}"
    );
    assert!(sent.contains(r#""type":"session""#), "{sent}");

    sockets.clear();
    sockets.push(SocketEvent::Received {
        connection,
        bytes: client_frame(r#"{"type":"intent","intent":"approve"}"#),
    });
    let events = wire(&runtime.poll());
    let jobs = runtime.take_remote_jobs();
    assert!(
        jobs.iter().any(|job| matches!(
            job,
            powerup_app::remote::RemoteJob::Key {
                key: powerup_core::session::RemoteKey::Enter,
                ..
            }
        )),
        "approve presses Enter in the remote target: {jobs:?}"
    );
    assert!(activity_lines(&events).is_empty(), "no press, no feed line");
}

fn commands_for(host: &WindowsHookHost, event: &str) -> Vec<String> {
    let text = std::fs::read_to_string(&host.settings).unwrap_or_default();
    let value: Value = serde_json::from_str(&text).unwrap_or_default();
    value["hooks"][event]
        .as_array()
        .into_iter()
        .flatten()
        .flat_map(|group| group["hooks"].as_array().into_iter().flatten())
        .filter_map(|hook| hook["command"].as_str().map(str::to_owned))
        .collect()
}

const FOREIGN: &[u8] =
    br#"{"model":"opus","hooks":{"Stop":[{"hooks":[{"type":"command","command":"other.exe"}]}]}}"#;

fn write_foreign(host: &WindowsHookHost) {
    if let Some(folder) = host.settings.parent() {
        std::fs::create_dir_all(folder).unwrap_or_else(|e| panic!("{e}"));
    }
    std::fs::write(&host.settings, FOREIGN).unwrap_or_else(|e| panic!("{e}"));
}

#[test]
fn install_and_remove_go_through_the_sandboxed_host() {
    let sandbox = Sandbox::new("install");
    let host = sandbox.hooks();
    write_foreign(&host);
    let sockets = SharedSockets::default();
    let mut runtime = make(&sandbox, &sockets, |_| {});
    ready(&mut runtime, &sockets);
    let view = read_back(&mut runtime);
    assert_eq!(
        view["settingsPath"],
        host.settings.to_string_lossy().as_ref()
    );
    assert_ne!(
        view["settingsPath"],
        real_settings_path().to_string_lossy().as_ref()
    );
    sockets.clear();

    let events = command(&mut runtime, json!({"type": "installHooks"}));
    assert_eq!(entries(&events, "system"), [HOOKS_INSTALLED]);
    assert!(events
        .iter()
        .any(|event| event["type"] == "settingsChanged"));
    let calls = sockets.calls();
    let stop = calls
        .iter()
        .position(|call| matches!(call, Call::StopListening));
    let listen = calls
        .iter()
        .position(|call| matches!(call, Call::Listen { port: 4242, .. }));
    assert!(
        matches!((stop, listen), (Some(stop), Some(listen)) if stop < listen),
        "restarted: {calls:?}"
    );
    let backup = host
        .settings
        .with_file_name("settings.json.powerup-backup-1");
    assert_eq!(std::fs::read(&backup).ok().as_deref(), Some(FOREIGN));
    let hook_command = host
        .registration()
        .map(|registration| registration.command)
        .unwrap_or_default();
    for event in HOOK_EVENTS {
        assert!(
            commands_for(&host, event).contains(&hook_command),
            "{event}"
        );
    }
    assert!(commands_for(&host, "Stop").contains(&String::from("other.exe")));
    assert_eq!(
        std::fs::read_to_string(&host.relay_config).ok(),
        Some(relay_config_body(4242, TOKEN))
    );
    ready(&mut runtime, &sockets);
    let view = read_back(&mut runtime);
    assert_eq!(view["hooks"], "installed");
    assert_eq!(view["notice"], HOOKS_INSTALLED);
    assert_eq!(view["hookCommand"], hook_command.as_str());
    assert_eq!(view["error"], Value::Null);

    let events = command(&mut runtime, json!({"type": "removeHooks"}));
    assert_eq!(entries(&events, "system"), [HOOKS_REMOVED]);
    let view = read_back(&mut runtime);
    assert_eq!(view["hooks"], "notInstalled");
    assert_eq!(view["notice"], HOOKS_REMOVED);
    assert_eq!(commands_for(&host, "Stop"), ["other.exe"]);
    assert!(!host.relay_config.exists());
}

#[test]
fn a_refused_settings_file_is_left_alone_with_a_friendly_error() {
    let sandbox = Sandbox::new("refused");
    let host = sandbox.hooks();
    if let Some(folder) = host.settings.parent() {
        std::fs::create_dir_all(folder).unwrap_or_else(|e| panic!("{e}"));
    }
    std::fs::write(&host.settings, b"not json").unwrap_or_else(|e| panic!("{e}"));
    let sockets = SharedSockets::default();
    let mut runtime = make(&sandbox, &sockets, |_| {});
    let events = command(&mut runtime, json!({"type": "installHooks"}));
    assert!(entries(&events, "system").is_empty());
    let view = read_back(&mut runtime);
    let error = view["error"].as_str().unwrap_or_default();
    assert!(error.contains("was left as it is"), "{error}");
    assert_eq!(
        std::fs::read(&host.settings).ok().as_deref(),
        Some(&b"not json"[..])
    );
}

#[test]
fn changing_the_port_rebinds_and_refreshes_only_the_relay_config() {
    let sandbox = Sandbox::new("rebind");
    let host = sandbox.hooks();
    write_foreign(&host);
    let sockets = SharedSockets::default();
    let mut runtime = make(&sandbox, &sockets, |_| {});
    command(&mut runtime, json!({"type": "installHooks"}));
    let settings = std::fs::read(&host.settings).unwrap_or_default();
    sockets.clear();

    let change: UiCommand = UiCommand::UpdateSettings {
        changes: vec![Setting::ListenerPort(5151)],
    };
    runtime.command(change);
    assert_eq!(runtime.config().listener_port, 5151);
    assert_eq!(sockets.listening().map(|(_, port)| port), Some(5151));
    assert_eq!(
        std::fs::read_to_string(&host.relay_config).ok(),
        Some(relay_config_body(5151, TOKEN))
    );
    assert_eq!(
        std::fs::read(&host.settings).unwrap_or_default(),
        settings,
        "settings.json is byte for byte the same"
    );
    assert!(!host
        .settings
        .with_file_name("settings.json.powerup-backup-2")
        .exists());
    assert_eq!(read_back(&mut runtime)["hooks"], "installed");

    // The same port again: no new bind.
    sockets.clear();
    runtime.command(UiCommand::UpdateSettings {
        changes: vec![Setting::ListenerPort(5151)],
    });
    assert_eq!(sockets.listening(), None);
}

#[test]
fn an_empty_token_refuses_install_kindly() {
    let sandbox = Sandbox::new("no-token");
    let host = sandbox.hooks();
    let sockets = SharedSockets::default();
    let mut runtime = make(&sandbox, &sockets, |config| config.listener_token.clear());
    let events = command(&mut runtime, json!({"type": "installHooks"}));
    assert!(entries(&events, "system").is_empty());
    assert_eq!(read_back(&mut runtime)["error"], NO_LISTENER_TOKEN);
    assert!(!host.settings.exists(), "nothing written");
    assert!(!host.relay_config.exists());
}

#[test]
fn without_a_read_back_there_is_no_listener_and_no_install() {
    let sandbox = Sandbox::new("unsupported");
    let platform = Platform {
        processes: MockProcesses::default(),
        audio: MockAudioInput::default(),
        controllers: MockControllers::default(),
        speech: MockSynthesizer::default(),
        meter: MockInputMeter::default(),
    };
    let config = AppConfig {
        project_dir: Some(sandbox.project()),
        listener_token: TOKEN.to_owned(),
        ..AppConfig::default()
    };
    let mut runtime: Test = Runtime::with_platform(platform, config, None);
    runtime.launch();
    let view = serde_json::to_value(runtime.settings(Vec::new()).remote.read_back)
        .unwrap_or_else(|e| panic!("{e}"));
    assert_eq!(view["supported"], false);
    let events = wire(&runtime.command(UiCommand::InstallHooks));
    assert!(entries(&events, "system").is_empty());
}

#[test]
fn shutdown_stops_the_listener() {
    let sandbox = Sandbox::new("shutdown");
    let sockets = SharedSockets::default();
    let mut runtime = make(&sandbox, &sockets, |_| {});
    ready(&mut runtime, &sockets);
    sockets.clear();
    runtime.shutdown();
    assert!(sockets
        .calls()
        .iter()
        .any(|call| matches!(call, Call::StopListening)));
}

#[test]
fn the_focus_chip_names_the_focused_session() {
    let sandbox = Sandbox::new("focus");
    let sockets = SharedSockets::default();
    let mut runtime = make(&sandbox, &sockets, |_| {});
    ready(&mut runtime, &sockets);
    let project = sandbox.project();
    post(
        &mut runtime,
        &sockets,
        TOKEN,
        hook("UserPromptSubmit", &project, json!({"prompt": "x"})),
    );
    assert_eq!(runtime.status().remote_focus, None, "hearing everything");
    connect_pad(&mut runtime);
    command(
        &mut runtime,
        json!({"type": "setAction", "profile": "dualsense", "control": "options",
               "action": {"kind": "cycleFocus"}}),
    );
    for pressed in [true, false] {
        runtime
            .controllers
            .events
            .push_back(ControllerEvent::Control {
                device: PAD.to_owned(),
                control: String::from("options"),
                pressed,
            });
        runtime.poll();
    }
    assert_eq!(runtime.status().remote_focus.as_deref(), Some("project"));
    let chip = serde_json::to_value(runtime.status()).unwrap_or_else(|e| panic!("{e}"));
    assert_eq!(chip["remoteFocus"], "project");
}

/// DESIGN v2.59: a focused remote session's Stop reply reaches the Last
/// reply card (a `lastReply` event and the snapshot); an unfocused one's
/// stays out of it, as it stays out of Replay.
#[test]
fn only_the_focused_sessions_stop_reaches_the_last_reply_card() {
    let sandbox = Sandbox::new("card");
    let sockets = SharedSockets::default();
    let mut runtime = make(&sandbox, &sockets, |_| {});
    ready(&mut runtime, &sockets);
    let project = sandbox.project();
    let inside = Path::new(&project).join("api");
    std::fs::create_dir_all(&inside).unwrap_or_else(|e| panic!("{e}"));
    let api = inside.to_string_lossy().into_owned();
    post(
        &mut runtime,
        &sockets,
        TOKEN,
        hook("UserPromptSubmit", &project, json!({"prompt": "x"})),
    );
    post(
        &mut runtime,
        &sockets,
        TOKEN,
        hook(
            "UserPromptSubmit",
            &api,
            json!({"prompt": "y", "session_id": "term-2"}),
        ),
    );
    connect_pad(&mut runtime);
    command(
        &mut runtime,
        json!({"type": "setAction", "profile": "dualsense", "control": "options",
               "action": {"kind": "cycleFocus"}}),
    );
    for pressed in [true, false] {
        runtime
            .controllers
            .events
            .push_back(ControllerEvent::Control {
                device: PAD.to_owned(),
                control: String::from("options"),
                pressed,
            });
        runtime.poll();
    }
    let focus = runtime.status().remote_focus;
    let (focused, unfocused) = match focus.as_deref() {
        Some("api") => (("term-2", api.clone()), ("term-1", project.clone())),
        Some(_) => (("term-1", project.clone()), ("term-2", api.clone())),
        None => panic!("no focus was set"),
    };

    let (_, events) = post(
        &mut runtime,
        &sockets,
        TOKEN,
        hook(
            "Stop",
            &unfocused.1,
            json!({"last_assistant_message": "Not mine.", "session_id": unfocused.0}),
        ),
    );
    assert!(
        events.iter().all(|event| event["type"] != "lastReply"),
        "an unfocused reply stays out of the card: {events:?}"
    );
    assert_eq!(runtime.last_reply(), "");

    let (_, events) = post(
        &mut runtime,
        &sockets,
        TOKEN,
        hook(
            "Stop",
            &focused.1,
            json!({"last_assistant_message": "Pushed the branch.", "session_id": focused.0}),
        ),
    );
    let card: Vec<&Value> = events
        .iter()
        .filter(|event| event["type"] == "lastReply")
        .collect();
    assert_eq!(
        card,
        [&json!({"type": "lastReply", "text": "Pushed the branch."})],
        "{events:?}"
    );
    let snapshot = serde_json::to_value(runtime.snapshot()).unwrap_or_else(|e| panic!("{e}"));
    assert_eq!(snapshot["lastReply"], "Pushed the branch.");
}

#[test]
fn the_loopback_listener_delivers_a_real_post() {
    let sandbox = Sandbox::new("loopback");
    let port = free_port();
    let mut runtime = runtime_with(&sandbox, Box::new(LoopbackSockets::new()), |config| {
        config.listener_port = i64::from(port)
    });
    let deadline = Instant::now() + Duration::from_secs(5);
    while !runtime.settings(Vec::new()).remote.read_back.listening {
        assert!(Instant::now() < deadline, "the listener never bound");
        runtime.poll();
        std::thread::sleep(Duration::from_millis(5));
    }
    let body = hook(
        "UserPromptSubmit",
        &sandbox.project(),
        json!({"prompt": "go"}),
    )
    .to_string();
    let poster = std::thread::spawn(move || {
        powerup_platform_windows::hook_relay::post(port, TOKEN, body.as_bytes())
    });
    let deadline = Instant::now() + Duration::from_secs(5);
    let mut lines = Vec::new();
    while lines.is_empty() {
        assert!(Instant::now() < deadline, "no hook arrived");
        lines.extend(activity_lines(&wire(&runtime.poll())));
        std::thread::sleep(Duration::from_millis(5));
    }
    assert_eq!(
        lines.first().map(String::as_str),
        Some("Claude Code · project → started working")
    );
    let _ = poster.join();
    runtime.shutdown();
}

/// A port another program really holds reads as taken in Settings
/// (DESIGN v2.68 C): the real loopback host, not a mock's report. On
/// Windows the exclusive bind meets WSAEADDRINUSE there.
#[test]
fn a_really_taken_port_reads_port_in_use_in_settings() {
    let sandbox = Sandbox::new("really-taken");
    let holder = TcpListener::bind(("127.0.0.1", 0)).unwrap_or_else(|e| panic!("{e}"));
    let port = holder
        .local_addr()
        .map(|address| address.port())
        .unwrap_or_else(|e| panic!("{e}"));
    assert_ne!(i64::from(port), DEFAULT_LISTENER_PORT);
    let mut runtime = runtime_with(&sandbox, Box::new(LoopbackSockets::new()), |config| {
        config.listener_port = i64::from(port)
    });
    let expected = format!(
        "Port {port} is already in use \u{2014} pick a different port in Settings \u{2192} Plugins \u{2192} Local Listener."
    );
    // The first failed bind already sets the problem; the retry comes
    // seconds later.
    let deadline = Instant::now() + Duration::from_secs(2);
    let mut view = read_back(&mut runtime);
    while view["problem"] != expected.as_str() {
        assert!(Instant::now() < deadline, "{view}");
        runtime.poll();
        std::thread::sleep(Duration::from_millis(5));
        view = read_back(&mut runtime);
    }
    assert_eq!(view["listening"], false, "{view}");
    drop(holder);
    runtime.shutdown();
}

/// Reads one HTTP request (headers and its Content-Length body).
fn read_request(stream: &mut std::net::TcpStream) -> String {
    let mut bytes = Vec::new();
    let mut chunk = [0u8; 1024];
    loop {
        let text = String::from_utf8_lossy(&bytes).into_owned();
        if let Some(end) = text.find("\r\n\r\n") {
            let length = text
                .lines()
                .find_map(|line| line.strip_prefix("Content-Length: "))
                .and_then(|value| value.trim().parse::<usize>().ok())
                .unwrap_or(0);
            if bytes.len() >= end + 4 + length {
                return text;
            }
        }
        match stream.read(&mut chunk) {
            Ok(0) | Err(_) => return String::from_utf8_lossy(&bytes).into_owned(),
            Ok(read) => bytes.extend_from_slice(&chunk[..read]),
        }
    }
}

#[test]
fn the_app_binary_relays_a_hook_to_a_fake_listener() {
    let sandbox = Sandbox::new("binary");
    let fake = TcpListener::bind(("127.0.0.1", 0)).unwrap_or_else(|e| panic!("{e}"));
    let port = fake
        .local_addr()
        .map(|address| address.port())
        .unwrap_or_else(|e| panic!("{e}"));
    assert_ne!(i64::from(port), DEFAULT_LISTENER_PORT);
    let config = sandbox.0.join("hook-relay.json");
    std::fs::write(&config, relay_config_body(i64::from(port), "s3cret"))
        .unwrap_or_else(|e| panic!("{e}"));
    let (sender, received) = std::sync::mpsc::channel();
    std::thread::spawn(move || {
        if let Ok((mut stream, _)) = fake.accept() {
            let _ = stream.set_read_timeout(Some(Duration::from_secs(5)));
            let request = read_request(&mut stream);
            let _ = stream.write_all(b"HTTP/1.1 204 No Content\r\nConnection: close\r\n\r\n");
            let _ = sender.send(request);
        }
    });

    // Everything the relay could fall back on points into the sandbox,
    // so a regression can never reach the person's own PowerUp.
    let home = sandbox.0.join("home");
    let started = Instant::now();
    let mut relay = Command::new(env!("CARGO_BIN_EXE_powerup"))
        .args(["hook-relay", "--config"])
        .arg(&config)
        .env_remove("APPIMAGE")
        .env_remove("APPDIR")
        .env("HOME", &home)
        .env("USERPROFILE", &home)
        .env("LOCALAPPDATA", &home)
        .env("APPDATA", &home)
        .env("XDG_DATA_HOME", &home)
        .env("XDG_CONFIG_HOME", &home)
        .stdin(Stdio::piped())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .spawn()
        .unwrap_or_else(|e| panic!("{e}"));
    let payload = r#"{"hook_event_name":"Stop","session_id":"s1","cwd":"/work","last_assistant_message":"Done. 完成"}"#;
    if let Some(mut stdin) = relay.stdin.take() {
        stdin
            .write_all(payload.as_bytes())
            .unwrap_or_else(|e| panic!("{e}"));
    }
    let status = relay.wait().unwrap_or_else(|e| panic!("{e}"));
    assert_eq!(
        status.code(),
        Some(0),
        "never 2: a Stop hook must not block"
    );
    assert!(
        started.elapsed() < Duration::from_secs(2),
        "the hook returned in {:?}",
        started.elapsed()
    );
    let request = received
        .recv_timeout(Duration::from_secs(10))
        .unwrap_or_else(|_| panic!("the fake listener heard nothing"));
    assert!(request.starts_with("POST /event HTTP/1.1\r\n"), "{request}");
    assert!(
        request.contains("\r\nX-PowerUp-Token: s3cret\r\n"),
        "{request}"
    );
    assert!(request.ends_with(payload), "{request}");
    assert!(!home.exists(), "no window, no store: nothing was written");
}

/// Only `main.rs` builds the hooks host on the real paths: no test and
/// no library code may (DESIGN v2.58 F).
#[test]
fn no_test_builds_the_real_hooks_host() {
    let root = Path::new(env!("CARGO_MANIFEST_DIR"));
    let needle = concat!("WindowsHookHost", "::default");
    let mut files: Vec<PathBuf> = std::fs::read_dir(root.join("tests"))
        .unwrap_or_else(|e| panic!("{e}"))
        .flatten()
        .map(|entry| entry.path())
        .filter(|path| path.extension().is_some_and(|ext| ext == "rs"))
        .collect();
    files.extend(["src/readback.rs", "src/runtime.rs", "src/lib.rs"].map(|f| root.join(f)));
    for path in files {
        let text = std::fs::read_to_string(&path).unwrap_or_else(|e| panic!("{e}"));
        assert!(!text.contains(needle), "{} uses {needle}", path.display());
        let literal = concat!("WindowsHookHost", " {");
        for (start, _) in text.match_indices(literal) {
            let mut depth = 0usize;
            let mut end = start;
            for (offset, character) in text[start..].char_indices() {
                match character {
                    '{' => depth += 1,
                    '}' => {
                        depth = depth.saturating_sub(1);
                        if depth == 0 {
                            end = start + offset;
                            break;
                        }
                    }
                    _ => {}
                }
            }
            let body = &text[start..end];
            assert!(
                !body.contains("Default::default"),
                "{} fills a hooks host with the real paths",
                path.display()
            );
        }
    }
}

// The Claude Code settings folder (#289, ADR 0018, DESIGN v2.71). Every
// folder is under the sandbox; the sandbox's `.claude` stands in for the
// home folder.

fn choose_folder(runtime: &mut Test, folder: Value) -> Vec<Value> {
    command(
        runtime,
        json!({"type": "updateSettings", "changes": [{"key": "claudeConfigDir", "value": folder}]}),
    )
}

fn registers(host: &WindowsHookHost, settings: &Path) -> bool {
    host.registers(settings)
}

fn text(path: &Path) -> String {
    path.to_string_lossy().into_owned()
}

#[test]
fn a_chosen_folder_moves_the_settings_path_and_install_writes_only_there() {
    let sandbox = Sandbox::new("folder-install");
    let home = sandbox.hooks().settings;
    let work = sandbox.0.join("work");
    let sockets = SharedSockets::default();
    let mut runtime = make(&sandbox, &sockets, |_| {});
    let view = read_back(&mut runtime);
    assert_eq!(view["settingsFolder"], Value::Null);
    assert_eq!(
        view["defaultFolder"],
        text(&sandbox.0.join(".claude")).as_str()
    );
    assert_eq!(view["settingsPath"], text(&home).as_str());

    let events = choose_folder(&mut runtime, json!(text(&work)));
    assert!(events
        .iter()
        .any(|event| event["type"] == "settingsChanged"));
    assert_eq!(runtime.config().claude_config_dir, Some(text(&work)));
    let view = read_back(&mut runtime);
    assert_eq!(view["settingsFolder"], text(&work).as_str());
    assert_eq!(
        view["settingsPath"],
        text(&work.join("settings.json")).as_str()
    );
    assert_eq!(view["previousSettingsPath"], Value::Null);

    let events = command(&mut runtime, json!({"type": "installHooks"}));
    assert_eq!(entries(&events, "system"), [HOOKS_INSTALLED]);
    let host = sandbox.hooks();
    assert!(registers(&host, &work.join("settings.json")));
    assert!(!home.exists(), "the default file is never written");
    assert_eq!(read_back(&mut runtime)["hooks"], "installed");
    assert_ne!(
        read_back(&mut runtime)["settingsPath"],
        text(&real_settings_path()).as_str()
    );
}

#[test]
fn back_to_the_default_shows_the_old_place_and_remove_old_clears_only_it() {
    let sandbox = Sandbox::new("folder-back");
    let home = sandbox.hooks().settings;
    let work = sandbox.0.join("work");
    let old = work.join("settings.json");
    std::fs::create_dir_all(&work).unwrap_or_else(|e| panic!("{e}"));
    std::fs::write(&old, FOREIGN).unwrap_or_else(|e| panic!("{e}"));
    let sockets = SharedSockets::default();
    let mut runtime = make(&sandbox, &sockets, |_| {});
    choose_folder(&mut runtime, json!(text(&work)));
    command(&mut runtime, json!({"type": "installHooks"}));
    let installed = std::fs::read(&old).unwrap_or_default();

    choose_folder(&mut runtime, Value::Null);
    assert_eq!(runtime.config().claude_config_dir, None);
    let view = read_back(&mut runtime);
    assert_eq!(view["settingsPath"], text(&home).as_str());
    assert_eq!(view["hooks"], "notInstalled");
    assert_eq!(view["previousSettingsPath"], text(&old).as_str());
    assert_eq!(
        view["notice"],
        Value::Null,
        "a folder change clears the notice"
    );
    assert!(!home.exists(), "going back installs nothing");
    assert_eq!(
        std::fs::read(&old).unwrap_or_default(),
        installed,
        "nor touches the old file"
    );

    let events = command(&mut runtime, json!({"type": "removeOldHooks"}));
    let done = hooks_removed_from(&old);
    assert_eq!(entries(&events, "system"), [done.as_str()]);
    let host = sandbox.hooks();
    assert!(!registers(&host, &old));
    assert_eq!(
        commands_for(
            &WindowsHookHost {
                settings: old.clone(),
                ..sandbox.hooks()
            },
            "Stop"
        ),
        ["other.exe"]
    );
    assert!(
        work.join("settings.json.powerup-backup-2").exists(),
        "backed up first"
    );
    assert!(host.relay_config.exists(), "the relay configuration stays");
    let view = read_back(&mut runtime);
    assert_eq!(view["previousSettingsPath"], Value::Null);
    assert_eq!(view["notice"], done.as_str());
    assert!(!home.exists());

    // Nothing left: the command does nothing.
    let events = command(&mut runtime, json!({"type": "removeOldHooks"}));
    assert!(entries(&events, "system").is_empty());
}

#[test]
fn installing_in_a_new_folder_keeps_the_old_one_reported() {
    let sandbox = Sandbox::new("folder-two");
    let b = sandbox.0.join("b");
    let c = sandbox.0.join("c");
    let sockets = SharedSockets::default();
    let mut runtime = make(&sandbox, &sockets, |_| {});
    choose_folder(&mut runtime, json!(text(&b)));
    command(&mut runtime, json!({"type": "installHooks"}));
    choose_folder(&mut runtime, json!(text(&c)));
    command(&mut runtime, json!({"type": "installHooks"}));

    let host = sandbox.hooks();
    assert!(
        registers(&host, &b.join("settings.json")),
        "Install never edits the old file"
    );
    assert!(registers(&host, &c.join("settings.json")));
    assert_eq!(
        read_back(&mut runtime)["previousSettingsPath"],
        text(&b.join("settings.json")).as_str()
    );

    // Remove in the chosen folder leaves the old one, and still reports it.
    command(&mut runtime, json!({"type": "removeHooks"}));
    assert!(registers(&host, &b.join("settings.json")));
    assert_eq!(
        read_back(&mut runtime)["previousSettingsPath"],
        text(&b.join("settings.json")).as_str()
    );
}

#[test]
fn a_folder_that_is_not_a_full_path_is_refused_kindly() {
    let sandbox = Sandbox::new("folder-relative");
    let work = sandbox.0.join("work");
    let sockets = SharedSockets::default();
    let mut runtime = make(&sandbox, &sockets, |_| {});
    choose_folder(&mut runtime, json!(text(&work)));

    choose_folder(&mut runtime, json!("work/claude"));
    assert_eq!(
        runtime.config().claude_config_dir,
        Some(text(&work)),
        "nothing changes"
    );
    let view = read_back(&mut runtime);
    let error = view["error"].as_str().unwrap_or_default();
    assert!(error.contains("isn't a full path"), "{error}");
    assert!(error.contains("work/claude"), "{error}");
    assert!(
        !error.contains("uses the default"),
        "the chosen folder is still in use, so the refusal claims no fallback: {error}"
    );
    assert_eq!(
        view["settingsPath"],
        text(&work.join("settings.json")).as_str()
    );

    // Blank is the default.
    choose_folder(&mut runtime, json!("   "));
    assert_eq!(runtime.config().claude_config_dir, None);
}

#[test]
fn a_stored_relative_folder_shows_a_problem_and_uses_the_default() {
    let sandbox = Sandbox::new("folder-stored-relative");
    let home = sandbox.hooks().settings;
    let sockets = SharedSockets::default();
    let mut runtime = make(&sandbox, &sockets, |config| {
        config.claude_config_dir = Some(String::from("work/claude"));
    });
    let view = read_back(&mut runtime);
    assert_eq!(view["settingsPath"], text(&home).as_str());
    assert_eq!(view["settingsFolder"], Value::Null);
    let problem = view["folderProblem"].as_str().unwrap_or_default();
    assert!(problem.contains("work/claude"), "{problem}");

    // Use Default clears it (view.js enables the button for the problem).
    choose_folder(&mut runtime, Value::Null);
    assert_eq!(runtime.config().claude_config_dir, None);
    let view = read_back(&mut runtime);
    assert_eq!(view["folderProblem"], Value::Null);
    assert_eq!(view["error"], Value::Null);
    assert_eq!(view["settingsPath"], text(&home).as_str());
}

#[test]
fn the_stored_folder_applies_at_launch_and_a_port_change_refreshes_its_relay_config() {
    let sandbox = Sandbox::new("folder-launch");
    let work = sandbox.0.join("work");
    let sockets = SharedSockets::default();
    let folder = text(&work);
    let mut runtime = make(&sandbox, &sockets, |config| {
        config.claude_config_dir = Some(folder);
    });
    assert_eq!(
        read_back(&mut runtime)["settingsPath"],
        text(&work.join("settings.json")).as_str()
    );
    command(&mut runtime, json!({"type": "installHooks"}));
    let host = sandbox.hooks();
    let settings = std::fs::read(work.join("settings.json")).unwrap_or_default();

    runtime.command(UiCommand::UpdateSettings {
        changes: vec![Setting::ListenerPort(5151)],
    });
    assert_eq!(
        std::fs::read_to_string(&host.relay_config).ok(),
        Some(relay_config_body(5151, TOKEN))
    );
    assert_eq!(
        std::fs::read(work.join("settings.json")).unwrap_or_default(),
        settings
    );
    assert_eq!(read_back(&mut runtime)["hooks"], "installed");
}

#[test]
fn coming_back_to_a_folder_refreshes_its_relay_config() {
    let sandbox = Sandbox::new("folder-refresh");
    let work = sandbox.0.join("work");
    let sockets = SharedSockets::default();
    let mut runtime = make(&sandbox, &sockets, |_| {});
    choose_folder(&mut runtime, json!(text(&work)));
    command(&mut runtime, json!({"type": "installHooks"}));
    let host = sandbox.hooks();

    // Away from the folder, a port change refreshes nothing: the default
    // file registers nothing.
    choose_folder(&mut runtime, Value::Null);
    runtime.command(UiCommand::UpdateSettings {
        changes: vec![Setting::ListenerPort(5151)],
    });
    assert_eq!(
        std::fs::read_to_string(&host.relay_config).ok(),
        Some(relay_config_body(4242, TOKEN))
    );

    choose_folder(&mut runtime, json!(text(&work)));
    assert_eq!(
        std::fs::read_to_string(&host.relay_config).ok(),
        Some(relay_config_body(5151, TOKEN))
    );
    assert_eq!(read_back(&mut runtime)["hooks"], "installed");
}

#[test]
fn the_config_dir_hint_is_shown_only_as_a_hint() {
    let sandbox = Sandbox::new("folder-hint");
    let home = sandbox.hooks().settings;
    let work = sandbox.0.join("work");
    let sockets = SharedSockets::default();
    let mut runtime = make(&sandbox, &sockets, |_| {});
    runtime.set_config_dir_hint(Some(text(&work)));
    let view = read_back(&mut runtime);
    assert_eq!(view["envHint"], text(&work).as_str());
    assert_eq!(
        view["settingsPath"],
        text(&home).as_str(),
        "the hint never picks the file"
    );
    runtime.set_config_dir_hint(Some(String::from("  ")));
    assert_eq!(read_back(&mut runtime)["envHint"], Value::Null);
}

/// The default settings file always comes from the injected host (DESIGN
/// v2.71 B): neither the runtime nor the read-back looks the real path up.
#[test]
fn the_runtime_never_looks_up_the_real_settings_path() {
    let root = Path::new(env!("CARGO_MANIFEST_DIR"));
    let needle = concat!("real_settings", "_path");
    for file in [
        "src/readback.rs",
        "src/runtime.rs",
        "src/lib.rs",
        "src/ipc.rs",
    ] {
        let text = std::fs::read_to_string(root.join(file)).unwrap_or_else(|e| panic!("{e}"));
        assert!(!text.contains(needle), "{file} calls {needle}");
    }
}
