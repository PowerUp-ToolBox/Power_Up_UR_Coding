//! The Linux platform adapters (spec #104, DESIGN v2.43).
//!
//! Linux is the one system where the same feature can be possible, gated
//! by the desktop's consent, or impossible, depending on the session (ADR
//! 0009). [`probe`] decides which, as a pure function of the session and
//! the portals it offers, with a shared fixture
//! (`Tests/Fixtures/linux/probe.json`) that the Linux guide's matrix is
//! checked against.

mod controllers;
pub mod evdev;
mod injector;
pub mod portal;
pub mod prefs;
pub mod probe;
pub mod sysfs;
pub mod uinput;
pub mod xkeys;

pub use controllers::LinuxControllers;
pub use injector::X11Injector;
pub use portal::PortalInjector;
pub use prefs::LinuxPrefs;
pub use probe::{probe, Capabilities, Desktop, KeysPath, Session, SessionType, TypingPath};
pub use uinput::UinputInjector;
