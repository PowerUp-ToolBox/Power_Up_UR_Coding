//! One ACP session end to end through the process host (#277, DESIGN
//! v2.67), on every OS, against the scripted mock agent
//! `Tests/Fixtures/harness/acp-mock-agent.py` run in place (never a real
//! agent, never npx): the handshake, a prompt with its tool call and
//! permission request, an Allow from the person, a live model change and a
//! clean stop. The command is handed over as a list, so the repository's
//! own path, which may hold spaces, is never split (HK-130).
//!
//! It needs Python 3 (`python3`, else `python`); without one it is skipped
//! with a note, except on CI, where it fails.

use std::path::PathBuf;
use std::process::Command;
use std::time::{Duration, Instant};

use powerup_core::harness::{HarnessConfiguration, HarnessEvent, HarnessState};
use powerup_core::platform::acp_driver::{AcpDriver, AgentEnvironment};
use powerup_core::platform::resolve::SearchEnvironment;
use powerup_platform_windows::processes::current_agent_environment;
use powerup_platform_windows::StdProcesses;

struct Sandbox(PathBuf);

impl Drop for Sandbox {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

fn python() -> Option<&'static str> {
    ["python3", "python"].into_iter().find(|name| {
        Command::new(name)
            .arg("--version")
            .output()
            .is_ok_and(|output| output.status.success())
    })
}

fn until(
    driver: &mut AcpDriver,
    host: &mut StdProcesses,
    seen: &mut Vec<HarnessEvent>,
    done: impl Fn(&AcpDriver, &[HarnessEvent]) -> bool,
) {
    let deadline = Instant::now() + Duration::from_secs(20);
    while !done(driver, seen) {
        assert!(
            Instant::now() < deadline,
            "timed out; events so far: {seen:?}"
        );
        seen.extend(driver.poll(host));
        std::thread::sleep(Duration::from_millis(10));
    }
}

#[test]
fn an_acp_session_runs_through_the_process_host() {
    let Some(python) = python() else {
        assert!(std::env::var_os("CI").is_none(), "CI has Python");
        eprintln!("skipped: no Python for the mock agent");
        return;
    };
    let nanos = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0, |since| since.as_nanos());
    let sandbox =
        Sandbox(std::env::temp_dir().join(format!("powerup-acp-{}-{nanos}", std::process::id())));
    let project = sandbox.0.join("project with space");
    std::fs::create_dir_all(&project).unwrap_or_else(|error| panic!("{error}"));
    let record = sandbox.0.join("record.jsonl");
    let mock = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("../../Tests/Fixtures/harness/acp-mock-agent.py");
    assert!(mock.is_file(), "{mock:?}");

    // Nothing is resolved here: the host has an empty search path.
    let mut host = StdProcesses::with_environment(SearchEnvironment::default(), cfg!(windows));
    // The app's own environment rules, so the agent finds Python on PATH.
    let environment: AgentEnvironment = current_agent_environment();
    let configuration = HarnessConfiguration {
        project_dir: project.to_string_lossy().into_owned(),
        model: String::from("default"),
        permission_mode: String::from("default"),
        effort: String::from("default"),
        resume_session_id: None,
        binary_path_override: None,
        agent_command: Some(vec![
            python.to_owned(),
            mock.to_string_lossy().into_owned(),
            String::from("--record"),
            record.to_string_lossy().into_owned(),
        ]),
    };
    let mut driver = AcpDriver::new();
    let mut seen = driver.start(&mut host, &configuration, &environment);
    assert!(driver.is_running(), "{seen:?}");
    until(&mut driver, &mut host, &mut seen, |driver, _| {
        driver.snapshot().state == HarnessState::Ready
    });
    assert!(seen.contains(&HarnessEvent::SessionReady {
        session_id: String::from("mock-session"),
        model: String::from("mock/model-1"),
    }));

    // A prompt: a chunk, a tool, then the agent asks.
    seen.clear();
    seen.extend(driver.send(&mut host, "edit a.swift"));
    until(&mut driver, &mut host, &mut seen, |_, events| {
        events
            .iter()
            .any(|event| matches!(event, HarnessEvent::PermissionRequest { .. }))
    });
    assert!(seen.contains(&HarnessEvent::ReplyDelta(String::from("Working. "))));
    assert!(
        seen.iter().any(
            |event| matches!(event, HarnessEvent::ToolUse { name, .. } if name == "Edit File")
        ),
        "{seen:?}"
    );
    let Some(HarnessEvent::PermissionRequest { id, name, .. }) = seen
        .iter()
        .find(|event| matches!(event, HarnessEvent::PermissionRequest { .. }))
        .cloned()
    else {
        panic!("{seen:?}")
    };
    assert_eq!(name, "Edit a.swift");

    // Allow: the agent hears allow-once and finishes the turn.
    seen.clear();
    seen.extend(driver.respond_to_permission(&mut host, &id, true));
    until(&mut driver, &mut host, &mut seen, |_, events| {
        events
            .iter()
            .any(|event| matches!(event, HarnessEvent::TurnCompleted { .. }))
    });
    assert!(
        seen.iter().any(
            |event| matches!(event, HarnessEvent::Reply(text) if text.contains("choice=allow-once"))
        ),
        "{seen:?}"
    );
    assert_eq!(driver.snapshot().total_tokens, 150);
    let exchange = std::fs::read_to_string(&record).unwrap_or_default();
    assert!(
        exchange
            .lines()
            .any(|line| line.contains("received") && line.contains("allow-once")),
        "{exchange}"
    );

    // A live model change is confirmed.
    seen.clear();
    seen.extend(driver.set_model(&mut host, "mock/model-2"));
    until(&mut driver, &mut host, &mut seen, |_, events| {
        events
            .iter()
            .any(|event| matches!(event, HarnessEvent::ControlResult { .. }))
    });
    assert!(
        seen.iter().any(|event| matches!(
            event,
            HarnessEvent::ControlResult { action, ok: true, .. } if action == "set_model"
        )),
        "{seen:?}"
    );
    assert_eq!(
        driver.snapshot().model_name.as_deref(),
        Some("mock/model-2")
    );

    // Stop: stdin closes, the mock leaves on its own, and no Ended.
    seen.clear();
    seen.extend(driver.stop(&mut host));
    until(&mut driver, &mut host, &mut seen, |driver, _| {
        !driver.owns(1)
    });
    assert!(
        !seen
            .iter()
            .any(|event| matches!(event, HarnessEvent::Ended { .. })),
        "a stop's exit is expected: {seen:?}"
    );
    assert_eq!(driver.snapshot().state, HarnessState::Stopped);
}
