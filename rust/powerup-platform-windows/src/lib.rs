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
pub mod injector;
mod stubs;

pub use controllers::WindowsControllers;
pub use injector::WindowsInjector;
pub use stubs::{
    WindowsAudioInput, WindowsHookHost, WindowsModels, WindowsProcesses, WindowsRecognizer,
    WindowsSockets, WindowsSynthesizer,
};
