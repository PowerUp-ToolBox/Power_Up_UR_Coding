//! The Claude adapter on a process host (DESIGN v2.34), against the mocks.

use std::collections::BTreeMap;
use std::path::PathBuf;

use powerup_core::harness::{HarnessConfiguration, HarnessEvent, HarnessState};
use powerup_core::platform::claude_driver::ClaudeDriver;
use powerup_core::platform::mock::{Call, MockProcesses};
use powerup_core::platform::ProcessEvent;

fn configuration() -> HarnessConfiguration {
    HarnessConfiguration {
        project_dir: String::from("/work"),
        model: String::from("default"),
        permission_mode: String::from("default"),
        effort: String::from("default"),
        resume_session_id: None,
        binary_path_override: None,
        agent_command: None,
    }
}

#[test]
fn a_missing_cli_is_the_core_s_friendly_error() {
    let mut host = MockProcesses::default();
    let mut driver = ClaudeDriver::new(String::from("t"));
    let events = driver.start(&mut host, &configuration());
    assert_eq!(
        events,
        [HarnessEvent::RuntimeError(String::from(
            "claude CLI not found — set the path in Settings"
        ))]
    );
    assert_eq!(driver.snapshot().state, HarnessState::Stopped);
    assert!(host.calls.is_empty(), "nothing spawned");
}

#[test]
fn a_turn_streams_and_a_queued_prompt_is_written_once_spawned() {
    let mut host = MockProcesses {
        programs: BTreeMap::from([(String::from("claude"), PathBuf::from(r"C:\npm\claude.cmd"))]),
        ..Default::default()
    };
    let mut driver = ClaudeDriver::new(String::from("t"));
    driver.start(&mut host, &configuration());
    let Some(Call::Spawn(spec)) = host.calls.first() else {
        panic!("no spawn: {:?}", host.calls)
    };
    assert!(spec.through_shell, "npm's shim is a batch file");
    assert_eq!(spec.working_directory, Some(PathBuf::from("/work")));
    assert!(spec
        .arguments
        .windows(2)
        .any(|pair| pair == ["--output-format", "stream-json"]));

    driver.send(&mut host, "hello");
    assert!(
        host.calls.iter().any(|call| matches!(call, Call::Write { process: 1, bytes } if String::from_utf8_lossy(bytes).contains("\"hello\""))),
        "{:?}",
        host.calls
    );

    // The reply arrives split across reads, mid-line.
    let script = concat!(
        "{\"type\":\"system\",\"subtype\":\"init\",\"session_id\":\"s1\",\"model\":\"claude-x\"}\n",
        "{\"type\":\"stream_event\",\"event\":{\"type\":\"content_block_delta\",\"index\":0,\"delta\":{\"type\":\"text_delta\",\"text\":\"Hi\"}}}\n",
        "{\"type\":\"assistant\",\"message\":{\"content\":[{\"type\":\"text\",\"text\":\"Hi there.\"}]}}\n",
        "{\"type\":\"result\",\"subtype\":\"success\",\"is_error\":false,\"result\":\"Hi there.\",\"total_cost_usd\":0.25}"
    );
    let (first, second) = script.split_at(70);
    host.events.push_back(ProcessEvent::Stdout {
        process: 1,
        bytes: first.as_bytes().to_vec(),
    });
    host.events.push_back(ProcessEvent::Stdout {
        process: 1,
        bytes: second.as_bytes().to_vec(),
    });
    host.events.push_back(ProcessEvent::Stderr {
        process: 1,
        bytes: b"bye\n".to_vec(),
    });
    host.events.push_back(ProcessEvent::Exited {
        process: 1,
        code: Some(0),
    });
    let events = driver.poll(&mut host);

    assert!(events.contains(&HarnessEvent::SessionReady {
        session_id: String::from("s1"),
        model: String::from("claude-x")
    }));
    assert!(events.contains(&HarnessEvent::ReplyDelta(String::from("Hi"))));
    assert!(events.contains(&HarnessEvent::Reply(String::from("Hi there."))));
    assert!(
        events.iter().any(|event| matches!(
            event,
            HarnessEvent::TurnCompleted {
                is_error: false,
                ..
            }
        )),
        "the last line, without a newline, is flushed at exit: {events:?}"
    );
    assert_eq!(events.last(), Some(&HarnessEvent::Ended { exit_code: 0 }));
    assert_eq!(driver.snapshot().state, HarnessState::Stopped);
}

#[test]
fn a_write_to_a_gone_child_is_reported_not_fatal() {
    let mut host = MockProcesses {
        programs: BTreeMap::from([(String::from("claude"), PathBuf::from("/bin/claude"))]),
        exited: vec![1],
        ..Default::default()
    };
    let mut driver = ClaudeDriver::new(String::from("t"));
    driver.start(&mut host, &configuration());
    let events = driver.send(&mut host, "hello");
    assert!(
        events.iter().any(
            |event| matches!(event, HarnessEvent::RuntimeError(message) if !message.is_empty())
        ),
        "{events:?}"
    );
}

#[test]
fn an_unclean_exit_explains_itself_with_stderr() {
    let mut host = MockProcesses {
        programs: BTreeMap::from([(String::from("claude"), PathBuf::from("/bin/claude"))]),
        ..Default::default()
    };
    let mut driver = ClaudeDriver::new(String::from("t"));
    driver.start(&mut host, &configuration());
    host.events.push_back(ProcessEvent::Stderr {
        process: 1,
        bytes: b"  Error: not logged in  \n".to_vec(),
    });
    host.events.push_back(ProcessEvent::Exited {
        process: 1,
        code: Some(1),
    });
    let events = driver.poll(&mut host);
    assert_eq!(
        events.first(),
        Some(&HarnessEvent::RuntimeError(String::from(
            "Error: not logged in"
        )))
    );
    assert_eq!(events.last(), Some(&HarnessEvent::Ended { exit_code: 1 }));
}
