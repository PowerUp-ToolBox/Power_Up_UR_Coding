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
        command_record: sandbox.0.join("PowerUp").join("hook-command.txt"),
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
        command_record: sandbox.0.join("hook-command.txt"),
    };
    let error = host
        .install(4242, "secret")
        .err()
        .map(|error| error.to_string())
        .unwrap_or_default();
    assert!(error.contains("Move PowerUp"), "{error}");
    assert!(!host.settings.exists(), "nothing written");
}

/// A host whose every path is under the sandbox, running `program`.
fn sandboxed(sandbox: &Sandbox, program: &str) -> WindowsHookHost {
    let host = WindowsHookHost {
        settings: sandbox.0.join(".claude").join("settings.json"),
        relay_config: sandbox.0.join("PowerUp").join("hook-relay.json"),
        program: sandbox.0.join(program).join("powerup.exe"),
        command_record: sandbox.0.join("PowerUp").join("hook-command.txt"),
    };
    assert_ne!(host.settings, real_settings_path(), "never the real file");
    host
}

const FOREIGN: &[u8] =
    br#"{"hooks":{"Stop":[{"hooks":[{"type":"command","command":"other.exe"}]}]}}"#;

fn write_settings(host: &WindowsHookHost, bytes: &[u8]) {
    if let Some(folder) = host.settings.parent() {
        std::fs::create_dir_all(folder).unwrap_or_else(|e| panic!("{e}"));
    }
    std::fs::write(&host.settings, bytes).unwrap_or_else(|e| panic!("{e}"));
}

fn backups(host: &WindowsHookHost) -> usize {
    let folder = host
        .settings
        .parent()
        .map(PathBuf::from)
        .unwrap_or_default();
    std::fs::read_dir(folder)
        .map(|entries| {
            entries
                .flatten()
                .filter(|entry| {
                    entry
                        .file_name()
                        .to_string_lossy()
                        .contains(".powerup-backup-")
                })
                .count()
        })
        .unwrap_or(0)
}

/// Every hook command registered for `event`.
fn commands(host: &WindowsHookHost, event: &str) -> Vec<String> {
    let text = std::fs::read_to_string(&host.settings).unwrap_or_default();
    let value: serde_json::Value = serde_json::from_str(&text).unwrap_or_default();
    value["hooks"][event]
        .as_array()
        .into_iter()
        .flatten()
        .flat_map(|group| group["hooks"].as_array().into_iter().flatten())
        .filter_map(|hook| hook["command"].as_str().map(str::to_owned))
        .collect()
}

fn command_of(host: &WindowsHookHost) -> String {
    host.registration()
        .map(|registration| registration.command)
        .unwrap_or_else(|error| panic!("{error}"))
}

#[test]
fn refreshing_the_port_rewrites_only_the_relay_config() {
    let sandbox = Sandbox::new("refresh");
    let mut host = sandboxed(&sandbox, "Power Up");
    write_settings(&host, FOREIGN);
    // Not registered yet: nothing is written at all.
    assert_eq!(host.refresh_config(4242, "secret"), Ok(false));
    assert!(!host.relay_config.exists());

    host.install(4242, "secret")
        .unwrap_or_else(|error| panic!("{error}"));
    let settings = std::fs::read(&host.settings).unwrap_or_default();
    let taken = backups(&host);
    assert_eq!(host.refresh_config(4242, "secret"), Ok(false), "in step");
    assert_eq!(host.refresh_config(5151, "secret"), Ok(true));
    assert_eq!(
        std::fs::read_to_string(&host.relay_config).ok(),
        Some(relay_config_body(5151, "secret"))
    );
    assert_eq!(
        std::fs::read(&host.settings).unwrap_or_default(),
        settings,
        "settings.json is byte for byte the same"
    );
    assert_eq!(backups(&host), taken, "no backup for a refresh");
    assert_eq!(host.state(5151, "secret"), Ok(InstallState::Installed));
}

#[test]
fn a_moved_program_is_out_of_date_and_install_replaces_its_entry() {
    let sandbox = Sandbox::new("moved");
    let mut before = sandboxed(&sandbox, "Downloads");
    write_settings(&before, FOREIGN);
    before
        .install(4242, "secret")
        .unwrap_or_else(|error| panic!("{error}"));
    let old = command_of(&before);

    let mut after = sandboxed(&sandbox, "Apps");
    let new = command_of(&after);
    assert_ne!(old, new);
    assert_eq!(after.state(4242, "secret"), Ok(InstallState::OutOfDate));
    let taken = backups(&after);
    after
        .install(4242, "secret")
        .unwrap_or_else(|error| panic!("{error}"));
    for event in HOOK_EVENTS {
        let registered = commands(&after, event);
        assert!(registered.contains(&new), "{event}: {registered:?}");
        assert!(!registered.contains(&old), "{event}: {registered:?}");
    }
    assert!(commands(&after, "Stop").contains(&String::from("other.exe")));
    assert_eq!(backups(&after), taken + 1, "backed up first");
    assert_eq!(after.state(4242, "secret"), Ok(InstallState::Installed));
}

#[test]
fn remove_takes_out_the_recorded_command_too() {
    let sandbox = Sandbox::new("remove-moved");
    let mut before = sandboxed(&sandbox, "Downloads");
    write_settings(&before, FOREIGN);
    before
        .install(4242, "secret")
        .unwrap_or_else(|error| panic!("{error}"));
    let old = command_of(&before);
    // A second copy elsewhere registers itself beside the first, by hand.
    let mut after = sandboxed(&sandbox, "Apps");
    let new = command_of(&after);
    let text = std::fs::read_to_string(&after.settings).unwrap_or_default();
    let mut merged: serde_json::Value = serde_json::from_str(&text).unwrap_or_default();
    if let Some(stop) = merged["hooks"]["Stop"].as_array_mut() {
        stop.push(serde_json::json!({"hooks":[{"type":"command","command":new}]}));
    }
    write_settings(&after, merged.to_string().as_bytes());
    assert!(commands(&after, "Stop").contains(&old));
    assert!(commands(&after, "Stop").contains(&new));

    after.uninstall().unwrap_or_else(|error| panic!("{error}"));
    for event in HOOK_EVENTS {
        let left = commands(&after, event);
        assert!(
            !left.contains(&old) && !left.contains(&new),
            "{event}: {left:?}"
        );
    }
    assert_eq!(commands(&after, "Stop"), ["other.exe"]);
    assert!(!after.relay_config.exists());
    assert!(!after.command_record.exists());
}

#[cfg(unix)]
#[test]
fn the_relay_config_and_record_are_private_and_settings_keep_their_mode() {
    use std::os::unix::fs::PermissionsExt;
    let sandbox = Sandbox::new("modes");
    let mut host = sandboxed(&sandbox, "Power Up");
    write_settings(&host, FOREIGN);
    std::fs::set_permissions(&host.settings, std::fs::Permissions::from_mode(0o640))
        .unwrap_or_else(|e| panic!("{e}"));
    host.install(4242, "secret")
        .unwrap_or_else(|error| panic!("{error}"));
    let mode = |path: &PathBuf| {
        std::fs::metadata(path)
            .map(|metadata| metadata.permissions().mode() & 0o777)
            .unwrap_or(0o777)
    };
    assert_eq!(mode(&host.relay_config) & 0o077, 0, "the token is private");
    assert_eq!(mode(&host.command_record) & 0o077, 0);
    assert_eq!(
        mode(&host.settings_record()) & 0o077,
        0,
        "the install list too"
    );
    assert_eq!(mode(&host.settings), 0o640, "the settings keep their mode");
    host.refresh_config(5151, "secret")
        .unwrap_or_else(|error| panic!("{error}"));
    assert_eq!(mode(&host.relay_config) & 0o077, 0, "a refresh too");
}

#[cfg(unix)]
#[test]
fn a_symlinked_settings_file_stays_a_symlink() {
    let sandbox = Sandbox::new("symlink");
    let mut host = sandboxed(&sandbox, "Power Up");
    let dotfiles = sandbox.0.join("dotfiles").join("claude-settings.json");
    std::fs::create_dir_all(dotfiles.parent().unwrap_or(&sandbox.0))
        .unwrap_or_else(|e| panic!("{e}"));
    std::fs::write(&dotfiles, FOREIGN).unwrap_or_else(|e| panic!("{e}"));
    std::fs::create_dir_all(host.settings.parent().unwrap_or(&sandbox.0))
        .unwrap_or_else(|e| panic!("{e}"));
    std::os::unix::fs::symlink(&dotfiles, &host.settings).unwrap_or_else(|e| panic!("{e}"));

    host.install(4242, "secret")
        .unwrap_or_else(|error| panic!("{error}"));
    let link = std::fs::symlink_metadata(&host.settings).unwrap_or_else(|e| panic!("{e}"));
    assert!(link.file_type().is_symlink(), "still a link");
    let target = std::fs::read_to_string(&dotfiles).unwrap_or_default();
    assert!(
        target.contains("hook-relay") && target.contains("other.exe"),
        "{target}"
    );
    let backup = host
        .settings
        .with_file_name("settings.json.powerup-backup-1");
    assert_eq!(std::fs::read(&backup).ok().as_deref(), Some(FOREIGN));
}

#[cfg(not(windows))]
#[test]
fn a_backslash_in_the_program_path_is_refused() {
    let sandbox = Sandbox::new("backslash");
    let mut host = sandboxed(&sandbox, r"odd\name");
    let error = host
        .install(4242, "secret")
        .err()
        .map(|error| error.to_string())
        .unwrap_or_default();
    assert!(error.contains("Move PowerUp"), "{error}");
    assert!(!host.settings.exists(), "nothing written");
    assert!(!host.relay_config.exists());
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

// The Claude Code settings folder (#289, DESIGN v2.71 D): the install
// list and removing PowerUp's hooks from an old folder.

#[test]
fn install_lists_its_settings_file_and_remove_takes_it_off() {
    let sandbox = Sandbox::new("settings-record");
    let mut host = sandboxed(&sandbox, "Power Up");
    assert_eq!(
        host.settings_record(),
        sandbox.0.join("PowerUp").join("hook-settings.txt")
    );
    host.install(4242, "secret")
        .unwrap_or_else(|error| panic!("{error}"));
    assert_eq!(host.recorded_settings(), [host.settings.clone()]);

    // A second folder joins the list; the first stays on it.
    let first = host.settings.clone();
    host.settings = sandbox.0.join("work").join("settings.json");
    host.install(4242, "secret")
        .unwrap_or_else(|error| panic!("{error}"));
    host.install(4242, "secret")
        .unwrap_or_else(|error| panic!("{error}"));
    assert_eq!(
        host.recorded_settings(),
        [first.clone(), host.settings.clone()]
    );
    assert!(host.registers(&first));

    host.uninstall().unwrap_or_else(|error| panic!("{error}"));
    assert_eq!(host.recorded_settings(), std::slice::from_ref(&first));
    host.uninstall_from(&first)
        .unwrap_or_else(|error| panic!("{error}"));
    assert_eq!(host.recorded_settings(), Vec::<PathBuf>::new());
    assert!(!host.settings_record().exists(), "an empty list is no file");
}

#[test]
fn a_dev_record_has_its_own_settings_list() {
    let sandbox = Sandbox::new("dev-record");
    let mut host = sandboxed(&sandbox, "Power Up");
    host.command_record = sandbox.0.join("PowerUp").join("hook-command-dev.txt");
    assert_eq!(
        host.settings_record(),
        sandbox.0.join("PowerUp").join("hook-settings-dev.txt")
    );
    host.command_record = sandbox.0.join("PowerUp").join("record.txt");
    assert_eq!(
        host.settings_record(),
        sandbox.0.join("PowerUp").join("hook-settings.txt"),
        "never the command record itself"
    );
}

#[test]
fn uninstall_from_an_old_file_removes_only_powerups_entries_there() {
    let sandbox = Sandbox::new("uninstall-from");
    let mut host = sandboxed(&sandbox, "Power Up");
    write_settings(&host, FOREIGN);
    host.install(4242, "secret")
        .unwrap_or_else(|error| panic!("{error}"));
    let old = host.settings.clone();
    let taken = backups(&host);

    // The folder moves; Install there, then Remove From Old Folder.
    host.settings = sandbox.0.join("work").join("settings.json");
    host.install(4242, "secret")
        .unwrap_or_else(|error| panic!("{error}"));
    host.uninstall_from(&old)
        .unwrap_or_else(|error| panic!("{error}"));

    assert!(!host.registers(&old));
    let text = std::fs::read_to_string(&old).unwrap_or_default();
    assert!(
        text.contains("other.exe") && !text.contains("hook-relay"),
        "{text}"
    );
    let old_backups = std::fs::read_dir(old.parent().unwrap_or(&sandbox.0))
        .map(|entries| {
            entries
                .flatten()
                .filter(|entry| {
                    entry
                        .file_name()
                        .to_string_lossy()
                        .contains(".powerup-backup-")
                })
                .count()
        })
        .unwrap_or(0);
    assert_eq!(old_backups, taken + 1, "backed up first");
    // The chosen folder, the relay configuration and the record stay.
    assert!(host.registers(&host.settings));
    assert!(host.relay_config.exists());
    assert!(host.command_record.exists());
    assert_eq!(host.recorded_settings(), [host.settings.clone()]);
    assert_eq!(host.state(4242, "secret"), Ok(InstallState::Installed));
}

#[test]
fn an_old_file_that_is_not_json_is_left_alone() {
    let sandbox = Sandbox::new("uninstall-from-bad");
    let mut host = sandboxed(&sandbox, "Power Up");
    write_settings(&host, b"{ not json");
    assert!(!host.registers(&host.settings));
    let old = host.settings.clone();
    host.settings = sandbox.0.join("work").join("settings.json");
    let error = host
        .uninstall_from(&old)
        .err()
        .map(|error| error.to_string())
        .unwrap_or_default();
    assert!(error.contains("was left as it is"), "{error}");
    assert_eq!(
        std::fs::read(&old).ok().as_deref(),
        Some(&b"{ not json"[..])
    );
}

#[cfg(unix)]
#[test]
fn a_symlinked_old_file_stays_a_symlink() {
    let sandbox = Sandbox::new("uninstall-from-link");
    let mut host = sandboxed(&sandbox, "Power Up");
    let dotfiles = sandbox.0.join("dotfiles").join("claude-settings.json");
    std::fs::create_dir_all(dotfiles.parent().unwrap_or(&sandbox.0))
        .unwrap_or_else(|e| panic!("{e}"));
    std::fs::write(&dotfiles, FOREIGN).unwrap_or_else(|e| panic!("{e}"));
    std::fs::create_dir_all(host.settings.parent().unwrap_or(&sandbox.0))
        .unwrap_or_else(|e| panic!("{e}"));
    std::os::unix::fs::symlink(&dotfiles, &host.settings).unwrap_or_else(|e| panic!("{e}"));
    host.install(4242, "secret")
        .unwrap_or_else(|error| panic!("{error}"));
    let old = host.settings.clone();
    host.settings = sandbox.0.join("work").join("settings.json");

    host.uninstall_from(&old)
        .unwrap_or_else(|error| panic!("{error}"));

    let link = std::fs::symlink_metadata(&old).unwrap_or_else(|e| panic!("{e}"));
    assert!(link.file_type().is_symlink(), "still a link");
    let target = std::fs::read_to_string(&dotfiles).unwrap_or_default();
    assert!(
        target.contains("other.exe") && !target.contains("hook-relay"),
        "{target}"
    );
}
