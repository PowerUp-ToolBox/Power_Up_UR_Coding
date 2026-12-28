//! PowerUp for Windows and Linux (spec #103): the Tauri v2 window over
//! [`powerup_app::runtime::Runtime`]. Three commands (`command`,
//! `snapshot`, `settings`), one event (`ui-event`) and the folder dialog
//! are the whole surface the web view has.
//!
//! The same binary is Claude Code's hook relay (DESIGN v2.58):
//! `powerup hook-relay` posts the hook's event and exits before any
//! window, tray or store is made.
#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

use std::sync::{mpsc, Mutex};
use std::time::Duration;

use powerup_app::ipc::{Snapshot, UiCommand, UiEvent, UiSettings, VoiceMode};
use powerup_app::remote::{
    own_window_check, RemoteJob, RemoteWorker, StdCommandRunner, SystemTypists,
};
use powerup_app::runtime::{Platform, Runtime, TranscribeJob};
use powerup_app::store::{default_root, Store};
use powerup_app::voice::find_engine;
use powerup_core::platform::{ModelStore, ProcessHost, SpeechRecognizer};
use powerup_platform_linux::KeysPath;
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
use tauri_plugin_global_shortcut::{Code, GlobalShortcutExt, Shortcut, ShortcutState};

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

type Shared = Mutex<Runtime<StdProcesses, Audio, Controllers, Speech, Meter>>;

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

/// The tray's items whose text follows the state.
struct Tray {
    listen: MenuItem<Wry>,
    speak: CheckMenuItem<Wry>,
}

/// Whether the F13–F24 shortcuts are registered now.
struct KeysRegistered(Mutex<bool>);

/// Linux on Wayland: the Global Shortcuts portal is listened to (once a
/// run: the runtime ignores the keys while they are off).
struct PortalKeys(Mutex<bool>);

/// Where the Linux prefs live: beside the config.
#[cfg(target_os = "linux")]
fn linux_prefs_path() -> std::path::PathBuf {
    default_root().join("linux.json")
}

fn emit(app: &AppHandle, events: Vec<UiEvent>) {
    let follow = events.iter().any(|event| {
        matches!(
            event,
            UiEvent::Voice { .. } | UiEvent::SettingsChanged | UiEvent::Status { .. }
        )
    });
    for event in events {
        let _ = app.emit(UI_EVENT, event);
    }
    if follow {
        sync_shell(app);
    }
}

/// The tray's labels and the global shortcuts follow the runtime. Read
/// under the lock, applied after it: menu calls hop to the main thread,
/// which may be waiting for the lock.
fn sync_shell(app: &AppHandle) {
    let Ok((listening, speaking, keys, keys_path)) = app.state::<Shared>().lock().map(|runtime| {
        let (listening, speaking) = runtime.tray_state();
        (
            listening,
            speaking,
            runtime.config().keyboard_keys_enabled,
            runtime.keys_path(),
        )
    }) else {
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
    match keys_path {
        // X11, and the other systems: the global-shortcut plugin's grabs.
        None | Some(KeysPath::X11Grabs) => register_keys(app, keys),
        Some(KeysPath::Portal) if keys => listen_portal_keys(app),
        Some(_) => {}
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

/// Registers the keyboard profile's keys only while they are on (spec
/// #103: global shortcuts are off by default). A key another app holds is
/// skipped, and said once.
fn register_keys(app: &AppHandle, on: bool) {
    let Some(registered) = app.try_state::<KeysRegistered>() else {
        return;
    };
    let Ok(mut now) = registered.0.lock() else {
        return;
    };
    if *now == on {
        return;
    }
    *now = on;
    let shortcuts = app.global_shortcut();
    if !on {
        let _ = shortcuts.unregister_all();
        return;
    }
    let taken: Vec<&str> = KEYBOARD_KEYS
        .iter()
        .filter(|(code, _)| shortcuts.register(Shortcut::new(None, *code)).is_err())
        .map(|(_, id)| *id)
        .collect();
    if !taken.is_empty() {
        eprintln!(
            "PowerUp couldn't take these keys, another app holds them: {}",
            taken.join(", ")
        );
    }
}

/// A shortcut went down or up: the keyboard profile's key.
fn key_pressed(app: &AppHandle, shortcut: &Shortcut, pressed: bool) {
    let Some((_, control)) = KEYBOARD_KEYS
        .iter()
        .find(|(code, _)| *shortcut == Shortcut::new(None, *code))
    else {
        return;
    };
    key_control(app, control, pressed);
}

/// One key of the keyboard profile, from either source.
fn key_control(app: &AppHandle, control: &str, pressed: bool) {
    let (events, job) = match app.state::<Shared>().lock() {
        Ok(mut runtime) => (runtime.key_event(control, pressed), runtime.take_job()),
        Err(_) => return,
    };
    emit(app, events);
    if let Some(job) = job {
        transcribe(app.clone(), job);
    }
}

/// One command from the tray, as the window would send it.
fn tray_command(app: &AppHandle, command: UiCommand) {
    let (events, job, open_bluetooth, folder) = match app.state::<Shared>().lock() {
        Ok(mut runtime) => (
            runtime.command(command),
            runtime.take_job(),
            runtime.take_bluetooth(),
            runtime.take_profiles_folder(),
        ),
        Err(_) => return,
    };
    emit(app, events);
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
    let (events, job, model, open_bluetooth, folder) = {
        let mut runtime = state.lock().map_err(|_| String::from(INTERNAL_ERROR))?;
        let events = runtime.command(command);
        (
            events,
            runtime.take_job(),
            runtime.take_download(),
            runtime.take_bluetooth(),
            runtime.take_profiles_folder(),
        )
    };
    emit(&app, events);
    if let Some(job) = job {
        transcribe(app.clone(), job);
    }
    if open_bluetooth {
        bluetooth(&app);
    }
    if let Some(folder) = folder {
        profiles_folder(&app, &folder);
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
        .manage(KeysRegistered(Mutex::new(false)))
        .manage(PortalKeys(Mutex::new(false)))
        .invoke_handler(tauri::generate_handler![command, snapshot, settings])
        .on_window_event(|window, event| {
            // With a tray, closing the window keeps PowerUp listening in
            // the background; Quit is in the tray. Either way the window
            // is gone from the screen, so the input level meter stops
            // (DESIGN v2.53) and Buttons' test mode turns off (v2.55).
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
            if let Ok(mut runtime) = app.state::<Shared>().lock() {
                runtime.set_remote_sink(remote);
            }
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
                    let events = match state.lock() {
                        Ok(mut runtime) => {
                            let mut events = runtime.poll();
                            let problem = controller_problem(runtime.controller_host());
                            events.extend(runtime.set_controller_problem(problem));
                            events
                        }
                        Err(_) => return,
                    };
                    emit(&handle, events);
                }
            });
            Ok(())
        })
        .build(tauri::generate_context!());
    match app {
        Ok(app) => app.run(|handle, event| {
            if let RunEvent::Exit = event {
                if let Ok(mut runtime) = handle.state::<Shared>().lock() {
                    runtime.shutdown();
                }
            }
        }),
        Err(error) => eprintln!("PowerUp couldn't start its window: {error}"),
    }
}
