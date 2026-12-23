//! Windows hooks end to end (#167, DESIGN v2.33), on every OS: the
//! installer against a sandboxed settings file, and a hook event from the
//! relay program through the loopback host into the core's listener.
//!
//! Hermetic: every path is under a fresh temporary folder, the real
//! `~/.claude/settings.json` is never read or written, and the listener
//! uses a free port that is never PowerUp's default.

use std::io::Write;
use std::net::TcpListener;
use std::path::PathBuf;
use std::process::{Command, Stdio};
use std::time::{Duration, Instant};

use powerup_core::config::DEFAULT_LISTENER_PORT;
use powerup_core::hooks::{relay_config_body, InstallState, HOOK_EVENTS};
use powerup_core::platform::drive::{carry_out_listener_effects, listener_step};
use powerup_core::platform::SocketHost;
use powerup_core::protocol::listener::{HookPost, Listener, ListenerEffect};
use powerup_core::session::HookKind;
use powerup_platform_windows::hooks::real_settings_path;
use powerup_platform_windows::{LoopbackSockets, WindowsHookHost};

struct Sandbox(PathBuf);

impl Sandbox {
    fn new(name: &str) -> Sandbox {
        let nanos = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map_or(0, |since| since.as_nanos());
        let folder =
            std::env::temp_dir().join(format!("powerup-{name}-{}-{nanos}", std::process::id()));
        std::fs::create_dir_all(&folder).unwrap_or_else(|error| panic!("{error}"));
        Sandbox(folder)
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

#[test]
fn the_installer_merges_backs_up_and_removes_only_its_own_hooks() {
    let sandbox = Sandbox::new("hooks");
    let settings = sandbox.0.join(".claude").join("settings.json");
    std::fs::create_dir_all(settings.parent().unwrap_or(&sandbox.0))
        .unwrap_or_else(|e| panic!("{e}"));
    let original = br#"{"model":"opus","hooks":{"Stop":[{"hooks":[{"type":"command","command":"other.exe"}]}]}}"#;
    std::fs::write(&settings, original).unwrap_or_else(|e| panic!("{e}"));
    let mut host = WindowsHookHost {
        settings: settings.clone(),
        relay_config: sandbox.0.join("PowerUp").join("hook-relay.json"),
        program: sandbox.0.join("Power Up").join("powerup.exe"),
    };
    assert_ne!(host.settings, real_settings_path(), "never the real file");

    assert_eq!(host.state(4242, "secret"), Ok(InstallState::NotInstalled));
    host.install(4242, "secret")
        .unwrap_or_else(|error| panic!("{error}"));
    assert_eq!(host.state(4242, "secret"), Ok(InstallState::Installed));
    assert_eq!(
        host.state(4243, "secret"),
        Ok(InstallState::OutOfDate),
        "another port"
    );

    let written = std::fs::read_to_string(&settings).unwrap_or_default();
    let value: serde_json::Value =
        serde_json::from_str(&written).unwrap_or_else(|e| panic!("{e}\n{written}"));
    assert_eq!(value["model"], "opus");
    let command = format!(
        "\"{}\" hook-relay",
        host.program.to_string_lossy().replace('\\', "/")
    );
    for event in HOOK_EVENTS {
        let commands: Vec<&str> = value["hooks"][event]
            .as_array()
            .into_iter()
            .flatten()
            .flat_map(|group| group["hooks"].as_array().into_iter().flatten())
            .filter_map(|hook| hook["command"].as_str())
            .collect();
        assert!(
            commands.contains(&command.as_str()),
            "{event}: {commands:?}"
        );
    }
    assert!(written.contains("other.exe"), "a foreign hook stays");
    let backup = settings.with_file_name("settings.json.powerup-backup-1");
    assert_eq!(
        std::fs::read(&backup).ok().as_deref(),
        Some(&original[..]),
        "backed up first"
    );
    assert_eq!(
        std::fs::read_to_string(&host.relay_config).ok(),
        Some(relay_config_body(4242, "secret"))
    );

    host.uninstall().unwrap_or_else(|error| panic!("{error}"));
    let removed = std::fs::read_to_string(&settings).unwrap_or_default();
    assert!(
        !removed.contains("hook-relay") && removed.contains("other.exe"),
        "{removed}"
    );
    assert!(!host.relay_config.exists());
    assert_eq!(host.state(4242, "secret"), Ok(InstallState::NotInstalled));
}

#[test]
fn a_program_path_the_shells_would_mangle_is_refused_kindly() {
    let sandbox = Sandbox::new("mangled");
    let mut host = WindowsHookHost {
        settings: sandbox.0.join("settings.json"),
        relay_config: sandbox.0.join("hook-relay.json"),
        program: sandbox.0.join("100%").join("powerup.exe"),
    };
    let error = host
        .install(4242, "secret")
        .err()
        .map(|error| error.to_string())
        .unwrap_or_default();
    assert!(error.contains("Move PowerUp"), "{error}");
    assert!(!host.settings.exists(), "nothing written");
}

fn run_until_hook(
    listener: &mut Listener,
    sockets: &mut LoopbackSockets,
    within: Duration,
) -> Option<HookPost> {
    let deadline = Instant::now() + within;
    while Instant::now() < deadline {
        for event in sockets.poll() {
            let effects = listener_step(listener, event);
            for effect in carry_out_listener_effects(sockets, effects) {
                if let ListenerEffect::DeliverHook { hook, .. } = effect {
                    return Some(hook);
                }
            }
        }
        std::thread::sleep(Duration::from_millis(5));
    }
    None
}

#[test]
fn a_hook_event_travels_from_the_relay_program_to_the_listener() {
    let sandbox = Sandbox::new("relay");
    let port = free_port();
    let config = sandbox.0.join("hook-relay.json");
    std::fs::write(&config, relay_config_body(i64::from(port), "s3cret"))
        .unwrap_or_else(|e| panic!("{e}"));

    let mut listener = Listener::new();
    let mut sockets = LoopbackSockets::new();
    carry_out_listener_effects(&mut sockets, listener.start(port, "s3cret"));
    for event in sockets.poll() {
        let effects = listener_step(&mut listener, event);
        carry_out_listener_effects(&mut sockets, effects);
    }
    assert!(listener.status().running, "{:?}", listener.status());

    // The hook's half: it must be back at once, whatever happens next.
    let started = Instant::now();
    let mut relay = Command::new(env!("CARGO_BIN_EXE_powerup-dev"))
        .args(["hook-relay", "--config"])
        .arg(&config)
        .stdin(Stdio::piped())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .spawn()
        .unwrap_or_else(|error| panic!("{error}"));
    let payload = r#"{"hook_event_name":"Stop","session_id":"s1","cwd":"C:/work","last_assistant_message":"All done. 完成 😀"}"#;
    if let Some(mut stdin) = relay.stdin.take() {
        stdin
            .write_all(payload.as_bytes())
            .unwrap_or_else(|error| panic!("{error}"));
    }
    let status = relay.wait().unwrap_or_else(|error| panic!("{error}"));
    assert!(status.success());
    assert!(
        started.elapsed() < Duration::from_secs(2),
        "the hook returned in {:?}",
        started.elapsed()
    );

    let hook = run_until_hook(&mut listener, &mut sockets, Duration::from_secs(10))
        .unwrap_or_else(|| panic!("no hook event arrived"));
    assert_eq!(hook.kind, HookKind::Stop);
    assert_eq!(hook.text.as_deref(), Some("All done. 完成 😀"));
    assert_eq!(hook.session_id.as_deref(), Some("s1"));
    carry_out_listener_effects(&mut sockets, listener.stop());
}

#[test]
fn a_wrong_token_is_never_delivered() {
    let port = free_port();
    let mut listener = Listener::new();
    let mut sockets = LoopbackSockets::new();
    carry_out_listener_effects(&mut sockets, listener.start(port, "right"));
    let poster = std::thread::spawn(move || {
        std::thread::sleep(Duration::from_millis(100));
        powerup_platform_windows::hook_relay::post(port, "wrong", br#"{"hook_event_name":"Stop"}"#)
    });
    assert_eq!(
        run_until_hook(&mut listener, &mut sockets, Duration::from_secs(2)),
        None
    );
    let _ = poster.join();
    carry_out_listener_effects(&mut sockets, listener.stop());
}

#[test]
fn a_taken_port_is_reported_as_in_use() {
    let holder = TcpListener::bind(("127.0.0.1", 0)).unwrap_or_else(|e| panic!("{e}"));
    let port = holder
        .local_addr()
        .map(|address| address.port())
        .unwrap_or_default();
    let mut sockets = LoopbackSockets::new();
    sockets.listen(7, port);
    assert_eq!(
        sockets.poll(),
        [powerup_core::platform::SocketEvent::Failed {
            generation: 7,
            error: powerup_core::protocol::listener::BindError::AddressInUse
        }]
    );
}
