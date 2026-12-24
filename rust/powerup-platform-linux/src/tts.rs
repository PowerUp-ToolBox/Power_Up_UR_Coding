//! Text to speech on Linux (#181, DESIGN v2.47): speech-dispatcher through
//! `spd-say`, which works with no setup on most desktops. One process per
//! utterance, waiting until it is said (`-w`), so "speaking" is that
//! process running; stopping kills it and cancels what speech-dispatcher
//! still has queued (`-C`). The text goes as one argument after `--`, so
//! nothing in it reads as an option.
//!
//! The arguments, the rate and the voice list are pure and tested on every
//! OS; the programs are injectable, so the Linux CI runner speaks to a
//! scripted `spd-say` (a null output).
//!
//! The Output slot's speaker (#276, DESIGN v2.66 C). `spd-say` is only a
//! client: the speech-dispatcher daemon and its modules make the sound, so
//! neither `PULSE_SINK` on `spd-say` nor its `-o` (a synthesis module)
//! picks a speaker. With a speaker set, PowerUp runs its own private
//! daemon with `PULSE_SINK=<sink>`, on its own socket and pid file, and
//! points `spd-say` at it with `SPEECHD_ADDRESS`. With none set, nothing
//! changes: `spd-say` talks to the person's own daemon. The speakers are
//! `pactl list sinks`.

use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
#[cfg(unix)]
use std::sync::Arc;
use std::sync::Mutex;
#[cfg(unix)]
use std::time::{Duration, Instant};

use powerup_core::platform::{
    AudioDevice, PlatformError, PlatformResult, SpeechSynthesizer, Voice,
};

use crate::capture::{find, parse_sinks, run};

/// How long the private daemon waits with no client before it exits
/// (`-t`). PowerUp connects as soon as its socket is there and holds
/// that connection while it runs, never only at the first reply, so this
/// only ends a daemon a crashed PowerUp left behind.
pub const DAEMON_IDLE_SECONDS: u32 = 300;

/// The private daemon's arguments: in the foreground (`-s`, so it is
/// PowerUp's child), on its own unix socket and pid file, never the
/// person's own daemon's.
pub fn daemon_arguments(socket: &Path, pid_file: &Path) -> Vec<String> {
    vec![
        String::from("-s"),
        String::from("-c"),
        String::from("unix_socket"),
        String::from("-S"),
        socket.to_string_lossy().into_owned(),
        String::from("-P"),
        pid_file.to_string_lossy().into_owned(),
        String::from("-t"),
        DAEMON_IDLE_SECONDS.to_string(),
    ]
}

/// What the private daemon gets beside the inherited environment: the
/// speaker its pulse output plays on.
pub fn daemon_environment(sink: &str) -> Vec<(String, String)> {
    vec![(String::from("PULSE_SINK"), sink.to_owned())]
}

/// What `spd-say` gets beside the inherited environment: the private
/// daemon's address when routed, else nothing (the person's own daemon).
pub fn speak_environment(socket: Option<&Path>) -> Vec<(String, String)> {
    socket
        .map(|socket| {
            vec![(
                String::from("SPEECHD_ADDRESS"),
                format!("unix_socket:{}", socket.display()),
            )]
        })
        .unwrap_or_default()
}

/// speech-dispatcher's rate (-100…100) for the config's rate: 0.5 is the
/// voice's normal pace, 0 the slowest and 1 the fastest, as SAPI's -10…10
/// is on Windows.
pub fn spd_rate(rate: f64) -> i32 {
    if !rate.is_finite() {
        return 0;
    }
    ((rate.clamp(0.0, 1.0) - 0.5) * 200.0).round() as i32
}

/// The arguments that say `text` and wait until it is said.
pub fn speak_arguments(text: &str, voice: Option<&str>, rate: f64) -> Vec<String> {
    let mut arguments = vec![
        String::from("-w"),
        String::from("-r"),
        spd_rate(rate).to_string(),
    ];
    if let Some(voice) = voice.filter(|voice| !voice.trim().is_empty()) {
        arguments.extend([String::from("-y"), voice.to_owned()]);
    }
    arguments.extend([String::from("--"), text.to_owned()]);
    arguments
}

/// `spd-say -L`'s list: a header, then a name, a language and a variant
/// on each line. A name may hold spaces (espeak-ng's "English (America)"),
/// so the last two columns are the language and the variant.
pub fn parse_voices(listing: &str) -> Vec<Voice> {
    listing
        .lines()
        .filter_map(|line| {
            let columns: Vec<&str> = line.split_whitespace().collect();
            if columns.len() < 3 || columns[0] == "NAME" {
                return None;
            }
            let name = columns[..columns.len() - 2].join(" ");
            let language = columns[columns.len() - 2].to_owned();
            Some(Voice {
                id: name.clone(),
                name,
                language,
            })
        })
        .collect()
}

/// How long PowerUp waits for a new private daemon's socket before it
/// stops trying to hold a connection to it (a daemon that never makes
/// one has failed; the next reply starts it again).
#[cfg(unix)]
const HOLD_WAIT: Duration = Duration::from_secs(60);

/// The connection PowerUp holds to its private daemon, so `-t` never
/// ends it while PowerUp runs; and whether that daemon was stopped.
#[cfg(unix)]
#[derive(Default)]
struct Held {
    stream: Option<std::os::unix::net::UnixStream>,
    stopped: bool,
}

/// Connects to the daemon once its socket is there, without waiting for
/// a reply: a daemon with no client exits after `-t` seconds, and the
/// first reply may come much later. Gives up when the daemon is stopped
/// or after `HOLD_WAIT`.
#[cfg(unix)]
fn hold_when_ready(socket: &Path, held: &Mutex<Held>) {
    let deadline = Instant::now() + HOLD_WAIT;
    loop {
        if socket.exists() {
            if let Ok(stream) = std::os::unix::net::UnixStream::connect(socket) {
                if let Ok(mut held) = held.lock() {
                    if !held.stopped && held.stream.is_none() {
                        held.stream = Some(stream);
                    }
                }
                return;
            }
        }
        let stopped = held.lock().map_or(true, |held| held.stopped);
        if stopped || Instant::now() >= deadline {
            return;
        }
        std::thread::sleep(Duration::from_millis(50));
    }
}

/// The private daemon PowerUp runs for a picked speaker.
struct Daemon {
    child: Child,
    socket: PathBuf,
    pid_file: PathBuf,
    /// The connection PowerUp holds while it runs, made by a thread of its
    /// own as soon as the socket is there (`hold_when_ready`).
    #[cfg(unix)]
    held: Arc<Mutex<Held>>,
}

impl Daemon {
    /// Starts holding a connection to it as soon as its socket is there.
    #[cfg(unix)]
    fn hold(&self) {
        let socket = self.socket.clone();
        let held = Arc::clone(&self.held);
        let _ = std::thread::Builder::new()
            .name(String::from("powerup-speechd-hold"))
            .spawn(move || hold_when_ready(&socket, &held));
    }

    /// Whether the daemon is running and its socket is there (it then
    /// takes connections); holds a connection if the thread hasn't yet.
    fn ready(&mut self) -> bool {
        if !matches!(self.child.try_wait(), Ok(None)) || !self.socket.exists() {
            return false;
        }
        #[cfg(unix)]
        if let Ok(mut held) = self.held.lock() {
            if held.stream.is_none() {
                held.stream = std::os::unix::net::UnixStream::connect(&self.socket).ok();
            }
        }
        true
    }

    fn exited(&mut self) -> bool {
        !matches!(self.child.try_wait(), Ok(None))
    }

    fn stop(mut self) {
        #[cfg(unix)]
        if let Ok(mut held) = self.held.lock() {
            held.stopped = true;
            drop(held.stream.take());
        }
        let _ = self.child.kill();
        let _ = self.child.wait();
        let _ = std::fs::remove_file(&self.socket);
        let _ = std::fs::remove_file(&self.pid_file);
    }
}

/// Where PowerUp's private daemon keeps its socket and pid file:
/// `$XDG_RUNTIME_DIR/powerup`, else a folder in the temp dir.
pub fn default_runtime_dir() -> PathBuf {
    match std::env::var_os("XDG_RUNTIME_DIR").filter(|dir| !dir.is_empty()) {
        Some(dir) => PathBuf::from(dir).join("powerup"),
        None => std::env::temp_dir().join("powerup-speechd"),
    }
}

/// The speech-dispatcher voice.
pub struct SpeechDispatcher {
    program: PathBuf,
    /// The `speech-dispatcher` daemon program for a picked speaker; `None`:
    /// replies always use the default speaker.
    daemon_program: Option<PathBuf>,
    pactl: Option<PathBuf>,
    /// Where the private daemon's socket and pid file go.
    runtime_dir: PathBuf,
    /// The speaker set (a Pulse sink name); `None`: the default.
    output: Option<String>,
    daemon: Option<Daemon>,
    /// What is being said, and the private socket it went to, if any.
    speaking: Mutex<Option<(Child, Option<PathBuf>)>>,
}

impl Default for SpeechDispatcher {
    fn default() -> Self {
        SpeechDispatcher::with_programs(
            PathBuf::from("spd-say"),
            find("speech-dispatcher"),
            find("pactl"),
            default_runtime_dir(),
        )
    }
}

impl SpeechDispatcher {
    /// Only this `spd-say`: no speaker list and no routing.
    pub fn with_program(program: PathBuf) -> Self {
        SpeechDispatcher::with_programs(program, None, None, std::env::temp_dir())
    }

    /// With these programs, the private daemon's files in `runtime_dir`.
    pub fn with_programs(
        spd_say: PathBuf,
        speech_dispatcher: Option<PathBuf>,
        pactl: Option<PathBuf>,
        runtime_dir: PathBuf,
    ) -> Self {
        SpeechDispatcher {
            program: spd_say,
            daemon_program: speech_dispatcher,
            pactl,
            runtime_dir,
            output: None,
            daemon: None,
            speaking: Mutex::new(None),
        }
    }

    fn cancel_queue(&self, socket: Option<&Path>) {
        let _ = Command::new(&self.program)
            .arg("-C")
            .envs(speak_environment(socket))
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .status();
    }

    /// Starts the private daemon on `sink`. Its files are named for this
    /// process, so a daemon a crashed PowerUp left behind is never in the
    /// way. A daemon that can't start leaves `None`: the default speaker.
    fn start_daemon(&mut self, sink: &str) {
        let Some(program) = &self.daemon_program else {
            return;
        };
        if std::fs::create_dir_all(&self.runtime_dir).is_err() {
            return;
        }
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            let _ =
                std::fs::set_permissions(&self.runtime_dir, std::fs::Permissions::from_mode(0o700));
        }
        let name = format!("speechd-{}", std::process::id());
        let socket = self.runtime_dir.join(format!("{name}.sock"));
        let pid_file = self.runtime_dir.join(format!("{name}.pid"));
        let _ = std::fs::remove_file(&socket);
        let _ = std::fs::remove_file(&pid_file);
        let child = Command::new(program)
            .args(daemon_arguments(&socket, &pid_file))
            .envs(daemon_environment(sink))
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .spawn();
        self.daemon = child.ok().map(|child| Daemon {
            child,
            socket,
            pid_file,
            #[cfg(unix)]
            held: Arc::default(),
        });
        #[cfg(unix)]
        if let Some(daemon) = &self.daemon {
            daemon.hold();
        }
    }

    fn stop_daemon(&mut self) {
        if let Some(daemon) = self.daemon.take() {
            daemon.stop();
        }
    }

    /// The private socket the next utterance goes to: `None` with no
    /// speaker set, or while the daemon isn't ready. Never waits: the
    /// runtime's lock is held. A daemon that isn't running (it couldn't
    /// start, or it exited) is started again for the next utterance.
    fn route(&mut self) -> Option<PathBuf> {
        let sink = self.output.clone()?;
        if self.daemon.as_mut().is_none_or(Daemon::exited) {
            self.stop_daemon();
            self.start_daemon(&sink);
            return None;
        }
        let daemon = self.daemon.as_mut()?;
        daemon.ready().then(|| daemon.socket.clone())
    }
}

impl SpeechSynthesizer for SpeechDispatcher {
    fn voices(&self) -> Vec<Voice> {
        Command::new(&self.program)
            .arg("-L")
            .stdin(Stdio::null())
            .stderr(Stdio::null())
            .output()
            .map(|output| parse_voices(&String::from_utf8_lossy(&output.stdout)))
            .unwrap_or_default()
    }

    /// Stops what is being said, then says `text`; returns at once.
    fn speak(&mut self, text: &str, voice: Option<&str>, rate: f64) -> PlatformResult<()> {
        self.stop();
        if text.trim().is_empty() {
            return Ok(());
        }
        let socket = self.route();
        let child = Command::new(&self.program)
            .args(speak_arguments(text, voice, rate))
            .envs(speak_environment(socket.as_deref()))
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .spawn()
            .map_err(|error| {
                PlatformError::Failed(format!(
                    "Couldn't start speech-dispatcher's spd-say ({error}). On Ubuntu it is in the speech-dispatcher package."
                ))
            })?;
        if let Ok(mut speaking) = self.speaking.lock() {
            *speaking = Some((child, socket));
        }
        Ok(())
    }

    fn stop(&mut self) {
        let speaking = self
            .speaking
            .lock()
            .ok()
            .and_then(|mut speaking| speaking.take());
        if let Some((mut child, socket)) = speaking {
            let running = matches!(child.try_wait(), Ok(None));
            let _ = child.kill();
            let _ = child.wait();
            if running {
                self.cancel_queue(socket.as_deref());
            }
        }
    }

    fn is_speaking(&self) -> bool {
        let Ok(mut speaking) = self.speaking.lock() else {
            return false;
        };
        match speaking.as_mut().map(|(child, _)| child.try_wait()) {
            Some(Ok(None)) => true,
            Some(_) => {
                *speaking = None;
                false
            }
            None => false,
        }
    }

    /// `pactl list sinks`, the default marked. With no pactl the list is
    /// empty (the default only), which is not an error.
    fn outputs(&self) -> PlatformResult<Vec<AudioDevice>> {
        let Some(pactl) = &self.pactl else {
            return Ok(Vec::new());
        };
        let default = run(pactl, &["get-default-sink"]).unwrap_or_default();
        let listing = run(pactl, &["list", "sinks"]).ok_or_else(|| {
            PlatformError::Failed(String::from("pactl couldn't list the speakers"))
        })?;
        Ok(parse_sinks(&listing, &default))
    }

    /// A speaker starts (or, for another one, restarts) the private daemon
    /// at once, so it is ready by the time a reply comes; `None` stops it.
    fn set_output(&mut self, uid: Option<&str>) {
        let uid = uid
            .map(str::trim)
            .filter(|uid| !uid.is_empty())
            .map(str::to_owned);
        if uid == self.output {
            return;
        }
        self.output = uid;
        self.stop_daemon();
        if let Some(sink) = self.output.clone() {
            self.start_daemon(&sink);
        }
    }
}

impl Drop for SpeechDispatcher {
    fn drop(&mut self) {
        self.stop();
        self.stop_daemon();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_rate_maps_onto_speech_dispatchers_scale() {
        assert_eq!(spd_rate(0.5), 0);
        assert_eq!(spd_rate(0.0), -100);
        assert_eq!(spd_rate(1.0), 100);
        assert_eq!(spd_rate(0.6), 20);
        assert_eq!(spd_rate(7.0), 100);
        assert_eq!(spd_rate(f64::NAN), 0);
        assert_eq!(spd_rate(f64::INFINITY), 0, "as sapi_rate");
    }

    #[test]
    fn the_text_is_one_argument_after_the_options() {
        assert_eq!(
            speak_arguments("-r 100 --help", Some("English (America)"), 0.5),
            [
                "-w",
                "-r",
                "0",
                "-y",
                "English (America)",
                "--",
                "-r 100 --help"
            ]
        );
        assert_eq!(
            speak_arguments("hi", Some(" "), 0.5),
            ["-w", "-r", "0", "--", "hi"]
        );
    }

    #[test]
    fn only_the_private_daemon_hears_the_speaker() {
        let socket = Path::new("/run/user/1000/powerup/speechd-7.sock");
        let pid = Path::new("/run/user/1000/powerup/speechd-7.pid");
        assert_eq!(
            daemon_arguments(socket, pid),
            [
                "-s",
                "-c",
                "unix_socket",
                "-S",
                "/run/user/1000/powerup/speechd-7.sock",
                "-P",
                "/run/user/1000/powerup/speechd-7.pid",
                "-t",
                "300"
            ]
        );
        assert_eq!(
            daemon_environment("bluez_output.AA_BB.1"),
            [(
                String::from("PULSE_SINK"),
                String::from("bluez_output.AA_BB.1")
            )]
        );
        assert_eq!(
            speak_environment(Some(socket)),
            [(
                String::from("SPEECHD_ADDRESS"),
                String::from("unix_socket:/run/user/1000/powerup/speechd-7.sock")
            )]
        );
        assert!(
            speak_environment(None).is_empty(),
            "not routed: the person's own daemon"
        );
    }

    #[test]
    fn voices_keep_names_with_spaces() {
        let listing = "     NAME                    LANGUAGE   VARIANT\n     English (America)       en-US      none\n     German                  de         none\n";
        assert_eq!(
            parse_voices(listing),
            [
                Voice {
                    id: String::from("English (America)"),
                    name: String::from("English (America)"),
                    language: String::from("en-US")
                },
                Voice {
                    id: String::from("German"),
                    name: String::from("German"),
                    language: String::from("de")
                },
            ]
        );
    }
}
