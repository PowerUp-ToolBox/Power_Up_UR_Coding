//! The Windows platform adapters (spec #102, DESIGN v2.30).
//!
//! Every adapter trait of `powerup_core::platform` has a Windows type here.
//! All of them are real: controllers (#165, DESIGN v2.31), the injector
//! (#166, v2.32), hooks and sockets (#167, v2.33), processes (#168, v2.34),
//! capture, recognition and models (#169, v2.35) and speaking (#170,
//! v2.36). Several are portable, so their tests run on every OS.
//! [`shortcuts`] is what the Tauri shell needs around the Shortcuts device's
//! hot keys (#301, DESIGN v2.74 D): the chord to virtual-key mapping, the
//! menu mask, the wait for the modifiers and the session watch.
//! [`devices`] already lists what the machine has, for the developer
//! harness (`powerup-dev`).

pub mod capture;
mod controllers;
pub mod devices;
pub mod hook_relay;
pub mod hooks;
pub mod injector;
pub mod models;
pub mod processes;
pub mod shortcuts;
pub mod sockets;
pub mod speech;
pub mod tts;

pub use capture::{WindowsAudioInput, WindowsInputMeter};
pub use controllers::WindowsControllers;
pub use hooks::WindowsHookHost;
pub use injector::{foreground_is_own, WindowsInjector};
pub use models::CurlModelStore;
pub use processes::{ProcessTree, StdProcesses};
/// Child processes on Windows are the portable std host.
pub type WindowsProcesses = StdProcesses;
pub use sockets::LoopbackSockets;
/// The listener's sockets on Windows are the portable loopback host. On
/// Windows it holds the port with `SO_EXCLUSIVEADDRUSE`, so no other
/// program can bind it beside PowerUp (DESIGN v2.68).
pub type WindowsSockets = LoopbackSockets;
pub use speech::WhisperRecognizer;
pub use tts::ProcessSynthesizer;
/// Speaking on Windows is System.Speech (SAPI) through PowerShell.
pub type WindowsSynthesizer = ProcessSynthesizer;
/// Speech recognition on Windows is whisper.cpp (spike S5's engine).
pub type WindowsRecognizer = WhisperRecognizer;
/// Speech models on Windows come through the curl store.
pub type WindowsModels = CurlModelStore;
