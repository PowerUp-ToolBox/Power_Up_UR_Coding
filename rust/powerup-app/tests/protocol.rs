//! Protocol clients through the runtime (#273, ADR 0017, DESIGN v2.63):
//! their intents run, they hear the status, the session and the
//! transcript, and a device they register joins the Controller picker,
//! is live only once picked, can't start the microphone until allowed,
//! and hears its `deviceState`.
//!
//! Hermetic: every settings file and relay configuration is under a fresh
//! temporary folder and never the real `~/.claude/settings.json`; the
//! listener runs on mock sockets, or the loopback host on a free port that
//! is never PowerUp's default; no real claude, cmux or running PowerUp is
//! touched, and no remote worker is set, so remote jobs only queue.

use std::collections::BTreeMap;
use std::io::{BufRead, BufReader, Read, Write};
use std::net::{TcpListener, TcpStream};
use std::path::PathBuf;
use std::process::{Command, Stdio};
use std::sync::{mpsc, Arc, Mutex};
use std::time::{Duration, Instant};

use powerup_app::ipc::{Setting, UiCommand, UiEvent};
use powerup_app::readback::ReadBack;
use powerup_app::remote::RemoteJob;
use powerup_app::runtime::{placed_folder, Platform, Runtime, UNTRUSTED_HOLD};
use powerup_core::config::{AppConfig, DEFAULT_LISTENER_PORT};
use powerup_core::harness::HarnessEvent;
use powerup_core::platform::mock::{
    Call, MockAudioInput, MockControllers, MockInputMeter, MockProcesses, MockSockets,
    MockSynthesizer,
};
use powerup_core::platform::{ConnectedDevice, ControllerEvent, SocketEvent, SocketHost};
use powerup_core::protocol::listener::ConnectionId;
use powerup_core::session::RemoteKey;
use powerup_platform_windows::hooks::real_settings_path;
use powerup_platform_windows::{LoopbackSockets, WindowsHookHost};
use serde_json::{json, Value};

type Test =
    Runtime<MockProcesses, MockAudioInput, MockControllers, MockSynthesizer, MockInputMeter>;

const PAD: &str = "dualsense/DualSense";
const TOKEN: &str = "0F1E2D3C-4B5A-4978-8877-665544332211";
const PEDAL: &str = "Registered/fake-pedal";

/// The core's mock sockets, shared: the runtime holds one handle, the
/// test the other.
#[derive(Clone, Default)]
struct SharedSockets(Arc<Mutex<MockSockets>>);

impl SharedSockets {
    fn push(&self, event: SocketEvent) {
        self.with(|sockets| sockets.events.push_back(event));
    }

    fn calls(&self) -> Vec<Call> {
        self.with(|sockets| sockets.calls.clone())
    }

    /// Forgets every call but the last Listen, which `hello` needs.
    fn clear(&self) {
        self.with(|sockets| {
            let listen = sockets
                .calls
                .iter()
                .rev()
                .find(|call| matches!(call, Call::Listen { .. }))
                .cloned();
            sockets.calls = listen.into_iter().collect();
        });
    }

    fn with<T>(&self, f: impl FnOnce(&mut MockSockets) -> T) -> T {
        let mut sockets = self.0.lock().unwrap_or_else(|e| e.into_inner());
        f(&mut sockets)
    }

    fn listening(&self) -> Option<u64> {
        self.calls().iter().rev().find_map(|call| match call {
            Call::Listen { generation, .. } => Some(*generation),
            _ => None,
        })
    }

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

    /// The JSON messages sent to `connection` since the last `clear`.
    fn messages(&self, connection: ConnectionId) -> Vec<Value> {
        server_messages(&self.sent(connection))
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

/// The server's text frames in `bytes` (unmasked, as a server sends them),
/// after the 101 answer when it is there, each read as JSON.
fn server_messages(bytes: &[u8]) -> Vec<Value> {
    let mut rest = bytes;
    if rest.starts_with(b"HTTP/") {
        match rest.windows(4).position(|window| window == b"\r\n\r\n") {
            Some(end) => rest = &rest[end + 4..],
            None => return Vec::new(),
        }
    }
    let mut out = Vec::new();
    while rest.len() >= 2 {
        let opcode = rest[0] & 0x0F;
        let (length, head) = match rest[1] & 0x7F {
            126 if rest.len() >= 4 => (usize::from(u16::from_be_bytes([rest[2], rest[3]])), 4),
            127 if rest.len() >= 10 => {
                let mut size = [0u8; 8];
                size.copy_from_slice(&rest[2..10]);
                (
                    usize::try_from(u64::from_be_bytes(size)).unwrap_or(usize::MAX),
                    10,
                )
            }
            short @ 0..=125 => (usize::from(short), 2),
            _ => break,
        };
        let Some(payload) = rest.get(head..head + length) else {
            break;
        };
        if opcode == 1 {
            out.push(serde_json::from_slice(payload).unwrap_or(Value::Null));
        }
        rest = &rest[head + length..];
    }
    out
}

/// A text frame from a client, masked with a zero key.
fn client_frame(text: &str) -> Vec<u8> {
    let payload = text.as_bytes();
    let mut frame = vec![0x81];
    if payload.len() < 126 {
        frame.push(0x80 | payload.len() as u8);
    } else {
        frame.push(0x80 | 126);
        frame.extend_from_slice(&(payload.len() as u16).to_be_bytes());
    }
    frame.extend_from_slice(&[0, 0, 0, 0]);
    frame.extend_from_slice(payload);
    frame
}

const UPGRADE: &str = "GET /ws HTTP/1.1\r\nHost: 127.0.0.1\r\nUpgrade: websocket\r\nConnection: Upgrade\r\nSec-WebSocket-Key: dGhlIHNhbXBsZSBub25jZQ==\r\nSec-WebSocket-Version: 13\r\n\r\n";

struct Sandbox(PathBuf);

impl Sandbox {
    fn new(name: &str) -> Sandbox {
        let nanos = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map_or(0, |since| since.as_nanos());
        let folder = std::env::temp_dir().join(format!(
            "powerup-app-protocol-{name}-{}-{nanos}",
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

    fn store(&self) -> powerup_app::store::Store {
        powerup_app::store::Store {
            root: self.0.join("support"),
        }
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

fn config(sandbox: &Sandbox, port: u16) -> AppConfig {
    AppConfig {
        project_dir: Some(sandbox.project()),
        tts_enabled: false,
        listener_port: i64::from(port),
        listener_token: TOKEN.to_owned(),
        ..AppConfig::default()
    }
}

fn runtime_with(
    sandbox: &Sandbox,
    sockets: Box<dyn SocketHost + Send>,
    config: AppConfig,
    store: Option<powerup_app::store::Store>,
) -> Test {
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
    let mut runtime = Runtime::with_platform(platform, config, store);
    runtime.set_read_back(ReadBack::new(sandbox.hooks(), sockets));
    runtime.launch();
    runtime
}

/// A launched runtime on mock sockets whose bind is ready.
fn make(
    sandbox: &Sandbox,
    sockets: &SharedSockets,
    configure: impl FnOnce(&mut AppConfig),
) -> Test {
    let mut config = config(sandbox, 4242);
    configure(&mut config);
    let mut runtime = runtime_with(sandbox, Box::new(sockets.clone()), config, None);
    let generation = sockets.listening().unwrap_or_else(|| panic!("no Listen"));
    sockets.push(SocketEvent::Ready { generation });
    runtime.poll();
    runtime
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

/// A client that upgraded and said hello with the token. What it was sent
/// so far is cleared.
fn hello(runtime: &mut Test, sockets: &SharedSockets) -> ConnectionId {
    let generation = sockets.listening().unwrap_or_else(|| panic!("no Listen"));
    sockets.push(SocketEvent::Accepted { generation });
    runtime.poll();
    let connection = sockets
        .calls()
        .iter()
        .rev()
        .find_map(|call| match call {
            Call::Admit(connection) => Some(*connection),
            _ => None,
        })
        .unwrap_or_else(|| panic!("not admitted"));
    let mut bytes = UPGRADE.as_bytes().to_vec();
    bytes.extend(client_frame(&format!(
        r#"{{"type":"hello","token":"{TOKEN}"}}"#
    )));
    sockets.push(SocketEvent::Received { connection, bytes });
    runtime.poll();
    let types: Vec<Value> = sockets
        .messages(connection)
        .iter()
        .map(|message| message["type"].clone())
        .collect();
    assert_eq!(types, [json!("welcome"), json!("status"), json!("session")]);
    sockets.clear();
    connection
}

/// One client message, then a poll: what the window heard.
fn say(
    runtime: &mut Test,
    sockets: &SharedSockets,
    connection: ConnectionId,
    message: Value,
) -> Vec<Value> {
    sockets.push(SocketEvent::Received {
        connection,
        bytes: client_frame(&message.to_string()),
    });
    wire(&runtime.poll())
}

fn pedal_profile(default: Value) -> Value {
    json!({"formatVersion": 1, "id": "fake-pedal", "displayName": "Fake Pedal",
           "controls": [{"id": "pedal", "kind": "button", "displayName": "Pedal", "symbolName": "circle"},
                        {"id": "tap", "kind": "button", "displayName": "Tap", "symbolName": "circle"}],
           "defaultMapping": default})
}

fn register(runtime: &mut Test, sockets: &SharedSockets, connection: ConnectionId) -> Vec<Value> {
    say(
        runtime,
        sockets,
        connection,
        json!({"type": "registerDevice",
               "profile": pedal_profile(json!({"pedal": {"pushToTalk": {}}, "tap": {"toggleTTS": {}}}))}),
    )
}

fn press(
    runtime: &mut Test,
    sockets: &SharedSockets,
    connection: ConnectionId,
    control: &str,
    began: bool,
) -> Vec<Value> {
    let phase = if began { "began" } else { "ended" };
    say(
        runtime,
        sockets,
        connection,
        json!({"type": "control", "profile": "fake-pedal", "control": control, "phase": phase}),
    )
}

fn pick(runtime: &mut Test, id: Option<&str>) -> Vec<Value> {
    wire(&runtime.command(UiCommand::UpdateSettings {
        changes: vec![Setting::ControllerDeviceId(id.map(str::to_owned))],
    }))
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

fn settings(runtime: &mut Test) -> Value {
    serde_json::to_value(runtime.settings(Vec::new())).unwrap_or_else(|e| panic!("{e}"))
}

fn controller(runtime: &mut Test, id: &str) -> Option<Value> {
    settings(runtime)["controllers"]
        .as_array()
        .into_iter()
        .flatten()
        .find(|choice| choice["id"] == id)
        .cloned()
}

fn activity_lines(events: &[Value]) -> Vec<String> {
    events
        .iter()
        .filter(|event| event["type"] == "activity")
        .flat_map(|event| event["entries"].as_array().cloned().unwrap_or_default())
        .filter_map(|entry| entry["line"].as_str().map(str::to_owned))
        .collect()
}

fn of_type(messages: &[Value], kind: &str) -> Vec<Value> {
    messages
        .iter()
        .filter(|message| message["type"] == kind)
        .cloned()
        .collect()
}

fn captures(runtime: &Test) -> usize {
    runtime
        .audio
        .calls
        .iter()
        .filter(|call| matches!(call, Call::CaptureStart { .. }))
        .count()
}

// MARK: intents and broadcasts

#[test]
fn a_protocol_client_intent_is_run() {
    let sandbox = Sandbox::new("intent");
    let sockets = SharedSockets::default();
    let mut runtime = make(&sandbox, &sockets, |_| {});
    let client = hello(&mut runtime, &sockets);

    let events = say(
        &mut runtime,
        &sockets,
        client,
        json!({"type": "intent", "intent": "toggleTTS"}),
    );
    assert!(runtime.config().tts_enabled, "spoken replies turned on");
    assert!(events
        .iter()
        .any(|event| event["type"] == "entry" && event["entry"]["text"] == "Spoken replies on."));
    assert!(activity_lines(&events).is_empty(), "no press, no feed line");
    let transcript = of_type(&sockets.messages(client), "transcript");
    assert_eq!(
        transcript
            .iter()
            .map(|m| m["entry"]["text"].clone())
            .collect::<Vec<_>>(),
        [json!("Spoken replies on.")],
        "every new entry is broadcast"
    );

    // A permission the session holds is answered.
    runtime.harness_event(HarnessEvent::PermissionRequest {
        id: String::from("perm-1"),
        name: String::from("Read"),
        kind: String::from("read"),
        detail: String::from("README.md"),
    });
    let events = say(
        &mut runtime,
        &sockets,
        client,
        json!({"type": "intent", "intent": "approve"}),
    );
    assert!(
        events
            .iter()
            .any(|event| event["type"] == "permission" && event["pending"].is_null()),
        "the banner clears: {events:?}"
    );
    assert!(activity_lines(&events).is_empty());

    // Voice capture isn't in the protocol's vocabulary: refused by the core.
    sockets.clear();
    say(
        &mut runtime,
        &sockets,
        client,
        json!({"type": "intent", "intent": "beginVoiceCapture"}),
    );
    assert_eq!(captures(&runtime), 0);
    assert_eq!(
        of_type(&sockets.messages(client), "error")
            .first()
            .map(|error| error["code"].clone()),
        Some(json!("unknown_intent"))
    );
}

/// A hello read in the same batch as another client's intent is welcomed
/// first: the new client's first frame is `welcome`, then the snapshot,
/// and only then what the intent broadcast (docs/protocol.md).
#[test]
fn a_hello_is_welcomed_before_what_the_same_batch_broadcasts() {
    let sandbox = Sandbox::new("welcome-first");
    let sockets = SharedSockets::default();
    let mut runtime = make(&sandbox, &sockets, |_| {});
    let first = hello(&mut runtime, &sockets);

    let generation = sockets.listening().unwrap_or_else(|| panic!("no Listen"));
    sockets.push(SocketEvent::Accepted { generation });
    runtime.poll();
    let second = sockets
        .calls()
        .iter()
        .rev()
        .find_map(|call| match call {
            Call::Admit(connection) => Some(*connection),
            _ => None,
        })
        .unwrap_or_else(|| panic!("not admitted"));
    sockets.push(SocketEvent::Received {
        connection: first,
        bytes: client_frame(r#"{"type":"intent","intent":"toggleTTS"}"#),
    });
    let mut bytes = UPGRADE.as_bytes().to_vec();
    bytes.extend(client_frame(&format!(
        r#"{{"type":"hello","token":"{TOKEN}"}}"#
    )));
    sockets.push(SocketEvent::Received {
        connection: second,
        bytes,
    });
    runtime.poll();

    assert!(runtime.config().tts_enabled, "the intent ran");
    let messages = sockets.messages(second);
    let types: Vec<Value> = messages
        .iter()
        .map(|message| message["type"].clone())
        .collect();
    assert_eq!(
        types.get(..3),
        Some(&[json!("welcome"), json!("status"), json!("session")][..]),
        "the welcome and the snapshot come first: {types:?}"
    );
    assert!(
        of_type(&messages, "transcript")
            .iter()
            .any(|message| message["entry"]["text"] == "Spoken replies on."),
        "the intent's entry follows the welcome: {types:?}"
    );
}

#[test]
fn a_protocol_client_prompts_the_remote_target() {
    let sandbox = Sandbox::new("remote");
    let sockets = SharedSockets::default();
    let mut runtime = make(&sandbox, &sockets, |config| {
        config.control_mode = String::from("remote");
        config.remote_target_kind = String::from("cmux");
        config.remote_cmux_workspace = Some(String::from("workspace:3"));
    });
    runtime.take_remote_jobs();
    let client = hello(&mut runtime, &sockets);
    let events = say(
        &mut runtime,
        &sockets,
        client,
        json!({"type": "intent", "intent": "sendPrompt", "text": "run the tests"}),
    );
    let jobs = runtime.take_remote_jobs();
    assert!(
        jobs.iter()
            .any(|job| matches!(job, RemoteJob::Text { text, .. } if text == "run the tests")),
        "{jobs:?}"
    );
    assert!(activity_lines(&events).is_empty());
    say(
        &mut runtime,
        &sockets,
        client,
        json!({"type": "intent", "intent": "approve"}),
    );
    let jobs = runtime.take_remote_jobs();
    assert!(
        jobs.iter().any(|job| matches!(
            job,
            RemoteJob::Key {
                key: RemoteKey::Enter,
                ..
            }
        )),
        "approve presses Enter in the target: {jobs:?}"
    );
}

#[test]
fn a_protocol_client_hears_status_changes() {
    let sandbox = Sandbox::new("status");
    let sockets = SharedSockets::default();
    let mut runtime = make(&sandbox, &sockets, |_| {});
    let client = hello(&mut runtime, &sockets);
    runtime.poll();
    assert!(
        of_type(&sockets.messages(client), "status").is_empty(),
        "the welcome's status isn't repeated"
    );

    connect_pad(&mut runtime);
    command(&mut runtime, json!({"type": "toggleVoice", "mode": "send"}));
    runtime.poll();
    let statuses: Vec<Value> = of_type(&sockets.messages(client), "status")
        .iter()
        .map(|message| message["status"].clone())
        .collect();
    assert_eq!(statuses, [json!("idle"), json!("listening")]);
}

#[test]
fn a_protocol_client_hears_session_changes_once() {
    let sandbox = Sandbox::new("session");
    let sockets = SharedSockets::default();
    let mut runtime = make(&sandbox, &sockets, |_| {});
    let client = hello(&mut runtime, &sockets);
    for _ in 0..2 {
        runtime.command(UiCommand::UpdateSettings {
            changes: vec![Setting::Model(String::from("opus"))],
        });
    }
    runtime.poll();
    let sessions = of_type(&sockets.messages(client), "session");
    assert_eq!(sessions.len(), 1, "{sessions:?}");
    assert_eq!(sessions[0]["model"], "opus");
}

/// DESIGN v2.67 F: with an ACP agent chosen, the `session` message
/// carries the agent's session, live model and tokens, and `status` its
/// turn (no pad is connected, so idle reads `noController`).
#[test]
fn a_protocol_client_hears_an_acp_agents_session() {
    use powerup_core::platform::ProcessEvent;
    let sandbox = Sandbox::new("acp-session");
    let sockets = SharedSockets::default();
    let mut runtime = make(&sandbox, &sockets, |config| {
        config.harness_kind = String::from("acp");
        config.acp_agent = String::from("custom");
        config.acp_custom_command = String::from("/fake/agent acp");
    });
    let client = hello(&mut runtime, &sockets);
    let lines = [
        "{\"jsonrpc\":\"2.0\",\"id\":1,\"result\":{\"protocolVersion\":1}}\n",
        "{\"jsonrpc\":\"2.0\",\"id\":2,\"result\":{\"sessionId\":\"acp-1\",\"models\":{\"currentModelId\":\"mock/model-1\"}}}\n",
    ];
    for line in lines {
        runtime.host.events.push_back(ProcessEvent::Stdout {
            process: 1,
            bytes: line.as_bytes().to_vec(),
        });
    }
    runtime.poll();
    command(
        &mut runtime,
        json!({"type": "intent", "name": "sendPrompt", "text": "hi"}),
    );
    runtime.host.events.push_back(ProcessEvent::Stdout {
        process: 1,
        bytes: b"{\"jsonrpc\":\"2.0\",\"id\":3,\"result\":{\"stopReason\":\"end_turn\",\"usage\":{\"inputTokens\":7,\"outputTokens\":5}}}\n".to_vec(),
    });
    runtime.poll();
    let messages = sockets.messages(client);
    let sessions = of_type(&messages, "session");
    let last = sessions.last().unwrap_or_else(|| panic!("{messages:?}"));
    assert_eq!(last["sessionID"], "acp-1");
    assert_eq!(last["liveModel"], "mock/model-1");
    assert_eq!(last["tokens"], 12);
    let statuses: Vec<Value> = of_type(&messages, "status")
        .iter()
        .map(|message| message["status"].clone())
        .collect();
    assert_eq!(
        statuses,
        [json!("thinking"), json!("noController")],
        "the agent's turn lights the working state, then it ends"
    );
}

// MARK: registered devices

#[test]
fn a_registered_device_is_inert_until_picked() {
    let sandbox = Sandbox::new("inert");
    let sockets = SharedSockets::default();
    let mut runtime = make(&sandbox, &sockets, |_| {});
    let client = hello(&mut runtime, &sockets);
    let events = register(&mut runtime, &sockets, client);
    assert!(events
        .iter()
        .any(|event| event["type"] == "settingsChanged"));
    assert_eq!(
        controller(&mut runtime, PEDAL),
        Some(
            json!({"id": PEDAL, "name": "Fake Pedal", "connected": true, "active": false, "registered": true, "profile": "fake-pedal"})
        )
    );
    assert_eq!(
        runtime.status().status,
        "noController",
        "Automatic never picks it"
    );
    assert_eq!(runtime.status().controller.name, None);

    // Its control does nothing while it isn't in the slot.
    let events = press(&mut runtime, &sockets, client, "tap", true);
    press(&mut runtime, &sockets, client, "tap", false);
    assert!(!runtime.config().tts_enabled);
    assert!(activity_lines(&events).is_empty());

    pick(&mut runtime, Some(PEDAL));
    assert_eq!(
        controller(&mut runtime, PEDAL).map(|c| c["active"].clone()),
        Some(json!(true))
    );
    assert_eq!(runtime.status().status, "idle");
    assert_eq!(
        runtime.status().controller.name.as_deref(),
        Some("Fake Pedal")
    );
    let events = press(&mut runtime, &sockets, client, "tap", true);
    press(&mut runtime, &sockets, client, "tap", false);
    assert!(
        runtime.config().tts_enabled,
        "tap maps through the layout it brought"
    );
    assert_eq!(
        activity_lines(&events).first().map(String::as_str),
        Some("Tap · Speech on/off → Spoken replies on.")
    );

    // A pad that connects later doesn't take the pinned slot either.
    connect_pad(&mut runtime);
    assert_eq!(
        controller(&mut runtime, PEDAL).map(|c| c["active"].clone()),
        Some(json!(true))
    );
}

#[test]
fn a_second_instance_gets_an_ordinal_and_registering_again_replaces_the_device() {
    let sandbox = Sandbox::new("ordinal");
    let sockets = SharedSockets::default();
    let mut runtime = make(&sandbox, &sockets, |_| {});
    let first = hello(&mut runtime, &sockets);
    register(&mut runtime, &sockets, first);
    let second = hello(&mut runtime, &sockets);
    register(&mut runtime, &sockets, second);
    assert_eq!(
        controller(&mut runtime, "Registered/fake-pedal#2").map(|c| c["name"].clone()),
        Some(json!("Fake Pedal 2"))
    );
    // Again on the first connection: still one device for it, same id.
    register(&mut runtime, &sockets, first);
    let ids: Vec<Value> = settings(&mut runtime)["controllers"]
        .as_array()
        .into_iter()
        .flatten()
        .map(|choice| choice["id"].clone())
        .collect();
    assert_eq!(ids, [json!(PEDAL), json!("Registered/fake-pedal#2")]);
}

#[test]
fn an_away_pinned_device_has_one_name_in_the_picker_and_the_chip() {
    let sandbox = Sandbox::new("away-name");
    let sockets = SharedSockets::default();
    let mut runtime = make(&sandbox, &sockets, |_| {});
    connect_pad(&mut runtime);
    let first = hello(&mut runtime, &sockets);
    register(&mut runtime, &sockets, first);
    let second = hello(&mut runtime, &sockets);
    register(&mut runtime, &sockets, second);
    let note = |runtime: &Test| {
        serde_json::to_value(runtime.snapshot().status).unwrap_or_else(|e| panic!("{e}"))
            ["controller"]["pinnedAwayNote"]
            .clone()
    };
    let away = |name: &str| {
        json!(format!(
            "{name} isn't connected — choose Automatic in Settings → Devices to use another controller"
        ))
    };

    pick(&mut runtime, Some(PEDAL));
    let close = |runtime: &mut Test, client| {
        sockets.push(SocketEvent::EndOfStream { connection: client });
        sockets.push(SocketEvent::Closed { connection: client });
        runtime.poll();
    };
    close(&mut runtime, first);
    assert_eq!(
        controller(&mut runtime, PEDAL).map(|c| c["name"].clone()),
        Some(json!("Fake Pedal"))
    );
    assert_eq!(note(&runtime), away("Fake Pedal"), "not the profile id");

    pick(&mut runtime, Some("Registered/fake-pedal#2"));
    close(&mut runtime, second);
    assert_eq!(
        controller(&mut runtime, "Registered/fake-pedal#2").map(|c| c["name"].clone()),
        Some(json!("Fake Pedal 2")),
        "the ordinal stays"
    );
    assert_eq!(note(&runtime), away("Fake Pedal 2"));
}

#[test]
fn an_untrusted_hold_is_refused_until_allowed() {
    let sandbox = Sandbox::new("trust");
    let sockets = SharedSockets::default();
    let mut runtime = make(&sandbox, &sockets, |_| {});
    let client = hello(&mut runtime, &sockets);
    register(&mut runtime, &sockets, client);
    pick(&mut runtime, Some(PEDAL));
    sockets.clear();

    let events = press(&mut runtime, &sockets, client, "pedal", true);
    press(&mut runtime, &sockets, client, "pedal", false);
    assert_eq!(runtime.snapshot().voice.mode, None, "no capture");
    assert_eq!(captures(&runtime), 0);
    assert!(runtime.take_job().is_none());
    let line = activity_lines(&events).first().cloned().unwrap_or_default();
    assert!(line.starts_with("Pedal · "), "{line}");
    assert!(line.ends_with(UNTRUSTED_HOLD), "{line}");
    let errors = of_type(&sockets.messages(client), "error");
    assert_eq!(
        errors.first().map(|e| e["code"].clone()),
        Some(json!("untrusted_device"))
    );
    assert!(
        !sockets
            .calls()
            .iter()
            .any(|call| matches!(call, Call::Close(c) if *c == client)),
        "the connection stays open"
    );

    // A non-hold action needs no trust.
    press(&mut runtime, &sockets, client, "tap", true);
    press(&mut runtime, &sockets, client, "tap", false);
    assert!(runtime.config().tts_enabled);

    command(
        &mut runtime,
        json!({"type": "setDeviceTrust", "profile": "fake-pedal", "trusted": true}),
    );
    assert_eq!(runtime.config().trusted_device_profiles, ["fake-pedal"]);
    press(&mut runtime, &sockets, client, "pedal", true);
    assert!(runtime.snapshot().voice.mode.is_some(), "now it records");
    // A repeat press is dropped, so it doesn't cancel its own hold.
    press(&mut runtime, &sockets, client, "pedal", true);
    assert!(runtime.snapshot().voice.mode.is_some());
    press(&mut runtime, &sockets, client, "pedal", false);
    assert_eq!(runtime.snapshot().voice.mode, None);
    assert!(runtime.take_job().is_some(), "the release transcribes");
}

#[test]
fn a_stored_mapping_overrides_the_registered_default() {
    let sandbox = Sandbox::new("stored");
    let sockets = SharedSockets::default();
    let mut runtime = make(&sandbox, &sockets, |config| {
        config.trusted_device_profiles = vec![String::from("fake-pedal")];
    });
    let client = hello(&mut runtime, &sockets);
    register(&mut runtime, &sockets, client);
    pick(&mut runtime, Some(PEDAL));
    let tab = settings(&mut runtime)["profiles"]
        .as_array()
        .into_iter()
        .flatten()
        .find(|profile| profile["id"] == "fake-pedal")
        .cloned()
        .unwrap_or_else(|| panic!("no device chip for the pedal"));
    assert_eq!(tab["source"], "registered");
    assert_eq!(tab["inUse"], true);
    assert_eq!(tab["mapping"]["pedal"]["kind"], "pushToTalk");

    command(
        &mut runtime,
        json!({"type": "setAction", "profile": "fake-pedal", "control": "pedal",
               "action": {"kind": "toggleTTS"}}),
    );
    // The first edit stores the whole layout it showed.
    let stored = runtime
        .config()
        .device_mappings
        .get("fake-pedal")
        .cloned()
        .unwrap_or_default();
    assert_eq!(stored.len(), 2, "{stored:?}");
    press(&mut runtime, &sockets, client, "pedal", true);
    press(&mut runtime, &sockets, client, "pedal", false);
    assert!(runtime.config().tts_enabled);
    assert_eq!(captures(&runtime), 0);
}

#[test]
fn controls_outside_the_profile_or_of_another_profile_are_ignored() {
    let sandbox = Sandbox::new("outside");
    let sockets = SharedSockets::default();
    let mut runtime = make(&sandbox, &sockets, |_| {});
    let client = hello(&mut runtime, &sockets);
    register(&mut runtime, &sockets, client);
    pick(&mut runtime, Some(PEDAL));
    let events = press(&mut runtime, &sockets, client, "not-a-control", true);
    assert!(activity_lines(&events).is_empty());

    sockets.clear();
    say(
        &mut runtime,
        &sockets,
        client,
        json!({"type": "control", "profile": "other", "control": "tap", "phase": "began"}),
    );
    assert_eq!(
        of_type(&sockets.messages(client), "error")
            .first()
            .map(|e| e["code"].clone()),
        Some(json!("unknown_device"))
    );
    assert!(!runtime.config().tts_enabled);
}

#[test]
fn device_gone_mid_hold_ends_the_capture() {
    let sandbox = Sandbox::new("gone");
    let sockets = SharedSockets::default();
    let mut runtime = make(&sandbox, &sockets, |config| {
        config.trusted_device_profiles = vec![String::from("fake-pedal")];
    });
    let client = hello(&mut runtime, &sockets);
    register(&mut runtime, &sockets, client);
    pick(&mut runtime, Some(PEDAL));
    press(&mut runtime, &sockets, client, "pedal", true);
    assert!(runtime.snapshot().voice.mode.is_some());

    sockets.push(SocketEvent::EndOfStream { connection: client });
    sockets.push(SocketEvent::Closed { connection: client });
    let events = wire(&runtime.poll());
    assert!(events
        .iter()
        .any(|event| event["type"] == "settingsChanged"));
    assert_eq!(runtime.snapshot().voice.mode, None, "the hold ended");
    assert!(runtime.take_job().is_some(), "with what was said");
    assert_eq!(
        controller(&mut runtime, PEDAL),
        Some(
            json!({"id": PEDAL, "name": "Fake Pedal", "connected": false, "active": false, "registered": true, "profile": null})
        ),
        "the pin stays listed, named by the profile it brought"
    );
    assert_eq!(runtime.status().status, "noController");
    assert_eq!(
        settings(&mut runtime)["registeredDevices"],
        json!([
            {"profileId": "fake-pedal", "name": "Fake Pedal", "connected": false, "trusted": true}
        ])
    );

    // A key's hold isn't the device's: it survives the device leaving.
    runtime.transcribed(powerup_app::ipc::VoiceMode::Send, Ok(String::new()));
    let client = hello(&mut runtime, &sockets);
    register(&mut runtime, &sockets, client);
    runtime.command(UiCommand::UpdateSettings {
        changes: vec![Setting::KeyboardKeysEnabled(true)],
    });
    runtime.key_event("f13", true);
    assert!(runtime.snapshot().voice.mode.is_some());
    sockets.push(SocketEvent::EndOfStream { connection: client });
    sockets.push(SocketEvent::Closed { connection: client });
    runtime.poll();
    assert!(
        runtime.snapshot().voice.mode.is_some(),
        "the key still holds"
    );
}

#[test]
fn device_state_follows_status_slot_and_light() {
    let sandbox = Sandbox::new("state");
    let sockets = SharedSockets::default();
    let mut runtime = make(&sandbox, &sockets, |config| {
        config.trusted_device_profiles = vec![String::from("fake-pedal")];
    });
    let client = hello(&mut runtime, &sockets);
    let text_client = hello(&mut runtime, &sockets);
    register(&mut runtime, &sockets, client);
    let states = |sockets: &SharedSockets| of_type(&sockets.messages(client), "deviceState");
    assert_eq!(
        states(&sockets),
        [json!({"type": "deviceState", "status": "noController", "light": "#000000"})],
        "dark while not in the slot"
    );
    assert!(
        of_type(&sockets.messages(text_client), "deviceState").is_empty(),
        "a text client never hears it"
    );

    sockets.clear();
    pick(&mut runtime, Some(PEDAL));
    runtime.poll();
    assert_eq!(
        states(&sockets),
        [json!({"type": "deviceState", "status": "idle", "light": "#00ff33"})],
        "once, memoized"
    );

    // A cue reaches it while it is in the slot and haptics are on.
    sockets.clear();
    press(&mut runtime, &sockets, client, "pedal", true);
    let heard = states(&sockets);
    assert!(
        heard
            .iter()
            .any(|state| state["status"] == "listening" && state["light"] == "#ff0000"),
        "{heard:?}"
    );
    assert!(
        heard
            .iter()
            .any(|state| state["haptic"] == json!({"intensity": 0.5, "seconds": 0.05})),
        "{heard:?}"
    );
    assert!(
        !runtime
            .controllers
            .calls
            .iter()
            .any(|call| matches!(call, Call::Rumble { .. })),
        "nothing rumbles on the host"
    );
    press(&mut runtime, &sockets, client, "pedal", false);

    // Light off: dark; haptics off: no cue.
    runtime.command(UiCommand::UpdateSettings {
        changes: vec![Setting::LightEnabled(false), Setting::HapticsEnabled(false)],
    });
    runtime.transcribed(powerup_app::ipc::VoiceMode::Send, Ok(String::new()));
    sockets.clear();
    runtime.poll();
    press(&mut runtime, &sockets, client, "pedal", true);
    let heard = states(&sockets);
    assert!(!heard.is_empty());
    assert!(
        heard.iter().all(|state| state["light"] == "#000000"),
        "{heard:?}"
    );
    assert!(
        heard.iter().all(|state| state.get("haptic").is_none()),
        "{heard:?}"
    );
}

#[test]
fn registered_device_rows_and_trust_persist() {
    let sandbox = Sandbox::new("rows");
    let sockets = SharedSockets::default();
    let mut config = config(&sandbox, 4242);
    config.trusted_device_profiles = vec![String::from("old-pedal")];
    let mut runtime = runtime_with(
        &sandbox,
        Box::new(sockets.clone()),
        config,
        Some(sandbox.store()),
    );
    let generation = sockets.listening().unwrap_or_else(|| panic!("no Listen"));
    sockets.push(SocketEvent::Ready { generation });
    runtime.poll();
    assert_eq!(
        settings(&mut runtime)["registeredDevices"],
        json!([
            {"profileId": "old-pedal", "name": "old-pedal", "connected": false, "trusted": true}
        ])
    );
    let client = hello(&mut runtime, &sockets);
    register(&mut runtime, &sockets, client);
    assert_eq!(
        settings(&mut runtime)["registeredDevices"],
        json!([
            {"profileId": "fake-pedal", "name": "Fake Pedal", "connected": true, "trusted": false},
            {"profileId": "old-pedal", "name": "old-pedal", "connected": false, "trusted": true}
        ])
    );

    for trusted in [true, true] {
        command(
            &mut runtime,
            json!({"type": "setDeviceTrust", "profile": "fake-pedal", "trusted": trusted}),
        );
    }
    // Remove: trust taken back from one that isn't connected.
    let events = command(
        &mut runtime,
        json!({"type": "setDeviceTrust", "profile": "old-pedal", "trusted": false}),
    );
    assert!(events
        .iter()
        .any(|event| event["type"] == "settingsChanged"));
    assert_eq!(
        settings(&mut runtime)["registeredDevices"],
        json!([
            {"profileId": "fake-pedal", "name": "Fake Pedal", "connected": true, "trusted": true}
        ])
    );
    let saved =
        std::fs::read_to_string(sandbox.0.join("support").join("config.json")).unwrap_or_default();
    let saved: Value = serde_json::from_str(&saved).unwrap_or_default();
    assert_eq!(
        saved["trustedDeviceProfiles"],
        json!(["fake-pedal"]),
        "sorted, no repeats"
    );
}

#[test]
fn plugins_list_a_registered_device() {
    let sandbox = Sandbox::new("plugins");
    let sockets = SharedSockets::default();
    let mut runtime = make(&sandbox, &sockets, |_| {});
    let client = hello(&mut runtime, &sockets);
    register(&mut runtime, &sockets, client);
    let plugin = runtime
        .plugins()
        .into_iter()
        .find(|plugin| plugin.id == "fake-pedal")
        .unwrap_or_else(|| panic!("not listed"));
    assert_eq!(
        plugin.source,
        format!("Registered by a connected script · connection {client}")
    );
    assert_eq!(plugin.display_name, "Fake Pedal");
}

/// A pad's press on a profiles-folder file, as Buttons shows it.
fn pad_press(runtime: &mut Test, control: &str, pressed: bool) -> Vec<Value> {
    runtime
        .controllers
        .events
        .push_back(ControllerEvent::Control {
            device: PAD.to_owned(),
            control: control.to_owned(),
            pressed,
        });
    wire(&runtime.poll())
}

fn tab(runtime: &mut Test, id: &str) -> Value {
    let tabs: Vec<Value> = settings(runtime)["profiles"]
        .as_array()
        .into_iter()
        .flatten()
        .filter(|profile| profile["id"] == id)
        .cloned()
        .collect();
    assert_eq!(tabs.len(), 1, "one tab per id: {tabs:?}");
    tabs[0].clone()
}

#[test]
fn a_registration_with_a_files_id_changes_nothing_until_picked() {
    let sandbox = Sandbox::new("same-id");
    let store = sandbox.store();
    std::fs::create_dir_all(store.profiles_dir()).unwrap_or_else(|e| panic!("{e}"));
    let file = json!({"formatVersion": 1, "id": "my-pad", "displayName": "My Pad",
                      "controls": [{"id": "jump", "kind": "button", "displayName": "Jump",
                                    "symbolName": "j.circle", "element": "south"},
                                   {"id": "dash", "kind": "button", "displayName": "Dash",
                                    "symbolName": "d.circle", "element": "east"}],
                      "defaultMapping": {"jump": {"toggleTTS": {}}, "dash": {"newSession": {}}}});
    std::fs::write(store.profiles_dir().join("my-pad.json"), file.to_string())
        .unwrap_or_else(|e| panic!("{e}"));
    let sockets = SharedSockets::default();
    let mut config = config(&sandbox, 4242);
    config
        .controller_profiles
        .insert(PAD.to_owned(), String::from("my-pad"));
    let mut runtime = runtime_with(&sandbox, Box::new(sockets.clone()), config, Some(store));
    runtime.rescan_profiles();
    let generation = sockets.listening().unwrap_or_else(|| panic!("no Listen"));
    sockets.push(SocketEvent::Ready { generation });
    runtime.poll();
    connect_pad(&mut runtime);

    // A script registers the same id, with no layout, and nobody picks it.
    let client = hello(&mut runtime, &sockets);
    say(
        &mut runtime,
        &sockets,
        client,
        json!({"type": "registerDevice",
               "profile": {"formatVersion": 1, "id": "my-pad", "displayName": "Script Pad",
                           "controls": [{"id": "jump", "kind": "button", "displayName": "Hop",
                                         "symbolName": "circle"}],
                           "defaultMapping": {}}}),
    );
    let shown = tab(&mut runtime, "my-pad");
    assert_eq!(shown["source"], "file", "{shown:?}");
    assert_eq!(shown["mapping"]["jump"]["kind"], "toggleTTS");

    // The pad's south button is still the file's Jump.
    let events = pad_press(&mut runtime, "cross", true);
    pad_press(&mut runtime, "cross", false);
    assert!(runtime.config().tts_enabled, "{events:?}");
    assert_eq!(
        activity_lines(&events).first().map(String::as_str),
        Some("Jump · Speech on/off → Spoken replies on.")
    );

    // An edit now seeds the store from the file, not the script.
    command(
        &mut runtime,
        json!({"type": "setAction", "profile": "my-pad", "control": "jump",
               "action": {"kind": "none"}}),
    );
    let stored = runtime
        .config()
        .device_mappings
        .get("my-pad")
        .cloned()
        .unwrap_or_default();
    assert_eq!(stored.len(), 2, "the file's whole layout: {stored:?}");

    // Once picked, its tab is the script's.
    pick(&mut runtime, Some("Registered/my-pad"));
    let shown = tab(&mut runtime, "my-pad");
    assert_eq!(shown["source"], "registered", "{shown:?}");
    assert_eq!(shown["displayName"], "Script Pad", "{shown:?}");
}

/// `Runtime::own_profile` lets a connected registration stand in for an id
/// no file holds, so it relies on the core refusing a built-in id at
/// `registerDevice`: a script can't change how a physical Xbox pad on the
/// built-in profile resolves its buttons (ADR 0013).
#[test]
fn a_registration_with_a_built_in_id_is_refused_and_changes_nothing() {
    const XBOX: &str = "xbox/Xbox Wireless Controller";
    let sandbox = Sandbox::new("built-in-id");
    let sockets = SharedSockets::default();
    let mut runtime = make(&sandbox, &sockets, |_| {});
    let pad = ConnectedDevice {
        id: XBOX.to_owned(),
        profile_id: String::from("xbox"),
        display_name: String::from("Xbox Wireless Controller"),
        ..Default::default()
    };
    runtime.controllers.devices.insert(0, pad.clone());
    runtime
        .controllers
        .events
        .push_back(ControllerEvent::Connected(pad));
    runtime.poll();

    let client = hello(&mut runtime, &sockets);
    say(
        &mut runtime,
        &sockets,
        client,
        json!({"type": "registerDevice",
               "profile": {"formatVersion": 1, "id": "xbox", "displayName": "Script Pad",
                           "controls": [{"id": "rb", "kind": "button", "displayName": "Script RB",
                                         "symbolName": "circle"}],
                           "defaultMapping": {"rb": {"none": {}}}}}),
    );
    let errors = of_type(&sockets.messages(client), "error");
    assert_eq!(errors.len(), 1, "{errors:?}");
    assert_eq!(errors[0]["code"], "malformed_profile", "{errors:?}");
    assert_eq!(controller(&mut runtime, "Registered/xbox"), None);
    let shown = tab(&mut runtime, "xbox");
    assert_eq!(shown["source"], "builtIn", "{shown:?}");
    assert_eq!(shown["mapping"]["rb"]["kind"], "toggleTTS", "{shown:?}");

    // The pad's RB still toggles speech, named by the built-in profile.
    for pressed in [true, false] {
        runtime
            .controllers
            .events
            .push_back(ControllerEvent::Control {
                device: XBOX.to_owned(),
                control: String::from("rb"),
                pressed,
            });
        let events = wire(&runtime.poll());
        if pressed {
            assert!(runtime.config().tts_enabled, "{events:?}");
            let lines = activity_lines(&events);
            assert!(
                lines.first().is_some_and(|line| line.contains("RB Bumper")),
                "{lines:?}"
            );
        }
    }
}

#[test]
fn install_hooks_restart_drops_registered_devices() {
    let sandbox = Sandbox::new("restart");
    let sockets = SharedSockets::default();
    let mut runtime = make(&sandbox, &sockets, |_| {});
    let client = hello(&mut runtime, &sockets);
    register(&mut runtime, &sockets, client);
    assert!(controller(&mut runtime, PEDAL).is_some());
    command(&mut runtime, json!({"type": "installHooks"}));
    assert_eq!(
        controller(&mut runtime, PEDAL),
        None,
        "gone with the listener"
    );
    assert_eq!(settings(&mut runtime)["registeredDevices"], json!([]));
}

#[test]
fn the_read_back_view_shows_the_token() {
    let sandbox = Sandbox::new("token");
    let sockets = SharedSockets::default();
    let mut runtime = make(&sandbox, &sockets, |_| {});
    assert_eq!(settings(&mut runtime)["remote"]["readBack"]["token"], TOKEN);
    let none = SharedSockets::default();
    let mut empty = runtime_with(
        &sandbox,
        Box::new(none),
        AppConfig {
            listener_token: String::new(),
            ..config(&sandbox, 4242)
        },
        None,
    );
    assert_eq!(
        settings(&mut empty)["remote"]["readBack"]["token"],
        Value::Null
    );
}

// MARK: real sockets

/// Waits for the loopback listener to bind, polling the runtime.
fn wait_listening(runtime: &mut Test) {
    let deadline = Instant::now() + Duration::from_secs(5);
    while !runtime.settings(Vec::new()).remote.read_back.listening {
        assert!(Instant::now() < deadline, "the listener never bound");
        runtime.poll();
        std::thread::sleep(Duration::from_millis(5));
    }
}

/// Polls the runtime until `done` holds, or fails after five seconds.
fn poll_until(runtime: &mut Test, what: &str, mut done: impl FnMut(&mut Test) -> bool) {
    let deadline = Instant::now() + Duration::from_secs(5);
    while !done(runtime) {
        assert!(Instant::now() < deadline, "timed out: {what}");
        runtime.poll();
        std::thread::sleep(Duration::from_millis(5));
    }
}

#[test]
fn the_loopback_listener_serves_a_real_websocket_client() {
    let sandbox = Sandbox::new("loopback");
    let port = free_port();
    let mut runtime = runtime_with(
        &sandbox,
        Box::new(LoopbackSockets::new()),
        config(&sandbox, port),
        None,
    );
    wait_listening(&mut runtime);
    let mut stream = TcpStream::connect(("127.0.0.1", port)).unwrap_or_else(|e| panic!("{e}"));
    stream
        .set_read_timeout(Some(Duration::from_millis(20)))
        .unwrap_or_else(|e| panic!("{e}"));
    stream
        .write_all(UPGRADE.as_bytes())
        .unwrap_or_else(|e| panic!("{e}"));
    for message in [
        json!({"type": "hello", "token": TOKEN}),
        json!({"type": "registerDevice", "profile": pedal_profile(json!({}))}),
    ] {
        stream
            .write_all(&client_frame(&message.to_string()))
            .unwrap_or_else(|e| panic!("{e}"));
    }
    let mut received = Vec::new();
    poll_until(&mut runtime, "a deviceState frame", |runtime| {
        let mut chunk = [0u8; 4096];
        if let Ok(read) = stream.read(&mut chunk) {
            received.extend_from_slice(&chunk[..read]);
        }
        let _ = runtime;
        !of_type(&server_messages(&received), "deviceState").is_empty()
    });
    let messages = server_messages(&received);
    assert_eq!(
        messages.first().map(|m| m["type"].clone()),
        Some(json!("welcome"))
    );
    assert!(controller(&mut runtime, PEDAL).is_some());
    drop(stream);
    poll_until(&mut runtime, "the device leaving", |runtime| {
        controller(runtime, PEDAL).is_none()
    });
    runtime.shutdown();
}

/// The first Python that answers `--version` (`POWERUP_PYTHON`, else
/// `python3`, else `python`); none skips the test, except on CI.
fn python_or_skip(test: &str) -> Option<String> {
    let candidates = std::env::var("POWERUP_PYTHON")
        .ok()
        .into_iter()
        .chain(["python3".to_owned(), "python".to_owned()]);
    for candidate in candidates {
        let answers = Command::new(&candidate)
            .arg("--version")
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .status()
            .is_ok_and(|status| status.success());
        if answers {
            return Some(candidate);
        }
    }
    assert!(
        std::env::var_os("CI").is_none(),
        "{test}: Python 3 is required on CI (set POWERUP_PYTHON, or put python3 or python on PATH)"
    );
    eprintln!("{test}: skipped, no Python 3 found");
    None
}

#[test]
fn the_fake_pedal_script_drives_the_app() {
    let Some(python) = python_or_skip("the_fake_pedal_script_drives_the_app") else {
        return;
    };
    let sandbox = Sandbox::new("pedal");
    let port = free_port();
    let mut runtime = runtime_with(
        &sandbox,
        Box::new(LoopbackSockets::new()),
        config(&sandbox, port),
        None,
    );
    wait_listening(&mut runtime);
    let script =
        PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../docs/examples/fake-pedal.py");
    // The token and the port are given, so the script never falls back to
    // PowerUp's default port.
    let mut pedal = Command::new(&python)
        .arg(&script)
        .arg(TOKEN)
        .arg(port.to_string())
        .env_remove("POWERUP_TOKEN")
        .env_remove("POWERUP_PORT")
        // A Windows pipe's default: the script must still print UTF-8,
        // since the untrusted_device message has an arrow in it.
        .env("PYTHONIOENCODING", "cp1252")
        .env_remove("PYTHONUTF8")
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .spawn()
        .unwrap_or_else(|e| panic!("{e}"));
    let (lines, printed) = mpsc::channel::<Value>();
    if let Some(stdout) = pedal.stdout.take() {
        std::thread::spawn(move || {
            for line in BufReader::new(stdout).lines().map_while(Result::ok) {
                if lines
                    .send(serde_json::from_str(&line).unwrap_or(Value::Null))
                    .is_err()
                {
                    return;
                }
            }
        });
    }
    let mut heard: Vec<Value> = Vec::new();
    let mut hears = |runtime: &mut Test, what: &str, wanted: &dyn Fn(&Value) -> bool| {
        poll_until(runtime, what, |_| {
            heard.extend(printed.try_iter());
            heard.iter().any(wanted)
        });
    };
    poll_until(&mut runtime, "the pedal registering", |runtime| {
        controller(runtime, PEDAL).is_some()
    });
    hears(&mut runtime, "a dark deviceState", &|m: &Value| {
        m["type"] == "deviceState" && m["light"] == "#000000"
    });
    pick(&mut runtime, Some(PEDAL));
    hears(&mut runtime, "an idle deviceState", &|m: &Value| {
        m["type"] == "deviceState" && m["status"] == "idle"
    });

    let mut stdin = pedal.stdin.take().unwrap_or_else(|| panic!("no stdin"));
    let toggle = |stdin: &mut std::process::ChildStdin| {
        stdin.write_all(b"\n").unwrap_or_else(|e| panic!("{e}"));
        stdin.flush().unwrap_or_else(|e| panic!("{e}"));
    };
    toggle(&mut stdin);
    hears(&mut runtime, "the refusal", &|m: &Value| {
        m["code"] == "untrusted_device"
    });
    assert_eq!(runtime.snapshot().voice.mode, None);
    toggle(&mut stdin);

    command(
        &mut runtime,
        json!({"type": "setDeviceTrust", "profile": "fake-pedal", "trusted": true}),
    );
    toggle(&mut stdin);
    poll_until(&mut runtime, "the hold recording", |runtime| {
        runtime.snapshot().voice.mode.is_some()
    });
    hears(&mut runtime, "a listening deviceState", &|m: &Value| {
        m["type"] == "deviceState" && m["status"] == "listening"
    });

    // The script stops mid-hold: the capture ends with what was said.
    let _ = pedal.kill();
    let _ = pedal.wait();
    poll_until(&mut runtime, "the capture ending", |runtime| {
        runtime.snapshot().voice.mode.is_none()
    });
    assert!(runtime.take_job().is_some());
    runtime.shutdown();
}
