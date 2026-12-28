//! The Controller and Output slots through the runtime (#174, DESIGN
//! v2.40), against the core's mocks: the slot rule (Automatic and pins,
//! ADR 0013), the hold rule, the light and haptics on the slot's controller
//! only, spoken replies, and Settings changes; and Settings → Devices'
//! input level meter, Play Test Sound and Open Bluetooth Settings (DESIGN
//! v2.53); the button editor's test mode (DESIGN v2.55); the profiles
//! folder (DESIGN v2.60), always in a temp store root; and profile files'
//! match rules applied when a gamepad connects (DESIGN v2.61); the
//! controller chip's battery and the Last reply card's links (DESIGN
//! v2.64: only taken, never opened); and the Output speaker (DESIGN v2.66:
//! the listing is only taken, and answered by hand).

use std::collections::BTreeMap;
use std::path::PathBuf;
use std::time::Duration;

use powerup_app::devices::NoSpeech;
use powerup_app::ipc::{Setting, UiCommand, UiEvent};
use powerup_app::runtime::{
    placed_folder, Platform, Runtime, METER_LEASE, OUTPUT_LIST_TTL, TEST_MODE_REFUSED,
    TEST_SPEAKER_PHRASE,
};
use powerup_app::store::Store;
use powerup_core::config::AppConfig;
use powerup_core::harness::HarnessEvent;
use powerup_core::platform::mock::{
    Call, MockAudioInput, MockControllers, MockInputMeter, MockProcesses, MockSynthesizer,
};
use powerup_core::platform::{
    AudioDevice, ConnectedDevice, ControllerEvent, SpeechSynthesizer, Voice,
};
use serde_json::{json, Value};

type Test =
    Runtime<MockProcesses, MockAudioInput, MockControllers, MockSynthesizer, MockInputMeter>;

const FIRST: &str = "dualsense/DualSense";
const SECOND: &str = "dualsense/DualSense#2";

fn pad(id: &str) -> ConnectedDevice {
    ConnectedDevice {
        id: id.to_owned(),
        profile_id: String::from("dualsense"),
        display_name: powerup_app::devices::display_name_for_id(id),
        ..Default::default()
    }
}

fn runtime(name: &str, configure: impl FnOnce(&mut AppConfig)) -> Test {
    runtime_with(name, configure, None)
}

fn runtime_with(name: &str, configure: impl FnOnce(&mut AppConfig), store: Option<Store>) -> Test {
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
        meter: MockInputMeter::default(),
    };
    let mut runtime = Runtime::with_platform(platform, config, store);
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
        Setting::RemoteTargetKind(String::from("tmux")),
        Setting::RemoteAppBundleId(Some(String::from(" \n "))),
        Setting::RemoteCmuxWorkspace(Some(String::from(" workspace:2 "))),
    ];
    let events = wire(&runtime.command(UiCommand::UpdateSettings { changes }));
    let config = runtime.config();
    assert_eq!(
        config.remote_target_kind,
        AppConfig::default().remote_target_kind,
        "an unknown target kind is ignored"
    );
    assert_eq!(config.remote_app_bundle_id, None, "a blank name is none");
    assert_eq!(
        config.remote_cmux_workspace.as_deref(),
        Some("workspace:2"),
        "trimmed"
    );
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
    assert_eq!(
        ids,
        [
            "dualsense",
            "xbox",
            "generic-gamepad",
            "keyboard",
            "media-keys",
            "shortcuts"
        ]
    );
    assert!(
        profiles[3].off,
        "the keyboard profile is off until its keys are on"
    );
    assert!(
        profiles[4].off,
        "the media keys are off until they are on (DESIGN v2.62 D)"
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
fn each_buttons_profile_carries_a_picture_of_its_controls() {
    let mut runtime = runtime("picture", |_| {});
    let mut profiles = runtime.settings(Vec::new()).profiles;
    assert_eq!(
        profiles.len(),
        6,
        "the gamepads, the keys, the media keys (DESIGN v2.62 D) and Shortcuts (v2.74 E.1)"
    );
    let shortcuts = profiles.pop();
    assert_eq!(
        shortcuts
            .as_ref()
            .map(|p| (p.profile.id.as_str(), p.picture.is_none())),
        Some(("shortcuts", true)),
        "Shortcuts has no picture: the editor shows the list"
    );
    for profile in &profiles {
        let Some(picture) = &profile.picture else {
            panic!("{} has no picture", profile.profile.id);
        };
        assert_eq!(picture.profile_id, profile.profile.id);
        let drawn: Vec<&str> = picture
            .controls
            .iter()
            .map(|control| control.control_id.as_str())
            .collect();
        let listed: Vec<&str> = profile
            .profile
            .controls
            .iter()
            .map(|control| control.id.as_str())
            .collect();
        assert_eq!(
            drawn, listed,
            "{}: the picture draws every listed control, so the editor opens on it",
            profile.profile.id
        );
    }
    let keys = &profiles[3];
    assert_eq!(
        keys.picture.as_ref().map(|picture| picture.controls.len()),
        Some(12),
        "Windows and Linux draw F13 to F24"
    );
    let json = serde_json::to_value(&profiles[0]).unwrap();
    assert_eq!(json["picture"]["profileId"], "dualsense");
    assert_eq!(json["picture"]["controls"][0]["controlId"], "cross");
    assert_eq!(
        json["picture"]["controls"][0]["hit"]["geometry"]["kind"],
        "circle"
    );
    assert_eq!(json["picture"]["controls"][0]["labelX"], 397.5);
    assert_eq!(json["picture"]["width"], 520.0);
    assert_eq!(json["picture"]["body"][0]["geometry"]["kind"], "path");
}

#[test]
fn a_held_shortcut_outlives_the_pad_leaving() {
    // DESIGN v2.74 C.4: a shortcut's hold is a key's (`shortcuts/<id>`),
    // so the slot's pad going never ends it.
    let mut runtime = runtime("shortcut-hold", |_| {});
    connect(&mut runtime, FIRST);
    command(
        &mut runtime,
        json!({"type": "addShortcut", "modifiers": ["ctrl", "alt", "shift"], "key": "F9"}),
    );
    command(
        &mut runtime,
        json!({"type": "setAction", "profile": "shortcuts", "control": "shortcut-1", "action": {"kind": "pushToTalk"}}),
    );
    let began = wire(&runtime.shortcut_event("shortcut-1", true));
    assert!(
        began
            .iter()
            .any(|event| event["type"] == "voice" && event["voice"]["mode"] == "send"),
        "{began:?}"
    );
    press(&mut runtime, FIRST, "r2", false);
    disconnect(&mut runtime, FIRST);
    assert!(runtime.take_job().is_none(), "the pad leaving keeps it");
    runtime.shortcut_event("shortcut-1", false);
    assert!(runtime.take_job().is_some(), "its own release ends it");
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
    assert_eq!(
        media.state, "on",
        "no Linux session (Windows): the media keys can be taken (DESIGN v2.62 C)"
    );
    assert_eq!(media.problem, None);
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

/// DESIGN v2.67 (superseding v2.52): this app runs ACP agents, so their
/// rows are on or off as `disabledPlugins` says, and a key saved while
/// they were unavailable applies again.
#[test]
fn acp_harnesses_are_on_or_off_as_saved() {
    let runtime = runtime("plugins-acp", |config| {
        config.disabled_plugins = vec![String::from("harness:acp:opencode")];
    });
    let plugins = runtime.plugins();
    let acp: Vec<_> = plugins
        .iter()
        .filter(|plugin| plugin.kind == "harness" && plugin.id.starts_with("acp:"))
        .collect();
    let rows: Vec<(&str, &str)> = acp
        .iter()
        .map(|plugin| (plugin.key.as_str(), plugin.state))
        .collect();
    assert_eq!(
        rows,
        [
            ("harness:acp:opencode", "off"),
            ("harness:acp:claudeBridge", "on"),
            ("harness:acp:codexBridge", "on"),
            ("harness:acp:custom", "on")
        ],
        "the saved key applies again"
    );
    assert!(acp.iter().all(|plugin| plugin.problem.is_none()));
    let claude = plugins
        .iter()
        .find(|plugin| plugin.key == "harness:claude")
        .unwrap_or_else(|| panic!("claude"));
    assert_eq!(claude.state, "on");
    assert_eq!(
        runtime.config().disabled_plugins,
        vec![String::from("harness:acp:opencode")],
        "and stays saved"
    );
}

fn levels(events: &[Value]) -> Vec<Value> {
    events
        .iter()
        .filter(|event| event["type"] == "inputLevel")
        .cloned()
        .collect()
}

fn meter_starts(runtime: &Test) -> Vec<Option<String>> {
    runtime
        .meter
        .calls
        .iter()
        .filter_map(|call| match call {
            Call::MeterStart { device } => Some(device.clone()),
            _ => None,
        })
        .collect()
}

fn meter_stops(runtime: &Test) -> usize {
    runtime
        .meter
        .calls
        .iter()
        .filter(|call| matches!(call, Call::MeterStop))
        .count()
}

#[test]
fn the_input_meter_runs_only_on_a_lease() {
    let mut runtime = runtime("meter-lease", |config| {
        config.audio_input_uid = Some(String::from("usb-mic"));
    });
    runtime.meter.levels.push_back(0.25);
    runtime.poll();
    assert!(runtime.meter.calls.is_empty(), "no lease: no meter");

    let on = command(&mut runtime, json!({"type": "meterInput", "on": true}));
    assert_eq!(meter_starts(&runtime), [Some(String::from("usb-mic"))]);
    assert!(
        levels(&on).is_empty(),
        "the first level comes with the poll"
    );
    let polled = wire(&runtime.poll());
    assert_eq!(
        levels(&polled),
        [json!({"type": "inputLevel", "level": 0.25, "problem": null})]
    );
    command(&mut runtime, json!({"type": "meterInput", "on": true}));
    assert_eq!(
        meter_starts(&runtime).len(),
        1,
        "a renewal keeps it running"
    );

    let off = command(&mut runtime, json!({"type": "meterInput", "on": false}));
    assert_eq!(meter_stops(&runtime), 1);
    assert_eq!(
        levels(&off),
        [json!({"type": "inputLevel", "level": null, "problem": null})],
        "the bar goes idle"
    );
    runtime.poll();
    assert_eq!(meter_starts(&runtime).len(), 1, "off stays off");
}

#[test]
fn the_input_meter_stops_when_its_lease_runs_out() {
    let mut runtime = runtime("meter-expiry", |_| {});
    let lease = powerup_app::runtime::METER_LEASE;
    command(&mut runtime, json!({"type": "meterInput", "on": true}));
    runtime.advance_meter_clock(lease * 2 / 3);
    command(&mut runtime, json!({"type": "meterInput", "on": true}));
    runtime.advance_meter_clock(lease * 2 / 3);
    runtime.poll();
    assert_eq!(
        meter_stops(&runtime),
        0,
        "renewed in time: still running past the first lease"
    );
    runtime.advance_meter_clock(lease / 2);
    let expired = wire(&runtime.poll());
    assert_eq!(meter_stops(&runtime), 1, "a view that went away stops it");
    assert_eq!(
        levels(&expired).last().map(|e| e["level"].clone()),
        Some(Value::Null)
    );
    assert_eq!(meter_starts(&runtime), [None], "the default microphone");
}

#[test]
fn the_input_meter_gives_the_microphone_to_a_capture() {
    let mut runtime = runtime("meter-capture", |_| {});
    command(&mut runtime, json!({"type": "meterInput", "on": true}));
    assert!(runtime.meter.running);
    let began = command(
        &mut runtime,
        json!({"type": "toggleVoice", "mode": "draft"}),
    );
    let stopped_at = began
        .iter()
        .position(|event| event["type"] == "inputLevel")
        .unwrap_or_else(|| panic!("the meter stops: {began:?}"));
    let voice_at = began
        .iter()
        .position(|event| event["type"] == "voice")
        .unwrap_or_else(|| panic!("the capture starts: {began:?}"));
    assert!(
        stopped_at < voice_at,
        "the meter stops before the capture starts"
    );
    assert!(!runtime.meter.running);
    assert!(runtime
        .audio
        .calls
        .iter()
        .any(|call| matches!(call, Call::CaptureStart { .. })));
    runtime.poll();
    command(&mut runtime, json!({"type": "meterInput", "on": true}));
    assert_eq!(
        meter_starts(&runtime).len(),
        1,
        "paused while the capture runs"
    );

    command(
        &mut runtime,
        json!({"type": "toggleVoice", "mode": "draft"}),
    );
    assert!(runtime.take_job().is_some());
    assert_eq!(
        meter_starts(&runtime).len(),
        2,
        "it resumes once the capture ends"
    );
    assert!(runtime.meter.running);
}

#[test]
fn the_input_meter_follows_the_input_pick() {
    let mut runtime = runtime("meter-pick", |_| {});
    command(&mut runtime, json!({"type": "meterInput", "on": true}));
    runtime.command(UiCommand::UpdateSettings {
        changes: vec![Setting::AudioInputUid(Some(String::from("usb-2")))],
    });
    assert_eq!(
        meter_starts(&runtime),
        [None, Some(String::from("usb-2"))],
        "restarted on the new device"
    );
    assert_eq!(meter_stops(&runtime), 1);
}

#[test]
fn a_hidden_window_stops_the_input_meter() {
    let mut runtime = runtime("meter-hidden", |_| {});
    command(&mut runtime, json!({"type": "meterInput", "on": true}));
    let hidden = wire(&runtime.set_window_shown(false));
    assert_eq!(meter_stops(&runtime), 1);
    assert_eq!(levels(&hidden).len(), 1, "the bar goes idle");
    command(&mut runtime, json!({"type": "meterInput", "on": true}));
    runtime.poll();
    assert_eq!(
        meter_starts(&runtime).len(),
        1,
        "a hidden web view's timers don't start it"
    );
    runtime.set_window_shown(true);
    assert_eq!(meter_starts(&runtime).len(), 2, "shown again: it runs");
}

#[test]
fn a_failing_input_meter_says_why_once() {
    let mut runtime = runtime("meter-fails", |_| {});
    runtime.meter.fail_start = Some(String::from("the microphone is busy"));
    let on = command(&mut runtime, json!({"type": "meterInput", "on": true}));
    let problem = levels(&on)
        .first()
        .map(|event| event["problem"].as_str().unwrap_or_default().to_owned())
        .unwrap_or_default();
    assert!(problem.contains("the microphone is busy"), "{problem}");
    runtime.poll();
    runtime.poll();
    command(&mut runtime, json!({"type": "meterInput", "on": true}));
    assert_eq!(meter_starts(&runtime).len(), 1, "not retried at every poll");
    command(&mut runtime, json!({"type": "meterInput", "on": false}));
    command(&mut runtime, json!({"type": "meterInput", "on": true}));
    assert_eq!(meter_starts(&runtime).len(), 2, "a new lease tries again");

    // A meter whose microphone goes away mid-run stops and says so.
    runtime.meter.fail_start = None;
    command(&mut runtime, json!({"type": "meterInput", "on": false}));
    command(&mut runtime, json!({"type": "meterInput", "on": true}));
    runtime.meter.fail_level = Some(String::from("The microphone stopped."));
    let polled = wire(&runtime.poll());
    assert!(
        levels(&polled)
            .iter()
            .any(|event| event["level"].is_null() && event["problem"].is_string()),
        "{polled:?}"
    );
    assert!(!runtime.meter.running, "a dead meter is stopped");
}

#[test]
fn play_test_sound_speaks_through_the_reply_route_even_when_muted() {
    let mut runtime = runtime("test-speaker", |config| config.tts_enabled = false);
    command(&mut runtime, json!({"type": "testSpeaker"}));
    assert_eq!(
        spoken(&runtime).last(),
        Some(&(
            String::from(TEST_SPEAKER_PHRASE),
            Some(String::from("en-voice"))
        ))
    );
    assert_eq!(runtime.settings(Vec::new()).speaker_problem, None);

    // A synthesizer that can't speak says why in Settings → Devices, every
    // time it is asked, not once a run.
    let platform = Platform {
        processes: MockProcesses::default(),
        audio: MockAudioInput::default(),
        controllers: MockControllers::default(),
        speech: NoSpeech,
        meter: MockInputMeter::default(),
    };
    let mut silent = Runtime::with_platform(platform, AppConfig::default(), None);
    let events = wire(&silent.command(UiCommand::TestSpeaker));
    assert!(events
        .iter()
        .any(|event| event["type"] == "settingsChanged"));
    let problem = silent
        .settings(Vec::new())
        .speaker_problem
        .unwrap_or_default();
    assert!(
        problem.starts_with("Couldn't play the test sound"),
        "{problem}"
    );
    let again = wire(&silent.command(UiCommand::TestSpeaker));
    assert!(
        !again.iter().any(|event| event["type"] == "settingsChanged"),
        "the same problem: nothing new to show"
    );
    assert!(silent.snapshot().entries.is_empty(), "no transcript bubble");
}

// MARK: The Output speaker (DESIGN v2.66)

fn speaker(uid: &str, name: &str) -> AudioDevice {
    AudioDevice {
        uid: uid.to_owned(),
        name: name.to_owned(),
        is_default: false,
    }
}

/// Answers the listing the app would run off the lock, as main.rs does:
/// the synthesizer's speakers, or its failure.
fn list_outputs(runtime: &mut Test) -> Vec<Value> {
    assert!(runtime.take_output_listing(), "a listing was wanted");
    let result = runtime.speech.outputs();
    wire(&runtime.outputs_listed(result))
}

/// The speaker set before each utterance and what was said, in order.
fn routes(runtime: &Test) -> Vec<(Option<String>, String)> {
    let mut routed = None;
    let mut said = Vec::new();
    for call in &runtime.speech.calls {
        match call {
            Call::SetOutput { uid } => routed = Some(uid.clone()),
            Call::Speak { text, .. } => said.push((routed.clone().flatten(), text.clone())),
            _ => {}
        }
    }
    said
}

fn system_notes(runtime: &Test) -> Vec<String> {
    runtime
        .snapshot()
        .entries
        .iter()
        .filter(|entry| entry.kind == "system")
        .map(|entry| entry.text.clone())
        .collect()
}

fn pick_output(runtime: &mut Test, uid: &str) -> Vec<Value> {
    command(
        runtime,
        json!({"type": "updateSettings", "changes": [{"key": "audioOutputUid", "value": uid}]}),
    )
}

#[test]
fn the_speaker_list_is_listed_off_the_lock_when_it_is_wanted() {
    let mut runtime = runtime("output-listing", |_| {});
    runtime.speech.outputs = vec![speaker("usb", "USB Headset"), speaker("hdmi", "Monitor")];
    assert!(
        runtime.settings(Vec::new()).outputs.is_empty(),
        "nothing listed yet"
    );
    assert!(runtime.take_output_listing(), "launch asks for a listing");
    assert!(
        !runtime.take_output_listing(),
        "taken once, and not again while it runs"
    );
    runtime.poll();
    command(&mut runtime, json!({"type": "meterInput", "on": true}));
    assert!(
        !runtime.take_output_listing(),
        "one listing at a time: the running one answers"
    );
    let listed = wire(&runtime.outputs_listed(Ok(runtime.speech.outputs.clone())));
    assert_eq!(listed, [json!({"type": "settingsChanged"})]);
    let shown: Vec<(String, String)> = runtime
        .settings(Vec::new())
        .outputs
        .into_iter()
        .map(|choice| (choice.uid, choice.name))
        .collect();
    assert_eq!(
        shown,
        [
            (String::from("usb"), String::from("USB Headset")),
            (String::from("hdmi"), String::from("Monitor"))
        ]
    );
    assert!(
        !runtime.take_output_listing(),
        "the meter lease that came during the listing found it running"
    );
    assert!(list_outputs_or_none(&mut runtime).is_none(), "a fresh list");

    // A failed listing keeps the list and says nothing.
    runtime.speech.fail_outputs = Some(String::from("pactl isn't answering"));
    pick_output(&mut runtime, "usb");
    let failed = list_outputs(&mut runtime);
    assert!(failed.is_empty(), "{failed:?}");
    assert_eq!(runtime.settings(Vec::new()).outputs.len(), 2);
    assert!(system_notes(&runtime).is_empty());
    runtime.speech.fail_outputs = None;

    // A new meter lease (not a renewal) lists again.
    command(&mut runtime, json!({"type": "meterInput", "on": false}));
    command(&mut runtime, json!({"type": "meterInput", "on": true}));
    assert!(runtime.take_output_listing(), "a new lease");
    runtime.outputs_listed(Ok(runtime.speech.outputs.clone()));
    command(&mut runtime, json!({"type": "meterInput", "on": true}));
    assert!(!runtime.take_output_listing(), "a renewal");

    // Past the list's age, a reply or the test sound asks for a new one.
    command(&mut runtime, json!({"type": "meterInput", "on": false}));
    command(&mut runtime, json!({"type": "testSpeaker"}));
    assert!(!runtime.take_output_listing(), "the list is fresh");
    runtime.advance_meter_clock(OUTPUT_LIST_TTL);
    runtime.poll();
    assert!(
        !runtime.take_output_listing(),
        "Settings → Devices isn't on screen: no listing on a timer"
    );
    command(&mut runtime, json!({"type": "testSpeaker"}));
    assert!(runtime.take_output_listing(), "a stale list");
    runtime.outputs_listed(Ok(runtime.speech.outputs.clone()));

    // Settings → Devices on screen: a poll past the list's age lists again,
    // with the lease kept live by renewals (which never list by themselves).
    command(&mut runtime, json!({"type": "meterInput", "on": true}));
    assert!(runtime.take_output_listing(), "a new lease");
    runtime.outputs_listed(Ok(runtime.speech.outputs.clone()));
    let step = METER_LEASE / 2;
    let mut aged = Duration::ZERO;
    while aged + step < OUTPUT_LIST_TTL {
        runtime.advance_meter_clock(step);
        aged += step;
        command(&mut runtime, json!({"type": "meterInput", "on": true}));
        runtime.poll();
        assert!(!runtime.take_output_listing(), "a fresh list, {aged:?} old");
    }
    runtime.advance_meter_clock(OUTPUT_LIST_TTL - aged);
    command(&mut runtime, json!({"type": "meterInput", "on": true}));
    assert!(!runtime.take_output_listing(), "a renewal never lists");
    runtime.poll();
    assert!(
        runtime.take_output_listing(),
        "Settings → Devices is on screen and the list is stale"
    );
}

/// The listing, if one was wanted.
fn list_outputs_or_none(runtime: &mut Test) -> Option<Vec<Value>> {
    runtime.take_output_listing().then(|| {
        let result = runtime.speech.outputs();
        wire(&runtime.outputs_listed(result))
    })
}

#[test]
fn replies_and_the_test_sound_go_to_the_listed_pick_else_the_default() {
    let mut runtime = runtime("output-route", |config| {
        config.audio_output_uid = Some(String::from("usb"));
    });
    runtime.speech.outputs = vec![speaker("usb", "USB Headset")];
    command(&mut runtime, json!({"type": "testSpeaker"}));
    assert_eq!(
        routes(&runtime).last(),
        Some(&(None, String::from(TEST_SPEAKER_PHRASE))),
        "not listed yet: the system default, never a guess"
    );
    list_outputs(&mut runtime);
    assert_eq!(
        runtime.speech.output.as_deref(),
        Some("usb"),
        "set as soon as it is listed, so a route can get ready before a reply"
    );
    runtime.harness_event(turn("The tests pass."));
    command(
        &mut runtime,
        json!({"type": "updateSettings", "changes": [{"key": "ttsEnabled", "value": false}]}),
    );
    command(&mut runtime, json!({"type": "testSpeaker"}));
    let said = routes(&runtime);
    assert_eq!(
        said[said.len() - 2..],
        [
            (Some(String::from("usb")), String::from("The tests pass.")),
            (Some(String::from("usb")), String::from(TEST_SPEAKER_PHRASE)),
        ],
        "a reply, and the test sound even with spoken replies off"
    );

    // The pick isn't listed: the system default.
    runtime.speech.outputs = vec![speaker("hdmi", "Monitor")];
    runtime.advance_meter_clock(OUTPUT_LIST_TTL);
    command(&mut runtime, json!({"type": "testSpeaker"}));
    list_outputs(&mut runtime);
    command(&mut runtime, json!({"type": "testSpeaker"}));
    assert_eq!(
        routes(&runtime).last(),
        Some(&(None, String::from(TEST_SPEAKER_PHRASE)))
    );

    // Back in the list: routed again, set as soon as it is listed.
    runtime.speech.outputs = vec![speaker("usb", "USB Headset")];
    runtime.advance_meter_clock(OUTPUT_LIST_TTL);
    command(&mut runtime, json!({"type": "testSpeaker"}));
    list_outputs(&mut runtime);
    assert_eq!(runtime.speech.output.as_deref(), Some("usb"));

    // System Default: the default, set at once.
    pick_output(&mut runtime, "");
    assert_eq!(runtime.speech.output, None);
    list_outputs(&mut runtime);
    command(&mut runtime, json!({"type": "testSpeaker"}));
    assert_eq!(
        routes(&runtime).last(),
        Some(&(None, String::from(TEST_SPEAKER_PHRASE)))
    );
}

#[test]
fn quitting_stops_speech_and_releases_the_speaker_route() {
    let mut runtime = runtime("output-quit", |config| {
        config.audio_output_uid = Some(String::from("usb"));
    });
    runtime.speech.outputs = vec![speaker("usb", "USB Headset")];
    list_outputs(&mut runtime);
    assert_eq!(runtime.speech.output.as_deref(), Some("usb"));
    runtime.speech.calls.clear();
    runtime.shutdown();
    assert_eq!(
        runtime.speech.output, None,
        "Tauri never drops the runtime: Linux's private daemon goes now"
    );
    let calls = &runtime.speech.calls;
    assert!(
        calls.iter().any(|call| matches!(call, Call::StopSpeaking)),
        "{calls:?}"
    );
    assert!(
        matches!(calls.last(), Some(Call::SetOutput { uid: None })),
        "{calls:?}"
    );
}

#[test]
fn an_unplugged_speaker_is_noted_once_and_so_is_its_return() {
    let mut runtime = runtime("output-notes", |config| {
        config.audio_output_uid = Some(String::from("usb"));
    });
    runtime.speech.outputs = vec![speaker("usb", "USB Headset")];
    list_outputs(&mut runtime);
    assert!(system_notes(&runtime).is_empty(), "present at launch");

    let relist = |runtime: &mut Test, outputs: Vec<AudioDevice>| {
        runtime.speech.outputs = outputs;
        runtime.advance_meter_clock(OUTPUT_LIST_TTL);
        command(runtime, json!({"type": "testSpeaker"}));
        list_outputs(runtime)
    };
    relist(&mut runtime, vec![speaker("hdmi", "Monitor")]);
    assert_eq!(
        system_notes(&runtime),
        ["🔊 Your chosen speaker disconnected — speaking through the system default until it returns."]
    );
    relist(&mut runtime, Vec::new());
    assert_eq!(system_notes(&runtime).len(), 1, "still gone: once");
    relist(&mut runtime, vec![speaker("usb", "USB Headset")]);
    assert_eq!(
        system_notes(&runtime).last().map(String::as_str),
        Some("🔊 USB Headset is back — speaking through it again.")
    );
    assert_eq!(system_notes(&runtime).len(), 2);

    // Picking another speaker, even one that isn't there, says nothing;
    // nor does System Default.
    pick_output(&mut runtime, "bt");
    list_outputs(&mut runtime);
    pick_output(&mut runtime, "");
    list_outputs(&mut runtime);
    relist(&mut runtime, Vec::new());
    assert_eq!(
        system_notes(&runtime).len(),
        2,
        "{:?}",
        system_notes(&runtime)
    );

    // A failed listing is not an unplug.
    pick_output(&mut runtime, "usb");
    runtime.speech.outputs = vec![speaker("usb", "USB Headset")];
    list_outputs(&mut runtime);
    runtime.speech.fail_outputs = Some(String::from("PowerShell didn't answer"));
    runtime.advance_meter_clock(OUTPUT_LIST_TTL);
    command(&mut runtime, json!({"type": "testSpeaker"}));
    list_outputs(&mut runtime);
    assert_eq!(system_notes(&runtime).len(), 2);
}

#[test]
fn open_bluetooth_settings_is_taken_once_where_it_works() {
    let mut runtime = runtime("bluetooth", |_| {});
    command(&mut runtime, json!({"type": "openBluetoothSettings"}));
    assert!(
        !runtime.take_bluetooth(),
        "this system can't: nothing to open"
    );
    assert!(!runtime.settings(Vec::new()).can_open_bluetooth);

    runtime.set_bluetooth_settings(true);
    assert!(runtime.settings(Vec::new()).can_open_bluetooth);
    command(&mut runtime, json!({"type": "openBluetoothSettings"}));
    assert!(runtime.take_bluetooth());
    assert!(!runtime.take_bluetooth(), "taken once");

    let failed = wire(&runtime.bluetooth_failed(String::from("no panel answered")));
    assert_eq!(failed, [json!({"type": "settingsChanged"})]);
    let problem = runtime
        .settings(Vec::new())
        .bluetooth_problem
        .unwrap_or_default();
    assert!(problem.contains("no panel answered"), "{problem}");
    let retried = command(&mut runtime, json!({"type": "openBluetoothSettings"}));
    assert!(retried
        .iter()
        .any(|event| event["type"] == "settingsChanged"));
    assert_eq!(
        runtime.settings(Vec::new()).bluetooth_problem,
        None,
        "a new try clears the old problem"
    );
}

// MARK: Buttons test mode (DESIGN v2.55)

/// The `testMode` events' `test` objects, in order.
fn test_reports(events: &[Value]) -> Vec<Value> {
    events
        .iter()
        .filter(|event| event["type"] == "testMode")
        .map(|event| event["test"].clone())
        .collect()
}

/// Anything a press that ran would have shown.
fn ran(events: &[Value]) -> Vec<Value> {
    events
        .iter()
        .filter(|event| {
            ["voice", "notice", "entry", "sendDraft", "dictated"]
                .contains(&event["type"].as_str().unwrap_or_default())
        })
        .cloned()
        .collect()
}

#[test]
fn test_mode_reports_presses_and_runs_nothing() {
    let mut runtime = runtime("test-mode", |_| {});
    connect(&mut runtime, FIRST);
    let on = command(&mut runtime, json!({"type": "setTestMode", "on": true}));
    assert_eq!(
        test_reports(&on),
        [json!({"owner": null, "down": [], "last": null})]
    );
    let host_calls = runtime.host.calls.len();
    let audio_calls = runtime.audio.calls.len();
    let controller_calls = runtime.controllers.calls.len();
    let tts = runtime.config().tts_enabled;

    let began = press(&mut runtime, FIRST, "r2", true);
    assert_eq!(
        test_reports(&began),
        [json!({
            "owner": "r2",
            "down": ["r2"],
            "last": {"profile": "dualsense", "control": "r2", "phase": "began",
                     "action": {"kind": "pushToTalk"}, "effect": "beginCapture", "mode": "send"},
        })]
    );
    let cancelled = press(&mut runtime, FIRST, "l2", true);
    let report = &test_reports(&cancelled)[0];
    assert_eq!(report["last"]["effect"], "cancelCapture");
    assert_eq!(report["owner"], Value::Null);
    assert_eq!(report["down"], json!(["l2", "r2"]), "both triggers held");
    let approve = press(&mut runtime, FIRST, "cross", true);
    assert_eq!(test_reports(&approve)[0]["last"]["effect"], "deliver");
    let prompt = press(&mut runtime, FIRST, "square", true);
    assert_eq!(
        test_reports(&prompt)[0]["last"]["action"],
        json!({"kind": "sendPrompt", "text": "Continue"})
    );
    let toggle = press(&mut runtime, FIRST, "r1", true);
    let mut released = Vec::new();
    for control in ["r2", "l2", "cross", "square", "r1"] {
        released.extend(press(&mut runtime, FIRST, control, false));
    }
    assert_eq!(test_reports(&released).last().unwrap()["down"], json!([]));

    for events in [&began, &cancelled, &approve, &prompt, &toggle, &released] {
        assert!(ran(events).is_empty(), "nothing shows as run: {events:?}");
    }
    assert_eq!(
        runtime.host.calls.len(),
        host_calls,
        "no process or stdin call"
    );
    assert_eq!(
        runtime.audio.calls.len(),
        audio_calls,
        "the microphone never starts"
    );
    assert_eq!(
        runtime.controllers.calls.len(),
        controller_calls,
        "no rumble, no light change"
    );
    assert!(rumbles(&runtime).is_empty());
    assert!(runtime.take_job().is_none());
    assert_eq!(
        runtime.config().tts_enabled,
        tts,
        "R1 didn't toggle replies"
    );
    assert_eq!(runtime.snapshot().status.status, "idle");

    let off = command(&mut runtime, json!({"type": "setTestMode", "on": false}));
    assert_eq!(test_reports(&off), [Value::Null]);
    let live = press(&mut runtime, FIRST, "r1", true);
    assert!(test_reports(&live).is_empty(), "off: nothing is reported");
    assert_ne!(runtime.config().tts_enabled, tts, "off: R1 runs again");
}

#[test]
fn test_mode_is_refused_while_recording() {
    let mut runtime = runtime("test-refused", |_| {});
    connect(&mut runtime, FIRST);
    press(&mut runtime, FIRST, "r2", true);
    let refused = command(&mut runtime, json!({"type": "setTestMode", "on": true}));
    assert_eq!(test_reports(&refused), [Value::Null]);
    assert!(
        refused
            .iter()
            .any(|event| event["type"] == "notice" && event["text"] == TEST_MODE_REFUSED),
        "{refused:?}"
    );
    press(&mut runtime, FIRST, "r2", false);
    let job = runtime
        .take_job()
        .unwrap_or_else(|| panic!("the live hold kept its release"));
    let transcribing = command(&mut runtime, json!({"type": "setTestMode", "on": true}));
    assert_eq!(
        test_reports(&transcribing),
        [Value::Null],
        "nor while the words are on their way"
    );
    runtime.transcribed(job.mode, Ok(String::new()));
    let on = command(&mut runtime, json!({"type": "setTestMode", "on": true}));
    assert_eq!(test_reports(&on)[0]["down"], json!([]));
}

#[test]
fn a_keyboard_key_in_test_mode_is_reported_not_run() {
    let mut runtime = runtime("test-keys", |_| {});
    command(
        &mut runtime,
        json!({"type": "updateSettings", "changes": [{"key": "keyboardKeysEnabled", "value": true}]}),
    );
    command(&mut runtime, json!({"type": "setTestMode", "on": true}));
    let audio_calls = runtime.audio.calls.len();
    let began = wire(&runtime.key_event("f13", true));
    assert_eq!(
        test_reports(&began),
        [json!({
            "owner": "keyboard/f13",
            "down": ["keyboard/f13"],
            "last": {"profile": "keyboard", "control": "f13", "phase": "began",
                     "action": {"kind": "pushToTalk"}, "effect": "beginCapture", "mode": "send"},
        })]
    );
    let ended = wire(&runtime.key_event("f13", false));
    assert_eq!(test_reports(&ended)[0]["last"]["effect"], "endCapture");
    assert!(ran(&began).is_empty() && ran(&ended).is_empty());
    assert_eq!(runtime.audio.calls.len(), audio_calls);
    assert!(runtime.take_job().is_none());
}

#[test]
fn test_mode_follows_the_slot_and_ends_with_the_window() {
    let mut runtime = runtime("test-slot", |config| config.keyboard_keys_enabled = true);
    connect(&mut runtime, FIRST);
    command(&mut runtime, json!({"type": "setTestMode", "on": true}));
    press(&mut runtime, FIRST, "r2", true);
    runtime.key_event("f14", true);
    let left = disconnect(&mut runtime, FIRST);
    assert_eq!(
        test_reports(&left),
        [json!({"owner": null, "down": ["keyboard/f14"], "last": test_reports(&left)[0]["last"]})],
        "the pad's controls are up; the key is still down"
    );
    assert!(
        runtime.take_job().is_none(),
        "a test hold never ends a capture"
    );

    let hidden = wire(&runtime.set_window_shown(false));
    assert_eq!(
        test_reports(&hidden),
        [Value::Null],
        "a hidden window ends it"
    );
    connect(&mut runtime, FIRST);
    let tts = runtime.config().tts_enabled;
    let live = press(&mut runtime, FIRST, "r1", true);
    assert!(test_reports(&live).is_empty());
    assert_ne!(runtime.config().tts_enabled, tts, "presses run again");
    assert!(
        wire(&runtime.set_window_shown(false)).is_empty(),
        "off already: no event"
    );
}

#[test]
fn a_hold_that_never_recorded_leaves_no_owner_behind_test_mode() {
    // No project folder: R2's press takes the hold but starts nothing.
    let mut runtime = runtime("test-stale-owner", |config| config.project_dir = None);
    connect(&mut runtime, FIRST);
    press(&mut runtime, FIRST, "r2", true);
    assert!(
        runtime.audio.calls.is_empty(),
        "nowhere to send: no capture"
    );
    let on = command(&mut runtime, json!({"type": "setTestMode", "on": true}));
    assert_eq!(test_reports(&on)[0]["down"], json!([]));
    press(&mut runtime, FIRST, "r2", false);
    command(&mut runtime, json!({"type": "setTestMode", "on": false}));

    let folder = std::env::temp_dir().join(format!(
        "powerup-app-devices-test-stale-owner-pick-{}",
        std::process::id()
    ));
    std::fs::create_dir_all(&folder).unwrap_or_else(|e| panic!("{e}"));
    command(
        &mut runtime,
        json!({"type": "adoptProject", "path": folder.to_string_lossy()}),
    );
    let began = press(&mut runtime, FIRST, "r2", true);
    assert!(
        began
            .iter()
            .any(|event| event["type"] == "voice" && event["voice"]["mode"] == "send"),
        "the next hold records, not cancels: {began:?}"
    );
    assert!(
        !began.iter().any(|event| event["type"] == "notice"),
        "no cancel notice: {began:?}"
    );
}

// MARK: The profiles folder (DESIGN v2.60)

/// A store in a fresh temp root, never `default_root()` (on a Mac that is
/// the real "PowerUp (Tauri dev)" folder).
fn temp_store(name: &str) -> Store {
    let root = std::env::temp_dir().join(format!("powerup-profiles-{name}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&root);
    std::fs::create_dir_all(root.join("Profiles")).unwrap_or_else(|e| panic!("{e}"));
    Store { root }
}

/// A valid profile file: two pedals, the left one talking by default.
fn pedal_file(id: &str) -> String {
    json!({
        "formatVersion": 1,
        "id": id,
        "displayName": "Acme Pedal",
        "controls": [
            {"id": "left", "kind": "button", "displayName": "Left", "symbolName": "l.circle"},
            {"id": "right", "kind": "button", "displayName": "Right", "symbolName": "r.circle"}
        ],
        "defaultMapping": {
            "left": {"pushToTalk": {}},
            "right": {"sendPrompt": {"_0": "Run the tests"}}
        }
    })
    .to_string()
}

fn write_profile(store: &Store, name: &str, text: &str) {
    std::fs::write(store.profiles_dir().join(name), text).unwrap_or_else(|e| panic!("{e}"));
}

fn plugin<'a>(
    plugins: &'a [powerup_app::ipc::UiPlugin],
    key: &str,
) -> &'a powerup_app::ipc::UiPlugin {
    plugins
        .iter()
        .find(|plugin| plugin.key == key)
        .unwrap_or_else(|| panic!("{key}"))
}

#[test]
fn profile_files_show_in_plugins() {
    let store = temp_store("plugins");
    write_profile(&store, "pedal.json", &pedal_file("pedal"));
    write_profile(&store, "broken.json", "{ not json");
    let mut runtime = runtime_with("profiles-plugins", |_| {}, Some(store.clone()));
    assert!(
        runtime
            .plugins()
            .iter()
            .all(|plugin| plugin.source == "Built in"),
        "nothing is read before a scan"
    );
    runtime.rescan_profiles();
    let plugins = runtime.plugins();
    let keys: Vec<&str> = plugins.iter().map(|plugin| plugin.key.as_str()).collect();
    assert_eq!(
        &keys[..7],
        [
            "profile:dualsense",
            "profile:xbox",
            "profile:generic-gamepad",
            "profile:keyboard",
            "profile:media-keys",
            "profile:broken.json",
            "profile:pedal",
        ],
        "the built-ins, then the files in byte order of their names"
    );
    assert!(
        keys[7..].iter().all(|key| key.starts_with("harness:")),
        "{keys:?}"
    );
    let broken = plugin(&plugins, "profile:broken.json");
    assert_eq!(broken.state, "failed");
    assert_eq!(broken.source, "Profiles folder · broken.json");
    assert!(!broken.problem.as_deref().unwrap_or_default().is_empty());
    let pedal = plugin(&plugins, "profile:pedal");
    assert_eq!(pedal.state, "on");
    assert_eq!(pedal.source, "Profiles folder · pedal.json");
    assert_eq!(pedal.display_name, "Acme Pedal");
    let _ = std::fs::remove_dir_all(&store.root);
}

#[test]
fn a_file_with_a_built_in_id_is_reported() {
    let store = temp_store("built-in-id");
    write_profile(&store, "my-xbox.json", &pedal_file("xbox"));
    let mut runtime = runtime_with("profiles-built-in-id", |_| {}, Some(store.clone()));
    runtime.rescan_profiles();
    let plugins = runtime.plugins();
    let file = plugin(&plugins, "profile:my-xbox.json");
    assert_eq!(file.state, "failed");
    assert!(
        file.problem
            .as_deref()
            .unwrap_or_default()
            .contains("belongs to a built-in profile"),
        "{:?}",
        file.problem
    );
    assert_eq!(
        plugin(&plugins, "profile:xbox").state,
        "on",
        "the built-in wins"
    );
    assert_eq!(plugin(&plugins, "profile:xbox").source, "Built in");
    let _ = std::fs::remove_dir_all(&store.root);
}

#[test]
fn rescan_profiles_command_picks_up_new_files() {
    let store = temp_store("rescan");
    let mut runtime = runtime_with("profiles-rescan", |_| {}, Some(store.clone()));
    runtime.rescan_profiles();
    assert!(!runtime.plugins().iter().any(|plugin| plugin.id == "pedal"));

    write_profile(&store, "pedal.json", &pedal_file("pedal"));
    let events = command(&mut runtime, json!({"type": "rescanProfiles"}));
    assert_eq!(events, [json!({"type": "settingsChanged"})]);
    assert_eq!(plugin(&runtime.plugins(), "profile:pedal").state, "on");
    assert!(runtime
        .settings(Vec::new())
        .profiles
        .iter()
        .any(|profile| profile.profile.id == "pedal"));

    std::fs::remove_file(store.profiles_dir().join("pedal.json")).unwrap_or_else(|e| panic!("{e}"));
    command(&mut runtime, json!({"type": "rescanProfiles"}));
    assert!(!runtime.plugins().iter().any(|plugin| plugin.id == "pedal"));
    assert!(!runtime
        .settings(Vec::new())
        .profiles
        .iter()
        .any(|profile| profile.profile.id == "pedal"));
    let _ = std::fs::remove_dir_all(&store.root);
}

#[test]
fn file_profiles_get_a_buttons_tab() {
    let store = temp_store("buttons");
    write_profile(&store, "pedal.json", &pedal_file("pedal"));
    let mut runtime = runtime_with("profiles-buttons", |_| {}, Some(store.clone()));
    runtime.rescan_profiles();
    let settings = runtime.settings(Vec::new());
    let ids: Vec<&str> = settings
        .profiles
        .iter()
        .map(|p| p.profile.id.as_str())
        .collect();
    assert_eq!(
        ids,
        [
            "dualsense",
            "xbox",
            "generic-gamepad",
            "keyboard",
            "media-keys",
            "shortcuts",
            "pedal"
        ],
        "the Media Remote after the Macro Pad (`keyboard`), then the Keyboard (`shortcuts`), before the files"
    );
    let pedal = &settings.profiles[6];
    assert_eq!(pedal.source, "file");
    assert_eq!(settings.profiles[0].source, "builtIn");
    assert!(pedal.picture.is_none(), "the editor shows the list");
    assert!(!pedal.off);
    assert!(
        !pedal.in_use,
        "a file without element bindings never attaches to a pad (DESIGN v2.61)"
    );
    assert_eq!(pedal.mapping["left"].kind, "pushToTalk");
    assert_eq!(
        pedal.mapping["right"].text.as_deref(),
        Some("Run the tests")
    );
    let wire = serde_json::to_value(pedal).unwrap_or_else(|e| panic!("{e}"));
    assert_eq!(wire["source"], "file");
    assert_eq!(wire["picture"], Value::Null);

    command(
        &mut runtime,
        json!({"type": "setAction", "profile": "pedal", "control": "left",
               "action": {"kind": "approve"}}),
    );
    let stored = &runtime.config().device_mappings["pedal"];
    assert_eq!(
        stored.get("left"),
        Some(&powerup_core::action::Action::Approve)
    );
    assert_eq!(
        stored.get("right"),
        Some(&powerup_core::action::Action::SendPrompt(String::from(
            "Run the tests"
        ))),
        "the first edit stores the whole file layout, so Right keeps its default"
    );
    assert_eq!(
        runtime.settings(Vec::new()).profiles[6].mapping["left"].kind,
        "approve"
    );

    command(
        &mut runtime,
        json!({"type": "resetMapping", "profile": "pedal"}),
    );
    assert!(!runtime.config().device_mappings.contains_key("pedal"));
    assert_eq!(
        runtime.settings(Vec::new()).profiles[6].mapping["left"].kind,
        "pushToTalk",
        "the file's defaults come back"
    );

    command(
        &mut runtime,
        json!({"type": "setPlugin", "key": "profile:pedal", "enabled": false}),
    );
    assert_eq!(plugin(&runtime.plugins(), "profile:pedal").state, "off");
    assert!(runtime
        .config()
        .disabled_plugins
        .contains(&String::from("profile:pedal")));
    let _ = std::fs::remove_dir_all(&store.root);
}

#[test]
fn no_store_no_profiles_folder() {
    let mut runtime = runtime("profiles-none", |_| {});
    runtime.rescan_profiles();
    command(&mut runtime, json!({"type": "rescanProfiles"}));
    runtime.set_profiles_folder_available(true);
    command(&mut runtime, json!({"type": "showProfilesFolder"}));
    assert_eq!(runtime.take_profiles_folder(), None);
    let settings = runtime.settings(Vec::new());
    assert_eq!(settings.profiles_folder, None);
    assert!(!settings.can_show_profiles_folder);
    assert_eq!(
        settings.profiles.len(),
        6,
        "the built-ins and Shortcuts only"
    );
    let plugins = runtime.plugins();
    assert!(
        plugins.iter().all(|plugin| plugin.source == "Built in"),
        "{plugins:?}"
    );
}

#[test]
fn show_profiles_folder_is_taken_once_where_it_works() {
    let store = Store {
        root: std::env::temp_dir().join(format!("powerup-profiles-show-{}", std::process::id())),
    };
    let _ = std::fs::remove_dir_all(&store.root);
    let mut runtime = runtime_with("profiles-show", |_| {}, Some(store.clone()));
    let wire_settings = |runtime: &mut Test| {
        serde_json::to_value(runtime.settings(Vec::new())).unwrap_or_else(|e| panic!("{e}"))
    };
    let settings = wire_settings(&mut runtime);
    assert_eq!(
        settings["profilesFolder"],
        json!(store.profiles_dir().to_string_lossy())
    );
    assert_eq!(settings["canShowProfilesFolder"], false);
    assert_eq!(settings["profilesFolderProblem"], Value::Null);

    command(&mut runtime, json!({"type": "showProfilesFolder"}));
    assert_eq!(
        runtime.take_profiles_folder(),
        None,
        "this system can't: nothing to open"
    );
    assert!(!store.profiles_dir().exists(), "and nothing is made");

    runtime.set_profiles_folder_available(true);
    assert_eq!(wire_settings(&mut runtime)["canShowProfilesFolder"], true);
    command(&mut runtime, json!({"type": "showProfilesFolder"}));
    assert!(store.profiles_dir().is_dir(), "the folder is made first");
    assert_eq!(runtime.take_profiles_folder(), Some(store.profiles_dir()));
    assert_eq!(runtime.take_profiles_folder(), None, "taken once");

    let failed = wire(&runtime.profiles_folder_failed(String::from("no file manager")));
    assert_eq!(failed, [json!({"type": "settingsChanged"})]);
    let problem = wire_settings(&mut runtime)["profilesFolderProblem"].clone();
    assert_eq!(
        problem,
        json!("Couldn't open the profiles folder: no file manager")
    );
    let retried = command(&mut runtime, json!({"type": "showProfilesFolder"}));
    assert!(retried
        .iter()
        .any(|event| event["type"] == "settingsChanged"));
    assert_eq!(
        wire_settings(&mut runtime)["profilesFolderProblem"],
        Value::Null,
        "a new try clears the old problem"
    );
    let _ = std::fs::remove_dir_all(&store.root);
}

// MARK: Profile match rules (DESIGN v2.61)

const PAD8: &str = "Gamepad/8BitDo Pro 2";

/// A generic gamepad as the Linux adapter reports an 8BitDo pad: its
/// built-in profile, and the ids and raw name a match rule sees.
fn eight_bitdo() -> ConnectedDevice {
    ConnectedDevice {
        id: PAD8.to_owned(),
        profile_id: String::from("generic-gamepad"),
        display_name: String::from("8BitDo Pro 2"),
        identity: powerup_core::profile_file::DeviceIdentity {
            vendor_id: Some(0x2DC8),
            product_id: Some(0x6012),
            product_category: None,
            name: String::from("8BitDo Pro 2"),
        },
    }
}

fn connect_device(runtime: &mut Test, device: ConnectedDevice) -> Vec<Value> {
    runtime.controllers.devices.insert(0, device.clone());
    runtime
        .controllers
        .events
        .push_back(ControllerEvent::Connected(device));
    wire(&runtime.poll())
}

/// A profile file for the 8BitDo pad: its vendor and product ids, two
/// buttons bound to elements, the south one talking by default.
fn acme_pad_file() -> String {
    json!({
        "formatVersion": 1,
        "id": "acme-pad",
        "displayName": "Acme Pad",
        "controls": [
            {"id": "jump", "kind": "button", "displayName": "Jump", "symbolName": "j.circle", "element": "south"},
            {"id": "dash", "kind": "button", "displayName": "Dash", "symbolName": "d.circle", "element": "east"},
            {"id": "spare", "kind": "button", "displayName": "Spare", "symbolName": "s.circle"}
        ],
        "defaultMapping": {
            "jump": {"pushToTalk": {}},
            "dash": {"sendPrompt": {"_0": "Run the tests"}}
        },
        "match": {"vendorID": 0x2DC8, "productID": 0x6012}
    })
    .to_string()
}

fn profile<'a>(
    settings: &'a powerup_app::ipc::UiSettings,
    id: &str,
) -> &'a powerup_app::ipc::UiProfile {
    settings
        .profiles
        .iter()
        .find(|profile| profile.profile.id == id)
        .unwrap_or_else(|| panic!("{id}"))
}

#[test]
fn a_matching_profile_file_drives_the_pad_it_matches() {
    let store = temp_store("match");
    write_profile(&store, "acme.json", &acme_pad_file());
    let mut runtime = runtime_with("profiles-match", |_| {}, Some(store.clone()));
    runtime.rescan_profiles();
    connect_device(&mut runtime, eight_bitdo());

    let settings = runtime.settings(Vec::new());
    let acme = profile(&settings, "acme-pad");
    assert!(acme.in_use, "the file is the pad's profile now");
    assert_eq!(
        acme.reason.as_deref(),
        Some("Matched acme.json by vendor ID 11720 (0x2DC8) and product ID 24594 (0x6012)")
    );
    assert!(!profile(&settings, "generic-gamepad").in_use);
    assert_eq!(profile(&settings, "generic-gamepad").reason, None);
    let menu = settings
        .pad_profile
        .clone()
        .unwrap_or_else(|| panic!("a menu"));
    assert_eq!(menu.device, PAD8);
    assert_eq!(menu.profile, "acme-pad");
    assert_eq!(menu.picked, None, "Automatic");
    let choices: Vec<&str> = menu.choices.iter().map(|c| c.id.as_str()).collect();
    assert_eq!(
        choices,
        ["dualsense", "xbox", "generic-gamepad", "acme-pad"]
    );
    assert_eq!(
        plugin(&runtime.plugins(), "profile:acme-pad").source,
        "Profiles folder · acme.json"
    );

    // The adapter says button-1 (the generic pad's south button): it is
    // the file's Jump, whose default is push-to-talk.
    let began = press(&mut runtime, PAD8, "button-1", true);
    assert!(
        began
            .iter()
            .any(|event| event["type"] == "voice" && event["voice"]["mode"] == "send"),
        "{began:?}"
    );
    press(&mut runtime, PAD8, "button-1", false);
    assert!(runtime.take_job().is_some(), "the release ends the capture");

    // An element the file doesn't bind reaches nothing.
    let unbound = press(&mut runtime, PAD8, "button-4", true);
    assert!(
        !unbound.iter().any(|event| event["type"] == "voice"),
        "{unbound:?}"
    );

    // The chip still names the pad as the adapter saw it.
    assert_eq!(chip(&runtime)["isDualSense"], false);
    let _ = std::fs::remove_dir_all(&store.root);
}

#[test]
fn a_profile_picked_by_hand_wins_and_is_saved() {
    let store = temp_store("pick");
    write_profile(&store, "acme.json", &acme_pad_file());
    let mut runtime = runtime_with("profiles-pick", |_| {}, Some(store.clone()));
    runtime.rescan_profiles();
    connect_device(&mut runtime, eight_bitdo());

    let events = command(
        &mut runtime,
        json!({"type": "setControllerProfile", "device": PAD8, "profile": "generic-gamepad"}),
    );
    assert!(
        events.contains(&json!({"type": "settingsChanged"})),
        "{events:?}"
    );
    assert_eq!(
        runtime
            .config()
            .controller_profiles
            .get(PAD8)
            .map(String::as_str),
        Some("generic-gamepad")
    );
    let saved = std::fs::read_to_string(store.root.join("config.json")).unwrap_or_default();
    assert!(saved.contains("controllerProfiles"), "{saved}");
    let settings = runtime.settings(Vec::new());
    assert!(profile(&settings, "generic-gamepad").in_use);
    assert_eq!(
        profile(&settings, "generic-gamepad").reason.as_deref(),
        Some("Picked by hand")
    );
    assert_eq!(
        settings.pad_profile.and_then(|menu| menu.picked).as_deref(),
        Some("generic-gamepad")
    );

    // The pick follows the controller's id across a reconnect.
    disconnect(&mut runtime, PAD8);
    connect_device(&mut runtime, eight_bitdo());
    assert!(profile(&runtime.settings(Vec::new()), "generic-gamepad").in_use);

    // Back to Automatic: the match applies again.
    command(
        &mut runtime,
        json!({"type": "setControllerProfile", "device": PAD8, "profile": null}),
    );
    assert!(runtime.config().controller_profiles.is_empty());
    assert!(profile(&runtime.settings(Vec::new()), "acme-pad").in_use);
    let _ = std::fs::remove_dir_all(&store.root);
}

#[test]
fn a_rescan_that_changes_the_pads_profile_ends_its_hold() {
    let store = temp_store("rescan-hold");
    let mut runtime = runtime_with("profiles-rescan-hold", |_| {}, Some(store.clone()));
    runtime.rescan_profiles();
    connect_device(&mut runtime, eight_bitdo());
    assert!(profile(&runtime.settings(Vec::new()), "generic-gamepad").in_use);
    // The generic pad's Right Trigger talks by default.
    press(&mut runtime, PAD8, "right-trigger", true);
    assert_eq!(runtime.snapshot().status.status, "listening");

    write_profile(&store, "acme.json", &acme_pad_file());
    command(&mut runtime, json!({"type": "rescanProfiles"}));
    assert!(
        runtime.take_job().is_some(),
        "the hold ends and keeps its words, as on a slot change"
    );
    assert_ne!(runtime.snapshot().status.status, "listening");
    assert!(profile(&runtime.settings(Vec::new()), "acme-pad").in_use);
    // The trigger's late release is harmless.
    press(&mut runtime, PAD8, "right-trigger", false);
    assert!(runtime.take_job().is_none());
    let _ = std::fs::remove_dir_all(&store.root);
}

#[test]
fn a_rescan_that_moves_the_files_elements_ends_its_hold() {
    let store = temp_store("rescan-elements");
    write_profile(&store, "acme.json", &acme_pad_file());
    let mut runtime = runtime_with("profiles-rescan-elements", |_| {}, Some(store.clone()));
    runtime.rescan_profiles();
    connect_device(&mut runtime, eight_bitdo());
    // South is the file's Jump, which talks.
    press(&mut runtime, PAD8, "button-1", true);
    assert_eq!(runtime.snapshot().status.status, "listening");

    // The same profile id, with south and east swapped: south is Dash now.
    let swapped = acme_pad_file()
        .replace("\"element\":\"south\"", "\"element\":\"tmp\"")
        .replace("\"element\":\"east\"", "\"element\":\"south\"")
        .replace("\"element\":\"tmp\"", "\"element\":\"east\"");
    assert_ne!(swapped, acme_pad_file());
    write_profile(&store, "acme.json", &swapped);
    command(&mut runtime, json!({"type": "rescanProfiles"}));
    assert!(profile(&runtime.settings(Vec::new()), "acme-pad").in_use);
    let job = runtime
        .take_job()
        .unwrap_or_else(|| panic!("the hold ends and keeps its words, as on a profile change"));
    assert_ne!(runtime.snapshot().status.status, "listening");
    runtime.transcribed(job.mode, Ok(String::new()));
    // South's late release now reaches Dash, and is harmless.
    press(&mut runtime, PAD8, "button-1", false);
    assert!(runtime.take_job().is_none());

    // A rescan that changes nothing leaves a new hold alone.
    press(&mut runtime, PAD8, "button-2", true);
    assert_eq!(runtime.snapshot().status.status, "listening");
    command(&mut runtime, json!({"type": "rescanProfiles"}));
    assert_eq!(runtime.snapshot().status.status, "listening");
    press(&mut runtime, PAD8, "button-2", false);
    assert!(runtime.take_job().is_some(), "east is the file's Jump now");
    let _ = std::fs::remove_dir_all(&store.root);
}

#[test]
fn a_file_turned_off_keeps_the_pad_using_it_until_it_reconnects() {
    let store = temp_store("off");
    write_profile(&store, "acme.json", &acme_pad_file());
    let mut runtime = runtime_with("profiles-off", |_| {}, Some(store.clone()));
    runtime.rescan_profiles();
    connect_device(&mut runtime, eight_bitdo());
    command(
        &mut runtime,
        json!({"type": "setPlugin", "key": "profile:acme-pad", "enabled": false}),
    );
    assert!(
        profile(&runtime.settings(Vec::new()), "acme-pad").in_use,
        "a controller in use keeps working (DESIGN v2.28 D)"
    );
    command(&mut runtime, json!({"type": "rescanProfiles"}));
    assert!(profile(&runtime.settings(Vec::new()), "acme-pad").in_use);

    disconnect(&mut runtime, PAD8);
    connect_device(&mut runtime, eight_bitdo());
    let settings = runtime.settings(Vec::new());
    assert!(profile(&settings, "generic-gamepad").in_use);
    assert_eq!(
        profile(&settings, "generic-gamepad").reason.as_deref(),
        Some("Built in for this kind of controller")
    );
    let choices: Vec<String> = settings
        .pad_profile
        .map(|menu| menu.choices.into_iter().map(|c| c.id).collect())
        .unwrap_or_default();
    assert!(!choices.contains(&String::from("acme-pad")), "{choices:?}");
    let _ = std::fs::remove_dir_all(&store.root);
}

// MARK: Media keys (DESIGN v2.62)

fn media_keys(ids: &[String]) -> Vec<&str> {
    ids.iter()
        .filter(|id| id.starts_with("media-keys/"))
        .map(String::as_str)
        .collect()
}

fn session(kind: &str, desktop: &str, portal: bool) -> powerup_platform_linux::Session {
    powerup_platform_linux::Session {
        xdg_session_type: Some(kind.to_owned()),
        xdg_current_desktop: Some(desktop.to_owned()),
        global_shortcuts_portal: portal,
        remote_desktop_portal: portal,
        ..Default::default()
    }
}

fn linux_prefs(name: &str) -> PathBuf {
    std::env::temp_dir().join(format!("powerup-media-{name}-{}.json", std::process::id()))
}

fn turn_media_keys(runtime: &mut Test, on: bool) -> Vec<Value> {
    command(
        runtime,
        json!({"type": "updateSettings", "changes": [{"key": "mediaKeysEnabled", "value": on}]}),
    )
}

fn map_media(runtime: &mut Test, control: &str, kind: &str) -> Vec<Value> {
    command(
        runtime,
        json!({"type": "setAction", "profile": "media-keys", "control": control,
               "action": {"kind": kind}}),
    )
}

#[test]
fn only_mapped_media_keys_are_wanted_and_the_set_follows_settings() {
    let mut runtime = runtime("media-wanted", |_| {});
    assert!(
        media_keys(&runtime.shortcut_keys()).is_empty(),
        "off by default"
    );
    let on = turn_media_keys(&mut runtime, true);
    assert!(on.iter().any(|event| event["type"] == "settingsChanged"));
    assert!(runtime.config().media_keys_enabled, "saved to the config");
    assert!(runtime.settings(Vec::new()).values.media_keys_enabled);
    assert!(
        media_keys(&runtime.shortcut_keys()).is_empty(),
        "on with nothing mapped: the default layout binds nothing, so nothing is taken"
    );
    let mapped = map_media(&mut runtime, "play-pause", "pushToTalk");
    assert!(
        mapped
            .iter()
            .any(|event| event["type"] == "settingsChanged"),
        "a mapping change is a settings change, so the shell registers again"
    );
    assert_eq!(
        media_keys(&runtime.shortcut_keys()),
        ["media-keys/play-pause"]
    );
    map_media(&mut runtime, "mute", "reject");
    assert_eq!(
        media_keys(&runtime.shortcut_keys()),
        ["media-keys/play-pause", "media-keys/mute"],
        "profile order"
    );
    map_media(&mut runtime, "mute", "none");
    assert_eq!(
        media_keys(&runtime.shortcut_keys()),
        ["media-keys/play-pause"],
        "set back to None: given back to the other apps"
    );
    let reset = command(
        &mut runtime,
        json!({"type": "resetMapping", "profile": "media-keys"}),
    );
    assert!(reset.iter().any(|event| event["type"] == "settingsChanged"));
    assert!(media_keys(&runtime.shortcut_keys()).is_empty());
    map_media(&mut runtime, "volume-up", "approve");
    turn_media_keys(&mut runtime, false);
    assert!(
        media_keys(&runtime.shortcut_keys()).is_empty(),
        "off: none, mapped or not"
    );
}

#[test]
fn the_keyboard_and_media_keys_are_wanted_apart() {
    let mut runtime = runtime("media-both", |config| config.keyboard_keys_enabled = true);
    turn_media_keys(&mut runtime, true);
    map_media(&mut runtime, "next-track", "interrupt");
    let wanted = runtime.shortcut_keys();
    assert_eq!(wanted.len(), 13, "{wanted:?}");
    assert_eq!(wanted[0], "keyboard/f13");
    assert_eq!(wanted[11], "keyboard/f24");
    assert_eq!(wanted[12], "media-keys/next-track");
    command(
        &mut runtime,
        json!({"type": "updateSettings", "changes": [{"key": "keyboardKeysEnabled", "value": false}]}),
    );
    assert_eq!(
        runtime.shortcut_keys(),
        ["media-keys/next-track"],
        "the keyboard off leaves the media key held"
    );
}

#[test]
fn a_media_key_holds_to_talk_beside_the_slot() {
    let mut runtime = runtime("media-hold", |config| {
        powerup_app::runtime::set_action(
            config,
            "media-keys",
            "play-pause",
            powerup_core::action::Action::PushToTalk,
        );
    });
    connect(&mut runtime, FIRST);
    assert!(
        runtime.media_key_event("play-pause", true).is_empty(),
        "off: ignored"
    );
    turn_media_keys(&mut runtime, true);
    assert!(
        runtime.media_key_event("f13", true).is_empty(),
        "not a media key"
    );
    let began = wire(&runtime.media_key_event("play-pause", true));
    assert!(
        began
            .iter()
            .any(|event| event["type"] == "voice" && event["voice"]["mode"] == "send"),
        "{began:?}"
    );
    press(&mut runtime, FIRST, "r2", false);
    disconnect(&mut runtime, FIRST);
    connect(&mut runtime, SECOND);
    assert!(
        runtime.take_job().is_none(),
        "a pad's release, leaving or coming never ends a media key's hold"
    );
    assert!(
        runtime.media_key_event("next-track", false).is_empty(),
        "an unmapped key's release isn't the holder's"
    );
    assert!(runtime.take_job().is_none());
    runtime.media_key_event("play-pause", false);
    assert!(
        runtime.take_job().is_some(),
        "the key's own release ends it"
    );
}

#[test]
fn a_media_key_in_test_mode_is_reported_and_kept_when_a_pad_leaves() {
    let mut runtime = runtime("media-test", |config| {
        config.media_keys_enabled = true;
        powerup_app::runtime::set_action(
            config,
            "media-keys",
            "play-pause",
            powerup_core::action::Action::PushToTalk,
        );
    });
    connect(&mut runtime, FIRST);
    command(&mut runtime, json!({"type": "setTestMode", "on": true}));
    assert!(
        runtime.media_key_event("volume-up", true).is_empty(),
        "an unmapped key isn't taken, so test mode never hears it"
    );
    press(&mut runtime, FIRST, "cross", true);
    let began = wire(&runtime.media_key_event("play-pause", true));
    let report = &test_reports(&began)[0];
    assert_eq!(report["owner"], "media-keys/play-pause");
    assert_eq!(
        report["last"],
        json!({"profile": "media-keys", "control": "play-pause", "phase": "began",
               "action": {"kind": "pushToTalk"}, "effect": "beginCapture", "mode": "send"})
    );
    assert!(ran(&began).is_empty(), "reported, never run");
    let left = disconnect(&mut runtime, FIRST);
    assert_eq!(
        test_reports(&left)[0]["down"],
        json!(["media-keys/play-pause"]),
        "the pad's controls are up; the media key is still down"
    );
    assert_eq!(test_reports(&left)[0]["owner"], "media-keys/play-pause");
    let ended = wire(&runtime.media_key_event("play-pause", false));
    assert_eq!(test_reports(&ended)[0]["last"]["effect"], "endCapture");
    assert!(runtime.take_job().is_none());
}

#[test]
fn media_keys_are_unavailable_on_wayland_and_with_no_display() {
    let mut runtime = runtime("media-linux", |config| {
        config.media_keys_enabled = true;
        powerup_app::runtime::set_action(
            config,
            "media-keys",
            "play-pause",
            powerup_core::action::Action::Approve,
        );
    });
    let media_plugin = |runtime: &Test| {
        runtime
            .plugins()
            .into_iter()
            .find(|plugin| plugin.id == "media-keys")
            .unwrap_or_else(|| panic!("media keys"))
    };
    assert!(runtime.media_keys_available(), "no Linux session: Windows");
    assert_eq!(media_plugin(&runtime).state, "on");
    runtime.set_linux(linux_prefs("x11"), session("x11", "XFCE", false));
    assert!(runtime.media_keys_available(), "X11 grabs");
    assert_eq!(media_plugin(&runtime).state, "on");
    assert_eq!(runtime.shortcut_keys(), ["media-keys/play-pause"]);
    let linux =
        serde_json::to_value(runtime.settings(Vec::new()).linux).unwrap_or_else(|e| panic!("{e}"));
    assert_eq!(linux["mediaKeys"], "x11Grabs");
    for (name, session) in [
        ("Sway", session("wayland", "sway", false)),
        ("GNOME with the portal", session("wayland", "GNOME", true)),
        ("no display", powerup_platform_linux::Session::default()),
    ] {
        runtime.set_linux(linux_prefs("wayland"), session);
        assert!(!runtime.media_keys_available(), "{name}");
        let plugin = media_plugin(&runtime);
        assert_eq!(plugin.state, "unavailable", "{name}");
        assert_eq!(
            plugin.problem.as_deref(),
            Some("this desktop doesn't let apps take the media keys."),
            "{name}"
        );
        assert!(
            media_keys(&runtime.shortcut_keys()).is_empty(),
            "{name}: mapped and on, still nothing is taken"
        );
        assert!(
            runtime.media_key_event("play-pause", true).is_empty(),
            "{name}"
        );
        assert!(
            runtime.config().media_keys_enabled,
            "{name}: the saved setting is left as it is"
        );
        let linux = serde_json::to_value(runtime.settings(Vec::new()).linux)
            .unwrap_or_else(|e| panic!("{e}"));
        assert_eq!(linux["mediaKeys"], "unavailable", "{name}");
    }
}

#[test]
fn keys_another_app_holds_show_in_settings_once() {
    let mut runtime = runtime("media-taken", |_| {});
    assert!(runtime.settings(Vec::new()).keys_taken.is_empty());
    let first = wire(&runtime.set_keys_taken(vec![String::from("media-keys/play-pause")]));
    assert_eq!(first, [json!({"type": "settingsChanged"})]);
    assert_eq!(
        runtime.settings(Vec::new()).keys_taken,
        ["media-keys/play-pause"]
    );
    let json = serde_json::to_value(runtime.settings(Vec::new())).unwrap_or_else(|e| panic!("{e}"));
    assert_eq!(json["keysTaken"], json!(["media-keys/play-pause"]));
    assert!(
        runtime
            .set_keys_taken(vec![String::from("media-keys/play-pause")])
            .is_empty(),
        "the same set again: nothing, so a key that stays taken can't loop"
    );
    assert_eq!(
        wire(&runtime.set_keys_taken(Vec::new())),
        [json!({"type": "settingsChanged"})],
        "freed"
    );
}

#[test]
fn the_media_keys_buttons_tab_follows_its_toggle() {
    let mut runtime = runtime("media-tab", |_| {});
    let media = |runtime: &mut Test| {
        runtime
            .settings(Vec::new())
            .profiles
            .into_iter()
            .find(|profile| profile.profile.id == "media-keys")
            .unwrap_or_else(|| panic!("media keys"))
    };
    let tab = media(&mut runtime);
    assert!(tab.off);
    assert!(!tab.in_use);
    assert_eq!(tab.source, "builtIn");
    assert!(tab.mapping.values().all(|action| action.kind == "none"));
    assert_eq!(
        tab.picture,
        powerup_core::picture::built_in_picture("media-keys"),
        "the core's six-key picture"
    );
    assert_eq!(tab.picture.map(|picture| picture.controls.len()), Some(6));
    turn_media_keys(&mut runtime, true);
    assert!(!media(&mut runtime).off);
}

fn battery(runtime: &mut Test, device: &str, level: f64, charging: bool) -> Vec<Value> {
    runtime
        .controllers
        .events
        .push_back(ControllerEvent::Battery {
            device: device.to_owned(),
            level,
            charging,
        });
    wire(&runtime.poll())
}

#[test]
fn a_battery_report_reaches_the_controller_chip() {
    let mut runtime = runtime("battery", |_| {});
    connect(&mut runtime, FIRST);
    assert_eq!(chip(&runtime)["battery"], Value::Null, "not reported yet");
    assert_eq!(chip(&runtime)["charging"], false);

    assert_eq!(chip(&runtime)["wired"], false);
    let events = battery(&mut runtime, FIRST, 0.55, true);
    let status = events
        .iter()
        .find(|event| event["type"] == "status")
        .unwrap_or_else(|| panic!("a battery report updates the status: {events:?}"));
    assert_eq!(status["status"]["controller"]["battery"], 0.55);
    assert_eq!(status["status"]["controller"]["charging"], true);
    assert_eq!(status["status"]["controller"]["wired"], false);

    // Another pad's battery never shows on the slot's chip (ADR 0013):
    // the newest pad takes the slot under Automatic.
    connect(&mut runtime, SECOND);
    assert_eq!(chip(&runtime)["name"], "DualSense 2");
    assert_eq!(chip(&runtime)["battery"], Value::Null);
    battery(&mut runtime, FIRST, 0.05, false);
    assert_eq!(chip(&runtime)["battery"], Value::Null);
    disconnect(&mut runtime, SECOND);
    assert_eq!(chip(&runtime)["name"], "DualSense");
    assert_eq!(
        chip(&runtime)["battery"],
        0.05,
        "the first pad's own reading"
    );

    // Gone and back: the old reading is not shown again.
    disconnect(&mut runtime, FIRST);
    assert_eq!(chip(&runtime)["battery"], Value::Null);
    connect(&mut runtime, FIRST);
    assert_eq!(
        chip(&runtime)["battery"],
        Value::Null,
        "cleared on disconnect"
    );
    assert_eq!(chip(&runtime)["charging"], false);
}

fn wired(runtime: &mut Test, device: &str) -> Vec<Value> {
    runtime
        .controllers
        .events
        .push_back(ControllerEvent::Wired {
            device: device.to_owned(),
        });
    wire(&runtime.poll())
}

#[test]
fn a_wired_pad_says_wired_on_the_controller_chip() {
    // DESIGN v2.70 D: an XInput pad on a cable has no battery reading.
    let mut runtime = runtime("wired", |_| {});
    connect(&mut runtime, FIRST);
    let events = wired(&mut runtime, FIRST);
    let status = events
        .iter()
        .find(|event| event["type"] == "status")
        .unwrap_or_else(|| panic!("wired updates the status: {events:?}"));
    assert_eq!(status["status"]["controller"]["wired"], true);
    assert_eq!(status["status"]["controller"]["battery"], Value::Null);
    assert_eq!(status["status"]["controller"]["charging"], false);

    // Unplugged: a reading replaces wired, and wired a reading.
    battery(&mut runtime, FIRST, 0.65, false);
    assert_eq!(chip(&runtime)["wired"], false);
    assert_eq!(chip(&runtime)["battery"], 0.65);
    wired(&mut runtime, FIRST);
    assert_eq!(chip(&runtime)["wired"], true);
    assert_eq!(chip(&runtime)["battery"], Value::Null);

    // Another pad's wired never shows on the slot's chip (ADR 0013).
    connect(&mut runtime, SECOND);
    assert_eq!(chip(&runtime)["name"], "DualSense 2");
    assert_eq!(chip(&runtime)["wired"], false);
    wired(&mut runtime, FIRST);
    assert_eq!(chip(&runtime)["wired"], false);
    disconnect(&mut runtime, SECOND);
    assert_eq!(chip(&runtime)["wired"], true, "the first pad's own state");

    // Gone and back: wired is not shown again until it is reported.
    disconnect(&mut runtime, FIRST);
    assert_eq!(chip(&runtime)["wired"], false);
    connect(&mut runtime, FIRST);
    assert_eq!(chip(&runtime)["wired"], false);
    assert_eq!(chip(&runtime)["battery"], Value::Null);
}

#[test]
fn a_link_is_taken_once_and_only_a_web_address() {
    let mut runtime = runtime("open-link", |_| {});
    let opened = [
        "https://example.com/",
        "http://example.com:8080/a/b?c=d#e",
        "https://xn--bcher-kva.example/path%20with%20space",
        "https://en.wikipedia.org/wiki/The_Hitchhiker's_Guide",
        "https://[::1]:3000/",
        "https://example.com/?q=`id`",
        "https://localhost",
    ];
    for url in opened {
        let events = command(&mut runtime, json!({"type": "openLink", "url": url}));
        assert!(events.is_empty(), "{url}: no event, no activity line");
        assert_eq!(runtime.take_link().as_deref(), Some(url));
        assert_eq!(runtime.take_link(), None, "{url}: taken once");
    }
    let long = format!("https://example.com/{}", "a".repeat(2048));
    let refused = [
        "javascript:alert(1)",
        "file:///etc/passwd",
        "mailto:someone@example.com",
        "data:text/html,hi",
        "ftp://example.com/",
        "HTTPS://example.com/",
        "https://",
        "https:///path",
        "https://:443/",
        "https://user:secret@example.com/",
        "https://example.com/a b",
        "https://example.com/\"quoted\"",
        "https://example.com/<tag>",
        "https://example.com/a\\b",
        "https://bücher.example/",
        "https://example.com/\n",
        "//example.com/",
        "example.com",
        "",
        long.as_str(),
    ];
    assert_eq!(runtime.snapshot().activity.len(), 0);
    for url in refused {
        let events = command(&mut runtime, json!({"type": "openLink", "url": url}));
        assert!(events.is_empty(), "{url:?}: dropped without a word");
        assert_eq!(
            runtime.take_link(),
            None,
            "{url:?} never reaches the opener"
        );
    }
    assert_eq!(
        runtime.snapshot().activity.len(),
        0,
        "a link records no activity line"
    );
}

#[test]
fn a_link_that_fails_to_open_is_a_notice() {
    let mut runtime = runtime("open-link-failed", |_| {});
    let events = wire(&runtime.link_failed(String::from("no browser answered")));
    assert_eq!(
        events,
        [json!({"type": "notice", "text": "Couldn't open the link: no browser answered"})]
    );
}

fn mic(uid: &str) -> AudioDevice {
    AudioDevice {
        uid: uid.to_owned(),
        name: format!("Mic {uid}"),
        is_default: false,
    }
}

/// The window reads Settings on every change since DESIGN v2.72, so the
/// microphones are listed at the first build and at each new meter lease
/// (the Devices drawer opening), never per build (Linux runs `pactl`
/// twice for a listing).
#[test]
fn the_microphones_are_listed_once_and_again_on_a_new_meter_lease() {
    let mut runtime = runtime("inputs-cached", |_| {});
    runtime.audio.devices = vec![mic("a")];
    let uids = |runtime: &mut Test| -> Vec<String> {
        runtime
            .settings(Vec::new())
            .inputs
            .into_iter()
            .map(|input| input.uid)
            .collect()
    };
    assert_eq!(uids(&mut runtime), ["a"], "the first build lists them");
    runtime.audio.devices = vec![mic("a"), mic("b")];
    assert_eq!(
        uids(&mut runtime),
        ["a"],
        "a later build reads the list it has"
    );

    let opened = command(&mut runtime, json!({"type": "meterInput", "on": true}));
    assert!(
        opened
            .iter()
            .any(|event| event["type"] == "settingsChanged"),
        "a new lease lists them again and says the list changed: {opened:?}"
    );
    assert_eq!(uids(&mut runtime), ["a", "b"]);

    runtime.audio.devices = vec![mic("c")];
    let renewed = command(&mut runtime, json!({"type": "meterInput", "on": true}));
    assert!(
        renewed
            .iter()
            .all(|event| event["type"] != "settingsChanged"),
        "a renewal lists nothing: {renewed:?}"
    );
    assert_eq!(uids(&mut runtime), ["a", "b"]);

    command(&mut runtime, json!({"type": "meterInput", "on": false}));
    runtime.audio.devices = vec![mic("a"), mic("b")];
    let same = command(&mut runtime, json!({"type": "meterInput", "on": true}));
    assert!(
        same.iter().all(|event| event["type"] != "settingsChanged"),
        "an unchanged list is no change: {same:?}"
    );
}

/// Each connected controller names the profile it uses, so a device chip
/// can show one that is connected but not in the slot (DESIGN v2.72 A).
#[test]
fn each_controller_choice_names_its_profile() {
    const XBOX: &str = "xbox/Xbox Wireless Controller";
    let mut runtime = runtime("choice-profile", |_| {});
    connect(&mut runtime, FIRST);
    connect_device(
        &mut runtime,
        ConnectedDevice {
            id: XBOX.to_owned(),
            profile_id: String::from("xbox"),
            display_name: String::from("Xbox Wireless Controller"),
            ..Default::default()
        },
    );
    let rows = runtime.settings(Vec::new()).controllers;
    let row = |id: &str| {
        rows.iter()
            .find(|row| row.id == id)
            .unwrap_or_else(|| panic!("{id} is listed: {rows:?}"))
    };
    let (slot, other) = if row(FIRST).active {
        (row(FIRST), row(XBOX))
    } else {
        (row(XBOX), row(FIRST))
    };
    assert!(
        slot.active && !other.active,
        "one pad is in the slot: {rows:?}"
    );
    assert!(other.connected, "the other is connected: {rows:?}");
    assert_eq!(row(FIRST).profile.as_deref(), Some("dualsense"));
    assert_eq!(
        row(XBOX).profile.as_deref(),
        Some("xbox"),
        "the pad that may be out of the slot names its own profile"
    );
}

/// A first listing that fails serves no microphones; it isn't tried again
/// per build, and the next meter lease that lists them tells the window
/// (DESIGN v2.72 H.3).
#[test]
fn a_failed_first_microphone_listing_is_retried_by_a_new_meter_lease() {
    let mut runtime = runtime("inputs-first-fails", |_| {});
    runtime.audio.fail_devices = Some(String::from("pactl is not running"));
    runtime.audio.devices = vec![mic("a")];
    let uids = |runtime: &mut Test| -> Vec<String> {
        runtime
            .settings(Vec::new())
            .inputs
            .into_iter()
            .map(|input| input.uid)
            .collect()
    };
    assert!(
        uids(&mut runtime).is_empty(),
        "a failed listing serves none"
    );

    runtime.audio.fail_devices = None;
    assert!(
        uids(&mut runtime).is_empty(),
        "a later build doesn't list them again"
    );

    let opened = command(&mut runtime, json!({"type": "meterInput", "on": true}));
    assert!(
        opened
            .iter()
            .any(|event| event["type"] == "settingsChanged"),
        "the lease's listing differs from the empty list served: {opened:?}"
    );
    assert_eq!(uids(&mut runtime), ["a"]);

    command(&mut runtime, json!({"type": "meterInput", "on": false}));
    runtime.audio.fail_devices = Some(String::from("pactl went away"));
    let failed = command(&mut runtime, json!({"type": "meterInput", "on": true}));
    assert!(
        failed
            .iter()
            .all(|event| event["type"] != "settingsChanged"),
        "a failed listing keeps the list: {failed:?}"
    );
    assert_eq!(uids(&mut runtime), ["a"]);
}
