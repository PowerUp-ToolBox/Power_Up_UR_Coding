//! The Controller and Output slots through the runtime (#174, DESIGN
//! v2.40), against the core's mocks: the slot rule (Automatic and pins,
//! ADR 0013), the hold rule, the light and haptics on the slot's controller
//! only, spoken replies, and Settings changes.

use std::collections::BTreeMap;
use std::path::PathBuf;

use powerup_app::ipc::{Setting, UiCommand, UiEvent};
use powerup_app::runtime::{placed_folder, Platform, Runtime};
use powerup_core::config::AppConfig;
use powerup_core::harness::HarnessEvent;
use powerup_core::platform::mock::{
    Call, MockAudioInput, MockControllers, MockProcesses, MockSynthesizer,
};
use powerup_core::platform::{ConnectedDevice, ControllerEvent, Voice};
use serde_json::{json, Value};

type Test = Runtime<MockProcesses, MockAudioInput, MockControllers, MockSynthesizer>;

const FIRST: &str = "dualsense/DualSense";
const SECOND: &str = "dualsense/DualSense#2";

fn pad(id: &str) -> ConnectedDevice {
    ConnectedDevice {
        id: id.to_owned(),
        profile_id: String::from("dualsense"),
        display_name: powerup_app::devices::display_name_for_id(id),
    }
}

fn runtime(name: &str, configure: impl FnOnce(&mut AppConfig)) -> Test {
    let folder =
        std::env::temp_dir().join(format!("powerup-app-devices-{name}-{}", std::process::id()));
    std::fs::create_dir_all(&folder).unwrap_or_else(|e| panic!("{e}"));
    let mut config = AppConfig {
        project_dir: placed_folder(&folder.to_string_lossy()),
        ..AppConfig::default()
    };
    configure(&mut config);
    let platform = Platform {
        processes: MockProcesses {
            programs: BTreeMap::from([(String::from("claude"), PathBuf::from("/fake/claude"))]),
            ..Default::default()
        },
        audio: MockAudioInput {
            samples: vec![0.1; 16_000],
            ..Default::default()
        },
        controllers: MockControllers::default(),
        speech: MockSynthesizer {
            voices: vec![
                Voice {
                    id: String::from("en-voice"),
                    name: String::from("Zira"),
                    language: String::from("en-US"),
                },
                Voice {
                    id: String::from("zh-voice"),
                    name: String::from("Huihui"),
                    language: String::from("zh-CN"),
                },
            ],
            ..Default::default()
        },
    };
    let mut runtime = Runtime::with_platform(platform, config, None);
    runtime.launch();
    runtime
}

fn wire(events: &[UiEvent]) -> Vec<Value> {
    events
        .iter()
        .map(|event| serde_json::to_value(event).unwrap_or_else(|e| panic!("{e}")))
        .collect()
}

fn connect(runtime: &mut Test, id: &str) -> Vec<Value> {
    runtime.controllers.devices.insert(0, pad(id));
    runtime
        .controllers
        .events
        .push_back(ControllerEvent::Connected(pad(id)));
    wire(&runtime.poll())
}

fn disconnect(runtime: &mut Test, id: &str) -> Vec<Value> {
    runtime.controllers.devices.retain(|pad| pad.id != id);
    runtime
        .controllers
        .events
        .push_back(ControllerEvent::Disconnected { id: id.to_owned() });
    wire(&runtime.poll())
}

fn press(runtime: &mut Test, device: &str, control: &str, pressed: bool) -> Vec<Value> {
    runtime
        .controllers
        .events
        .push_back(ControllerEvent::Control {
            device: device.to_owned(),
            control: control.to_owned(),
            pressed,
        });
    wire(&runtime.poll())
}

fn command(runtime: &mut Test, json: Value) -> Vec<Value> {
    let command: UiCommand = serde_json::from_value(json).unwrap_or_else(|e| panic!("{e}"));
    wire(&runtime.command(command))
}

fn chip(runtime: &Test) -> Value {
    serde_json::to_value(runtime.snapshot().status).unwrap_or_else(|e| panic!("{e}"))["controller"]
        .clone()
}

fn lights(runtime: &Test, from: usize) -> Vec<(String, [f64; 3])> {
    runtime.controllers.calls[from..]
        .iter()
        .filter_map(|call| match call {
            Call::Light { device, rgb } => Some((device.clone(), *rgb)),
            _ => None,
        })
        .collect()
}

fn rumbles(runtime: &Test) -> Vec<String> {
    runtime
        .controllers
        .calls
        .iter()
        .filter_map(|call| match call {
            Call::Rumble { device, .. } => Some(device.clone()),
            _ => None,
        })
        .collect()
}

fn spoken(runtime: &Test) -> Vec<(String, Option<String>)> {
    runtime
        .speech
        .calls
        .iter()
        .filter_map(|call| match call {
            Call::Speak { text, voice, .. } => Some((text.clone(), voice.clone())),
            _ => None,
        })
        .collect()
}

#[test]
fn automatic_takes_the_most_recent_controller_and_only_it_lights_up() {
    let mut runtime = runtime("automatic", |_| {});
    assert_eq!(chip(&runtime)["connected"], false);
    connect(&mut runtime, FIRST);
    assert_eq!(chip(&runtime)["name"], "DualSense");
    assert_eq!(
        runtime.snapshot().status.status,
        "idle",
        "a pad in the slot: Ready"
    );

    let before = runtime.controllers.calls.len();
    connect(&mut runtime, SECOND);
    assert_eq!(
        chip(&runtime)["name"],
        "DualSense 2",
        "the newest connection takes the slot"
    );
    let shown = lights(&runtime, before);
    let dark = [0.0, 0.0, 0.0];
    assert!(
        shown.iter().any(|(id, rgb)| id == SECOND && *rgb != dark),
        "{shown:?}"
    );
    assert!(
        shown.iter().any(|(id, rgb)| id == FIRST && *rgb == dark),
        "the other pad goes dark: {shown:?}"
    );

    disconnect(&mut runtime, SECOND);
    assert_eq!(
        chip(&runtime)["name"],
        "DualSense",
        "losing it hands the slot to the next most recent"
    );
}

#[test]
fn a_pin_holds_the_slot_while_away_and_takes_it_back_on_return() {
    let mut runtime = runtime("pin", |config| {
        config.controller_device_id = Some(FIRST.to_owned())
    });
    connect(&mut runtime, FIRST);
    connect(&mut runtime, SECOND);
    assert_eq!(
        chip(&runtime)["name"],
        "DualSense",
        "the pin wins over the newer pad"
    );

    disconnect(&mut runtime, FIRST);
    let away = chip(&runtime);
    assert_eq!(
        away["connected"], false,
        "no fallback to Automatic (HK-016)"
    );
    assert_eq!(
        away["pinnedAwayNote"],
        "DualSense isn't connected — choose Automatic in Settings → Devices to use another controller"
    );
    let rows = runtime.settings(Vec::new()).controllers;
    assert!(
        rows.iter().any(|row| row.id == FIRST && !row.connected),
        "the away pin stays listed (HK-048): {rows:?}"
    );
    let pressed = press(&mut runtime, SECOND, "options", true);
    assert!(
        pressed.iter().all(|event| event["type"] != "entry"),
        "the other pad is inert: {pressed:?}"
    );

    connect(&mut runtime, FIRST);
    assert_eq!(
        chip(&runtime)["name"],
        "DualSense",
        "its return takes the slot back"
    );

    command(
        &mut runtime,
        json!({"type": "updateSettings", "changes": [{"key": "controllerDeviceId", "value": null}]}),
    );
    assert_eq!(runtime.config().controller_device_id, None);
    assert_eq!(
        chip(&runtime)["name"],
        "DualSense",
        "Automatic: the most recent is FIRST again"
    );
}

#[test]
fn holding_the_talk_trigger_records_until_release() {
    let mut runtime = runtime("hold", |_| {});
    connect(&mut runtime, FIRST);
    let began = press(&mut runtime, FIRST, "r2", true);
    assert!(
        began
            .iter()
            .any(|event| event["type"] == "voice" && event["voice"]["mode"] == "send"),
        "{began:?}"
    );
    assert!(runtime
        .audio
        .calls
        .iter()
        .any(|call| matches!(call, Call::CaptureStart { .. })));
    assert_eq!(
        rumbles(&runtime),
        [FIRST],
        "the start cue, on the slot's pad"
    );
    assert_eq!(runtime.snapshot().status.status, "listening");

    press(&mut runtime, FIRST, "l2", false);
    assert!(
        runtime.take_job().is_none(),
        "another control's release does nothing"
    );
    press(&mut runtime, FIRST, "r2", false);
    let job = runtime
        .take_job()
        .unwrap_or_else(|| panic!("the release ends the capture"));
    assert_eq!(job.samples.len(), 16_000);
}

#[test]
fn a_second_hold_press_drops_the_half_sentence() {
    let mut runtime = runtime("cancel", |_| {});
    connect(&mut runtime, FIRST);
    press(&mut runtime, FIRST, "r2", true);
    let cancelled = press(&mut runtime, FIRST, "l2", true);
    assert!(
        cancelled
            .iter()
            .any(|event| event["type"] == "voice" && event["voice"]["mode"].is_null()),
        "{cancelled:?}"
    );
    assert!(
        cancelled.iter().any(|event| event["type"] == "notice"
            && event["text"] == "Recording cancelled — nothing was sent."),
        "the brief notice: {cancelled:?}"
    );
    press(&mut runtime, FIRST, "r2", false);
    press(&mut runtime, FIRST, "l2", false);
    assert!(runtime.take_job().is_none(), "nothing is sent or drafted");
    assert_eq!(
        rumbles(&runtime).len(),
        2,
        "the start cue and the first error buzz"
    );
}

#[test]
fn a_hold_ends_and_keeps_its_words_when_the_pad_leaves() {
    let mut runtime = runtime("leave", |_| {});
    connect(&mut runtime, FIRST);
    press(&mut runtime, FIRST, "r2", true);
    disconnect(&mut runtime, FIRST);
    assert!(
        runtime.take_job().is_some(),
        "ended, not cancelled (HK-031)"
    );
    assert_eq!(runtime.snapshot().status.status, "noController");
}

#[test]
fn mapped_presses_reach_the_session_and_the_voice() {
    let mut runtime = runtime("presses", |_| {});
    connect(&mut runtime, FIRST);
    let toggled = press(&mut runtime, FIRST, "r1", true);
    assert!(!runtime.config().tts_enabled, "R1 toggles spoken replies");
    assert!(
        toggled.iter().any(
            |event| event["type"] == "entry" && event["entry"]["text"] == "Spoken replies off."
        ),
        "{toggled:?}"
    );
    press(&mut runtime, FIRST, "r1", true);
    let draft = press(&mut runtime, FIRST, "l1", true);
    assert!(
        draft.iter().any(|event| event["type"] == "sendDraft"),
        "L1 sends the prompt box: {draft:?}"
    );
    let effort = runtime.config().effort.clone();
    press(&mut runtime, FIRST, "r3", true);
    assert_ne!(
        runtime.config().effort,
        effort,
        "R3 cycles the effort through the session"
    );
}

fn turn(text: &str) -> HarnessEvent {
    HarnessEvent::TurnCompleted {
        result_text: Some(text.to_owned()),
        cost_usd: None,
        is_error: false,
        detail: String::new(),
    }
}

#[test]
fn replies_are_spoken_in_a_voice_for_their_language() {
    let mut runtime = runtime("speak", |_| {});
    runtime.harness_event(turn("**Done.** The tests pass."));
    assert_eq!(
        spoken(&runtime).last(),
        Some(&(
            String::from("Done. The tests pass."),
            Some(String::from("en-voice"))
        )),
        "Markdown stripped, an English voice"
    );
    command(
        &mut runtime,
        json!({"type": "updateSettings", "changes": [{"key": "ttsEnabled", "value": false}]}),
    );
    let before = spoken(&runtime).len();
    runtime.harness_event(turn("测试都通过了。"));
    assert_eq!(
        spoken(&runtime).len(),
        before,
        "spoken replies off: nothing said"
    );
    command(&mut runtime, json!({"type": "testVoice"}));
    assert_eq!(
        spoken(&runtime).len(),
        before + 1,
        "Test Voice speaks whatever the toggle"
    );
}

#[test]
fn settings_ignore_values_outside_their_choices() {
    let mut runtime = runtime("settings", |_| {});
    let changes = vec![
        Setting::Effort(String::from("turbo")),
        Setting::PermissionMode(String::from("plan")),
        Setting::TtsRate(4.0),
        Setting::ModelCycle(vec![String::from(" opus "), String::new()]),
        Setting::AudioInputUid(Some(String::from("  "))),
    ];
    let events = wire(&runtime.command(UiCommand::UpdateSettings { changes }));
    let config = runtime.config();
    assert_eq!(
        config.effort,
        AppConfig::default().effort,
        "an unknown effort is ignored"
    );
    assert_eq!(config.permission_mode, "plan");
    assert_eq!(config.tts_rate, 1.0);
    assert_eq!(config.model_cycle, ["opus"]);
    assert_eq!(
        config.audio_input_uid, None,
        "a blank id is the system default"
    );
    assert!(events
        .iter()
        .any(|event| event["type"] == "settingsChanged"));
    let shown = runtime.settings(Vec::new());
    assert_eq!(shown.values.permission_mode, "plan");
    assert_eq!(shown.voices.len(), 2);
}

#[test]
fn the_buttons_editor_writes_each_profile_mapping_alone() {
    let mut runtime = runtime("mapping", |config| {
        config.device_mappings.remove("xbox");
    });
    connect(&mut runtime, FIRST);
    let profiles = runtime.settings(Vec::new()).profiles;
    let ids: Vec<&str> = profiles.iter().map(|p| p.profile.id.as_str()).collect();
    assert_eq!(ids, ["dualsense", "xbox", "generic-gamepad", "keyboard"]);
    assert!(
        profiles[3].off,
        "the keyboard profile is off until its keys are on"
    );
    let dualsense = &profiles[0];
    assert!(dualsense.in_use, "the slot's controller is a DualSense");
    assert_eq!(
        dualsense.profile.controls.len(),
        18,
        "every DualSense control is listed"
    );
    assert_eq!(dualsense.mapping["cross"].kind, "approve");
    assert_eq!(
        dualsense.mapping["square"].text.as_deref(),
        Some("Continue")
    );

    command(
        &mut runtime,
        json!({"type": "setAction", "profile": "xbox", "control": "a",
               "action": {"kind": "sendPrompt", "text": "Ship it"}}),
    );
    let stored = &runtime.config().device_mappings["xbox"];
    assert_eq!(
        stored.get("a"),
        Some(&powerup_core::action::Action::SendPrompt(String::from(
            "Ship it"
        )))
    );
    assert_eq!(
        stored.get("b"),
        Some(&powerup_core::action::Action::Interrupt),
        "the first edit stores the whole layout, so B keeps its default"
    );

    command(
        &mut runtime,
        json!({"type": "setAction", "profile": "dualsense", "control": "options", "action": {"kind": "cycleEffort"}}),
    );
    let effort = runtime.config().effort.clone();
    press(&mut runtime, FIRST, "options", true);
    assert_ne!(
        runtime.config().effort,
        effort,
        "the new binding is what a press does now"
    );

    command(
        &mut runtime,
        json!({"type": "setAction", "profile": "dualsense", "control": "cross", "action": {"kind": "fromTheFuture"}}),
    );
    assert_eq!(
        runtime.config().device_mappings["dualsense"].get("cross"),
        Some(&powerup_core::action::Action::Approve),
        "an action this build doesn't know changes nothing"
    );

    command(
        &mut runtime,
        json!({"type": "resetMapping", "profile": "dualsense"}),
    );
    assert_eq!(
        runtime.config().device_mappings["dualsense"],
        powerup_core::mapping::default_mapping(),
        "the DualSense gets its shipped layout back"
    );
    command(
        &mut runtime,
        json!({"type": "resetMapping", "profile": "xbox"}),
    );
    assert!(
        !runtime.config().device_mappings.contains_key("xbox"),
        "another profile drops what was stored"
    );
    assert_eq!(
        runtime.settings(Vec::new()).profiles[1].mapping["a"].kind,
        "approve",
        "and shows its built-in layout"
    );
}

#[test]
fn keyboard_keys_work_beside_the_slot_only_when_on() {
    let mut runtime = runtime("keys", |_| {});
    connect(&mut runtime, FIRST);
    assert!(
        runtime.key_event("f13", true).is_empty(),
        "off by default: nothing happens"
    );
    command(
        &mut runtime,
        json!({"type": "updateSettings", "changes": [{"key": "keyboardKeysEnabled", "value": true}]}),
    );
    let began = wire(&runtime.key_event("f13", true));
    assert!(
        began
            .iter()
            .any(|event| event["type"] == "voice" && event["voice"]["mode"] == "send"),
        "F13 holds to talk by default: {began:?}"
    );
    press(&mut runtime, FIRST, "r2", false);
    assert!(
        runtime.take_job().is_none(),
        "a pad release never ends the key's hold"
    );
    disconnect(&mut runtime, FIRST);
    assert!(
        runtime.take_job().is_none(),
        "nor does the pad leaving (macOS isKeySourceHold)"
    );
    runtime.key_event("f13", false);
    assert!(
        runtime.take_job().is_some(),
        "the key's own release ends it"
    );
    assert_eq!(runtime.tray_state(), (false, true));
}

#[test]
fn the_controller_doctor_message_shows_in_settings_until_it_is_fixed() {
    let mut runtime = runtime("doctor", |_| {});
    assert_eq!(runtime.settings(Vec::new()).controller_problem, None);
    let text = String::from("PowerUp isn't allowed to read a connected controller (/dev/input).");
    let changed = runtime.set_controller_problem(Some(text.clone()));
    assert_eq!(wire(&changed), [json!({"type": "settingsChanged"})]);
    assert!(
        runtime
            .set_controller_problem(Some(text.clone()))
            .is_empty(),
        "said once"
    );
    assert_eq!(runtime.settings(Vec::new()).controller_problem, Some(text));
    assert_eq!(
        wire(&runtime.set_controller_problem(None)),
        [json!({"type": "settingsChanged"})]
    );
    assert_eq!(runtime.settings(Vec::new()).controller_problem, None);
}

#[test]
fn linux_settings_show_the_probe_and_keep_the_uinput_consent() {
    let mut runtime = runtime("linux", |_| {});
    assert!(
        runtime.settings(Vec::new()).linux.is_none(),
        "off Linux: nothing"
    );
    assert_eq!(runtime.keys_path(), None, "the plugin's grabs");
    let dir = std::env::temp_dir().join(format!("powerup-linux-{}", std::process::id()));
    let path = dir.join("linux.json");
    let sway = powerup_platform_linux::Session {
        xdg_session_type: Some(String::from("wayland")),
        xdg_current_desktop: Some(String::from("sway")),
        ..Default::default()
    };
    runtime.set_linux(path.clone(), sway);
    let linux =
        serde_json::to_value(runtime.settings(Vec::new()).linux).unwrap_or_else(|e| panic!("{e}"));
    assert_eq!(linux["typing"], "unsupported");
    assert_eq!(linux["keys"], "unavailable");
    assert_eq!(linux["offerUinput"], true);
    assert_eq!(linux["uinputConsented"], false, "off by default");
    assert!(linux["consentText"]
        .as_str()
        .unwrap_or_default()
        .contains("any window"));
    assert_eq!(
        runtime.keys_path(),
        Some(powerup_platform_linux::KeysPath::Unavailable)
    );

    let changed = command(&mut runtime, json!({"type": "setUinput", "on": true}));
    assert!(changed
        .iter()
        .any(|event| event["type"] == "settingsChanged"));
    assert!(
        powerup_platform_linux::LinuxPrefs::load(&path).uinput_consented,
        "saved"
    );
    let linux =
        serde_json::to_value(runtime.settings(Vec::new()).linux).unwrap_or_else(|e| panic!("{e}"));
    assert_eq!(linux["uinputConsented"], true);
    if !powerup_platform_linux::probe::uinput_writable() {
        assert_eq!(
            linux["typing"], "unsupported",
            "consent without access: still no typing"
        );
        assert!(linux["message"]
            .as_str()
            .unwrap_or_default()
            .contains("udev rule"));
    }
    command(&mut runtime, json!({"type": "setUinput", "on": false}));
    assert!(!powerup_platform_linux::LinuxPrefs::load(&path).uinput_consented);
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn plugins_come_from_the_core_inventory_and_write_through() {
    let mut runtime = runtime("plugins", |_| {});
    let plugins = runtime.plugins();
    let keys: Vec<&str> = plugins.iter().map(|plugin| plugin.key.as_str()).collect();
    assert_eq!(
        &keys[..5],
        [
            "profile:dualsense",
            "profile:xbox",
            "profile:generic-gamepad",
            "profile:keyboard",
            "profile:media-keys"
        ]
    );
    assert!(keys.contains(&"harness:claude"));
    let media = plugins
        .iter()
        .find(|plugin| plugin.id == "media-keys")
        .unwrap_or_else(|| panic!("media keys"));
    assert_eq!(media.state, "unavailable");
    assert!(media
        .problem
        .as_deref()
        .unwrap_or_default()
        .contains("media keys"));
    assert_eq!(plugins[0].source, "Built in");

    let changed = command(
        &mut runtime,
        json!({"type": "setPlugin", "key": "profile:xbox", "enabled": false}),
    );
    assert!(changed
        .iter()
        .any(|event| event["type"] == "settingsChanged"));
    let xbox = runtime
        .plugins()
        .into_iter()
        .find(|plugin| plugin.id == "xbox")
        .unwrap_or_else(|| panic!("xbox"));
    assert_eq!(xbox.state, "off");
    command(
        &mut runtime,
        json!({"type": "setPlugin", "key": "profile:xbox", "enabled": true}),
    );
    assert_eq!(runtime.plugins()[1].state, "on");

    let sway = powerup_platform_linux::Session {
        xdg_session_type: Some(String::from("wayland")),
        xdg_current_desktop: Some(String::from("sway")),
        ..Default::default()
    };
    runtime.set_linux(
        std::env::temp_dir().join(format!("powerup-plugins-{}.json", std::process::id())),
        sway,
    );
    let keyboard = runtime
        .plugins()
        .into_iter()
        .find(|plugin| plugin.id == "keyboard")
        .unwrap_or_else(|| panic!("keyboard"));
    assert_eq!(keyboard.state, "unavailable", "Wayland without the portal");
}

#[test]
fn acp_harnesses_are_unavailable_until_this_app_runs_them() {
    let runtime = runtime("plugins-acp", |config| {
        config.disabled_plugins = vec![String::from("harness:acp:opencode")];
    });
    let plugins = runtime.plugins();
    let acp: Vec<_> = plugins
        .iter()
        .filter(|plugin| plugin.kind == "harness" && plugin.id.starts_with("acp:"))
        .collect();
    let keys: Vec<&str> = acp.iter().map(|plugin| plugin.key.as_str()).collect();
    assert_eq!(
        keys,
        [
            "harness:acp:opencode",
            "harness:acp:claudeBridge",
            "harness:acp:codexBridge",
            "harness:acp:custom"
        ]
    );
    for plugin in &acp {
        assert_eq!(plugin.state, "unavailable", "{}", plugin.key);
        assert!(
            plugin
                .problem
                .as_deref()
                .unwrap_or_default()
                .contains("Claude Code only"),
            "{}",
            plugin.key
        );
    }
    let claude = plugins
        .iter()
        .find(|plugin| plugin.key == "harness:claude")
        .unwrap_or_else(|| panic!("claude"));
    assert_eq!(claude.state, "on");
    assert_eq!(claude.problem, None);

    // Unavailable outranks off, and the saved choice is kept for later.
    assert_eq!(acp[0].key, "harness:acp:opencode");
    assert_eq!(acp[0].state, "unavailable");
    assert_eq!(
        runtime.config().disabled_plugins,
        vec![String::from("harness:acp:opencode")]
    );
}
