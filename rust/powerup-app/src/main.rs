//! PowerUp for Windows and Linux (spec #103): the Tauri v2 window over
//! [`powerup_app::runtime::Runtime`]. Two commands (`command`, `snapshot`)
//! and one event (`ui-event`) are the whole surface the web view has.
#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

use std::sync::Mutex;
use std::time::Duration;

use powerup_app::ipc::{Snapshot, UiCommand, UiEvent};
use powerup_app::runtime::{Runtime, TranscribeJob};
use powerup_app::store::{default_root, Store};
use powerup_app::voice::find_engine;
use powerup_core::platform::{ProcessHost, SpeechRecognizer};
use powerup_platform_windows::{
    CurlModelStore, StdProcesses, WhisperRecognizer, WindowsAudioInput,
};
use tauri::{AppHandle, Emitter, Manager, RunEvent, State};

type Shared = Mutex<Runtime<StdProcesses, WindowsAudioInput>>;

/// The event every change goes out as.
const UI_EVENT: &str = "ui-event";

fn emit(app: &AppHandle, events: Vec<UiEvent>) {
    for event in events {
        let _ = app.emit(UI_EVENT, event);
    }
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

#[tauri::command]
fn command(app: AppHandle, state: State<'_, Shared>, command: UiCommand) -> Result<(), String> {
    let (events, job) = {
        let mut runtime = state
            .lock()
            .map_err(|_| String::from("PowerUp hit an internal error; restart it."))?;
        let events = runtime.command(command);
        (events, runtime.take_job())
    };
    emit(&app, events);
    if let Some(job) = job {
        transcribe(app, job);
    }
    Ok(())
}

#[tauri::command]
fn snapshot(state: State<'_, Shared>) -> Result<Snapshot, String> {
    state
        .lock()
        .map(|runtime| runtime.snapshot())
        .map_err(|_| String::from("PowerUp hit an internal error; restart it."))
}

fn main() {
    let store = Store {
        root: default_root(),
    };
    let config = store.load_config();
    let runtime: Shared = Mutex::new(Runtime::with_audio(
        StdProcesses::new(),
        WindowsAudioInput::default(),
        config,
        Some(store),
    ));
    let app = tauri::Builder::default()
        .manage(runtime)
        .invoke_handler(tauri::generate_handler![command, snapshot])
        .setup(|app| {
            let handle = app.handle().clone();
            std::thread::spawn(move || {
                let state = handle.state::<Shared>();
                let launched = state
                    .lock()
                    .map(|mut runtime| runtime.launch())
                    .unwrap_or_default();
                emit(&handle, launched);
                loop {
                    std::thread::sleep(Duration::from_millis(15));
                    let events = match state.lock() {
                        Ok(mut runtime) => runtime.poll(),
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
