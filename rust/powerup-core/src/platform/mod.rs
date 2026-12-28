//! The platform adapters (spec #102, DESIGN v2.30): what an OS app does for
//! the core, as traits. The core decides; an adapter only touches the
//! machine. Each adapter is named with the glossary and says which macOS
//! rule it mirrors, so a port reads its comment. The Windows and Linux
//! crates implement these; [`mock`] implements them for tests, so logic
//! tests never touch hardware; [`drive`] holds the core rules that run on
//! top of them.

pub mod acp_driver;
pub mod claude_driver;
pub mod drive;
pub mod gamepad;
pub mod mock;
pub mod resolve;
pub mod speaking;
pub mod voice;

use std::fmt;
use std::path::PathBuf;

use crate::protocol::listener::{BindError, ConnectionId};

/// Why an adapter could not do something.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum PlatformError {
    /// This OS, or this build, has no adapter for it yet.
    Unsupported(String),
    /// The OS refused or failed, with its words.
    Failed(String),
}

impl fmt::Display for PlatformError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            PlatformError::Unsupported(what) => write!(f, "Not available here yet: {what}"),
            PlatformError::Failed(detail) => write!(f, "{detail}"),
        }
    }
}

impl std::error::Error for PlatformError {}

pub type PlatformResult<T> = Result<T, PlatformError>;

// MARK: Controller

/// A connected controller as the platform reports it. `id` is stable while
/// it stays connected; `profile_id` is the built-in profile the adapter
/// gave it, one of the core's profile ids, the same on every OS (macOS:
/// `ControllerService.Pad`), and the one its `Control` events name
/// controls of. `identity` is what a profile file's match rule is checked
/// against (DESIGN v2.61): the raw name, and the vendor and product ids
/// where the adapter knows them.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct ConnectedDevice {
    pub id: String,
    pub profile_id: String,
    pub display_name: String,
    pub identity: crate::profile_file::DeviceIdentity,
}

/// What a controller adapter reports.
#[derive(Debug, Clone, PartialEq)]
pub enum ControllerEvent {
    Connected(ConnectedDevice),
    Disconnected {
        id: String,
    },
    /// A control of a device, by the profile's control id.
    Control {
        device: String,
        control: String,
        pressed: bool,
    },
    /// The battery level 0 to 1, when the stack exposes it.
    Battery {
        device: String,
        level: f64,
        charging: bool,
    },
    /// The device is on a cable and reports no battery of its own (XInput's
    /// `BATTERY_TYPE_WIRED`, DESIGN v2.70). A later `Battery` replaces it.
    Wired {
        device: String,
    },
}

/// The Controller slot's hardware (macOS: `ControllerService`). Events
/// arrive while the app is in the background (macOS sets
/// `shouldMonitorBackgroundEvents` before any controller connects).
/// Light, rumble and battery are for the controller in the slot only; the
/// slot rule is the core's ([`drive::show_status`]).
pub trait ControllerHost {
    /// The controllers connected now, most recently connected first.
    fn connected(&self) -> Vec<ConnectedDevice>;
    /// What happened since the last call.
    fn poll(&mut self) -> Vec<ControllerEvent>;
    /// Sets a device's light; each channel 0 to 1. A device without one
    /// ignores it.
    fn set_light(&mut self, device: &str, rgb: [f64; 3]);
    /// One haptic cue; a device without haptics ignores it.
    fn rumble(&mut self, device: &str, intensity: f64, seconds: f64);
}

// MARK: Audio and speech

/// A microphone or speaker the system offers.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AudioDevice {
    /// Stable across launches, stored as `audioInputUID`/`audioOutputUID`.
    pub uid: String,
    pub name: String,
    pub is_default: bool,
}

/// The Input slot (macOS: `SpeechService`'s engine tap). Capture is mono at
/// the rate asked for, from the picked device or the default one.
pub trait AudioInput {
    fn devices(&self) -> PlatformResult<Vec<AudioDevice>>;
    fn start(&mut self, device_uid: Option<&str>, sample_rate: u32) -> PlatformResult<()>;
    /// Ends the capture and hands over its samples.
    fn stop(&mut self) -> Vec<f32>;
}

/// Settings → Devices' input level meter (DESIGN v2.53; macOS:
/// `InputLevelMeter`). It opens the Input slot's microphone, from the
/// picked device or the default one, and turns each buffer into one RMS
/// value ([`voice::rms`]), then drops the samples: it never keeps,
/// transcribes or hands back audio. The runtime runs it only while the
/// Devices tab is on screen and no capture is running.
pub trait InputMeter {
    fn start(&mut self, device_uid: Option<&str>) -> PlatformResult<()>;
    /// The loudest RMS level (0 to 1) since the last call. An error when
    /// the meter isn't running or its microphone stopped.
    fn level(&mut self) -> PlatformResult<f32>;
    fn stop(&mut self);
}

/// Turns a capture into text (macOS: `SFSpeechRecognizer`; Windows: the
/// spike S5 engine). An empty transcript is not an error here: the core
/// turns it into the error cue and never types it.
pub trait SpeechRecognizer {
    fn transcribe(
        &mut self,
        samples: &[f32],
        sample_rate: u32,
        locale: &str,
    ) -> PlatformResult<String>;
}

/// A voice the synthesizer offers.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Voice {
    pub id: String,
    pub name: String,
    pub language: String,
}

/// The Output slot's voice (macOS: `TTSService`). It speaks the core's
/// normalized text in the voice the core picked for its language.
pub trait SpeechSynthesizer {
    fn voices(&self) -> Vec<Voice>;
    fn speak(&mut self, text: &str, voice: Option<&str>, rate: f64) -> PlatformResult<()>;
    fn stop(&mut self);
    fn is_speaking(&self) -> bool;
    /// The speakers this voice can route to (DESIGN v2.66 A; macOS: the
    /// Output devices in `AudioDeviceStore`). Empty means "the system
    /// default only". Listing may take a second, so the app calls it off
    /// its lock.
    fn outputs(&self) -> PlatformResult<Vec<AudioDevice>> {
        Ok(Vec::new())
    }
    /// Where the next `speak` goes (macOS
    /// `TTSService.preferredOutputDeviceID`): `None` is the system default.
    /// The runtime passes only a uid it last saw listed, else `None`
    /// (HK-045). An adapter that can't reach the uid falls back to the
    /// default itself, so a reply is never silent.
    fn set_output(&mut self, _uid: Option<&str>) {}
}

// MARK: Injector

/// A key the injector presses as itself.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum InjectedKey {
    Enter,
    Escape,
    Tab,
}

/// One step of typing ([`drive::typing_plan`]).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum KeyStep {
    /// Lift every modifier the person holds, so a held Ctrl never turns
    /// text into shortcuts (macOS: event flags cleared). `keep_shift` leaves
    /// a held Shift down, for Shift+Tab while the person holds Shift
    /// (macOS: the flags set to Shift alone).
    ClearModifiers {
        keep_shift: bool,
    },
    /// Put back what the clear lifted.
    RestoreModifiers,
    /// One UTF-16 unit as a Unicode key event; a surrogate pair is two
    /// steps in order, never split across a send.
    Unit(u16),
    Key(InjectedKey),
    /// Shift held around the next key, for Shift+Tab; left out when Shift
    /// is already physically down.
    ShiftDown,
    ShiftUp,
}

/// Where typed keys go (macOS: `RemoteControlService` targets).
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum InjectionTarget {
    /// Whatever window is in front.
    Foreground,
    /// A named app or terminal window, brought forward first.
    App(String),
}

/// Remote mode's keystrokes (macOS: `RemoteControlService`). It carries out
/// a plan the core made; it never decides what to type.
pub trait Injector {
    fn perform(&mut self, steps: &[KeyStep], target: &InjectionTarget) -> PlatformResult<()>;
    /// Whether Shift is physically down now.
    fn shift_held(&self) -> bool;
}

// MARK: Processes

/// A child process to start (macOS: `ClaudeService`, `ACPAdapter`).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ProcessSpec {
    pub program: PathBuf,
    pub arguments: Vec<String>,
    pub working_directory: Option<PathBuf>,
    /// Taken out of the inherited environment before `environment` is
    /// applied (DESIGN v2.67 A): the ACP agent's Claude-nesting markers
    /// (HK-127). On Windows a name matches in any casing, as Windows
    /// compares names (`std`'s `env_remove` does so there).
    pub remove_environment: Vec<String>,
    /// Added to the inherited environment.
    pub environment: Vec<(String, String)>,
    /// Start it through the command interpreter (Windows npm shims).
    pub through_shell: bool,
}

pub type ProcessId = u64;

/// What a child process did.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ProcessEvent {
    Stdout {
        process: ProcessId,
        bytes: Vec<u8>,
    },
    Stderr {
        process: ProcessId,
        bytes: Vec<u8>,
    },
    Exited {
        process: ProcessId,
        code: Option<i32>,
    },
}

impl ProcessEvent {
    /// The process it is about, so a runtime with two drivers on one host
    /// hands it to the one that owns that process (DESIGN v2.67 F).
    pub fn process(&self) -> ProcessId {
        match self {
            ProcessEvent::Stdout { process, .. }
            | ProcessEvent::Stderr { process, .. }
            | ProcessEvent::Exited { process, .. } => *process,
        }
    }
}

/// The harness's subprocess (macOS: `Process` with pipes). Stdout and
/// stderr are drained at once so neither fills; a write to a child that
/// is gone is an error, never a signal (no SIGPIPE).
pub trait ProcessHost {
    /// Where a program is found: the path, then the platform's usual
    /// install places (the npm global shim, the local install).
    fn resolve(&self, program: &str) -> Option<PathBuf>;
    fn spawn(&mut self, spec: &ProcessSpec) -> PlatformResult<ProcessId>;
    fn write(&mut self, process: ProcessId, bytes: &[u8]) -> PlatformResult<()>;
    /// Closes the child's stdin, so a CLI reading it sees the end.
    fn close_stdin(&mut self, process: ProcessId);
    fn terminate(&mut self, process: ProcessId);
    /// What every process of this host did since the last call. A poll
    /// drains them all: two drivers sharing one host must poll it once and
    /// hand each event to the driver that owns its process (HK-445).
    fn poll(&mut self) -> Vec<ProcessEvent>;
}

// MARK: Sockets

/// What the loopback sockets reported, for the listener's policy.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum SocketEvent {
    Ready {
        generation: u64,
    },
    /// The bind failed; a taken port is [`BindError::AddressInUse`], which
    /// the policy retries.
    Failed {
        generation: u64,
        error: BindError,
    },
    /// A retry the policy scheduled is due.
    RetryFired {
        generation: u64,
    },
    Accepted {
        generation: u64,
    },
    Received {
        connection: ConnectionId,
        bytes: Vec<u8>,
    },
    EndOfStream {
        connection: ConnectionId,
    },
    Closed {
        connection: ConnectionId,
    },
    DeadlineFired {
        connection: ConnectionId,
    },
}

/// The listener's sockets and timers on 127.0.0.1 (macOS:
/// `RemoteListener` with NWListener). It carries out the policy's effects
/// ([`drive::carry_out_listener_effects`]) and reports what happened.
pub trait SocketHost {
    fn listen(&mut self, generation: u64, port: u16);
    fn stop_listening(&mut self);
    fn admit(&mut self, connection: ConnectionId);
    fn refuse(&mut self);
    fn send(&mut self, connection: ConnectionId, bytes: &[u8]);
    /// Close after what was sent is flushed.
    fn close(&mut self, connection: ConnectionId);
    fn cancel(&mut self, connection: ConnectionId);
    fn arm_deadline(&mut self, connection: ConnectionId, seconds: f64);
    fn schedule_retry(&mut self, generation: u64, seconds: f64);
    fn poll(&mut self) -> Vec<SocketEvent>;
}

// MARK: Hooks and models

/// Claude Code's settings file and the relay command hooks call (macOS:
/// `HookInstaller`). The merge is the core's; the relay reads stdin, exits
/// at once and posts from a detached child, so a session never waits.
pub trait HookInstallerHost {
    fn settings_path(&self) -> PathBuf;
    /// The file's bytes, or `None` when there is none yet.
    fn read_settings(&self) -> PlatformResult<Option<Vec<u8>>>;
    fn write_settings(&mut self, bytes: &[u8]) -> PlatformResult<()>;
    /// The command a hook runs to reach the listener.
    fn relay_command(&self) -> String;
}

/// A speech model the platform can fetch.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ModelInfo {
    pub id: String,
    pub bytes: u64,
    pub installed: bool,
}

/// Speech models in the app's data directory. A download is only ever the
/// person's action, with the size shown first and progress reported.
pub trait ModelStore {
    fn models(&self) -> Vec<ModelInfo>;
    fn download(&mut self, id: &str, progress: &mut dyn FnMut(u64, u64))
        -> PlatformResult<PathBuf>;
    fn path(&self, id: &str) -> Option<PathBuf>;
}
