//! The app's runtime (DESIGN v2.37): the core's session rules
//! (`SessionMachine`) driving the Claude adapter, and the ACP adapter once
//! an ACP agent is chosen (DESIGN v2.67), over one process host, with
//! the transcript and the header state the window shows. This is
//! AppState's `execute` for the Tauri app: each effect is carried out in
//! order, and an effect that makes the adapter report events at once feeds
//! them back into the session, whose effects run before the rest.
//!
//! Generic over the platform adapters (processes, microphone, controllers,
//! voice), so the tests drive it with the core's mocks and the app with the
//! real ones (DESIGN v2.40).

use std::collections::{BTreeMap, BTreeSet, VecDeque};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::Sender;
use std::sync::Arc;
use std::time::{Duration, Instant};

use powerup_core::action::Action;
use powerup_core::activity::{
    self, ActivityEntry, ActivityStep, ActivityTarget, NOTHING_TO_REPLAY, NO_FOLDER_YET,
    PROMPT_BOX_EMPTY, STILL_TRANSCRIBING,
};
use powerup_core::config::AppConfig;
use powerup_core::harness::acp::agents::agent_launch;
use powerup_core::harness::{HarnessEvent, HarnessKind, HarnessState};
use powerup_core::hold::{HoldEffect, HoldState, TestModeState};
use powerup_core::intent::{ControlPhase, Intent};
use powerup_core::keys::{KeyEvent, KeyState};
use powerup_core::mapping::{
    built_in_default_mapping, default_mapping, resolve_action_or_default, DeviceMapping,
};
use powerup_core::picture::built_in_picture;
use powerup_core::platform::acp_driver::{agent_command, AcpDriver, AgentEnvironment};
use powerup_core::platform::claude_driver::ClaudeDriver;
use powerup_core::platform::drive::{light_color, rumble_active, show_status};
use powerup_core::platform::gamepad::PadPower;
use powerup_core::platform::speaking::pick_voice;
use powerup_core::platform::voice::{capture_outcome, CaptureOutcome, CAPTURE_RATE};
use powerup_core::platform::{
    AudioDevice, AudioInput, ConnectedDevice, ControllerEvent, ControllerHost, HookInstallerHost,
    InputMeter, PlatformError, PlatformResult, ProcessHost, SpeechSynthesizer,
};
use powerup_core::profile::{
    built_in_profile, element_for_control, DUALSENSE_PROFILE_ID, GAMEPAD_PROFILE_IDS,
    KEYBOARD_CONTROL_IDS, KEYBOARD_PROFILE_ID, MEDIA_KEYS_CONTROL_IDS, MEDIA_KEYS_PROFILE_ID,
};
use powerup_core::profile_file::{
    load_profiles, pad_profile, pad_profile_reason, PadProfile, ProfileFile, ProfileLoad,
};
use powerup_core::protocol::listener::{ConnectionId, HookPost, MIN_PORT};
use powerup_core::protocol::message::{DeviceState, Haptic, ServerMessage, SessionMessage};
use powerup_core::session::{
    ConfigChange, HarnessSnapshot, HookEvent, PendingPermission, RemoteKey, SessionContext,
    SessionEffect, SessionMachine, SessionSettings, TranscriptKind,
};
pub use powerup_core::shortcuts::SHORTCUT_HOLD_PREFIX;
use powerup_core::shortcuts::{
    add_shortcut, chord_label, chord_text, claimed_shortcut_ids, config_claim, display_name,
    modifier_names, modifiers_from_names, parse_chord_text, remove_shortcut, rename_shortcut,
    rerecord_shortcut, shortcuts_profile, Chord, ClaimInput, ShortcutClaim, ShortcutHost,
    ShortcutOs, ShortcutRefusal, MAX_SHORTCUTS, SHORTCUTS_PROFILE_ID,
};
use powerup_core::slots::{connection_identity, select_active_controller, ConnectedController};
use powerup_core::speech::{spoken_reply, summary_prompt, usable_summary, wants_summary};
use powerup_core::status::{derived_is_working, derived_status, model_chip_label, AppStatus};
use powerup_core::transcript::TranscriptEntry;

use crate::devices::{
    pinned_away_note, speaker_back_note, Availability, AvailabilityTracker, NoControllers,
    NoSpeech, SPEAKER_GONE_NOTE,
};

use crate::ipc::{
    intent_from_command, Setting, Snapshot, UiAction, UiActivity, UiAudioChoice, UiCommand,
    UiController, UiControllerChoice, UiDownload, UiEntry, UiEvent, UiPermission, UiPress,
    UiReadBack, UiRegisteredDevice, UiRemote, UiRemoteCmux, UiSettingValues, UiSettings, UiStatus,
    UiTestMode, UiVoice, UiVoiceChoice, VoiceMode,
};
use crate::readback::{
    folder_refusal, label_cwd, placed_path, typed_folder_refusal, ReadBack, ReadBackEvent,
};
use crate::remote::{remote_targets, trimmed_or_none, RemoteJob, RemoteOutcome, RemoteTarget};
use crate::store::{new_uuid, read_profile_sources, Store};
use crate::summary::SummaryJob;

/// The window keeps at most this many bubbles (the macOS app's limit).
pub const MAX_ENTRIES: usize = 800;

/// The bubble that marks where a restored history ends (not stored).
pub const RESTORED_MARKER: &str = "Earlier conversation restored — New Session starts clean.";

/// Seconds between 1970 and Foundation's reference date, the session's
/// clock.
const SECONDS_FROM_1970_TO_2001: f64 = 978_307_200.0;

fn seconds_since_1970() -> f64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0.0, |since| since.as_secs_f64())
}

/// The session's settings, read from the config at every call (HK-165).
pub fn session_settings(config: &AppConfig) -> SessionSettings {
    SessionSettings {
        harness_kind: config.harness_kind.clone(),
        acp_agent: config.acp_agent.clone(),
        acp_custom_command: config.acp_custom_command.clone(),
        control_mode: config.control_mode.clone(),
        model: config.model.clone(),
        model_cycle: config.model_cycle.clone(),
        effort: config.effort.clone(),
        permission_mode: config.permission_mode.clone(),
        project_dir: config.project_dir.clone(),
        last_session_id: config.last_session_id.clone(),
        session_ids_by_project: config.session_ids_by_project.clone(),
        recent_project_dirs: config.recent_project_dirs.clone(),
        claude_path: config.claude_path.clone(),
        remote_auto_submit: config.remote_auto_submit,
    }
}

/// One config change, as AppState applies it.
pub fn apply_change(config: &mut AppConfig, change: ConfigChange) {
    match change {
        ConfigChange::Model(value) => config.model = value,
        ConfigChange::Effort(value) => config.effort = value,
        ConfigChange::PermissionMode(value) => config.permission_mode = value,
        ConfigChange::ControlMode(value) => config.control_mode = value,
        ConfigChange::ProjectDir(path) => config.project_dir = Some(path),
        ConfigChange::LastSessionId(id) => config.last_session_id = id,
        ConfigChange::ProjectSessionId {
            project_dir,
            session_id,
        } => match session_id {
            Some(id) => {
                config.session_ids_by_project.insert(project_dir, id);
            }
            None => {
                config.session_ids_by_project.remove(&project_dir);
            }
        },
        ConfigChange::RecentProjectDirs(paths) => config.recent_project_dirs = paths,
    }
}

/// The hold owner prefix of the keyboard profile's keys, so a pad's
/// control ids can never match them (macOS `KeySourceService.holdControl`).
pub const KEY_HOLD_PREFIX: &str = "keyboard/";

/// The hold owner prefix of the media keys (DESIGN v2.62 A), kept apart
/// from the keyboard's so each profile's keys are its own.
pub const MEDIA_KEY_HOLD_PREFIX: &str = "media-keys/";

/// A hold a key owns, not a pad: a pad coming or going never ends it. A
/// recorded shortcut's (`shortcuts/<control>`, DESIGN v2.74 C) is one too.
pub fn is_key_hold(owner: &str) -> bool {
    owner.starts_with(KEY_HOLD_PREFIX)
        || owner.starts_with(MEDIA_KEY_HOLD_PREFIX)
        || owner.starts_with(SHORTCUT_HOLD_PREFIX)
}

/// Whether this build holds recorded shortcuts at all: the macOS dev build
/// of this app leaves them to the Mac app (Carbon hot keys), so the two
/// never claim the same chords (#301 plan, item 14).
const HOLDS_SHORTCUTS: bool = cfg!(not(target_os = "macos"));

/// A wanted shortcut id from [`Runtime::shortcut_keys`]
/// (`shortcuts/<control>@<chord text>`) as its control and chord. The chord
/// is in the id so a re-record changes the id, and the shell's diff
/// registers the new chord. `None` for any other id.
pub fn split_shortcut_id(wanted: &str) -> Option<(&str, Chord)> {
    let rest = wanted.strip_prefix(SHORTCUT_HOLD_PREFIX)?;
    let (control, chord) = rest.rsplit_once('@')?;
    if control.is_empty() {
        return None;
    }
    Some((control, parse_chord_text(chord)?))
}

/// The kind a registered device's id starts with (macOS
/// `ControllerService.registeredKind`): `Registered/<profile id>`, so a pin
/// finds the same script's device again and it never equals a pad's id.
pub const REGISTERED_KIND: &str = "Registered";

/// What the feed says when a registered device's hold is refused (macOS
/// `AppState.untrustedHoldRefusal`, DESIGN v2.26 C).
pub const UNTRUSTED_HOLD: &str = "may not start the microphone — allow it in Settings → Devices";

/// The notice when two holds cancel a recording (#175).
pub const CANCEL_NOTICE: &str = "Recording cancelled — nothing was sent.";

/// Why Test buttons didn't turn on (DESIGN v2.55): a capture is running or
/// being transcribed, and its release must stay live.
pub const TEST_MODE_REFUSED: &str = "Finish the recording first.";

/// A remote job failed without saying why (macOS `reportRemoteFailure`).
pub const REMOTE_FAILED: &str = "Couldn't reach the remote session.";

/// Send Prompt Box with an empty box in remote mode: Enter in the target,
/// which sends what dictation typed there (macOS `sendDraft`).
pub const REMOTE_ENTER_SENT: &str = "Sent the remote input (Enter).";

/// What a remote draft dictation says before the words (macOS
/// `stopRemoteDraftDictation`).
pub const REMOTE_DICTATED: &str =
    "Dictated into the remote session — send it with L1, ✕, or Enter there:";

/// Why Settings → Plugins shows the media keys unavailable: Wayland, or no
/// display (DESIGN v2.62 C).
const MEDIA_KEYS_UNAVAILABLE: &str = "this desktop doesn't let apps take the media keys.";

/// The mapping a profile's presses resolve to: what is stored, else its
/// built-in layout (macOS `effectiveMapping`, with the DualSense's
/// shipped layout as its fallback, as `resolve_action_or_default` has).
pub fn effective_mapping(config: &AppConfig, profile_id: &str) -> DeviceMapping {
    effective_mapping_with(config, profile_id, None)
}

/// [`effective_mapping`] for a profile that brings its own layout (a
/// profiles-folder file's `defaultMapping`, DESIGN v2.60 D): the whole
/// stored mapping, else the whole `fallback`, else the built-in layout;
/// never a mix.
fn effective_mapping_with(
    config: &AppConfig,
    profile_id: &str,
    fallback: Option<&DeviceMapping>,
) -> DeviceMapping {
    config
        .device_mappings
        .get(profile_id)
        .or(fallback)
        .cloned()
        .or_else(|| built_in_default_mapping(profile_id))
        .unwrap_or_default()
}

/// Binds one control of one profile. The first edit of a profile with
/// nothing stored saves its whole effective mapping first, so the other
/// controls keep the layout they showed (macOS `setAction`).
pub fn set_action(config: &mut AppConfig, profile_id: &str, control_id: &str, action: Action) {
    set_action_with(config, profile_id, control_id, action, None);
}

/// [`set_action`] seeding the first edit from [`effective_mapping_with`]'s
/// `fallback`.
fn set_action_with(
    config: &mut AppConfig,
    profile_id: &str,
    control_id: &str,
    action: Action,
    fallback: Option<&DeviceMapping>,
) {
    let mut mapping = effective_mapping_with(config, profile_id, fallback);
    mapping.insert(control_id.to_owned(), action);
    config
        .device_mappings
        .insert(profile_id.to_owned(), mapping);
}

/// Reset to Defaults for one profile: the DualSense gets its shipped
/// layout back; another profile drops what was stored, so it falls back to
/// its built-in layout (macOS `resetMapping(forProfile:)`).
pub fn reset_mapping(config: &mut AppConfig, profile_id: &str) {
    if profile_id == DUALSENSE_PROFILE_ID {
        config
            .device_mappings
            .insert(profile_id.to_owned(), default_mapping());
    } else {
        config.device_mappings.remove(profile_id);
    }
}

/// Settings → Voice's Test Voice phrase (macOS `testVoiceSample`).
pub const TEST_VOICE_PHRASE: &str = "This is how PowerUp will sound when Claude replies.";

/// Settings → Devices' Play Test Sound phrase (macOS
/// `ViewLogic.speakerTestPhrase`, DESIGN v2.53).
pub const TEST_SPEAKER_PHRASE: &str = "This is how PowerUp sounds on this speaker.";

/// How long one `meterInput { on: true }` keeps the input level meter
/// running: the web view renews it every second while Settings → Devices
/// is on screen, so a view that goes away stops the meter on its own.
pub const METER_LEASE: Duration = Duration::from_secs(3);

/// How long the Output speakers as last listed are trusted (DESIGN v2.66
/// D): a reply or the test sound after that asks for a new listing, and
/// so does Settings → Devices while it is on screen.
pub const OUTPUT_LIST_TTL: Duration = Duration::from_secs(30);

/// The meter's level is read and sent at most this often.
pub const METER_INTERVAL: Duration = Duration::from_millis(80);

/// Install Claude Code Hooks with no listener token (macOS words).
pub const NO_LISTENER_TOKEN: &str =
    "PowerUp has no listener token yet — reopen Settings and try again.";

/// What Install and Remove Hooks say when they worked (macOS words).
pub const HOOKS_INSTALLED: &str =
    "Claude Code hooks installed — replies from any terminal session will be read back.";
pub const HOOKS_REMOVED: &str = "Claude Code hooks removed.";

/// What Remove From Old Folder says when it worked (macOS words, DESIGN
/// v2.71 G).
pub fn hooks_removed_from(settings: &Path) -> String {
    format!("Claude Code hooks removed from {}.", settings.display())
}

/// A Claude Code settings folder the Settings window sent that isn't an
/// absolute path, trimmed; such a folder is refused (ADR 0018 point 3).
fn refused_folder(folder: Option<&str>) -> Option<&str> {
    folder
        .map(str::trim)
        .filter(|folder| !folder.is_empty() && !Path::new(folder).is_absolute())
}

/// Read-back where this app doesn't run it (a developer's Mac build).
pub const READ_BACK_UNSUPPORTED: &str = "Read-back runs on Windows and Linux.";

/// The listener's port (macOS `AppState.sanitizedPort`): one outside
/// 1024...65535 is the default, since a lower one needs root (HK-245).
pub fn sanitized_port(port: i64) -> u16 {
    u16::try_from(port)
        .ok()
        .filter(|port| *port >= MIN_PORT)
        .unwrap_or(powerup_core::config::DEFAULT_LISTENER_PORT as u16)
}

/// The effort choices Settings offers.
pub const EFFORTS: [&str; 6] = ["default", "low", "medium", "high", "xhigh", "max"];

/// The permission modes Settings offers.
pub const PERMISSION_MODES: [&str; 4] = ["default", "acceptEdits", "plan", "bypassPermissions"];

fn some_text(value: Option<String>) -> Option<String> {
    value
        .map(|text| text.trim().to_owned())
        .filter(|text| !text.is_empty())
}

/// One Settings change. A value outside the setting's choices is ignored,
/// as the config decoder ignores one; a blank id is Automatic or the
/// system default.
pub fn apply_setting(config: &mut AppConfig, setting: Setting) {
    use powerup_core::config::{CONTROL_MODES, HARNESS_KINDS, REMOTE_TARGET_KINDS};
    match setting {
        Setting::HarnessKind(kind) if HARNESS_KINDS.contains(&kind.as_str()) => {
            config.harness_kind = kind
        }
        Setting::Model(model) if !model.trim().is_empty() => config.model = model.trim().to_owned(),
        Setting::Effort(effort) if EFFORTS.contains(&effort.as_str()) => config.effort = effort,
        Setting::ModelCycle(models) => {
            let models: Vec<String> = models
                .into_iter()
                .map(|model| model.trim().to_owned())
                .filter(|model| !model.is_empty())
                .collect();
            if !models.is_empty() {
                config.model_cycle = models;
            }
        }
        Setting::PermissionMode(mode) if PERMISSION_MODES.contains(&mode.as_str()) => {
            config.permission_mode = mode
        }
        Setting::ClaudePath(path) => config.claude_path = some_text(path),
        Setting::ControllerDeviceId(id) => config.controller_device_id = some_text(id),
        Setting::AudioInputUid(uid) => config.audio_input_uid = some_text(uid),
        Setting::AudioOutputUid(uid) => config.audio_output_uid = some_text(uid),
        Setting::TtsEnabled(on) => config.tts_enabled = on,
        Setting::SpeakSummaries(on) => config.speak_summaries = on,
        Setting::TtsVoiceId(id) => config.tts_voice_id = some_text(id),
        Setting::TtsRate(rate) if rate.is_finite() => config.tts_rate = rate.clamp(0.0, 1.0),
        Setting::MaxSpokenChars(limit) => config.max_spoken_chars = limit.max(0),
        Setting::LocaleId(locale) if !locale.trim().is_empty() => {
            config.locale_id = locale.trim().to_owned()
        }
        Setting::HapticsEnabled(on) => config.haptics_enabled = on,
        Setting::KeyboardKeysEnabled(on) => config.keyboard_keys_enabled = on,
        Setting::MediaKeysEnabled(on) => config.media_keys_enabled = on,
        Setting::KeyboardShortcutsEnabled(on) => config.keyboard_shortcuts_enabled = on,
        Setting::LightEnabled(on) => config.light_enabled = on,
        Setting::ControlMode(mode) if CONTROL_MODES.contains(&mode.as_str()) => {
            config.control_mode = mode
        }
        Setting::RemoteTargetKind(kind) if REMOTE_TARGET_KINDS.contains(&kind.as_str()) => {
            config.remote_target_kind = kind
        }
        Setting::RemoteAutoSubmit(on) => config.remote_auto_submit = on,
        Setting::RemoteAppBundleId(name) => config.remote_app_bundle_id = some_text(name),
        Setting::RemoteCmuxWorkspace(reference) => {
            config.remote_cmux_workspace = some_text(reference)
        }
        // Stored as given, as macOS does; `sanitized_port` reads it.
        // Blank is the default; a folder that isn't absolute is never
        // stored (update_settings says why).
        Setting::ClaudeConfigDir(folder) => match some_text(folder) {
            None => config.claude_config_dir = None,
            Some(folder) if Path::new(&folder).is_absolute() => {
                config.claude_config_dir = Some(folder)
            }
            Some(_) => {}
        },
        Setting::ListenerPort(port) => config.listener_port = port,
        // DESIGN v2.67 G: one of the core's agents; the custom command is
        // stored as typed (macOS binds the field as is).
        Setting::AcpAgent(agent) if powerup_core::config::ACP_AGENTS.contains(&agent.as_str()) => {
            config.acp_agent = agent
        }
        Setting::AcpCustomCommand(command) => config.acp_custom_command = command,
        _ => {}
    }
}

/// The chosen harness's published facts, whichever adapter it is.
struct ActiveHarness {
    state: HarnessState,
    session_id: Option<String>,
    model_name: Option<String>,
    cost_usd: f64,
    /// Claude reports dollars; an ACP agent only tokens (HK-142).
    reports_cost_usd: bool,
    total_tokens: i64,
}

fn harness_state_name(state: HarnessState) -> &'static str {
    match state {
        HarnessState::Stopped => "stopped",
        HarnessState::Starting => "starting",
        HarnessState::Ready => "ready",
        HarnessState::Working => "working",
    }
}

/// A finished capture for the recognizer, which runs off the runtime's
/// lock (it takes seconds); its answer comes back through
/// [`Runtime::transcribed`].
#[derive(Debug, Clone, PartialEq)]
pub struct TranscribeJob {
    pub mode: VoiceMode,
    pub samples: Vec<f32>,
    pub sample_rate: u32,
    /// The Voice setting's locale, as the recognizer takes it.
    pub locale: String,
}

/// No microphone: every start says so.
#[derive(Debug, Default)]
pub struct NoAudio;

impl AudioInput for NoAudio {
    fn devices(&self) -> PlatformResult<Vec<AudioDevice>> {
        Ok(Vec::new())
    }
    fn start(&mut self, _device_uid: Option<&str>, _sample_rate: u32) -> PlatformResult<()> {
        Err(PlatformError::Unsupported(String::from(
            "there is no microphone support on this system yet",
        )))
    }
    fn stop(&mut self) -> Vec<f32> {
        Vec::new()
    }
}

/// No input level meter: every start says so.
#[derive(Debug, Default)]
pub struct NoMeter;

impl InputMeter for NoMeter {
    fn start(&mut self, _device_uid: Option<&str>) -> PlatformResult<()> {
        Err(PlatformError::Unsupported(String::from(
            "there is no microphone support on this system yet",
        )))
    }
    fn level(&mut self) -> PlatformResult<f32> {
        Err(PlatformError::Failed(String::from(
            "The meter isn't running.",
        )))
    }
    fn stop(&mut self) {}
}

/// The haptic cue a capture start gives (macOS `startPushToTalk`).
const CAPTURE_HAPTIC: (f64, f64) = (0.5, 0.05);
/// The two-buzz "that didn't work": two cues 0.14 s apart (macOS
/// `errorHaptic`).
const ERROR_BUZZ: (f64, f64) = (0.9, 0.06);
const ERROR_BUZZ_GAP: Duration = Duration::from_millis(140);

/// The button editor's test mode while it is on (DESIGN v2.55): the core's
/// test state and the last press reported.
#[derive(Debug, Clone, Default)]
struct TestMode {
    state: TestModeState,
    last: Option<UiPress>,
}

impl TestMode {
    fn view(&self) -> UiTestMode {
        UiTestMode {
            owner: self.state.hold.owner.clone(),
            down: self.state.down.clone(),
            last: self.last.clone(),
        }
    }
}

/// A device a protocol client registered (DESIGN v2.63 D): its
/// Controller id, the profile file it brought, when it registered, and
/// which of its controls are down (the pad's de-dup, macOS `receive`).
#[derive(Debug, Clone)]
struct ScriptDevice {
    id: String,
    display_name: String,
    file: ProfileFile,
    order: u64,
    down: BTreeSet<String>,
}

/// The platform adapters a runtime drives.
pub struct Platform<P, A, C, S, M = NoMeter> {
    pub processes: P,
    pub audio: A,
    pub controllers: C,
    pub speech: S,
    /// Settings → Devices' input level meter (DESIGN v2.53).
    pub meter: M,
}

/// `Runtime::agent_command_cache`'s entry: the lookup's answer and what
/// it was found for.
struct AgentCommandCache {
    agent: String,
    custom_command: String,
    command: Option<Vec<String>>,
}

/// The session, the Claude driver, the microphone, the Controller slot,
/// the voice and what the window shows.
pub struct Runtime<
    P: ProcessHost,
    A: AudioInput = NoAudio,
    C: ControllerHost = NoControllers,
    S: SpeechSynthesizer = NoSpeech,
    M: InputMeter = NoMeter,
> {
    pub host: P,
    pub audio: A,
    pub controllers: C,
    pub speech: S,
    pub meter: M,
    /// The input level meter's lease: it runs until then (DESIGN v2.53).
    meter_until: Option<Instant>,
    /// The Input device the meter runs on now (`Some(None)`: the default).
    meter_on: Option<Option<String>>,
    /// The Input device whose meter failed: not tried again until a new
    /// lease or another device.
    meter_failed: Option<Option<String>>,
    /// When the meter's level is read next.
    meter_due: Option<Instant>,
    /// How far a test moved the meter's clock past the real one
    /// ([`Runtime::advance_meter_clock`]); zero in the app.
    meter_clock: Duration,
    /// The window is on screen (hidden to the tray: false). The meter runs
    /// only while it is.
    window_shown: bool,
    /// Settings → Devices' Open Bluetooth Settings: this system can, it
    /// was asked for, and why it last failed.
    bluetooth_settings: bool,
    bluetooth_due: bool,
    bluetooth_problem: Option<String>,
    /// Why Play Test Sound last failed; cleared when it works.
    speaker_problem: Option<String>,
    /// The Output slot's speakers (DESIGN v2.66 D) as the app last listed
    /// them off the lock, and whether a listing has worked yet; when the
    /// last listing answered; one asked for, and one running.
    outputs: Vec<AudioDevice>,
    outputs_known: bool,
    outputs_listed_at: Option<Instant>,
    output_listing_due: bool,
    output_listing_in_flight: bool,
    /// The Input slot's microphones as last listed (DESIGN v2.72 H): at
    /// the first Settings build and at each new meter lease (the Devices
    /// drawer opening), never per build, since the window now reads
    /// Settings on every change and Linux lists them with two `pactl` runs.
    /// Empty until a listing worked; it is what every build serves.
    inputs: Vec<AudioDevice>,
    /// Whether a listing was tried, worked or not: a build lists only
    /// when none was, so a listing that keeps failing isn't retried per
    /// build; only a new meter lease tries again.
    inputs_tried: bool,
    /// The chosen speaker's came-and-went notes (HK-046).
    output_availability: AvailabilityTracker,
    /// The profiles folder as last read (DESIGN v2.60): the kept files and
    /// every problem, the unopenable ones merged in, in name order.
    profile_load: ProfileLoad,
    /// The profile each connected gamepad uses, by device id (DESIGN
    /// v2.61 E): worked out when it connects and again on Rescan, a pick
    /// or a Plugins toggle, so a profile turned off keeps the pad using it.
    applied: BTreeMap<String, PadProfile>,
    /// Settings → Plugins' Show Folder: this system can, it was asked for,
    /// and why it last failed.
    profiles_folder_available: bool,
    profiles_folder_due: bool,
    profiles_folder_problem: Option<String>,
    /// A Last reply card link to open off the lock (DESIGN v2.64 C).
    link_due: Option<String>,
    /// The keys the shell wanted and couldn't take (DESIGN v2.62 B).
    keys_taken: Vec<String>,
    /// The Shortcuts device (DESIGN v2.74): recording now (the id recorded
    /// again, `""` for a new one), and each shortcut's claim as the shell
    /// last reported it.
    shortcut_recording: Option<String>,
    shortcut_claims: BTreeMap<String, ShortcutClaim>,
    /// Whose shortcut rules apply (labels, refusals, what's usable):
    /// this system's, unless a test or the visual check sets another.
    shortcut_os: ShortcutOs,
    /// The recorded shortcuts down now (press and release dedup,
    /// `KeyState::step_known`), so each hold is one press and one release
    /// and a forced release can end every one.
    shortcut_held: KeyState,
    /// The controller in the Controller slot.
    slot: Option<String>,
    /// The devices protocol clients registered, by connection (DESIGN
    /// v2.63 D), and the next registration's order.
    registered: BTreeMap<ConnectionId, ScriptDevice>,
    registration_order: u64,
    /// Every profile file a registration brought, by profile id, in memory
    /// only, so Buttons and the feed still name its controls after the
    /// device leaves (macOS `DeviceProfile.registered`).
    registered_profiles: BTreeMap<String, ProfileFile>,
    /// What registered devices last heard (macOS `lastDeviceStateKey`).
    device_state_key: Option<String>,
    /// The status and the session protocol clients last heard (macOS
    /// `status` and `lastSessionBroadcastKey`).
    broadcast_status: Option<AppStatus>,
    broadcast_session: Option<SessionMessage>,
    /// The last battery report, or that it is wired (DESIGN v2.70 D), of
    /// each connected controller.
    battery: BTreeMap<String, PadPower>,
    /// Which control owns a hold-to-talk capture (the core's hold rule).
    hold: HoldState,
    /// The button editor's test mode (DESIGN v2.55): `None` when off. While
    /// on, presses step this state instead of `hold` and nothing runs.
    test_mode: Option<TestMode>,
    /// The light last shown: the slot, the status and the setting.
    shown_light: Option<(Option<String>, AppStatus, bool)>,
    /// When the error cue's second buzz is due.
    second_buzz: Option<Instant>,
    /// The voices the synthesizer offers, read once (listing them can
    /// take a second).
    voices: Option<Vec<powerup_core::platform::Voice>>,
    /// A speech-output failure was shown already: one bubble a run.
    speech_error_shown: bool,
    /// A model download asked for, for the app to run off the lock; and
    /// the one running.
    download_job: Option<String>,
    download: Option<UiDownload>,
    /// The controller adapter's doctor message (Linux device permissions).
    controller_problem: Option<String>,
    /// Linux: the prefs file and the session as last detected.
    linux: Option<(PathBuf, powerup_platform_linux::Session)>,
    /// Where remote jobs go (DESIGN v2.56): the app's worker thread. With
    /// none (the tests) they wait in `pending_remote`.
    remote_sink: Option<Sender<RemoteJob>>,
    pending_remote: Vec<RemoteJob>,
    /// Spoken summaries (DESIGN v2.65): bumped at every summary asked for
    /// and every cancel point, so a late answer is dropped (macOS
    /// `speechTurnGeneration`); the reply being summarized, with its
    /// generation; the running job's cancel flag; and where jobs go, the
    /// app's summary worker. With no worker (the tests) they wait in
    /// `pending_summaries`.
    summary_generation: u64,
    pending_summary: Option<(u64, String)>,
    summary_cancel: Option<Arc<AtomicBool>>,
    summary_sink: Option<Sender<SummaryJob>>,
    pending_summaries: Vec<SummaryJob>,
    /// A remote turn lights the working state (the session's
    /// `RemoteTurnActiveChanged`), and the focused remote session.
    remote_turn_active: bool,
    remote_focus: Option<String>,
    /// When the session's remote turn check is due.
    remote_turn_check_due: Option<Instant>,
    /// cmux as the last status check found it.
    remote_cmux: UiRemoteCmux,
    /// The running draft capture began in remote mode: its words are typed
    /// into the target (macOS `pttDraftTargetsRemote`).
    draft_targets_remote: bool,
    /// Hook read-back (DESIGN v2.58): the listener and the hooks host,
    /// set by the app on Windows and Linux; `None` elsewhere and in tests
    /// that don't set one: no listener and no Install.
    read_back: Option<ReadBack>,
    /// Why the last Install or Remove Hooks failed, and what the last one
    /// that worked did, for Settings → Where Input Goes → Claude Code
    /// Hooks.
    hooks_error: Option<String>,
    hooks_notice: Option<String>,
    /// `CLAUDE_CONFIG_DIR` as this process saw it at start, shown only as
    /// a hint (ADR 0018 point 2); never stored, never picks the file.
    config_dir_hint: Option<String>,
    voice: UiVoice,
    job: Option<TranscribeJob>,
    /// The activity feed (DESIGN v2.57), newest first: in memory only.
    activity: Vec<ActivityEntry>,
    /// The steps of the press being carried out; `None` when no press is
    /// open, and then nothing is gathered.
    activity_steps: Option<Vec<ActivityStep>>,
    /// The control and action of the running hold capture, and of the one
    /// being transcribed: their entry is made when the capture ends.
    capture_activity: Option<(String, Action)>,
    transcribing_activity: Option<(String, Action)>,
    /// The Send Prompt Box press waiting for the web view's answer: what
    /// the box held, or that it was empty. Its entry is made then.
    send_draft_activity: Option<(String, Action)>,
    /// The remote target's label as each queued text or key job was
    /// queued, oldest first: a failure names the target its job went to,
    /// not the one selected when it answers. The worker answers every
    /// text or key job once, in order.
    remote_labels: VecDeque<String>,
    config: AppConfig,
    /// `None`: nothing is read or written on disk (tests).
    store: Option<Store>,
    session: SessionMachine,
    driver: ClaudeDriver,
    /// The ACP harness (DESIGN v2.67): created the first time the ACP kind
    /// starts, then kept across launches, as macOS keeps its `ACPAdapter`.
    acp: Option<AcpDriver>,
    /// What an ACP agent's environment and lookup read: the app sets the
    /// process's own; tests leave it empty, so nothing depends on the
    /// machine.
    agent_environment: AgentEnvironment,
    /// The ACP agent's command as the last harness event's context found
    /// it, keyed on the agent and custom command it was found for, so a
    /// streaming reply doesn't walk PATH for every chunk. Only `feed`
    /// reads it; every other context looks again, and an ACP start or a
    /// new environment clears it.
    agent_command_cache: Option<AgentCommandCache>,
    entries: Vec<UiEntry>,
    live: String,
    pending: Option<PendingPermission>,
    last_reply: String,
    /// The project folder whose transcript new entries go to.
    transcript_project: Option<String>,
    effort_restart_due: bool,
    last_status: Option<UiStatus>,
}

impl<P: ProcessHost> Runtime<P> {
    /// A runtime without a microphone, controllers or voice.
    pub fn new(host: P, config: AppConfig, store: Option<Store>) -> Self {
        Runtime::with_audio(host, NoAudio, config, store)
    }
}

impl<P: ProcessHost, A: AudioInput> Runtime<P, A> {
    /// A runtime with a microphone, without controllers or voice.
    pub fn with_audio(host: P, audio: A, config: AppConfig, store: Option<Store>) -> Self {
        let platform = Platform {
            processes: host,
            audio,
            controllers: NoControllers,
            speech: NoSpeech,
            meter: NoMeter,
        };
        Runtime::with_platform(platform, config, store)
    }
}

impl<P: ProcessHost, A: AudioInput, C: ControllerHost, S: SpeechSynthesizer, M: InputMeter>
    Runtime<P, A, C, S, M>
{
    pub fn with_platform(
        platform: Platform<P, A, C, S, M>,
        config: AppConfig,
        store: Option<Store>,
    ) -> Self {
        let session = SessionMachine::new(&session_settings(&config));
        Runtime {
            host: platform.processes,
            audio: platform.audio,
            controllers: platform.controllers,
            speech: platform.speech,
            meter: platform.meter,
            meter_until: None,
            meter_on: None,
            meter_failed: None,
            meter_due: None,
            meter_clock: Duration::ZERO,
            window_shown: true,
            bluetooth_settings: false,
            bluetooth_due: false,
            bluetooth_problem: None,
            speaker_problem: None,
            outputs: Vec::new(),
            outputs_known: false,
            outputs_listed_at: None,
            output_listing_due: false,
            output_listing_in_flight: false,
            inputs: Vec::new(),
            inputs_tried: false,
            output_availability: AvailabilityTracker::default(),
            profile_load: ProfileLoad::default(),
            applied: BTreeMap::new(),
            profiles_folder_available: false,
            profiles_folder_due: false,
            profiles_folder_problem: None,
            link_due: None,
            keys_taken: Vec::new(),
            shortcut_recording: None,
            shortcut_claims: BTreeMap::new(),
            shortcut_os: ShortcutOs::current(),
            shortcut_held: KeyState::default(),
            slot: None,
            registered: BTreeMap::new(),
            registration_order: 0,
            registered_profiles: BTreeMap::new(),
            device_state_key: None,
            broadcast_status: None,
            broadcast_session: None,
            battery: BTreeMap::new(),
            hold: HoldState::default(),
            test_mode: None,
            shown_light: None,
            second_buzz: None,
            voices: None,
            speech_error_shown: false,
            download_job: None,
            download: None,
            controller_problem: None,
            linux: None,
            remote_sink: None,
            pending_remote: Vec::new(),
            summary_generation: 0,
            pending_summary: None,
            summary_cancel: None,
            summary_sink: None,
            pending_summaries: Vec::new(),
            remote_turn_active: false,
            remote_focus: None,
            remote_turn_check_due: None,
            remote_cmux: UiRemoteCmux::default(),
            draft_targets_remote: false,
            read_back: None,
            hooks_error: None,
            hooks_notice: None,
            config_dir_hint: std::env::var("CLAUDE_CONFIG_DIR")
                .ok()
                .filter(|value| !value.trim().is_empty()),
            voice: UiVoice::default(),
            job: None,
            activity: Vec::new(),
            activity_steps: None,
            capture_activity: None,
            transcribing_activity: None,
            send_draft_activity: None,
            remote_labels: VecDeque::new(),
            config,
            store,
            session,
            driver: ClaudeDriver::new(format!("powerup-app-{}", std::process::id())),
            acp: None,
            agent_environment: AgentEnvironment::default(),
            agent_command_cache: None,
            entries: Vec::new(),
            live: String::new(),
            pending: None,
            last_reply: String::new(),
            transcript_project: None,
            effort_restart_due: false,
            last_status: None,
        }
    }

    pub fn config(&self) -> &AppConfig {
        &self.config
    }

    /// The controller host, for what only its own type offers (the Linux
    /// adapter's doctor message).
    pub fn controller_host(&self) -> &C {
        &self.controllers
    }

    /// Linux: the session as detected (off the lock: the portals are a
    /// D-Bus round trip) and where its prefs live.
    pub fn set_linux(&mut self, prefs_path: PathBuf, session: powerup_platform_linux::Session) {
        self.linux = Some((prefs_path, session));
    }

    /// Linux: how the keyboard profile's keys are heard here; `None`
    /// elsewhere (the global-shortcut plugin).
    pub fn keys_path(&self) -> Option<powerup_platform_linux::KeysPath> {
        self.linux
            .as_ref()
            .map(|(_, session)| powerup_platform_linux::probe(session).keys)
    }

    /// Whether the media keys can be taken here (DESIGN v2.62 C): with no
    /// Linux session (Windows) yes, on Linux only with X11 grabs.
    pub fn media_keys_available(&self) -> bool {
        self.linux.as_ref().is_none_or(|(_, session)| {
            powerup_platform_linux::probe(session).media_keys
                == powerup_platform_linux::MediaKeysPath::X11Grabs
        })
    }

    /// The global shortcuts the shell should hold now, as hold owner ids
    /// (DESIGN v2.62 B): `keyboard/f13`…`keyboard/f24` while the keyboard
    /// keys are on and the plugin hears them (not the portal), and each
    /// `media-keys/<id>` whose action isn't None while the media keys are
    /// on and can be taken. A registered key is taken from every other
    /// app, so an unmapped media key is never in it. Off the portal, each
    /// recorded shortcut the core says to claim (DESIGN v2.74 C.5) follows
    /// as `shortcuts/<control>@<chord text>` ([`split_shortcut_id`]).
    pub fn shortcut_keys(&self) -> Vec<String> {
        use powerup_platform_linux::KeysPath;
        let mut keys = Vec::new();
        if self.config.keyboard_keys_enabled
            && matches!(self.keys_path(), None | Some(KeysPath::X11Grabs))
        {
            keys.extend(
                KEYBOARD_CONTROL_IDS
                    .iter()
                    .map(|id| format!("{KEY_HOLD_PREFIX}{id}")),
            );
        }
        if self.config.media_keys_enabled && self.media_keys_available() {
            keys.extend(
                MEDIA_KEYS_CONTROL_IDS
                    .iter()
                    .filter(|id| self.media_key_action(id) != Action::None)
                    .map(|id| format!("{MEDIA_KEY_HOLD_PREFIX}{id}")),
            );
        }
        if matches!(self.keys_path(), None | Some(KeysPath::X11Grabs)) {
            keys.extend(self.claimed_shortcuts().into_iter().map(|shortcut| {
                format!(
                    "{SHORTCUT_HOLD_PREFIX}{}@{}",
                    shortcut.id,
                    chord_text(&shortcut.chord)
                )
            }));
        }
        keys
    }

    /// The shell's report of the wanted keys it couldn't register (another
    /// app or the desktop holds them). Settings changes only when the set
    /// does, so a key that stays taken can't loop through `sync_shell`.
    pub fn set_keys_taken(&mut self, mut ids: Vec<String>) -> Vec<UiEvent> {
        ids.sort();
        ids.dedup();
        if ids == self.keys_taken {
            return Vec::new();
        }
        self.keys_taken = ids;
        vec![UiEvent::SettingsChanged]
    }

    // MARK: The Shortcuts device (ADR 0020, DESIGN v2.74)

    /// Applies another system's shortcut rules (labels, refusals, what's
    /// usable), so a test on one system can read Settings as another
    /// would; whether shortcuts can be held at all stays this build's.
    pub fn set_shortcut_os(&mut self, os: ShortcutOs) {
        self.shortcut_os = os;
    }

    /// Shortcuts can work here: anywhere but a Wayland desktop with no
    /// GlobalShortcuts portal, and not in the macOS dev build, which leaves
    /// them to the Mac app.
    pub fn shortcuts_available(&self) -> bool {
        HOLDS_SHORTCUTS && self.keys_path() != Some(powerup_platform_linux::KeysPath::Unavailable)
    }

    /// The recorded shortcuts whose presses count now, in list order: the
    /// core's claim rule (DESIGN v2.74 C.5) as it reads off the portal.
    /// On the portal every usable one stays bound, and this is still the
    /// set whose presses are honoured (none while recording, the mapped
    /// ones, every one in test mode).
    fn claimed_shortcuts(&self) -> Vec<&powerup_core::shortcuts::KeyboardShortcut> {
        let ids = claimed_shortcut_ids(
            &self.config,
            self.shortcut_os,
            ClaimInput {
                portal: false,
                recording: self.shortcut_recording.is_some(),
                test_mode: self.test_mode.is_some(),
            },
        );
        self.config
            .keyboard_shortcuts
            .iter()
            .filter(|shortcut| ids.contains(&shortcut.id))
            .collect()
    }

    /// The recorded shortcuts the Wayland GlobalShortcuts portal should
    /// bind, by control id in list order (DESIGN v2.74 C.5, D): `Some`
    /// only on the portal path, with every usable one while the switch is
    /// on (each bind asks the person again, so recording and mapping don't
    /// change it; their presses are ignored then). A change in it is what
    /// rebinds; the portal reports claims and keys by control id.
    pub fn portal_shortcut_ids(&self) -> Option<Vec<String>> {
        self.shortcuts_portal().then(|| {
            claimed_shortcut_ids(
                &self.config,
                self.shortcut_os,
                ClaimInput {
                    portal: true,
                    ..ClaimInput::default()
                },
            )
        })
    }

    /// One recorded shortcut, down or up (DESIGN v2.74 C.4): only one that
    /// is recorded, usable here and claimed now counts (none while
    /// recording, so the window hears the chord); a repeat or a second down
    /// does nothing; one with no action is ignored outside test mode (the
    /// portal binds every one). Otherwise it runs as a Macro Pad key does,
    /// owned as `shortcuts/<control>`, so a held one can be Push to Talk.
    pub fn shortcut_event(&mut self, control: &str, pressed: bool) -> Vec<UiEvent> {
        let known = self
            .claimed_shortcuts()
            .iter()
            .any(|shortcut| shortcut.id == control);
        let step = self.shortcut_held.step_known(
            known,
            &KeyEvent {
                key: control.to_owned(),
                down: pressed,
                is_repeat: false,
                has_command_modifier: false,
            },
        );
        if step.phase.is_none() {
            return Vec::new();
        }
        self.shortcut_held = step.state;
        let action =
            resolve_action_or_default(&self.config.device_mappings, SHORTCUTS_PROFILE_ID, control);
        self.key_source_event(
            SHORTCUTS_PROFILE_ID,
            SHORTCUT_HOLD_PREFIX,
            control,
            action,
            pressed,
        )
    }

    /// Every key source's hold is let go (#301 plan, item 11): the machine
    /// is going to sleep, the screen locked or the session changed, or the
    /// desktop closed the portal's session, so no release would ever come.
    /// Each held shortcut ends as its release does (a Push to Talk sends
    /// what was said), and so does a hold a Macro Pad or Media Remote key owns.
    pub fn release_key_sources(&mut self) -> Vec<UiEvent> {
        let mut out = Vec::new();
        self.release_shortcuts_except(&[], &mut out);
        let owner = self.hold.owner.clone().unwrap_or_default();
        let key = [
            (KEYBOARD_PROFILE_ID, KEY_HOLD_PREFIX),
            (MEDIA_KEYS_PROFILE_ID, MEDIA_KEY_HOLD_PREFIX),
        ]
        .into_iter()
        .find_map(|(profile, prefix)| {
            owner
                .strip_prefix(prefix)
                .map(|control| (profile, prefix, control.to_owned()))
        });
        if let Some((profile, prefix, control)) = key {
            let action = resolve_action_or_default(&self.config.device_mappings, profile, &control);
            out.extend(self.key_source_event(profile, prefix, &control, action, false));
        }
        out
    }

    /// Lets go of each held shortcut that no longer counts (removed,
    /// recorded again, given None, the switch off, recording started, test
    /// mode over): the shell unregisters it, so its release would never
    /// come.
    fn release_unclaimed_shortcuts(&mut self, out: &mut Vec<UiEvent>) {
        if self.shortcut_held.held.is_empty() {
            return;
        }
        let keep: Vec<String> = self
            .claimed_shortcuts()
            .into_iter()
            .map(|shortcut| shortcut.id.clone())
            .collect();
        self.release_shortcuts_except(&keep, out);
    }

    fn release_shortcuts_except(&mut self, keep: &[String], out: &mut Vec<UiEvent>) {
        let gone: Vec<String> = self
            .shortcut_held
            .release_all()
            .into_iter()
            .filter(|id| !keep.contains(id))
            .collect();
        for control in gone {
            self.shortcut_held.held.retain(|id| id != &control);
            let action = resolve_action_or_default(
                &self.config.device_mappings,
                SHORTCUTS_PROFILE_ID,
                &control,
            );
            out.extend(self.key_source_event(
                SHORTCUTS_PROFILE_ID,
                SHORTCUT_HOLD_PREFIX,
                &control,
                action,
                false,
            ));
        }
    }

    /// The Wayland GlobalShortcuts portal binds the shortcuts here.
    pub fn shortcuts_portal(&self) -> bool {
        self.keys_path() == Some(powerup_platform_linux::KeysPath::Portal)
    }

    /// Recording now: the id recorded again, `""` for a new one.
    pub fn shortcut_recording(&self) -> Option<&str> {
        self.shortcut_recording.as_deref()
    }

    /// The shell's report of each shortcut's claim, by id. Settings
    /// changes only when the reports do.
    pub fn set_shortcut_claims(&mut self, claims: BTreeMap<String, ShortcutClaim>) -> Vec<UiEvent> {
        if claims == self.shortcut_claims {
            return Vec::new();
        }
        self.shortcut_claims = claims;
        vec![UiEvent::SettingsChanged]
    }

    /// A chord the window heard while recording, checked by the core: a
    /// new shortcut, or a new chord for `id`. A refusal keeps recording on.
    fn record_shortcut(
        &mut self,
        id: Option<&str>,
        modifiers: &[String],
        key: String,
        out: &mut Vec<UiEvent>,
    ) {
        let os = self.shortcut_os;
        let Some(modifiers) = modifiers_from_names(modifiers) else {
            out.push(UiEvent::ShortcutRefused {
                text: ShortcutRefusal::UnknownKey.text(os),
            });
            return;
        };
        let chord = Chord { modifiers, key };
        let host = ShortcutHost::on(os);
        let result = match id {
            None => add_shortcut(&self.config, chord, &host),
            Some(id) => rerecord_shortcut(&self.config, id, chord, &host),
        };
        match result {
            Ok(change) => {
                self.config = change.config;
                self.shortcut_recording = None;
                // A new chord is a new claim.
                self.shortcut_claims.remove(&change.id);
                self.save_config(out);
                out.push(UiEvent::ShortcutRecorded {
                    id: change.id,
                    caution: change.caution,
                });
                out.push(UiEvent::SettingsChanged);
            }
            Err(refusal) => out.push(UiEvent::ShortcutRefused {
                text: refusal.text(os),
            }),
        }
    }

    /// Settings' and the editor's view of the shortcuts: a claim the
    /// config decides first, then the shell's report, else `pending`.
    fn shortcuts_view(&self) -> crate::ipc::UiShortcuts {
        let os = self.shortcut_os;
        let portal = self.shortcuts_portal();
        let items = self
            .config
            .keyboard_shortcuts
            .iter()
            .map(|shortcut| {
                let claim = config_claim(&self.config, shortcut, os, portal)
                    .or_else(|| self.shortcut_claims.get(&shortcut.id).cloned())
                    .unwrap_or(ShortcutClaim::Pending);
                crate::ipc::UiShortcut {
                    id: shortcut.id.clone(),
                    name: shortcut.name.clone(),
                    label: chord_label(&shortcut.chord, os),
                    display_name: display_name(shortcut, os),
                    modifiers: modifier_names(&shortcut.chord.modifiers)
                        .into_iter()
                        .map(str::to_owned)
                        .collect(),
                    key: shortcut.chord.key.clone(),
                    claim: claim.name().to_owned(),
                    trigger: claim.trigger().map(str::to_owned),
                    mapped: resolve_action_or_default(
                        &self.config.device_mappings,
                        SHORTCUTS_PROFILE_ID,
                        &shortcut.id,
                    ) != Action::None,
                }
            })
            .collect();
        crate::ipc::UiShortcuts {
            available: self.shortcuts_available(),
            enabled: self.config.keyboard_shortcuts_enabled,
            recording: self.shortcut_recording.clone(),
            max: MAX_SHORTCUTS,
            items,
        }
    }

    fn media_key_action(&self, control: &str) -> Action {
        resolve_action_or_default(&self.config.device_mappings, MEDIA_KEYS_PROFILE_ID, control)
    }

    fn linux_view(&self) -> Option<crate::ipc::UiLinux> {
        let (_, session) = self.linux.as_ref()?;
        Some(crate::ipc::UiLinux {
            capabilities: powerup_platform_linux::probe(session),
            uinput_consented: session.uinput_consented,
            consent_text: powerup_platform_linux::uinput::CONSENT_TEXT,
        })
    }

    /// The uinput consent: saved to the prefs file, and the probe asked
    /// again with the device's access as it is now.
    fn set_uinput(&mut self, on: bool, out: &mut Vec<UiEvent>) {
        let Some((path, session)) = self.linux.as_mut() else {
            return;
        };
        let mut prefs = powerup_platform_linux::LinuxPrefs::load(path);
        prefs.uinput_consented = on;
        let saved = prefs.save(path);
        session.uinput_consented = on;
        session.uinput_writable = powerup_platform_linux::probe::uinput_writable();
        if let Err(error) = saved {
            let text = format!("PowerUp couldn't save that setting: {error}");
            self.append(TranscriptKind::Error, &text, out);
        }
        out.push(UiEvent::SettingsChanged);
    }

    /// The controller adapter's doctor message, shown in Settings →
    /// Devices; Settings is told when it changes.
    pub fn set_controller_problem(&mut self, problem: Option<String>) -> Vec<UiEvent> {
        if problem == self.controller_problem {
            return Vec::new();
        }
        self.controller_problem = problem;
        vec![UiEvent::SettingsChanged]
    }

    pub fn last_reply(&self) -> &str {
        &self.last_reply
    }

    /// Hook read-back (DESIGN v2.58): the app sets it before `launch` on
    /// Windows and Linux; tests set one with sandboxed paths and mock
    /// sockets. Without one there is no listener and no Install.
    ///
    /// The stored Claude Code settings folder applies at once, before the
    /// first `sync_listener` (DESIGN v2.71 B).
    pub fn set_read_back(&mut self, mut read_back: ReadBack) {
        let _ = read_back.use_settings_folder(self.config.claude_config_dir.as_deref());
        self.read_back = Some(read_back);
    }

    /// The `CLAUDE_CONFIG_DIR` hint Settings shows (tests set their own).
    pub fn set_config_dir_hint(&mut self, hint: Option<String>) {
        self.config_dir_hint = hint.filter(|value| !value.trim().is_empty());
    }

    /// The read-back, for what only it knows (tests read its hooks host).
    pub fn read_back(&self) -> Option<&ReadBack> {
        self.read_back.as_ref()
    }

    /// What an ACP agent's environment is built from and where its
    /// program is looked for (DESIGN v2.67 B, C). The app sets this
    /// process's own before `launch`.
    pub fn set_agent_environment(&mut self, environment: AgentEnvironment) {
        self.agent_environment = environment;
        self.agent_command_cache = None;
    }

    /// The harness kind Settings chose.
    fn active_kind(&self) -> HarnessKind {
        HarnessKind::from_setting(&self.config.harness_kind)
    }

    /// The ACP agent's command line while the ACP kind is chosen (DESIGN
    /// v2.67 C); `None` then means its program wasn't found.
    fn acp_agent_command(&self) -> Option<Vec<String>> {
        if self.active_kind() != HarnessKind::Acp {
            return None;
        }
        let launch = agent_launch(&self.config.acp_agent, &self.config.acp_custom_command)?;
        let environment = &self.agent_environment;
        agent_command(
            &launch,
            &|program| self.host.resolve(program),
            &|path| path.is_file(),
            environment.home.as_deref(),
            environment.windows,
        )
    }

    /// `acp_agent_command`, from the cache when it was found for the same
    /// agent and custom command (`feed` only).
    fn cached_acp_agent_command(&mut self) -> Option<Vec<String>> {
        if self.active_kind() != HarnessKind::Acp {
            return None;
        }
        if let Some(cache) = &self.agent_command_cache {
            if cache.agent == self.config.acp_agent
                && cache.custom_command == self.config.acp_custom_command
            {
                return cache.command.clone();
            }
        }
        let command = self.acp_agent_command();
        self.agent_command_cache = Some(AgentCommandCache {
            agent: self.config.acp_agent.clone(),
            custom_command: self.config.acp_custom_command.clone(),
            command: command.clone(),
        });
        command
    }

    fn context(&self) -> SessionContext {
        self.context_with(self.acp_agent_command())
    }

    fn context_with(&self, acp_agent_command: Option<Vec<String>>) -> SessionContext {
        let claude = self.driver.snapshot();
        SessionContext {
            settings: session_settings(&self.config),
            claude: HarnessSnapshot {
                state: claude.state,
                session_id: claude.session_id.clone(),
                model_name: claude.model_name.clone(),
                supports_effort: true,
            },
            acp: self.acp.as_ref().map(|acp| {
                let snapshot = acp.snapshot();
                HarnessSnapshot {
                    state: snapshot.state,
                    session_id: snapshot.session_id.clone(),
                    model_name: snapshot.model_name.clone(),
                    supports_effort: false,
                }
            }),
            acp_agent_command,
            now: seconds_since_1970() - SECONDS_FROM_1970_TO_2001,
        }
    }

    /// The chosen harness as the header and protocol clients see it.
    fn active_harness(&self) -> ActiveHarness {
        match self.active_kind() {
            HarnessKind::Claude => {
                let claude = self.driver.snapshot();
                ActiveHarness {
                    state: claude.state,
                    session_id: claude.session_id.clone(),
                    model_name: claude.model_name.clone(),
                    cost_usd: claude.total_cost_usd,
                    reports_cost_usd: true,
                    total_tokens: 0,
                }
            }
            // ACP reports tokens, never dollars (HK-142).
            HarnessKind::Acp => match self.acp.as_ref().map(AcpDriver::snapshot) {
                Some(acp) => ActiveHarness {
                    state: acp.state,
                    session_id: acp.session_id.clone(),
                    model_name: acp.model_name.clone(),
                    cost_usd: 0.0,
                    reports_cost_usd: false,
                    total_tokens: acp.total_tokens,
                },
                None => ActiveHarness {
                    state: HarnessState::Stopped,
                    session_id: None,
                    model_name: None,
                    cost_usd: 0.0,
                    reports_cost_usd: false,
                    total_tokens: 0,
                },
            },
        }
    }

    /// App launch: the project's history, then the session if one can
    /// start (AppState's order).
    pub fn launch(&mut self) -> Vec<UiEvent> {
        let mut out = Vec::new();
        if let Some(project) = self.config.project_dir.clone() {
            self.show_project(&project, true, &mut out);
        }
        let effects = self.session.start_session_if_needed(&self.context());
        self.carry_out(effects, &mut out);
        self.sync_listener(&mut out);
        // The Output speakers are listed at once (DESIGN v2.66 D).
        self.ask_for_outputs();
        // Remote mode looks for cmux at once, as macOS does at launch.
        if self.is_remote() {
            self.queue_remote_refresh();
        }
        self.finish(&mut out);
        out
    }

    /// One command from the web view. The web view's answer to a Send
    /// Prompt Box press (what the box held, or that it was empty) is that
    /// press's entry (DESIGN v2.57).
    pub fn command(&mut self, command: UiCommand) -> Vec<UiEvent> {
        let answers_send_draft = match &command {
            UiCommand::NothingToSend => true,
            UiCommand::Intent { name, .. } => name == "sendPrompt",
            _ => false,
        };
        if answers_send_draft {
            if let Some(owner) = self.send_draft_activity.take() {
                let mut out = Vec::new();
                self.record_capture(Some(owner), &mut out, |runtime, out| {
                    let events = runtime.run_command(command);
                    out.extend(events);
                });
                return out;
            }
        }
        self.run_command(command)
    }

    fn run_command(&mut self, command: UiCommand) -> Vec<UiEvent> {
        let mut out = Vec::new();
        let effects = match command {
            UiCommand::Intent { name, text } => match intent_from_command(&name, text.as_deref()) {
                Some(intent) => self.deliver(intent, &mut out),
                None => Vec::new(),
            },
            UiCommand::UpdateSettings { changes } => self.update_settings(changes, &mut out),
            UiCommand::TestVoice => {
                self.say(TEST_VOICE_PHRASE, Some("en"), &mut out);
                Vec::new()
            }
            UiCommand::TestSpeaker => {
                self.test_speaker(&mut out);
                Vec::new()
            }
            UiCommand::MeterInput { on } => {
                let now = self.meter_now();
                if on {
                    // A new lease (not a renewal) tries a failed device
                    // again and lists the speakers (DESIGN v2.66 D) and the
                    // microphones (v2.72 H) again.
                    if !self.meter_until.is_some_and(|until| now < until) {
                        self.meter_failed = None;
                        self.ask_for_outputs();
                        self.list_inputs(&mut out);
                    }
                    self.meter_until = Some(now + METER_LEASE);
                } else {
                    self.meter_until = None;
                }
                Vec::new()
            }
            UiCommand::SetTestMode { on } => {
                self.set_test_mode(on, &mut out);
                Vec::new()
            }
            UiCommand::OpenBluetoothSettings => {
                if self.bluetooth_settings {
                    self.bluetooth_due = true;
                    if self.bluetooth_problem.take().is_some() {
                        out.push(UiEvent::SettingsChanged);
                    }
                }
                Vec::new()
            }
            UiCommand::DownloadModel { id } => {
                if self.download.is_none() {
                    self.download = Some(UiDownload {
                        id: id.clone(),
                        done: 0,
                        total: 0,
                    });
                    self.download_job = Some(id);
                    out.push(UiEvent::Download {
                        download: self.download.clone(),
                    });
                }
                Vec::new()
            }
            UiCommand::NothingToSend => {
                // Remote mode: the prompt box is the target's own input line,
                // where dictation typed; an empty box here sends that.
                if self.is_remote() {
                    self.append(TranscriptKind::System, REMOTE_ENTER_SENT, &mut out);
                    self.haptic(CAPTURE_HAPTIC);
                    self.queue_remote_key(RemoteKey::Enter);
                } else {
                    // The web view answers this when the box is empty, and
                    // also when it holds words but there is no folder yet.
                    let reason = if self.can_accept_input() {
                        PROMPT_BOX_EMPTY
                    } else {
                        NO_FOLDER_YET
                    };
                    self.gather(ActivityStep::Refused {
                        reason: reason.to_owned(),
                    });
                    self.error_haptic();
                }
                Vec::new()
            }
            UiCommand::RefreshRemote => {
                self.queue_remote_refresh();
                Vec::new()
            }
            UiCommand::InstallHooks => {
                self.install_hooks(&mut out);
                Vec::new()
            }
            UiCommand::RemoveHooks => {
                self.remove_hooks(&mut out);
                Vec::new()
            }
            UiCommand::RemoveOldHooks => {
                self.remove_old_hooks(&mut out);
                Vec::new()
            }
            UiCommand::RescanProfiles => {
                self.rescan_profiles();
                self.reapply_profiles(&mut out);
                out.push(UiEvent::SettingsChanged);
                Vec::new()
            }
            UiCommand::SetControllerProfile { device, profile } => {
                match profile.filter(|id| !id.trim().is_empty()) {
                    Some(id) => {
                        self.config.controller_profiles.insert(device, id);
                    }
                    None => {
                        self.config.controller_profiles.remove(&device);
                    }
                }
                self.save_config(&mut out);
                self.reapply_profiles(&mut out);
                out.push(UiEvent::SettingsChanged);
                Vec::new()
            }
            UiCommand::ShowProfilesFolder => {
                self.show_profiles_folder(&mut out);
                Vec::new()
            }
            UiCommand::OpenLink { url } => {
                // Only a web address; anything else is dropped without a
                // word, as macOS discards it. No activity line (v2.57 C).
                if web_link(&url) {
                    self.link_due = Some(url);
                }
                Vec::new()
            }
            UiCommand::SetAction {
                profile,
                control,
                action,
            } => {
                // A shortcut's action only for one that is recorded, so no
                // mapping outlives its shortcut.
                let recorded = profile != SHORTCUTS_PROFILE_ID
                    || self
                        .config
                        .keyboard_shortcuts
                        .iter()
                        .any(|shortcut| shortcut.id == control);
                if let Some(action) = action.core().filter(|_| recorded) {
                    let fallback = self.own_layout(&profile).cloned();
                    set_action_with(
                        &mut self.config,
                        &profile,
                        &control,
                        action,
                        fallback.as_ref(),
                    );
                    self.save_config(&mut out);
                    out.push(UiEvent::SettingsChanged);
                }
                Vec::new()
            }
            UiCommand::SetUinput { on } => {
                self.set_uinput(on, &mut out);
                Vec::new()
            }
            UiCommand::SetPlugin { key, enabled } => {
                self.config =
                    powerup_core::inventory::set_plugin_enabled(&self.config, &key, enabled);
                self.save_config(&mut out);
                self.reapply_profiles(&mut out);
                out.push(UiEvent::SettingsChanged);
                Vec::new()
            }
            UiCommand::ResetMapping { profile } => {
                reset_mapping(&mut self.config, &profile);
                self.save_config(&mut out);
                out.push(UiEvent::SettingsChanged);
                Vec::new()
            }
            UiCommand::SetShortcutRecording { on, id } => {
                let recording = on.then(|| id.unwrap_or_default());
                // Recording turns test mode off (DESIGN v2.74 E.6), and
                // holds no shortcut, so the window hears the chord.
                if on {
                    self.set_test_mode(false, &mut out);
                }
                if recording != self.shortcut_recording {
                    self.shortcut_recording = recording;
                    out.push(UiEvent::SettingsChanged);
                }
                Vec::new()
            }
            UiCommand::AddShortcut { modifiers, key } => {
                self.record_shortcut(None, &modifiers, key, &mut out);
                Vec::new()
            }
            UiCommand::RerecordShortcut { id, modifiers, key } => {
                self.record_shortcut(Some(&id), &modifiers, key, &mut out);
                Vec::new()
            }
            UiCommand::RenameShortcut { id, name } => {
                self.config = rename_shortcut(&self.config, &id, name.as_deref());
                self.save_config(&mut out);
                out.push(UiEvent::SettingsChanged);
                Vec::new()
            }
            UiCommand::RemoveShortcut { id } => {
                self.config = remove_shortcut(&self.config, &id);
                self.shortcut_claims.remove(&id);
                if self.shortcut_recording.as_deref() == Some(id.as_str()) {
                    self.shortcut_recording = None;
                }
                self.save_config(&mut out);
                out.push(UiEvent::SettingsChanged);
                Vec::new()
            }
            UiCommand::AskShortcutsAgain => {
                // A declined bind reads as asked for again; the shell binds
                // on its next sync.
                let before = self.shortcut_claims.len();
                self.shortcut_claims
                    .retain(|_, claim| *claim != ShortcutClaim::Declined);
                if self.shortcut_claims.len() != before {
                    out.push(UiEvent::SettingsChanged);
                }
                Vec::new()
            }
            UiCommand::SetDeviceTrust { profile, trusted } => {
                self.config =
                    powerup_core::inventory::set_device_trusted(&self.config, &profile, trusted);
                self.save_config(&mut out);
                out.push(UiEvent::SettingsChanged);
                Vec::new()
            }
            UiCommand::AnswerPermission { allow } => self
                .session
                .answer_pending_permission(&self.context(), allow),
            UiCommand::ToggleVoice { mode } => self.toggle_voice(mode, &mut out),
            UiCommand::AdoptProject { path } => match placed_folder(&path) {
                Some(path) => self.session.adopt_project(&self.context(), &path, true),
                None => {
                    self.append(
                        TranscriptKind::Error,
                        &format!("{path} isn't a folder PowerUp can open."),
                        &mut out,
                    );
                    Vec::new()
                }
            },
        };
        self.carry_out(effects, &mut out);
        // A command may have left a held shortcut unclaimed (removed,
        // recorded again, given None, the switch, recording, test mode).
        self.release_unclaimed_shortcuts(&mut out);
        self.finish(&mut out);
        out
    }

    /// The capture that just ended, for the recognizer; taken once.
    pub fn take_job(&mut self) -> Option<TranscribeJob> {
        self.job.take()
    }

    /// Where input can go: a project folder, or remote mode (macOS
    /// `canAcceptInput`).
    pub fn can_accept_input(&self) -> bool {
        self.config.project_dir.is_some() || self.config.control_mode == "remote"
    }

    /// Start a capture, or stop the running one whatever its mode (the
    /// mic button and the shortcuts, which have no press/release pair).
    fn toggle_voice(&mut self, mode: VoiceMode, out: &mut Vec<UiEvent>) -> Vec<SessionEffect> {
        // A toggle capture makes no feed entry, and a toggle stop takes a
        // hold's capture away from its control.
        self.capture_activity = None;
        if self.voice.mode.is_some() {
            // A toggle stop ends a hold too: no stale owner may cancel the
            // next capture (HK-032).
            self.hold = HoldState::default();
            return self.end_capture(out);
        }
        self.begin_capture(mode, out)
    }

    /// Starts a capture where input can go and nothing is still being
    /// transcribed. The session sees the begin intent (it disarms a pending
    /// Confirm); the voice stops so the mic never hears it; the pad gives
    /// its cue.
    fn begin_capture(&mut self, mode: VoiceMode, out: &mut Vec<UiEvent>) -> Vec<SessionEffect> {
        if self.voice.mode.is_some() || !self.can_accept_input() || self.voice.transcribing {
            let reason = if self.voice.transcribing {
                STILL_TRANSCRIBING
            } else {
                NO_FOLDER_YET
            };
            let owner = self.capture_activity.take();
            self.record_capture(owner, out, |runtime, _| {
                runtime.gather(ActivityStep::Refused {
                    reason: reason.to_owned(),
                })
            });
            return Vec::new();
        }
        let effects = self
            .session
            .handle_intent(&self.context(), &Intent::BeginVoiceCapture(mode.core()));
        // Never talk over the capture: a summary still being made mustn't
        // start speaking mid-recording either (macOS `startPushToTalk`).
        self.cancel_pending_summary();
        self.speech.stop();
        // The meter gives the microphone to the capture; `finish` starts
        // it again once the capture is over.
        self.stop_meter(out);
        match self
            .audio
            .start(self.config.audio_input_uid.as_deref(), CAPTURE_RATE)
        {
            Ok(()) => {
                self.draft_targets_remote = mode == VoiceMode::Draft && self.is_remote();
                self.voice = UiVoice {
                    mode: Some(mode),
                    transcribing: false,
                };
                out.push(UiEvent::Voice { voice: self.voice });
                self.haptic(CAPTURE_HAPTIC);
            }
            Err(error) => {
                self.hold = HoldState::default();
                let message = format!("Couldn't start the microphone: {error}");
                let owner = self.capture_activity.take();
                self.record_capture(owner, out, |runtime, out| {
                    runtime.append(TranscriptKind::Error, &message, out)
                });
            }
        }
        effects
    }

    /// Ends the running capture and hands its samples to the recognizer.
    fn end_capture(&mut self, out: &mut Vec<UiEvent>) -> Vec<SessionEffect> {
        let Some(running) = self.voice.mode else {
            return Vec::new();
        };
        let effects = self
            .session
            .handle_intent(&self.context(), &Intent::EndVoiceCapture);
        let samples = self.audio.stop();
        self.transcribing_activity = self.capture_activity.take();
        self.voice = UiVoice {
            mode: None,
            transcribing: true,
        };
        self.job = Some(TranscribeJob {
            mode: running,
            samples,
            sample_rate: CAPTURE_RATE,
            locale: self.config.locale_id.clone(),
        });
        out.push(UiEvent::Voice { voice: self.voice });
        effects
    }

    /// A second hold press: the half sentence is dropped, never sent or
    /// drafted, and the pad buzzes twice (macOS `cancelHoldCapture`).
    fn cancel_capture(&mut self, out: &mut Vec<UiEvent>) {
        if self.voice.mode.is_some() {
            self.audio.stop();
            self.voice = UiVoice::default();
            out.push(UiEvent::Voice { voice: self.voice });
        }
        out.push(UiEvent::Notice {
            text: String::from(CANCEL_NOTICE),
        });
        self.error_haptic();
    }

    /// The recognizer's answer for a capture. Words in draft mode go to
    /// the prompt box, in send mode to the session; nothing heard is the
    /// error haptic and nothing else (DESIGN v2.35).
    pub fn transcribed(&mut self, mode: VoiceMode, result: Result<String, String>) -> Vec<UiEvent> {
        let mut out = Vec::new();
        self.voice.transcribing = false;
        out.push(UiEvent::Voice { voice: self.voice });
        let owner = self.transcribing_activity.take();
        self.record_capture(owner, &mut out, |runtime, out| match result {
            Err(error) => runtime.append(TranscriptKind::Error, &error, out),
            Ok(text) => match (capture_outcome(Some(&text)), mode) {
                // Remote mode: typed into the target without Enter, for
                // review there (macOS `stopRemoteDraftDictation`).
                (CaptureOutcome::Send(text), VoiceMode::Draft)
                    if std::mem::take(&mut runtime.draft_targets_remote) =>
                {
                    let note = format!("{REMOTE_DICTATED} {text}");
                    runtime.append(TranscriptKind::System, &note, out);
                    runtime.queue_remote_text(text, false);
                    runtime.haptic(CAPTURE_HAPTIC);
                }
                (CaptureOutcome::Send(text), VoiceMode::Draft) => {
                    runtime.gather(ActivityStep::Drafted { text: text.clone() });
                    out.push(UiEvent::Dictated { text })
                }
                (CaptureOutcome::Send(text), VoiceMode::Send) => {
                    let effects = runtime
                        .session
                        .handle_intent(&runtime.context(), &Intent::SendPrompt(text));
                    runtime.carry_out(effects, out);
                }
                (CaptureOutcome::NothingHeard, _) => {
                    runtime.carry_out(vec![SessionEffect::ErrorHaptic], out)
                }
            },
        });
        self.finish(&mut out);
        out
    }

    /// What the harness did since the last call.
    pub fn poll(&mut self) -> Vec<UiEvent> {
        let mut out = Vec::new();
        for event in self.controllers.poll() {
            self.controller_event(event, &mut out);
        }
        self.sync_slot(&mut out);
        if self.second_buzz.is_some_and(|due| Instant::now() >= due) {
            self.second_buzz = None;
            self.haptic(ERROR_BUZZ);
        }
        if self
            .remote_turn_check_due
            .is_some_and(|due| Instant::now() >= due)
        {
            self.remote_turn_check_due = None;
            let effects = self.session.remote_turn_check(&self.context());
            self.carry_out(effects, &mut out);
        }
        self.drain_read_back(&mut out);
        self.poll_harnesses(&mut out);
        self.finish(&mut out);
        self.read_meter(&mut out);
        // Settings → Devices on screen keeps the speakers fresh.
        if self.meter_until.is_some() {
            self.want_fresh_outputs();
        }
        out
    }

    /// The process host, polled once for both drivers (DESIGN v2.67 F):
    /// their timers first, then each event goes to the driver that owns its
    /// process. `ClaudeDriver::poll` would drain the host and drop the
    /// agent's events (HK-445). An event nobody owns is dropped.
    fn poll_harnesses(&mut self, out: &mut Vec<UiEvent>) {
        let now = Instant::now();
        self.driver.tick(&mut self.host, now);
        if let Some(acp) = self.acp.as_mut() {
            let events = acp.tick(&mut self.host, now);
            self.feed(HarnessKind::Acp, events, out);
        }
        for event in self.host.poll() {
            let process = event.process();
            if self.driver.owns(process) {
                let events = self.driver.handle(&mut self.host, event);
                self.feed(HarnessKind::Claude, events, out);
            } else if let Some(acp) = self.acp.as_mut().filter(|acp| acp.owns(process)) {
                let events = acp.handle(&mut self.host, event);
                self.feed(HarnessKind::Acp, events, out);
            }
        }
    }

    /// One event from the chosen harness, delivered as `poll` delivers the
    /// drivers'. It is how the tests reach the session without a process.
    pub fn harness_event(&mut self, event: HarnessEvent) -> Vec<UiEvent> {
        let mut out = Vec::new();
        self.feed(self.active_kind(), vec![event], &mut out);
        self.finish(&mut out);
        out
    }

    /// The app is quitting: the meter stops and the session ends as the
    /// session rules say. Speech stops and the speaker route is released:
    /// Tauri never drops the managed runtime on quit, so the synthesizer's
    /// `Drop` doesn't run, and Linux's private speech-dispatcher (DESIGN
    /// v2.66 C) would outlive PowerUp until its idle timeout.
    pub fn shutdown(&mut self) {
        self.meter_until = None;
        self.stop_meter(&mut Vec::new());
        if let Some(read_back) = self.read_back.as_mut() {
            read_back.stop();
        }
        self.cancel_pending_summary();
        let effects = self.session.shutdown(&self.context());
        let mut out = Vec::new();
        self.carry_out(effects, &mut out);
        self.speech.stop();
        self.speech.set_output(None);
    }

    pub fn snapshot(&self) -> Snapshot {
        Snapshot {
            entries: self.entries.clone(),
            live: self.live.clone(),
            last_reply: self.last_reply.clone(),
            status: self.status(),
            permission: self.pending.as_ref().map(UiPermission::from),
            voice: self.voice,
            activity: self.activity.iter().map(UiActivity::from).collect(),
        }
    }

    /// The status pill's state (the core's `derived_status`).
    fn app_status(&self) -> AppStatus {
        let working = derived_is_working(
            self.active_harness().state,
            self.is_remote(),
            self.remote_turn_active,
        );
        derived_status(
            self.slot.is_some(),
            self.voice.mode.is_some(),
            self.speech.is_speaking(),
            working,
        )
    }

    pub fn status(&self) -> UiStatus {
        let harness = self.active_harness();
        UiStatus {
            status: self.app_status().name(),
            harness_state: harness_state_name(harness.state),
            model: model_chip_label(&self.config.model, harness.model_name.as_deref()),
            effort: self.config.effort.clone(),
            permission_mode: self.config.permission_mode.clone(),
            control_mode: self.config.control_mode.clone(),
            session_id: harness.session_id.clone(),
            cost_usd: harness.cost_usd,
            reports_cost_usd: harness.reports_cost_usd,
            total_tokens: u64::try_from(harness.total_tokens).unwrap_or(0),
            project_dir: self.config.project_dir.clone(),
            harness_kind: self.config.harness_kind.clone(),
            acp_agent: self.config.acp_agent.clone(),
            remote_target_kind: self.config.remote_target_kind.clone(),
            remote_workspace: self.config.remote_cmux_workspace.clone(),
            remote_app: self.config.remote_app_bundle_id.clone(),
            controller: self.controller_chip(),
            remote_focus: self
                .session
                .remote_focus_label()
                .filter(|_| self.is_remote()),
            tts_enabled: self.config.tts_enabled,
        }
    }

    /// The end of a delivery: a deferred effort restart, the header if it
    /// changed, the session if protocol clients haven't heard it, then the
    /// input level meter.
    fn finish(&mut self, out: &mut Vec<UiEvent>) {
        if std::mem::take(&mut self.effort_restart_due) {
            let effects = self.session.deferred_effort_restart(&self.context());
            self.carry_out(effects, out);
        }
        self.update_status(out);
        self.broadcast_session_if_changed();
        self.sync_meter(out);
    }

    /// Runs the input level meter while it should run (DESIGN v2.53): a
    /// live lease from Settings → Devices, the window on screen and no
    /// capture running. It follows the Input pick; a device whose meter
    /// failed isn't tried again until a new lease.
    fn sync_meter(&mut self, out: &mut Vec<UiEvent>) {
        let now = self.meter_now();
        if self.meter_until.is_some_and(|until| now >= until) {
            self.meter_until = None;
        }
        let wanted = self.meter_until.is_some() && self.window_shown && self.voice.mode.is_none();
        let device = self.config.audio_input_uid.clone();
        if !wanted || self.meter_on.as_ref().is_some_and(|on| *on != device) {
            self.stop_meter(out);
        }
        if !wanted || self.meter_on.is_some() {
            return;
        }
        if self.meter_failed.as_ref() == Some(&device) {
            return;
        }
        match self.meter.start(device.as_deref()) {
            Ok(()) => {
                self.meter_on = Some(device);
                self.meter_failed = None;
                self.meter_due = Some(now);
            }
            Err(error) => {
                self.meter_failed = Some(device);
                out.push(UiEvent::InputLevel {
                    level: None,
                    problem: Some(format!("Couldn't check the microphone: {error}")),
                });
            }
        }
    }

    /// Stops the meter if it runs, and tells the window the bar is idle.
    fn stop_meter(&mut self, out: &mut Vec<UiEvent>) {
        if self.meter_on.take().is_some() {
            self.meter.stop();
            self.meter_due = None;
            out.push(UiEvent::InputLevel {
                level: None,
                problem: None,
            });
        }
    }

    /// The meter's level, at most every [`METER_INTERVAL`]. A meter whose
    /// microphone stopped is stopped and says why.
    fn read_meter(&mut self, out: &mut Vec<UiEvent>) {
        let now = self.meter_now();
        if self.meter_on.is_none() || self.meter_due.is_some_and(|due| now < due) {
            return;
        }
        match self.meter.level() {
            Ok(level) => {
                self.meter_due = Some(now + METER_INTERVAL);
                out.push(UiEvent::InputLevel {
                    level: Some(level),
                    problem: None,
                });
            }
            Err(error) => {
                let device = self.meter_on.take().unwrap_or_default();
                self.meter.stop();
                self.meter_due = None;
                self.meter_failed = Some(device);
                out.push(UiEvent::InputLevel {
                    level: None,
                    problem: Some(format!("Couldn't check the microphone: {error}")),
                });
            }
        }
    }

    /// The meter's clock: the real one, plus what a test advanced it by.
    fn meter_now(&self) -> Instant {
        Instant::now() + self.meter_clock
    }

    /// Moves the meter's clock (its lease and its reads, and the Output
    /// list's age, DESIGN v2.66 D) forward by `by`: a test seam, so a test
    /// of the lease neither sleeps nor races a busy machine.
    pub fn advance_meter_clock(&mut self, by: Duration) {
        self.meter_clock += by;
    }

    /// The window was hidden to the tray (`false`) or shown again: the
    /// meter runs only while it is on screen, whatever the web view's
    /// timers do meanwhile.
    pub fn set_window_shown(&mut self, shown: bool) -> Vec<UiEvent> {
        let mut out = Vec::new();
        self.window_shown = shown;
        self.sync_meter(&mut out);
        // Nobody sees test mode's reports on a hidden window, and the pad
        // would seem dead: it turns off (DESIGN v2.55).
        if !shown {
            self.set_test_mode(false, &mut out);
            // A hidden window hears no chord: recording ends (DESIGN v2.74
            // E.6).
            if self.shortcut_recording.take().is_some() {
                out.push(UiEvent::SettingsChanged);
            }
            self.release_unclaimed_shortcuts(&mut out);
        }
        out
    }

    /// The button editor's Test buttons (DESIGN v2.55). Turning it on is
    /// refused while a capture runs or is being transcribed, so a live hold
    /// keeps its release; the window hears `test: None` and a notice.
    /// Turning it off drops the test state: a control still held then
    /// releases into the live hold rule, which has no owner, so nothing
    /// happens.
    fn set_test_mode(&mut self, on: bool, out: &mut Vec<UiEvent>) {
        if !on {
            if self.test_mode.take().is_some() {
                out.push(UiEvent::TestMode { test: None });
            }
            return;
        }
        if self.voice.mode.is_some() || self.voice.transcribing {
            out.push(UiEvent::TestMode { test: None });
            out.push(UiEvent::Notice {
                text: String::from(TEST_MODE_REFUSED),
            });
            return;
        }
        // Nothing live is recording, but a hold whose press started nothing
        // (no project folder yet, or words still on their way then) may
        // still own the live rule. Its release now goes to the test state,
        // so drop it here: no stale owner may cancel the next capture once
        // test mode is off (HK-032).
        self.hold = HoldState::default();
        let test = self.test_mode.get_or_insert_with(TestMode::default);
        out.push(UiEvent::TestMode {
            test: Some(test.view()),
        });
    }

    /// While test mode is on, one press or release is reported instead of
    /// run: it steps the test state and the window hears what it would have
    /// done. Nothing else happens: no capture, haptic, light, notice or
    /// session effect. False when test mode is off.
    fn report_test_press(
        &mut self,
        press: (&str, &str),
        hold_control: &str,
        action: &Action,
        phase: ControlPhase,
        out: &mut Vec<UiEvent>,
    ) -> bool {
        let toggle_active = self.voice.mode.is_some() && self.hold.owner.is_none();
        let Some(test) = self.test_mode.as_mut() else {
            return false;
        };
        let step = test.state.step(action, hold_control, phase, toggle_active);
        test.state = step.state;
        let effect = step.report.effect;
        test.last = Some(UiPress {
            profile: press.0.to_owned(),
            control: press.1.to_owned(),
            phase: match phase {
                ControlPhase::Began => "began",
                ControlPhase::Ended => "ended",
            },
            action: UiAction::from_core(action),
            effect: effect.name(),
            mode: match effect {
                HoldEffect::BeginCapture(mode) => Some(VoiceMode::from_core(mode)),
                _ => None,
            },
        });
        out.push(UiEvent::TestMode {
            test: Some(test.view()),
        });
        true
    }

    /// Whether this system can open its Bluetooth settings (the app finds
    /// out at launch: Windows can; Linux when a panel is installed).
    pub fn set_bluetooth_settings(&mut self, available: bool) {
        self.bluetooth_settings = available;
    }

    /// Open Bluetooth Settings was pressed, for the app to run off the
    /// lock; taken once.
    pub fn take_bluetooth(&mut self) -> bool {
        std::mem::take(&mut self.bluetooth_due)
    }

    /// The Bluetooth settings didn't open: Settings → Devices says why.
    pub fn bluetooth_failed(&mut self, error: String) -> Vec<UiEvent> {
        self.bluetooth_problem = Some(format!("Couldn't open Bluetooth settings: {error}"));
        vec![UiEvent::SettingsChanged]
    }

    /// A listing of the Output speakers is wanted, for the app to run off
    /// the lock (it can take a second); taken once, and not while one runs
    /// (DESIGN v2.66 D).
    pub fn take_output_listing(&mut self) -> bool {
        if !std::mem::take(&mut self.output_listing_due) || self.output_listing_in_flight {
            return false;
        }
        self.output_listing_in_flight = true;
        true
    }

    /// The app's listing of the Output speakers answered. A failed one
    /// keeps the list as it was and announces nothing; one that worked
    /// replaces it, and the chosen speaker's unplug or return is a System
    /// note in macOS's words (HK-046).
    pub fn outputs_listed(&mut self, result: PlatformResult<Vec<AudioDevice>>) -> Vec<UiEvent> {
        let mut out = Vec::new();
        self.output_listing_in_flight = false;
        self.outputs_listed_at = Some(self.meter_now());
        let Ok(outputs) = result else {
            return out;
        };
        let changed = !self.outputs_known || outputs != self.outputs;
        self.outputs = outputs;
        self.outputs_known = true;
        self.sync_output();
        let chosen = self.config.audio_output_uid.clone();
        let name = chosen.as_deref().and_then(|uid| {
            self.outputs
                .iter()
                .find(|device| device.uid == uid)
                .map(|device| device.name.clone())
        });
        match self
            .output_availability
            .check(chosen.as_deref(), name.is_some())
        {
            Some(Availability::BecameUnavailable) => {
                self.append(TranscriptKind::System, SPEAKER_GONE_NOTE, &mut out)
            }
            Some(Availability::BecameAvailable) => {
                let note = speaker_back_note(name.as_deref());
                self.append(TranscriptKind::System, &note, &mut out);
            }
            None => {}
        }
        if changed {
            out.push(UiEvent::SettingsChanged);
        }
        out
    }

    /// Lists the microphones again (DESIGN v2.72 H). A failed listing keeps
    /// the list as it was; one that differs from what the builds serve
    /// (empty before any listing worked) tells the window to read
    /// Settings. A build's own listing drops that event: the build serves
    /// the new list itself.
    fn list_inputs(&mut self, out: &mut Vec<UiEvent>) {
        self.inputs_tried = true;
        let Ok(inputs) = self.audio.devices() else {
            return;
        };
        if self.inputs != inputs {
            self.inputs = inputs;
            out.push(UiEvent::SettingsChanged);
        }
    }

    /// Asks for a listing of the speakers, unless one is running: its
    /// answer is fresh, and is checked against the pick as it is then.
    fn ask_for_outputs(&mut self) {
        if !self.output_listing_in_flight {
            self.output_listing_due = true;
        }
    }

    /// Asks for a listing when the speakers as last listed are older than
    /// [`OUTPUT_LIST_TTL`], or were never listed.
    fn want_fresh_outputs(&mut self) {
        let stale = self
            .outputs_listed_at
            .is_none_or(|listed| self.meter_now() >= listed + OUTPUT_LIST_TTL);
        if stale {
            self.ask_for_outputs();
        }
    }

    /// Points the synthesizer at the Output pick before it speaks (HK-045,
    /// macOS `preferredOutputDeviceID`). A stale list asks for a new one;
    /// this utterance doesn't wait for it.
    fn route_output(&mut self) {
        self.want_fresh_outputs();
        self.sync_output();
    }

    /// Points the synthesizer at the chosen speaker when it was last
    /// listed, else the system default. Also run when the list or the
    /// pick changes, so an adapter that must prepare a route (Linux's
    /// private speech-dispatcher, DESIGN v2.66 C) has it ready before the
    /// next reply.
    fn sync_output(&mut self) {
        let uid = self
            .config
            .audio_output_uid
            .as_deref()
            .filter(|uid| self.outputs.iter().any(|device| device.uid == *uid));
        self.speech.set_output(uid);
    }

    /// Reads the profiles folder again (DESIGN v2.60 B): at start-up and on
    /// Rescan. With no store there is no folder, and nothing changes.
    pub fn rescan_profiles(&mut self) {
        let Some(store) = &self.store else { return };
        let (sources, unopened) = read_profile_sources(&store.profiles_dir());
        let mut load = load_profiles(sources);
        load.problems.extend(unopened);
        load.problems
            .sort_by(|a, b| a.file_name.as_bytes().cmp(b.file_name.as_bytes()));
        self.profile_load = load;
    }

    /// The profile file a profile id has, when it isn't a built-in one
    /// (DESIGN v2.63 D): the registered device in the slot's, else a kept
    /// profiles-folder file's, else a connected registered device's (the
    /// newest), else one a registration brought earlier. As on macOS
    /// `activeAction`, a registration takes a file's place only while it
    /// holds the slot, so a script that nobody picked never changes how a
    /// pad on that file resolves its buttons (ADR 0013). No registration
    /// has a built-in id: the core refuses one at `registerDevice`
    /// (`malformed_profile`), so a built-in profile is never stood in for.
    fn own_profile(&self, profile_id: &str) -> Option<&ProfileFile> {
        self.registration_for(profile_id)
            .or_else(|| self.file_profile(profile_id))
            .or_else(|| self.registered_profiles.get(profile_id))
    }

    /// A kept profiles-folder file with this id.
    fn file_profile(&self, profile_id: &str) -> Option<&ProfileFile> {
        self.profile_load
            .profiles
            .iter()
            .find(|loaded| loaded.file.profile.id == profile_id)
            .map(|loaded| &loaded.file)
    }

    /// The connected registration that stands for a profile id in
    /// [`Runtime::own_profile`]: the one in the slot, else, when no
    /// profiles-folder file has the id, the newest connected one.
    fn registration_for(&self, profile_id: &str) -> Option<&ProfileFile> {
        let slot = self.slot.as_deref();
        let matching = self
            .registered
            .values()
            .filter(|device| device.file.profile.id == profile_id);
        if let Some(slotted) = matching
            .clone()
            .find(|device| Some(device.id.as_str()) == slot)
        {
            return Some(&slotted.file);
        }
        if self.file_profile(profile_id).is_some() {
            return None;
        }
        matching
            .max_by_key(|device| device.order)
            .map(|device| &device.file)
    }

    /// The `defaultMapping` of [`Runtime::own_profile`]: the layout a
    /// profile brought, used while nothing is stored for it.
    fn own_layout(&self, profile_id: &str) -> Option<&DeviceMapping> {
        self.own_profile(profile_id)
            .map(|file| &file.default_mapping)
    }

    /// The profile a connected gamepad uses (the core's `pad_profile`):
    /// its pick, else the best-matching file, else its built-in profile.
    fn resolve_pad(&self, pad: &ConnectedDevice, current: Option<&str>) -> PadProfile {
        pad_profile(
            &pad.profile_id,
            &pad.identity,
            &self.profile_load.profiles,
            &self.config.disabled_plugins,
            self.config
                .controller_profiles
                .get(&pad.id)
                .map(String::as_str),
            current,
        )
    }

    /// The profile a connected gamepad uses now: as worked out, or for a
    /// pad not seen connecting, worked out afresh.
    fn applied_profile(&self, pad: &ConnectedDevice) -> PadProfile {
        self.applied
            .get(&pad.id)
            .cloned()
            .unwrap_or_else(|| self.resolve_pad(pad, None))
    }

    /// Works out every connected gamepad's profile again, keeping the one
    /// it uses as `current` (DESIGN v2.61 B). When the slot's gamepad
    /// changes profile, or its file moves its element bindings, its held
    /// controls now mean other controls, so a hold it owns ends as on a
    /// slot change (HK-439). A new reason alone (a pick of the profile it
    /// already had) ends nothing, as on macOS.
    fn reapply_profiles(&mut self, out: &mut Vec<UiEvent>) {
        let meaning = |applied: PadProfile| (applied.profile_id, applied.element_controls);
        let before = self
            .slot_pad()
            .map(|pad| meaning(self.applied_profile(&pad)));
        let applied: BTreeMap<String, PadProfile> = self
            .controllers
            .connected()
            .iter()
            .map(|pad| {
                let current = self.applied.get(&pad.id).map(|p| p.profile_id.as_str());
                (pad.id.clone(), self.resolve_pad(pad, current))
            })
            .collect();
        self.applied = applied;
        let after = self
            .slot_pad()
            .map(|pad| meaning(self.applied_profile(&pad)));
        if before != after {
            self.release_slot_hold(out);
            self.update_status(out);
        }
    }

    /// A control's name in the feed: its profile's display name ("R2
    /// Trigger", a profile file's or a registered device's own name, "Pedal"),
    /// else its id.
    fn control_name(&self, profile_id: &str, control: &str) -> String {
        if profile_id == SHORTCUTS_PROFILE_ID {
            // A recorded shortcut by its name, else its chord (DESIGN
            // v2.74 C.4): "Talk", or "Ctrl+Alt+P".
            if let Some(shortcut) = self
                .config
                .keyboard_shortcuts
                .iter()
                .find(|shortcut| shortcut.id == control)
            {
                return display_name(shortcut, self.shortcut_os);
            }
        }
        let file = self.own_profile(profile_id).and_then(|file| {
            file.profile
                .controls
                .iter()
                .find(|descriptor| descriptor.id == control)
                .map(|descriptor| descriptor.display_name.clone())
        });
        file.unwrap_or_else(|| control_name(profile_id, control))
    }

    /// Whether Show Folder works here (the app finds out at launch:
    /// Windows can; Linux when `xdg-open` or `gio` is installed).
    pub fn set_profiles_folder_available(&mut self, available: bool) {
        self.profiles_folder_available = available;
    }

    /// Show Folder: the folder is made if missing, then the app opens it
    /// off the lock. A folder that can't be made is shown as the failure.
    fn show_profiles_folder(&mut self, out: &mut Vec<UiEvent>) {
        if !self.profiles_folder_available {
            return;
        }
        let Some(store) = &self.store else { return };
        let had_problem = self.profiles_folder_problem.take().is_some();
        match std::fs::create_dir_all(store.profiles_dir()) {
            Ok(()) => {
                self.profiles_folder_due = true;
                if had_problem {
                    out.push(UiEvent::SettingsChanged);
                }
            }
            Err(error) => out.extend(self.profiles_folder_failed(error.to_string())),
        }
    }

    /// The profiles folder Show Folder asked for, for the app to open off
    /// the lock; taken once.
    pub fn take_profiles_folder(&mut self) -> Option<PathBuf> {
        if !std::mem::take(&mut self.profiles_folder_due) {
            return None;
        }
        self.store.as_ref().map(Store::profiles_dir)
    }

    /// The Last reply card link the person clicked, for the app to open
    /// off the lock; taken once (DESIGN v2.64 C).
    pub fn take_link(&mut self) -> Option<String> {
        self.link_due.take()
    }

    /// The link didn't open: a notice over the prompt box says why.
    pub fn link_failed(&mut self, error: String) -> Vec<UiEvent> {
        vec![UiEvent::Notice {
            text: format!("Couldn't open the link: {error}"),
        }]
    }

    /// The profiles folder didn't open: Settings → Plugins says why.
    pub fn profiles_folder_failed(&mut self, error: String) -> Vec<UiEvent> {
        self.profiles_folder_problem = Some(format!("Couldn't open the profiles folder: {error}"));
        vec![UiEvent::SettingsChanged]
    }

    /// Play Test Sound: a fixed phrase through the reply route (the
    /// Output pick, DESIGN v2.66 D), even with spoken replies off. Unlike
    /// a reply, which says a synthesizer failure once a run, it always
    /// says why it failed, in Settings → Devices.
    fn test_speaker(&mut self, out: &mut Vec<UiEvent>) {
        let voices = self.voices().to_vec();
        let voice = pick_voice(
            &voices,
            TEST_SPEAKER_PHRASE,
            Some("en"),
            self.config.tts_voice_id.as_deref(),
        );
        let rate = f64::from(self.config.tts_rate);
        self.route_output();
        let problem = self
            .speech
            .speak(TEST_SPEAKER_PHRASE, voice.as_deref(), rate)
            .err()
            .map(|error| format!("Couldn't play the test sound: {error}"));
        if problem != self.speaker_problem {
            self.speaker_problem = problem;
            out.push(UiEvent::SettingsChanged);
        }
        self.update_status(out);
    }

    /// The header when it changed, the light, then what protocol clients
    /// hear (macOS `updateStatus`): the status when it changed, and each
    /// registered device its state (DESIGN v2.63 C, D).
    fn update_status(&mut self, out: &mut Vec<UiEvent>) {
        let status = self.status();
        self.show_light();
        if self.last_status.as_ref() != Some(&status) {
            self.last_status = Some(status.clone());
            out.push(UiEvent::Status {
                status: Box::new(status),
            });
        }
        let app_status = self.app_status();
        if self.broadcast_status != Some(app_status) {
            self.broadcast_status = Some(app_status);
            if let Some(read_back) = self.read_back.as_mut() {
                read_back.broadcast(&ServerMessage::Status(app_status));
            }
        }
        self.send_device_states(None);
    }

    /// The events one harness reported, each into the session as that
    /// harness's.
    fn feed(&mut self, kind: HarnessKind, events: Vec<HarnessEvent>, out: &mut Vec<UiEvent>) {
        for event in events {
            let command = self.cached_acp_agent_command();
            let context = self.context_with(command);
            let effects = self.session.harness_event(&context, kind, event);
            self.carry_out(effects, out);
        }
    }

    /// Runs `call` on the ACP driver when there is one; before the first
    /// ACP start there is no agent to tell.
    fn acp_driver_run(
        &mut self,
        call: impl FnOnce(&mut AcpDriver, &mut P) -> Vec<HarnessEvent>,
    ) -> Vec<HarnessEvent> {
        match self.acp.as_mut() {
            Some(acp) => call(acp, &mut self.host),
            None => Vec::new(),
        }
    }

    fn carry_out(&mut self, effects: Vec<SessionEffect>, out: &mut Vec<UiEvent>) {
        for effect in effects {
            match effect {
                SessionEffect::StartHarness {
                    harness: HarnessKind::Claude,
                    configuration,
                } => {
                    let events = self.driver.start(&mut self.host, &configuration);
                    self.feed(HarnessKind::Claude, events, out);
                }
                // DESIGN v2.67 F: the ACP agent runs through the core's
                // driver on the same host, so `plugins()` no longer marks
                // it unavailable (v2.52 is superseded).
                SessionEffect::StartHarness {
                    harness: HarnessKind::Acp,
                    configuration,
                } => {
                    // A fresh session: its own events look the command up again.
                    self.agent_command_cache = None;
                    let environment = self.agent_environment.clone();
                    let acp = self.acp.get_or_insert_with(AcpDriver::new);
                    let events = acp.start(&mut self.host, &configuration, &environment);
                    self.feed(HarnessKind::Acp, events, out);
                }
                // Checked again now: a harness whose start failed at once
                // has nothing to send to.
                SessionEffect::SendToHarness { harness, text } => {
                    let running = match harness {
                        HarnessKind::Claude => self.driver.is_running(),
                        HarnessKind::Acp => self
                            .acp
                            .as_ref()
                            .is_some_and(|acp| acp.snapshot().state != HarnessState::Stopped),
                    };
                    if running {
                        self.gather(ActivityStep::SentToHarness { text: text.clone() });
                        let events = match harness {
                            HarnessKind::Claude => self.driver.send(&mut self.host, &text),
                            HarnessKind::Acp => {
                                self.acp_driver_run(|acp, host| acp.send(host, &text))
                            }
                        };
                        self.feed(harness, events, out);
                    } else {
                        let effects = self.session.send_refused(&self.context());
                        self.carry_out(effects, out);
                    }
                }
                SessionEffect::InterruptHarness { harness } => {
                    self.gather(ActivityStep::Interrupted);
                    let events = match harness {
                        HarnessKind::Claude => self.driver.interrupt(&mut self.host),
                        HarnessKind::Acp => self.acp_driver_run(|acp, host| acp.interrupt(host)),
                    };
                    self.feed(harness, events, out);
                }
                SessionEffect::SetHarnessModel { harness, model } => {
                    let events = match harness {
                        HarnessKind::Claude => self.driver.set_model(&mut self.host, &model),
                        HarnessKind::Acp => {
                            self.acp_driver_run(|acp, host| acp.set_model(host, &model))
                        }
                    };
                    self.feed(harness, events, out);
                }
                SessionEffect::SetHarnessPermissionMode { harness, mode } => {
                    let events = match harness {
                        HarnessKind::Claude => {
                            self.driver.set_permission_mode(&mut self.host, &mode)
                        }
                        HarnessKind::Acp => {
                            self.acp_driver_run(|acp, host| acp.set_permission_mode(host, &mode))
                        }
                    };
                    self.feed(harness, events, out);
                }
                SessionEffect::StopHarness { harness } => {
                    let events = match harness {
                        HarnessKind::Claude => self.driver.stop(&mut self.host),
                        HarnessKind::Acp => self.acp_driver_run(|acp, host| acp.stop(host)),
                    };
                    self.feed(harness, events, out);
                }
                SessionEffect::ChangeConfig(change) => {
                    apply_change(&mut self.config, change);
                    self.save_config(out);
                }
                SessionEffect::AppendTranscript { kind, text } => self.append(kind, &text, out),
                SessionEffect::ShowProjectTranscript {
                    project_dir,
                    restore_history,
                } => self.show_project(&project_dir, restore_history, out),
                SessionEffect::AppendLiveReply(text) => {
                    self.live.push_str(&text);
                    out.push(UiEvent::Live {
                        text: self.live.clone(),
                    });
                }
                SessionEffect::ClearLiveReply => {
                    if !self.live.is_empty() {
                        self.live.clear();
                        out.push(UiEvent::Live {
                            text: String::new(),
                        });
                    }
                }
                SessionEffect::SetLastReply(text) => {
                    // The Last reply card shows what Replay speaks (DESIGN
                    // v2.59).
                    if self.last_reply != text {
                        self.last_reply = text;
                        out.push(UiEvent::LastReply {
                            text: self.last_reply.clone(),
                        });
                    }
                }
                SessionEffect::PendingPermissionChanged(pending) => {
                    out.push(UiEvent::Permission {
                        pending: pending.as_ref().map(UiPermission::from),
                    });
                    self.pending = pending;
                }
                SessionEffect::DeferEffortRestart => self.effort_restart_due = true,
                SessionEffect::UpdateStatus => self.update_status(out),
                SessionEffect::Haptic {
                    intensity,
                    duration,
                } => self.haptic((f64::from(intensity), duration)),
                SessionEffect::ErrorHaptic => self.error_haptic(),
                SessionEffect::Announce(phrase) => {
                    let phrase = phrase.trim().to_owned();
                    if self.config.tts_enabled && !phrase.is_empty() {
                        self.say(&phrase, Some("en"), out);
                    }
                }
                SessionEffect::SpeakReply(reply) => {
                    if self.config.tts_enabled {
                        self.speak_completed_reply(reply, out);
                    }
                }
                SessionEffect::StopSpeaking => self.speech.stop(),
                // A new session, a sent turn, a project or harness switch:
                // a summary still being made belongs to a moment that's
                // over (DESIGN v2.65 D).
                SessionEffect::CancelSummary => self.cancel_pending_summary(),
                // An ACP agent's request is answered on its stdin (DESIGN
                // v2.67 F). The Claude adapter never asks, so there is
                // nothing to answer; such a request reaches the session
                // only in the tests (`harness_event`). The feed says so
                // either way.
                SessionEffect::AnswerPermission { harness, id, allow } => {
                    self.gather(ActivityStep::Answered { allow });
                    if harness == HarnessKind::Acp {
                        let events = self.acp_driver_run(|acp, host| {
                            acp.respond_to_permission(host, &id, allow)
                        });
                        self.feed(harness, events, out);
                    }
                }
                // Remote mode (DESIGN v2.56): the keys and text go to the
                // worker with the target as it is now.
                SessionEffect::InjectText { text, submit } => self.queue_remote_text(text, submit),
                SessionEffect::InjectKey(key) => self.queue_remote_key(key),
                SessionEffect::RefreshRemoteStatus => self.queue_remote_refresh(),
                SessionEffect::RemoteTurnActiveChanged(active) => self.remote_turn_active = active,
                SessionEffect::RemoteFocusChanged(focus) => self.remote_focus = focus,
                SessionEffect::ScheduleRemoteTurnCheck { after_seconds } => {
                    let after = Duration::try_from_secs_f64(after_seconds.max(0.0))
                        .unwrap_or(Duration::ZERO);
                    self.remote_turn_check_due = Some(Instant::now() + after);
                }
            }
        }
    }

    /// One intent, as AppState's `handle` takes it: the session's rules,
    /// then what only the platform can do (the capture, the prompt box,
    /// the voice).
    fn deliver(&mut self, intent: Intent, out: &mut Vec<UiEvent>) -> Vec<SessionEffect> {
        match intent {
            Intent::BeginVoiceCapture(mode) => {
                return self.begin_capture(VoiceMode::from_core(mode), out)
            }
            Intent::EndVoiceCapture => return self.end_capture(out),
            _ => {}
        }
        let effects = self.session.handle_intent(&self.context(), &intent);
        match intent {
            Intent::SendDraft => out.push(UiEvent::SendDraft),
            Intent::StopSpeaking => {
                self.cancel_pending_summary();
                self.speech.stop();
            }
            Intent::ReplayLastReply => {
                if self.last_reply.is_empty() {
                    self.gather(ActivityStep::Refused {
                        reason: NOTHING_TO_REPLAY.to_owned(),
                    });
                    self.error_haptic();
                } else {
                    let reply = self.last_reply.clone();
                    self.speak_reply(&reply, out);
                }
            }
            Intent::ToggleTts => {
                let enabled = !self.config.tts_enabled;
                self.config.tts_enabled = enabled;
                self.save_config(out);
                if !enabled {
                    self.cancel_pending_summary();
                    self.speech.stop();
                }
                let note = if enabled {
                    "Spoken replies on."
                } else {
                    "Spoken replies off."
                };
                self.append(TranscriptKind::System, note, out);
                self.haptic(CAPTURE_HAPTIC);
                out.push(UiEvent::SettingsChanged);
            }
            _ => {}
        }
        effects
    }

    /// One key of the keyboard profile (F13–F24, a global shortcut), down
    /// or up. It coexists with the Controller slot: its presses run
    /// through the keyboard profile's mapping and the same hold rule, under
    /// an owner id no pad control can match (macOS `KeySourceService`).
    pub fn key_event(&mut self, control: &str, pressed: bool) -> Vec<UiEvent> {
        if !self.config.keyboard_keys_enabled {
            return Vec::new();
        }
        let action =
            resolve_action_or_default(&self.config.device_mappings, KEYBOARD_PROFILE_ID, control);
        self.key_source_event(
            KEYBOARD_PROFILE_ID,
            KEY_HOLD_PREFIX,
            control,
            action,
            pressed,
        )
    }

    /// One media key (DESIGN v2.62 A), down or up: the same rule as the
    /// keyboard's keys, through the media-keys profile's mapping, owned as
    /// `media-keys/<control>`. Only a mapped key is taken (v2.62 B), so a
    /// key with no action is ignored here too: it records nothing, in test
    /// mode as well (v2.57 C on macOS), unless it was already down.
    pub fn media_key_event(&mut self, control: &str, pressed: bool) -> Vec<UiEvent> {
        if !self.config.media_keys_enabled
            || !self.media_keys_available()
            || !MEDIA_KEYS_CONTROL_IDS.contains(&control)
        {
            return Vec::new();
        }
        let action = self.media_key_action(control);
        if action == Action::None {
            let owner = format!("{MEDIA_KEY_HOLD_PREFIX}{control}");
            let down = self.hold.owner.as_deref() == Some(owner.as_str())
                || self
                    .test_mode
                    .as_ref()
                    .is_some_and(|test| test.state.down.contains(&owner));
            if pressed || !down {
                return Vec::new();
            }
        }
        self.key_source_event(
            MEDIA_KEYS_PROFILE_ID,
            MEDIA_KEY_HOLD_PREFIX,
            control,
            action,
            pressed,
        )
    }

    /// A key source's press (the keyboard's or the media keys'): test mode
    /// reports it, otherwise the hold rule and the action run.
    fn key_source_event(
        &mut self,
        profile_id: &str,
        prefix: &str,
        control: &str,
        action: Action,
        pressed: bool,
    ) -> Vec<UiEvent> {
        let mut out = Vec::new();
        let phase = if pressed {
            ControlPhase::Began
        } else {
            ControlPhase::Ended
        };
        let owner = format!("{prefix}{control}");
        if self.report_test_press((profile_id, control), &owner, &action, phase, &mut out) {
            return out;
        }
        let toggle_active = self.voice.mode.is_some() && self.hold.owner.is_none();
        let step = self.hold.step(&action, &owner, phase, toggle_active);
        self.hold = step.state;
        if phase == ControlPhase::Began {
            let name = self.control_name(profile_id, control);
            self.dispatch_press(&name, &action, step.effect, &mut out);
        } else {
            self.run_hold_effect(step.effect, &mut out);
        }
        self.finish(&mut out);
        out
    }

    /// Carries out one hold effect (the capture paths or an intent).
    fn run_hold_effect(&mut self, effect: HoldEffect, out: &mut Vec<UiEvent>) {
        let effects = match effect {
            HoldEffect::BeginCapture(mode) => self.begin_capture(VoiceMode::from_core(mode), out),
            HoldEffect::EndCapture => self.end_capture(out),
            HoldEffect::CancelCapture => {
                self.cancel_capture(out);
                Vec::new()
            }
            HoldEffect::Deliver(intent) => self.deliver(intent, out),
            HoldEffect::Ignore => Vec::new(),
        };
        self.carry_out(effects, out);
    }

    /// Carries out one press's hold effect and records what it did
    /// (DESIGN v2.57). A hold that starts a capture is recorded when the
    /// capture ends; a cancel is recorded for the capture's owner; a press
    /// the hold rule ignores is recorded only when the control has no
    /// action.
    fn dispatch_press(
        &mut self,
        control: &str,
        action: &Action,
        effect: HoldEffect,
        out: &mut Vec<UiEvent>,
    ) {
        // A Send Prompt Box press still waiting for the web view is
        // forgotten: its answer can't be told from this press's.
        self.send_draft_activity = None;
        match effect {
            HoldEffect::BeginCapture(_) => {
                self.capture_activity = Some((control.to_owned(), action.clone()));
                self.run_hold_effect(effect, out);
            }
            HoldEffect::CancelCapture => {
                let (owner, owner_action) = self
                    .capture_activity
                    .take()
                    .unwrap_or_else(|| (control.to_owned(), action.clone()));
                self.run_hold_effect(effect, out);
                self.record_press(&owner, &owner_action, out, |runtime, _| {
                    runtime.gather(ActivityStep::Cancelled)
                });
            }
            HoldEffect::Ignore => {
                if *action == Action::None {
                    self.record_press(control, action, out, |_, _| {});
                }
            }
            // The web view sends the prompt box, or says it is empty: the
            // entry is made when it answers (`command`).
            HoldEffect::Deliver(Intent::SendDraft) => {
                self.run_hold_effect(effect, out);
                self.send_draft_activity = Some((control.to_owned(), action.clone()));
            }
            HoldEffect::EndCapture | HoldEffect::Deliver(_) => {
                self.record_press(control, action, out, |runtime, out| {
                    runtime.run_hold_effect(effect, out)
                });
            }
        }
    }

    /// Runs `body` with a press open, then records the entry its steps
    /// make. An enclosing press keeps its own steps.
    fn record_press(
        &mut self,
        control: &str,
        action: &Action,
        out: &mut Vec<UiEvent>,
        body: impl FnOnce(&mut Self, &mut Vec<UiEvent>),
    ) {
        let enclosing = self.activity_steps.replace(Vec::new());
        body(self, out);
        let steps = std::mem::replace(&mut self.activity_steps, enclosing).unwrap_or_default();
        let entry = activity::press_entry(control, action, &steps, &self.activity_target());
        self.record_activity(entry, out);
    }

    /// Runs `body` (how a capture ended) and records it for the hold that
    /// started the capture; with no owner (a toggle capture) nothing is
    /// recorded.
    fn record_capture(
        &mut self,
        owner: Option<(String, Action)>,
        out: &mut Vec<UiEvent>,
        body: impl FnOnce(&mut Self, &mut Vec<UiEvent>),
    ) {
        match owner {
            Some((control, action)) => self.record_press(&control, &action, out, body),
            None => body(self, out),
        }
    }

    /// One step of the open press; nothing when no press is open.
    fn gather(&mut self, step: ActivityStep) {
        if let Some(steps) = self.activity_steps.as_mut() {
            steps.push(step);
        }
    }

    fn record_activity(&mut self, entry: ActivityEntry, out: &mut Vec<UiEvent>) {
        self.activity = activity::record(&self.activity, entry);
        out.push(UiEvent::Activity {
            entries: self.activity.iter().map(UiActivity::from).collect(),
        });
    }

    /// Where a press's words go now: the harness, and the remote target
    /// as the mode chip names it (the pinned cmux workspace, else the one
    /// cmux has selected) with the focused session.
    fn activity_target(&self) -> ActivityTarget {
        let workspace =
            trimmed_or_none(self.config.remote_cmux_workspace.as_deref()).or_else(|| {
                self.remote_cmux
                    .workspaces
                    .iter()
                    .find(|workspace| workspace.selected)
                    .map(|workspace| workspace.reference.clone())
            });
        let app = trimmed_or_none(self.config.remote_app_bundle_id.as_deref());
        let focus = self.session.remote_focus_label();
        ActivityTarget {
            harness: activity::harness_target(&self.config.harness_kind, &self.config.acp_agent),
            remote: activity::remote_target(
                &self.config.remote_target_kind,
                workspace.as_deref(),
                app.as_deref(),
                focus.as_deref(),
            ),
        }
    }

    /// What the tray shows: a capture running, and spoken replies on.
    pub fn tray_state(&self) -> (bool, bool) {
        (self.voice.mode.is_some(), self.config.tts_enabled)
    }

    /// One controller event. Only the controller in the slot drives
    /// anything (ADR 0013); its controls run through the core's mapping and
    /// hold rules as macOS `handleControlDown`/`Up` run them.
    fn controller_event(&mut self, event: ControllerEvent, out: &mut Vec<UiEvent>) {
        match event {
            ControllerEvent::Connected(pad) => {
                let current = self.applied.get(&pad.id).map(|p| p.profile_id.clone());
                let resolved = self.resolve_pad(&pad, current.as_deref());
                self.applied.insert(pad.id, resolved);
                self.shown_light = None;
                self.sync_slot(out);
                out.push(UiEvent::SettingsChanged);
            }
            ControllerEvent::Disconnected { id } => {
                self.battery.remove(&id);
                self.applied.remove(&id);
                self.shown_light = None;
                self.sync_slot(out);
                out.push(UiEvent::SettingsChanged);
            }
            ControllerEvent::Battery {
                device,
                level,
                charging,
            } => {
                self.battery
                    .insert(device, PadPower::Battery { level, charging });
                self.update_status(out);
            }
            ControllerEvent::Wired { device } => {
                self.battery.insert(device, PadPower::Wired);
                self.update_status(out);
            }
            ControllerEvent::Control {
                device,
                control,
                pressed,
            } => {
                if self.slot.as_deref() != Some(device.as_str()) {
                    return;
                }
                let Some(pad) = self
                    .controllers
                    .connected()
                    .into_iter()
                    .find(|pad| pad.id == device)
                else {
                    return;
                };
                // The adapter names the control on its built-in profile; a
                // pad on another profile reaches that profile's control
                // through the standard element (DESIGN v2.61 E).
                let applied = self.applied_profile(&pad);
                let profile = applied.profile_id.clone();
                let control = if profile == pad.profile_id {
                    control
                } else {
                    let Some(mapped) = element_for_control(&pad.profile_id, &control)
                        .and_then(|element| applied.element_controls.get(element))
                    else {
                        return;
                    };
                    mapped.clone()
                };
                let action = match self.own_layout(&profile) {
                    Some(fallback) => {
                        effective_mapping_with(&self.config, &profile, Some(fallback))
                            .get(&control)
                            .cloned()
                            .unwrap_or(Action::None)
                    }
                    None => {
                        resolve_action_or_default(&self.config.device_mappings, &profile, &control)
                    }
                };
                self.slot_press(&profile, &control, action, pressed, None, out);
            }
        }
    }

    /// One press or release of the controller in the slot, a pad's or a
    /// registered device's (macOS `handleControlDown`/`Up`): test mode
    /// reports it first (v2.55); a registered device's hold action whose
    /// profile isn't trusted is refused with `untrusted_device` and a feed
    /// line, and starts nothing (v2.26 C); otherwise the hold rule and the
    /// action run.
    fn slot_press(
        &mut self,
        profile: &str,
        control: &str,
        action: Action,
        pressed: bool,
        registered: Option<ConnectionId>,
        out: &mut Vec<UiEvent>,
    ) {
        let phase = if pressed {
            ControlPhase::Began
        } else {
            ControlPhase::Ended
        };
        if self.report_test_press((profile, control), control, &action, phase, out) {
            return;
        }
        if let Some(connection) = registered {
            let trusted = self
                .config
                .trusted_device_profiles
                .iter()
                .any(|id| id == profile);
            if phase == ControlPhase::Began && action.is_hold() && !trusted {
                if let Some(read_back) = self.read_back.as_mut() {
                    read_back.untrusted_hold(connection);
                }
                let name = self.control_name(profile, control);
                self.record_press(&name, &action, out, |runtime, _| {
                    runtime.gather(ActivityStep::Refused {
                        reason: UNTRUSTED_HOLD.to_owned(),
                    })
                });
                return;
            }
        }
        let toggle_active = self.voice.mode.is_some() && self.hold.owner.is_none();
        let step = self.hold.step(&action, control, phase, toggle_active);
        self.hold = step.state;
        if phase == ControlPhase::Began {
            let name = self.control_name(profile, control);
            self.dispatch_press(&name, &action, step.effect, out);
        } else {
            self.run_hold_effect(step.effect, out);
        }
    }

    /// The Controller slot from the connected controllers, most recent
    /// first, and the pin (the core's `select_active_controller`). When the
    /// slot's controller leaves or changes, a hold it owns ends and keeps
    /// what was said (HK-031).
    ///
    /// A registered device is a candidate only while it is the pin: Automatic
    /// never picks one, so a script can't take the slot by connecting last
    /// (ADR 0013, DESIGN v2.26 A, macOS `selectActive`).
    fn sync_slot(&mut self, out: &mut Vec<UiEvent>) {
        let pinned = self.config.controller_device_id.clone();
        let mut connected: Vec<ConnectedController> = self
            .controllers
            .connected()
            .into_iter()
            .map(|pad| ConnectedController {
                profile_id: self.applied_profile(&pad).profile_id,
                id: pad.id,
                display_name: pad.display_name,
            })
            .collect();
        connected.extend(
            self.script_devices()
                .into_iter()
                .filter(|device| pinned.as_deref() == Some(device.id.as_str()))
                .map(|device| ConnectedController {
                    id: device.id.clone(),
                    profile_id: device.file.profile.id.clone(),
                    display_name: device.display_name.clone(),
                }),
        );
        let active =
            select_active_controller(&connected, pinned.as_deref()).map(|pad| pad.id.clone());
        if active == self.slot {
            return;
        }
        self.release_slot_hold(out);
        // What a registered device held belonged to the slot it left (macOS
        // clears `pressedButtons` on a slot change).
        for device in self.registered.values_mut() {
            device.down.clear();
        }
        self.slot = active;
        self.update_status(out);
    }

    /// The slot's controller left, changed, or changed profile: a test
    /// hold it owned is gone, and a live hold it owned ends and keeps what
    /// was said (HK-031); a key's hold stays.
    fn release_slot_hold(&mut self, out: &mut Vec<UiEvent>) {
        // Test mode: the pad that left has nothing down any more, and a test
        // hold it owned is gone; a key's stays, the keyboard's and the media
        // keys' (DESIGN v2.55, v2.62 A). The core's release keeps one prefix,
        // so both are kept here.
        if let Some(test) = self.test_mode.as_mut() {
            let hold = match test.state.hold.owner.as_deref() {
                Some(owner) if !is_key_hold(owner) => HoldState::default(),
                _ => test.state.hold.clone(),
            };
            let released = TestModeState {
                hold,
                down: test
                    .state
                    .down
                    .iter()
                    .filter(|id| is_key_hold(id))
                    .cloned()
                    .collect(),
            };
            if released != test.state {
                test.state = released;
                out.push(UiEvent::TestMode {
                    test: Some(test.view()),
                });
            }
        }
        // A hold a key owns (the keyboard's or the media keys') is the
        // key's: a pad coming or going never ends it (macOS
        // `isKeySourceHold`).
        let key_hold = self.hold.owner.as_deref().is_some_and(is_key_hold);
        if self.slot.is_some() && !key_hold {
            let step = self.hold.release_all();
            self.hold = step.state;
            if step.effect == HoldEffect::EndCapture {
                let effects = self.end_capture(out);
                self.carry_out(effects, out);
            }
        }
    }

    /// The name of a pinned controller that is away, the same in the
    /// picker and the header chip's note: a registered device's is the
    /// profile it brought this run, with its `#N` ordinal as " N" (as
    /// `register_device` names it); any other id reads as
    /// `display_name_for_id` does.
    fn away_name(&self, pinned: &str) -> String {
        let profile = pinned
            .strip_prefix(REGISTERED_KIND)
            .and_then(|rest| rest.strip_prefix('/'))
            .map(|rest| {
                rest.split_once('#')
                    .map_or((rest, None), |(id, n)| (id, Some(n)))
            })
            .and_then(|(id, ordinal)| {
                self.registered_profiles
                    .get(id)
                    .map(|file| (file.profile.display_name.clone(), ordinal))
            });
        match profile {
            Some((name, Some(ordinal))) => format!("{name} {ordinal}"),
            Some((name, None)) => name,
            None => crate::devices::display_name_for_id(pinned),
        }
    }

    fn controller_chip(&self) -> UiController {
        let connected = self.connected_devices();
        let pinned_away_note = pinned_away_note(
            &connected,
            self.slot.as_deref(),
            self.config.controller_device_id.as_deref(),
            |pinned| self.away_name(pinned),
        );
        let Some(pad) = self
            .slot
            .as_ref()
            .and_then(|slot| connected.iter().find(|pad| &pad.id == slot))
        else {
            return UiController {
                pinned_away_note,
                ..UiController::default()
            };
        };
        let (battery, charging, wired) = match self.battery.get(&pad.id) {
            Some(PadPower::Battery { level, charging }) => (Some(*level), *charging, false),
            Some(PadPower::Wired) => (None, false, true),
            None => (None, false, false),
        };
        UiController {
            name: Some(pad.display_name.clone()),
            connected: true,
            is_dual_sense: pad.profile_id == DUALSENSE_PROFILE_ID,
            pinned_away_note: None,
            battery,
            charging,
            wired,
        }
    }

    /// The slot's controller shows the status; every other one goes dark
    /// (the core's `show_status`), redrawn only when something changed.
    fn show_light(&mut self) {
        let status = self.app_status();
        let shown = (self.slot.clone(), status, self.config.light_enabled);
        if self.shown_light.as_ref() == Some(&shown) {
            return;
        }
        show_status(
            &mut self.controllers,
            self.slot.as_deref(),
            status,
            self.config.light_enabled,
        );
        self.shown_light = Some(shown);
    }

    /// One cue on the slot's controller, when haptics are on: a pad
    /// rumbles; a registered device hears it in its `deviceState` (macOS
    /// `haptic(intensity:duration:)`, DESIGN v2.27 B).
    fn haptic(&mut self, (intensity, seconds): (f64, f64)) {
        if self.slot_registered().is_some() {
            if self.config.haptics_enabled {
                self.send_device_states(Some(Haptic { intensity, seconds }));
            }
            return;
        }
        rumble_active(
            &mut self.controllers,
            self.slot.as_deref(),
            intensity,
            seconds,
            self.config.haptics_enabled,
        );
    }

    /// The two-buzz "that didn't work"; the second comes from `poll`.
    fn error_haptic(&mut self) {
        self.haptic(ERROR_BUZZ);
        self.second_buzz = Some(Instant::now() + ERROR_BUZZ_GAP);
    }

    /// A completed reply, with spoken replies on (DESIGN v2.65 A): spoken
    /// in full, or, with Spoken Summaries on and a reply of at least 350
    /// Characters (the core's `wants_summary`), sent to the summary worker
    /// with nothing spoken yet. The full reply stays in the transcript, the
    /// Last reply card and Replay (macOS `speakReply`).
    fn speak_completed_reply(&mut self, reply: String, out: &mut Vec<UiEvent>) {
        if !wants_summary(&reply, self.config.speak_summaries) {
            self.speak_reply(&reply, out);
            return;
        }
        self.cancel_pending_summary();
        let cancel = Arc::new(AtomicBool::new(false));
        let job = SummaryJob {
            generation: self.summary_generation,
            prompt: summary_prompt(&reply),
            model: self.config.summary_model.clone(),
            claude_path: self.config.claude_path.clone(),
            cancel: Arc::clone(&cancel),
        };
        self.pending_summary = Some((self.summary_generation, reply));
        self.summary_cancel = Some(cancel);
        match &self.summary_sink {
            Some(sink) => {
                if let Err(unsent) = sink.send(job) {
                    // The worker is gone: keep the job, and stop sending.
                    self.summary_sink = None;
                    self.pending_summaries.push(unsent.0);
                }
            }
            None => self.pending_summaries.push(job),
        }
    }

    /// A summary that is no longer wanted: its answer will be dropped and
    /// its process ended (macOS `cancelPendingSummary`; unlike macOS, the
    /// child really stops, DESIGN v2.65 B).
    fn cancel_pending_summary(&mut self) {
        self.summary_generation = self.summary_generation.wrapping_add(1);
        self.pending_summary = None;
        if let Some(cancel) = self.summary_cancel.take() {
            cancel.store(true, Ordering::SeqCst);
        }
    }

    /// The app's summary worker (DESIGN v2.65 F): summary jobs go to it
    /// from now on, the ones already waiting first.
    pub fn set_summary_sink(&mut self, sink: Sender<SummaryJob>) {
        for job in std::mem::take(&mut self.pending_summaries) {
            if sink.send(job).is_err() {
                return;
            }
        }
        self.summary_sink = Some(sink);
    }

    /// The summary jobs waiting with no worker, in order; taken once (the
    /// tests read them here).
    pub fn take_summary_jobs(&mut self) -> Vec<SummaryJob> {
        std::mem::take(&mut self.pending_summaries)
    }

    /// A summary job ended with the model's answer, `None` for any failure
    /// (DESIGN v2.65 C). An answer for an older generation, or one that
    /// arrives during a capture or with spoken replies off, is dropped
    /// with nothing spoken. Otherwise a usable answer (the core's
    /// `usable_summary`) is a "Summary: …" entry and is spoken stripped
    /// but never cut; every other outcome speaks the full reply.
    pub fn summarized(&mut self, generation: u64, answer: Option<String>) -> Vec<UiEvent> {
        let mut out = Vec::new();
        let Some((pending, reply)) = self.pending_summary.take() else {
            return out;
        };
        if pending != generation || generation != self.summary_generation {
            self.pending_summary = Some((pending, reply));
            return out;
        }
        self.summary_cancel = None;
        if self.voice.mode.is_some() || !self.config.tts_enabled {
            return out;
        }
        match usable_summary(answer.as_deref(), &reply) {
            Some(text) => {
                self.append(
                    TranscriptKind::System,
                    &format!("Summary: {text}"),
                    &mut out,
                );
                // Markdown stripped, never cut; a summary that strips to
                // nothing speaks the full reply instead.
                let spoken = spoken_reply(&text, 0);
                if spoken.text.is_empty() {
                    self.speak_reply(&reply, &mut out);
                } else {
                    self.say(&spoken.text, Some(&spoken.language), &mut out);
                }
            }
            None => self.speak_reply(&reply, &mut out),
        }
        self.finish(&mut out);
        out
    }

    /// A reply read aloud: the core's spoken text (Markdown stripped, code
    /// left out, cut at the length limit) in a voice for its language.
    fn speak_reply(&mut self, reply: &str, out: &mut Vec<UiEvent>) {
        let spoken = spoken_reply(reply, self.config.max_spoken_chars);
        if !spoken.text.is_empty() {
            self.say(&spoken.text, Some(&spoken.language), out);
        }
    }

    /// Speaks `text` in the chosen voice when it fits the language, else
    /// one that does (the core's `pick_voice`), on the Output pick. A
    /// synthesizer that fails says so once a run, not at every reply.
    fn say(&mut self, text: &str, language: Option<&str>, out: &mut Vec<UiEvent>) {
        let voices = self.voices().to_vec();
        let voice = pick_voice(&voices, text, language, self.config.tts_voice_id.as_deref());
        let rate = f64::from(self.config.tts_rate);
        self.route_output();
        if let Err(error) = self.speech.speak(text, voice.as_deref(), rate) {
            if !std::mem::replace(&mut self.speech_error_shown, true) {
                let message = format!("Couldn't speak the reply: {error}");
                self.append(TranscriptKind::Error, &message, out);
            }
        }
        self.update_status(out);
    }

    fn voices(&mut self) -> &[powerup_core::platform::Voice] {
        if self.voices.is_none() {
            self.voices = Some(self.speech.voices());
        }
        self.voices.as_deref().unwrap_or_default()
    }

    /// Settings changes: each applied as the config would decode it (a
    /// value outside its choices is ignored), saved once, then the
    /// session's settings pass (control mode, harness selection) and the
    /// slot, as AppState's derived update runs after any Settings edit.
    fn update_settings(
        &mut self,
        changes: Vec<Setting>,
        out: &mut Vec<UiEvent>,
    ) -> Vec<SessionEffect> {
        let port = self.config.listener_port;
        let output = self.config.audio_output_uid.clone();
        let folder = self.config.claude_config_dir.clone();
        let mut refusal = None;
        for change in changes {
            if let Setting::ClaudeConfigDir(asked) = &change {
                refusal = refused_folder(asked.as_deref()).map(typed_folder_refusal);
            }
            apply_setting(&mut self.config, change);
        }
        // The hooks follow the Claude Code settings folder; the old place
        // is left as it is (DESIGN v2.71 C).
        if self.config.claude_config_dir != folder {
            self.hooks_notice = None;
            self.hooks_error = None;
            self.follow_settings_folder();
        }
        if refusal.is_some() {
            self.hooks_error = refusal;
            self.hooks_notice = None;
        }
        // A new Output pick is checked against a fresh list (DESIGN v2.66 D).
        if self.config.audio_output_uid != output {
            self.ask_for_outputs();
            self.sync_output();
        }
        if !self.config.tts_enabled {
            self.cancel_pending_summary();
            self.speech.stop();
        }
        self.save_config(out);
        self.shown_light = None;
        self.sync_slot(out);
        if self.config.listener_port != port {
            self.hooks_notice = None;
            self.sync_listener(out);
        }
        out.push(UiEvent::SettingsChanged);
        self.session.sync_settings(&self.context())
    }

    /// What the Settings window shows and offers.
    pub fn settings(&mut self, models: Vec<powerup_core::platform::ModelInfo>) -> UiSettings {
        let config = &self.config;
        let values = UiSettingValues {
            project_dir: config.project_dir.clone(),
            recent_project_dirs: config.recent_project_dirs.clone(),
            harness_kind: config.harness_kind.clone(),
            acp_agent: config.acp_agent.clone(),
            acp_custom_command: config.acp_custom_command.clone(),
            model: config.model.clone(),
            effort: config.effort.clone(),
            model_cycle: config.model_cycle.clone(),
            permission_mode: config.permission_mode.clone(),
            claude_path: config.claude_path.clone(),
            controller_device_id: config.controller_device_id.clone(),
            audio_input_uid: config.audio_input_uid.clone(),
            audio_output_uid: config.audio_output_uid.clone(),
            tts_enabled: config.tts_enabled,
            speak_summaries: config.speak_summaries,
            tts_voice_id: config.tts_voice_id.clone(),
            tts_rate: config.tts_rate,
            max_spoken_chars: config.max_spoken_chars,
            locale_id: config.locale_id.clone(),
            haptics_enabled: config.haptics_enabled,
            light_enabled: config.light_enabled,
            keyboard_keys_enabled: config.keyboard_keys_enabled,
            media_keys_enabled: config.media_keys_enabled,
            keyboard_shortcuts_enabled: config.keyboard_shortcuts_enabled,
            control_mode: config.control_mode.clone(),
            remote_target_kind: config.remote_target_kind.clone(),
            remote_auto_submit: config.remote_auto_submit,
            remote_app_bundle_id: config.remote_app_bundle_id.clone(),
            remote_cmux_workspace: config.remote_cmux_workspace.clone(),
        };
        let pinned = config.controller_device_id.clone();
        let connected: Vec<ConnectedDevice> = self.connected_devices();
        let mut controllers: Vec<UiControllerChoice> = connected
            .iter()
            .map(|pad| UiControllerChoice {
                id: pad.id.clone(),
                name: pad.display_name.clone(),
                connected: true,
                active: self.slot.as_deref() == Some(pad.id.as_str()),
                registered: is_registered_id(&pad.id),
                profile: Some(if is_registered_id(&pad.id) {
                    pad.profile_id.clone()
                } else {
                    self.applied_profile(pad).profile_id
                }),
            })
            .collect();
        // A pin that is away stays listed, so the picker never snaps back
        // to Automatic on its own (HK-048). A registered device's is named
        // by the profile it brought, when one did this run.
        if let Some(pinned) = pinned {
            if !connected.iter().any(|pad| pad.id == pinned) {
                let registered = is_registered_id(&pinned);
                let name = self.away_name(&pinned);
                controllers.push(UiControllerChoice {
                    name,
                    id: pinned,
                    connected: false,
                    active: false,
                    registered,
                    profile: None,
                });
            }
        }
        if !self.inputs_tried {
            self.list_inputs(&mut Vec::new());
        }
        let inputs = self
            .inputs
            .clone()
            .into_iter()
            .map(|device| UiAudioChoice {
                uid: device.uid,
                name: device.name,
                is_default: device.is_default,
            })
            .collect();
        let voices = self
            .voices()
            .iter()
            .map(|voice| UiVoiceChoice {
                id: voice.id.clone(),
                name: voice.name.clone(),
                language: voice.language.clone(),
            })
            .collect();
        UiSettings {
            values,
            controllers,
            controller_problem: self.controller_problem.clone(),
            linux: self.linux_view(),
            plugins: self.plugins(),
            inputs,
            outputs: self
                .outputs
                .iter()
                .map(|device| UiAudioChoice {
                    uid: device.uid.clone(),
                    name: device.name.clone(),
                    is_default: device.is_default,
                })
                .collect(),
            voices,
            models: models
                .into_iter()
                .map(|model| crate::ipc::UiModel {
                    id: model.id,
                    bytes: model.bytes,
                    installed: model.installed,
                })
                .collect(),
            download: self.download.clone(),
            profiles: self.profiles(),
            pad_profile: self.pad_profile_view(),
            platform: std::env::consts::OS,
            can_open_bluetooth: self.bluetooth_settings,
            bluetooth_problem: self.bluetooth_problem.clone(),
            speaker_problem: self.speaker_problem.clone(),
            profiles_folder: self
                .store
                .as_ref()
                .map(|store| store.profiles_dir().to_string_lossy().into_owned()),
            can_show_profiles_folder: self.profiles_folder_available && self.store.is_some(),
            profiles_folder_problem: self.profiles_folder_problem.clone(),
            keys_taken: self.keys_taken.clone(),
            registered_devices: self.registered_device_rows(),
            remote: self.remote_view(),
            shortcuts: self.shortcuts_view(),
        }
    }

    // MARK: Registered devices (DESIGN v2.26, v2.27, v2.63 D)

    /// The registered devices, newest registration first.
    fn script_devices(&self) -> Vec<&ScriptDevice> {
        let mut devices: Vec<&ScriptDevice> = self.registered.values().collect();
        devices.sort_by_key(|device| std::cmp::Reverse(device.order));
        devices
    }

    /// Every connected controller: the adapter's pads, most recent first,
    /// then the registered devices, newest first (the Controller picker,
    /// the chip and the pinned-away note read it).
    fn connected_devices(&self) -> Vec<ConnectedDevice> {
        let mut connected = self.controllers.connected();
        connected.extend(
            self.script_devices()
                .into_iter()
                .map(|device| ConnectedDevice {
                    id: device.id.clone(),
                    profile_id: device.file.profile.id.clone(),
                    display_name: device.display_name.clone(),
                    identity: powerup_core::profile_file::DeviceIdentity {
                        name: device.display_name.clone(),
                        ..Default::default()
                    },
                }),
        );
        connected
    }

    /// The connection of the registered device in the slot, if one is.
    fn slot_registered(&self) -> Option<ConnectionId> {
        let slot = self.slot.as_deref()?;
        self.registered
            .iter()
            .find(|(_, device)| device.id == slot)
            .map(|(connection, _)| *connection)
    }

    /// A protocol client registered a device (macOS `addRegisteredDevice`):
    /// a Controller candidate under `Registered/<profile id>` (`#N` for a
    /// second instance), live only once picked. Registering again on the
    /// same connection replaces it.
    fn register_device(
        &mut self,
        connection: ConnectionId,
        file: ProfileFile,
        out: &mut Vec<UiEvent>,
    ) {
        self.registered.remove(&connection);
        self.sync_slot(out);
        let mut taken: BTreeSet<String> = self
            .controllers
            .connected()
            .into_iter()
            .map(|pad| pad.id)
            .collect();
        taken.extend(self.registered.values().map(|device| device.id.clone()));
        let (id, _) = connection_identity(REGISTERED_KIND, &file.profile.id, &taken);
        let display_name = match id.rsplit_once('#') {
            Some((_, ordinal)) => format!("{} {ordinal}", file.profile.display_name),
            None => file.profile.display_name.clone(),
        };
        self.registration_order += 1;
        self.registered_profiles
            .insert(file.profile.id.clone(), file.clone());
        self.registered.insert(
            connection,
            ScriptDevice {
                id,
                display_name,
                file,
                order: self.registration_order,
                down: BTreeSet::new(),
            },
        );
        self.sync_slot(out);
        self.update_status(out);
        out.push(UiEvent::SettingsChanged);
    }

    /// A registered device's connection is gone (macOS
    /// `removeRegisteredDevice`): it leaves the list, and when it held the
    /// slot, a hold it owned ends with what was said (v2.26 D, story 8).
    fn device_gone(&mut self, connection: ConnectionId, out: &mut Vec<UiEvent>) {
        if self.registered.remove(&connection).is_none() {
            return;
        }
        self.sync_slot(out);
        self.update_status(out);
        out.push(UiEvent::SettingsChanged);
    }

    /// A press or release from a registered device (macOS
    /// `registeredControl`): ignored unless the device is in the slot and
    /// the control is one of its profile's; repeats are dropped. Its action
    /// is what is stored for its profile, else the whole layout its
    /// registration brought (DESIGN v2.63 D), so Buttons shows what it does.
    fn registered_control(
        &mut self,
        connection: ConnectionId,
        control: &str,
        phase: ControlPhase,
        out: &mut Vec<UiEvent>,
    ) {
        let pressed = phase == ControlPhase::Began;
        let slot = self.slot.clone();
        let Some(device) = self.registered.get_mut(&connection) else {
            return;
        };
        if slot.as_deref() != Some(device.id.as_str())
            || !device.file.profile.controls.iter().any(|c| c.id == control)
        {
            return;
        }
        let fresh = if pressed {
            device.down.insert(control.to_owned())
        } else {
            device.down.remove(control)
        };
        if !fresh {
            return;
        }
        let profile = device.file.profile.id.clone();
        let action =
            effective_mapping_with(&self.config, &profile, Some(&device.file.default_mapping))
                .get(control)
                .cloned()
                .unwrap_or(Action::None);
        self.slot_press(&profile, control, action, pressed, Some(connection), out);
    }

    /// Sends each registered device its state (macOS `sendDeviceStates`,
    /// DESIGN v2.27 B): when the slot, the status, the light or the set of
    /// devices changed, and with every cue. The device in the slot gets the
    /// light a pad there would show and the cue; any other is dark and
    /// feels nothing.
    fn send_device_states(&mut self, haptic: Option<Haptic>) {
        if self.registered.is_empty() || self.read_back.is_none() {
            return;
        }
        let active = self.slot_registered();
        let status = self.app_status();
        let color = light_color(status, self.config.light_enabled);
        let connections: Vec<ConnectionId> = self.registered.keys().copied().collect();
        let key = format!(
            "{}|{}|{color:?}|{connections:?}",
            active.map_or_else(|| String::from("-"), |c| c.to_string()),
            status.name(),
        );
        if haptic.is_none() && self.device_state_key.as_deref() == Some(key.as_str()) {
            return;
        }
        self.device_state_key = Some(key);
        let Some(read_back) = self.read_back.as_mut() else {
            return;
        };
        for connection in connections {
            let in_slot = Some(connection) == active;
            if haptic.is_some() && !in_slot {
                continue;
            }
            read_back.device_state(
                connection,
                &DeviceState {
                    status,
                    light: if in_slot { color } else { [0.0, 0.0, 0.0] },
                    haptic: if in_slot { haptic.clone() } else { None },
                },
            );
        }
    }

    /// Settings → Devices → Registered Devices (macOS
    /// `RegisteredDevicesSection.rows`): the connected devices by profile
    /// id, newest first, then the trusted profiles that aren't connected,
    /// so a grant can always be taken back.
    fn registered_device_rows(&self) -> Vec<UiRegisteredDevice> {
        let trusted = |id: &str| self.config.trusted_device_profiles.iter().any(|t| t == id);
        let mut seen = BTreeSet::new();
        let mut rows = Vec::new();
        for device in self.script_devices() {
            let id = device.file.profile.id.clone();
            if seen.insert(id.clone()) {
                rows.push(UiRegisteredDevice {
                    name: device.file.profile.display_name.clone(),
                    connected: true,
                    trusted: trusted(&id),
                    profile_id: id,
                });
            }
        }
        for id in &self.config.trusted_device_profiles {
            if seen.insert(id.clone()) {
                rows.push(UiRegisteredDevice {
                    profile_id: id.clone(),
                    name: self
                        .registered_profiles
                        .get(id)
                        .map_or_else(|| id.clone(), |file| file.profile.display_name.clone()),
                    connected: false,
                    trusted: true,
                });
            }
        }
        rows
    }

    // MARK: Remote Control (DESIGN v2.56)

    fn is_remote(&self) -> bool {
        self.config.control_mode == "remote"
    }

    /// Settings → Where Input Goes: the target kinds this system offers
    /// and cmux.
    fn remote_view(&self) -> UiRemote {
        let capabilities = self
            .linux
            .as_ref()
            .map(|(_, session)| powerup_platform_linux::probe(session));
        UiRemote {
            targets: remote_targets(
                std::env::consts::OS,
                capabilities.as_ref(),
                &self.remote_cmux,
            ),
            cmux: self.remote_cmux.clone(),
            read_back: self.read_back_view(),
        }
    }

    // MARK: Hook read-back (DESIGN v2.58)

    /// Read-back (Where Input Goes → Claude Code Hooks and Plugins → Local
    /// Listener). The hooks' state is read here, when Settings is built,
    /// never per poll.
    fn read_back_view(&self) -> UiReadBack {
        let Some(read_back) = self.read_back.as_ref() else {
            return UiReadBack {
                hooks: "unknown",
                ..UiReadBack::default()
            };
        };
        let port = sanitized_port(self.config.listener_port);
        let token = &self.config.listener_token;
        let hooks = &read_back.hooks;
        let registration = hooks.registration();
        let state = hooks
            .state(port, token)
            .map_or("unknown", |state| state.name());
        let status = read_back.status();
        let problem = status
            .problem
            .as_ref()
            .map(|problem| problem.message())
            .or_else(|| token.is_empty().then(|| String::from(NO_LISTENER_TOKEN)));
        UiReadBack {
            supported: true,
            listening: status.running,
            problem,
            port,
            hooks: state,
            settings_path: Some(hooks.settings_path().to_string_lossy().into_owned()),
            hook_command: registration
                .as_ref()
                .ok()
                .map(|registration| registration.command.clone()),
            error: self
                .hooks_error
                .clone()
                .or_else(|| registration.err().map(|error| error.to_string())),
            notice: self.hooks_notice.clone(),
            // Scripts say hello with it (ADR 0017); shown read-only.
            token: Some(token.clone()).filter(|token| !token.is_empty()),
            settings_folder: self
                .config
                .claude_config_dir
                .as_deref()
                .map(str::trim)
                .filter(|folder| Path::new(folder).is_absolute())
                .map(str::to_owned),
            default_folder: read_back
                .home_settings()
                .parent()
                .map(|folder| folder.to_string_lossy().into_owned()),
            env_hint: self.config_dir_hint.clone(),
            previous_settings_path: read_back
                .previous_settings()
                .map(|path| path.to_string_lossy().into_owned()),
            folder_problem: refused_folder(self.config.claude_config_dir.as_deref())
                .map(folder_refusal),
        }
    }

    /// Points the hooks host at the chosen Claude Code settings folder,
    /// then keeps the relay configuration of hooks registered there in
    /// step with the listener (never the settings file).
    fn follow_settings_folder(&mut self) {
        let token = self.config.listener_token.clone();
        let port = sanitized_port(self.config.listener_port);
        let Some(read_back) = self.read_back.as_mut() else {
            return;
        };
        let _ = read_back.use_settings_folder(self.config.claude_config_dir.as_deref());
        if !token.is_empty() {
            let _ = read_back.hooks.refresh_config(port, &token);
        }
    }

    /// Starts the listener on the configured port and token (macOS
    /// `syncListener`): nothing with an empty token, nothing when they
    /// haven't changed, and when it did start, the relay configuration
    /// of hooks already registered follows (never settings.json).
    fn sync_listener(&mut self, out: &mut Vec<UiEvent>) {
        let token = self.config.listener_token.clone();
        if token.is_empty() {
            return;
        }
        let port = sanitized_port(self.config.listener_port);
        let Some(read_back) = self.read_back.as_mut() else {
            return;
        };
        if read_back.sync(port, &token) {
            let _ = read_back.hooks.refresh_config(port, &token);
        }
        self.drain_read_back(out);
    }

    /// What the listener reported: a changed state is a Settings refresh,
    /// a hook goes to the session, a protocol client is welcomed, and its
    /// intents, registrations and controls are acted on (ADR 0017).
    ///
    /// The core counts a client as in once it reads the hello, so every
    /// welcome of the batch is answered before the rest: what another
    /// event broadcasts then reaches a new client after its welcome and
    /// snapshot, never before (docs/protocol.md).
    fn drain_read_back(&mut self, out: &mut Vec<UiEvent>) {
        let Some(read_back) = self.read_back.as_mut() else {
            return;
        };
        let (welcomes, rest): (Vec<_>, Vec<_>) = read_back
            .poll()
            .into_iter()
            .partition(|event| matches!(event, ReadBackEvent::Welcome(_)));
        for event in welcomes.into_iter().chain(rest) {
            match event {
                ReadBackEvent::Status(_) => out.push(UiEvent::SettingsChanged),
                ReadBackEvent::Hook(hook) => self.hook_event(hook, out),
                ReadBackEvent::Welcome(connection) => {
                    let snapshot = self.protocol_snapshot();
                    if let Some(read_back) = self.read_back.as_mut() {
                        read_back.welcome(connection, &snapshot);
                    }
                }
                ReadBackEvent::Intent(intent) => self.protocol_intent(intent, out),
                ReadBackEvent::Registration {
                    connection,
                    profile,
                } => self.register_device(connection, *profile, out),
                ReadBackEvent::Control {
                    connection,
                    control_id,
                    phase,
                    ..
                } => self.registered_control(connection, &control_id, phase, out),
                ReadBackEvent::DeviceGone(connection) => self.device_gone(connection, out),
            }
        }
    }

    /// What a protocol client is told after its welcome (macOS
    /// `protocolSnapshot`): the status and the session as clients last
    /// heard them, so the next change reaches every client once.
    fn protocol_snapshot(&self) -> Vec<ServerMessage> {
        vec![
            ServerMessage::Status(self.broadcast_status.unwrap_or_else(|| self.app_status())),
            ServerMessage::Session(
                self.broadcast_session
                    .clone()
                    .unwrap_or_else(|| self.session_message()),
            ),
        ]
    }

    /// The session facts a `session` message carries (macOS
    /// `currentSessionMessage`): the chosen harness's, with an ACP agent's
    /// tokens (DESIGN v2.67 F), and the config's control mode.
    fn session_message(&self) -> SessionMessage {
        let harness = self.active_harness();
        SessionMessage {
            model: self.config.model.clone(),
            live_model: harness.model_name,
            effort: self.config.effort.clone(),
            permission_mode: self.config.permission_mode.clone(),
            control_mode: self.config.control_mode.clone(),
            session_id: harness.session_id,
            cost_usd: harness.cost_usd,
            tokens: harness.total_tokens,
        }
    }

    /// Broadcasts the session when its facts changed since clients last
    /// heard them (macOS `broadcastSessionIfChanged`).
    fn broadcast_session_if_changed(&mut self) {
        let message = self.session_message();
        if self.broadcast_session.as_ref() == Some(&message) {
            return;
        }
        if let Some(read_back) = self.read_back.as_mut() {
            read_back.broadcast(&ServerMessage::Session(message.clone()));
        }
        self.broadcast_session = Some(message);
    }

    /// An intent from a protocol client (macOS `handleProtocolIntent`):
    /// voice capture never arrives over the wire (the core's vocabulary
    /// leaves it out), and is dropped here too. Everything else runs as a
    /// pad's press would run it, with no press open, so no activity line.
    fn protocol_intent(&mut self, intent: Intent, out: &mut Vec<UiEvent>) {
        if matches!(
            intent,
            Intent::BeginVoiceCapture(_) | Intent::EndVoiceCapture
        ) {
            return;
        }
        let effects = self.deliver(intent, out);
        self.carry_out(effects, out);
    }

    /// One hook post, as the listener delivers it (macOS `wireListener`'s
    /// `onEvent`); public so tests can deliver one without sockets.
    pub fn hook_post(&mut self, hook: HookPost) -> Vec<UiEvent> {
        let mut out = Vec::new();
        self.hook_event(hook, &mut out);
        self.finish(&mut out);
        out
    }

    /// The session decides (remote mode, a session in the project folder,
    /// not our own); a hook it took is a status line in the feed
    /// (PostToolUse isn't, the core says).
    fn hook_event(&mut self, hook: HookPost, out: &mut Vec<UiEvent>) {
        let os = std::env::consts::OS;
        let cwd = hook.cwd.as_deref().map(|cwd| label_cwd(cwd, os));
        let event = HookEvent {
            kind: hook.kind,
            text: hook.text.clone(),
            session_id: hook.session_id,
            cwd_place: hook.cwd.as_deref().and_then(placed_path),
            cwd: cwd.clone(),
        };
        let project = self.config.project_dir.as_deref().and_then(placed_path);
        let effects = self
            .session
            .hook_event(&self.context(), &event, project.as_ref());
        if !effects.is_empty() {
            if let Some(entry) =
                activity::hook_entry(hook.kind, hook.text.as_deref(), cwd.as_deref())
            {
                self.record_activity(entry, out);
            }
        }
        self.carry_out(effects, out);
    }

    /// Install Claude Code Hooks (macOS `installRemoteHooks`): the relay
    /// configuration, the merge with a backup, then the listener restarted
    /// so both agree.
    fn install_hooks(&mut self, out: &mut Vec<UiEvent>) {
        let token = self.config.listener_token.clone();
        let port = sanitized_port(self.config.listener_port);
        let result = match self.read_back.as_mut() {
            None => Err(String::from(READ_BACK_UNSUPPORTED)),
            Some(_) if token.is_empty() => Err(String::from(NO_LISTENER_TOKEN)),
            Some(read_back) => read_back
                .hooks
                .install(port, &token)
                .map(|()| read_back.restart(port, &token))
                .map_err(|error| error.to_string()),
        };
        self.hooks_done(result, HOOKS_INSTALLED, out);
        self.drain_read_back(out);
    }

    /// Remove Hooks (macOS `uninstallRemoteHooks`): only PowerUp's entries.
    fn remove_hooks(&mut self, out: &mut Vec<UiEvent>) {
        let result = match self.read_back.as_mut() {
            None => Err(String::from(READ_BACK_UNSUPPORTED)),
            Some(read_back) => read_back
                .hooks
                .uninstall()
                .map_err(|error| error.to_string()),
        };
        self.hooks_done(result, HOOKS_REMOVED, out);
    }

    /// Remove From Old Folder (DESIGN v2.71 F): PowerUp's entries leave
    /// the old settings file only; nothing to do when there is none.
    fn remove_old_hooks(&mut self, out: &mut Vec<UiEvent>) {
        let result = match self.read_back.as_mut() {
            None => Err(String::from(READ_BACK_UNSUPPORTED)),
            Some(read_back) => read_back.remove_old(),
        };
        match result {
            Ok(Some(previous)) => self.hooks_done(Ok(()), &hooks_removed_from(&previous), out),
            Ok(None) => out.push(UiEvent::SettingsChanged),
            Err(error) => self.hooks_done(Err(error), "", out),
        }
    }

    fn hooks_done(&mut self, result: Result<(), String>, done: &str, out: &mut Vec<UiEvent>) {
        match result {
            Ok(()) => {
                self.hooks_error = None;
                self.hooks_notice = Some(done.to_owned());
                self.append(TranscriptKind::System, done, out);
            }
            Err(error) => {
                self.hooks_error = Some(error);
                self.hooks_notice = None;
            }
        }
        out.push(UiEvent::SettingsChanged);
    }

    /// The target as the config says now, and on Linux how this session
    /// types.
    fn remote_target(&self) -> RemoteTarget {
        let typing = self
            .linux
            .as_ref()
            .map(|(_, session)| powerup_platform_linux::probe(session).typing);
        RemoteTarget::from_config(&self.config, typing)
    }

    fn queue_remote_text(&mut self, text: String, submit: bool) {
        self.gather(ActivityStep::Injected {
            text: text.clone(),
            submit,
        });
        let label = self.activity_target().remote;
        self.remote_labels.push_back(label);
        let target = self.remote_target();
        self.queue_remote(RemoteJob::Text {
            text,
            submit,
            target,
        });
    }

    fn queue_remote_key(&mut self, key: RemoteKey) {
        self.gather(ActivityStep::PressedKey { key });
        let label = self.activity_target().remote;
        self.remote_labels.push_back(label);
        let target = self.remote_target();
        self.queue_remote(RemoteJob::Key { key, target });
    }

    fn queue_remote_refresh(&mut self) {
        let target = self.remote_target();
        self.queue_remote(RemoteJob::Refresh { target });
    }

    fn queue_remote(&mut self, job: RemoteJob) {
        match &self.remote_sink {
            Some(sink) => {
                if let Err(unsent) = sink.send(job) {
                    // The worker is gone: keep the job, and stop sending.
                    self.remote_sink = None;
                    self.pending_remote.push(unsent.0);
                }
            }
            None => self.pending_remote.push(job),
        }
    }

    /// The app's remote worker (DESIGN v2.56): jobs go to it from now on,
    /// the ones already waiting first.
    pub fn set_remote_sink(&mut self, sink: Sender<RemoteJob>) {
        for job in std::mem::take(&mut self.pending_remote) {
            if sink.send(job).is_err() {
                return;
            }
        }
        self.remote_sink = Some(sink);
    }

    /// The remote jobs waiting with no worker, in order; taken once (the
    /// tests read them here).
    pub fn take_remote_jobs(&mut self) -> Vec<RemoteJob> {
        std::mem::take(&mut self.pending_remote)
    }

    /// A remote job ended. A failure is an error bubble and the two-buzz
    /// cue (macOS `reportRemoteFailure`); a status check updates Settings →
    /// Remote; a new portal restore token is kept in linux.json, under this
    /// lock, as the uinput consent is.
    pub fn remote_done(&mut self, outcome: RemoteOutcome) -> Vec<UiEvent> {
        let mut out = Vec::new();
        match outcome {
            RemoteOutcome::Done {
                result,
                restore_token,
            } => {
                if let Some(token) = restore_token {
                    self.save_restore_token(token, &mut out);
                }
                let label = self.remote_labels.pop_front();
                if let Err(error) = result {
                    let error = error.trim();
                    let text = if error.is_empty() {
                        REMOTE_FAILED
                    } else {
                        error
                    };
                    // The press already said where the words went; the
                    // failure is a line of its own, naming the target its
                    // job went to (DESIGN v2.57).
                    let label = label.unwrap_or_else(|| self.activity_target().remote);
                    let entry = activity::delivery_failed_entry(&label, error);
                    self.record_activity(entry, &mut out);
                    // That line is the failure's; the note makes no second.
                    self.append_note(TranscriptKind::Error, text, false, &mut out);
                    self.error_haptic();
                }
            }
            RemoteOutcome::Status(cmux) => {
                if cmux != self.remote_cmux {
                    self.remote_cmux = cmux;
                    out.push(UiEvent::SettingsChanged);
                }
            }
        }
        self.finish(&mut out);
        out
    }

    fn save_restore_token(&mut self, token: String, out: &mut Vec<UiEvent>) {
        let Some((path, _)) = self.linux.as_ref() else {
            return;
        };
        let mut prefs = powerup_platform_linux::LinuxPrefs::load(path);
        if prefs.remote_desktop_restore_token.as_deref() == Some(token.as_str()) {
            return;
        }
        prefs.remote_desktop_restore_token = Some(token);
        if let Err(error) = prefs.save(path) {
            let text = format!("PowerUp couldn't save the desktop's typing permission: {error}");
            self.append(TranscriptKind::Error, &text, out);
        }
    }

    /// Settings → Plugins: the core's inventory (DESIGN v2.28) with what
    /// this app can't run marked unavailable (DESIGN v2.51): media keys
    /// where they can't be taken (Wayland or no display, v2.62 C) and the
    /// keyboard profile where no keys source works. The ACP harnesses run
    /// here (DESIGN v2.67), so they are on or off as `disabledPlugins`
    /// says, as every harness is.
    /// The profiles folder's files and problems are in it (DESIGN v2.60),
    /// and the devices protocol clients registered (DESIGN v2.63 E).
    pub fn plugins(&self) -> Vec<crate::ipc::UiPlugin> {
        use powerup_core::inventory::{
            inventory, plugin_key, InventoryInput, PluginKind, PluginSource, PluginState,
        };
        let mut unavailable = std::collections::BTreeMap::new();
        if !self.media_keys_available() {
            unavailable.insert(
                plugin_key(PluginKind::Profile, MEDIA_KEYS_PROFILE_ID),
                String::from(MEDIA_KEYS_UNAVAILABLE),
            );
        }
        if self.keys_path() == Some(powerup_platform_linux::KeysPath::Unavailable) {
            unavailable.insert(
                plugin_key(PluginKind::Profile, KEYBOARD_PROFILE_ID),
                String::from(
                    "this desktop doesn't let apps hear the F13–F24 keys from the background.",
                ),
            );
        }
        let input = InventoryInput {
            disabled: self.config.disabled_plugins.clone(),
            trusted: self.config.trusted_device_profiles.clone(),
            user_profiles: self
                .profile_load
                .profiles
                .iter()
                .map(powerup_core::inventory::UserProfile::from)
                .collect(),
            problems: self.profile_load.problems.clone(),
            registered: self
                .registered
                .iter()
                .map(
                    |(connection, device)| powerup_core::inventory::RegisteredDevice {
                        connection: *connection,
                        profile_id: device.file.profile.id.clone(),
                        display_name: device.file.profile.display_name.clone(),
                    },
                )
                .collect(),
            unavailable,
        };
        inventory(&input)
            .into_iter()
            .map(|entry| {
                let (state, problem) = match &entry.state {
                    PluginState::On => ("on", None),
                    PluginState::Off => ("off", None),
                    PluginState::Unavailable { reason } => ("unavailable", Some(reason.clone())),
                    PluginState::Failed { error } => ("failed", Some(error.clone())),
                };
                crate::ipc::UiPlugin {
                    kind: entry.kind.name(),
                    key: entry.key(),
                    source: match &entry.source {
                        PluginSource::BuiltIn => String::from("Built in"),
                        PluginSource::UserFile { file_name } => {
                            format!("Profiles folder · {file_name}")
                        }
                        PluginSource::Connection { connection } => {
                            format!("Registered by a connected script · connection {connection}")
                        }
                    },
                    id: entry.id,
                    display_name: entry.display_name,
                    state,
                    problem,
                }
            })
            .collect()
    }

    /// The button editor's profiles (the device chips), each with the
    /// mapping its presses resolve to: the built-ins (the gamepads, the
    /// keyboard, then the media keys, DESIGN v2.62 D), the Shortcuts
    /// device (DESIGN v2.74 E.1), then the profiles
    /// folder's files in load order (DESIGN v2.60 D), then each connected
    /// registered device's profile, newest first (DESIGN v2.63 D), each
    /// with the layout it brought until one is stored and no picture.
    fn profiles(&self) -> Vec<crate::ipc::UiProfile> {
        let slot_profile = self.slot_pad().map(|pad| self.applied_profile(&pad));
        let slot_registered = self
            .slot_registered()
            .and_then(|connection| self.registered.get(&connection))
            .map(|device| device.file.profile.id.clone());
        let in_use = slot_profile
            .as_ref()
            .map(|p| p.profile_id.clone())
            .or(slot_registered);
        // One tab per id, showing what `own_profile` resolves: a connected
        // registered device's profile takes the place of a file with the
        // same id only while it holds the slot.
        let mut registered: Vec<&ProfileFile> = Vec::new();
        for device in self.script_devices() {
            let id = &device.file.profile.id;
            if registered.iter().any(|file| &file.profile.id == id) {
                continue;
            }
            if let Some(file) = self.registration_for(id) {
                registered.push(file);
            }
        }
        let held = |id: &str| registered.iter().any(|file| file.profile.id == id);
        let reason = |id: &str| {
            slot_profile
                .as_ref()
                .filter(|p| p.profile_id == id)
                .map(pad_profile_reason)
        };
        let ui_mapping = |mapping: DeviceMapping| {
            mapping
                .iter()
                .map(|(control, action)| (control.clone(), crate::ipc::UiAction::from_core(action)))
                .collect()
        };
        let built_ins = GAMEPAD_PROFILE_IDS
            .iter()
            .chain([&KEYBOARD_PROFILE_ID, &MEDIA_KEYS_PROFILE_ID])
            .filter_map(|id| built_in_profile(id))
            .map(|profile| crate::ipc::UiProfile {
                mapping: ui_mapping(effective_mapping(&self.config, &profile.id)),
                in_use: in_use.as_deref() == Some(profile.id.as_str()),
                off: (profile.id == KEYBOARD_PROFILE_ID && !self.config.keyboard_keys_enabled)
                    || (profile.id == MEDIA_KEYS_PROFILE_ID && !self.config.media_keys_enabled),
                picture: built_in_picture(&profile.id),
                source: "builtIn",
                reason: reason(&profile.id),
                profile,
            });
        let files = self
            .profile_load
            .profiles
            .iter()
            .filter(|loaded| !held(&loaded.file.profile.id))
            .map(|loaded| crate::ipc::UiProfile {
                mapping: ui_mapping(effective_mapping_with(
                    &self.config,
                    &loaded.file.profile.id,
                    Some(&loaded.file.default_mapping),
                )),
                in_use: in_use.as_deref() == Some(loaded.file.profile.id.as_str()),
                off: false,
                picture: None,
                source: "file",
                reason: reason(&loaded.file.profile.id),
                profile: loaded.file.profile.clone(),
            });
        let scripts = registered.iter().map(|file| crate::ipc::UiProfile {
            mapping: ui_mapping(effective_mapping_with(
                &self.config,
                &file.profile.id,
                Some(&file.default_mapping),
            )),
            in_use: in_use.as_deref() == Some(file.profile.id.as_str()),
            off: false,
            picture: None,
            source: "registered",
            reason: None,
            profile: file.profile.clone(),
        });
        // The Shortcuts device after the media keys (DESIGN v2.74 E.1):
        // one control per recorded shortcut, each with its action or None,
        // and no picture, so the editor shows the list.
        let recorded = shortcuts_profile(&self.config.keyboard_shortcuts, self.shortcut_os);
        let stored = self.config.device_mappings.get(SHORTCUTS_PROFILE_ID);
        let shortcuts = crate::ipc::UiProfile {
            mapping: recorded
                .controls
                .iter()
                .map(|control| {
                    let action = stored
                        .and_then(|mapping| mapping.get(&control.id))
                        .cloned()
                        .unwrap_or(Action::None);
                    (control.id.clone(), crate::ipc::UiAction::from_core(&action))
                })
                .collect(),
            in_use: false,
            off: !self.config.keyboard_shortcuts_enabled,
            picture: None,
            source: "builtIn",
            reason: None,
            profile: recorded,
        };
        built_ins
            .chain(std::iter::once(shortcuts))
            .chain(files)
            .chain(scripts)
            .collect()
    }

    /// The connected controller in the slot.
    fn slot_pad(&self) -> Option<ConnectedDevice> {
        let slot = self.slot.as_ref()?;
        self.controllers
            .connected()
            .into_iter()
            .find(|pad| &pad.id == slot)
    }

    /// The button editor's Profile for this controller (DESIGN v2.61 F):
    /// for the gamepad in the slot, what it uses, what was picked, and
    /// what can be: the three gamepad built-ins, then each file with
    /// element bindings that is on, or that it uses now.
    fn pad_profile_view(&self) -> Option<crate::ipc::UiPadProfile> {
        use powerup_core::inventory::{plugin_key, PluginKind};
        let pad = self.slot_pad()?;
        let applied = self.applied_profile(&pad);
        let built_ins = GAMEPAD_PROFILE_IDS
            .iter()
            .filter_map(|id| built_in_profile(id));
        let files = self
            .profile_load
            .profiles
            .iter()
            .filter(|loaded| !loaded.file.element_controls.is_empty())
            .filter(|loaded| {
                let id = &loaded.file.profile.id;
                *id == applied.profile_id
                    || !self
                        .config
                        .disabled_plugins
                        .contains(&plugin_key(PluginKind::Profile, id))
            })
            .map(|loaded| loaded.file.profile.clone());
        let choices = built_ins
            .chain(files)
            .map(|profile| crate::ipc::UiProfileChoice {
                id: profile.id,
                display_name: profile.display_name,
            })
            .collect();
        Some(crate::ipc::UiPadProfile {
            picked: self.config.controller_profiles.get(&pad.id).cloned(),
            device: pad.id,
            profile: applied.profile_id,
            choices,
        })
    }

    /// The model download asked for, for the app to run; taken once.
    pub fn take_download(&mut self) -> Option<String> {
        self.download_job.take()
    }

    /// A running download's progress.
    pub fn download_progress(&mut self, done: u64, total: u64) -> Vec<UiEvent> {
        let Some(download) = &mut self.download else {
            return Vec::new();
        };
        download.done = done;
        download.total = total;
        vec![UiEvent::Download {
            download: self.download.clone(),
        }]
    }

    /// The download is over: a note when it worked, the reason when not.
    pub fn download_finished(&mut self, result: Result<(), String>) -> Vec<UiEvent> {
        let mut out = Vec::new();
        let Some(download) = self.download.take() else {
            return out;
        };
        match result {
            Ok(()) => self.append(
                TranscriptKind::System,
                &format!(
                    "The {} speech model is ready: dictation works now.",
                    download.id
                ),
                &mut out,
            ),
            Err(error) => self.append(
                TranscriptKind::Error,
                &format!(
                    "Couldn't download the {} speech model: {error}",
                    download.id
                ),
                &mut out,
            ),
        }
        out.push(UiEvent::Download { download: None });
        out.push(UiEvent::SettingsChanged);
        out
    }

    fn save_config(&mut self, out: &mut Vec<UiEvent>) {
        let Some(store) = &self.store else { return };
        if let Err(error) = store.save_config(&self.config) {
            let message = format!("Couldn't save the settings: {error}");
            self.append(TranscriptKind::Error, &message, out);
        }
    }

    fn append(&mut self, kind: TranscriptKind, text: &str, out: &mut Vec<UiEvent>) {
        self.append_note(kind, text, true, out);
    }

    /// Appends one note to the transcript. An Error note made while no
    /// press is open is also its own failure line in the activity feed
    /// (DESIGN v2.59 F), since the window draws no transcript;
    /// `error_line: false` is for a remote delivery failure, which
    /// records its own line.
    fn append_note(
        &mut self,
        kind: TranscriptKind,
        text: &str,
        error_line: bool,
        out: &mut Vec<UiEvent>,
    ) {
        let text = text.trim();
        if text.is_empty() {
            return;
        }
        // The one place a press's notes are gathered (DESIGN v2.57).
        self.gather(ActivityStep::Noted {
            kind,
            text: text.to_owned(),
        });
        if kind == TranscriptKind::Error && error_line && self.activity_steps.is_none() {
            if let Some(entry) =
                activity::error_note_entry(&self.activity_target(), self.is_remote(), text)
            {
                self.record_activity(entry, out);
            }
        }
        let entry = TranscriptEntry {
            id: new_uuid(),
            kind,
            text: text.to_owned(),
            date_seconds: seconds_since_1970(),
        };
        if let (Some(store), Some(project)) = (&self.store, &self.transcript_project) {
            store.append_entry(project, &entry);
        }
        // Protocol clients hear every new entry (macOS `appendEntry`);
        // restored history never.
        if let Some(read_back) = self.read_back.as_mut() {
            read_back.broadcast(&ServerMessage::Transcript(entry.clone()));
        }
        let entry = ui_entry(&entry);
        self.entries.push(entry.clone());
        let overflow = self.entries.len().saturating_sub(MAX_ENTRIES);
        self.entries.drain(..overflow);
        out.push(UiEvent::Entry { entry });
    }

    fn show_project(&mut self, project_dir: &str, restore_history: bool, out: &mut Vec<UiEvent>) {
        self.transcript_project = Some(project_dir.to_owned());
        if !restore_history {
            return;
        }
        let mut entries: Vec<UiEntry> = self
            .store
            .as_ref()
            .map(|store| store.load_transcript(project_dir))
            .unwrap_or_default()
            .iter()
            .map(ui_entry)
            .collect();
        if !entries.is_empty() {
            let overflow = entries.len().saturating_sub(MAX_ENTRIES - 1);
            entries.drain(..overflow);
            entries.push(UiEntry {
                id: new_uuid(),
                kind: TranscriptKind::System.name(),
                text: String::from(RESTORED_MARKER),
                date: seconds_since_1970(),
            });
        }
        self.entries = entries.clone();
        out.push(UiEvent::Transcript { entries });
    }
}

/// A control's name in the feed: its built-in profile's display name ("R2
/// Trigger", "F19"), else its id (`Runtime::control_name` also knows the
/// profile files').
fn control_name(profile_id: &str, control: &str) -> String {
    built_in_profile(profile_id)
        .and_then(|profile| {
            profile
                .controls
                .into_iter()
                .find(|descriptor| descriptor.id == control)
                .map(|descriptor| descriptor.display_name)
        })
        .unwrap_or_else(|| control.to_owned())
}

/// A registered device's Controller id (`Registered/<profile id>`).
fn is_registered_id(id: &str) -> bool {
    id.strip_prefix(REGISTERED_KIND)
        .is_some_and(|rest| rest.starts_with('/'))
}

fn ui_entry(entry: &TranscriptEntry) -> UiEntry {
    UiEntry {
        id: entry.id.clone(),
        kind: UiEntry::kind_of(entry.kind),
        text: entry.text.clone(),
        date: entry.date_seconds,
    }
}

/// A folder as the platform places it: absolute, symlinks resolved, and
/// on Windows without the verbatim prefix `canonicalize` adds (`\\?\C:\…`
/// is `C:\…`, `\\?\UNC\srv\share` is `\\srv\share`), as `placed_path`
/// strips it.
pub fn placed_folder(path: &str) -> Option<String> {
    let path = path.trim();
    if path.is_empty() {
        return None;
    }
    let canonical = std::fs::canonicalize(path)
        .ok()
        .filter(|path| path.is_dir())?;
    Some(
        powerup_platform_windows::hooks::strip_verbatim(&canonical)
            .to_string_lossy()
            .into_owned(),
    )
}

/// The longest Last reply card link the app opens, in bytes.
const MAX_LINK_BYTES: usize = 2048;

/// Whether a Last reply card link may go to the default browser (DESIGN
/// v2.64 C): what the web view sends (`new URL(href).href`, which is
/// always ASCII) checked again, so nothing but a web address ever reaches
/// the system's opener. Printable ASCII with no space, `"`, `<`, `>` or
/// backslash (`URL` percent-encodes the first four and the web view sends
/// no backslash), at most 2048 bytes; `http://` or `https://`, then a host
/// that isn't empty, with no user name or password.
fn web_link(url: &str) -> bool {
    if url.len() > MAX_LINK_BYTES
        || !url
            .bytes()
            .all(|byte| byte.is_ascii_graphic() && !b"\"<>\\".contains(&byte))
    {
        return false;
    }
    let Some(rest) = url
        .strip_prefix("https://")
        .or_else(|| url.strip_prefix("http://"))
    else {
        return false;
    };
    let authority = rest.split(['/', '?', '#']).next().unwrap_or_default();
    !authority.is_empty() && !authority.starts_with(':') && !authority.contains('@')
}
