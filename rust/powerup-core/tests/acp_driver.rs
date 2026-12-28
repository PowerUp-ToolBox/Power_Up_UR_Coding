//! The ACP adapter on a process host (DESIGN v2.67), against the mocks:
//! the spawn and its environment, lines split across reads, permission
//! answers, stop and its grace kill, the start watchdog, exits, and two
//! drivers sharing one host (HK-445). The lines the agent sends are the
//! mock agent's, as `acp-adapter.json`'s "mock agent:" cases hold them.

use std::collections::BTreeMap;
use std::path::PathBuf;
use std::time::{Duration, Instant};

use powerup_core::harness::{HarnessConfiguration, HarnessEvent, HarnessState};
use powerup_core::platform::acp_driver::{AcpDriver, AgentEnvironment};
use powerup_core::platform::claude_driver::ClaudeDriver;
use powerup_core::platform::mock::{Call, MockProcesses};
use powerup_core::platform::{ProcessEvent, ProcessHost};

const INITIALIZED: &str = "{\"jsonrpc\": \"2.0\", \"id\": 1, \"result\": {\"protocolVersion\": 1, \"agentInfo\": {\"name\": \"MockAgent\", \"version\": \"1.0\"}}}\n";
const SESSION: &str = "{\"jsonrpc\": \"2.0\", \"id\": 2, \"result\": {\"sessionId\": \"mock-session\", \"models\": {\"currentModelId\": \"mock/model-1\"}}}\n";
const ASKS: &str = "{\"jsonrpc\": \"2.0\", \"id\": 100, \"method\": \"session/request_permission\", \"params\": {\"sessionId\": \"mock-session\", \"toolCall\": {\"title\": \"Edit a.swift\", \"kind\": \"edit\", \"rawInput\": {\"file_path\": \"/tmp/a.swift\"}}, \"options\": [{\"optionId\": \"allow-always\", \"name\": \"Always\", \"kind\": \"allow_always\"}, {\"optionId\": \"allow-once\", \"name\": \"Once\", \"kind\": \"allow_once\"}, {\"optionId\": \"reject-once\", \"name\": \"No\", \"kind\": \"reject_once\"}]}}\n";

fn configuration(command: &[&str]) -> HarnessConfiguration {
    HarnessConfiguration {
        project_dir: String::from("/work"),
        model: String::from("default"),
        permission_mode: String::from("default"),
        effort: String::from("default"),
        resume_session_id: None,
        binary_path_override: None,
        agent_command: Some(command.iter().map(|piece| (*piece).to_owned()).collect()),
    }
}

fn environment() -> AgentEnvironment {
    AgentEnvironment {
        inherited_names: [
            "PATH",
            "CLAUDECODE",
            "CLAUDE_PID",
            "CLAUDE_CODE_ENTRYPOINT",
            "HOME",
        ]
        .map(String::from)
        .to_vec(),
        path: Some(String::from("/usr/bin")),
        home: None,
        extras: vec![PathBuf::from("/usr/local/bin")],
        windows: false,
    }
}

fn stdout(host: &mut MockProcesses, process: u64, text: &str) {
    host.events.push_back(ProcessEvent::Stdout {
        process,
        bytes: text.as_bytes().to_vec(),
    });
}

/// Every line written to `process`, as text.
fn written(host: &MockProcesses, process: u64) -> Vec<String> {
    host.calls
        .iter()
        .filter_map(|call| match call {
            Call::Write { process: to, bytes } if *to == process => {
                Some(String::from_utf8_lossy(bytes).into_owned())
            }
            _ => None,
        })
        .collect()
}

/// A driver whose agent (process 1) finished its handshake.
fn ready() -> (AcpDriver, MockProcesses) {
    let mut host = MockProcesses::default();
    let mut driver = AcpDriver::new();
    driver.start(&mut host, &configuration(&["/bin/agent"]), &environment());
    stdout(&mut host, 1, INITIALIZED);
    stdout(&mut host, 1, SESSION);
    driver.poll(&mut host);
    assert_eq!(driver.snapshot().state, HarnessState::Ready);
    (driver, host)
}

#[test]
fn the_agent_spawns_in_the_project_folder_without_the_nesting_markers() {
    let mut host = MockProcesses::default();
    let mut driver = AcpDriver::new();
    let events = driver.start(
        &mut host,
        &configuration(&[
            r"C:\npm\npx.cmd",
            "-y",
            "@agentclientprotocol/claude-agent-acp",
        ]),
        &environment(),
    );
    assert!(events.is_empty(), "{events:?}");
    let Some(Call::Spawn(spec)) = host.calls.first() else {
        panic!("no spawn: {:?}", host.calls)
    };
    assert_eq!(spec.program, PathBuf::from(r"C:\npm\npx.cmd"));
    assert_eq!(
        spec.arguments,
        ["-y", "@agentclientprotocol/claude-agent-acp"]
    );
    assert!(spec.through_shell, "npm's shim is a batch file");
    assert_eq!(spec.working_directory, Some(PathBuf::from("/work")));
    assert_eq!(
        spec.remove_environment,
        ["CLAUDECODE", "CLAUDE_PID", "CLAUDE_CODE_ENTRYPOINT"],
        "HK-127"
    );
    let path = spec
        .environment
        .iter()
        .find(|(name, _)| name == "PATH")
        .map(|(_, value)| value.as_str());
    assert!(
        path.is_some_and(|path| path.starts_with("/usr/bin:") && path.ends_with(":/usr/local/bin")),
        "{path:?}"
    );
    assert_eq!(driver.snapshot().state, HarnessState::Starting);
    assert!(driver.is_running());
    assert!(driver.owns(1));
    let lines = written(&host, 1);
    assert_eq!(lines.len(), 1, "{lines:?}");
    assert!(lines[0].contains("\"method\":\"initialize\""), "{lines:?}");
    assert!(lines[0].ends_with('\n'));
}

#[test]
fn the_handshake_split_mid_line_reaches_ready() {
    let mut host = MockProcesses::default();
    let mut driver = AcpDriver::new();
    driver.start(
        &mut host,
        &configuration(&["/bin/agent", "acp"]),
        &environment(),
    );
    let script = format!("{INITIALIZED}{SESSION}");
    let (first, second) = script.split_at(INITIALIZED.len() + 40);
    stdout(&mut host, 1, first);
    let events = driver.poll(&mut host);
    assert!(events.is_empty(), "{events:?}");
    assert!(
        written(&host, 1)
            .iter()
            .any(|line| line.contains(r#""method":"session\/new""#)
                && line.contains(r#""cwd":"\/work""#)),
        "{:?}",
        host.calls
    );
    stdout(&mut host, 1, second);
    let events = driver.poll(&mut host);
    assert_eq!(
        events,
        [HarnessEvent::SessionReady {
            session_id: String::from("mock-session"),
            model: String::from("mock/model-1"),
        }]
    );
    let snapshot = driver.snapshot();
    assert_eq!(snapshot.state, HarnessState::Ready);
    assert_eq!(snapshot.session_id.as_deref(), Some("mock-session"));
    assert_eq!(snapshot.model_name.as_deref(), Some("mock/model-1"));
}

#[test]
fn a_permission_request_is_answered_once() {
    let (mut driver, mut host) = ready();
    driver.send(&mut host, "edit it");
    stdout(&mut host, 1, ASKS);
    let events = driver.poll(&mut host);
    assert_eq!(
        events,
        [HarnessEvent::PermissionRequest {
            id: String::from("100"),
            name: String::from("Edit a.swift"),
            kind: String::from("edit"),
            detail: String::from("/tmp/a.swift"),
        }]
    );
    let before = written(&host, 1).len();
    driver.respond_to_permission(&mut host, "100", true);
    let lines = written(&host, 1);
    assert_eq!(lines.len(), before + 1);
    let answer = &lines[before];
    assert!(answer.contains("\"id\":100"), "{answer}");
    assert!(
        answer.contains("\"outcome\":\"selected\"")
            && answer.contains("\"optionId\":\"allow-once\""),
        "a press never picks always: {answer}"
    );
    driver.respond_to_permission(&mut host, "100", true);
    assert_eq!(
        written(&host, 1).len(),
        before + 1,
        "a second answer writes nothing"
    );
}

#[test]
fn stop_cancels_closes_stdin_and_kills_only_after_the_grace() {
    let (mut driver, mut host) = ready();
    driver.send(&mut host, "edit it");
    stdout(&mut host, 1, ASKS);
    driver.poll(&mut host);
    let before = host.calls.len();
    let stopped = Instant::now();
    let events = driver.stop(&mut host);
    assert!(events.is_empty(), "{events:?}");
    let after: Vec<&Call> = host.calls[before..].iter().collect();
    assert!(
        matches!(after.first(), Some(Call::Write { bytes, .. }) if String::from_utf8_lossy(bytes).contains("\"cancelled\"")),
        "the pending request is answered cancelled first: {after:?}"
    );
    assert!(
        matches!(after.last(), Some(Call::CloseStdin(1))),
        "{after:?}"
    );
    assert_eq!(driver.snapshot().state, HarnessState::Stopped);
    assert!(!driver.is_running());
    assert!(driver.owns(1), "it is still shutting down");

    driver.tick(&mut host, stopped + Duration::from_secs(1));
    assert!(!host.calls.contains(&Call::Terminate(1)), "not before 2 s");
    driver.tick(&mut host, stopped + Duration::from_millis(2500));
    assert_eq!(
        host.calls
            .iter()
            .filter(|call| **call == Call::Terminate(1))
            .count(),
        1
    );

    host.events.push_back(ProcessEvent::Exited {
        process: 1,
        code: None,
    });
    let events = driver.poll(&mut host);
    assert!(
        events.is_empty(),
        "an exit after a stop is expected: {events:?}"
    );
    assert!(!driver.owns(1));
}

#[test]
fn the_start_watchdog_stops_a_wedged_agent_but_not_a_later_launch() {
    let mut host = MockProcesses::default();
    let mut driver = AcpDriver::new();
    let started = Instant::now();
    driver.start(&mut host, &configuration(&["/bin/agent"]), &environment());
    assert!(driver
        .tick(&mut host, started + Duration::from_secs(20))
        .is_empty());
    let events = driver.tick(&mut host, started + Duration::from_secs(31));
    assert_eq!(
        events,
        [HarnessEvent::RuntimeError(String::from(
            "The ACP agent didn't finish starting within 30 seconds."
        ))]
    );
    assert_eq!(driver.snapshot().state, HarnessState::Stopped);
    assert!(host.calls.contains(&Call::CloseStdin(1)));

    // A replaced launch: its watchdog, output and exit do nothing.
    let mut host = MockProcesses::default();
    let mut driver = AcpDriver::new();
    let started = Instant::now();
    driver.start(&mut host, &configuration(&["/bin/agent"]), &environment());
    driver.start(&mut host, &configuration(&["/bin/agent"]), &environment());
    assert!(driver.owns(1) && driver.owns(2));
    stdout(&mut host, 1, INITIALIZED);
    host.events.push_back(ProcessEvent::Exited {
        process: 1,
        code: Some(1),
    });
    // The ids keep counting across launches (HK-401).
    stdout(&mut host, 2, &INITIALIZED.replace("\"id\": 1", "\"id\": 2"));
    stdout(&mut host, 2, &SESSION.replace("\"id\": 2", "\"id\": 3"));
    let events = driver.poll(&mut host);
    assert_eq!(events.len(), 1, "only the new launch's ready: {events:?}");
    assert_eq!(written(&host, 1).len(), 1, "only its own initialize");
    let events = driver.tick(&mut host, started + Duration::from_secs(31));
    assert!(events.is_empty(), "{events:?}");
    assert_eq!(driver.snapshot().state, HarnessState::Ready);
}

#[test]
fn an_unexpected_exit_shows_the_stderr_tail_and_drops_an_unfinished_line() {
    let (mut driver, mut host) = ready();
    let noise = "x".repeat(700);
    host.events.push_back(ProcessEvent::Stderr {
        process: 1,
        bytes: format!("{noise}  the agent fell over\n").into_bytes(),
    });
    // No newline: v2.13 C.6 drops it at exit, unlike the Claude driver.
    stdout(
        &mut host,
        1,
        "{\"jsonrpc\":\"2.0\",\"method\":\"session/update\",\"params\":{\"sessionId\":\"mock-session\",\"update\":{\"sessionUpdate\":\"agent_message_chunk\",\"content\":{\"type\":\"text\",\"text\":\"late\"}}}}",
    );
    host.events.push_back(ProcessEvent::Exited {
        process: 1,
        code: Some(3),
    });
    let events = driver.poll(&mut host);
    let Some(HarnessEvent::RuntimeError(tail)) = events.first() else {
        panic!("{events:?}")
    };
    assert_eq!(tail.chars().count(), 500);
    assert!(tail.ends_with("the agent fell over"), "trimmed: {tail:?}");
    assert_eq!(events.get(1), Some(&HarnessEvent::Ended { exit_code: 3 }));
    assert_eq!(
        events.len(),
        2,
        "the unterminated line is not flushed: {events:?}"
    );
    assert_eq!(driver.snapshot().state, HarnessState::Stopped);
}

#[test]
fn a_failed_spawn_is_the_adapters_error() {
    struct Refusing(MockProcesses);
    impl ProcessHost for Refusing {
        fn resolve(&self, program: &str) -> Option<PathBuf> {
            self.0.resolve(program)
        }
        fn spawn(
            &mut self,
            _spec: &powerup_core::platform::ProcessSpec,
        ) -> powerup_core::platform::PlatformResult<u64> {
            Err(powerup_core::platform::PlatformError::Failed(String::from(
                "no such file",
            )))
        }
        fn write(
            &mut self,
            process: u64,
            bytes: &[u8],
        ) -> powerup_core::platform::PlatformResult<()> {
            self.0.write(process, bytes)
        }
        fn close_stdin(&mut self, process: u64) {
            self.0.close_stdin(process)
        }
        fn terminate(&mut self, process: u64) {
            self.0.terminate(process)
        }
        fn poll(&mut self) -> Vec<ProcessEvent> {
            self.0.poll()
        }
    }
    let mut host = Refusing(MockProcesses::default());
    let mut driver = AcpDriver::new();
    let events = driver.start(&mut host, &configuration(&["/no/agent"]), &environment());
    assert_eq!(
        events,
        [HarnessEvent::RuntimeError(String::from(
            "Couldn't start the ACP agent (/no/agent): no such file"
        ))]
    );
    assert_eq!(driver.snapshot().state, HarnessState::Stopped);
    assert!(!driver.is_running());
    assert!(host.0.calls.is_empty(), "nothing written");
}

/// HK-445: `ClaudeDriver::poll` drains the host and drops what isn't its
/// own, so two drivers on one host poll it once and route by `owns`.
#[test]
fn two_drivers_share_one_host_when_events_are_routed_by_owner() {
    let mut host = MockProcesses {
        programs: BTreeMap::from([(String::from("claude"), PathBuf::from("/bin/claude"))]),
        ..Default::default()
    };
    let mut claude = ClaudeDriver::new(String::from("t"));
    claude.start(&mut host, &configuration(&[]));
    let mut acp = AcpDriver::new();
    acp.start(&mut host, &configuration(&["/bin/agent"]), &environment());
    assert!(claude.owns(1) && !claude.owns(2));
    assert!(acp.owns(2) && !acp.owns(1));

    stdout(
        &mut host,
        1,
        "{\"type\":\"system\",\"subtype\":\"init\",\"session_id\":\"s1\",\"model\":\"claude-x\"}\n",
    );
    stdout(&mut host, 2, INITIALIZED);
    stdout(&mut host, 2, SESSION);
    host.events.push_back(ProcessEvent::Exited {
        process: 1,
        code: Some(0),
    });
    let mut claude_events = Vec::new();
    let mut acp_events = Vec::new();
    for event in host.poll() {
        let process = event.process();
        if claude.owns(process) {
            claude_events.extend(claude.handle(&mut host, event));
        } else if acp.owns(process) {
            acp_events.extend(acp.handle(&mut host, event));
        }
    }
    assert!(
        claude_events.contains(&HarnessEvent::SessionReady {
            session_id: String::from("s1"),
            model: String::from("claude-x"),
        }),
        "{claude_events:?}"
    );
    assert_eq!(
        claude_events.last(),
        Some(&HarnessEvent::Ended { exit_code: 0 })
    );
    assert_eq!(
        acp_events,
        [HarnessEvent::SessionReady {
            session_id: String::from("mock-session"),
            model: String::from("mock/model-1"),
        }]
    );
    assert_eq!(acp.snapshot().state, HarnessState::Ready);
    assert!(
        acp.owns(2),
        "the agent's process is untouched by Claude's exit"
    );

    // A driver handed a foreign event ignores it.
    let foreign = ProcessEvent::Exited {
        process: 2,
        code: Some(1),
    };
    assert!(claude.handle(&mut host, foreign).is_empty());
    assert_eq!(acp.snapshot().state, HarnessState::Ready);
}
