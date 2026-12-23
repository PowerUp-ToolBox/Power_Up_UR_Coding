//! PowerUp's developer harness for the Windows adapters (spec #102): drives
//! them from the command line until the app exists. Not shipped.
//!
//!     powerup-dev devices     microphones, speakers and game controllers
//!     powerup-dev help        this list
//!
//! Printing controller events, a capture, typing and speaking come with
//! their adapters (#165 to #170).

use std::process::ExitCode;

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

fn main() -> ExitCode {
    match std::env::args().nth(1).as_deref() {
        Some("devices") => devices(),
        None | Some("help" | "--help" | "-h") => {
            println!("powerup-dev devices   list microphones, speakers and game controllers");
            ExitCode::SUCCESS
        }
        Some(other) => {
            eprintln!("Unknown command {other:?}; try `powerup-dev help`.");
            ExitCode::FAILURE
        }
    }
}
