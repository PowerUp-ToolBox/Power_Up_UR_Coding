//! PowerUp's developer harness for the Windows adapters (spec #102): drives
//! them from the command line until the app exists. Not shipped.
//!
//!     powerup-dev devices          microphones, speakers and game controllers
//!     powerup-dev controller [s]   every control of every pad, for s seconds
//!                                  (default 60), with the app's slot, hold
//!                                  and light rules
//!     powerup-dev help             this list
//!
//! A capture, typing and speaking come with their adapters (#166 to #170).

use std::process::ExitCode;
use std::time::{Duration, Instant};

use powerup_core::hold::{HoldEffect, HoldState};
use powerup_core::intent::ControlPhase;
use powerup_core::mapping::{default_mapping, resolve_action_or_default, DeviceMappings};
use powerup_core::platform::drive::{rumble_active, show_status};
use powerup_core::platform::{ControllerEvent, ControllerHost};
use powerup_core::profile::DUALSENSE_PROFILE_ID;
use powerup_core::slots::{select_active_controller, ConnectedController};
use powerup_core::status::AppStatus;
use powerup_platform_windows::WindowsControllers;

use powerup_platform_windows::devices::{
    audio_inputs, audio_outputs, game_controllers, likely_profile,
};

fn print_audio(
    title: &str,
    list: powerup_core::platform::PlatformResult<Vec<powerup_core::platform::AudioDevice>>,
) -> bool {
    println!("{title}:");
    match list {
        Ok(devices) if devices.is_empty() => println!("  (none)"),
        Ok(devices) => {
            for device in devices {
                let default = if device.is_default { "  [default]" } else { "" };
                println!("  {}  {}{default}", device.uid, device.name);
            }
        }
        Err(error) => {
            println!("  {error}");
            return false;
        }
    }
    true
}

fn devices() -> ExitCode {
    let mut ok = print_audio("Microphones", audio_inputs());
    ok &= print_audio("Speakers", audio_outputs());
    println!("Game controllers:");
    match game_controllers() {
        Ok(pads) if pads.is_empty() => println!("  (none)"),
        Ok(pads) => {
            for pad in pads {
                println!(
                    "  {:04x}:{:04x}  {}  (profile {})\n    {}",
                    pad.vendor_id,
                    pad.product_id,
                    if pad.name.is_empty() {
                        "(no name)"
                    } else {
                        &pad.name
                    },
                    likely_profile(pad.vendor_id, pad.product_id),
                    pad.path
                );
            }
        }
        Err(error) => {
            println!("  {error}");
            ok = false;
        }
    }
    if ok {
        ExitCode::SUCCESS
    } else {
        ExitCode::FAILURE
    }
}

/// The controller in the slot (Automatic: the most recent connection).
fn active(host: &dyn ControllerHost) -> Option<String> {
    let connected: Vec<ConnectedController> = host
        .connected()
        .into_iter()
        .map(|device| ConnectedController {
            id: device.id,
            profile_id: device.profile_id,
            display_name: device.display_name,
        })
        .collect();
    select_active_controller(&connected, None).map(|controller| controller.id.clone())
}

/// Every control of every pad, as the app would treat it: the pad in the
/// slot drives the hold rule with the default layout, its light follows the
/// status and it rumbles when push-to-talk starts; any other pad is
/// printed as inert. A real capture is #169's; here the status just
/// changes.
fn controller(seconds: u64) -> ExitCode {
    let mut host = WindowsControllers::new();
    let mut mappings = DeviceMappings::new();
    mappings.insert(DUALSENSE_PROFILE_ID.to_owned(), default_mapping());
    let mut hold = HoldState::default();
    let mut status = AppStatus::NoController;
    let mut slot: Option<String> = None;
    let deadline = Instant::now() + Duration::from_secs(seconds);
    println!("Press buttons on any pad; {seconds}s. Ctrl-C ends it early.");
    while Instant::now() < deadline {
        for event in host.poll() {
            match event {
                ControllerEvent::Connected(device) => {
                    println!(
                        "connected     {}  ({}, profile {})",
                        device.id, device.display_name, device.profile_id
                    )
                }
                ControllerEvent::Disconnected { id } => println!("disconnected  {id}"),
                ControllerEvent::Battery {
                    device,
                    level,
                    charging,
                } => {
                    println!(
                        "battery       {device}  {:.0}%{}",
                        level * 100.0,
                        if charging { " charging" } else { "" }
                    )
                }
                ControllerEvent::Control {
                    device,
                    control,
                    pressed,
                } => {
                    let verb = if pressed { "pressed " } else { "released" };
                    if slot.as_deref() != Some(device.as_str()) {
                        println!("{verb}      {device}  {control}   (not in the slot: inert)");
                        continue;
                    }
                    let profile = host
                        .connected()
                        .into_iter()
                        .find(|pad| pad.id == device)
                        .map(|pad| pad.profile_id)
                        .unwrap_or_default();
                    let action = resolve_action_or_default(&mappings, &profile, &control);
                    let phase = if pressed {
                        ControlPhase::Began
                    } else {
                        ControlPhase::Ended
                    };
                    let step = hold.step(&action, &control, phase, false);
                    hold = step.state;
                    println!("{verb}      {device}  {control}   → {}", step.effect.name());
                    match step.effect {
                        HoldEffect::BeginCapture(_) => {
                            status = AppStatus::Listening;
                            rumble_active(&mut host, slot.as_deref(), 0.5, 0.05, true);
                        }
                        HoldEffect::EndCapture | HoldEffect::CancelCapture => {
                            status = AppStatus::Idle
                        }
                        HoldEffect::Deliver(intent) => {
                            println!("              intent {}", intent.name())
                        }
                        HoldEffect::Ignore => {}
                    }
                }
            }
        }
        let now_active = active(&host);
        if now_active != slot {
            if slot.is_some() {
                // The slot's pad left or changed: a held capture ends.
                hold = hold.release_all().state;
            }
            slot = now_active;
            println!("slot          {}", slot.as_deref().unwrap_or("(empty)"));
        }
        status = match (&slot, status) {
            (None, _) => AppStatus::NoController,
            (Some(_), AppStatus::NoController) => AppStatus::Idle,
            (Some(_), other) => other,
        };
        show_status(&mut host, slot.as_deref(), status, true);
        std::thread::sleep(Duration::from_millis(8));
    }
    ExitCode::SUCCESS
}

fn main() -> ExitCode {
    match std::env::args().nth(1).as_deref() {
        Some("devices") => devices(),
        Some("controller") => {
            let seconds = std::env::args()
                .nth(2)
                .and_then(|text| text.parse().ok())
                .unwrap_or(60);
            controller(seconds)
        }
        None | Some("help" | "--help" | "-h") => {
            println!(
                "powerup-dev devices          list microphones, speakers and game controllers"
            );
            println!(
                "powerup-dev controller [s]   show every control of every pad for s seconds (60)"
            );
            ExitCode::SUCCESS
        }
        Some(other) => {
            eprintln!("Unknown command {other:?}; try `powerup-dev help`.");
            ExitCode::FAILURE
        }
    }
}
