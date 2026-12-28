//! The Linux developer harness (spec #104).
//!
//! - `powerup-linux-dev probe` prints what the capability probe decides for
//!   this session.
//! - `powerup-linux-dev controller [s]` shows every control of every pad
//!   for `s` seconds (60), as the app would treat it: the pad in the slot
//!   drives the hold rule with the default layout, its light follows the
//!   status and it rumbles when push-to-talk starts; any other pad is
//!   printed as inert. A device the user may not open gets the doctor
//!   message.
//! - `powerup-linux-dev type [--app NAME] [--no-enter] [--uinput] TEXT`
//!   types into the focused window (or NAME's) the way the probe picks:
//!   XTEST on X11, the Remote Desktop portal on Wayland, the uinput virtual
//!   keyboard with `--uinput` (its consent), or the probe's message.

use std::process::ExitCode;
use std::time::{Duration, Instant};

use powerup_core::hold::{HoldEffect, HoldState};
use powerup_core::intent::ControlPhase;
use powerup_core::mapping::{default_mapping, resolve_action_or_default, DeviceMappings};
use powerup_core::platform::drive::{rumble_active, show_status, type_text};
use powerup_core::platform::{ControllerEvent, ControllerHost, InjectionTarget};
use powerup_core::profile::DUALSENSE_PROFILE_ID;
use powerup_core::slots::{select_active_controller, ConnectedController};
use powerup_core::status::AppStatus;
use powerup_platform_linux::probe::{detect, probe, TypingPath};
use powerup_platform_linux::{LinuxControllers, PortalInjector, UinputInjector, X11Injector};

/// Remote mode's typing, for the manual checks. Hold Ctrl while it types
/// to see that the text stays text.
fn type_into(arguments: Vec<String>) -> ExitCode {
    let mut target = InjectionTarget::Foreground;
    let mut submit = true;
    let mut uinput = false;
    let mut words = Vec::new();
    let mut arguments = arguments.into_iter();
    while let Some(argument) = arguments.next() {
        match argument.as_str() {
            "--app" => target = InjectionTarget::App(arguments.next().unwrap_or_default()),
            "--no-enter" => submit = false,
            "--uinput" => uinput = true,
            _ => words.push(argument),
        }
    }
    let text = words.join(" ");
    // A moment to switch to the window that should get it.
    if target == InjectionTarget::Foreground {
        println!("Typing in 3 seconds: focus the window that should get it.");
        std::thread::sleep(Duration::from_secs(3));
    }
    // The path the probe picks for this session (DESIGN v2.46); uinput
    // only with --uinput, its consent here.
    let session = detect(uinput);
    let answer = probe(&session);
    let result = match answer.typing {
        TypingPath::Xtest => type_text(&mut X11Injector::new(), &text, submit, &target),
        TypingPath::Portal => type_text(&mut PortalInjector::new(None), &text, submit, &target),
        TypingPath::Uinput => type_text(&mut UinputInjector::new(), &text, submit, &target),
        TypingPath::Unsupported => {
            eprintln!("{}", answer.message);
            return ExitCode::FAILURE;
        }
    };
    match result {
        Ok(()) => ExitCode::SUCCESS,
        Err(error) => {
            eprintln!("{error}");
            ExitCode::FAILURE
        }
    }
}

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

fn controller(seconds: u64) -> ExitCode {
    let mut host = LinuxControllers::new();
    let mut mappings = DeviceMappings::new();
    mappings.insert(DUALSENSE_PROFILE_ID.to_owned(), default_mapping());
    let mut hold = HoldState::default();
    let mut status = AppStatus::NoController;
    let mut slot: Option<String> = None;
    let mut problem: Option<String> = None;
    let deadline = Instant::now() + Duration::from_secs(seconds);
    println!("Press buttons on any pad; {seconds}s. Ctrl-C ends it early.");
    while Instant::now() < deadline {
        for event in host.poll() {
            match event {
                ControllerEvent::Connected(device) => println!(
                    "connected     {}  ({}, profile {})",
                    device.id, device.display_name, device.profile_id
                ),
                ControllerEvent::Disconnected { id } => println!("disconnected  {id}"),
                ControllerEvent::Wired { device } => println!("wired         {device}"),
                ControllerEvent::Battery {
                    device,
                    level,
                    charging,
                } => println!(
                    "battery       {device}  {:.0}%{}",
                    level * 100.0,
                    if charging { " charging" } else { "" }
                ),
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
        let now_problem = host.problem();
        if now_problem != problem {
            problem = now_problem;
            if let Some(text) = &problem {
                println!("problem       {text}");
            }
        }
        let now_active = active(&host);
        if now_active != slot {
            if slot.is_some() {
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
    let mut arguments = std::env::args().skip(1);
    match arguments.next().as_deref() {
        Some("probe") => {
            let answer = probe(&detect(false));
            println!(
                "session: {:?}, desktop: {:?}",
                answer.session_type, answer.desktop
            );
            println!("typing: {:?}, keys: {:?}", answer.typing, answer.keys);
            println!("{}", answer.message);
            ExitCode::SUCCESS
        }
        Some("type") => type_into(arguments.collect()),
        Some("controller") => {
            let seconds = arguments
                .next()
                .and_then(|text| text.parse().ok())
                .unwrap_or(60);
            controller(seconds)
        }
        _ => {
            eprintln!(
                "usage: powerup-linux-dev probe | controller [seconds] | type [--app NAME] [--no-enter] [--uinput] TEXT"
            );
            ExitCode::from(2)
        }
    }
}
