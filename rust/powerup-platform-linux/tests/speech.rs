//! The Linux speech adapters' processes for real (#181): a scripted
//! recorder and a scripted `spd-say`, so the Linux CI runner covers the
//! software paths with no sound card (TTS to a null output). The Output
//! slot's speaker (#276) runs against a scripted `pactl` and a scripted
//! `speech-dispatcher`, its files in a temp folder: never the real runtime
//! dir, never the person's own daemon. Unix only: the scripts are `sh`.
#![cfg(unix)]

use std::os::unix::fs::PermissionsExt;
use std::path::{Path, PathBuf};
use std::sync::{Mutex, MutexGuard};
use std::time::{Duration, Instant};

use powerup_core::platform::{AudioInput, InputMeter, SpeechSynthesizer};
use powerup_platform_linux::capture::Recorder;
use powerup_platform_linux::{LinuxAudioInput, LinuxInputMeter, SpeechDispatcher};

/// One test at a time. Each test writes a script and then runs it. On Linux,
/// another test's fork can briefly hold that script open for writing, so the
/// exec fails with ETXTBSY ("Text file busy"). Taking turns avoids the race.
static TURN: Mutex<()> = Mutex::new(());

fn turn() -> MutexGuard<'static, ()> {
    TURN.lock().unwrap_or_else(|poisoned| poisoned.into_inner())
}

fn folder(name: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!("powerup-speech-{name}-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap_or_else(|e| panic!("{e}"));
    dir
}

fn script(dir: &Path, name: &str, body: &str) -> PathBuf {
    let path = dir.join(name);
    std::fs::write(&path, format!("#!/bin/sh\n{body}\n")).unwrap_or_else(|e| panic!("{e}"));
    std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o755))
        .unwrap_or_else(|e| panic!("{e}"));
    path
}

#[test]
fn a_capture_is_the_recorders_samples_until_stop() {
    let _turn = turn();
    let dir = folder("capture");
    let args = dir.join("args");
    // Two samples (0x4000 = 0.5, 0xC000 = -0.5), then a recorder that runs
    // until it is stopped.
    let recorder = script(
        &dir,
        "parecord",
        &format!(
            "echo \"$@\" > '{}'\nprintf '\\000\\100\\000\\300'\nexec sleep 30",
            args.display()
        ),
    );
    let mut input = LinuxAudioInput::with_programs(vec![(Recorder::Parecord, recorder)], None);
    input
        .start(Some("alsa_input.usb-mic"), 16000)
        .unwrap_or_else(|e| panic!("{e}"));
    let deadline = Instant::now() + Duration::from_secs(5);
    while !args.exists() && Instant::now() < deadline {
        std::thread::sleep(Duration::from_millis(20));
    }
    std::thread::sleep(Duration::from_millis(150));
    let started = Instant::now();
    assert_eq!(input.stop(), [0.5, -0.5]);
    assert!(
        started.elapsed() < Duration::from_secs(5),
        "stop kills the recorder"
    );
    let recorded = std::fs::read_to_string(&args).unwrap_or_default();
    assert_eq!(
        recorded.trim(),
        "--raw --format=s16le --rate=16000 --channels=1 --device=alsa_input.usb-mic"
    );
    assert!(input.stop().is_empty(), "nothing running: nothing");
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn a_meter_reports_the_recorders_level_and_keeps_nothing() {
    let _turn = turn();
    let dir = folder("meter");
    let args = dir.join("args");
    // Four samples of 0x4000 (0.5), then a recorder that runs until it is
    // stopped.
    let recorder = script(
        &dir,
        "parecord",
        &format!(
            "echo \"$@\" > '{}'\nprintf '\\000\\100\\000\\100\\000\\100\\000\\100'\nexec sleep 30",
            args.display()
        ),
    );
    let mut meter = LinuxInputMeter::with_programs(vec![(Recorder::Parecord, recorder)]);
    meter
        .start(Some("alsa_input.usb-mic"))
        .unwrap_or_else(|e| panic!("{e}"));
    let deadline = Instant::now() + Duration::from_secs(5);
    let mut level = 0.0;
    while level == 0.0 && Instant::now() < deadline {
        std::thread::sleep(Duration::from_millis(20));
        level = meter.level().unwrap_or_else(|e| panic!("{e}"));
    }
    assert!(
        (level - 0.5).abs() < 1e-4,
        "the loudest RMS so far: {level}"
    );
    assert_eq!(
        meter.level(),
        Ok(0.0),
        "a read resets the peak; nothing more was heard"
    );
    let recorded = std::fs::read_to_string(&args).unwrap_or_default();
    assert_eq!(
        recorded.trim(),
        "--raw --format=s16le --rate=16000 --channels=1 --device=alsa_input.usb-mic"
    );
    let started = Instant::now();
    meter.stop();
    assert!(
        started.elapsed() < Duration::from_secs(5),
        "stop kills the recorder"
    );
    assert!(meter.level().is_err(), "stopped: no level");

    // A recorder that exits: the microphone stopped.
    let quitter = script(&dir, "parecord-quits", "printf '\\000\\100'");
    let mut meter = LinuxInputMeter::with_programs(vec![(Recorder::Parecord, quitter)]);
    meter.start(None).unwrap_or_else(|e| panic!("{e}"));
    let deadline = Instant::now() + Duration::from_secs(5);
    let mut ended = false;
    while !ended && Instant::now() < deadline {
        std::thread::sleep(Duration::from_millis(20));
        ended = meter.level().is_err();
    }
    assert!(ended, "a recorder that exits is an error, not silence");
    meter.stop();
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn speaking_runs_spd_say_until_it_is_said_and_stop_cancels_the_queue() {
    let _turn = turn();
    let dir = folder("tts");
    let log = dir.join("log");
    let spd = script(
        &dir,
        "spd-say",
        &format!(
            "echo \"$*\" >> '{log}'\ncase \"$1\" in\n  -L) printf '  NAME  LANGUAGE  VARIANT\\n  English (America)  en-US  none\\n' ;;\n  -C) ;;\n  *) exec sleep 30 ;;\nesac",
            log = log.display()
        ),
    );
    let mut voice = SpeechDispatcher::with_program(spd);
    assert_eq!(
        voice.voices().first().map(|v| v.language.clone()),
        Some(String::from("en-US"))
    );
    voice
        .speak("Tests pass.", Some("English (America)"), 0.5)
        .unwrap_or_else(|e| panic!("{e}"));
    assert!(voice.is_speaking());
    let deadline = Instant::now() + Duration::from_secs(5);
    while !std::fs::read_to_string(&log)
        .unwrap_or_default()
        .contains("Tests pass.")
        && Instant::now() < deadline
    {
        std::thread::sleep(Duration::from_millis(20));
    }
    voice.stop();
    assert!(!voice.is_speaking());
    let lines = std::fs::read_to_string(&log).unwrap_or_default();
    assert!(
        lines.contains("-w -r 0 -y English (America) -- Tests pass."),
        "{lines}"
    );
    assert!(
        lines.lines().last().is_some_and(|line| line.trim() == "-C"),
        "the queue is cancelled: {lines}"
    );
    voice
        .speak("  ", None, 0.5)
        .unwrap_or_else(|e| panic!("{e}"));
    assert!(!voice.is_speaking(), "blank text says nothing");
    let _ = std::fs::remove_dir_all(&dir);
}

fn wait_until(what: &str, mut done: impl FnMut() -> bool) {
    let deadline = Instant::now() + Duration::from_secs(5);
    while !done() {
        assert!(Instant::now() < deadline, "timed out waiting for {what}");
        std::thread::sleep(Duration::from_millis(20));
    }
}

fn lines(path: &Path) -> Vec<String> {
    std::fs::read_to_string(path)
        .unwrap_or_default()
        .lines()
        .map(str::to_owned)
        .collect()
}

/// The speakers come from pactl; a pick starts one private daemon on that
/// sink, and `spd-say` (its speech and its `-C` cancel) goes to it.
#[test]
fn a_picked_speaker_gets_its_own_speech_dispatcher() {
    let _turn = turn();
    let dir = folder("speaker");
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap_or_else(|e| panic!("{e}"));
    let said = dir.join("said");
    let started = dir.join("started");
    let pids = dir.join("pids");
    let run_dir = dir.join("run");
    // `gone` stands for the headset unplugged: the short list leaves it
    // out, as the sound server does at once (the runtime's list may be
    // older).
    let gone = dir.join("gone");
    let pactl = script(
        &dir,
        "pactl",
        &format!(
            "case \"$1 $2\" in\n  get-default-sink*) echo bluez_output.AA ;;\n  'list short') printf '1\\talsa_output.pci\\tPipeWire\\ts16le 2ch 48000Hz\\tIDLE\\n'; [ -e '{gone}' ] || printf '2\\tbluez_output.AA\\tPipeWire\\ts16le 2ch 48000Hz\\tRUNNING\\n' ;;\n  'list sinks') printf 'Sink #1\\n\\tName: alsa_output.pci\\n\\tDescription: Built-in Audio\\nSink #2\\n\\tName: bluez_output.AA\\n\\tDescription: Headphones\\n' ;;\n  *) exit 1 ;;\nesac",
            gone = gone.display()
        ),
    );
    // Records its arguments and speaker, then makes its socket a moment
    // later (as a starting daemon does) and runs until it is stopped.
    let daemon = script(
        &dir,
        "speech-dispatcher",
        &format!(
            "echo \"$* PULSE_SINK=$PULSE_SINK\" >> '{started}'\necho $$ >> '{pids}'\nsock=''\nwhile [ $# -gt 0 ]; do [ \"$1\" = -S ] && sock=\"$2\"; shift; done\nsleep 0.3\ntouch \"$sock\"\nexec sleep 30",
            started = started.display(),
            pids = pids.display()
        ),
    );
    let spd = script(
        &dir,
        "spd-say",
        &format!(
            "echo \"$* SPEECHD_ADDRESS=${{SPEECHD_ADDRESS:-none}}\" >> '{said}'\ncase \"$1\" in\n  -C) ;;\n  *) exec sleep 30 ;;\nesac",
            said = said.display()
        ),
    );
    let socket = run_dir.join(format!("speechd-{}.sock", std::process::id()));
    let routed = format!("SPEECHD_ADDRESS=unix_socket:{}", socket.display());
    let mut voice =
        SpeechDispatcher::with_programs(spd.clone(), Some(daemon), Some(pactl), run_dir.clone());

    let outputs = voice.outputs().unwrap_or_else(|e| panic!("{e}"));
    assert_eq!(
        outputs
            .iter()
            .map(|d| (d.uid.as_str(), d.name.as_str(), d.is_default))
            .collect::<Vec<_>>(),
        [
            ("alsa_output.pci", "Built-in Audio", false),
            ("bluez_output.AA", "Headphones", true)
        ]
    );

    // Nothing picked: the person's own daemon, as before.
    voice
        .speak("one", None, 0.5)
        .unwrap_or_else(|e| panic!("{e}"));
    voice.set_output(None);
    wait_until("the first utterance", || lines(&said).len() == 1);
    assert_eq!(lines(&said)[0], "-w -r 0 -- one SPEECHD_ADDRESS=none");
    assert!(!started.exists(), "no daemon of its own");

    // A pick starts one daemon on that sink. Until its socket is there,
    // a reply goes to the default speaker rather than waiting.
    voice.set_output(Some("bluez_output.AA"));
    voice
        .speak("early", None, 0.5)
        .unwrap_or_else(|e| panic!("{e}"));
    wait_until("the early utterance", || {
        lines(&said).iter().any(|line| line.contains(" early "))
    });
    assert!(
        lines(&said).contains(&String::from("-w -r 0 -- early SPEECHD_ADDRESS=none")),
        "{:?}",
        lines(&said)
    );
    voice.stop();
    wait_until("the daemon's socket", || socket.exists());
    assert_eq!(
        lines(&started),
        [format!(
            "-s -c unix_socket -S {} -P {} -t 300 PULSE_SINK=bluez_output.AA",
            socket.display(),
            run_dir
                .join(format!("speechd-{}.pid", std::process::id()))
                .display()
        )]
    );
    let before = lines(&said).len();
    voice
        .speak("two", None, 0.5)
        .unwrap_or_else(|e| panic!("{e}"));
    wait_until("the routed utterance", || lines(&said).len() == before + 1);
    voice.stop();
    let said_now = lines(&said);
    assert_eq!(said_now[before], format!("-w -r 0 -- two {routed}"));
    assert_eq!(
        said_now.last().map(String::as_str),
        Some(format!("-C {routed}").as_str()),
        "the cancel goes to the same daemon"
    );

    // The headset is unplugged, and the runtime's list (and so the pick)
    // hasn't caught up yet: the reply goes to the default speaker, not to
    // a daemon whose sink is gone. Plugged back, it is routed again.
    std::fs::write(&gone, "").unwrap_or_else(|e| panic!("{e}"));
    let before = lines(&said).len();
    voice
        .speak("unplugged", None, 0.5)
        .unwrap_or_else(|e| panic!("{e}"));
    wait_until("the unplugged utterance", || {
        lines(&said).len() == before + 1
    });
    voice.stop();
    assert_eq!(
        lines(&said)[before],
        "-w -r 0 -- unplugged SPEECHD_ADDRESS=none"
    );
    std::fs::remove_file(&gone).unwrap_or_else(|e| panic!("{e}"));
    let before = lines(&said).len();
    voice
        .speak("back", None, 0.5)
        .unwrap_or_else(|e| panic!("{e}"));
    wait_until("the replugged utterance", || {
        lines(&said).len() == before + 1
    });
    voice.stop();
    assert_eq!(lines(&said)[before], format!("-w -r 0 -- back {routed}"));
    assert_eq!(lines(&started).len(), 1, "the same daemon throughout");

    // The same pick again keeps it; another one restarts it.
    voice.set_output(Some("bluez_output.AA"));
    assert_eq!(lines(&started).len(), 1);
    voice.set_output(Some("alsa_output.pci"));
    wait_until("the second daemon", || lines(&started).len() == 2);
    assert!(lines(&started)[1].ends_with("PULSE_SINK=alsa_output.pci"));
    let first_pid = lines(&pids).first().cloned().unwrap_or_default();
    assert!(!alive(&first_pid), "the first daemon was stopped");

    // System Default stops it.
    wait_until("the second socket", || socket.exists());
    voice.set_output(None);
    assert!(!socket.exists(), "its socket is cleaned up");
    let second_pid = lines(&pids).get(1).cloned().unwrap_or_default();
    assert!(!alive(&second_pid));
    let before = lines(&said).len();
    voice
        .speak("three", None, 0.5)
        .unwrap_or_else(|e| panic!("{e}"));
    wait_until("the third utterance", || lines(&said).len() == before + 1);
    assert_eq!(
        lines(&said)[before],
        "-w -r 0 -- three SPEECHD_ADDRESS=none"
    );

    // Dropping the voice stops its daemon.
    voice.set_output(Some("bluez_output.AA"));
    wait_until("the third daemon", || lines(&pids).len() == 3);
    let third_pid = lines(&pids).get(2).cloned().unwrap_or_default();
    assert!(alive(&third_pid));
    drop(voice);
    assert!(!alive(&third_pid), "drop stops the daemon");
    assert!(!socket.exists());

    // No speech-dispatcher to start: a pick still speaks, on the default.
    let mut fallback = SpeechDispatcher::with_programs(
        spd,
        Some(dir.join("no-such-speech-dispatcher")),
        None,
        run_dir,
    );
    assert_eq!(fallback.outputs(), Ok(Vec::new()), "no pactl: no list");
    fallback.set_output(Some("bluez_output.AA"));
    let before = lines(&said).len();
    fallback
        .speak("four", None, 0.5)
        .unwrap_or_else(|e| panic!("{e}"));
    wait_until("the fallback utterance", || {
        lines(&said).len() == before + 1
    });
    assert_eq!(lines(&said)[before], "-w -r 0 -- four SPEECHD_ADDRESS=none");
    fallback.stop();
    let _ = std::fs::remove_dir_all(&dir);
}

/// The private daemon's folder must be this user's alone. A link in its
/// place (someone else could point it anywhere) or a folder others can
/// open that PowerUp can't make private is refused: no daemon starts, and
/// a reply goes to the person's own daemon.
#[test]
fn a_runtime_dir_that_isnt_private_starts_no_daemon() {
    let _turn = turn();
    let dir = folder("unsafe-dir");
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap_or_else(|e| panic!("{e}"));
    let said = dir.join("said");
    let started = dir.join("started");
    let daemon = script(
        &dir,
        "speech-dispatcher",
        &format!(
            "echo started >> '{started}'\nexec sleep 30",
            started = started.display()
        ),
    );
    let spd = script(
        &dir,
        "spd-say",
        &format!(
            "echo \"$* SPEECHD_ADDRESS=${{SPEECHD_ADDRESS:-none}}\" >> '{said}'",
            said = said.display()
        ),
    );
    let elsewhere = dir.join("elsewhere");
    std::fs::create_dir_all(&elsewhere).unwrap_or_else(|e| panic!("{e}"));
    let link = dir.join("run");
    std::os::unix::fs::symlink(&elsewhere, &link).unwrap_or_else(|e| panic!("{e}"));

    let mut voice = SpeechDispatcher::with_programs(spd, Some(daemon), None, link.clone());
    voice.set_output(Some("bluez_output.AA"));
    voice
        .speak("linked", None, 0.5)
        .unwrap_or_else(|e| panic!("{e}"));
    wait_until("the linked utterance", || lines(&said).len() == 1);
    assert_eq!(lines(&said)[0], "-w -r 0 -- linked SPEECHD_ADDRESS=none");
    assert!(!started.exists(), "no daemon in a linked folder");
    assert!(
        std::fs::read_dir(&elsewhere).is_ok_and(|mut entries| entries.next().is_none()),
        "nothing is made where the link points"
    );
    drop(voice);

    // A folder of its own that was wider than 0700 is made private first.
    let wide = dir.join("wide");
    std::fs::create_dir_all(&wide).unwrap_or_else(|e| panic!("{e}"));
    std::fs::set_permissions(&wide, std::fs::Permissions::from_mode(0o755))
        .unwrap_or_else(|e| panic!("{e}"));
    let spd = dir.join("spd-say");
    let daemon = dir.join("speech-dispatcher");
    let mut voice = SpeechDispatcher::with_programs(spd, Some(daemon), None, wide.clone());
    voice.set_output(Some("bluez_output.AA"));
    wait_until("the daemon in its own folder", || started.exists());
    let mode = std::fs::metadata(&wide)
        .map(|found| found.permissions().mode() & 0o777)
        .unwrap_or_default();
    assert_eq!(mode, 0o700);
    drop(voice);
    let _ = std::fs::remove_dir_all(&dir);
}

/// A real daemon with no client exits after `-t` seconds, and the first
/// reply may come much later than that. So PowerUp connects as soon as the
/// socket is there, not at the first reply. Here the scripted daemon gives
/// up after about a second and a half with no client; the test owns the
/// socket (a script can't make one) and tells the daemon when PowerUp has
/// connected.
#[test]
fn a_picked_speakers_daemon_is_held_before_the_first_reply() {
    let _turn = turn();
    let dir = folder("held");
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap_or_else(|e| panic!("{e}"));
    let pids = dir.join("pids");
    let connected = dir.join("connected");
    let idle = dir.join("idle");
    let daemon = script(
        &dir,
        "speech-dispatcher",
        &format!(
            "echo $$ >> '{pids}'\ni=0\nwhile [ ! -e '{connected}' ]; do\n  i=$((i+1))\n  if [ $i -gt 15 ]; then echo idle > '{idle}'; exit 0; fi\n  sleep 0.1\ndone\nexec sleep 30",
            pids = pids.display(),
            connected = connected.display(),
            idle = idle.display()
        ),
    );
    let spd = script(&dir, "spd-say", "exit 0");
    let socket = dir.join(format!("speechd-{}.sock", std::process::id()));
    let listener = {
        let (pids, socket, connected) = (pids.clone(), socket.clone(), connected.clone());
        std::thread::spawn(move || {
            wait_until("the daemon to start", || pids.exists());
            let listener =
                std::os::unix::net::UnixListener::bind(&socket).unwrap_or_else(|e| panic!("{e}"));
            listener
                .set_nonblocking(true)
                .unwrap_or_else(|e| panic!("{e}"));
            let deadline = Instant::now() + Duration::from_secs(5);
            while Instant::now() < deadline {
                if let Ok((stream, _)) = listener.accept() {
                    std::fs::write(&connected, "").unwrap_or_else(|e| panic!("{e}"));
                    return Some(stream);
                }
                std::thread::sleep(Duration::from_millis(20));
            }
            None
        })
    };
    let mut voice = SpeechDispatcher::with_programs(spd, Some(daemon), None, dir.clone());
    voice.set_output(Some("bluez_output.AA"));
    let held = listener.join().unwrap_or_else(|_| panic!("the listener"));
    assert!(
        held.is_some(),
        "PowerUp connects to its daemon with no reply yet"
    );
    std::thread::sleep(Duration::from_secs(2));
    let pid = lines(&pids).first().cloned().unwrap_or_default();
    assert!(!idle.exists(), "the daemon never idled out");
    assert!(alive(&pid), "the daemon still runs");
    drop(voice);
    assert!(!alive(&pid), "drop stops the daemon");
    let _ = std::fs::remove_dir_all(&dir);
}

/// Whether the process with this pid is still running.
fn alive(pid: &str) -> bool {
    !pid.is_empty()
        && std::process::Command::new("kill")
            .args(["-0", pid])
            .stderr(std::process::Stdio::null())
            .status()
            .is_ok_and(|status| status.success())
}
