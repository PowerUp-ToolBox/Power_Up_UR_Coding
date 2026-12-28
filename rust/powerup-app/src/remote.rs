//! Remote Control in the Windows and Linux app (#257, DESIGN v2.56): where
//! remote mode's text and keys go, and the work of getting them there.
//!
//! The session decides what to type (its `InjectText`, `InjectKey` and
//! `RefreshRemoteStatus` effects); the runtime turns each into a
//! [`RemoteJob`] with a snapshot of the target, and one serial worker
//! thread runs them through a [`RemoteWorker`], off the runtime's lock.
//! This is the macOS `RemoteControlService` for this app, with the same two
//! routes:
//!
//! - **cmux**: the cmux CLI, with the core's text safety rules
//!   (`powerup_core::text_safety`, DESIGN v2.14): line breaks flattened,
//!   escape-safe segments, the workspace list parsed and failures turned
//!   into one friendly line. The `--` separator, the pauses, the deadlines
//!   and the socket password are this module's, as they are Swift's.
//! - **keystrokes**: the injectors the platform crates already have
//!   (`WindowsInjector`; on Linux `X11Injector`, `PortalInjector` or
//!   `UinputInjector`, as the capability probe's `TypingPath` says), driven
//!   by the core's `drive::type_text` and `drive::key_plan`.
//!
//! The route and the target choice stay out of the core (DESIGN v2.14 C):
//! this is a private copy of Swift's rules, pinned by the tests below
//! (HK-204, HK-208, HK-209).

use std::io::Read;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::mpsc;
use std::time::{Duration, Instant};

use powerup_core::config::AppConfig;
use powerup_core::platform::drive::{key_plan, type_text};
use powerup_core::platform::resolve::is_batch_file;
use powerup_core::platform::{InjectedKey, InjectionTarget, Injector};
use powerup_core::session::RemoteKey;
use powerup_core::text_safety::{
    escape_safe_segments, failure_message, flatten_line_breaks, parse_workspaces, CmuxWorkspace,
    CommandResult,
};
use powerup_platform_linux::{Capabilities, TypingPath};

use crate::ipc::{UiRemoteCmux, UiRemoteTarget, UiWorkspace};

/// The pause between two `cmux send` segments.
pub const SEGMENT_PAUSE: Duration = Duration::from_millis(30);
/// The pause before the Enter that submits, so the target TUI has taken
/// the text in first.
pub const SUBMIT_PAUSE: Duration = Duration::from_millis(120);
/// The deadline of `cmux ping` and `cmux list-workspaces`.
pub const LIST_TIMEOUT: Duration = Duration::from_secs(6);
/// The deadline of `cmux send` and `cmux send-key`.
pub const SEND_TIMEOUT: Duration = Duration::from_secs(10);
/// How long the output of a killed command is waited for.
const DRAIN_GRACE: Duration = Duration::from_secs(2);

/// What the person is told when the cmux CLI isn't there (macOS's words).
pub const CMUX_MISSING: &str =
    "Couldn't find the cmux CLI — install cmux, or pick a different remote target in Settings → Where Input Goes.";

/// How remote text and keys are delivered (macOS `RemoteControlService.Route`).
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Route {
    Cmux,
    /// Typed keystrokes into the named window, or the one in front
    /// (`None`).
    Injection(Option<String>),
}

/// "frontmost" types into the window in front, "app" into the named one
/// (trimmed; blank means the one in front), and every other kind goes to
/// cmux, which needs no permission (HK-208, HK-209).
pub fn route(target_kind: &str, app: Option<&str>) -> Route {
    match target_kind {
        "frontmost" => Route::Injection(None),
        "app" => Route::Injection(trimmed_or_none(app)),
        _ => Route::Cmux,
    }
}

/// A configured value trimmed of white space and line breaks; `None` when
/// nothing is left (HK-209).
pub fn trimmed_or_none(value: Option<&str>) -> Option<String> {
    value
        .map(str::trim)
        .filter(|value| !value.is_empty())
        .map(str::to_owned)
}

/// `--workspace` before `--surface`, each only when it is set and not
/// empty (HK-204).
pub fn target_arguments(workspace: Option<&str>, surface: Option<&str>) -> Vec<String> {
    let mut arguments = Vec::new();
    if let Some(workspace) = workspace.filter(|value| !value.is_empty()) {
        arguments.extend([String::from("--workspace"), workspace.to_owned()]);
    }
    if let Some(surface) = surface.filter(|value| !value.is_empty()) {
        arguments.extend([String::from("--surface"), surface.to_owned()]);
    }
    arguments
}

/// The workspace Automatic types into (HK-204): the one cmux has selected,
/// else the first listed; `None` when cmux lists none.
pub fn auto_target_workspace(workspaces: &[CmuxWorkspace]) -> Option<&CmuxWorkspace> {
    workspaces
        .iter()
        .find(|workspace| workspace.selected)
        .or_else(|| workspaces.first())
}

/// Where a job goes, read from the config when it was queued: a change in
/// Settings afterwards never redirects a job already waiting.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RemoteTarget {
    pub route: Route,
    /// The pinned workspace and surface, trimmed; `None` is Automatic.
    pub workspace: Option<String>,
    pub surface: Option<String>,
    /// `CMUX_SOCKET_PASSWORD`, when the config has one.
    pub password: Option<String>,
    /// Linux: how this session types (the probe's answer); `None`
    /// elsewhere, or before the probe has run.
    pub typing: Option<TypingPath>,
}

impl RemoteTarget {
    pub fn from_config(config: &AppConfig, typing: Option<TypingPath>) -> RemoteTarget {
        RemoteTarget {
            route: route(
                &config.remote_target_kind,
                config.remote_app_bundle_id.as_deref(),
            ),
            workspace: trimmed_or_none(config.remote_cmux_workspace.as_deref()),
            surface: trimmed_or_none(config.remote_cmux_surface.as_deref()),
            password: config
                .remote_cmux_password
                .clone()
                .filter(|password| !password.is_empty()),
            typing,
        }
    }
}

/// One piece of remote work, in the order the session asked for it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum RemoteJob {
    /// Type `text`, then press Enter when `submit`.
    Text {
        text: String,
        submit: bool,
        target: RemoteTarget,
    },
    Key {
        key: RemoteKey,
        target: RemoteTarget,
    },
    /// Look for cmux and its workspaces again.
    Refresh { target: RemoteTarget },
}

/// How a job ended, for [`crate::runtime::Runtime::remote_done`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum RemoteOutcome {
    /// A text or key job: `Err` is what to tell the person.
    /// `restore_token` is a new Remote Desktop portal token to keep
    /// (Linux), saved under the runtime's lock.
    Done {
        result: Result<(), String>,
        restore_token: Option<String>,
    },
    /// A status check.
    Status(UiRemoteCmux),
}

/// Runs one command to its end or its deadline (the macOS `runProcess`).
pub trait CommandRunner {
    fn run(
        &mut self,
        program: &Path,
        arguments: &[String],
        environment: &[(String, String)],
        timeout: Duration,
    ) -> CommandResult;
    /// Waits between two commands (a test records it instead).
    fn pause(&mut self, pause: Duration) {
        std::thread::sleep(pause);
    }
}

/// The real runner: stdin is null, stdout and stderr are drained on their
/// own threads so a chatty child never fills a pipe, and past the deadline
/// the child is killed. It gets no Job Object (DESIGN v2.69 C): cmux is
/// never a batch file here (`cmux_binary`), and a job would end, after a
/// normal exit, what the CLI means to leave running.
#[derive(Debug, Default)]
pub struct StdCommandRunner;

/// Reads `pipe` to its end on a thread of its own; the bytes arrive once,
/// on the receiver (also the summary runner's, DESIGN v2.65).
pub(crate) fn drain(pipe: Option<impl Read + Send + 'static>) -> mpsc::Receiver<Vec<u8>> {
    let (sender, receiver) = mpsc::channel();
    if let Some(mut pipe) = pipe {
        std::thread::spawn(move || {
            let mut bytes = Vec::new();
            let _ = pipe.read_to_end(&mut bytes);
            let _ = sender.send(bytes);
        });
    }
    receiver
}

impl CommandRunner for StdCommandRunner {
    fn run(
        &mut self,
        program: &Path,
        arguments: &[String],
        environment: &[(String, String)],
        timeout: Duration,
    ) -> CommandResult {
        let mut command = Command::new(program);
        command
            .args(arguments)
            .envs(environment.iter().map(|(name, value)| (name, value)))
            .stdin(Stdio::null())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped());
        #[cfg(windows)]
        {
            use std::os::windows::process::CommandExt;
            const CREATE_NO_WINDOW: u32 = 0x0800_0000;
            command.creation_flags(CREATE_NO_WINDOW);
        }
        let mut child = match command.spawn() {
            Ok(child) => child,
            Err(error) => {
                return CommandResult {
                    status: -1,
                    standard_output: String::new(),
                    standard_error: error.to_string(),
                    timed_out: false,
                    spawn_failed: true,
                }
            }
        };
        let stdout = drain(child.stdout.take());
        let stderr = drain(child.stderr.take());
        let deadline = Instant::now() + timeout;
        let mut timed_out = false;
        let status = loop {
            match child.try_wait() {
                Ok(Some(status)) => break status.code().map_or(-1, i64::from),
                Ok(None) if Instant::now() >= deadline => {
                    timed_out = true;
                    let _ = child.kill();
                    let _ = child.wait();
                    break -1;
                }
                Ok(None) => std::thread::sleep(Duration::from_millis(5)),
                Err(_) => {
                    let _ = child.kill();
                    let _ = child.wait();
                    break -1;
                }
            }
        };
        // A grandchild may still hold a pipe open: its output is waited for
        // a little, then given up on.
        let grace = Instant::now() + DRAIN_GRACE;
        let read = |receiver: mpsc::Receiver<Vec<u8>>| {
            let left = grace.saturating_duration_since(Instant::now());
            let bytes = receiver.recv_timeout(left).unwrap_or_default();
            String::from_utf8_lossy(&bytes).into_owned()
        };
        CommandResult {
            status,
            standard_output: read(stdout),
            standard_error: read(stderr),
            timed_out,
            spawn_failed: false,
        }
    }
}

/// The injector for a job's typing path, kept between jobs (a portal
/// session lives across them), and the portal's restore token.
pub trait Typists {
    fn injector(&mut self, typing: Option<TypingPath>) -> Result<&mut dyn Injector, String>;
    /// The Remote Desktop portal's restore token as it is now.
    fn restore_token(&self) -> Option<String>;
}

/// This system's injectors, built on first use: `WindowsInjector` on
/// Windows; on Linux the one the probe's typing path names. Elsewhere (a
/// macOS dev build) nothing types.
pub struct SystemTypists {
    windows: Option<powerup_platform_windows::WindowsInjector>,
    x11: Option<powerup_platform_linux::X11Injector>,
    portal: Option<powerup_platform_linux::PortalInjector>,
    uinput: Option<powerup_platform_linux::UinputInjector>,
    /// The token the portal starts with (from linux.json).
    saved_token: Option<String>,
}

impl SystemTypists {
    pub fn new(saved_token: Option<String>) -> SystemTypists {
        SystemTypists {
            windows: None,
            x11: None,
            portal: None,
            uinput: None,
            saved_token,
        }
    }
}

/// Why nothing types on a Linux session the probe says can't.
const TYPING_UNSUPPORTED: &str =
    "This desktop doesn't let apps type into other windows. Pick cmux in Settings → Where Input Goes.";

impl Typists for SystemTypists {
    fn injector(&mut self, typing: Option<TypingPath>) -> Result<&mut dyn Injector, String> {
        if cfg!(windows) {
            return Ok(self
                .windows
                .get_or_insert_with(powerup_platform_windows::WindowsInjector::default));
        }
        // A virtual keyboard whose consent was taken back goes away.
        if typing != Some(TypingPath::Uinput) {
            self.uinput = None;
        }
        match typing {
            Some(TypingPath::Xtest) => Ok(self
                .x11
                .get_or_insert_with(powerup_platform_linux::X11Injector::new)),
            Some(TypingPath::Portal) => {
                let token = self.saved_token.clone();
                Ok(self
                    .portal
                    .get_or_insert_with(|| powerup_platform_linux::PortalInjector::new(token)))
            }
            Some(TypingPath::Uinput) => Ok(self
                .uinput
                .get_or_insert_with(powerup_platform_linux::UinputInjector::new)),
            Some(TypingPath::Unsupported) => Err(String::from(TYPING_UNSUPPORTED)),
            None if cfg!(target_os = "linux") => Err(String::from(
                "PowerUp is still checking what this desktop allows. Try again in a moment.",
            )),
            None => Err(String::from(
                "This build types into other apps only on Windows and Linux. Pick cmux in Settings → Where Input Goes.",
            )),
        }
    }

    fn restore_token(&self) -> Option<String> {
        self.portal
            .as_ref()
            .and_then(powerup_platform_linux::PortalInjector::restore_token)
            .or_else(|| self.saved_token.clone())
    }
}

/// Finds the cmux CLI each time it is needed, so installing it later works
/// without a restart.
pub type CmuxLocator = Box<dyn Fn() -> Option<PathBuf> + Send>;

/// Whether one of PowerUp's own windows has the keyboard focus right now.
pub type OwnWindowCheck = Box<dyn Fn() -> bool + Send>;

/// Picks the answer the worker's own-window check gives (DESIGN v2.56 B).
/// On Windows the OS's: the window in front belongs to this process. That
/// covers native dialogs (a folder picker), which aren't web view windows,
/// and doesn't hang on the window's focus flag, which tao clears once
/// WebView2's child window takes the keyboard focus. Elsewhere the web view
/// windows' own focus, which on Linux is GTK's `is_active`, a property of
/// the toplevel window.
pub fn own_window_check<F, W>(foreground_is_own: F, webview_focused: W) -> OwnWindowCheck
where
    F: Fn() -> bool + Send + 'static,
    W: Fn() -> bool + Send + 'static,
{
    if cfg!(windows) {
        Box::new(foreground_is_own)
    } else {
        Box::new(webview_focused)
    }
}

/// What the person is told when "Whatever is in front" would type into
/// PowerUp itself: its prompt box would take the text, and an Enter would
/// send it back to remote mode, again and again.
pub const OWN_WINDOW_IN_FRONT: &str =
    "PowerUp's own window is in front — click into your terminal first, then press again.";

/// The remote worker: one job at a time, so two presses never interleave
/// half-typed text (macOS's serial `workQueue`).
pub struct RemoteWorker<R: CommandRunner, T: Typists> {
    pub runner: R,
    pub typists: T,
    locate_cmux: CmuxLocator,
    own_window_in_front: OwnWindowCheck,
    /// The restore token last reported (or loaded).
    token_seen: Option<String>,
}

impl<R: CommandRunner, T: Typists> RemoteWorker<R, T> {
    pub fn new(runner: R, typists: T, locate_cmux: CmuxLocator) -> Self {
        let token_seen = typists.restore_token();
        RemoteWorker {
            runner,
            typists,
            locate_cmux,
            own_window_in_front: Box::new(|| false),
            token_seen,
        }
    }

    /// How the worker tells that PowerUp's own window is in front, so
    /// "Whatever is in front" never types into it (the default: never).
    pub fn with_own_window_check(mut self, check: OwnWindowCheck) -> Self {
        self.own_window_in_front = check;
        self
    }

    /// "Whatever is in front" refuses to type into PowerUp itself. A named
    /// window is the platform injector's to pick, and it leaves PowerUp's
    /// own windows out.
    fn refuse_own_window(&self, app: Option<&str>) -> Result<(), String> {
        if app.is_none() && (self.own_window_in_front)() {
            return Err(String::from(OWN_WINDOW_IN_FRONT));
        }
        Ok(())
    }

    pub fn run(&mut self, job: RemoteJob) -> RemoteOutcome {
        let result = match job {
            RemoteJob::Refresh { target } => {
                return RemoteOutcome::Status(self.cmux_status(&target))
            }
            RemoteJob::Text {
                text,
                submit,
                target,
            } => match &target.route {
                Route::Cmux => self.cmux_send_text(&text, submit, &target),
                Route::Injection(app) => self.inject_text(&text, submit, app.as_deref(), &target),
            },
            RemoteJob::Key { key, target } => match &target.route {
                Route::Cmux => self.cmux_send_key(key, &target),
                Route::Injection(app) => self.inject_key(key, app.as_deref(), &target),
            },
        };
        let now = self.typists.restore_token();
        let restore_token = if now.is_some() && now != self.token_seen {
            self.token_seen.clone_from(&now);
            now
        } else {
            None
        };
        RemoteOutcome::Done {
            result,
            restore_token,
        }
    }

    // MARK: Keystrokes

    fn inject_text(
        &mut self,
        text: &str,
        submit: bool,
        app: Option<&str>,
        target: &RemoteTarget,
    ) -> Result<(), String> {
        self.refuse_own_window(app)?;
        let injector = self.typists.injector(target.typing)?;
        type_text(injector, text, submit, &injection_target(app)).map_err(|error| error.to_string())
    }

    fn inject_key(
        &mut self,
        key: RemoteKey,
        app: Option<&str>,
        target: &RemoteTarget,
    ) -> Result<(), String> {
        self.refuse_own_window(app)?;
        let injector = self.typists.injector(target.typing)?;
        let (key, with_shift) = injected_key(key);
        let steps = key_plan(key, with_shift, injector.shift_held());
        injector
            .perform(&steps, &injection_target(app))
            .map_err(|error| error.to_string())
    }

    // MARK: cmux

    /// The cmux CLI, refused when it is a batch file: `cmd.exe` would read
    /// `&`, `|` and `%` in dictated text as its own.
    fn cmux_binary(&self) -> Result<PathBuf, String> {
        let binary = (self.locate_cmux)().ok_or_else(|| String::from(CMUX_MISSING))?;
        if is_batch_file(&binary) {
            return Err(format!(
                "PowerUp found cmux as a batch file ({}), and Windows would reinterpret your words in it. Install cmux as a program (cmux.exe), or pick a different remote target in Settings → Where Input Goes.",
                binary.display()
            ));
        }
        Ok(binary)
    }

    fn run_cmux(
        &mut self,
        binary: &Path,
        arguments: &[String],
        target: &RemoteTarget,
        timeout: Duration,
    ) -> CommandResult {
        // CMUX_QUIET hides the legacy-alias notice that would get into the
        // workspace list; the password opens a socket in Password mode.
        let mut environment = vec![(String::from("CMUX_QUIET"), String::from("1"))];
        if let Some(password) = &target.password {
            environment.push((String::from("CMUX_SOCKET_PASSWORD"), password.clone()));
        }
        self.runner.run(binary, arguments, &environment, timeout)
    }

    /// The `--workspace`/`--surface` arguments, Automatic resolved to the
    /// workspace cmux has selected.
    fn resolve_target(
        &mut self,
        binary: &Path,
        target: &RemoteTarget,
    ) -> Result<Vec<String>, String> {
        let reference = match &target.workspace {
            Some(workspace) => workspace.clone(),
            None => {
                let list = self.run_cmux(binary, &args(&["list-workspaces"]), target, LIST_TIMEOUT);
                if list.status != 0 || list.spawn_failed {
                    return Err(failure_message("Listing cmux workspaces", &list));
                }
                let workspaces = parse_workspaces(&list.standard_output);
                let Some(chosen) = auto_target_workspace(&workspaces) else {
                    return Err(String::from(
                        "cmux has no open workspaces — open one, or pick a workspace in Settings → Where Input Goes.",
                    ));
                };
                chosen.reference.clone()
            }
        };
        Ok(target_arguments(
            Some(&reference),
            target.surface.as_deref(),
        ))
    }

    fn cmux_send_text(
        &mut self,
        text: &str,
        submit: bool,
        target: &RemoteTarget,
    ) -> Result<(), String> {
        let binary = self.cmux_binary()?;
        let segments = escape_safe_segments(&flatten_line_breaks(text));
        let place = self.resolve_target(&binary, target)?;
        // The `--` keeps text that starts with a dash from reading as a flag.
        for (index, segment) in segments.iter().enumerate() {
            if index > 0 {
                self.runner.pause(SEGMENT_PAUSE);
            }
            let mut arguments = args(&["send"]);
            arguments.extend(place.iter().cloned());
            arguments.extend([String::from("--"), segment.clone()]);
            let send = self.run_cmux(&binary, &arguments, target, SEND_TIMEOUT);
            if send.status != 0 || send.spawn_failed {
                return Err(failure_message("Sending text to cmux", &send));
            }
        }
        if !submit {
            return Ok(());
        }
        self.runner.pause(SUBMIT_PAUSE);
        let mut arguments = args(&["send-key"]);
        arguments.extend(place);
        arguments.extend(args(&["--", cmux_key_name(RemoteKey::Enter)]));
        let enter = self.run_cmux(&binary, &arguments, target, SEND_TIMEOUT);
        if enter.status != 0 || enter.spawn_failed {
            return Err(failure_message("Pressing Enter in cmux", &enter));
        }
        Ok(())
    }

    fn cmux_send_key(&mut self, key: RemoteKey, target: &RemoteTarget) -> Result<(), String> {
        let binary = self.cmux_binary()?;
        let place = self.resolve_target(&binary, target)?;
        let mut arguments = args(&["send-key"]);
        arguments.extend(place);
        arguments.extend(args(&["--", cmux_key_name(key)]));
        let result = self.run_cmux(&binary, &arguments, target, SEND_TIMEOUT);
        if result.status != 0 || result.spawn_failed {
            let action = format!("Sending {} to cmux", key_display_name(key));
            return Err(failure_message(&action, &result));
        }
        Ok(())
    }

    /// `cmux ping`, then the workspace list (macOS `refreshStatus`).
    fn cmux_status(&mut self, target: &RemoteTarget) -> UiRemoteCmux {
        let unavailable = |detail: String| UiRemoteCmux {
            checked: true,
            available: false,
            workspaces: Vec::new(),
            detail: Some(detail),
        };
        let binary = match self.cmux_binary() {
            Ok(binary) => binary,
            Err(detail) => return unavailable(detail),
        };
        let ping = self.run_cmux(&binary, &args(&["ping"]), target, LIST_TIMEOUT);
        let available = ping.status == 0 && ping.standard_output.to_uppercase().contains("PONG");
        if !available {
            return unavailable(failure_message("Reaching cmux", &ping));
        }
        let list = self.run_cmux(&binary, &args(&["list-workspaces"]), target, LIST_TIMEOUT);
        let workspaces = if list.status == 0 && !list.spawn_failed {
            parse_workspaces(&list.standard_output)
                .into_iter()
                .map(|row| UiWorkspace {
                    reference: row.reference,
                    title: row.title,
                    selected: row.selected,
                })
                .collect()
        } else {
            Vec::new()
        };
        UiRemoteCmux {
            checked: true,
            available: true,
            workspaces,
            detail: None,
        }
    }
}

fn args(words: &[&str]) -> Vec<String> {
    words.iter().map(|word| (*word).to_owned()).collect()
}

fn injection_target(app: Option<&str>) -> InjectionTarget {
    match app {
        Some(name) => InjectionTarget::App(name.to_owned()),
        None => InjectionTarget::Foreground,
    }
}

/// The injector's key and whether Shift goes with it.
fn injected_key(key: RemoteKey) -> (InjectedKey, bool) {
    match key {
        RemoteKey::Enter => (InjectedKey::Enter, false),
        RemoteKey::Escape => (InjectedKey::Escape, false),
        RemoteKey::ShiftTab => (InjectedKey::Tab, true),
    }
}

/// The key as `cmux send-key` names it.
pub fn cmux_key_name(key: RemoteKey) -> &'static str {
    match key {
        RemoteKey::Enter => "enter",
        RemoteKey::Escape => "escape",
        RemoteKey::ShiftTab => "shift+tab",
    }
}

fn key_display_name(key: RemoteKey) -> &'static str {
    match key {
        RemoteKey::Enter => "Enter",
        RemoteKey::Escape => "Escape",
        RemoteKey::ShiftTab => "Shift-Tab",
    }
}

// MARK: Target kinds

/// Why a Wayland session has no app target.
const WAYLAND_NO_APP: &str = "Wayland lets no app bring another's window forward. Use Whatever is in front (click into the terminal first), or cmux.";

fn target(kind: &'static str, available: bool, note: impl Into<String>) -> UiRemoteTarget {
    UiRemoteTarget {
        kind,
        available,
        note: note.into(),
    }
}

/// Which target kinds work here, in Settings' order (cmux, app,
/// frontmost), each with a word on it. `os` is `std::env::consts::OS`;
/// `linux` is the probe's answer, once it has run.
pub fn remote_targets(
    os: &str,
    linux: Option<&Capabilities>,
    cmux: &UiRemoteCmux,
) -> Vec<UiRemoteTarget> {
    let cmux_target = if !cmux.checked {
        target(
            "cmux",
            false,
            "PowerUp checks for cmux each time Where Input Goes opens.",
        )
    } else if cmux.available {
        target(
            "cmux",
            true,
            "cmux is running: PowerUp drives it directly, with no typing.",
        )
    } else {
        target(
            "cmux",
            false,
            cmux.detail
                .clone()
                .unwrap_or_else(|| String::from(CMUX_MISSING)),
        )
    };
    let (app, frontmost) = match (os, linux.map(|caps| caps.typing)) {
        ("windows", _) => (
            target(
                "app",
                true,
                "Brings the named window forward first, then types: its program name (WindowsTerminal, wezterm-gui) or part of its title. A window that runs as administrator refuses typing unless PowerUp does too.",
            ),
            target(
                "frontmost",
                true,
                "Types into whatever window is in front when you press. A window that runs as administrator refuses typing unless PowerUp does too.",
            ),
        ),
        ("linux", Some(TypingPath::Xtest)) => (
            target(
                "app",
                true,
                "Brings the named window forward first, then types (XTEST): its program name (gnome-terminal, konsole, wezterm) or part of its title.",
            ),
            target(
                "frontmost",
                true,
                "Types into whatever window is in front when you press (XTEST).",
            ),
        ),
        ("linux", Some(TypingPath::Portal)) => (
            target("app", false, WAYLAND_NO_APP),
            target(
                "frontmost",
                true,
                "Types into whatever window is in front. Your desktop asks once to allow it (Remote Desktop) on the first press.",
            ),
        ),
        ("linux", Some(TypingPath::Uinput)) => (
            target("app", false, WAYLAND_NO_APP),
            target(
                "frontmost",
                true,
                "Types into whatever window is in front, through PowerUp's virtual keyboard (uinput), as you allowed.",
            ),
        ),
        ("linux", Some(TypingPath::Unsupported)) => {
            let message = linux.map(|caps| caps.message.clone()).unwrap_or_default();
            (
                target("app", false, message.clone()),
                target("frontmost", false, message),
            )
        }
        ("linux", None) => (
            target("app", false, "PowerUp is still checking what this desktop allows."),
            target(
                "frontmost",
                false,
                "PowerUp is still checking what this desktop allows.",
            ),
        ),
        _ => (
            target("app", false, "This build types into other apps only on Windows and Linux."),
            target(
                "frontmost",
                false,
                "This build types into other apps only on Windows and Linux.",
            ),
        ),
    };
    vec![cmux_target, app, frontmost]
}

/// The tests never find or run a real cmux: the worker's locator returns a
/// fixed fake path, a [`FakeRunner`] answers instead of a process, and the
/// one `StdCommandRunner` test runs a script it wrote, by its absolute
/// path. Nothing reads PATH.
#[cfg(test)]
mod tests {
    use super::*;
    use powerup_core::platform::drive::typing_plan;
    use powerup_core::platform::mock::{Call, MockInjector};
    use powerup_core::platform::{KeyStep, PlatformError, PlatformResult};
    use std::collections::VecDeque;

    /// One command the fake runner was asked for.
    #[derive(Debug, Clone, PartialEq)]
    struct Ran {
        arguments: Vec<String>,
        environment: Vec<(String, String)>,
        timeout: Duration,
    }

    #[derive(Default)]
    struct FakeRunner {
        ran: Vec<Ran>,
        pauses: Vec<Duration>,
        answers: VecDeque<CommandResult>,
    }

    fn ok(output: &str) -> CommandResult {
        CommandResult {
            status: 0,
            standard_output: output.to_owned(),
            standard_error: String::new(),
            timed_out: false,
            spawn_failed: false,
        }
    }

    impl CommandRunner for FakeRunner {
        fn run(
            &mut self,
            _program: &Path,
            arguments: &[String],
            environment: &[(String, String)],
            timeout: Duration,
        ) -> CommandResult {
            self.ran.push(Ran {
                arguments: arguments.to_vec(),
                environment: environment.to_vec(),
                timeout,
            });
            self.answers.pop_front().unwrap_or_else(|| ok(""))
        }
        fn pause(&mut self, pause: Duration) {
            self.pauses.push(pause);
        }
    }

    /// The core's mock injector for every typing path, or one that fails.
    #[derive(Default)]
    struct FakeTypists {
        injector: MockInjector,
        fails: Option<String>,
        token: Option<String>,
    }

    struct Failing(String);

    impl Injector for Failing {
        fn perform(&mut self, _steps: &[KeyStep], _target: &InjectionTarget) -> PlatformResult<()> {
            Err(PlatformError::Failed(self.0.clone()))
        }
        fn shift_held(&self) -> bool {
            false
        }
    }

    struct WithFailing {
        failing: Failing,
    }

    impl Typists for WithFailing {
        fn injector(&mut self, _typing: Option<TypingPath>) -> Result<&mut dyn Injector, String> {
            Ok(&mut self.failing)
        }
        fn restore_token(&self) -> Option<String> {
            None
        }
    }

    impl Typists for FakeTypists {
        fn injector(&mut self, _typing: Option<TypingPath>) -> Result<&mut dyn Injector, String> {
            match &self.fails {
                Some(message) => Err(message.clone()),
                None => Ok(&mut self.injector),
            }
        }
        fn restore_token(&self) -> Option<String> {
            self.token.clone()
        }
    }

    fn worker_with(
        answers: Vec<CommandResult>,
        cmux: Option<&str>,
    ) -> RemoteWorker<FakeRunner, FakeTypists> {
        let found = cmux.map(PathBuf::from);
        RemoteWorker::new(
            FakeRunner {
                answers: answers.into(),
                ..FakeRunner::default()
            },
            FakeTypists::default(),
            Box::new(move || found.clone()),
        )
    }

    fn fake_worker(answers: Vec<CommandResult>) -> RemoteWorker<FakeRunner, FakeTypists> {
        worker_with(answers, Some("/fake/bin/cmux"))
    }

    fn cmux_target(workspace: Option<&str>) -> RemoteTarget {
        RemoteTarget {
            route: Route::Cmux,
            workspace: workspace.map(str::to_owned),
            surface: None,
            password: None,
            typing: None,
        }
    }

    fn text(text: &str, submit: bool, target: RemoteTarget) -> RemoteJob {
        RemoteJob::Text {
            text: text.to_owned(),
            submit,
            target,
        }
    }

    fn result(outcome: RemoteOutcome) -> Result<(), String> {
        match outcome {
            RemoteOutcome::Done { result, .. } => result,
            RemoteOutcome::Status(status) => panic!("a status: {status:?}"),
        }
    }

    fn argv(worker: &RemoteWorker<FakeRunner, FakeTypists>) -> Vec<Vec<String>> {
        worker
            .runner
            .ran
            .iter()
            .map(|ran| ran.arguments.clone())
            .collect()
    }

    fn strings(words: &[&str]) -> Vec<String> {
        args(words)
    }

    const LIST: &str = "* workspace:11  ⠐ Build the app  [selected]\n  workspace:7   ✳ Docs\n";

    #[test]
    fn the_route_follows_the_target_kind() {
        // HK-208: frontmost and app type; cmux and anything unknown go to cmux.
        assert_eq!(route("frontmost", Some("wezterm")), Route::Injection(None));
        assert_eq!(
            route("app", Some("  WindowsTerminal \n")),
            Route::Injection(Some(String::from("WindowsTerminal")))
        );
        // HK-209: a blank app name is the window in front.
        assert_eq!(route("app", Some("  ")), Route::Injection(None));
        assert_eq!(route("app", None), Route::Injection(None));
        assert_eq!(route("cmux", Some("wezterm")), Route::Cmux);
        assert_eq!(
            route("tmux", None),
            Route::Cmux,
            "unknown: the safe default"
        );
        assert_eq!(trimmed_or_none(Some(" a ")), Some(String::from("a")));
        assert_eq!(trimmed_or_none(Some("\n")), None);
    }

    #[test]
    fn target_arguments_come_in_order_and_skip_empty_values() {
        // HK-204.
        assert_eq!(
            target_arguments(Some("workspace:3"), Some("surface:2")),
            strings(&["--workspace", "workspace:3", "--surface", "surface:2"])
        );
        assert_eq!(
            target_arguments(Some(""), Some("surface:2")),
            strings(&["--surface", "surface:2"])
        );
        assert!(target_arguments(None, Some("")).is_empty());
    }

    #[test]
    fn automatic_is_the_selected_workspace_else_the_first() {
        // HK-204.
        let rows = parse_workspaces(LIST);
        assert_eq!(
            auto_target_workspace(&rows).map(|row| row.reference.as_str()),
            Some("workspace:11")
        );
        let unselected = parse_workspaces("workspace:7 Docs\nworkspace:9 Tests\n");
        assert_eq!(
            auto_target_workspace(&unselected).map(|row| row.reference.as_str()),
            Some("workspace:7")
        );
        assert_eq!(auto_target_workspace(&[]), None);
    }

    #[test]
    fn the_target_is_read_from_the_config() {
        let config = AppConfig {
            remote_target_kind: String::from("cmux"),
            remote_cmux_workspace: Some(String::from(" workspace:3 ")),
            remote_cmux_surface: Some(String::from(" ")),
            remote_cmux_password: Some(String::new()),
            ..AppConfig::default()
        };
        assert_eq!(
            RemoteTarget::from_config(&config, Some(TypingPath::Xtest)),
            RemoteTarget {
                route: Route::Cmux,
                workspace: Some(String::from("workspace:3")),
                surface: None,
                password: None,
                typing: Some(TypingPath::Xtest),
            }
        );
    }

    #[test]
    fn plain_text_is_one_send_then_enter_only_when_submitting() {
        let mut worker = fake_worker(Vec::new());
        let pinned = cmux_target(Some("workspace:3"));
        assert_eq!(
            result(worker.run(text("run the tests", false, pinned.clone()))),
            Ok(())
        );
        assert_eq!(
            argv(&worker),
            [strings(&[
                "send",
                "--workspace",
                "workspace:3",
                "--",
                "run the tests"
            ])],
            "a pinned workspace needs no list"
        );
        assert!(worker.runner.pauses.is_empty());
        assert_eq!(worker.runner.ran[0].timeout, SEND_TIMEOUT);

        let mut worker = fake_worker(Vec::new());
        assert_eq!(result(worker.run(text("go", true, pinned))), Ok(()));
        assert_eq!(
            argv(&worker),
            [
                strings(&["send", "--workspace", "workspace:3", "--", "go"]),
                strings(&["send-key", "--workspace", "workspace:3", "--", "enter"]),
            ]
        );
        assert_eq!(worker.runner.pauses, [SUBMIT_PAUSE]);
    }

    #[test]
    fn automatic_lists_the_workspaces_first() {
        let mut worker = fake_worker(vec![ok(LIST)]);
        assert_eq!(
            result(worker.run(text("hi", false, cmux_target(None)))),
            Ok(())
        );
        assert_eq!(
            argv(&worker),
            [
                strings(&["list-workspaces"]),
                strings(&["send", "--workspace", "workspace:11", "--", "hi"]),
            ]
        );
        assert_eq!(worker.runner.ran[0].timeout, LIST_TIMEOUT);
    }

    #[test]
    fn an_unreadable_list_or_none_open_sends_nothing() {
        let failed = CommandResult {
            status: 1,
            standard_output: String::new(),
            standard_error: String::from("Socket not found at /tmp/cmux.sock"),
            timed_out: false,
            spawn_failed: false,
        };
        let mut worker = fake_worker(vec![failed.clone()]);
        assert_eq!(
            result(worker.run(text("hi", true, cmux_target(None)))),
            Err(failure_message("Listing cmux workspaces", &failed))
        );
        assert_eq!(argv(&worker).len(), 1, "nothing was sent");
        assert!(failure_message("Listing cmux workspaces", &failed).contains("isn’t running"));

        let mut worker = fake_worker(vec![ok("cmux: legacy alias\n\n")]);
        assert_eq!(
            result(worker.run(text("hi", true, cmux_target(None)))),
            Err(String::from(
                "cmux has no open workspaces — open one, or pick a workspace in Settings → Where Input Goes."
            ))
        );
        assert_eq!(argv(&worker).len(), 1, "nothing was sent");
    }

    #[test]
    fn text_is_sent_in_escape_safe_segments() {
        let path = Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("../../Tests/Fixtures/text-safety/segmentation.json");
        let table: serde_json::Value =
            serde_json::from_slice(&std::fs::read(path).unwrap()).unwrap();
        let cases = table["cases"].as_array().unwrap();
        assert!(!cases.is_empty());
        for case in cases {
            let input = case["input"].as_str().unwrap();
            let expected: Vec<String> = case["expected"]
                .as_array()
                .unwrap()
                .iter()
                .map(|segment| segment.as_str().unwrap().to_owned())
                .collect();
            let mut worker = fake_worker(Vec::new());
            let done = result(worker.run(text(input, false, cmux_target(Some("workspace:1")))));
            assert_eq!(done, Ok(()), "{}", case["name"]);
            let sent: Vec<String> = argv(&worker)
                .into_iter()
                .map(|arguments| {
                    assert_eq!(
                        arguments[..4],
                        strings(&["send", "--workspace", "workspace:1", "--"])
                    );
                    arguments[4].clone()
                })
                .collect();
            assert_eq!(sent, expected, "{}", case["name"]);
            assert_eq!(
                worker.runner.pauses.len(),
                expected.len().saturating_sub(1),
                "a pause between segments: {}",
                case["name"]
            );
        }
        // A line break typed is Enter: it never reaches cmux.
        let mut worker = fake_worker(Vec::new());
        result(worker.run(text("one\ntwo", false, cmux_target(Some("w:1"))))).unwrap();
        assert_eq!(argv(&worker)[0][4], "one two");
    }

    #[test]
    fn a_leading_dash_still_follows_the_separator() {
        let mut worker = fake_worker(Vec::new());
        result(worker.run(text("--force it", false, cmux_target(Some("workspace:2"))))).unwrap();
        assert_eq!(
            argv(&worker),
            [strings(&[
                "send",
                "--workspace",
                "workspace:2",
                "--",
                "--force it"
            ])]
        );
    }

    #[test]
    fn cmux_is_always_quiet_and_gets_the_password_only_when_set() {
        let mut worker = fake_worker(Vec::new());
        result(worker.run(text("hi", false, cmux_target(Some("w:1"))))).unwrap();
        assert_eq!(
            worker.runner.ran[0].environment,
            [(String::from("CMUX_QUIET"), String::from("1"))]
        );
        let mut worker = fake_worker(Vec::new());
        let target = RemoteTarget {
            password: Some(String::from("s3cret")),
            ..cmux_target(Some("w:1"))
        };
        result(worker.run(RemoteJob::Key {
            key: RemoteKey::Escape,
            target,
        }))
        .unwrap();
        assert_eq!(
            worker.runner.ran[0].environment,
            [
                (String::from("CMUX_QUIET"), String::from("1")),
                (String::from("CMUX_SOCKET_PASSWORD"), String::from("s3cret")),
            ]
        );
    }

    #[test]
    fn keys_are_named_as_cmux_names_them() {
        for (key, name) in [
            (RemoteKey::Enter, "enter"),
            (RemoteKey::Escape, "escape"),
            (RemoteKey::ShiftTab, "shift+tab"),
        ] {
            let mut worker = fake_worker(Vec::new());
            let job = RemoteJob::Key {
                key,
                target: cmux_target(Some("workspace:4")),
            };
            assert_eq!(result(worker.run(job)), Ok(()));
            assert_eq!(
                argv(&worker),
                [strings(&[
                    "send-key",
                    "--workspace",
                    "workspace:4",
                    "--",
                    name
                ])]
            );
        }
    }

    #[test]
    fn failures_become_the_friendly_message() {
        let exit = CommandResult {
            status: 2,
            standard_output: String::new(),
            standard_error: String::new(),
            timed_out: false,
            spawn_failed: false,
        };
        let timeout = CommandResult {
            timed_out: true,
            status: -1,
            ..exit.clone()
        };
        let mut worker = fake_worker(vec![exit.clone()]);
        assert_eq!(
            result(worker.run(text("hi", false, cmux_target(Some("w:1"))))),
            Err(String::from("Sending text to cmux failed (exit 2)."))
        );
        let mut worker = fake_worker(vec![ok(""), timeout.clone()]);
        assert_eq!(
            result(worker.run(text("hi", true, cmux_target(Some("w:1"))))),
            Err(failure_message("Pressing Enter in cmux", &timeout))
        );
        let mut worker = fake_worker(vec![exit]);
        let job = RemoteJob::Key {
            key: RemoteKey::ShiftTab,
            target: cmux_target(Some("w:1")),
        };
        assert_eq!(
            result(worker.run(job)),
            Err(String::from("Sending Shift-Tab to cmux failed (exit 2)."))
        );
    }

    #[test]
    fn a_missing_cmux_or_a_batch_shim_is_refused_without_running() {
        let mut worker = worker_with(Vec::new(), None);
        assert_eq!(
            result(worker.run(text("hi", false, cmux_target(None)))),
            Err(String::from(CMUX_MISSING))
        );
        for shim in ["C:/npm/cmux.cmd", "C:/tools/CMUX.BAT"] {
            let mut worker = worker_with(Vec::new(), Some(shim));
            let refused = result(worker.run(text("a & b", false, cmux_target(Some("w:1")))));
            assert!(
                refused
                    .as_ref()
                    .is_err_and(|message| message.contains("batch file")),
                "{refused:?}"
            );
            assert!(worker.runner.ran.is_empty(), "{shim}: nothing ran");
        }
    }

    #[test]
    fn the_status_check_pings_then_lists() {
        let mut worker = fake_worker(vec![ok("PONG\n"), ok(LIST)]);
        let status = worker.run(RemoteJob::Refresh {
            target: cmux_target(None),
        });
        assert_eq!(
            status,
            RemoteOutcome::Status(UiRemoteCmux {
                checked: true,
                available: true,
                workspaces: vec![
                    UiWorkspace {
                        reference: String::from("workspace:11"),
                        title: String::from("Build the app"),
                        selected: true,
                    },
                    UiWorkspace {
                        reference: String::from("workspace:7"),
                        title: String::from("Docs"),
                        selected: false,
                    },
                ],
                detail: None,
            })
        );
        assert_eq!(
            argv(&worker),
            [strings(&["ping"]), strings(&["list-workspaces"])]
        );

        let refused = CommandResult {
            status: 1,
            standard_output: String::new(),
            standard_error: String::from("Broken pipe"),
            timed_out: false,
            spawn_failed: false,
        };
        let mut worker = fake_worker(vec![refused.clone()]);
        let RemoteOutcome::Status(status) = worker.run(RemoteJob::Refresh {
            target: cmux_target(None),
        }) else {
            panic!("a status")
        };
        assert!(!status.available && status.checked);
        assert_eq!(
            status.detail,
            Some(failure_message("Reaching cmux", &refused))
        );
        assert_eq!(argv(&worker).len(), 1, "no list without a PONG");

        let mut worker = worker_with(Vec::new(), None);
        let RemoteOutcome::Status(status) = worker.run(RemoteJob::Refresh {
            target: cmux_target(None),
        }) else {
            panic!("a status")
        };
        assert_eq!(status.detail.as_deref(), Some(CMUX_MISSING));
    }

    fn typed(target: RemoteTarget) -> RemoteTarget {
        RemoteTarget {
            route: target.route,
            typing: Some(TypingPath::Xtest),
            ..cmux_target(None)
        }
    }

    #[test]
    fn typed_text_is_the_core_typing_plan() {
        for (app, place) in [
            (None, InjectionTarget::Foreground),
            (
                Some(String::from("wezterm-gui")),
                InjectionTarget::App(String::from("wezterm-gui")),
            ),
        ] {
            let mut worker = fake_worker(Vec::new());
            let target = typed(RemoteTarget {
                route: Route::Injection(app),
                ..cmux_target(None)
            });
            assert_eq!(result(worker.run(text("héllo 👋", true, target))), Ok(()));
            assert_eq!(
                worker.typists.injector.calls,
                [Call::Perform {
                    steps: typing_plan("héllo 👋", true),
                    target: place,
                }]
            );
            assert!(worker.runner.ran.is_empty(), "no cmux");
        }
    }

    #[test]
    fn shift_tab_keeps_a_held_shift() {
        for held in [false, true] {
            let mut worker = fake_worker(Vec::new());
            worker.typists.injector.shift_held = held;
            let job = RemoteJob::Key {
                key: RemoteKey::ShiftTab,
                target: typed(RemoteTarget {
                    route: Route::Injection(None),
                    ..cmux_target(None)
                }),
            };
            assert_eq!(result(worker.run(job)), Ok(()));
            assert_eq!(
                worker.typists.injector.calls,
                [Call::Perform {
                    steps: key_plan(InjectedKey::Tab, true, held),
                    target: InjectionTarget::Foreground,
                }]
            );
        }
        let mut worker = fake_worker(Vec::new());
        let job = RemoteJob::Key {
            key: RemoteKey::Enter,
            target: typed(RemoteTarget {
                route: Route::Injection(None),
                ..cmux_target(None)
            }),
        };
        result(worker.run(job)).unwrap();
        assert_eq!(
            worker.typists.injector.calls,
            [Call::Perform {
                steps: key_plan(InjectedKey::Enter, false, false),
                target: InjectionTarget::Foreground,
            }]
        );
    }

    #[test]
    fn an_injector_failure_comes_back_as_text() {
        let mut worker = RemoteWorker::new(
            FakeRunner::default(),
            WithFailing {
                failing: Failing(String::from("Couldn't bring wezterm to the front.")),
            },
            Box::new(|| None),
        );
        let target = RemoteTarget {
            route: Route::Injection(Some(String::from("wezterm"))),
            ..cmux_target(None)
        };
        assert_eq!(
            worker.run(text("hi", false, target.clone())),
            RemoteOutcome::Done {
                result: Err(String::from("Couldn't bring wezterm to the front.")),
                restore_token: None,
            }
        );
        let mut worker = fake_worker(Vec::new());
        worker.typists.fails = Some(String::from(TYPING_UNSUPPORTED));
        assert_eq!(
            result(worker.run(text("hi", false, target))),
            Err(String::from(TYPING_UNSUPPORTED))
        );
    }

    #[test]
    fn whatever_is_in_front_never_types_into_powerup_itself() {
        // Typed into PowerUp's own prompt box, the text and its Enter would
        // come straight back as a new remote prompt, in a loop.
        let in_front = typed(RemoteTarget {
            route: Route::Injection(None),
            ..cmux_target(None)
        });
        let mut worker = fake_worker(Vec::new()).with_own_window_check(Box::new(|| true));
        assert_eq!(
            result(worker.run(text("hello", true, in_front.clone()))),
            Err(String::from(OWN_WINDOW_IN_FRONT))
        );
        let key = RemoteJob::Key {
            key: RemoteKey::Enter,
            target: in_front,
        };
        assert_eq!(
            result(worker.run(key)),
            Err(String::from(OWN_WINDOW_IN_FRONT))
        );
        assert!(worker.typists.injector.calls.is_empty(), "nothing typed");
        // A named window is brought forward first, so PowerUp being in
        // front is no reason to stop.
        let named = typed(RemoteTarget {
            route: Route::Injection(Some(String::from("wezterm"))),
            ..cmux_target(None)
        });
        assert_eq!(result(worker.run(text("hello", true, named))), Ok(()));
        assert_eq!(worker.typists.injector.calls.len(), 1);
    }

    #[test]
    fn the_own_window_check_asks_the_os_on_windows_and_the_web_view_elsewhere() {
        let only_the_os_says_so = own_window_check(|| true, || false);
        let only_the_web_view_says_so = own_window_check(|| false, || true);
        assert_eq!(only_the_os_says_so(), cfg!(windows));
        assert_eq!(only_the_web_view_says_so(), !cfg!(windows));
    }

    #[test]
    fn a_new_restore_token_is_reported_once() {
        let mut worker = fake_worker(Vec::new());
        let target = typed(RemoteTarget {
            route: Route::Injection(None),
            ..cmux_target(None)
        });
        worker.typists.token = Some(String::from("t1"));
        let RemoteOutcome::Done { restore_token, .. } =
            worker.run(text("a", false, target.clone()))
        else {
            panic!("done")
        };
        assert_eq!(restore_token.as_deref(), Some("t1"));
        let RemoteOutcome::Done { restore_token, .. } = worker.run(text("b", false, target)) else {
            panic!("done")
        };
        assert_eq!(restore_token, None, "the same token again: nothing to save");
    }

    fn caps(typing: TypingPath, message: &str) -> Capabilities {
        Capabilities {
            session_type: powerup_platform_linux::SessionType::Wayland,
            desktop: powerup_platform_linux::Desktop::Other,
            typing,
            keys: powerup_platform_linux::KeysPath::Unavailable,
            media_keys: powerup_platform_linux::MediaKeysPath::Unavailable,
            prefer_cmux: false,
            offer_uinput: false,
            message: message.to_owned(),
        }
    }

    fn availability(targets: &[UiRemoteTarget]) -> Vec<(&str, bool)> {
        targets
            .iter()
            .map(|target| (target.kind, target.available))
            .collect()
    }

    #[test]
    fn the_target_kinds_follow_the_system() {
        let unchecked = UiRemoteCmux::default();
        let windows = remote_targets("windows", None, &unchecked);
        assert_eq!(
            availability(&windows),
            [("cmux", false), ("app", true), ("frontmost", true)]
        );
        assert!(windows[1].note.contains("administrator"));
        assert!(windows[0]
            .note
            .contains("checks for cmux each time Where Input Goes opens"));

        let x11 = caps(TypingPath::Xtest, "x");
        assert_eq!(
            availability(&remote_targets("linux", Some(&x11), &unchecked)),
            [("cmux", false), ("app", true), ("frontmost", true)]
        );
        let gnome = remote_targets("linux", Some(&caps(TypingPath::Portal, "g")), &unchecked);
        assert_eq!(
            availability(&gnome),
            [("cmux", false), ("app", false), ("frontmost", true)]
        );
        assert!(gnome[1].note.contains("Wayland"));
        assert!(gnome[2].note.contains("asks once"));
        let uinput = remote_targets("linux", Some(&caps(TypingPath::Uinput, "u")), &unchecked);
        assert_eq!(
            availability(&uinput),
            [("cmux", false), ("app", false), ("frontmost", true)]
        );
        let sway = remote_targets(
            "linux",
            Some(&caps(TypingPath::Unsupported, "Sway can't type.")),
            &unchecked,
        );
        assert_eq!(
            availability(&sway),
            [("cmux", false), ("app", false), ("frontmost", false)]
        );
        assert_eq!(sway[2].note, "Sway can't type.", "the probe's message");
        assert_eq!(
            availability(&remote_targets("linux", None, &unchecked)),
            [("cmux", false), ("app", false), ("frontmost", false)]
        );
        assert_eq!(
            availability(&remote_targets("macos", None, &unchecked)),
            [("cmux", false), ("app", false), ("frontmost", false)]
        );

        let running = UiRemoteCmux {
            checked: true,
            available: true,
            ..UiRemoteCmux::default()
        };
        assert!(remote_targets("macos", None, &running)[0].available);
        let missing = UiRemoteCmux {
            checked: true,
            detail: Some(String::from(CMUX_MISSING)),
            ..UiRemoteCmux::default()
        };
        let shown = &remote_targets("windows", None, &missing)[0];
        assert!(!shown.available);
        assert_eq!(shown.note, CMUX_MISSING);
    }

    /// The real runner against a script this test writes, run by its
    /// absolute path: never a real cmux.
    #[cfg(unix)]
    #[test]
    fn the_std_runner_reads_output_and_kills_at_the_deadline() {
        use std::os::unix::fs::PermissionsExt;
        let dir =
            std::env::temp_dir().join(format!("powerup-remote-runner-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let record = dir.join("argv.txt");
        let script = dir.join("fake-cmux");
        std::fs::write(
            &script,
            format!(
                "#!/bin/sh\nprintf '%s\\n' \"$@\" > '{}'\nprintf 'quiet=%s\\n' \"$CMUX_QUIET\" >> '{}'\nif read line; then echo got-stdin; fi\necho PONG\necho oops >&2\nif [ \"$1\" = slow ]; then exec sleep 5; fi\nexit 3\n",
                record.display(),
                record.display()
            ),
        )
        .unwrap();
        std::fs::set_permissions(&script, std::fs::Permissions::from_mode(0o755)).unwrap();
        let mut runner = StdCommandRunner;
        let environment = [(String::from("CMUX_QUIET"), String::from("1"))];
        let done = runner.run(
            &script,
            &strings(&["send", "--", "-n hi"]),
            &environment,
            Duration::from_secs(10),
        );
        assert_eq!(done.status, 3);
        assert_eq!(
            done.standard_output, "PONG\n",
            "stdin is null: nothing read"
        );
        assert_eq!(done.standard_error, "oops\n");
        assert!(!done.timed_out && !done.spawn_failed);
        assert_eq!(
            std::fs::read_to_string(&record).unwrap(),
            "send\n--\n-n hi\nquiet=1\n"
        );

        let started = Instant::now();
        let slow = runner.run(
            &script,
            &strings(&["slow"]),
            &[],
            Duration::from_millis(300),
        );
        assert!(slow.timed_out);
        assert_eq!(slow.status, -1);
        assert!(
            started.elapsed() < Duration::from_secs(4),
            "killed at the deadline"
        );

        let missing = runner.run(&dir.join("nothing-here"), &[], &[], Duration::from_secs(1));
        assert!(missing.spawn_failed);
        let _ = std::fs::remove_dir_all(&dir);
    }
}
