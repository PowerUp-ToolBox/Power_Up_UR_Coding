//! The Windows platform adapters (spec #102, DESIGN v2.30).
//!
//! Every adapter trait of `powerup_core::platform` has a Windows type here.
//! The controller adapter is real (#165, DESIGN v2.31): DualSense pads over
//! raw HID, Xbox pads over XInput. The rest are stubs that answer
//! `PlatformError::Unsupported` until their tickets land, so the app (3.2)
//! can be wired against the real names.
//! [`devices`] already lists what the machine has, for the developer
//! harness (`powerup-dev`).

mod controllers;
pub mod devices;
pub mod hook_relay;
pub mod hooks;
pub mod injector;
pub mod processes;
pub mod sockets;
mod stubs;

pub use controllers::WindowsControllers;
pub use hooks::WindowsHookHost;
pub use injector::WindowsInjector;
pub use processes::StdProcesses;
/// Child processes on Windows are the portable std host.
pub type WindowsProcesses = StdProcesses;
pub use sockets::LoopbackSockets;
/// The listener's sockets on Windows are the portable loopback host.
pub type WindowsSockets = LoopbackSockets;
pub use stubs::{WindowsAudioInput, WindowsModels, WindowsRecognizer, WindowsSynthesizer};
