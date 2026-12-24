//! Hook read-back on Windows and Linux (#266, ADR 0014, DESIGN v2.58):
//! the hook relay entry point, the listener that hears it, and how a
//! hook's folder is placed.
//!
//! The app binary is its own hook relay: Claude Code runs
//! `"<powerup>" hook-relay`, which `main()` dispatches before any window
//! or store is set up ([`relay_call`], [`run_relay`]). The listener is the
//! core's policy (`protocol::listener::Listener`, DESIGN v2.15) over a
//! socket host, polled from `Runtime::poll()` ([`ReadBack`]). Nothing here
//! decides what a hook means: the session does (`SessionMachine::hook_event`).
//! Protocol clients on the same port drive intents and register devices
//! (#273, ADR 0017, DESIGN v2.63); the runtime decides what they do.

use std::ffi::OsString;
use std::path::{Component, Path, PathBuf};

use powerup_core::intent::{ControlPhase, Intent};
use powerup_core::platform::drive::{carry_out_listener_effects, listener_step};
use powerup_core::platform::SocketHost;
use powerup_core::profile_file::ProfileFile;
use powerup_core::protocol::listener::{
    ConnectionId, HookPost, Listener, ListenerEffect, ListenerStatus,
};
use powerup_core::protocol::message::{DeviceState, ServerMessage};
use powerup_core::session::PlacedPath;
use powerup_platform_windows::hook_relay;
use powerup_platform_windows::hooks::{same_file, strip_verbatim};
use powerup_platform_windows::WindowsHookHost;

/// Why a Claude Code settings folder isn't used (ADR 0018 point 3).
pub fn folder_refusal(folder: &str) -> String {
    format!(
        "The Claude Code settings folder \"{folder}\" isn't a full path, so PowerUp uses the default. Choose the folder again."
    )
}

/// Why a Claude Code settings folder typed in Settings isn't taken (ADR
/// 0018 point 3). Unlike [`folder_refusal`], nothing falls back: the folder
/// in use stays as it was (macOS `AppState.setClaudeSettingsFolder`).
pub fn typed_folder_refusal(folder: &str) -> String {
    format!(
        "\"{folder}\" isn't a full path. Choose the Claude Code settings folder with Choose…, or type its full path."
    )
}

/// What a `hook-relay` command line asks for.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum RelayCall {
    /// The hook's half: read the event, hand it to a detached copy, exit.
    Hand { config: PathBuf },
    /// The detached copy's half: post the event from stdin.
    Post { config: PathBuf },
}

/// The relay call in `args` (the arguments after the program's name):
/// `hook-relay [--post] [--config PATH]`, the configuration defaulting to
/// `hook_relay::default_config_path()`. Anything else is `None`, and the
/// window starts.
pub fn relay_call(args: &[OsString]) -> Option<RelayCall> {
    let (first, rest) = args.split_first()?;
    if first != "hook-relay" {
        return None;
    }
    let mut post = false;
    let mut config = None;
    let mut words = rest.iter();
    while let Some(word) = words.next() {
        if word == "--post" {
            post = true;
        } else if word == "--config" {
            config = words.next().map(PathBuf::from);
        }
    }
    let config = config.unwrap_or_else(hook_relay::default_config_path);
    Some(if post {
        RelayCall::Post { config }
    } else {
        RelayCall::Hand { config }
    })
}

/// Runs a relay call. Every failure is silent and the process exits 0: a
/// hook must never disturb Claude (a Stop hook exiting 2 would keep it
/// from stopping).
pub fn run_relay(call: RelayCall) {
    match call {
        RelayCall::Hand { config } => {
            let program = relay_program(
                std::env::var_os("APPIMAGE"),
                std::env::var_os("APPDIR"),
                std::env::current_exe().ok(),
            );
            if let Some(program) = program {
                hook_relay::relay(&program, &config);
            }
        }
        RelayCall::Post { config } => hook_relay::post_from_stdin(&config),
    }
}

/// The program the hooks run and the relay's detached copy starts: this
/// binary, without a verbatim prefix. Inside an AppImage the binary is a
/// transient `/tmp/.mount_*` path, so the AppImage file stands in, but
/// only when this process really runs inside its own mount (`$APPDIR` set
/// and the binary under it): `$APPIMAGE` is inherited by every child of
/// any AppImage-packaged program, a terminal included.
pub fn relay_program(
    appimage: Option<OsString>,
    appdir: Option<OsString>,
    current_exe: Option<PathBuf>,
) -> Option<PathBuf> {
    let current_exe = current_exe.map(|exe| strip_verbatim(&exe));
    let absolute = |value: Option<OsString>| {
        value
            .filter(|value| !value.is_empty())
            .map(PathBuf::from)
            .filter(|path| path.is_absolute())
    };
    if let (Some(appimage), Some(appdir), Some(exe)) =
        (absolute(appimage), absolute(appdir), current_exe.as_ref())
    {
        if exe.starts_with(&appdir) {
            return Some(appimage);
        }
    }
    current_exe.filter(|exe| !exe.as_os_str().is_empty())
}

/// Read-back runs on Windows and Linux only. A developer's Mac build of
/// this app would otherwise race the macOS app for its port and its
/// `~/.claude/settings.json` (ADR 0014 point 4).
pub fn read_back_supported(os: &str) -> bool {
    matches!(os, "windows" | "linux")
}

/// What the listener reports to the runtime.
#[derive(Debug, Clone, PartialEq)]
pub enum ReadBackEvent {
    /// The listener's published state changed.
    Status(ListenerStatus),
    /// A hook post of the current listener.
    Hook(HookPost),
    /// A protocol client said hello with the token: the runtime answers
    /// with [`ReadBack::welcome`] and its snapshot.
    Welcome(ConnectionId),
    /// An authenticated client's intent, of the current listener.
    Intent(Intent),
    /// An authenticated client registered a device (DESIGN v2.25), of the
    /// current listener. A new one on the same connection replaces it.
    Registration {
        connection: ConnectionId,
        profile: Box<ProfileFile>,
    },
    /// A control of the device the connection registered, of the current
    /// listener (the core already refused one naming another profile).
    Control {
        connection: ConnectionId,
        profile_id: String,
        control_id: String,
        phase: ControlPhase,
    },
    /// The device this connection registered is gone, whatever the
    /// listener's generation, so a hold it owned always ends (v2.26 D).
    DeviceGone(ConnectionId),
}

/// The listener (the core's policy over a socket host) and the hook
/// installer host.
pub struct ReadBack {
    pub hooks: WindowsHookHost,
    /// The settings file `hooks` was built with: Claude Code's home folder
    /// in the app, a sandbox in tests. Never looked up again, so a test
    /// can't reach the real file (DESIGN v2.71 B).
    home_settings: PathBuf,
    listener: Listener,
    sockets: Box<dyn SocketHost + Send>,
    /// The port and token the listener was last started with.
    key: Option<(u16, String)>,
    status: ListenerStatus,
    /// Events from calls outside `poll`, handed out by the next `poll`.
    pending: Vec<ReadBackEvent>,
}

impl ReadBack {
    pub fn new(hooks: WindowsHookHost, sockets: Box<dyn SocketHost + Send>) -> Self {
        ReadBack {
            home_settings: hooks.settings.clone(),
            hooks,
            listener: Listener::new(),
            sockets,
            key: None,
            status: ListenerStatus::default(),
            pending: Vec::new(),
        }
    }

    /// The default settings file: the one the hooks host was built with.
    pub fn home_settings(&self) -> &Path {
        &self.home_settings
    }

    /// Points Install, Remove, the state line and the relay refresh at the
    /// Claude Code settings folder (DESIGN v2.71 B): `<folder>/settings.json`
    /// for an absolute folder, the default for none or a blank one. A
    /// folder that isn't absolute also gives the default, and the reason.
    pub fn use_settings_folder(&mut self, folder: Option<&str>) -> Result<(), String> {
        let folder = folder.map(str::trim).filter(|folder| !folder.is_empty());
        match folder {
            None => {
                self.hooks.settings = self.home_settings.clone();
                Ok(())
            }
            Some(folder) if Path::new(folder).is_absolute() => {
                self.hooks.settings = Path::new(folder).join("settings.json");
                Ok(())
            }
            Some(folder) => {
                self.hooks.settings = self.home_settings.clone();
                Err(folder_refusal(folder))
            }
        }
    }

    /// An old settings file that still registers PowerUp's hooks: one the
    /// install list names, or the default, other than the chosen file
    /// (DESIGN v2.71 E). None when none does; one that is gone or isn't
    /// JSON counts as none.
    pub fn previous_settings(&self) -> Option<PathBuf> {
        let mut candidates = self.hooks.recorded_settings();
        if !candidates
            .iter()
            .any(|path| same_file(path, &self.home_settings))
        {
            candidates.push(self.home_settings.clone());
        }
        candidates
            .into_iter()
            .find(|path| !same_file(path, &self.hooks.settings) && self.hooks.registers(path))
    }

    /// Remove From Old Folder: PowerUp's entries leave the old file only,
    /// with the backup, symlink and atomic rules; the chosen folder, the
    /// relay configuration and the command record stay. The file it
    /// cleared, or None when there was no old place.
    pub fn remove_old(&mut self) -> Result<Option<PathBuf>, String> {
        let Some(previous) = self.previous_settings() else {
            return Ok(None);
        };
        self.hooks
            .uninstall_from(&previous)
            .map(|()| Some(previous))
            .map_err(|error| error.to_string())
    }

    /// The listener's state as last published.
    pub fn status(&self) -> &ListenerStatus {
        &self.status
    }

    /// The port the listener was last started on.
    pub fn port(&self) -> Option<u16> {
        self.key.as_ref().map(|(port, _)| *port)
    }

    /// Starts the listener when the port or token changed since the last
    /// start (macOS `syncListener`'s key); true when it started. The
    /// core's start is itself a no-op on the same pair while ready
    /// (HK-289).
    pub fn sync(&mut self, port: u16, token: &str) -> bool {
        if self
            .key
            .as_ref()
            .is_some_and(|(on, with)| *on == port && with == token)
        {
            return false;
        }
        self.key = Some((port, token.to_owned()));
        let effects = self.listener.start(port, token);
        self.carry_out(effects);
        true
    }

    /// Stops, then starts again (macOS `restartListener`): after Install,
    /// so the relay configuration and the listener agree.
    pub fn restart(&mut self, port: u16, token: &str) {
        self.stop();
        self.sync(port, token);
    }

    pub fn stop(&mut self) {
        self.key = None;
        let effects = self.listener.stop();
        self.carry_out(effects);
    }

    /// Answers a protocol client's hello: the welcome, then `snapshot`.
    pub fn welcome(&mut self, connection: ConnectionId, snapshot: &[ServerMessage]) {
        let effects = self
            .listener
            .welcome(connection, env!("CARGO_PKG_VERSION"), snapshot);
        self.carry_out(effects);
    }

    /// Sends every authenticated protocol client one message (HK-262);
    /// nothing with none.
    pub fn broadcast(&mut self, message: &ServerMessage) {
        let effects = self.listener.broadcast(message);
        self.carry_out(effects);
    }

    /// Sends a registered device its state (DESIGN v2.27).
    pub fn device_state(&mut self, connection: ConnectionId, state: &DeviceState) {
        let effects = self.listener.device_state(connection, state);
        self.carry_out(effects);
    }

    /// Tells a registered device its hold was refused (`untrusted_device`,
    /// DESIGN v2.26 C); its connection stays open.
    pub fn untrusted_hold(&mut self, connection: ConnectionId) {
        let effects = self.listener.untrusted_hold(connection);
        self.carry_out(effects);
    }

    /// What the sockets did since the last call, through the policy.
    pub fn poll(&mut self) -> Vec<ReadBackEvent> {
        for event in self.sockets.poll() {
            let effects = listener_step(&mut self.listener, event);
            self.carry_out(effects);
        }
        std::mem::take(&mut self.pending)
    }

    /// The socket effects run on the host; of the rest, a changed status,
    /// the welcomes, the current listener's hooks, intents, registrations
    /// and controls, and every device gone are kept (ADR 0017). The plugin
    /// token is never set: this app launches no plugins.
    fn carry_out(&mut self, effects: Vec<ListenerEffect>) {
        let generation = self.listener.generation();
        for effect in carry_out_listener_effects(self.sockets.as_mut(), effects) {
            match effect {
                ListenerEffect::Publish(status) => {
                    if status != self.status {
                        self.status = status.clone();
                        self.pending.push(ReadBackEvent::Status(status));
                    }
                }
                ListenerEffect::DeliverHook {
                    generation: from,
                    hook,
                } if from == generation => self.pending.push(ReadBackEvent::Hook(hook)),
                ListenerEffect::Welcome { connection } => {
                    self.pending.push(ReadBackEvent::Welcome(connection))
                }
                ListenerEffect::DeliverIntent {
                    generation: from,
                    intent,
                } if from == generation => self.pending.push(ReadBackEvent::Intent(intent)),
                ListenerEffect::DeliverRegistration {
                    generation: from,
                    connection,
                    profile,
                } if from == generation => self.pending.push(ReadBackEvent::Registration {
                    connection,
                    profile,
                }),
                ListenerEffect::DeliverControl {
                    generation: from,
                    connection,
                    profile_id,
                    control_id,
                    phase,
                } if from == generation => self.pending.push(ReadBackEvent::Control {
                    connection,
                    profile_id,
                    control_id,
                    phase,
                }),
                ListenerEffect::DeviceGone { connection } => {
                    self.pending.push(ReadBackEvent::DeviceGone(connection))
                }
                _ => {}
            }
        }
    }
}

/// `path` without `.` and with each `..` taken back, symlinks left as
/// they are (`URL.standardizedFileURL`).
fn lexical(path: &Path) -> PathBuf {
    let mut out = PathBuf::new();
    for component in path.components() {
        match component {
            Component::CurDir => {}
            Component::ParentDir => {
                if matches!(out.components().next_back(), Some(Component::Normal(_))) {
                    out.pop();
                } else if !out.has_root() {
                    out.push("..");
                }
            }
            other => out.push(other.as_os_str()),
        }
    }
    out
}

/// A path's components, the root first: `["/", "work", "app"]`, and on
/// Windows the drive and the root as one (`["C:\\", "work", "app"]`).
fn components(path: &Path) -> Vec<String> {
    let mut out = Vec::new();
    let mut root = String::new();
    for component in path.components() {
        match component {
            Component::Prefix(prefix) => root.push_str(&prefix.as_os_str().to_string_lossy()),
            Component::RootDir => root.push(std::path::MAIN_SEPARATOR),
            Component::Normal(name) => {
                if !root.is_empty() {
                    out.push(std::mem::take(&mut root));
                }
                out.push(name.to_string_lossy().into_owned());
            }
            Component::CurDir | Component::ParentDir => {}
        }
    }
    if !root.is_empty() {
        out.push(root);
    }
    out
}

/// `path` with its symlinks resolved: `canonicalize` without its verbatim
/// prefix, or, for a folder that is gone, the deepest folder above it
/// that exists, resolved, with the rest appended as written (as
/// `resolvingSymlinksInPath` resolves what exists).
fn resolved(path: &Path) -> PathBuf {
    let mut missing = Vec::new();
    let mut existing = path;
    loop {
        if let Ok(canonical) = std::fs::canonicalize(existing) {
            let mut out = lexical(&strip_verbatim(&canonical));
            out.extend(missing.iter().rev());
            return out;
        }
        match (existing.parent(), existing.file_name()) {
            (Some(parent), Some(name)) => {
                missing.push(name.to_os_string());
                existing = parent;
            }
            _ => return path.to_path_buf(),
        }
    }
}

/// A hook's folder as this computer places it (macOS `PlacedPath.place`,
/// HK-398): the components after resolving symlinks (`canonicalize`
/// without its verbatim prefix; the lexical path when the folder is
/// gone), the standardized path with its symlinks left, and its last
/// component. On Windows `canonicalize` gives the on-disk case, so
/// `c:\work` and `C:\Work` place alike (for the part that exists).
/// `None` for a blank path.
pub fn placed_path(path: &str) -> Option<PlacedPath> {
    if path.trim().is_empty() {
        return None;
    }
    let standardized = lexical(Path::new(path));
    let resolved = resolved(&standardized);
    let name = match standardized.file_name() {
        Some(name) => name.to_string_lossy().into_owned(),
        None => standardized.to_string_lossy().into_owned(),
    };
    Some(PlacedPath {
        components: components(&resolved),
        standardized: standardized.to_string_lossy().into_owned(),
        name,
    })
}

/// A hook's folder as the core's labels read it: they split on `/` only,
/// so on Windows each `\` becomes `/` (`C:\work\app` is labelled `app`).
/// Membership uses the placed path, not this.
pub fn label_cwd(cwd: &str, os: &str) -> String {
    if os == "windows" {
        cwd.replace('\\', "/")
    } else {
        cwd.to_owned()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn words(args: &[&str]) -> Vec<OsString> {
        args.iter().map(OsString::from).collect()
    }

    #[test]
    fn relay_call_reads_hook_relay_post_and_config() {
        assert_eq!(
            relay_call(&words(&["hook-relay", "--config", "/x/relay.json"])),
            Some(RelayCall::Hand {
                config: PathBuf::from("/x/relay.json")
            })
        );
        assert_eq!(
            relay_call(&words(&[
                "hook-relay",
                "--post",
                "--config",
                "/x/relay.json"
            ])),
            Some(RelayCall::Post {
                config: PathBuf::from("/x/relay.json")
            })
        );
        assert_eq!(
            relay_call(&words(&["hook-relay"])),
            Some(RelayCall::Hand {
                config: hook_relay::default_config_path()
            })
        );
    }

    #[test]
    fn anything_else_starts_the_window() {
        assert_eq!(relay_call(&[]), None);
        assert_eq!(relay_call(&words(&["--x"])), None);
        assert_eq!(relay_call(&words(&["hookrelay"])), None);
        assert_eq!(relay_call(&words(&["--config", "x", "hook-relay"])), None);
    }

    #[test]
    // AppImage is Linux only, and these are unix paths: on Windows
    // `/tmp/...` isn't absolute, so the rule rightly ignores them.
    #[cfg(unix)]
    fn the_appimage_is_the_program_only_inside_its_own_mount() {
        let mounted = Some(PathBuf::from("/tmp/.mount_PowerXy/usr/bin/powerup"));
        let appimage = || Some(OsString::from("/home/me/PowerUp.AppImage"));
        let appdir = || Some(OsString::from("/tmp/.mount_PowerXy"));
        assert_eq!(
            relay_program(appimage(), appdir(), mounted.clone()),
            Some(PathBuf::from("/home/me/PowerUp.AppImage"))
        );
        // Inherited from another AppImage (a terminal): not ours.
        let deb = Some(PathBuf::from("/usr/bin/powerup"));
        assert_eq!(relay_program(appimage(), None, deb.clone()), deb);
        assert_eq!(relay_program(appimage(), appdir(), deb.clone()), deb);
        // Relative or empty values are ignored.
        assert_eq!(
            relay_program(
                Some(OsString::from("PowerUp.AppImage")),
                appdir(),
                mounted.clone()
            ),
            mounted
        );
        assert_eq!(
            relay_program(Some(OsString::new()), appdir(), mounted.clone()),
            mounted
        );
        assert_eq!(relay_program(None, None, None), None);
        assert_eq!(relay_program(None, None, Some(PathBuf::new())), None);
    }

    #[test]
    fn read_back_runs_on_windows_and_linux_only() {
        assert!(read_back_supported("windows"));
        assert!(read_back_supported("linux"));
        assert!(!read_back_supported("macos"));
        assert!(!read_back_supported("freebsd"));
    }

    #[test]
    fn placed_path_names_and_resolves() {
        let nanos = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map_or(0, |since| since.as_nanos());
        let root =
            std::env::temp_dir().join(format!("powerup-placed-{}-{nanos}", std::process::id()));
        let app = root.join("work").join("app");
        std::fs::create_dir_all(&app).unwrap_or_else(|e| panic!("{e}"));
        let canonical_app = strip_verbatim(&std::fs::canonicalize(&app).unwrap_or_default());

        let placed = placed_path(&app.join("api").join("..").to_string_lossy())
            .unwrap_or_else(|| panic!("placed"));
        assert_eq!(placed.name, "app");
        assert_eq!(placed.standardized, app.to_string_lossy());
        assert_eq!(placed.components, components(&canonical_app));
        assert_eq!(placed.components.last().map(String::as_str), Some("app"));

        // A missing folder: what exists is resolved, the rest kept as
        // written.
        let gone = app.join("gone").join(".").join("deep");
        let placed = placed_path(&gone.to_string_lossy()).unwrap_or_else(|| panic!("placed"));
        assert_eq!(placed.name, "deep");
        let mut expected = components(&canonical_app);
        expected.extend([String::from("gone"), String::from("deep")]);
        assert_eq!(placed.components, expected);

        #[cfg(unix)]
        {
            let link = root.join("link");
            std::os::unix::fs::symlink(&app, &link).unwrap_or_else(|e| panic!("{e}"));
            let placed = placed_path(&link.to_string_lossy()).unwrap_or_else(|| panic!("placed"));
            assert_eq!(placed.name, "link", "the label keeps the link (HK-115)");
            assert_eq!(
                placed.components,
                components(&canonical_app),
                "membership resolves it"
            );
        }

        assert_eq!(placed_path(""), None);
        assert_eq!(placed_path("  \n"), None);
        let _ = std::fs::remove_dir_all(&root);
    }

    #[test]
    fn the_root_is_one_component() {
        #[cfg(not(windows))]
        {
            assert_eq!(components(Path::new("/work/app")), ["/", "work", "app"]);
            assert_eq!(components(Path::new("/")), ["/"]);
        }
        #[cfg(windows)]
        assert_eq!(
            components(Path::new(r"C:\work\app")),
            [r"C:\", "work", "app"]
        );
    }

    /// ADR 0017: a client's intents, registrations and controls are kept
    /// only for the current listener, and a device gone always.
    #[test]
    fn carry_out_keeps_the_current_generation_and_every_device_gone() {
        let root = std::env::temp_dir().join(format!("powerup-carry-{}", std::process::id()));
        let hooks = WindowsHookHost {
            settings: root.join(".claude").join("settings.json"),
            relay_config: root.join("hook-relay.json"),
            program: root.join("powerup"),
            command_record: root.join("hook-command.txt"),
        };
        let sockets = powerup_core::platform::mock::MockSockets::default();
        let mut read_back = ReadBack::new(hooks, Box::new(sockets));
        read_back.sync(4242, "token");
        read_back.poll();
        let now = read_back.listener.generation();
        let file = powerup_core::profile_file::parse_profile_file(
            r#"{"formatVersion":1,"id":"pedal","displayName":"Pedal","controls":[{"id":"p","kind":"button","displayName":"P","symbolName":"circle"}]}"#,
        )
        .unwrap_or_else(|e| panic!("{e}"));
        let stale = now + 1;
        let mut effects = Vec::new();
        for generation in [stale, now] {
            effects.push(ListenerEffect::DeliverIntent {
                generation,
                intent: Intent::Approve,
            });
            effects.push(ListenerEffect::DeliverRegistration {
                generation,
                connection: 7,
                profile: Box::new(file.clone()),
            });
            effects.push(ListenerEffect::DeliverControl {
                generation,
                connection: 7,
                profile_id: String::from("pedal"),
                control_id: String::from("p"),
                phase: ControlPhase::Began,
            });
        }
        effects.push(ListenerEffect::DeviceGone { connection: 7 });
        read_back.carry_out(effects);
        assert_eq!(
            read_back.poll(),
            [
                ReadBackEvent::Intent(Intent::Approve),
                ReadBackEvent::Registration {
                    connection: 7,
                    profile: Box::new(file),
                },
                ReadBackEvent::Control {
                    connection: 7,
                    profile_id: String::from("pedal"),
                    control_id: String::from("p"),
                    phase: ControlPhase::Began,
                },
                ReadBackEvent::DeviceGone(7),
            ]
        );
    }

    #[test]
    fn windows_folders_are_labelled_by_their_last_name() {
        let cwd = label_cwd(r"C:\work\app", "windows");
        assert_eq!(cwd, "C:/work/app");
        let entry = powerup_core::activity::hook_entry(
            powerup_core::session::HookKind::Stop,
            None,
            Some(&cwd),
        )
        .unwrap_or_else(|| panic!("an entry"));
        assert_eq!(entry.action, "app");
        assert_eq!(label_cwd("/work/a\\b", "linux"), "/work/a\\b");
    }
}
