//! The core rules that run on top of the platform adapters, against the
//! mocks (DESIGN v2.30). CI runs these on macOS, Windows and Linux, so a
//! logic bug never waits for hardware to show up.

use powerup_core::platform::drive::{
    carry_out_listener_effects, key_plan, rumble_active, show_status, type_text, typing_plan,
};
use powerup_core::platform::mock::{
    Call, MockControllers, MockHookHost, MockInjector, MockModels, MockProcesses, MockSockets,
};
use powerup_core::platform::{
    ConnectedDevice, HookInstallerHost, InjectedKey, InjectionTarget, KeyStep, ModelInfo,
    ModelStore, PlatformError, ProcessHost, ProcessSpec,
};
use powerup_core::protocol::listener::{Listener, ListenerEffect};
use powerup_core::status::AppStatus;

fn pad(id: &str) -> ConnectedDevice {
    ConnectedDevice {
        id: id.to_owned(),
        profile_id: "dualsense".to_owned(),
        display_name: "DualSense".to_owned(),
        ..Default::default()
    }
}

#[test]
fn a_connected_device_carries_what_a_match_rule_sees() {
    use powerup_core::platform::{ControllerEvent, ControllerHost};
    use powerup_core::profile_file::DeviceIdentity;
    let identity = DeviceIdentity {
        vendor_id: Some(0x2DC8),
        product_id: Some(0x6012),
        product_category: None,
        name: "8BitDo Pro 2".to_owned(),
    };
    let device = ConnectedDevice {
        identity: identity.clone(),
        ..pad("Gamepad/8BitDo Pro 2")
    };
    let mut host = MockControllers {
        devices: vec![device.clone()],
        ..Default::default()
    };
    host.events
        .push_back(ControllerEvent::Connected(device.clone()));
    assert_eq!(host.connected()[0].identity, identity);
    assert_eq!(host.poll(), [ControllerEvent::Connected(device)]);
    assert_eq!(
        ConnectedDevice::default().identity,
        DeviceIdentity::default()
    );
}

#[test]
fn only_the_controller_in_the_slot_is_lit() {
    let mut host = MockControllers {
        devices: vec![pad("DualSense"), pad("DualSense#2")],
        ..Default::default()
    };
    show_status(&mut host, Some("DualSense#2"), AppStatus::Listening, true);
    assert_eq!(
        host.calls,
        [
            Call::Light {
                device: "DualSense".into(),
                rgb: [0.0, 0.0, 0.0]
            },
            Call::Light {
                device: "DualSense#2".into(),
                rgb: [1.0, 0.0, 0.0]
            },
        ]
    );
}

#[test]
fn an_empty_slot_leaves_every_pad_dark() {
    let mut host = MockControllers {
        devices: vec![pad("DualSense")],
        ..Default::default()
    };
    show_status(&mut host, None, AppStatus::Idle, true);
    assert_eq!(
        host.calls,
        [Call::Light {
            device: "DualSense".into(),
            rgb: [0.0, 0.0, 0.0]
        }]
    );
}

#[test]
fn a_rumble_reaches_only_the_slot_and_only_when_haptics_are_on() {
    let mut host = MockControllers::default();
    rumble_active(&mut host, Some("DualSense"), 0.5, 0.05, false);
    rumble_active(&mut host, None, 0.5, 0.05, true);
    rumble_active(&mut host, Some("DualSense"), 2.0, -1.0, true);
    assert_eq!(
        host.calls,
        [Call::Rumble {
            device: "DualSense".into(),
            intensity: 1.0,
            seconds: 0.0
        }]
    );
}

#[test]
fn typing_clears_modifiers_and_sends_one_event_per_utf16_unit() {
    // 😀 is a surrogate pair: two units, in order.
    let steps = typing_plan("hi 😀", true);
    let mut expected = vec![KeyStep::ClearModifiers { keep_shift: false }];
    expected.extend("hi 😀".encode_utf16().map(KeyStep::Unit));
    expected.push(KeyStep::Key(InjectedKey::Enter));
    expected.push(KeyStep::RestoreModifiers);
    assert_eq!(steps, expected);
    assert_eq!(
        steps.len(),
        1 + 5 + 1 + 1,
        "h, i, space and two surrogate units"
    );
}

#[test]
fn line_breaks_are_flattened_before_typing() {
    let steps = typing_plan("run\r\nthe tests", false);
    let units: Vec<u16> = steps
        .iter()
        .filter_map(|step| match step {
            KeyStep::Unit(unit) => Some(*unit),
            _ => None,
        })
        .collect();
    assert_eq!(String::from_utf16_lossy(&units), "run the tests");
    assert!(
        !steps.contains(&KeyStep::Key(InjectedKey::Enter)),
        "no Enter inside the text"
    );
}

#[test]
fn silence_types_nothing() {
    assert!(typing_plan("", true).is_empty());
    assert!(typing_plan(" \n\r ", true).is_empty());
    let mut injector = MockInjector::default();
    assert_eq!(
        type_text(&mut injector, "\n", true, &InjectionTarget::Foreground),
        Ok(())
    );
    assert!(injector.calls.is_empty());
}

#[test]
fn typing_goes_to_the_target_in_one_plan() {
    let mut injector = MockInjector::default();
    let target = InjectionTarget::App("Windows Terminal".into());
    type_text(&mut injector, "ok", true, &target).expect("typed");
    assert_eq!(
        injector.calls,
        [Call::Perform {
            steps: typing_plan("ok", true),
            target
        }]
    );
}

#[test]
fn shift_tab_presses_shift_only_when_it_is_not_held_and_keeps_a_held_one() {
    assert_eq!(
        key_plan(InjectedKey::Tab, true, false),
        [
            KeyStep::ClearModifiers { keep_shift: false },
            KeyStep::ShiftDown,
            KeyStep::Key(InjectedKey::Tab),
            KeyStep::ShiftUp,
            KeyStep::RestoreModifiers,
        ]
    );
    assert_eq!(
        key_plan(InjectedKey::Tab, true, true),
        [
            KeyStep::ClearModifiers { keep_shift: true },
            KeyStep::Key(InjectedKey::Tab),
            KeyStep::RestoreModifiers,
        ]
    );
    assert_eq!(
        key_plan(InjectedKey::Escape, false, true),
        [
            KeyStep::ClearModifiers { keep_shift: false },
            KeyStep::Key(InjectedKey::Escape),
            KeyStep::RestoreModifiers,
        ]
    );
}

#[test]
fn the_listener_policy_runs_on_a_socket_host() {
    let mut listener = Listener::new();
    let mut sockets = MockSockets::default();
    let mut app = carry_out_listener_effects(&mut sockets, listener.start(48738, "secret"));
    app.extend(carry_out_listener_effects(
        &mut sockets,
        listener.bind_ready(2),
    ));
    app.extend(carry_out_listener_effects(
        &mut sockets,
        listener.accepted(2),
    ));
    app.extend(carry_out_listener_effects(&mut sockets, listener.closed(1)));
    assert_eq!(
        sockets.calls,
        [
            Call::Listen {
                generation: 2,
                port: 48738
            },
            Call::Admit(1),
            Call::ArmDeadline {
                connection: 1,
                seconds: 15.0
            },
            Call::Cancel(1),
        ]
    );
    assert!(
        app.iter()
            .all(|effect| matches!(effect, ListenerEffect::Publish(_))),
        "only the published state is left for the app: {app:?}"
    );
}

#[test]
fn a_write_to_a_gone_child_is_an_error_not_a_signal() {
    let mut processes = MockProcesses::default();
    let spec = ProcessSpec {
        program: "claude".into(),
        arguments: vec!["-p".into()],
        working_directory: None,
        remove_environment: Vec::new(),
        environment: Vec::new(),
        through_shell: false,
    };
    let id = processes.spawn(&spec).expect("spawned");
    processes.exited.push(id);
    assert!(matches!(
        processes.write(id, b"{}\n"),
        Err(PlatformError::Failed(_))
    ));
}

#[test]
fn the_hook_host_never_touches_a_real_settings_file() {
    let mut hooks = MockHookHost::default();
    assert_eq!(hooks.read_settings(), Ok(None));
    hooks.write_settings(b"{}").expect("written");
    assert_eq!(hooks.read_settings(), Ok(Some(b"{}".to_vec())));
    assert!(hooks.settings_path().starts_with("mock"));
}

#[test]
fn a_model_download_reports_its_size() {
    let mut models = MockModels {
        models: vec![ModelInfo {
            id: "small".into(),
            bytes: 487_601_967,
            installed: false,
        }],
        ..Default::default()
    };
    assert_eq!(models.path("small"), None);
    let mut seen = Vec::new();
    models
        .download("small", &mut |done, total| seen.push((done, total)))
        .expect("downloaded");
    assert_eq!(seen, [(487_601_967, 487_601_967)]);
    assert!(models.path("small").is_some());
    assert!(models.download("large", &mut |_, _| {}).is_err());
}

#[test]
fn a_synthesizer_lists_its_speakers_and_keeps_the_one_set() {
    use powerup_core::platform::mock::MockSynthesizer;
    use powerup_core::platform::{AudioDevice, PlatformResult, SpeechSynthesizer, Voice};

    // The trait's defaults: the system default only, and nothing to set.
    struct Plain;
    impl SpeechSynthesizer for Plain {
        fn voices(&self) -> Vec<Voice> {
            Vec::new()
        }
        fn speak(&mut self, _text: &str, _voice: Option<&str>, _rate: f64) -> PlatformResult<()> {
            Ok(())
        }
        fn stop(&mut self) {}
        fn is_speaking(&self) -> bool {
            false
        }
    }
    let mut plain = Plain;
    assert_eq!(plain.outputs(), Ok(Vec::new()));
    plain.set_output(Some("usb"));
    assert_eq!(plain.outputs(), Ok(Vec::new()), "a no-op");

    let usb = AudioDevice {
        uid: "usb".to_owned(),
        name: "USB Headset".to_owned(),
        is_default: false,
    };
    let mut mock = MockSynthesizer {
        outputs: vec![usb.clone()],
        ..Default::default()
    };
    assert_eq!(mock.outputs(), Ok(vec![usb]));
    mock.set_output(Some("usb"));
    mock.set_output(None);
    assert_eq!(mock.output, None);
    assert_eq!(
        mock.calls,
        [
            Call::SetOutput {
                uid: Some("usb".to_owned())
            },
            Call::SetOutput { uid: None },
        ]
    );
    mock.fail_outputs = Some("no pactl".to_owned());
    assert_eq!(
        mock.outputs(),
        Err(PlatformError::Failed("no pactl".to_owned()))
    );
}
