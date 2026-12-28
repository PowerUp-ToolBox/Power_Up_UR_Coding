//! ACP agents through the runtime (#277, DESIGN v2.67), against the core's
//! mocks: the agent starts at launch with the chosen command and its
//! scrubbed environment, its handshake reaches the header, a prompt goes
//! out on its stdin, its permission request lights the banner and is
//! answered from the banner or the pad, and switching harness, New Session
//! and quitting stop it. No agent, npx or real program ever runs: the
//! mock host only records what it was asked.

use std::collections::BTreeMap;
use std::path::PathBuf;

use powerup_app::ipc::{UiCommand, UiEvent};
use powerup_app::runtime::{placed_folder, set_action, Platform, Runtime};
use powerup_core::action::Action;
use powerup_core::config::AppConfig;
use powerup_core::platform::acp_driver::AgentEnvironment;
use powerup_core::platform::mock::{
    Call, MockAudioInput, MockControllers, MockInputMeter, MockProcesses, MockSynthesizer,
};
use powerup_core::platform::{
    ConnectedDevice, ControllerEvent, PlatformResult, ProcessEvent, ProcessHost, ProcessId,
    ProcessSpec,
};
use serde_json::{json, Value};

type Test =
    Runtime<MockProcesses, MockAudioInput, MockControllers, MockSynthesizer, MockInputMeter>;

const PAD: &str = "dualsense/DualSense";

const INITIALIZED: &str = "{\"jsonrpc\": \"2.0\", \"id\": 1, \"result\": {\"protocolVersion\": 1, \"agentInfo\": {\"name\": \"MockAgent\", \"version\": \"1.0\"}}}\n";
const SESSION: &str = "{\"jsonrpc\": \"2.0\", \"id\": 2, \"result\": {\"sessionId\": \"mock-session\", \"models\": {\"currentModelId\": \"mock/model-1\"}}}\n";

fn asks(id: u64, title: &str, kind: &str, command: &str) -> String {
    json!({
        "jsonrpc": "2.0", "id": id, "method": "session/request_permission",
        "params": {"sessionId": "mock-session",
                   "toolCall": {"title": title, "kind": kind, "rawInput": {"command": command}},
                   "options": [
                       {"optionId": "allow-always", "name": "Always", "kind": "allow_always"},
                       {"optionId": "allow-once", "name": "Once", "kind": "allow_once"},
                       {"optionId": "reject-once", "name": "No", "kind": "reject_once"}]}
    })
    .to_string()
        + "\n"
}

fn runtime(name: &str, configure: impl FnOnce(&mut AppConfig)) -> Test {
    let folder =
        std::env::temp_dir().join(format!("powerup-app-acp-{name}-{}", std::process::id()));
    std::fs::create_dir_all(&folder).unwrap_or_else(|e| panic!("{e}"));
    let mut config = AppConfig {
        project_dir: placed_folder(&folder.to_string_lossy()),
        tts_enabled: false,
        harness_kind: String::from("acp"),
        acp_agent: String::from("custom"),
        acp_custom_command: String::from("/fake/agent acp"),
        ..AppConfig::default()
    };
    set_action(&mut config, "dualsense", "dpadUp", Action::Approve);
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
    runtime.set_agent_environment(AgentEnvironment {
        inherited_names: ["PATH", "CLAUDECODE", "CLAUDE_CODE_ENTRYPOINT"]
            .map(String::from)
            .to_vec(),
        path: Some(String::from("/usr/bin")),
        home: None,
        extras: Vec::new(),
        windows: false,
    });
    runtime.launch();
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

/// The agent (process `process`) printed `text`; what the window heard.
fn agent_says(runtime: &mut Test, process: u64, text: &str) -> Vec<Value> {
    runtime.host.events.push_back(ProcessEvent::Stdout {
        process,
        bytes: text.as_bytes().to_vec(),
    });
    wire(&runtime.poll())
}

fn status(runtime: &Test) -> Value {
    serde_json::to_value(runtime.status()).unwrap_or_else(|e| panic!("{e}"))
}

fn status_of<P: ProcessHost>(
    runtime: &Runtime<P, MockAudioInput, MockControllers, MockSynthesizer, MockInputMeter>,
) -> Value {
    serde_json::to_value(runtime.status()).unwrap_or_else(|e| panic!("{e}"))
}

/// Every line written to `process`.
fn written(runtime: &Test, process: u64) -> Vec<String> {
    runtime
        .host
        .calls
        .iter()
        .filter_map(|call| match call {
            Call::Write { process: to, bytes } if *to == process => {
                Some(String::from_utf8_lossy(bytes).into_owned())
            }
            _ => None,
        })
        .collect()
}

fn spawns(runtime: &Test) -> Vec<powerup_core::platform::ProcessSpec> {
    runtime
        .host
        .calls
        .iter()
        .filter_map(|call| match call {
            Call::Spawn(spec) => Some(spec.clone()),
            _ => None,
        })
        .collect()
}

/// The banner's last state in `events`: `Some(null)` when it was cleared.
fn banner(events: &[Value]) -> Option<Value> {
    events
        .iter()
        .rev()
        .find(|event| event["type"] == "permission")
        .map(|event| event["pending"].clone())
}

/// A launched runtime whose agent finished its handshake and has a turn
/// in flight (`session/prompt` is request 3).
fn turn(name: &str) -> Test {
    let mut runtime = runtime(name, |_| {});
    agent_says(&mut runtime, 1, INITIALIZED);
    agent_says(&mut runtime, 1, SESSION);
    command(
        &mut runtime,
        json!({"type": "intent", "name": "sendPrompt", "text": "fix the tests"}),
    );
    runtime
}

fn connect(runtime: &mut Test) {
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

fn tap(runtime: &mut Test, control: &str) -> Vec<Value> {
    let mut events = Vec::new();
    for pressed in [true, false] {
        runtime
            .controllers
            .events
            .push_back(ControllerEvent::Control {
                device: PAD.to_owned(),
                control: control.to_owned(),
                pressed,
            });
        events.extend(wire(&runtime.poll()));
    }
    events
}

#[test]
fn the_agent_starts_at_launch_and_its_session_reaches_the_header() {
    let mut runtime = runtime("launch", |_| {});
    let spawned = spawns(&runtime);
    assert_eq!(spawned.len(), 1, "{:?}", runtime.host.calls);
    let spec = &spawned[0];
    assert_eq!(spec.program, PathBuf::from("/fake/agent"));
    assert_eq!(spec.arguments, ["acp"]);
    assert_eq!(
        spec.working_directory
            .as_deref()
            .map(|path| path.to_string_lossy().into_owned()),
        runtime.config().project_dir
    );
    assert_eq!(
        spec.remove_environment,
        ["CLAUDECODE", "CLAUDE_CODE_ENTRYPOINT"],
        "the Claude-nesting markers (HK-127)"
    );
    assert!(spec
        .environment
        .contains(&(String::from("PATH"), String::from("/usr/bin:/fake"))));
    assert!(written(&runtime, 1)[0].contains("\"method\":\"initialize\""));
    assert_eq!(status(&runtime)["harnessState"], "starting");

    agent_says(&mut runtime, 1, INITIALIZED);
    agent_says(&mut runtime, 1, SESSION);
    let header = status(&runtime);
    assert_eq!(header["harnessState"], "ready");
    assert_eq!(header["sessionId"], "mock-session");
    assert!(
        header["model"]
            .as_str()
            .unwrap_or_default()
            .contains("mock/model-1"),
        "{header}"
    );
    assert_eq!(
        header["reportsCostUsd"], false,
        "ACP reports tokens (HK-142)"
    );
    assert_eq!(header["harnessKind"], "acp");

    // A prompt from the prompt box goes out on the agent's stdin, and the
    // turn's usage reaches the token chip.
    command(
        &mut runtime,
        json!({"type": "intent", "name": "sendPrompt", "text": "hello"}),
    );
    assert!(
        written(&runtime, 1)
            .iter()
            .any(|line| line.contains(r#""method":"session\/prompt""#) && line.contains("hello")),
        "{:?}",
        written(&runtime, 1)
    );
    assert_eq!(status(&runtime)["harnessState"], "working");
    agent_says(
        &mut runtime,
        1,
        "{\"jsonrpc\":\"2.0\",\"method\":\"session/update\",\"params\":{\"sessionId\":\"mock-session\",\"update\":{\"sessionUpdate\":\"agent_message_chunk\",\"content\":{\"type\":\"text\",\"text\":\"Hi there.\"}}}}\n",
    );
    agent_says(
        &mut runtime,
        1,
        "{\"jsonrpc\":\"2.0\",\"id\":3,\"result\":{\"stopReason\":\"end_turn\",\"usage\":{\"inputTokens\":100,\"outputTokens\":50}}}\n",
    );
    let header = status(&runtime);
    assert_eq!(header["harnessState"], "ready");
    assert_eq!(header["totalTokens"], 150);
    assert_eq!(runtime.last_reply(), "Hi there.");
}

#[test]
fn the_banner_shows_the_agents_request_and_allow_answers_it_once() {
    let mut runtime = turn("banner");
    let shown = agent_says(
        &mut runtime,
        1,
        &asks(100, "Run npm test", "execute", "npm test"),
    );
    let pending = banner(&shown).unwrap_or_else(|| panic!("{shown:?}"));
    assert_eq!(pending["name"], "Run npm test");
    assert_eq!(pending["detail"], "npm test");
    assert_eq!(pending["isDestructive"], false);

    let before = written(&runtime, 1).len();
    let answered = command(
        &mut runtime,
        json!({"type": "answerPermission", "allow": true}),
    );
    assert_eq!(banner(&answered), Some(Value::Null), "{answered:?}");
    let lines = written(&runtime, 1);
    assert_eq!(lines.len(), before + 1, "{lines:?}");
    assert!(
        lines[before].contains("\"id\":100")
            && lines[before].contains("\"optionId\":\"allow-once\""),
        "{}",
        lines[before]
    );

    // Deny on the next one answers with the reject option.
    agent_says(&mut runtime, 1, &asks(101, "Edit", "edit", "a.txt"));
    command(
        &mut runtime,
        json!({"type": "answerPermission", "allow": false}),
    );
    let lines = written(&runtime, 1);
    assert!(
        lines
            .last()
            .is_some_and(|line| line.contains("\"id\":101") && line.contains("reject-once")),
        "{lines:?}"
    );
}

/// v2.39: a destructive request takes a second Allow; the pad's Approve
/// arms and confirms it the same way.
#[test]
fn a_destructive_request_takes_two_allows_from_the_banner_or_the_pad() {
    let mut runtime = turn("destructive");
    let shown = agent_says(
        &mut runtime,
        1,
        &asks(100, "Run shell", "execute", "git reset --hard HEAD~3"),
    );
    let pending = banner(&shown).unwrap_or_else(|| panic!("{shown:?}"));
    assert_eq!(pending["isDestructive"], true);
    let before = written(&runtime, 1).len();
    let first = command(
        &mut runtime,
        json!({"type": "answerPermission", "allow": true}),
    );
    assert_eq!(
        banner(&first).map(|pending| pending["armed"].clone()),
        Some(json!(true))
    );
    assert_eq!(
        written(&runtime, 1).len(),
        before,
        "the first Allow only arms"
    );
    command(
        &mut runtime,
        json!({"type": "answerPermission", "allow": true}),
    );
    assert_eq!(written(&runtime, 1).len(), before + 1);

    connect(&mut runtime);
    agent_says(
        &mut runtime,
        1,
        &asks(101, "Run shell", "execute", "rm -rf build"),
    );
    let before = written(&runtime, 1).len();
    let armed = tap(&mut runtime, "dpadUp");
    assert_eq!(
        banner(&armed).map(|pending| pending["armed"].clone()),
        Some(json!(true))
    );
    assert_eq!(written(&runtime, 1).len(), before);
    let confirmed = tap(&mut runtime, "dpadUp");
    assert_eq!(banner(&confirmed), Some(Value::Null), "{confirmed:?}");
    let lines = written(&runtime, 1);
    assert!(
        lines
            .last()
            .is_some_and(|line| line.contains("\"id\":101") && line.contains("allow-once")),
        "{lines:?}"
    );
    assert!(
        runtime
            .snapshot()
            .activity
            .iter()
            .any(|entry| entry.line.contains("D-Pad Up")),
        "the press is in the feed"
    );
}

#[test]
fn switching_to_claude_stops_the_agent_and_new_session_restarts_it() {
    let mut runtime = turn("switch");
    // New Session: the agent is stopped and a new one spawned.
    command(
        &mut runtime,
        json!({"type": "intent", "name": "newSession"}),
    );
    assert!(
        runtime.host.calls.contains(&Call::CloseStdin(1)),
        "{:?}",
        runtime.host.calls
    );
    let spawned = spawns(&runtime);
    assert_eq!(spawned.len(), 2, "{spawned:?}");
    assert_eq!(spawned[1].program, PathBuf::from("/fake/agent"));

    // Harness → Claude Code: the agent stops, and Claude starts with the
    // next message.
    command(
        &mut runtime,
        json!({"type": "updateSettings", "changes": [{"key": "harnessKind", "value": "claude"}]}),
    );
    assert!(
        runtime.host.calls.contains(&Call::CloseStdin(2)),
        "{:?}",
        runtime.host.calls
    );
    assert_eq!(status(&runtime)["harnessKind"], "claude");
    assert_eq!(status(&runtime)["reportsCostUsd"], true);
    command(
        &mut runtime,
        json!({"type": "intent", "name": "sendPrompt", "text": "hello"}),
    );
    let spawned = spawns(&runtime);
    assert_eq!(
        spawned.last().map(|spec| spec.program.clone()),
        Some(PathBuf::from("/fake/claude")),
        "{spawned:?}"
    );
    assert!(
        spawned
            .last()
            .is_some_and(|spec| spec.remove_environment.is_empty()),
        "Claude launches as before"
    );
}

#[test]
fn the_agent_and_its_command_come_from_settings() {
    let mut runtime = runtime("settings", |config| {
        config.harness_kind = String::from("claude");
    });
    let settings =
        serde_json::to_value(runtime.settings(Vec::new())).unwrap_or_else(|e| panic!("{e}"));
    assert_eq!(settings["values"]["acpAgent"], "custom");
    assert_eq!(settings["values"]["acpCustomCommand"], "/fake/agent acp");

    command(
        &mut runtime,
        json!({"type": "updateSettings", "changes": [
            {"key": "acpAgent", "value": "Opencode"},
            {"key": "acpCustomCommand", "value": "  /other/agent  --acp "}
        ]}),
    );
    assert_eq!(
        runtime.config().acp_agent,
        "custom",
        "an unknown agent is ignored"
    );
    assert_eq!(
        runtime.config().acp_custom_command,
        "  /other/agent  --acp ",
        "stored as typed"
    );

    // opencode isn't on the mock's path: the core's friendly line.
    command(
        &mut runtime,
        json!({"type": "updateSettings", "changes": [
            {"key": "harnessKind", "value": "acp"},
            {"key": "acpAgent", "value": "opencode"}
        ]}),
    );
    assert_eq!(runtime.config().acp_agent, "opencode");
    let before = spawns(&runtime).len();
    command(
        &mut runtime,
        json!({"type": "intent", "name": "sendPrompt", "text": "hello"}),
    );
    assert_eq!(spawns(&runtime).len(), before, "nothing spawned");
    let shown: Vec<String> = runtime
        .snapshot()
        .entries
        .iter()
        .map(|entry| entry.text.clone())
        .collect();
    assert!(
        shown
            .iter()
            .any(|text| text.starts_with("Couldn't find the opencode command")),
        "{shown:?}"
    );

    // With opencode where the host finds it, the next message starts it.
    runtime
        .host
        .programs
        .insert(String::from("opencode"), PathBuf::from("/opt/oc/opencode"));
    command(
        &mut runtime,
        json!({"type": "intent", "name": "sendPrompt", "text": "hello"}),
    );
    let spawned = spawns(&runtime);
    assert_eq!(
        spawned
            .last()
            .map(|spec| (spec.program.clone(), spec.arguments.clone())),
        Some((PathBuf::from("/opt/oc/opencode"), vec![String::from("acp")]))
    );
}

#[test]
fn quitting_stops_the_agent() {
    let mut runtime = turn("quit");
    runtime.shutdown();
    assert!(
        runtime.host.calls.contains(&Call::CloseStdin(1)),
        "{:?}",
        runtime.host.calls
    );
}

#[test]
fn an_unexpected_exit_is_shown_and_the_header_reads_stopped() {
    let mut runtime = turn("exit");
    runtime.host.events.push_back(ProcessEvent::Stderr {
        process: 1,
        bytes: b"agent: out of credits\n".to_vec(),
    });
    runtime.host.events.push_back(ProcessEvent::Exited {
        process: 1,
        code: Some(2),
    });
    runtime.poll();
    assert_eq!(status(&runtime)["harnessState"], "stopped");
    let shown: Vec<String> = runtime
        .snapshot()
        .entries
        .iter()
        .map(|entry| entry.text.clone())
        .collect();
    assert!(
        shown.iter().any(|text| text.contains("out of credits")),
        "{shown:?}"
    );
}

/// The core's mock host, counting how often a program is looked up.
#[derive(Default)]
struct CountingHost {
    inner: MockProcesses,
    lookups: std::cell::Cell<usize>,
}

impl ProcessHost for CountingHost {
    fn resolve(&self, program: &str) -> Option<PathBuf> {
        self.lookups.set(self.lookups.get() + 1);
        self.inner.resolve(program)
    }
    fn spawn(&mut self, spec: &ProcessSpec) -> PlatformResult<ProcessId> {
        self.inner.spawn(spec)
    }
    fn write(&mut self, process: ProcessId, bytes: &[u8]) -> PlatformResult<()> {
        self.inner.write(process, bytes)
    }
    fn close_stdin(&mut self, process: ProcessId) {
        self.inner.close_stdin(process);
    }
    fn terminate(&mut self, process: ProcessId) {
        self.inner.terminate(process);
    }
    fn poll(&mut self) -> Vec<ProcessEvent> {
        self.inner.poll()
    }
}

type Counted =
    Runtime<CountingHost, MockAudioInput, MockControllers, MockSynthesizer, MockInputMeter>;

fn counted_says(runtime: &mut Counted, text: &str) {
    runtime.host.inner.events.push_back(ProcessEvent::Stdout {
        process: 1,
        bytes: text.as_bytes().to_vec(),
    });
    runtime.poll();
}

fn counted_command(runtime: &mut Counted, json: Value) {
    let command: UiCommand = serde_json::from_value(json).unwrap_or_else(|e| panic!("{e}"));
    runtime.command(command);
}

#[test]
fn a_streaming_reply_doesnt_look_the_agent_up_for_every_chunk() {
    let folder =
        std::env::temp_dir().join(format!("powerup-app-acp-lookups-{}", std::process::id()));
    std::fs::create_dir_all(&folder).unwrap_or_else(|e| panic!("{e}"));
    let config = AppConfig {
        project_dir: placed_folder(&folder.to_string_lossy()),
        tts_enabled: false,
        harness_kind: String::from("acp"),
        acp_agent: String::from("opencode"),
        ..AppConfig::default()
    };
    let mut host = CountingHost::default();
    host.inner.programs = BTreeMap::from([
        (String::from("claude"), PathBuf::from("/fake/claude")),
        (String::from("opencode"), PathBuf::from("/opt/oc/opencode")),
    ]);
    let platform = Platform {
        processes: host,
        audio: MockAudioInput::default(),
        controllers: MockControllers::default(),
        speech: MockSynthesizer::default(),
        meter: MockInputMeter::default(),
    };
    let mut runtime: Counted = Runtime::with_platform(platform, config, None);
    runtime.launch();
    counted_says(&mut runtime, INITIALIZED);
    counted_says(&mut runtime, SESSION);
    counted_command(
        &mut runtime,
        json!({"type": "intent", "name": "sendPrompt", "text": "hello"}),
    );
    assert_eq!(status_of(&runtime)["harnessState"], "working");

    let before = runtime.host.lookups.get();
    let chunk = "{\"jsonrpc\":\"2.0\",\"method\":\"session/update\",\"params\":{\"sessionId\":\"mock-session\",\"update\":{\"sessionUpdate\":\"agent_message_chunk\",\"content\":{\"type\":\"text\",\"text\":\"word \"}}}}\n";
    for _ in 0..200 {
        counted_says(&mut runtime, chunk);
    }
    let during = runtime.host.lookups.get() - before;
    assert!(
        during <= 1,
        "at most one lookup for the reply, not one per chunk: {during}"
    );

    // A person's command looks again, so an agent installed meanwhile is
    // found (`the_agent_and_its_command_come_from_settings` pins the spawn).
    let before = runtime.host.lookups.get();
    counted_command(
        &mut runtime,
        json!({"type": "intent", "name": "stopSpeaking"}),
    );
    assert!(runtime.host.lookups.get() > before);
}
