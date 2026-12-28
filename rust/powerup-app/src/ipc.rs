//! The typed IPC vocabulary between the web view and the app's Rust side
//! (spec #103, DESIGN v2.37). Commands come in through one Tauri command,
//! `command`; events go out as the `ui-event` event; `snapshot` returns the
//! whole state for a first render. The web view has no other way in: it
//! opens no socket (the page's CSP has no `connect-src` beyond IPC).
//!
//! Commands mirror the core's intent vocabulary by its Swift case names
//! (`Intent::name`), so a front end, a protocol client and a fixture name
//! an intent the same way. Events mirror what the session's effects change
//! on screen.

use std::collections::BTreeMap;

use powerup_core::action::Action;
use powerup_core::intent::{Intent, VoiceCaptureMode};
use powerup_core::picture::ProfilePicture;
use powerup_core::profile::DeviceProfile;
use powerup_core::session::PendingPermission;
use powerup_core::transcript::TranscriptKind;
use serde::{Deserialize, Serialize};

/// What the web view asks for.
#[derive(Debug, Clone, PartialEq, Deserialize)]
#[serde(tag = "type", rename_all = "camelCase")]
pub enum UiCommand {
    /// A core intent by its Swift case name (`sendPrompt`, `approve`,
    /// `newSession` …); `text` is `sendPrompt`'s prompt.
    Intent {
        name: String,
        #[serde(default)]
        text: Option<String>,
    },
    /// The permission banner's Allow (`true`) or Deny (`false`).
    AnswerPermission { allow: bool },
    /// Run in this project folder.
    AdoptProject { path: String },
    /// The mic button and Ctrl+D (`draft`: into the prompt box) or
    /// Ctrl+Shift+D (`send`: sent when it stops): start a capture, or stop
    /// the one running whatever its mode (macOS `toggleVoiceCapture`).
    ToggleVoice { mode: VoiceMode },
    /// Settings changes, applied in order and saved once (#174).
    UpdateSettings { changes: Vec<Setting> },
    /// Settings → Voice's Test Voice: a sample in the chosen voice.
    TestVoice,
    /// Settings → Voice: fetch a speech model (only ever the person's
    /// action; the size is shown first).
    DownloadModel { id: String },
    /// A Send Draft press (the pad's) found the prompt box empty: the
    /// error cue, as macOS `sendDraft` gives it.
    NothingToSend,
    /// The button editor: bind one control of one profile (#175).
    SetAction {
        profile: String,
        control: String,
        action: UiAction,
    },
    /// The button editor's Reset to Defaults for one profile.
    ResetMapping { profile: String },
    /// Linux: the uinput virtual keyboard, on only after its consent text
    /// (DESIGN v2.46).
    SetUinput { on: bool },
    /// Settings → Plugins: turn a plugin on or off by its key
    /// (`profile:xbox`, `harness:acp:opencode`).
    SetPlugin { key: String, enabled: bool },
    /// Settings → Devices' input level meter, as a lease (DESIGN v2.53):
    /// `on` runs it for a few seconds and is renewed every second while
    /// the tab is on screen; `off` stops it at once.
    MeterInput { on: bool },
    /// Settings → Devices' Play Test Sound: a fixed phrase through the
    /// reply route.
    TestSpeaker,
    /// Settings → Devices' Open Bluetooth Settings.
    OpenBluetoothSettings,
    /// The button editor's Test buttons (DESIGN v2.55): while on, presses
    /// are reported as `testMode` events and never run.
    SetTestMode { on: bool },
    /// Settings → Where Input Goes was opened, or Check cmux again
    /// pressed: look for cmux and its workspaces again (DESIGN v2.56).
    RefreshRemote,
    /// Settings → Where Input Goes → Claude Code Hooks' Install Claude
    /// Code Hooks (DESIGN v2.58): the only command that writes Claude
    /// Code's settings file, with Remove Hooks.
    InstallHooks,
    /// Settings → Where Input Goes → Claude Code Hooks' Remove Hooks:
    /// only PowerUp's entries go.
    RemoveHooks,
    /// Settings → Where Input Goes → Claude Code Hooks' Remove From Old
    /// Folder (DESIGN v2.71 F): PowerUp's entries leave the old settings
    /// file only.
    RemoveOldHooks,
    /// Settings → Plugins' Rescan: read the profiles folder again (DESIGN
    /// v2.60).
    RescanProfiles,
    /// Settings → Plugins' Show Folder: the profiles folder, made if
    /// missing, opened by the system (DESIGN v2.60).
    ShowProfilesFolder,
    /// The button editor's Profile for this controller (DESIGN v2.61): the
    /// profile picked by hand for the controller with this device id, or
    /// null for Automatic.
    SetControllerProfile {
        device: String,
        #[serde(default)]
        profile: Option<String>,
    },
    /// Settings → Devices → Registered Devices (DESIGN v2.63 E): whether a
    /// registered device's profile may start the microphone. Remove sends
    /// `trusted: false` for one that isn't connected.
    SetDeviceTrust { profile: String, trusted: bool },
    /// A link clicked in the Last reply card (DESIGN v2.64 C): the web
    /// view's serialized `http:`/`https:` address, for the system's
    /// default browser. The runtime checks it again.
    OpenLink { url: String },
    /// The Shortcuts device (ADR 0020, DESIGN v2.74 E): Record Shortcut or
    /// Record Again started (`id` the shortcut recorded again, none for a
    /// new one) or ended. While on, no shortcut is held, so the window
    /// hears the chord.
    SetShortcutRecording {
        on: bool,
        #[serde(default)]
        id: Option<String>,
    },
    /// The chord the window heard while recording a new shortcut: the
    /// modifier names (`ctrl`, `alt`, `shift`, `meta`) and the key's
    /// `KeyboardEvent.code`. The core checks it; a refusal keeps recording on.
    AddShortcut { modifiers: Vec<String>, key: String },
    /// Record Again: a new chord for the shortcut `id`, keeping its id,
    /// name and action.
    RerecordShortcut {
        id: String,
        modifiers: Vec<String>,
        key: String,
    },
    /// The card's Name field; blank or null clears it.
    RenameShortcut {
        id: String,
        #[serde(default)]
        name: Option<String>,
    },
    /// Remove Shortcut: the shortcut and its action.
    RemoveShortcut { id: String },
    /// Ask Again after the desktop's dialog was declined (Wayland).
    AskShortcutsAgain,
}

/// One row of Settings → Plugins: the core's inventory entry (DESIGN
/// v2.28) as the window shows it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct UiPlugin {
    /// `profile` or `harness`.
    pub kind: &'static str,
    pub id: String,
    /// What a toggle writes to `disabledPlugins`.
    pub key: String,
    pub display_name: String,
    /// "Built in", "Profiles folder · <file>" or the connection.
    pub source: String,
    /// `on`, `off`, `unavailable` or `failed`.
    pub state: &'static str,
    /// Why it can't be turned on: unavailable here, or its file failed.
    pub problem: Option<String>,
}

/// Linux: what this session allows (the capability probe) and the uinput
/// consent, for Settings → Where Input Goes and Devices.
#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct UiLinux {
    #[serde(flatten)]
    pub capabilities: powerup_platform_linux::Capabilities,
    pub uinput_consented: bool,
    pub consent_text: &'static str,
}

/// A mapped action as the editor shows it: the config's case name
/// (`approve`, `sendPrompt` …) and Send Prompt's text.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct UiAction {
    pub kind: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub text: Option<String>,
}

impl UiAction {
    pub fn from_core(action: &Action) -> UiAction {
        UiAction {
            kind: action.wire_name().to_owned(),
            text: match action {
                Action::SendPrompt(text) => Some(text.clone()),
                _ => None,
            },
        }
    }

    /// The core's action, read as the config reads one; `None` for a case
    /// this build doesn't know.
    pub fn core(&self) -> Option<Action> {
        let payload = match (&*self.kind, &self.text) {
            ("sendPrompt", text) => serde_json::json!({ "_0": text.clone().unwrap_or_default() }),
            _ => serde_json::json!({}),
        };
        Action::from_wire(&serde_json::json!({ self.kind.clone(): payload }))
    }
}

/// One profile in the button editor: its controls and what each does.
#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct UiProfile {
    #[serde(flatten)]
    pub profile: DeviceProfile,
    /// Each control's action, the stored mapping or the profile's defaults.
    pub mapping: BTreeMap<String, UiAction>,
    /// The controller in the slot has this profile.
    pub in_use: bool,
    /// An input source that is turned off (the keyboard profile until its
    /// keys are on, the media keys until theirs are, DESIGN v2.62 D).
    pub off: bool,
    /// The profile drawn as plain shapes (DESIGN v2.54), or null when it has
    /// none: the editor then shows the list.
    pub picture: Option<ProfilePicture>,
    /// `builtIn`, `file` for one from the profiles folder (DESIGN v2.60),
    /// or `registered` for a connected registered device's (DESIGN v2.63).
    pub source: &'static str,
    /// Why the gamepad in the slot uses this profile (DESIGN v2.61): set
    /// only on the profile in use by a gamepad.
    pub reason: Option<String>,
}

/// The button editor's Profile for this controller menu (DESIGN v2.61),
/// for the gamepad in the slot.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct UiPadProfile {
    /// The controller's device id, which a pick is stored under.
    pub device: String,
    /// The profile it uses now.
    pub profile: String,
    /// The profile picked by hand; null is Automatic.
    pub picked: Option<String>,
    /// What can be picked, after Automatic: the gamepad built-ins, then
    /// each profile file with element bindings that is on (and the one in
    /// use, even if off).
    pub choices: Vec<UiProfileChoice>,
}

/// One profile a controller can be given by hand.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct UiProfileChoice {
    pub id: String,
    pub display_name: String,
}

/// The button editor's test mode (DESIGN v2.55): the test hold's owner,
/// the hold-control ids down now (a pad's raw id, `keyboard/<key>` for a
/// key), sorted, and the last press reported.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Default)]
#[serde(rename_all = "camelCase")]
pub struct UiTestMode {
    pub owner: Option<String>,
    pub down: Vec<String>,
    pub last: Option<UiPress>,
}

/// One press or release test mode reported: what it would have done.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct UiPress {
    /// The profile and its control as the button editor names them (a
    /// key's own id, not its hold id).
    pub profile: String,
    pub control: String,
    /// `began` or `ended`.
    pub phase: &'static str,
    pub action: UiAction,
    /// The hold rule's effect (`HoldEffect::name`): `beginCapture`,
    /// `endCapture`, `cancelCapture`, `deliver` or `ignore`.
    pub effect: &'static str,
    /// A `beginCapture`'s mode.
    pub mode: Option<VoiceMode>,
}

/// One setting the Settings window changes, by its config key. A value
/// outside the setting's choices is ignored, as a hand-edited config
/// value is.
#[derive(Debug, Clone, PartialEq, Deserialize)]
#[serde(tag = "key", content = "value", rename_all = "camelCase")]
pub enum Setting {
    HarnessKind(String),
    /// The ACP agent (DESIGN v2.67 G): one of the core's `ACP_AGENTS`.
    AcpAgent(String),
    /// The custom ACP agent's command line, stored as typed.
    AcpCustomCommand(String),
    Model(String),
    Effort(String),
    ModelCycle(Vec<String>),
    PermissionMode(String),
    ClaudePath(Option<String>),
    /// The Controller slot's pin; `None` is Automatic.
    ControllerDeviceId(Option<String>),
    AudioInputUid(Option<String>),
    AudioOutputUid(Option<String>),
    TtsEnabled(bool),
    /// Spoken summaries (DESIGN v2.65): a long reply is summarized by a
    /// fast model before it is spoken. Off by default: each one is a model
    /// call.
    SpeakSummaries(bool),
    TtsVoiceId(Option<String>),
    TtsRate(f32),
    MaxSpokenChars(i64),
    LocaleId(String),
    HapticsEnabled(bool),
    LightEnabled(bool),
    /// The keyboard profile's F13–F24 keys as global shortcuts (off by
    /// default: while on, other apps stop seeing those keys).
    KeyboardKeysEnabled(bool),
    /// The media-keys profile (DESIGN v2.62): off by default; while on, a
    /// media key given an action is taken from every other app.
    MediaKeysEnabled(bool),
    /// The Shortcuts switch (DESIGN v2.74 A): on by default; off holds no
    /// shortcut, so other apps get those keys.
    KeyboardShortcutsEnabled(bool),
    ControlMode(String),
    RemoteTargetKind(String),
    RemoteAutoSubmit(bool),
    /// The app target: on Windows and Linux a window's program name or
    /// part of its title (DESIGN v2.56); blank is none.
    RemoteAppBundleId(Option<String>),
    /// The pinned cmux workspace ref; `None` is Automatic (the one cmux
    /// has selected).
    RemoteCmuxWorkspace(Option<String>),
    /// The read-back listener's port, stored as given (macOS); one outside
    /// 1024...65535 listens on the default (DESIGN v2.58).
    ListenerPort(i64),
    /// The Claude Code settings folder the hooks go into (DESIGN v2.71 F):
    /// an absolute folder, or `None` (blank too) for Claude Code's home
    /// folder. A folder that isn't absolute is refused, never stored.
    ClaudeConfigDir(Option<String>),
}

/// Where a capture's words go.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize, Serialize)]
#[serde(rename_all = "camelCase")]
pub enum VoiceMode {
    Draft,
    Send,
}

impl VoiceMode {
    pub fn core(self) -> VoiceCaptureMode {
        match self {
            VoiceMode::Draft => VoiceCaptureMode::Draft,
            VoiceMode::Send => VoiceCaptureMode::Send,
        }
    }

    pub fn from_core(mode: VoiceCaptureMode) -> VoiceMode {
        match mode {
            VoiceCaptureMode::Draft => VoiceMode::Draft,
            VoiceCaptureMode::Send => VoiceMode::Send,
        }
    }
}

/// The microphone's state, for the mic button and the push-to-talk banner.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Default)]
#[serde(rename_all = "camelCase")]
pub struct UiVoice {
    /// The capture running now, if any.
    pub mode: Option<VoiceMode>,
    /// A finished capture is being turned into text.
    pub transcribing: bool,
}

/// The intents a command may name: the ones the session runs, by their
/// Swift case names, and the Last reply card's Replay and Stop (DESIGN
/// v2.59), which the runtime carries out as it does for the pad. The voice
/// and window intents are other commands (`toggleVoice`) or none.
pub fn intent_from_command(name: &str, text: Option<&str>) -> Option<Intent> {
    Some(match name {
        "sendPrompt" => Intent::SendPrompt(text?.to_owned()),
        "replayLastReply" => Intent::ReplayLastReply,
        "stopSpeaking" => Intent::StopSpeaking,
        "approve" => Intent::Approve,
        "reject" => Intent::Reject,
        "interrupt" => Intent::Interrupt,
        "newSession" => Intent::NewSession,
        "cycleModel" => Intent::CycleModel,
        "cycleEffort" => Intent::CycleEffort,
        "cyclePermissionMode" => Intent::CyclePermissionMode,
        // The tray's Speak Replies item sends it.
        "toggleTTS" => Intent::ToggleTts,
        _ => return None,
    })
}

/// One transcript entry. The window doesn't draw them since DESIGN v2.59;
/// the events stay, pinned by `tests/ipc.rs`.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct UiEntry {
    pub id: String,
    /// `user`, `assistant`, `tool`, `system` or `error`.
    pub kind: &'static str,
    pub text: String,
    /// Seconds since 1970.
    pub date: f64,
}

impl UiEntry {
    pub fn kind_of(kind: TranscriptKind) -> &'static str {
        kind.name()
    }
}

/// The header's state.
#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct UiStatus {
    /// The status pill (`AppStatus::name`): `noController`, `idle`,
    /// `listening`, `thinking`, `speaking`.
    pub status: &'static str,
    /// `stopped`, `starting`, `ready`, `working`.
    pub harness_state: &'static str,
    /// The model chip (`model_chip_label`).
    pub model: String,
    pub effort: String,
    pub permission_mode: String,
    /// `builtin` or `remote`.
    pub control_mode: String,
    pub session_id: Option<String>,
    /// The session's cost so far in dollars, meaningful when
    /// `reports_cost_usd` (the cost chip, DESIGN v2.39).
    pub cost_usd: f64,
    /// Whether the harness reports dollars (built-in Claude does); when
    /// not, the chip falls back to `total_tokens`, else hides.
    pub reports_cost_usd: bool,
    pub total_tokens: u64,
    pub project_dir: Option<String>,
    /// `claude` or `acp`, and the ACP agent setting (the mode chip).
    pub harness_kind: String,
    pub acp_agent: String,
    /// The remote target (`cmux`, `app`, `frontmost`), its pinned cmux
    /// workspace and its app, for the mode chip.
    pub remote_target_kind: String,
    pub remote_workspace: Option<String>,
    pub remote_app: Option<String>,
    /// The controller chip.
    pub controller: UiController,
    /// The read-back focus chip's name (remote mode, a focus set): the
    /// focused session's folder (DESIGN v2.58).
    pub remote_focus: Option<String>,
    /// Spoken replies on: the Last reply card's caption (DESIGN v2.59).
    pub tts_enabled: bool,
}

/// The controller chip's state. Until controllers reach this app (#175)
/// the slot is always empty.
#[derive(Debug, Clone, Default, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct UiController {
    pub name: Option<String>,
    pub connected: bool,
    pub is_dual_sense: bool,
    /// Why the slot is empty when a pinned controller is away (HK-047).
    pub pinned_away_note: Option<String>,
    /// The battery, 0 to 1, when the controller reports it.
    pub battery: Option<f64>,
    pub charging: bool,
    /// On a cable with no battery reading of its own (XInput's wired pads,
    /// DESIGN v2.70 D); `battery` is null then.
    pub wired: bool,
}

/// The Settings window's state: the values it edits and the choices it
/// offers (#174).
#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct UiSettings {
    pub values: UiSettingValues,
    /// The Controller picker: Automatic first (the window adds it), then
    /// each connected controller, and a pinned one that is away.
    pub controllers: Vec<UiControllerChoice>,
    /// The controller adapter's doctor message: a device the user may not
    /// open (Linux, pointing at the udev rule).
    pub controller_problem: Option<String>,
    /// The Input picker's microphones.
    pub inputs: Vec<UiAudioChoice>,
    /// The Output picker's speakers; empty when the system offers no choice
    /// (the system default is always there).
    pub outputs: Vec<UiAudioChoice>,
    pub voices: Vec<UiVoiceChoice>,
    pub models: Vec<UiModel>,
    /// A model download running now.
    pub download: Option<UiDownload>,
    /// The gamepad profiles the button editor edits, DualSense first.
    pub profiles: Vec<UiProfile>,
    /// The gamepad in the slot's profile menu; null when the slot is empty.
    pub pad_profile: Option<UiPadProfile>,
    /// Linux only: what this session allows.
    pub linux: Option<UiLinux>,
    /// Settings → Plugins, in the core's order.
    pub plugins: Vec<UiPlugin>,
    /// `windows`, `linux` or `macos`, for the pairing steps.
    pub platform: &'static str,
    /// Open Bluetooth Settings works here (Windows; Linux with a known
    /// panel installed).
    pub can_open_bluetooth: bool,
    /// Why Open Bluetooth Settings last failed.
    pub bluetooth_problem: Option<String>,
    /// Why Play Test Sound last failed.
    pub speaker_problem: Option<String>,
    /// Settings → Plugins' profiles folder (DESIGN v2.60): its path (null
    /// with no store), whether Show Folder works here, and why it last
    /// failed.
    pub profiles_folder: Option<String>,
    pub can_show_profiles_folder: bool,
    pub profiles_folder_problem: Option<String>,
    /// The keys PowerUp wanted and couldn't take, because another app or
    /// the desktop holds them, as hold owner ids (`media-keys/play-pause`,
    /// `keyboard/f13`; DESIGN v2.62 B).
    pub keys_taken: Vec<String>,
    /// Settings → Devices → Registered Devices (DESIGN v2.63 E): the
    /// connected ones by profile id, then the trusted ones not connected.
    pub registered_devices: Vec<UiRegisteredDevice>,
    /// Settings → Where Input Goes: which target kinds work here, and cmux
    /// as last checked (DESIGN v2.56).
    pub remote: UiRemote,
    /// The Shortcuts device (ADR 0020, DESIGN v2.74).
    pub shortcuts: UiShortcuts,
}

/// The Shortcuts device's state for the editor and Settings → Devices.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct UiShortcuts {
    /// Shortcuts can work here: not a Wayland desktop without the
    /// GlobalShortcuts portal.
    pub available: bool,
    /// The Shortcuts switch (`keyboardShortcutsEnabled`).
    pub enabled: bool,
    /// Recording now: the id recorded again, or `""` for a new one.
    pub recording: Option<String>,
    /// At most this many (the core's `MAX_SHORTCUTS`).
    pub max: usize,
    /// In recording order.
    pub items: Vec<UiShortcut>,
}

/// One recorded shortcut.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct UiShortcut {
    pub id: String,
    pub name: Option<String>,
    /// The chord as this OS labels it (`Ctrl+Alt+P`).
    pub label: String,
    /// The name, else the label.
    pub display_name: String,
    pub modifiers: Vec<String>,
    pub key: String,
    /// Its claim word (`notMapped`, `off`, `pending`, `on`, `taken` …;
    /// DESIGN v2.74 G); `pending` while held with no report yet.
    pub claim: String,
    /// The trigger the desktop chose (Wayland), when it said.
    pub trigger: Option<String>,
    /// It has an action other than None.
    pub mapped: bool,
}

/// One row of Settings → Devices → Registered Devices.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct UiRegisteredDevice {
    pub profile_id: String,
    pub name: String,
    /// A protocol client has it registered now.
    pub connected: bool,
    /// Its profile may start the microphone (`trustedDeviceProfiles`).
    pub trusted: bool,
}

/// Settings → Where Input Goes' remote state (DESIGN v2.56).
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct UiRemote {
    /// `cmux`, `app` and `frontmost`, in the order Settings offers them.
    pub targets: Vec<UiRemoteTarget>,
    pub cmux: UiRemoteCmux,
    /// Read-back (DESIGN v2.58), shown in Settings → Where Input Goes →
    /// Claude Code Hooks and Settings → Plugins → Local Listener.
    pub read_back: UiReadBack,
}

/// Read-back: the listener (Settings → Plugins → Local Listener) and
/// Claude Code's hooks (Settings → Where Input Goes → Claude Code Hooks)
/// (DESIGN v2.58, v2.72 G). Read when Settings is built, never per poll.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct UiReadBack {
    /// Read-back runs here (Windows and Linux).
    pub supported: bool,
    /// The listener's bind is ready.
    pub listening: bool,
    /// Why it isn't listening (`ListenerProblem::message`).
    pub problem: Option<String>,
    /// The port it listens on (the sanitized setting).
    pub port: u16,
    /// `notInstalled`, `installed`, `outOfDate` or `unknown` (the file
    /// couldn't be read, or this program's path can't be registered).
    pub hooks: &'static str,
    /// Claude Code's settings file that Install edits.
    pub settings_path: Option<String>,
    /// What each hook runs.
    pub hook_command: Option<String>,
    /// Why the last Install or Remove failed, or why it can't run.
    pub error: Option<String>,
    /// What the last Install or Remove did.
    pub notice: Option<String>,
    /// The listener token a protocol client says hello with (DESIGN v2.63
    /// E), shown read-only; null when there is none.
    pub token: Option<String>,
    /// The chosen Claude Code settings folder (DESIGN v2.71 E); null is
    /// the default.
    pub settings_folder: Option<String>,
    /// The default folder: Claude Code's home folder.
    pub default_folder: Option<String>,
    /// `CLAUDE_CONFIG_DIR` as this process sees it, only as a hint; null
    /// when it isn't set.
    pub env_hint: Option<String>,
    /// An old settings file that still registers PowerUp's hooks.
    pub previous_settings_path: Option<String>,
    /// Why the stored folder isn't used (it isn't absolute).
    pub folder_problem: Option<String>,
}

/// One target kind: whether it works on this system, and a word on it
/// (why not, or what to know).
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct UiRemoteTarget {
    pub kind: &'static str,
    pub available: bool,
    pub note: String,
}

/// cmux as the last status check found it.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct UiRemoteCmux {
    /// A check has finished since launch.
    pub checked: bool,
    /// cmux answered `ping` with PONG.
    pub available: bool,
    pub workspaces: Vec<UiWorkspace>,
    /// Why cmux can't be reached, when it can't.
    pub detail: Option<String>,
}

/// One row of `cmux list-workspaces`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct UiWorkspace {
    /// `workspace:N` or a UUID: what `--workspace` takes.
    pub reference: String,
    pub title: String,
    pub selected: bool,
}

#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct UiSettingValues {
    pub project_dir: Option<String>,
    pub recent_project_dirs: Vec<String>,
    pub harness_kind: String,
    pub acp_agent: String,
    pub acp_custom_command: String,
    pub model: String,
    pub effort: String,
    pub model_cycle: Vec<String>,
    pub permission_mode: String,
    pub claude_path: Option<String>,
    pub controller_device_id: Option<String>,
    pub audio_input_uid: Option<String>,
    pub audio_output_uid: Option<String>,
    pub tts_enabled: bool,
    pub speak_summaries: bool,
    pub tts_voice_id: Option<String>,
    pub tts_rate: f32,
    pub max_spoken_chars: i64,
    pub locale_id: String,
    pub haptics_enabled: bool,
    pub light_enabled: bool,
    pub keyboard_keys_enabled: bool,
    pub media_keys_enabled: bool,
    pub keyboard_shortcuts_enabled: bool,
    pub control_mode: String,
    pub remote_target_kind: String,
    pub remote_auto_submit: bool,
    pub remote_app_bundle_id: Option<String>,
    pub remote_cmux_workspace: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct UiControllerChoice {
    pub id: String,
    pub name: String,
    pub connected: bool,
    /// In the slot now.
    pub active: bool,
    /// A device a protocol client registered (DESIGN v2.63): it isn't a
    /// paired controller, so "Pair a Controller" still shows.
    pub registered: bool,
    /// The profile it uses now (a gamepad's resolved profile, a registered
    /// device's own), so a device chip knows a connected controller that
    /// isn't in the slot (DESIGN v2.72 A); null for a pin that is away.
    pub profile: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct UiAudioChoice {
    pub uid: String,
    pub name: String,
    pub is_default: bool,
}

#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct UiVoiceChoice {
    pub id: String,
    pub name: String,
    pub language: String,
}

#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct UiModel {
    pub id: String,
    pub bytes: u64,
    pub installed: bool,
}

#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct UiDownload {
    pub id: String,
    pub done: u64,
    pub total: u64,
}

/// The permission banner.
#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct UiPermission {
    pub id: String,
    pub name: String,
    pub detail: String,
    pub is_destructive: bool,
    /// A first Allow came in: the button now reads Confirm.
    pub armed: bool,
}

impl From<&PendingPermission> for UiPermission {
    fn from(pending: &PendingPermission) -> Self {
        UiPermission {
            id: pending.id.clone(),
            name: pending.name.clone(),
            detail: pending.detail.clone(),
            is_destructive: pending.is_destructive,
            armed: pending.armed,
        }
    }
}

/// What changed, for the web view to show.
#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(tag = "type", rename_all = "camelCase")]
pub enum UiEvent {
    /// A transcript entry was added.
    Entry {
        entry: UiEntry,
    },
    /// The kept transcript was replaced (a project's history restored).
    Transcript {
        entries: Vec<UiEntry>,
    },
    /// The streamed reply so far; empty clears it. The Last reply card
    /// shows it while Claude is working (DESIGN v2.59).
    Live {
        text: String,
    },
    /// What Replay Last Reply speaks changed: the Last reply card's text
    /// (DESIGN v2.59).
    LastReply {
        text: String,
    },
    Status {
        status: Box<UiStatus>,
    },
    Permission {
        pending: Option<UiPermission>,
    },
    Voice {
        voice: UiVoice,
    },
    /// A draft capture's words, for the prompt box (the web view merges
    /// them after what is already typed).
    Dictated {
        text: String,
    },
    /// A Send Draft press: the web view sends what the prompt box holds.
    SendDraft,
    /// Something Settings shows changed: the window asks for `settings`
    /// again.
    SettingsChanged,
    /// A model download's progress; `None` when it is over.
    Download {
        download: Option<UiDownload>,
    },
    /// A brief notice over the prompt box (two holds cancelled a
    /// recording, #175).
    Notice {
        text: String,
    },
    /// Settings → Devices' input level meter (DESIGN v2.53): the loudest
    /// RMS level (0 to 1) since the last one, at most every 80 ms while it
    /// runs; `level: None` when it stopped, with `problem` when it couldn't
    /// run.
    InputLevel {
        level: Option<f32>,
        problem: Option<String>,
    },
    /// The button editor's test mode (DESIGN v2.55): its state after a
    /// press, a release or a change; `None` when it is off (or turning it
    /// on was refused).
    TestMode {
        test: Option<UiTestMode>,
    },
    /// The activity feed after a new entry (DESIGN v2.57), newest first.
    Activity {
        entries: Vec<UiActivity>,
    },
    /// A shortcut was recorded (or recorded again): the editor picks it
    /// and shows the caution, if any, under the bar.
    ShortcutRecorded {
        id: String,
        caution: Option<String>,
    },
    /// The chord was refused; recording stays on and the bar announces it.
    ShortcutRefused {
        text: String,
    },
}

/// One activity feed line (DESIGN v2.57): `kind` is `press`, `status` or
/// `failure`; `line` is the whole line as the feed shows it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct UiActivity {
    pub kind: &'static str,
    pub control: String,
    pub action: String,
    pub result: String,
    pub line: String,
}

impl From<&powerup_core::activity::ActivityEntry> for UiActivity {
    fn from(entry: &powerup_core::activity::ActivityEntry) -> Self {
        use powerup_core::activity::ActivityKind;
        UiActivity {
            kind: match entry.kind {
                ActivityKind::Press => "press",
                ActivityKind::Status => "status",
                ActivityKind::Failure => "failure",
            },
            control: entry.control.clone(),
            action: entry.action.clone(),
            result: entry.result.clone(),
            line: entry.line(),
        }
    }
}

/// Everything the window shows, for its first render.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct Snapshot {
    pub entries: Vec<UiEntry>,
    pub live: String,
    /// What Replay Last Reply speaks (DESIGN v2.59). Snapshot has no
    /// `rename_all`, so the name is spelled out.
    #[serde(rename = "lastReply")]
    pub last_reply: String,
    pub status: UiStatus,
    pub permission: Option<UiPermission>,
    pub voice: UiVoice,
    /// The activity feed, newest first (DESIGN v2.57).
    pub activity: Vec<UiActivity>,
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn commands_read_as_the_web_view_writes_them() {
        let command: UiCommand =
            serde_json::from_str(r#"{"type":"intent","name":"sendPrompt","text":"hi"}"#).unwrap();
        assert_eq!(
            command,
            UiCommand::Intent {
                name: String::from("sendPrompt"),
                text: Some(String::from("hi"))
            }
        );
        let command: UiCommand =
            serde_json::from_str(r#"{"type":"answerPermission","allow":false}"#).unwrap();
        assert_eq!(command, UiCommand::AnswerPermission { allow: false });
        let command: UiCommand =
            serde_json::from_str(r#"{"type":"meterInput","on":true}"#).unwrap();
        assert_eq!(command, UiCommand::MeterInput { on: true });
        let command: UiCommand = serde_json::from_str(r#"{"type":"testSpeaker"}"#).unwrap();
        assert_eq!(command, UiCommand::TestSpeaker);
        let command: UiCommand =
            serde_json::from_str(r#"{"type":"openBluetoothSettings"}"#).unwrap();
        assert_eq!(command, UiCommand::OpenBluetoothSettings);
        let command: UiCommand =
            serde_json::from_str(r#"{"type":"openLink","url":"https://example.com/a?b=c"}"#)
                .unwrap();
        assert_eq!(
            command,
            UiCommand::OpenLink {
                url: String::from("https://example.com/a?b=c")
            }
        );
        let command: UiCommand =
            serde_json::from_str(r#"{"type":"setTestMode","on":true}"#).unwrap();
        assert_eq!(command, UiCommand::SetTestMode { on: true });
        let command: UiCommand = serde_json::from_str(r#"{"type":"refreshRemote"}"#).unwrap();
        assert_eq!(command, UiCommand::RefreshRemote);
        let command: UiCommand = serde_json::from_str(r#"{"type":"rescanProfiles"}"#).unwrap();
        assert_eq!(command, UiCommand::RescanProfiles);
        let command: UiCommand = serde_json::from_str(r#"{"type":"showProfilesFolder"}"#).unwrap();
        assert_eq!(command, UiCommand::ShowProfilesFolder);
        let command: UiCommand = serde_json::from_str(
            r#"{"type":"setControllerProfile","device":"Gamepad/Pad","profile":"acme-pad"}"#,
        )
        .unwrap();
        assert_eq!(
            command,
            UiCommand::SetControllerProfile {
                device: String::from("Gamepad/Pad"),
                profile: Some(String::from("acme-pad")),
            }
        );
        let command: UiCommand = serde_json::from_str(
            r#"{"type":"setControllerProfile","device":"Gamepad/Pad","profile":null}"#,
        )
        .unwrap();
        assert_eq!(
            command,
            UiCommand::SetControllerProfile {
                device: String::from("Gamepad/Pad"),
                profile: None,
            }
        );
        let command: UiCommand = serde_json::from_str(
            r#"{"type":"updateSettings","changes":[{"key":"remoteAppBundleId","value":"wezterm-gui"},{"key":"remoteCmuxWorkspace","value":null}]}"#,
        )
        .unwrap();
        assert_eq!(
            command,
            UiCommand::UpdateSettings {
                changes: vec![
                    Setting::RemoteAppBundleId(Some(String::from("wezterm-gui"))),
                    Setting::RemoteCmuxWorkspace(None),
                ]
            }
        );
        let command: UiCommand = serde_json::from_str(
            r#"{"type":"updateSettings","changes":[{"key":"acpAgent","value":"custom"},{"key":"acpCustomCommand","value":"/x/agent acp"}]}"#,
        )
        .unwrap();
        assert_eq!(
            command,
            UiCommand::UpdateSettings {
                changes: vec![
                    Setting::AcpAgent(String::from("custom")),
                    Setting::AcpCustomCommand(String::from("/x/agent acp")),
                ]
            }
        );
        assert!(serde_json::from_str::<UiCommand>(r#"{"type":"openSocket"}"#).is_err());
    }

    #[test]
    fn read_back_commands_and_shapes() {
        let command: UiCommand = serde_json::from_str(r#"{"type":"installHooks"}"#).unwrap();
        assert_eq!(command, UiCommand::InstallHooks);
        let command: UiCommand = serde_json::from_str(r#"{"type":"removeHooks"}"#).unwrap();
        assert_eq!(command, UiCommand::RemoveHooks);
        let command: UiCommand = serde_json::from_str(r#"{"type":"removeOldHooks"}"#).unwrap();
        assert_eq!(command, UiCommand::RemoveOldHooks);
        let command: UiCommand = serde_json::from_str(
            r#"{"type":"updateSettings","changes":[{"key":"claudeConfigDir","value":"/home/me/.claude-work"},{"key":"claudeConfigDir","value":null}]}"#,
        )
        .unwrap();
        assert_eq!(
            command,
            UiCommand::UpdateSettings {
                changes: vec![
                    Setting::ClaudeConfigDir(Some(String::from("/home/me/.claude-work"))),
                    Setting::ClaudeConfigDir(None),
                ]
            }
        );
        let command: UiCommand = serde_json::from_str(
            r#"{"type":"updateSettings","changes":[{"key":"listenerPort","value":5151}]}"#,
        )
        .unwrap();
        assert_eq!(
            command,
            UiCommand::UpdateSettings {
                changes: vec![Setting::ListenerPort(5151)]
            }
        );
        let view = UiReadBack {
            supported: true,
            listening: true,
            problem: None,
            port: 48738,
            hooks: "outOfDate",
            settings_path: Some(String::from("/home/me/.claude/settings.json")),
            hook_command: Some(String::from("\"/opt/PowerUp/powerup\" hook-relay")),
            error: None,
            notice: Some(String::from("done")),
            token: Some(String::from("T0KEN")),
            settings_folder: Some(String::from("/home/me/.claude-work")),
            default_folder: Some(String::from("/home/me/.claude")),
            env_hint: None,
            previous_settings_path: Some(String::from("/home/me/.claude/settings.json")),
            folder_problem: None,
        };
        assert_eq!(
            serde_json::to_string(&view).unwrap(),
            r#"{"supported":true,"listening":true,"problem":null,"port":48738,"hooks":"outOfDate","settingsPath":"/home/me/.claude/settings.json","hookCommand":"\"/opt/PowerUp/powerup\" hook-relay","error":null,"notice":"done","token":"T0KEN","settingsFolder":"/home/me/.claude-work","defaultFolder":"/home/me/.claude","envHint":null,"previousSettingsPath":"/home/me/.claude/settings.json","folderProblem":null}"#
        );
    }

    #[test]
    fn registered_device_commands_and_shapes() {
        let command: UiCommand = serde_json::from_str(
            r#"{"type":"setDeviceTrust","profile":"fake-pedal","trusted":true}"#,
        )
        .unwrap();
        assert_eq!(
            command,
            UiCommand::SetDeviceTrust {
                profile: String::from("fake-pedal"),
                trusted: true,
            }
        );
        assert!(
            serde_json::from_str::<UiCommand>(r#"{"type":"setDeviceTrust","profile":"x"}"#)
                .is_err()
        );
        let row = UiRegisteredDevice {
            profile_id: String::from("fake-pedal"),
            name: String::from("Fake Pedal"),
            connected: false,
            trusted: true,
        };
        assert_eq!(
            serde_json::to_string(&row).unwrap(),
            r#"{"profileId":"fake-pedal","name":"Fake Pedal","connected":false,"trusted":true}"#
        );
        let choice = UiControllerChoice {
            id: String::from("Registered/fake-pedal"),
            name: String::from("Fake Pedal"),
            connected: true,
            active: false,
            registered: true,
            profile: Some(String::from("fake-pedal")),
        };
        assert_eq!(
            serde_json::to_string(&choice).unwrap(),
            r#"{"id":"Registered/fake-pedal","name":"Fake Pedal","connected":true,"active":false,"registered":true,"profile":"fake-pedal"}"#
        );
    }

    #[test]
    fn intents_are_named_as_the_core_names_them() {
        for intent in [
            Intent::Approve,
            Intent::Reject,
            Intent::Interrupt,
            Intent::NewSession,
            Intent::CycleModel,
            Intent::CycleEffort,
            Intent::CyclePermissionMode,
            Intent::ReplayLastReply,
            Intent::StopSpeaking,
            Intent::ToggleTts,
        ] {
            assert_eq!(intent_from_command(intent.name(), None), Some(intent));
        }
        assert_eq!(
            intent_from_command("sendPrompt", Some("go")),
            Some(Intent::SendPrompt(String::from("go")))
        );
        assert_eq!(intent_from_command("sendPrompt", None), None);
        assert_eq!(intent_from_command("toggleControlMode", None), None);
    }

    #[test]
    fn events_are_tagged_for_the_web_view() {
        let event = UiEvent::Live {
            text: String::from("Hel"),
        };
        assert_eq!(
            serde_json::to_string(&event).unwrap(),
            r#"{"type":"live","text":"Hel"}"#
        );
        let event = UiEvent::LastReply {
            text: String::from("Hi there."),
        };
        assert_eq!(
            serde_json::to_string(&event).unwrap(),
            r#"{"type":"lastReply","text":"Hi there."}"#
        );
        let event = UiEvent::InputLevel {
            level: Some(0.5),
            problem: None,
        };
        assert_eq!(
            serde_json::to_string(&event).unwrap(),
            r#"{"type":"inputLevel","level":0.5,"problem":null}"#
        );
        let event = UiEvent::TestMode {
            test: Some(UiTestMode {
                owner: Some(String::from("r2")),
                down: vec![String::from("keyboard/f13"), String::from("r2")],
                last: Some(UiPress {
                    profile: String::from("dualsense"),
                    control: String::from("r2"),
                    phase: "began",
                    action: UiAction {
                        kind: String::from("pushToTalk"),
                        text: None,
                    },
                    effect: "beginCapture",
                    mode: Some(VoiceMode::Send),
                }),
            }),
        };
        assert_eq!(
            serde_json::to_string(&event).unwrap(),
            r#"{"type":"testMode","test":{"owner":"r2","down":["keyboard/f13","r2"],"last":{"profile":"dualsense","control":"r2","phase":"began","action":{"kind":"pushToTalk"},"effect":"beginCapture","mode":"send"}}}"#
        );
        assert_eq!(
            serde_json::to_string(&UiEvent::TestMode { test: None }).unwrap(),
            r#"{"type":"testMode","test":null}"#
        );
        let entry = powerup_core::activity::delivery_failed_entry("cmux ws 11", "No cmux.");
        let event = UiEvent::Activity {
            entries: vec![UiActivity::from(&entry)],
        };
        assert_eq!(
            serde_json::to_string(&event).unwrap(),
            r#"{"type":"activity","entries":[{"kind":"failure","control":"Remote Control","action":"cmux ws 11","result":"No cmux.","line":"Remote Control · cmux ws 11 → No cmux."}]}"#
        );
    }
}
