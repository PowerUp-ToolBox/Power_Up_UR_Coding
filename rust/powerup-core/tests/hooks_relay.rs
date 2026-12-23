//! The Windows hook registration (DESIGN v2.33): the relay command, its
//! configuration file, and the same conservative merge macOS uses.

use powerup_core::hooks::{
    is_registered, parse_relay_config, register_edit, registration_state, relay_command,
    relay_config_body, unregister_edit, InstallState, Registration, SettingsEdit, HOOK_EVENTS,
};
use serde_json::Value;

const PROGRAM: &str = r"C:\Users\Ana María\AppData\Local\PowerUp\powerup.exe";

fn written(edit: SettingsEdit) -> String {
    match edit {
        SettingsEdit::Write { json } => json,
        other => panic!("expected a write, got {other:?}"),
    }
}

#[test]
fn the_command_is_quoted_with_forward_slashes() {
    assert_eq!(
        relay_command(PROGRAM).as_deref(),
        Some(r#""C:/Users/Ana María/AppData/Local/PowerUp/powerup.exe" hook-relay"#)
    );
}

#[test]
fn a_path_a_shell_would_expand_is_refused() {
    for path in [
        r"C:\%USERNAME%\powerup.exe",
        r"C:\$HOME\powerup.exe",
        r"C:\a`b\powerup.exe",
        r"C:\wow!\powerup.exe",
        "C:\\a\nb\\powerup.exe",
        "  ",
    ] {
        assert_eq!(relay_command(path), None, "{path:?}");
        assert_eq!(Registration::relay(path), None, "{path:?}");
    }
}

#[test]
fn the_config_round_trips_and_rejects_what_cannot_post() {
    let body = relay_config_body(48738, "tok\"en\\");
    assert!(
        body.ends_with('\n') && !body.trim_end().contains('\n'),
        "one line"
    );
    assert_eq!(
        parse_relay_config(body.as_bytes()),
        Some((48738, "tok\"en\\".to_owned()))
    );
    assert_eq!(
        parse_relay_config(relay_config_body(0, "t").as_bytes()),
        Some((1, "t".to_owned())),
        "clamped"
    );
    assert_eq!(
        parse_relay_config(relay_config_body(99_999, "t").as_bytes()),
        Some((65535, "t".to_owned()))
    );
    assert_eq!(
        parse_relay_config(br#"{"port":48738,"token":""}"#),
        None,
        "an empty token"
    );
    assert_eq!(parse_relay_config(br#"{"port":0,"token":"t"}"#), None);
    assert_eq!(parse_relay_config(b"not json"), None);
}

#[test]
fn installing_adds_the_relay_to_every_event_and_keeps_foreign_hooks() {
    let registration = Registration::relay(PROGRAM).unwrap_or_else(|| panic!("quotable"));
    let settings = br#"{"model":"opus","hooks":{"Stop":[{"hooks":[{"type":"command","command":"other.exe"}]}]}}"#;
    let json =
        written(register_edit(Some(settings), &registration).unwrap_or_else(|e| panic!("{e:?}")));
    let value: Value = serde_json::from_str(&json).unwrap_or_else(|e| panic!("{e}"));
    assert_eq!(value["model"], "opus");
    for event in HOOK_EVENTS {
        let commands: Vec<&str> = value["hooks"][event]
            .as_array()
            .unwrap_or_else(|| panic!("{event}"))
            .iter()
            .flat_map(|group| group["hooks"].as_array().into_iter().flatten())
            .filter_map(|hook| hook["command"].as_str())
            .collect();
        assert!(
            commands.contains(&registration.command.as_str()),
            "{event}: {commands:?}"
        );
    }
    assert!(json.contains("other.exe"), "a foreign hook stays");
    assert!(is_registered(Some(json.as_bytes()), &registration));
    assert!(
        matches!(
            register_edit(Some(json.as_bytes()), &registration),
            Ok(SettingsEdit::Unchanged)
        ),
        "idempotent"
    );

    let config = relay_config_body(48738, "secret");
    assert_eq!(
        registration_state(
            Some(json.as_bytes()),
            &registration,
            Some(config.as_bytes()),
            &config
        ),
        InstallState::Installed
    );
    let stale = relay_config_body(48739, "secret");
    assert_eq!(
        registration_state(
            Some(json.as_bytes()),
            &registration,
            Some(stale.as_bytes()),
            &config
        ),
        InstallState::OutOfDate,
        "a config for another port"
    );
    assert_eq!(
        registration_state(Some(json.as_bytes()), &registration, None, &config),
        InstallState::OutOfDate,
        "no config"
    );

    let removed = written(
        unregister_edit(Some(json.as_bytes()), &registration).unwrap_or_else(|e| panic!("{e:?}")),
    );
    assert!(!removed.contains("hook-relay"));
    assert!(removed.contains("other.exe"));
    assert_eq!(
        registration_state(
            Some(removed.as_bytes()),
            &registration,
            Some(config.as_bytes()),
            &config
        ),
        InstallState::NotInstalled
    );
}
