//! Dictation through the app's IPC (#172, DESIGN v2.38), against the
//! core's mocks: the mic toggle in both modes, where the words go, and an
//! empty capture that does nothing but the error haptic.

use std::collections::BTreeMap;
use std::path::PathBuf;

use powerup_app::ipc::{UiCommand, UiEvent, VoiceMode};
use powerup_app::runtime::Runtime;
use powerup_core::config::AppConfig;
use powerup_core::platform::mock::{Call, MockAudioInput, MockProcesses};
use serde_json::{json, Value};

type Tested = Runtime<MockProcesses, MockAudioInput>;

fn runtime(project: bool, audio: MockAudioInput) -> Tested {
    let folder =
        std::env::temp_dir().join(format!("powerup-app-voice-project-{}", std::process::id()));
    std::fs::create_dir_all(&folder).unwrap_or_else(|e| panic!("{e}"));
    let config = AppConfig {
        project_dir: project.then(|| folder.to_string_lossy().into_owned()),
        audio_input_uid: Some(String::from("wavein:1")),
        locale_id: String::from("zh-CN"),
        ..AppConfig::default()
    };
    let host = MockProcesses {
        programs: BTreeMap::from([(String::from("claude"), PathBuf::from("/fake/claude"))]),
        ..Default::default()
    };
    let mut runtime = Runtime::with_audio(host, audio, config, None);
    runtime.launch();
    runtime
}

fn toggle(runtime: &mut Tested, mode: &str) -> Vec<Value> {
    let command: UiCommand = serde_json::from_value(json!({"type": "toggleVoice", "mode": mode}))
        .unwrap_or_else(|e| panic!("{e}"));
    wire(&runtime.command(command))
}

fn wire(events: &[UiEvent]) -> Vec<Value> {
    events
        .iter()
        .map(|event| serde_json::to_value(event).unwrap_or_else(|e| panic!("{e}")))
        .collect()
}

fn of_type<'a>(events: &'a [Value], kind: &str) -> Vec<&'a Value> {
    events
        .iter()
        .filter(|event| event["type"] == kind)
        .collect()
}

fn writes(runtime: &Tested) -> usize {
    runtime
        .host
        .calls
        .iter()
        .filter(|call| matches!(call, Call::Write { .. }))
        .count()
}

#[test]
fn a_draft_capture_lands_in_the_prompt_box_and_sends_nothing() {
    let audio = MockAudioInput {
        samples: vec![0.1; 16_000],
        ..Default::default()
    };
    let mut runtime = runtime(true, audio);

    let started = toggle(&mut runtime, "draft");
    assert_eq!(
        runtime.audio.calls,
        [Call::CaptureStart {
            device: Some(String::from("wavein:1")),
            sample_rate: 16_000
        }]
    );
    assert_eq!(
        of_type(&started, "voice")[0]["voice"],
        json!({"mode": "draft", "transcribing": false})
    );
    assert_eq!(
        of_type(&started, "status").last().unwrap()["status"]["status"],
        "listening"
    );

    // A second press of either mode stops the running capture.
    let stopped = toggle(&mut runtime, "send");
    assert_eq!(runtime.audio.calls.last(), Some(&Call::CaptureStop));
    assert_eq!(
        of_type(&stopped, "voice")[0]["voice"],
        json!({"mode": null, "transcribing": true})
    );
    let job = runtime.take_job().unwrap();
    assert_eq!(
        (
            job.mode,
            job.samples.len(),
            job.sample_rate,
            job.locale.as_str()
        ),
        (VoiceMode::Draft, 16_000, 16_000, "zh-CN")
    );
    assert!(runtime.take_job().is_none(), "taken once");

    let before = writes(&runtime);
    let done = wire(&runtime.transcribed(
        VoiceMode::Draft,
        Ok(String::from(" 把 parseConfig 改成 async ")),
    ));
    assert_eq!(
        of_type(&done, "dictated")[0]["text"],
        "把 parseConfig 改成 async"
    );
    assert!(
        of_type(&done, "entry").is_empty(),
        "nothing in the transcript"
    );
    assert_eq!(writes(&runtime), before, "nothing sent");
    assert_eq!(of_type(&done, "voice")[0]["voice"]["transcribing"], false);
}

#[test]
fn a_send_capture_is_sent_as_the_prompt() {
    let mut runtime = runtime(true, MockAudioInput::default());
    toggle(&mut runtime, "send");
    toggle(&mut runtime, "send");
    let job = runtime.take_job().unwrap();
    let before = writes(&runtime);
    let done = wire(&runtime.transcribed(job.mode, Ok(String::from("run the tests"))));
    let user = of_type(&done, "entry");
    assert_eq!(user[0]["entry"]["kind"], "user");
    assert_eq!(user[0]["entry"]["text"], "run the tests");
    assert_eq!(writes(&runtime), before + 1);
}

#[test]
fn nothing_heard_does_nothing_but_the_error_haptic() {
    let mut runtime = runtime(true, MockAudioInput::default());
    toggle(&mut runtime, "send");
    toggle(&mut runtime, "send");
    let before = writes(&runtime);
    let done = wire(&runtime.transcribed(VoiceMode::Send, Ok(String::from("  "))));
    assert!(
        of_type(&done, "entry").is_empty() && of_type(&done, "dictated").is_empty(),
        "{done:?}"
    );
    assert_eq!(writes(&runtime), before);
}

#[test]
fn the_mic_needs_a_project_folder_and_waits_for_the_transcript() {
    let mut without = runtime(false, MockAudioInput::default());
    assert!(toggle(&mut without, "draft").is_empty());
    assert!(
        without.audio.calls.is_empty(),
        "no folder: the mic never starts"
    );

    let mut runtime = runtime(true, MockAudioInput::default());
    toggle(&mut runtime, "draft");
    toggle(&mut runtime, "draft");
    let starts = runtime.audio.calls.len();
    toggle(&mut runtime, "draft");
    assert_eq!(
        runtime.audio.calls.len(),
        starts,
        "no new capture while transcribing"
    );
}

#[test]
fn a_microphone_that_will_not_start_says_so() {
    let audio = MockAudioInput {
        fail_start: Some(String::from("the device is in use")),
        ..Default::default()
    };
    let mut runtime = runtime(true, audio);
    let events = toggle(&mut runtime, "draft");
    let error = &of_type(&events, "entry")[0]["entry"];
    assert_eq!(error["kind"], "error");
    assert!(error["text"]
        .as_str()
        .unwrap()
        .contains("the device is in use"));
    assert_eq!(
        serde_json::to_value(runtime.snapshot()).unwrap()["voice"]["mode"],
        Value::Null
    );
}

#[test]
fn a_recognizer_error_is_an_error_bubble() {
    let mut runtime = runtime(true, MockAudioInput::default());
    toggle(&mut runtime, "draft");
    toggle(&mut runtime, "draft");
    let done = wire(&runtime.transcribed(
        VoiceMode::Draft,
        Err(String::from("Dictation needs a speech model.")),
    ));
    assert_eq!(of_type(&done, "entry")[0]["entry"]["kind"], "error");
}
