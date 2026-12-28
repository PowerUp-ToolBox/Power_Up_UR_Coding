//! PowerUp for Windows and Linux: the Tauri v2 app's Rust side (spec #103,
//! ADR 0007, DESIGN v2.37). The window is a web view that reaches the core
//! only through the typed IPC of [`ipc`]; [`runtime`] carries out the
//! core's session effects over the host OS's platform adapters; [`store`]
//! keeps the config and transcripts in the macOS app's formats; [`remote`]
//! delivers remote mode's text and keys (DESIGN v2.56); [`readback`] is
//! the hook relay and the listener that reads Claude Code's status back
//! on Windows and Linux (DESIGN v2.58); [`summary`] runs spoken
//! summaries' one-shot `claude -p` (DESIGN v2.65).

pub mod devices;
pub mod ipc;
pub mod readback;
pub mod remote;
pub mod runtime;
pub mod store;
pub mod summary;
pub mod voice;
