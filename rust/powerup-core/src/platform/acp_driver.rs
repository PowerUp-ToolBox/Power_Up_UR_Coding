//! The ACP adapter on top of a process host (DESIGN v2.67): what
//! `ACPAdapter.swift` does on macOS, for every other platform. The adapter
//! decides everything (`harness::acp::adapter`); this carries out its
//! effects on a [`ProcessHost`] under the v2.13 C executor contract and
//! feeds back what the process did. It is the twin of
//! [`super::claude_driver::ClaudeDriver`], and both can share one host:
//! the runtime polls the host once and hands each event to the driver
//! that [`AcpDriver::owns`] its process (HK-445).
//!
//! It also finds the agent ([`agent_command`]) and builds its environment
//! ([`AgentEnvironment`]): the Claude-nesting markers removed (HK-127) and
//! the install folders on PATH (HK-128).

use std::collections::{BTreeMap, VecDeque};
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

use super::claude_driver::{tail, STDERR_KEPT, STDERR_SHOWN_CHARS};
use super::resolve::is_batch_file;
use super::{ProcessEvent, ProcessHost, ProcessId, ProcessSpec};
use crate::harness::acp::adapter::{AcpAdapter, AcpAdapterEffect, AcpSnapshot};
use crate::harness::acp::agents::{AgentLaunch, AgentProgram};
use crate::harness::acp::environment::{agent_path, is_scrubbed_on};
use crate::harness::claude::lines::LineBuffer;
use crate::harness::{HarnessConfiguration, HarnessEvent, HarnessState};

/// What the agent's environment is built from: the names the app
/// inherited, its PATH, its home folder (where opencode's own installer
/// puts it), the platform's extra install folders, and how names compare.
/// The app reads it from its own environment; tests build it by hand, so
/// nothing depends on the machine running them.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AgentEnvironment {
    /// Every variable name the app inherited.
    pub inherited_names: Vec<String>,
    /// The inherited PATH.
    pub path: Option<String>,
    /// `USERPROFILE` on Windows, `HOME` elsewhere.
    pub home: Option<PathBuf>,
    /// The platform's install folders, appended to PATH
    /// ([`platform_extras`]).
    pub extras: Vec<PathBuf>,
    /// Windows rules: names compare without case, PATH splits on `;`.
    pub windows: bool,
}

impl Default for AgentEnvironment {
    /// Nothing inherited, on this OS's rules.
    fn default() -> Self {
        AgentEnvironment {
            inherited_names: Vec::new(),
            path: None,
            home: None,
            extras: Vec::new(),
            windows: cfg!(windows),
        }
    }
}

impl AgentEnvironment {
    /// The inherited names the agent must not see (HK-127), compared as
    /// this platform compares names ([`is_scrubbed_on`]).
    pub fn removed(&self) -> Vec<String> {
        self.inherited_names
            .iter()
            .filter(|name| is_scrubbed_on(name, self.windows))
            .cloned()
            .collect()
    }

    /// The agent's PATH when it runs `program` ([`agent_path`]): the
    /// program's own folder is added, so the `node` beside `npx` is found.
    pub fn path_for(&self, program: &Path) -> String {
        let folder = program
            .parent()
            .filter(|folder| !folder.as_os_str().is_empty());
        agent_path(self.path.as_deref(), folder, &self.extras, self.windows)
    }
}

/// The install folders an agent's PATH gains (HK-128): npm's global
/// `%APPDATA%\npm` on Windows; `/usr/local/bin` and `~/.local/bin`
/// elsewhere.
pub fn platform_extras(home: Option<&Path>, appdata: Option<&Path>, windows: bool) -> Vec<PathBuf> {
    if windows {
        appdata
            .map(|appdata| appdata.join("npm"))
            .into_iter()
            .collect()
    } else {
        std::iter::once(PathBuf::from("/usr/local/bin"))
            .chain(home.map(|home| home.join(".local").join("bin")))
            .collect()
    }
}

/// Whether a typed command names a path rather than a program to look up.
fn has_separator(typed: &str, windows: bool) -> bool {
    typed.contains('/') || (windows && typed.contains('\\'))
}

/// The agent's command line for `launch` (DESIGN v2.67 C), or `None` when
/// its program isn't found, which the session turns into "Couldn't find
/// the … command":
///
/// - opencode: its own installer's `~/.opencode/bin/opencode` (with `.exe`
///   on Windows) when `installed` says it is there, as macOS looks first,
///   then `resolve("opencode")`.
/// - npx: `resolve("npx")`, which finds npm's `npx.cmd` on Windows.
/// - A custom command with a path separator is used as typed. A bare name
///   is looked up with `resolve`, so an npm `.cmd` shim works, and used as
///   typed when it isn't found (macOS always uses it as typed, HK-286).
///
/// `resolve` is the host's program lookup; `installed` checks one file.
pub fn agent_command(
    launch: &AgentLaunch,
    resolve: &dyn Fn(&str) -> Option<PathBuf>,
    installed: &dyn Fn(&Path) -> bool,
    home: Option<&Path>,
    windows: bool,
) -> Option<Vec<String>> {
    let text = |path: PathBuf| path.to_string_lossy().into_owned();
    let executable = match &launch.program {
        AgentProgram::Opencode => {
            let name = if windows { "opencode.exe" } else { "opencode" };
            let own = home
                .map(|home| home.join(".opencode").join("bin").join(name))
                .filter(|path| installed(path));
            text(own.or_else(|| resolve("opencode"))?)
        }
        AgentProgram::Npx => text(resolve("npx")?),
        AgentProgram::Command(typed) => {
            if has_separator(typed, windows) {
                typed.clone()
            } else {
                resolve(typed).map_or_else(|| typed.clone(), text)
            }
        }
    };
    Some(
        std::iter::once(executable)
            .chain(launch.arguments.iter().cloned())
            .collect(),
    )
}

struct Running {
    generation: u64,
    lines: LineBuffer,
    stderr: Vec<u8>,
}

/// The ACP adapter driven over a process host. One lives as long as the
/// runtime's ACP harness, across launches, as `ACPAdapter` does.
pub struct AcpDriver {
    adapter: AcpAdapter,
    snapshot: AcpSnapshot,
    /// What the next spawn's environment is built from, set at each start.
    environment: AgentEnvironment,
    /// Every process still running, the current one included.
    running: BTreeMap<ProcessId, Running>,
    /// The process of the current launch.
    current: Option<ProcessId>,
    /// Grace kills: the process captured when the effect ran, and when.
    kill_at: Vec<(ProcessId, Instant)>,
    /// Start watchdogs: the generation and when it fires. Never cancelled;
    /// the adapter decides what a firing does (HK-134).
    watchdogs: Vec<(u64, Instant)>,
}

impl Default for AcpDriver {
    fn default() -> Self {
        Self::new()
    }
}

impl AcpDriver {
    /// A stopped driver.
    pub fn new() -> Self {
        let adapter = AcpAdapter::new();
        let snapshot = adapter.snapshot();
        AcpDriver {
            adapter,
            snapshot,
            environment: AgentEnvironment::default(),
            running: BTreeMap::new(),
            current: None,
            kill_at: Vec::new(),
            watchdogs: Vec::new(),
        }
    }

    /// What the adapter published last.
    pub fn snapshot(&self) -> &AcpSnapshot {
        &self.snapshot
    }

    pub fn is_running(&self) -> bool {
        self.current.is_some() && self.snapshot.state != HarnessState::Stopped
    }

    /// Whether `process` is one of this driver's, the current one or one
    /// still shutting down.
    pub fn owns(&self, process: ProcessId) -> bool {
        self.running.contains_key(&process)
    }

    /// Starts a launch with `configuration.agent_command`, spawned with
    /// `environment`'s rules.
    pub fn start(
        &mut self,
        host: &mut dyn ProcessHost,
        configuration: &HarnessConfiguration,
        environment: &AgentEnvironment,
    ) -> Vec<HarnessEvent> {
        self.environment = environment.clone();
        let effects = self.adapter.start(configuration);
        self.run(host, effects)
    }

    pub fn send(&mut self, host: &mut dyn ProcessHost, text: &str) -> Vec<HarnessEvent> {
        let effects = self.adapter.send(text);
        self.run(host, effects)
    }

    pub fn interrupt(&mut self, host: &mut dyn ProcessHost) -> Vec<HarnessEvent> {
        let effects = self.adapter.interrupt();
        self.run(host, effects)
    }

    /// Answers the permission request whose event id is `id`; a second
    /// answer, or an unknown id, writes nothing.
    pub fn respond_to_permission(
        &mut self,
        host: &mut dyn ProcessHost,
        id: &str,
        allow: bool,
    ) -> Vec<HarnessEvent> {
        let effects = self.adapter.respond_to_permission(id, allow);
        self.run(host, effects)
    }

    pub fn set_model(&mut self, host: &mut dyn ProcessHost, model: &str) -> Vec<HarnessEvent> {
        let effects = self.adapter.set_model(model);
        self.run(host, effects)
    }

    pub fn set_permission_mode(
        &mut self,
        host: &mut dyn ProcessHost,
        mode: &str,
    ) -> Vec<HarnessEvent> {
        let effects = self.adapter.set_permission_mode(mode);
        self.run(host, effects)
    }

    pub fn stop(&mut self, host: &mut dyn ProcessHost) -> Vec<HarnessEvent> {
        let effects = self.adapter.stop();
        self.run(host, effects)
    }

    /// The timers due by `now`: grace kills of processes still running,
    /// then start watchdogs, which ask the adapter.
    pub fn tick(&mut self, host: &mut dyn ProcessHost, now: Instant) -> Vec<HarnessEvent> {
        let kills: Vec<ProcessId> = self
            .kill_at
            .iter()
            .filter(|(_, at)| *at <= now)
            .map(|(process, _)| *process)
            .collect();
        self.kill_at.retain(|(_, at)| *at > now);
        for process in kills {
            if self.running.contains_key(&process) {
                host.terminate(process);
            }
        }
        let fired: Vec<u64> = self
            .watchdogs
            .iter()
            .filter(|(_, at)| *at <= now)
            .map(|(generation, _)| *generation)
            .collect();
        self.watchdogs.retain(|(_, at)| *at > now);
        let mut events = Vec::new();
        for generation in fired {
            let effects = self.adapter.start_watchdog_fired(generation);
            events.extend(self.run(host, effects));
        }
        events
    }

    /// One event of the host. An event of a process this driver doesn't
    /// own is ignored. Stdout is split into lines and fed one per call
    /// (HK-408); at an exit the unterminated last line is not flushed
    /// (v2.13 C.6), and the adapter hears the exit code (-1 when killed)
    /// and the trimmed last 500 characters of stderr.
    pub fn handle(&mut self, host: &mut dyn ProcessHost, event: ProcessEvent) -> Vec<HarnessEvent> {
        let mut events = Vec::new();
        match event {
            ProcessEvent::Stdout { process, bytes } => {
                let Some(running) = self.running.get_mut(&process) else {
                    return events;
                };
                let generation = running.generation;
                for line in running.lines.ingest(&bytes) {
                    let effects = self.adapter.stdout_line(generation, &line);
                    events.extend(self.run(host, effects));
                }
            }
            ProcessEvent::Stderr { process, bytes } => {
                if let Some(running) = self.running.get_mut(&process) {
                    running.stderr.extend_from_slice(&bytes);
                    let excess = running.stderr.len().saturating_sub(STDERR_KEPT);
                    running.stderr.drain(..excess);
                }
            }
            ProcessEvent::Exited { process, code } => {
                let Some(running) = self.running.remove(&process) else {
                    return events;
                };
                if self.current == Some(process) {
                    self.current = None;
                }
                self.kill_at.retain(|(killed, _)| *killed != process);
                let effects = self.adapter.terminated(
                    running.generation,
                    code.unwrap_or(-1),
                    &tail(&running.stderr, STDERR_SHOWN_CHARS),
                );
                events.extend(self.run(host, effects));
            }
        }
        events
    }

    /// [`Self::tick`], then every event of the host through
    /// [`Self::handle`]. Only for a host this driver has to itself.
    pub fn poll(&mut self, host: &mut dyn ProcessHost) -> Vec<HarnessEvent> {
        let mut events = self.tick(host, Instant::now());
        for event in host.poll() {
            events.extend(self.handle(host, event));
        }
        events
    }

    /// The executor (v2.13 C): effects in order, a spawn's follow-up
    /// effects nested before the rest.
    fn run(
        &mut self,
        host: &mut dyn ProcessHost,
        effects: Vec<AcpAdapterEffect>,
    ) -> Vec<HarnessEvent> {
        let mut queue: VecDeque<AcpAdapterEffect> = effects.into();
        let mut events = Vec::new();
        while let Some(effect) = queue.pop_front() {
            match effect {
                AcpAdapterEffect::Publish(snapshot) => self.snapshot = snapshot,
                AcpAdapterEffect::Spawn {
                    generation,
                    executable,
                    arguments,
                    project_dir,
                } => {
                    let follow_up =
                        self.spawn(host, generation, &executable, arguments, project_dir);
                    for effect in follow_up.into_iter().rev() {
                        queue.push_front(effect);
                    }
                }
                // A write after the agent stopped reading is skipped, as
                // Swift skips writes once stdin closes; the adapter has
                // nothing to say about it.
                AcpAdapterEffect::WriteStdin(bytes) => {
                    if let Some(process) = self.current {
                        let _ = host.write(process, &bytes);
                    }
                }
                AcpAdapterEffect::CloseStdin => {
                    if let Some(process) = self.current {
                        host.close_stdin(process);
                    }
                }
                AcpAdapterEffect::TerminateAfterGrace { seconds } => {
                    if let Some(process) = self.current {
                        self.kill_at
                            .push((process, Instant::now() + seconds_from(seconds)));
                    }
                }
                AcpAdapterEffect::ArmStartWatchdog {
                    generation,
                    seconds,
                } => self
                    .watchdogs
                    .push((generation, Instant::now() + seconds_from(seconds))),
                AcpAdapterEffect::Emit(event) => events.push(event),
            }
        }
        events
    }

    /// Spawns the agent and returns the adapter's `spawned` or
    /// `spawn_failed` effects.
    fn spawn(
        &mut self,
        host: &mut dyn ProcessHost,
        generation: u64,
        executable: &str,
        arguments: Vec<String>,
        project_dir: String,
    ) -> Vec<AcpAdapterEffect> {
        let program = PathBuf::from(executable);
        let spec = ProcessSpec {
            through_shell: is_batch_file(&program),
            environment: vec![(String::from("PATH"), self.environment.path_for(&program))],
            remove_environment: self.environment.removed(),
            program,
            arguments,
            working_directory: (!project_dir.is_empty()).then(|| project_dir.into()),
        };
        match host.spawn(&spec) {
            Ok(process) => {
                self.running.insert(
                    process,
                    Running {
                        generation,
                        lines: LineBuffer::new(),
                        stderr: Vec::new(),
                    },
                );
                self.current = Some(process);
                self.adapter.spawned(generation)
            }
            Err(error) => self
                .adapter
                .spawn_failed(generation, executable, &error.to_string()),
        }
    }
}

/// A timer's length, kept within a minute and never negative or NaN.
fn seconds_from(seconds: f64) -> Duration {
    Duration::try_from_secs_f64(seconds.clamp(0.0, 60.0)).unwrap_or(Duration::ZERO)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::harness::acp::agents::agent_launch;

    fn launch(agent: &str, custom: &str) -> AgentLaunch {
        agent_launch(agent, custom).unwrap_or_else(|| panic!("{agent}"))
    }

    #[test]
    fn opencode_is_found_in_its_own_folder_first_then_on_the_path() {
        let home = Path::new("/home/me");
        let found = |name: &str| (name == "opencode").then(|| PathBuf::from("/usr/bin/opencode"));
        // Joined as the code joins it, so the separator is this OS's own.
        let installed = home.join(".opencode").join("bin").join("opencode");
        let own = |path: &Path| path == installed;
        assert_eq!(
            agent_command(&launch("opencode", ""), &found, &own, Some(home), false),
            Some(vec![
                installed.to_string_lossy().into_owned(),
                String::from("acp")
            ])
        );
        let none = |_: &Path| false;
        assert_eq!(
            agent_command(&launch("opencode", ""), &found, &none, Some(home), false),
            Some(vec![String::from("/usr/bin/opencode"), String::from("acp")])
        );
        let windows_own = |path: &Path| path.ends_with(".opencode/bin/opencode.exe");
        assert_eq!(
            agent_command(
                &launch("opencode", ""),
                &found,
                &windows_own,
                Some(home),
                true
            )
            .and_then(|command| command.first().cloned())
            .map(|first| first.ends_with("opencode.exe")),
            Some(true),
            "with .exe on Windows"
        );
        let nothing = |_: &str| None;
        assert_eq!(
            agent_command(&launch("opencode", ""), &nothing, &none, Some(home), false),
            None,
            "not found: the session's friendly error"
        );
    }

    #[test]
    fn the_bridges_run_the_npx_the_host_finds() {
        let found = |name: &str| (name == "npx").then(|| PathBuf::from(r"C:\npm\npx.cmd"));
        let none = |_: &Path| false;
        assert_eq!(
            agent_command(&launch("claudeBridge", ""), &found, &none, None, true),
            Some(vec![
                String::from(r"C:\npm\npx.cmd"),
                String::from("-y"),
                String::from("@agentclientprotocol/claude-agent-acp")
            ])
        );
        let nothing = |_: &str| None;
        assert_eq!(
            agent_command(&launch("codexBridge", ""), &nothing, &none, None, true),
            None
        );
    }

    #[test]
    fn a_custom_path_is_used_as_typed_and_a_bare_name_is_looked_up() {
        let found = |name: &str| (name == "agent").then(|| PathBuf::from("/opt/bin/agent"));
        let none = |_: &Path| false;
        assert_eq!(
            agent_command(&launch("custom", "./agent acp"), &found, &none, None, false),
            Some(vec![String::from("./agent"), String::from("acp")])
        );
        assert_eq!(
            agent_command(&launch("custom", "agent acp"), &found, &none, None, false),
            Some(vec![String::from("/opt/bin/agent"), String::from("acp")])
        );
        assert_eq!(
            agent_command(&launch("custom", "other"), &found, &none, None, false),
            Some(vec![String::from("other")]),
            "not found: as typed, so the spawn error names it"
        );
        assert_eq!(
            agent_command(
                &launch("custom", r"C:\tools\agent.exe"),
                &found,
                &none,
                None,
                true
            ),
            Some(vec![String::from(r"C:\tools\agent.exe")]),
            "a backslash is a separator on Windows"
        );
        assert_eq!(agent_launch("custom", "  "), None, "a blank custom command");
    }

    #[test]
    fn the_environment_drops_the_nesting_markers_and_extends_path() {
        let environment = AgentEnvironment {
            inherited_names: [
                "PATH",
                "CLAUDECODE",
                "ClaudeCode",
                "CLAUDE_CODE_SSE_PORT",
                "HOME",
            ]
            .map(String::from)
            .to_vec(),
            path: Some(String::from("/usr/bin")),
            home: None,
            extras: vec![
                PathBuf::from("/usr/local/bin"),
                PathBuf::from("/home/me/.local/bin"),
            ],
            windows: false,
        };
        assert_eq!(
            environment.removed(),
            ["CLAUDECODE", "CLAUDE_CODE_SSE_PORT"]
        );
        assert_eq!(
            environment.path_for(Path::new("/home/me/.nvm/bin/npx")),
            "/usr/bin:/home/me/.nvm/bin:/usr/local/bin:/home/me/.local/bin"
        );
        let windows = AgentEnvironment {
            windows: true,
            ..environment
        };
        assert_eq!(
            windows.removed(),
            ["CLAUDECODE", "ClaudeCode", "CLAUDE_CODE_SSE_PORT"]
        );
        assert_eq!(
            platform_extras(Some(Path::new("/home/me")), None, false),
            [
                PathBuf::from("/usr/local/bin"),
                Path::new("/home/me").join(".local").join("bin")
            ]
        );
        assert_eq!(
            platform_extras(None, Some(Path::new(r"C:\Users\me\AppData\Roaming")), true),
            [Path::new(r"C:\Users\me\AppData\Roaming").join("npm")]
        );
    }
}
