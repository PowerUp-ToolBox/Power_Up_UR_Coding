//! The Windows platform adapters (spec #102, DESIGN v2.30).
//!
//! Every adapter trait of `powerup_core::platform` has a Windows type here.
//! For now each is a stub that answers `PlatformError::Unsupported`, so the
//! app (3.2) can be wired against the real names while the spikes pick the
//! stacks: S4 the controller stack, S5 the speech engine, S6 native hooks.
//! [`devices`] already lists what the machine has, for the developer
//! harness (`powerup-dev`).

pub mod devices;
mod stubs;

pub use stubs::{
    WindowsAudioInput, WindowsControllers, WindowsHookHost, WindowsInjector, WindowsModels,
    WindowsProcesses, WindowsRecognizer, WindowsSockets, WindowsSynthesizer,
};
