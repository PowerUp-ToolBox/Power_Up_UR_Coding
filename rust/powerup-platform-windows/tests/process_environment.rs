//! `ProcessSpec.remove_environment` through the real process host (DESIGN
//! v2.67 A), on every OS: a variable this test sets on its own process is
//! gone in the child, on Windows even when the spec names it in another
//! casing, and the ACP agent's environment drops a Claude-nesting marker
//! (HK-127). A binary of its own with one test, so setting variables on
//! this process races with nothing else.
//!
//! It needs Python 3 (`python3`, else `python`) to print what the child
//! sees; without one it is skipped with a note, except on CI.

use std::path::PathBuf;
use std::process::Command;
use std::time::{Duration, Instant};

use powerup_core::platform::resolve::SearchEnvironment;
use powerup_core::platform::{ProcessEvent, ProcessHost, ProcessSpec};
use powerup_platform_windows::processes::current_agent_environment;
use powerup_platform_windows::StdProcesses;

fn python() -> Option<&'static str> {
    ["python3", "python"].into_iter().find(|name| {
        Command::new(name)
            .arg("--version")
            .output()
            .is_ok_and(|output| output.status.success())
    })
}

/// What the child printed before it exited.
fn output_of(host: &mut StdProcesses, spec: &ProcessSpec) -> String {
    let process = host.spawn(spec).unwrap_or_else(|error| panic!("{error}"));
    let deadline = Instant::now() + Duration::from_secs(20);
    let mut printed = Vec::new();
    loop {
        assert!(Instant::now() < deadline, "timed out");
        for event in host.poll() {
            match event {
                ProcessEvent::Stdout {
                    process: from,
                    bytes,
                } if from == process => printed.extend(bytes),
                ProcessEvent::Exited { process: from, .. } if from == process => {
                    return String::from_utf8_lossy(&printed).trim().to_owned();
                }
                _ => {}
            }
        }
        std::thread::sleep(Duration::from_millis(10));
    }
}

#[test]
fn removed_names_never_reach_the_child() {
    let Some(python) = python() else {
        assert!(std::env::var_os("CI").is_none(), "CI has Python");
        eprintln!("skipped: no Python to print the child's environment");
        return;
    };
    std::env::set_var("POWERUP_REMOVE_TEST", "1");
    std::env::set_var("POWERUP_KEEP_TEST", "1");
    // On Windows a marker in another casing is the same variable, and is
    // scrubbed too; elsewhere only the exact casing is a marker.
    let marker = if cfg!(windows) {
        "Claude_Code_PowerUp_Test"
    } else {
        "CLAUDE_CODE_POWERUP_TEST"
    };
    std::env::set_var(marker, "1");

    let script = concat!(
        "import os; ",
        "print(','.join(n for n in ('POWERUP_REMOVE_TEST', 'POWERUP_KEEP_TEST', ",
        "'CLAUDE_CODE_POWERUP_TEST', 'POWERUP_ADDED_TEST') if n in os.environ or ",
        "n.lower() in (k.lower() for k in os.environ)))"
    );
    let removed = if cfg!(windows) {
        "powerup_remove_test"
    } else {
        "POWERUP_REMOVE_TEST"
    };
    let mut host = StdProcesses::with_environment(SearchEnvironment::default(), cfg!(windows));
    let spec = ProcessSpec {
        program: PathBuf::from(python),
        arguments: vec![String::from("-c"), String::from(script)],
        working_directory: None,
        remove_environment: vec![String::from(removed)],
        environment: vec![(String::from("POWERUP_ADDED_TEST"), String::from("1"))],
        through_shell: false,
    };
    assert_eq!(
        output_of(&mut host, &spec),
        "POWERUP_KEEP_TEST,CLAUDE_CODE_POWERUP_TEST,POWERUP_ADDED_TEST",
        "only the removed name is gone"
    );

    // The ACP agent's environment, read from this process: the marker is
    // among the names it removes.
    let agent = current_agent_environment();
    let scrubbed = agent.removed();
    assert!(scrubbed.iter().any(|name| name == marker), "{scrubbed:?}");
    let spec = ProcessSpec {
        remove_environment: scrubbed,
        environment: Vec::new(),
        ..spec
    };
    assert_eq!(
        output_of(&mut host, &spec),
        "POWERUP_REMOVE_TEST,POWERUP_KEEP_TEST",
        "the marker is scrubbed"
    );
}
