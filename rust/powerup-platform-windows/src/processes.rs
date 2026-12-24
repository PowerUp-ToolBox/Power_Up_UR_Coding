//! The process host (#168, DESIGN v2.34): the harness's child processes
//! with `std::process`, portable, so the same host runs the end-to-end
//! test on every OS.
//!
//! - Resolution is the core's rule (`platform::resolve`): PATH with every
//!   PATHEXT extension on Windows (never the current folder), then the
//!   native installer, npm's global shim and the local install.
//! - npm's shims are batch files. `std` runs those through `cmd.exe` with
//!   its own argument escaping (the Rust 1.77.2 fix for batch files), so
//!   nothing is quoted by hand here.
//! - Stdout and stderr are drained by one thread each, so neither pipe
//!   fills, and a process's exit is reported after both are drained, so
//!   its last lines always come first.
//! - Rust ignores SIGPIPE, so a write to a gone child is an error, never a
//!   signal.
//! - A spec's `remove_environment` names leave the inherited environment
//!   before its `environment` is added (DESIGN v2.67 A); on Windows `std`
//!   matches them in any casing.

use std::collections::BTreeMap;
use std::io::{Read, Write};
use std::path::{Path, PathBuf};
use std::process::{Child, ChildStdin, Command, Stdio};
use std::sync::mpsc::{channel, Receiver, Sender};
use std::time::{Duration, Instant};

use powerup_core::platform::acp_driver::{platform_extras, AgentEnvironment};
use powerup_core::platform::resolve::{program_candidates, SearchEnvironment};
use powerup_core::platform::{
    PlatformError, PlatformResult, ProcessEvent, ProcessHost, ProcessId, ProcessSpec,
};

/// After a child exits, how long its pipes may stay open (a grandchild
/// holding them) before the exit is reported anyway.
const PIPE_GRACE: Duration = Duration::from_secs(2);

enum Output {
    Stdout(ProcessId, Vec<u8>),
    Stderr(ProcessId, Vec<u8>),
    Drained(ProcessId),
}

struct Entry {
    child: Child,
    stdin: Option<ChildStdin>,
    open_pipes: u8,
    exited: Option<(Option<i32>, Instant)>,
}

/// Child processes with pipes.
pub struct StdProcesses {
    environment: SearchEnvironment,
    windows: bool,
    children: BTreeMap<ProcessId, Entry>,
    next: ProcessId,
    output: Receiver<Output>,
    sender: Sender<Output>,
}

impl Default for StdProcesses {
    fn default() -> Self {
        Self::new()
    }
}

/// This process's search environment.
pub fn current_environment() -> SearchEnvironment {
    let windows = cfg!(windows);
    SearchEnvironment {
        path: std::env::var_os("PATH")
            .map(|path| {
                std::env::split_paths(&path)
                    .filter(|folder| folder.is_absolute())
                    .collect()
            })
            .unwrap_or_default(),
        pathext: std::env::var("PATHEXT").ok(),
        home: std::env::var_os(if windows { "USERPROFILE" } else { "HOME" }).map(PathBuf::from),
        appdata: std::env::var_os("APPDATA").map(PathBuf::from),
    }
}

/// What this process's ACP agents' environment is built from (DESIGN
/// v2.67 B): the names it inherited, its PATH, its home folder and the
/// platform's install folders.
pub fn current_agent_environment() -> AgentEnvironment {
    let windows = cfg!(windows);
    let home = std::env::var_os(if windows { "USERPROFILE" } else { "HOME" }).map(PathBuf::from);
    let appdata = std::env::var_os("APPDATA").map(PathBuf::from);
    AgentEnvironment {
        inherited_names: std::env::vars_os()
            .filter_map(|(name, _)| name.into_string().ok())
            .collect(),
        path: std::env::var("PATH").ok(),
        extras: platform_extras(home.as_deref(), appdata.as_deref(), windows),
        home,
        windows,
    }
}

/// Whether `path` is a file this host could run: on Unix it must also be
/// executable.
pub fn runnable(path: &Path) -> bool {
    if !path.is_file() {
        return false;
    }
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        path.metadata()
            .is_ok_and(|metadata| metadata.permissions().mode() & 0o111 != 0)
    }
    #[cfg(not(unix))]
    {
        true
    }
}

fn drain(
    mut pipe: impl Read + Send + 'static,
    process: ProcessId,
    sender: Sender<Output>,
    stdout: bool,
) {
    std::thread::spawn(move || {
        let mut buffer = [0u8; 16 * 1024];
        loop {
            match pipe.read(&mut buffer) {
                Ok(0) | Err(_) => break,
                Ok(read) => {
                    let bytes = buffer[..read].to_vec();
                    let message = if stdout {
                        Output::Stdout(process, bytes)
                    } else {
                        Output::Stderr(process, bytes)
                    };
                    if sender.send(message).is_err() {
                        return;
                    }
                }
            }
        }
        let _ = sender.send(Output::Drained(process));
    });
}

impl StdProcesses {
    pub fn new() -> Self {
        Self::with_environment(current_environment(), cfg!(windows))
    }

    /// A host that resolves with `environment` (tests).
    pub fn with_environment(environment: SearchEnvironment, windows: bool) -> Self {
        let (sender, output) = channel();
        StdProcesses {
            environment,
            windows,
            children: BTreeMap::new(),
            next: 0,
            output,
            sender,
        }
    }
}

impl ProcessHost for StdProcesses {
    fn resolve(&self, program: &str) -> Option<PathBuf> {
        program_candidates(program, &self.environment, self.windows)
            .into_iter()
            .find(|candidate| runnable(candidate))
    }

    fn spawn(&mut self, spec: &ProcessSpec) -> PlatformResult<ProcessId> {
        let mut command = Command::new(&spec.program);
        // Removed first, then added (DESIGN v2.67 A). `std` compares names
        // without case on Windows, so `ClaudeCode` goes with `CLAUDECODE`.
        for name in &spec.remove_environment {
            command.env_remove(name);
        }
        command
            .args(&spec.arguments)
            .envs(spec.environment.iter().map(|(name, value)| (name, value)))
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped());
        if let Some(folder) = &spec.working_directory {
            command.current_dir(folder);
        }
        #[cfg(windows)]
        {
            use std::os::windows::process::CommandExt;
            const CREATE_NO_WINDOW: u32 = 0x0800_0000;
            command.creation_flags(CREATE_NO_WINDOW);
        }
        let mut child = command.spawn().map_err(|error| {
            PlatformError::Failed(format!(
                "Couldn't start {}: {error}",
                spec.program.display()
            ))
        })?;
        self.next += 1;
        let process = self.next;
        let mut open_pipes = 0;
        if let Some(stdout) = child.stdout.take() {
            drain(stdout, process, self.sender.clone(), true);
            open_pipes += 1;
        }
        if let Some(stderr) = child.stderr.take() {
            drain(stderr, process, self.sender.clone(), false);
            open_pipes += 1;
        }
        let stdin = child.stdin.take();
        self.children.insert(
            process,
            Entry {
                child,
                stdin,
                open_pipes,
                exited: None,
            },
        );
        Ok(process)
    }

    fn write(&mut self, process: ProcessId, bytes: &[u8]) -> PlatformResult<()> {
        let stdin = self
            .children
            .get_mut(&process)
            .and_then(|entry| entry.stdin.as_mut())
            .ok_or_else(|| PlatformError::Failed(String::from("The process isn't running.")))?;
        stdin
            .write_all(bytes)
            .and_then(|()| stdin.flush())
            .map_err(|error| {
                PlatformError::Failed(format!("The process stopped reading its input ({error})."))
            })
    }

    fn close_stdin(&mut self, process: ProcessId) {
        if let Some(entry) = self.children.get_mut(&process) {
            entry.stdin = None;
        }
    }

    fn terminate(&mut self, process: ProcessId) {
        if let Some(entry) = self.children.get_mut(&process) {
            let _ = entry.child.kill();
        }
    }

    fn poll(&mut self) -> Vec<ProcessEvent> {
        let mut events = Vec::new();
        while let Ok(output) = self.output.try_recv() {
            match output {
                Output::Stdout(process, bytes) => {
                    events.push(ProcessEvent::Stdout { process, bytes })
                }
                Output::Stderr(process, bytes) => {
                    events.push(ProcessEvent::Stderr { process, bytes })
                }
                Output::Drained(process) => {
                    if let Some(entry) = self.children.get_mut(&process) {
                        entry.open_pipes = entry.open_pipes.saturating_sub(1);
                    }
                }
            }
        }
        let now = Instant::now();
        let mut finished = Vec::new();
        for (process, entry) in &mut self.children {
            if entry.exited.is_none() {
                if let Ok(Some(status)) = entry.child.try_wait() {
                    entry.exited = Some((status.code(), now));
                    entry.stdin = None;
                }
            }
            if let Some((code, at)) = entry.exited {
                if entry.open_pipes == 0 || now.duration_since(at) >= PIPE_GRACE {
                    finished.push((*process, code));
                }
            }
        }
        for (process, code) in finished {
            self.children.remove(&process);
            events.push(ProcessEvent::Exited { process, code });
        }
        events
    }
}

impl Drop for StdProcesses {
    fn drop(&mut self) {
        for entry in self.children.values_mut() {
            let _ = entry.child.kill();
        }
    }
}
