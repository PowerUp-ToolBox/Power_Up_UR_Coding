//! PowerUp for Windows and Linux (spec #103): the Tauri v2 window over
//! [`powerup_app::runtime::Runtime`]. Three commands (`command`,
//! `snapshot`, `settings`), one event (`ui-event`) and the folder dialog
//! are the whole surface the web view has.
//!
//! The same binary is Claude Code's hook relay (DESIGN v2.58):
//! `powerup hook-relay` posts the hook's event and exits before any
//! window, tray or store is made.
#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

use std::collections::{BTreeMap, BTreeSet};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{mpsc, Mutex};
use std::time::Duration;

use powerup_app::ipc::{Snapshot, UiCommand, UiEvent, UiSettings, VoiceMode};
use powerup_app::remote::{
    own_window_check, RemoteJob, RemoteWorker, StdCommandRunner, SystemTypists,
};
use powerup_app::runtime::{
    split_shortcut_id, Platform, Runtime, TranscribeJob, KEY_HOLD_PREFIX, MEDIA_KEY_HOLD_PREFIX,
    SHORTCUT_HOLD_PREFIX,
};
use powerup_app::store::{default_root, Store};
use powerup_app::summary::{SummaryJob, SUMMARY_TIMEOUT};
use powerup_app::voice::find_engine;
use powerup_core::platform::{
    AudioInput, ControllerHost, InputMeter, ModelStore, ProcessHost, SpeechRecognizer,
    SpeechSynthesizer,
};
use powerup_core::shortcuts::{Chord, ShortcutClaim};
use powerup_platform_linux::portal::{portal_shortcut_list, same_binding};
use powerup_platform_linux::{KeysPath, PortalShortcut, ShortcutsWorker};
use powerup_platform_windows::{CurlModelStore, StdProcesses, WhisperRecognizer};

/// The Controller slot's pads: the Linux adapter on Linux (hidraw and
/// evdev), the Windows one elsewhere (a stub off Windows).
#[cfg(target_os = "linux")]
type Controllers = powerup_platform_linux::LinuxControllers;
#[cfg(not(target_os = "linux"))]
type Controllers = powerup_platform_windows::WindowsControllers;
use tauri::menu::{CheckMenuItem, Menu, MenuItem, PredefinedMenuItem};
use tauri::tray::{MouseButton, MouseButtonState, TrayIconBuilder, TrayIconEvent};
use tauri::{AppHandle, Emitter, Manager, RunEvent, State, WindowEvent, Wry};
use tauri_plugin_global_shortcut::{Code, GlobalShortcutExt, Modifiers, Shortcut, ShortcutState};

/// The Output slot's voice: SAPI on Windows, speech-dispatcher on Linux,
/// none elsewhere.
#[cfg(windows)]
type Speech = powerup_platform_windows::ProcessSynthesizer;
#[cfg(target_os = "linux")]
type Speech = powerup_platform_linux::SpeechDispatcher;
#[cfg(not(any(windows, target_os = "linux")))]
type Speech = powerup_app::devices::NoSpeech;

/// The Input slot's microphone: parecord, pw-record or arecord on Linux;
/// waveIn on Windows (a stub elsewhere).
#[cfg(target_os = "linux")]
type Audio = powerup_platform_linux::LinuxAudioInput;
#[cfg(not(target_os = "linux"))]
type Audio = powerup_platform_windows::WindowsAudioInput;

/// Settings → Devices' input level meter: the same recorders on Linux,
/// waveIn on Windows (a stub elsewhere).
#[cfg(target_os = "linux")]
type Meter = powerup_platform_linux::LinuxInputMeter;
#[cfg(not(target_os = "linux"))]
type Meter = powerup_platform_windows::WindowsInputMeter;

type AppRuntime = Runtime<StdProcesses, Audio, Controllers, Speech, Meter>;
type Shared = Mutex<AppRuntime>;

/// Hook read-back on Windows and Linux (DESIGN v2.58): the real Claude
/// settings file and the loopback listener. The only place the real-path
/// host is built; a Mac build has none (ADR 0014 point 4).
#[cfg(any(windows, target_os = "linux"))]
fn set_read_back(runtime: &mut Runtime<StdProcesses, Audio, Controllers, Speech, Meter>) {
    use powerup_app::readback::{read_back_supported, relay_program, ReadBack};
    use powerup_platform_windows::{LoopbackSockets, WindowsHookHost};
    if !read_back_supported(std::env::consts::OS) {
        return;
    }
    let program = relay_program(
        std::env::var_os("APPIMAGE"),
        std::env::var_os("APPDIR"),
        std::env::current_exe().ok(),
    )
    .unwrap_or_default();
    let hooks = WindowsHookHost {
        program,
        ..Default::default()
    };
    runtime.set_read_back(ReadBack::new(hooks, Box::new(LoopbackSockets::new())));
}
#[cfg(not(any(windows, target_os = "linux")))]
fn set_read_back(_runtime: &mut Runtime<StdProcesses, Audio, Controllers, Speech, Meter>) {}

/// Whether Open Bluetooth Settings works here: always on Windows, on
/// Linux when a known panel is installed, nowhere else.
#[cfg(windows)]
fn can_open_bluetooth() -> bool {
    true
}
#[cfg(target_os = "linux")]
fn can_open_bluetooth() -> bool {
    powerup_platform_linux::bluetooth::session_command().is_some()
}
#[cfg(not(any(windows, target_os = "linux")))]
fn can_open_bluetooth() -> bool {
    false
}

/// Opens the system's Bluetooth settings.
#[cfg(target_os = "linux")]
fn open_bluetooth() -> powerup_core::platform::PlatformResult<()> {
    powerup_platform_linux::bluetooth::open_settings()
}
#[cfg(not(target_os = "linux"))]
fn open_bluetooth() -> powerup_core::platform::PlatformResult<()> {
    powerup_platform_windows::devices::open_bluetooth_settings()
}

/// Opens the Bluetooth settings off the runtime's lock; a failure is shown
/// in Settings → Devices.
fn bluetooth(app: &AppHandle) {
    if let Err(error) = open_bluetooth() {
        let events = match app.state::<Shared>().lock() {
            Ok(mut runtime) => runtime.bluetooth_failed(error.to_string()),
            Err(_) => return,
        };
        emit(app, events);
    }
}

/// Whether Show Folder works here (DESIGN v2.60 E): always on Windows, on
/// Linux when `xdg-open` or `gio` is installed, nowhere else.
#[cfg(windows)]
fn can_show_profiles_folder() -> bool {
    true
}
#[cfg(target_os = "linux")]
fn can_show_profiles_folder() -> bool {
    powerup_platform_linux::bluetooth::can_open()
}
#[cfg(not(any(windows, target_os = "linux")))]
fn can_show_profiles_folder() -> bool {
    false
}

/// Opens a folder in the system's file manager.
#[cfg(target_os = "linux")]
fn open_folder(path: &std::path::Path) -> powerup_core::platform::PlatformResult<()> {
    powerup_platform_linux::bluetooth::open_target(path.as_os_str())
}
#[cfg(not(target_os = "linux"))]
fn open_folder(path: &std::path::Path) -> powerup_core::platform::PlatformResult<()> {
    powerup_platform_windows::devices::open_folder(path)
}

/// Opens the profiles folder off the runtime's lock; a failure is shown
/// in Settings → Plugins.
fn profiles_folder(app: &AppHandle, path: &std::path::Path) {
    if let Err(error) = open_folder(path) {
        let events = match app.state::<Shared>().lock() {
            Ok(mut runtime) => runtime.profiles_folder_failed(error.to_string()),
            Err(_) => return,
        };
        emit(app, events);
    }
}

/// Opens a Last reply card link in the default browser (DESIGN v2.64 C).
#[cfg(target_os = "linux")]
fn open_link(url: &str) -> powerup_core::platform::PlatformResult<()> {
    powerup_platform_linux::bluetooth::open_target(std::ffi::OsStr::new(url))
}
#[cfg(not(target_os = "linux"))]
fn open_link(url: &str) -> powerup_core::platform::PlatformResult<()> {
    powerup_platform_windows::devices::open_link(url)
}

/// Opens a link off the runtime's lock and off the main thread (the
/// Windows shell waits); a failure is a notice over the prompt box.
fn link(app: &AppHandle, url: String) {
    let app = app.clone();
    std::thread::spawn(move || {
        if let Err(error) = open_link(&url) {
            let events = match app.state::<Shared>().lock() {
                Ok(mut runtime) => runtime.link_failed(error.to_string()),
                Err(_) => return,
            };
            emit(&app, events);
        }
    });
}

/// The window went to the tray or came back: the runtime's meter follows,
/// and test mode turns off when it goes.
fn window_shown(app: &AppHandle, shown: bool) {
    let events = match app.state::<Shared>().lock() {
        Ok(mut runtime) => runtime.set_window_shown(shown),
        Err(_) => return,
    };
    emit(app, events);
}

/// The controller adapter's doctor message, where it has one.
#[cfg(target_os = "linux")]
fn controller_problem(controllers: &Controllers) -> Option<String> {
    controllers.problem()
}
#[cfg(not(target_os = "linux"))]
fn controller_problem(_controllers: &Controllers) -> Option<String> {
    None
}

/// One tick of the pump, under the lock: what the pads, registered
/// devices and harness did, the controller doctor's message, and the
/// capture job a hold's release (or a device gone mid-hold) ended, for
/// the app to transcribe off the lock as `key_source` does.
fn pump_tick<P, A, C, S, M>(
    runtime: &mut Runtime<P, A, C, S, M>,
    problem: impl FnOnce(&C) -> Option<String>,
) -> (Vec<UiEvent>, Option<TranscribeJob>)
where
    P: ProcessHost,
    A: AudioInput,
    C: ControllerHost,
    S: SpeechSynthesizer,
    M: InputMeter,
{
    let mut events = runtime.poll();
    let problem = problem(runtime.controller_host());
    events.extend(runtime.set_controller_problem(problem));
    (events, runtime.take_job())
}

const INTERNAL_ERROR: &str = "PowerUp hit an internal error; restart it.";

/// The event every change goes out as.
const UI_EVENT: &str = "ui-event";

/// The keyboard profile's keys as global shortcuts, by control id.
const KEYBOARD_KEYS: [(Code, &str); 12] = [
    (Code::F13, "f13"),
    (Code::F14, "f14"),
    (Code::F15, "f15"),
    (Code::F16, "f16"),
    (Code::F17, "f17"),
    (Code::F18, "f18"),
    (Code::F19, "f19"),
    (Code::F20, "f20"),
    (Code::F21, "f21"),
    (Code::F22, "f22"),
    (Code::F23, "f23"),
    (Code::F24, "f24"),
];

/// The media-keys profile's keys as global shortcuts, by control id
/// (DESIGN v2.62 A). Play/Pause is `MediaPlayPause` on Windows
/// (VK_MEDIA_PLAY_PAUSE); global-hotkey has no X11 keysym for it, so on
/// Linux it is `MediaPlay` (XF86AudioPlay, the key a keyboard's Play/Pause
/// sends there).
const MEDIA_KEYS: [(Code, &str); 6] = [
    #[cfg(target_os = "linux")]
    (Code::MediaPlay, "play-pause"),
    #[cfg(not(target_os = "linux"))]
    (Code::MediaPlayPause, "play-pause"),
    (Code::MediaTrackNext, "next-track"),
    (Code::MediaTrackPrevious, "previous-track"),
    (Code::AudioVolumeUp, "volume-up"),
    (Code::AudioVolumeDown, "volume-down"),
    (Code::AudioVolumeMute, "mute"),
];

/// A recorded shortcut's chord as the plugin's hot key (DESIGN v2.74 D):
/// ctrl, alt, shift and meta (Win, Super) with the key's
/// `KeyboardEvent.code`, which is the plugin's `Code` name too.
fn chord_shortcut(chord: &Chord) -> Option<Shortcut> {
    let mut mods = Modifiers::empty();
    for (on, flag) in [
        (chord.modifiers.ctrl, Modifiers::CONTROL),
        (chord.modifiers.alt, Modifiers::ALT),
        (chord.modifiers.shift, Modifiers::SHIFT),
        (chord.modifiers.meta, Modifiers::SUPER),
    ] {
        if on {
            mods |= flag;
        }
    }
    let code: Code = chord.key.parse().ok()?;
    Some(Shortcut::new(Some(mods), code))
}

/// A hold owner id from `Runtime::shortcut_keys` as its shortcut: a Macro Pad
/// key, a media key, or a recorded shortcut (`shortcuts/<id>@<chord>`).
fn shortcut_for(id: &str) -> Option<Shortcut> {
    if id.starts_with(SHORTCUT_HOLD_PREFIX) {
        return split_shortcut_id(id).and_then(|(_, chord)| chord_shortcut(&chord));
    }
    let (table, control): (&[(Code, &str)], &str) =
        if let Some(control) = id.strip_prefix(KEY_HOLD_PREFIX) {
            (&KEYBOARD_KEYS, control)
        } else {
            (&MEDIA_KEYS, id.strip_prefix(MEDIA_KEY_HOLD_PREFIX)?)
        };
    table
        .iter()
        .find(|(_, key)| *key == control)
        .map(|(code, _)| Shortcut::new(None, *code))
}

/// The tray's items whose text follows the state.
struct Tray {
    listen: MenuItem<Wry>,
    speak: CheckMenuItem<Wry>,
}

/// The global shortcuts held now, and the set last asked for (DESIGN
/// v2.62 B), as hold owner ids; and each recorded shortcut's claim as its
/// registration last went (DESIGN v2.74 G), by control id. A claim is
/// kept while its shortcut isn't wanted (recording, say), so the card
/// still says how it went; the config's own claims (`notMapped`, `off`)
/// win over it in the runtime.
#[derive(Default)]
struct HeldKeys {
    registered: BTreeSet<String>,
    wanted: Option<BTreeSet<String>>,
    claims: BTreeMap<String, ShortcutClaim>,
}

/// A recorded shortcut's claim when the plugin refused it: another app (or
/// the OS) holds the chord, or it failed for another reason. The plugin
/// passes `global-hotkey`'s error on as its words.
fn refused_claim(error: &str) -> ShortcutClaim {
    if error.contains("already registered") {
        ShortcutClaim::Taken
    } else {
        ShortcutClaim::Failed
    }
}

/// Windows: the session watch (#301 plan, item 11), kept for the run; a
/// lock, a sign-out or a suspend lets every held key go.
struct SessionWatched(Mutex<Option<powerup_platform_windows::shortcuts::SessionWatch>>);

struct KeysRegistered(Mutex<HeldKeys>);

/// Wayland: the Shortcuts device's GlobalShortcuts session (DESIGN v2.74
/// D). Its worker starts once a run, off the main thread, the first time
/// the portal has shortcuts to bind; the list it was last given is kept so
/// a sync that changes nothing sends nothing.
#[derive(Default)]
struct ShortcutsPortal(Mutex<PortalBinding>);

#[derive(Default)]
struct PortalBinding {
    worker: Option<ShortcutsWorker>,
    started: bool,
    bound: Option<Vec<PortalShortcut>>,
}

/// One shell sync waits on the main thread at most (DESIGN v2.62 B): a
/// queued one reads the newest state when it runs, so later asks fold
/// into it.
#[derive(Default)]
struct ShellQueued(AtomicBool);

impl ShellQueued {
    /// Whether this ask must queue a sync: none is waiting.
    fn ask(&self) -> bool {
        !self.0.swap(true, Ordering::AcqRel)
    }

    /// The queued sync starts: an ask from now on queues another.
    fn start(&self) {
        self.0.store(false, Ordering::Release);
    }
}

/// Linux on Wayland: the Global Shortcuts portal is listened to (once a
/// run: the runtime ignores the keys while they are off).
struct PortalKeys(Mutex<bool>);

/// Where the Linux prefs live: beside the config.
#[cfg(target_os = "linux")]
fn linux_prefs_path() -> std::path::PathBuf {
    default_root().join("linux.json")
}

fn emit(app: &AppHandle, events: Vec<UiEvent>) {
    // Test mode holds every recorded shortcut while it is on (DESIGN v2.74
    // C.5), so the shell follows it too.
    let follow = events.iter().any(|event| {
        matches!(
            event,
            UiEvent::Voice { .. }
                | UiEvent::SettingsChanged
                | UiEvent::Status { .. }
                | UiEvent::TestMode { .. }
        )
    });
    for event in events {
        let _ = app.emit(UI_EVENT, event);
    }
    if follow {
        sync_shell(app);
    }
}

/// The tray's labels and the global shortcuts follow the runtime, on the
/// main thread (DESIGN v2.62 B). Menu calls and the global-shortcut
/// plugin's register and unregister wait for the main thread, and on X11
/// `global-hotkey`'s register also waits for its events thread, which runs
/// the key handler. So the pump, the launch and the key handler only post
/// the sync and never wait; on the main thread `run_on_main_thread` runs
/// it at once.
fn sync_shell(app: &AppHandle) {
    let Some(queued) = app.try_state::<ShellQueued>() else {
        return;
    };
    if !queued.ask() {
        return;
    }
    let handle = app.clone();
    let posted = app.run_on_main_thread(move || {
        if let Some(queued) = handle.try_state::<ShellQueued>() {
            queued.start();
        }
        sync_shell_now(&handle);
    });
    if posted.is_err() {
        queued.start();
    }
}

/// `sync_shell`'s work, on the main thread. Read under the lock, applied
/// after it.
fn sync_shell_now(app: &AppHandle) {
    let Ok((listening, speaking, keys, keys_path, wanted, portal)) =
        app.state::<Shared>().lock().map(|runtime| {
            let (listening, speaking) = runtime.tray_state();
            (
                listening,
                speaking,
                runtime.config().keyboard_keys_enabled,
                runtime.keys_path(),
                runtime.shortcut_keys(),
                runtime
                    .portal_shortcut_ids()
                    .map(|ids| portal_shortcut_list(&runtime.config().keyboard_shortcuts, &ids)),
            )
        })
    else {
        return;
    };
    if let Some(tray) = app.try_state::<Tray>() {
        let _ = tray.listen.set_text(if listening {
            "Stop Listening"
        } else {
            "Start Listening"
        });
        let _ = tray.speak.set_checked(speaking);
    }
    // X11, and the other systems: the global-shortcut plugin's grabs, the
    // runtime's set (the F13–F24 keys only off the portal path).
    register_keys(app, wanted, keys_path == Some(KeysPath::X11Grabs));
    if keys && keys_path == Some(KeysPath::Portal) {
        listen_portal_keys(app);
    }
    if let Some(list) = portal {
        bind_portal_shortcuts(app, list);
    }
}

/// Wayland: the recorded shortcuts the portal should hold (DESIGN v2.74
/// D). The first list starts the session's worker on its own thread (a
/// D-Bus round trip, never on the main thread), which then syncs again
/// to bind; after that only a changed list is sent. Keys and claims come
/// back by control id.
fn bind_portal_shortcuts(app: &AppHandle, list: Vec<PortalShortcut>) {
    let Some(portal) = app.try_state::<ShortcutsPortal>() else {
        return;
    };
    let Ok(mut binding) = portal.0.lock() else {
        return;
    };
    if let Some(worker) = &binding.worker {
        // A rename changes only the description: no new bind, which
        // would close the session and ask the person again.
        let rebind = binding
            .bound
            .as_ref()
            .is_none_or(|bound| !same_binding(bound, &list));
        if rebind {
            worker.bind(list.clone());
            binding.bound = Some(list);
        }
        return;
    }
    if binding.started || list.is_empty() {
        return;
    }
    binding.started = true;
    let handle = app.clone();
    std::thread::spawn(move || {
        let keys = handle.clone();
        let on_key = Box::new(move |control: &str, pressed: bool| {
            key_source(&keys, |runtime| runtime.shortcut_event(control, pressed));
        });
        let claimed = handle.clone();
        let on_claims = Box::new(move |claims: BTreeMap<String, ShortcutClaim>| {
            let events = match claimed.state::<Shared>().lock() {
                Ok(mut runtime) => runtime.set_shortcut_claims(claims),
                Err(_) => return,
            };
            emit(&claimed, events);
        });
        match ShortcutsWorker::start(on_key, on_claims) {
            Ok(worker) => {
                if let Some(portal) = handle.try_state::<ShortcutsPortal>() {
                    if let Ok(mut binding) = portal.0.lock() {
                        binding.worker = Some(worker);
                    }
                }
                sync_shell(&handle);
            }
            Err(error) => {
                eprintln!("PowerUp couldn't bind your shortcuts: {error}");
                // Every one the portal would have held reads Failed.
                let events = match handle.state::<Shared>().lock() {
                    Ok(mut runtime) => {
                        let claims = runtime
                            .portal_shortcut_ids()
                            .unwrap_or_default()
                            .into_iter()
                            .map(|id| (id, ShortcutClaim::Failed))
                            .collect();
                        runtime.set_shortcut_claims(claims)
                    }
                    Err(_) => return,
                };
                emit(&handle, events);
            }
        }
    });
}

/// Ask Again (DESIGN v2.74 G): the portal binds the list again, so the
/// desktop shows its dialog after a decline or a failure.
fn ask_portal_again(app: &AppHandle) {
    if let Some(portal) = app.try_state::<ShortcutsPortal>() {
        if let Ok(binding) = portal.0.lock() {
            if let Some(worker) = &binding.worker {
                worker.ask_again();
            }
        }
    }
}

/// Wayland with the Global Shortcuts portal: the desktop shows its own
/// dialog to confirm the keys, then each press reaches the runtime.
fn listen_portal_keys(app: &AppHandle) {
    let Some(started) = app.try_state::<PortalKeys>() else {
        return;
    };
    let Ok(mut started) = started.0.lock() else {
        return;
    };
    if *started {
        return;
    }
    *started = true;
    let handle = app.clone();
    std::thread::spawn(move || {
        let on_key =
            Box::new(move |control: &str, pressed: bool| key_control(&handle, control, pressed));
        if let Err(error) = powerup_platform_linux::portal::listen_shortcuts(on_key) {
            eprintln!("PowerUp couldn't bind the F13–F24 keys: {error}");
        }
    });
}

/// Holds the runtime's wanted keys and no others (spec #103: global
/// shortcuts are off by default; DESIGN v2.62 B: a media key only while it
/// is mapped). Only the difference from what is held is registered or
/// let go, so one profile turning off leaves the other's keys alone. A key
/// another app holds is skipped, said once, and reported to the runtime;
/// it is tried again only when the wanted set changes. Main thread only
/// (`sync_shell`): `KeysRegistered` is held across the plugin's calls, so
/// no other thread may wait on it.
fn register_keys(app: &AppHandle, wanted: Vec<String>, x11: bool) {
    let Some(held) = app.try_state::<KeysRegistered>() else {
        return;
    };
    let wanted: BTreeSet<String> = wanted.into_iter().filter(|id| takes(id)).collect();
    let (taken, claims) = {
        let Ok(mut held) = held.0.lock() else {
            return;
        };
        if held.wanted.as_ref() == Some(&wanted) {
            return;
        }
        let shortcuts = app.global_shortcut();
        let gone: Vec<String> = held.registered.difference(&wanted).cloned().collect();
        for id in gone {
            if let Some(shortcut) = shortcut_for(&id) {
                let _ = shortcuts.unregister(shortcut);
            }
            held.registered.remove(&id);
        }
        let new: Vec<String> = wanted.difference(&held.registered).cloned().collect();
        let missing = missing_layout_keys(&new, x11);
        let mut taken = Vec::new();
        for id in new {
            // X11: a key the keyboard map has none for can't be grabbed;
            // that shortcut reads `layout` (DESIGN v2.74 G).
            if let Some((control, chord)) = split_shortcut_id(&id) {
                if missing.contains(&chord.key) {
                    held.claims
                        .insert(control.to_owned(), ShortcutClaim::Layout);
                    continue;
                }
            }
            let result = shortcut_for(&id).map(|shortcut| shortcuts.register(shortcut));
            // A recorded shortcut's outcome is its claim (DESIGN v2.74 G);
            // a Macro Pad or media key's refusal is the keys-taken note.
            if let Some((control, _)) = split_shortcut_id(&id) {
                let claim = match &result {
                    Some(Ok(())) => ShortcutClaim::On,
                    Some(Err(error)) => refused_claim(&error.to_string()),
                    None => ShortcutClaim::Failed,
                };
                if claim != ShortcutClaim::On {
                    eprintln!("PowerUp couldn't claim the shortcut {control}: {claim:?}");
                }
                held.claims.insert(control.to_owned(), claim);
            }
            match result {
                Some(Ok(())) => {
                    held.registered.insert(id);
                }
                _ if id.starts_with(SHORTCUT_HOLD_PREFIX) => {}
                _ => taken.push(id),
            }
        }
        held.wanted = Some(wanted);
        (taken, held.claims.clone())
    };
    if !taken.is_empty() {
        eprintln!(
            "PowerUp couldn't take these keys, another app or the desktop holds them: {}",
            taken.join(", ")
        );
    }
    let events = match app.state::<Shared>().lock() {
        Ok(mut runtime) => {
            let mut events = runtime.set_keys_taken(taken);
            // Off the portal only: there the portal reports the claims.
            if runtime.portal_shortcut_ids().is_none() {
                events.extend(runtime.set_shortcut_claims(claims));
            }
            events
        }
        Err(_) => return,
    };
    emit(app, events);
}

/// X11: the recorded shortcuts' keys among `ids` that the active keyboard
/// map has no key for, read again on each registration so a layout switch
/// is seen. Elsewhere none.
fn missing_layout_keys(ids: &[String], x11: bool) -> BTreeSet<String> {
    if !x11 {
        return BTreeSet::new();
    }
    let codes: Vec<String> = ids
        .iter()
        .filter_map(|id| split_shortcut_id(id).map(|(_, chord)| chord.key))
        .collect();
    if codes.is_empty() {
        return BTreeSet::new();
    }
    let codes: Vec<&str> = codes.iter().map(String::as_str).collect();
    powerup_platform_linux::xkeys::missing_shortcut_keys(&codes)
        .map(|missing| missing.into_iter().map(str::to_owned).collect())
        .unwrap_or_default()
}

/// Whether this build takes a wanted key. The macOS dev build leaves the
/// media keys alone: global-hotkey's media-key tap there needs
/// Accessibility (the macOS app has its own, DESIGN v2.23). It leaves the
/// recorded shortcuts to the Mac app too (Carbon hot keys, DESIGN v2.74
/// D), so the two never claim the same chord.
fn takes(id: &str) -> bool {
    cfg!(not(target_os = "macos"))
        || !(id.starts_with(MEDIA_KEY_HOLD_PREFIX) || id.starts_with(SHORTCUT_HOLD_PREFIX))
}

/// A shortcut went down or up: the keyboard profile's key or a media key.
fn key_pressed(app: &AppHandle, shortcut: &Shortcut, pressed: bool) {
    let find = |table: &[(Code, &'static str)]| {
        table
            .iter()
            .find(|(code, _)| *shortcut == Shortcut::new(None, *code))
            .map(|(_, control)| *control)
    };
    if let Some(control) = find(&KEYBOARD_KEYS) {
        key_control(app, control, pressed);
    } else if let Some(control) = find(&MEDIA_KEYS) {
        media_key_control(app, control, pressed);
    } else {
        shortcut_pressed(app, shortcut, pressed);
    }
}

/// A recorded shortcut went down or up (DESIGN v2.74 D): the wanted id
/// whose chord it is names the control. On Windows a press whose Alt or
/// Win would open a menu bar or the Start menu on release is followed by
/// the menu mask's tap first (#301 plan, item 13).
fn shortcut_pressed(app: &AppHandle, shortcut: &Shortcut, pressed: bool) {
    let found = app.state::<Shared>().lock().ok().and_then(|runtime| {
        runtime.shortcut_keys().iter().find_map(|id| {
            let (control, chord) = split_shortcut_id(id)?;
            (chord_shortcut(&chord).as_ref() == Some(shortcut)).then(|| (control.to_owned(), chord))
        })
    });
    let Some((control, chord)) = found else {
        return;
    };
    if pressed && powerup_platform_windows::shortcuts::needs_menu_mask(&chord.modifiers) {
        powerup_platform_windows::shortcuts::mask_menu_key();
    }
    key_source(app, |runtime| runtime.shortcut_event(&control, pressed));
}

/// Every key source's hold ends (sleep, a lock, a sign-out, or the desktop
/// closing the portal's session): no release would ever come.
fn key_sources_stopped(app: &AppHandle) {
    key_source(app, |runtime| runtime.release_key_sources());
}

/// The session watch starts, for the run (#301 plan, item 11): Windows'
/// lock, sign-out and suspend, or logind's sleep and lock on Linux.
/// Elsewhere neither starts.
fn watch_session(app: &AppHandle) {
    let paused = app.clone();
    if let Err(error) = powerup_platform_linux::logind::listen_pauses(Box::new(move |_| {
        key_sources_stopped(&paused)
    })) {
        if cfg!(target_os = "linux") {
            eprintln!("PowerUp can't end held keys when the computer sleeps: {error}");
        }
    }
    let handle = app.clone();
    match powerup_platform_windows::shortcuts::SessionWatch::start(move |_| {
        key_sources_stopped(&handle)
    }) {
        Ok(watch) => {
            if let Some(watched) = app.try_state::<SessionWatched>() {
                if let Ok(mut slot) = watched.0.lock() {
                    *slot = Some(watch);
                }
            }
        }
        Err(error) => {
            if cfg!(windows) {
                eprintln!("PowerUp can't end held keys when the screen locks: {error}");
            }
        }
    }
}

/// One key of the keyboard profile, from either source.
fn key_control(app: &AppHandle, control: &str, pressed: bool) {
    key_source(app, |runtime| runtime.key_event(control, pressed));
}

/// One media key (DESIGN v2.62 A).
fn media_key_control(app: &AppHandle, control: &str, pressed: bool) {
    key_source(app, |runtime| runtime.media_key_event(control, pressed));
}

/// A key source's press, run under the lock; its events and its capture
/// job carried out after.
fn key_source(app: &AppHandle, press: impl FnOnce(&mut AppRuntime) -> Vec<UiEvent>) {
    let (events, job) = match app.state::<Shared>().lock() {
        Ok(mut runtime) => (press(&mut runtime), runtime.take_job()),
        Err(_) => return,
    };
    emit(app, events);
    if let Some(job) = job {
        transcribe(app.clone(), job);
    }
}

/// One command from the tray, as the window would send it.
fn tray_command(app: &AppHandle, command: UiCommand) {
    let (events, job, open_bluetooth, folder, list_outputs) = match app.state::<Shared>().lock() {
        Ok(mut runtime) => (
            runtime.command(command),
            runtime.take_job(),
            runtime.take_bluetooth(),
            runtime.take_profiles_folder(),
            runtime.take_output_listing(),
        ),
        Err(_) => return,
    };
    emit(app, events);
    if list_outputs {
        list_speakers(app.clone());
    }
    if let Some(job) = job {
        transcribe(app.clone(), job);
    }
    if open_bluetooth {
        bluetooth(app);
    }
    if let Some(folder) = folder {
        profiles_folder(app, &folder);
    }
}

fn show_window(app: &AppHandle) {
    if let Some(window) = app.get_webview_window("main") {
        let _ = window.unminimize();
        let _ = window.show();
        let _ = window.set_focus();
    }
    window_shown(app, true);
}

/// The tray: Start/Stop Listening (talk to Claude, sent when it stops),
/// Speak Replies, Show PowerUp and Quit. Clicking the icon shows the
/// window.
fn build_tray(app: &tauri::App, speaking: bool) -> tauri::Result<()> {
    let listen = MenuItem::with_id(app, "listen", "Start Listening", true, None::<&str>)?;
    let speak =
        CheckMenuItem::with_id(app, "speak", "Speak Replies", true, speaking, None::<&str>)?;
    let show = MenuItem::with_id(app, "show", "Show PowerUp", true, None::<&str>)?;
    let quit = MenuItem::with_id(app, "quit", "Quit PowerUp", true, None::<&str>)?;
    let separator = PredefinedMenuItem::separator(app)?;
    let menu = Menu::with_items(app, &[&listen, &speak, &separator, &show, &quit])?;
    let mut tray = TrayIconBuilder::with_id("powerup")
        .tooltip("PowerUp")
        .menu(&menu)
        .show_menu_on_left_click(false)
        .on_menu_event(|app, event| match event.id().as_ref() {
            "listen" => tray_command(
                app,
                UiCommand::ToggleVoice {
                    mode: VoiceMode::Send,
                },
            ),
            "speak" => tray_command(
                app,
                UiCommand::Intent {
                    name: String::from("toggleTTS"),
                    text: None,
                },
            ),
            "show" => show_window(app),
            "quit" => app.exit(0),
            _ => {}
        })
        .on_tray_icon_event(|tray, event| {
            if let TrayIconEvent::Click {
                button: MouseButton::Left,
                button_state: MouseButtonState::Up,
                ..
            } = event
            {
                show_window(tray.app_handle());
            }
        });
    if let Some(icon) = app.default_window_icon() {
        tray = tray.icon(icon.clone());
    }
    tray.build(app)?;
    app.manage(Tray { listen, speak });
    Ok(())
}

/// Lists the Output slot's speakers off the runtime's lock (DESIGN v2.66
/// D: on Windows it is PowerShell and COM, about a second), with a voice
/// of its own, then hands the list back.
fn list_speakers(app: AppHandle) {
    std::thread::spawn(move || {
        let result = Speech::default().outputs();
        let events = match app.state::<Shared>().lock() {
            Ok(mut runtime) => runtime.outputs_listed(result),
            Err(_) => return,
        };
        emit(&app, events);
    });
}

/// Turns a finished capture into text off the runtime's lock, so replies
/// keep streaming meanwhile, then hands the answer back.
fn transcribe(app: AppHandle, job: TranscribeJob) {
    std::thread::spawn(move || {
        let beside_app = std::env::current_exe()
            .ok()
            .and_then(|exe| exe.parent().map(std::path::Path::to_path_buf));
        let on_path = StdProcesses::new().resolve("whisper-cli");
        let result = find_engine(beside_app.as_deref(), on_path, &CurlModelStore::default())
            .and_then(|(cli, model)| {
                WhisperRecognizer::new(cli, model)
                    .transcribe(&job.samples, job.sample_rate, &job.locale)
                    .map_err(|error| error.to_string())
            });
        let state = app.state::<Shared>();
        let events = match state.lock() {
            Ok(mut runtime) => runtime.transcribed(job.mode, result),
            Err(_) => return,
        };
        emit(&app, events);
    });
}

/// The Remote Desktop portal's saved restore token (Linux), so the desktop
/// doesn't ask again after a restart.
#[cfg(target_os = "linux")]
fn saved_restore_token() -> Option<String> {
    powerup_platform_linux::LinuxPrefs::load(&linux_prefs_path()).remote_desktop_restore_token
}
#[cfg(not(target_os = "linux"))]
fn saved_restore_token() -> Option<String> {
    None
}

/// Remote mode's worker (DESIGN v2.56): one thread that runs each job in
/// order, off the runtime's lock (a cmux call can take seconds, the
/// portal's first press waits on the desktop's dialog), then hands the
/// outcome back. The injectors are built in the thread, on first use.
fn start_remote_worker(app: &AppHandle) -> mpsc::Sender<RemoteJob> {
    let (sink, jobs) = mpsc::channel::<RemoteJob>();
    let handle = app.clone();
    let windows = app.clone();
    std::thread::spawn(move || {
        let mut worker = RemoteWorker::new(
            StdCommandRunner,
            SystemTypists::new(saved_restore_token()),
            Box::new(|| StdProcesses::new().resolve("cmux")),
        )
        // "Whatever is in front" never types into PowerUp's own window: on
        // Windows the OS says whose window is in front (native dialogs
        // too), elsewhere the web view windows' focus.
        .with_own_window_check(own_window_check(
            powerup_platform_windows::foreground_is_own,
            move || {
                windows
                    .webview_windows()
                    .values()
                    .any(|window| window.is_focused().unwrap_or(false))
            },
        ));
        for job in jobs {
            // A send a shortcut's release set off may run while its
            // modifiers are still down; typing waits (at most 1 s) until
            // they are up, so Ctrl or Alt never joins the text (#301 plan,
            // item 17). With nothing held it doesn't wait.
            if !matches!(job, RemoteJob::Refresh { .. }) {
                wait_modifiers_up();
            }
            let outcome = worker.run(job);
            let events = match handle.state::<Shared>().lock() {
                Ok(mut runtime) => runtime.remote_done(outcome),
                Err(_) => return,
            };
            emit(&handle, events);
        }
    });
    sink
}

/// Waits (at most 1 s) until no modifier is held: Windows reads the keys'
/// state, X11 the keymap; elsewhere (and on Wayland, which can't see the
/// keyboard) there is nothing to wait for. Each returns at once off its OS.
fn wait_modifiers_up() {
    powerup_platform_windows::shortcuts::wait_modifiers_up();
    powerup_platform_linux::xkeys::wait_modifiers_up();
}

/// Spoken summaries' worker (DESIGN v2.65 F): one thread that runs each
/// summary off the runtime's lock (a model call takes seconds), skipping
/// one already cancelled, then hands the answer back. Only here is
/// `claude` looked up for real.
fn start_summary_worker(app: &AppHandle) -> mpsc::Sender<SummaryJob> {
    let (sink, jobs) = mpsc::channel::<SummaryJob>();
    let handle = app.clone();
    std::thread::spawn(move || {
        for job in jobs {
            if job.is_cancelled() {
                continue;
            }
            let answer = powerup_app::summary::run(
                &job,
                || StdProcesses::new().resolve("claude"),
                SUMMARY_TIMEOUT,
            );
            let events = match handle.state::<Shared>().lock() {
                Ok(mut runtime) => runtime.summarized(job.generation, answer),
                Err(_) => return,
            };
            emit(&handle, events);
        }
    });
    sink
}

/// Fetches a speech model off the runtime's lock, reporting progress at
/// most once a percent.
fn download(app: AppHandle, id: String) {
    std::thread::spawn(move || {
        let state = app.state::<Shared>();
        let mut reported = 0u64;
        let mut progress = |done: u64, total: u64| {
            let percent = done.saturating_mul(100).checked_div(total).unwrap_or(0);
            if percent == reported && done != total {
                return;
            }
            reported = percent;
            let events = match state.lock() {
                Ok(mut runtime) => runtime.download_progress(done, total),
                Err(_) => return,
            };
            emit(&app, events);
        };
        let result = CurlModelStore::default()
            .download(&id, &mut progress)
            .map(|_| ())
            .map_err(|error| error.to_string());
        let events = match state.lock() {
            Ok(mut runtime) => runtime.download_finished(result),
            Err(_) => return,
        };
        emit(&app, events);
    });
}

#[tauri::command]
fn command(app: AppHandle, state: State<'_, Shared>, command: UiCommand) -> Result<(), String> {
    let ask_again = matches!(command, UiCommand::AskShortcutsAgain);
    let (events, job, model, open_bluetooth, folder, url, list_outputs) = {
        let mut runtime = state.lock().map_err(|_| String::from(INTERNAL_ERROR))?;
        let events = runtime.command(command);
        (
            events,
            runtime.take_job(),
            runtime.take_download(),
            runtime.take_bluetooth(),
            runtime.take_profiles_folder(),
            runtime.take_link(),
            runtime.take_output_listing(),
        )
    };
    emit(&app, events);
    if ask_again {
        ask_portal_again(&app);
    }
    if list_outputs {
        list_speakers(app.clone());
    }
    if let Some(job) = job {
        transcribe(app.clone(), job);
    }
    if open_bluetooth {
        bluetooth(&app);
    }
    if let Some(folder) = folder {
        profiles_folder(&app, &folder);
    }
    if let Some(url) = url {
        link(&app, url);
    }
    if let Some(id) = model {
        download(app, id);
    }
    Ok(())
}

#[tauri::command]
fn snapshot(state: State<'_, Shared>) -> Result<Snapshot, String> {
    state
        .lock()
        .map(|runtime| runtime.snapshot())
        .map_err(|_| String::from(INTERNAL_ERROR))
}

#[tauri::command]
fn settings(state: State<'_, Shared>) -> Result<UiSettings, String> {
    let models = CurlModelStore::default().models();
    state
        .lock()
        .map(|mut runtime| runtime.settings(models))
        .map_err(|_| String::from(INTERNAL_ERROR))
}

fn main() {
    // First, before anything else: a hook runs this binary, and Claude
    // waits for it (ADR 0014).
    let args: Vec<std::ffi::OsString> = std::env::args_os().skip(1).collect();
    if let Some(call) = powerup_app::readback::relay_call(&args) {
        powerup_app::readback::run_relay(call);
        return;
    }
    let store = Store {
        root: default_root(),
    };
    // The listener token is minted here, once, as macOS ConfigStore does.
    let config = store.load_config_minting();
    let platform = Platform {
        processes: StdProcesses::new(),
        audio: Audio::default(),
        controllers: Controllers::new(),
        speech: Speech::default(),
        meter: Meter::default(),
    };
    let mut runtime = Runtime::with_platform(platform, config, Some(store));
    // ACP agents (DESIGN v2.67): this process's environment, scrubbed and
    // extended for each agent it starts.
    runtime.set_agent_environment(powerup_platform_windows::processes::current_agent_environment());
    runtime.set_bluetooth_settings(can_open_bluetooth());
    runtime.set_profiles_folder_available(can_show_profiles_folder());
    runtime.rescan_profiles();
    set_read_back(&mut runtime);
    let runtime: Shared = Mutex::new(runtime);
    let app = tauri::Builder::default()
        .plugin(tauri_plugin_dialog::init())
        .plugin(
            tauri_plugin_global_shortcut::Builder::new()
                .with_handler(|app, shortcut, event| {
                    key_pressed(app, shortcut, event.state() == ShortcutState::Pressed)
                })
                .build(),
        )
        .manage(runtime)
        .manage(KeysRegistered(Mutex::new(HeldKeys::default())))
        .manage(ShellQueued::default())
        .manage(PortalKeys(Mutex::new(false)))
        .manage(SessionWatched(Mutex::new(None)))
        .manage(ShortcutsPortal::default())
        .invoke_handler(tauri::generate_handler![command, snapshot, settings])
        .on_window_event(|window, event| {
            // With a tray, closing the window keeps PowerUp listening in
            // the background; Quit is in the tray. Either way the window
            // is gone from the screen, so the input level meter stops
            // (DESIGN v2.53) and the button editor's test mode turns off
            // (v2.55).
            if let WindowEvent::CloseRequested { api, .. } = event {
                window_shown(window.app_handle(), false);
                if window.app_handle().try_state::<Tray>().is_some() {
                    api.prevent_close();
                    let _ = window.hide();
                }
            }
        })
        .setup(|app| {
            let speaking = app
                .state::<Shared>()
                .lock()
                .map(|runtime| runtime.tray_state().1)
                .unwrap_or(true);
            if let Err(error) = build_tray(app, speaking) {
                eprintln!("PowerUp runs without a tray icon: {error}");
            }
            // Before launch, so a remote-mode launch's cmux check runs.
            let remote = start_remote_worker(app.handle());
            let summaries = start_summary_worker(app.handle());
            if let Ok(mut runtime) = app.state::<Shared>().lock() {
                runtime.set_remote_sink(remote);
                runtime.set_summary_sink(summaries);
            }
            watch_session(app.handle());
            let handle = app.handle().clone();
            std::thread::spawn(move || {
                let state = handle.state::<Shared>();
                // Linux: what this session allows, found off the lock (the
                // portals are a D-Bus round trip).
                #[cfg(target_os = "linux")]
                {
                    let path = linux_prefs_path();
                    let prefs = powerup_platform_linux::LinuxPrefs::load(&path);
                    let session = powerup_platform_linux::probe::detect(prefs.uinput_consented);
                    if let Ok(mut runtime) = state.lock() {
                        runtime.set_linux(path, session);
                    }
                }
                let launched = state
                    .lock()
                    .map(|mut runtime| runtime.launch())
                    .unwrap_or_default();
                emit(&handle, launched);
                sync_shell(&handle);
                loop {
                    std::thread::sleep(Duration::from_millis(15));
                    let (events, job, list_outputs) = match state.lock() {
                        Ok(mut runtime) => {
                            let (events, job) = pump_tick(&mut runtime, controller_problem);
                            (events, job, runtime.take_output_listing())
                        }
                        Err(_) => return,
                    };
                    emit(&handle, events);
                    if let Some(job) = job {
                        transcribe(handle.clone(), job);
                    }
                    if list_outputs {
                        list_speakers(handle.clone());
                    }
                }
            });
            Ok(())
        })
        .build(tauri::generate_context!());
    match app {
        Ok(app) => app.run(|handle, event| {
            if let RunEvent::Exit = event {
                if let Some(watched) = handle.try_state::<SessionWatched>() {
                    if let Some(watch) = watched.0.lock().ok().and_then(|mut slot| slot.take()) {
                        watch.stop();
                    }
                }
                // Wayland: the portal's session ends, every held shortcut
                // let go first.
                if let Some(portal) = handle.try_state::<ShortcutsPortal>() {
                    if let Some(worker) = portal.0.lock().ok().and_then(|mut b| b.worker.take()) {
                        worker.close();
                    }
                }
                if let Ok(mut runtime) = handle.state::<Shared>().lock() {
                    runtime.shutdown();
                }
            }
        }),
        Err(error) => eprintln!("PowerUp couldn't start its window: {error}"),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use powerup_core::config::AppConfig;
    use powerup_core::platform::mock::{
        MockAudioInput, MockControllers, MockInputMeter, MockProcesses, MockSynthesizer,
    };
    use powerup_core::platform::{ConnectedDevice, ControllerEvent};
    use powerup_core::profile::{KEYBOARD_CONTROL_IDS, MEDIA_KEYS_CONTROL_IDS};

    type Mocked =
        Runtime<MockProcesses, MockAudioInput, MockControllers, MockSynthesizer, MockInputMeter>;

    const PAD: &str = "dualsense/DualSense";

    /// A runtime on the core's mocks with one pad connected; the project
    /// folder is a fresh temp folder, and no store is made.
    fn mocked(name: &str) -> Mocked {
        let folder =
            std::env::temp_dir().join(format!("powerup-app-pump-{name}-{}", std::process::id()));
        std::fs::create_dir_all(&folder).unwrap_or_else(|e| panic!("{e}"));
        let config = AppConfig {
            project_dir: powerup_app::runtime::placed_folder(&folder.to_string_lossy()),
            ..AppConfig::default()
        };
        let platform = Platform {
            processes: MockProcesses::default(),
            audio: MockAudioInput {
                samples: vec![0.1; 16_000],
                ..Default::default()
            },
            controllers: MockControllers::default(),
            speech: MockSynthesizer::default(),
            meter: MockInputMeter::default(),
        };
        let mut runtime = Runtime::with_platform(platform, config, None);
        runtime.launch();
        let pad = ConnectedDevice {
            id: PAD.to_owned(),
            profile_id: String::from("dualsense"),
            display_name: powerup_app::devices::display_name_for_id(PAD),
            ..Default::default()
        };
        runtime.controllers.devices.push(pad.clone());
        runtime
            .controllers
            .events
            .push_back(ControllerEvent::Connected(pad));
        pump_tick(&mut runtime, |_| None);
        runtime
    }

    fn hold(runtime: &mut Mocked, pressed: bool) {
        runtime
            .controllers
            .events
            .push_back(ControllerEvent::Control {
                device: PAD.to_owned(),
                control: String::from("r2"),
                pressed,
            });
    }

    #[test]
    fn the_pump_takes_the_job_a_held_press_ends() {
        let mut runtime = mocked("release");
        hold(&mut runtime, true);
        let (_, job) = pump_tick(&mut runtime, |_| None);
        assert!(job.is_none(), "still recording");
        hold(&mut runtime, false);
        let (_, job) = pump_tick(&mut runtime, |_| None);
        assert_eq!(
            job.map(|job| job.samples.len()),
            Some(16_000),
            "the release is transcribed now, not at the next command"
        );
        assert!(runtime.take_job().is_none(), "taken once");
    }

    #[test]
    fn the_pump_takes_the_job_a_device_gone_mid_hold_ends() {
        let mut runtime = mocked("gone");
        hold(&mut runtime, true);
        pump_tick(&mut runtime, |_| None);
        runtime.controllers.devices.clear();
        runtime
            .controllers
            .events
            .push_back(ControllerEvent::Disconnected { id: PAD.to_owned() });
        let (_, job) = pump_tick(&mut runtime, |_| None);
        assert!(job.is_some(), "what was said is kept and transcribed");
    }

    #[test]
    fn the_pump_reports_the_controller_doctor() {
        let mut runtime = mocked("doctor");
        let (events, _) = pump_tick(&mut runtime, |_| Some(String::from("No access")));
        assert!(
            events
                .iter()
                .any(|event| matches!(event, UiEvent::SettingsChanged)),
            "Settings is told: {events:?}"
        );
    }

    #[test]
    fn the_shortcut_tables_are_the_profiles_controls_in_order() {
        let ids = |table: &[(Code, &'static str)]| -> Vec<&'static str> {
            table.iter().map(|(_, id)| *id).collect()
        };
        assert_eq!(ids(&KEYBOARD_KEYS), KEYBOARD_CONTROL_IDS);
        assert_eq!(ids(&MEDIA_KEYS), MEDIA_KEYS_CONTROL_IDS);
    }

    #[test]
    fn asks_for_a_shell_sync_fold_into_the_queued_one() {
        let queued = ShellQueued::default();
        assert!(queued.ask(), "the first ask queues a sync");
        assert!(
            !queued.ask(),
            "a sync is waiting: it reads the newest state"
        );
        queued.start();
        assert!(
            queued.ask(),
            "the sync started: a later change queues again"
        );
    }

    #[test]
    fn a_recorded_shortcut_is_its_chord_as_a_hot_key() {
        assert_eq!(
            shortcut_for("shortcuts/shortcut-1@ctrl+alt+shift+F9"),
            Some(Shortcut::new(
                Some(Modifiers::CONTROL | Modifiers::ALT | Modifiers::SHIFT),
                Code::F9
            ))
        );
        assert_eq!(
            shortcut_for("shortcuts/shortcut-2@ctrl+meta+Space"),
            Some(Shortcut::new(
                Some(Modifiers::CONTROL | Modifiers::SUPER),
                Code::Space
            )),
            "meta is Win or Super"
        );
        // Every key in the core's table has a plugin code by the same name.
        for os in [
            powerup_core::shortcuts::ShortcutOs::Windows,
            powerup_core::shortcuts::ShortcutOs::Linux,
        ] {
            for key in powerup_core::shortcuts::shortcut_key_codes(os) {
                assert!(
                    shortcut_for(&format!("shortcuts/s@ctrl+alt+{key}")).is_some(),
                    "{key}"
                );
            }
        }
        assert_eq!(shortcut_for("shortcuts/shortcut-1"), None, "no chord");
        assert!(
            !takes("shortcuts/shortcut-1@ctrl+alt+F9") || cfg!(not(target_os = "macos")),
            "the macOS dev build leaves shortcuts to the Mac app"
        );
    }

    #[test]
    fn a_refused_shortcut_is_taken_or_failed() {
        assert_eq!(
            refused_claim("HotKey already registered: HotKey { … }"),
            ShortcutClaim::Taken
        );
        assert_eq!(
            refused_claim("Unable to register hotkey: no keycode for keysym"),
            ShortcutClaim::Failed
        );
    }

    #[test]
    fn only_x11_checks_the_layout() {
        // Off X11 nothing is read (no X display is opened here).
        let ids = vec![String::from("shortcuts/shortcut-1@ctrl+alt+KeyP")];
        assert!(missing_layout_keys(&ids, false).is_empty());
        assert!(missing_layout_keys(&[String::from("keyboard/f13")], true).is_empty());
    }

    #[test]
    fn every_wanted_id_has_its_shortcut() {
        for id in KEYBOARD_CONTROL_IDS {
            assert!(
                shortcut_for(&format!("{KEY_HOLD_PREFIX}{id}")).is_some(),
                "{id}"
            );
        }
        for id in MEDIA_KEYS_CONTROL_IDS {
            assert!(
                shortcut_for(&format!("{MEDIA_KEY_HOLD_PREFIX}{id}")).is_some(),
                "{id}"
            );
        }
        assert_eq!(
            shortcut_for("keyboard/play-pause"),
            None,
            "each table's own ids"
        );
        assert_eq!(shortcut_for("media-keys/f13"), None);
        assert_eq!(shortcut_for("cross"), None, "a pad control is no shortcut");
        assert_eq!(
            shortcut_for("media-keys/play-pause"),
            Some(Shortcut::new(
                None,
                if cfg!(target_os = "linux") {
                    Code::MediaPlay
                } else {
                    Code::MediaPlayPause
                }
            ))
        );
    }
}
