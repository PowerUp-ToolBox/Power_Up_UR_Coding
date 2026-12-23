//! One Claude session end to end through the process host (#168, DESIGN
//! v2.34), on every OS, against a fake CLI (never a real `claude`): found
//! on PATH by the core's resolution rules (on Windows as an npm-style
//! `claude.cmd`, run through `cmd.exe`), a prompt in, a streamed reply
//! out, a live model change, and a clean end.

use std::path::{Path, PathBuf};
use std::process::Command;
use std::time::{Duration, Instant};

use powerup_core::harness::claude::launch::launch_arguments;
use powerup_core::harness::{HarnessConfiguration, HarnessEvent, HarnessState};
use powerup_core::platform::claude_driver::ClaudeDriver;
use powerup_core::platform::resolve::SearchEnvironment;
use powerup_core::platform::ProcessHost;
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

/// The fake as `claude` in a fresh folder: a script with a shebang, or on
/// Windows a batch shim beside the Python file, as npm installs one.
fn install_fake(folder: &Path, python: &str) {
    let source = concat!(env!("CARGO_MANIFEST_DIR"), "/tests/support/fake_claude.py");
    let body = std::fs::read_to_string(source).unwrap_or_else(|error| panic!("{error}"));
    if cfg!(windows) {
        std::fs::write(folder.join("fake_claude.py"), body).unwrap_or_else(|e| panic!("{e}"));
        std::fs::write(
            folder.join("claude.cmd"),
            format!("@{python} \"%~dp0fake_claude.py\" %*\r\n"),
        )
        .unwrap_or_else(|e| panic!("{e}"));
    } else {
        let script = folder.join("claude");
        std::fs::write(&script, format!("#!/usr/bin/env {python}\n{body}"))
            .unwrap_or_else(|e| panic!("{e}"));
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            std::fs::set_permissions(&script, std::fs::Permissions::from_mode(0o755))
                .unwrap_or_else(|e| panic!("{e}"));
        }
    }
}

fn until(
    driver: &mut ClaudeDriver,
    host: &mut StdProcesses,
    seen: &mut Vec<HarnessEvent>,
    done: impl Fn(&[HarnessEvent]) -> bool,
) {
    let deadline = Instant::now() + Duration::from_secs(20);
    while !done(seen) {
        assert!(
            Instant::now() < deadline,
            "timed out; events so far: {seen:?}"
        );
        seen.extend(driver.poll(host));
        std::thread::sleep(Duration::from_millis(10));
    }
}

#[test]
fn a_session_turn_runs_through_the_process_host() {
    let Some(python) = python() else {
        assert!(std::env::var_os("CI").is_none(), "CI has Python");
        eprintln!("skipped: no Python for the fake CLI");
        return;
    };
    let nanos = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0, |since| since.as_nanos());
    let sandbox = Sandbox(
        std::env::temp_dir().join(format!("powerup-claude-{}-{nanos}", std::process::id())),
    );
    let folder = sandbox.0.join("bin with space");
    std::fs::create_dir_all(&folder).unwrap_or_else(|error| panic!("{error}"));
    install_fake(&folder, python);

    // Only the sandbox on PATH, so a real claude is never found.
    let environment = SearchEnvironment {
        path: vec![folder.clone()],
        pathext: None,
        home: None,
        appdata: None,
    };
    let mut host = StdProcesses::with_environment(environment, cfg!(windows));
    let found = host
        .resolve("claude")
        .unwrap_or_else(|| panic!("the fake is on PATH"));
    if cfg!(windows) {
        assert!(found.ends_with("claude.cmd"), "{found:?}");
    }

    let configuration = HarnessConfiguration {
        project_dir: sandbox.0.to_string_lossy().into_owned(),
        model: String::from("default"),
        permission_mode: String::from("default"),
        effort: String::from("default"),
        resume_session_id: None,
        binary_path_override: None,
        agent_command: None,
    };
    let mut driver = ClaudeDriver::new(String::from("test"));
    let mut seen = driver.start(&mut host, &configuration);
    seen.extend(driver.send(&mut host, "héllo 你好 😀"));
    until(&mut driver, &mut host, &mut seen, |events| {
        events
            .iter()
            .any(|event| matches!(event, HarnessEvent::TurnCompleted { .. }))
    });
    assert!(
        seen.contains(&HarnessEvent::Reply(String::from("Echo: héllo 你好 😀"))),
        "{seen:?}"
    );
    assert!(
        seen.iter()
            .any(|event| matches!(event, HarnessEvent::ReplyDelta(_))),
        "streamed"
    );
    assert_eq!(
        driver.snapshot().model_name.as_deref(),
        Some("claude-fake-1")
    );

    // The flags arrived as the core made them, even through cmd.exe.
    let argv = std::fs::read_to_string(folder.join("argv.json")).unwrap_or_default();
    let argv: Vec<String> = serde_json::from_str(&argv).unwrap_or_default();
    assert_eq!(
        argv,
        launch_arguments("default", "default", "default", None)
    );

    // A live model change shows at the next turn.
    seen.clear();
    seen.extend(driver.set_model(&mut host, "opus"));
    seen.extend(driver.send(&mut host, "again"));
    until(&mut driver, &mut host, &mut seen, |events| {
        events
            .iter()
            .any(|event| matches!(event, HarnessEvent::TurnCompleted { .. }))
    });
    assert_eq!(
        driver.snapshot().model_name.as_deref(),
        Some("opus"),
        "{seen:?}"
    );

    seen.clear();
    seen.extend(driver.stop(&mut host));
    until(&mut driver, &mut host, &mut seen, |events| {
        events
            .iter()
            .any(|event| matches!(event, HarnessEvent::Ended { .. }))
    });
    assert_eq!(driver.snapshot().state, HarnessState::Stopped);
}
