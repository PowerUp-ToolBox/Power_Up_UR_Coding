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
//! - On Windows each child runs in its own Job Object ([`ProcessTree`],
//!   #287, DESIGN v2.69), so terminating or dropping it ends what it
//!   started too: `cmd.exe` and the `node` under an npm shim. A child that
//!   exits on its own takes what it left running with it once its exit is
//!   reported. Elsewhere only the child itself is ended.

use std::collections::BTreeMap;
use std::io::{Read, Write};
use std::path::{Path, PathBuf};
use std::process::{Child, ChildStdin, Command, Stdio};
#[cfg(windows)]
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{channel, Receiver, Sender};
use std::time::{Duration, Instant};

use powerup_core::platform::acp_driver::{platform_extras, AgentEnvironment};
use powerup_core::platform::resolve::{program_candidates, SearchEnvironment};
use powerup_core::platform::{
    PlatformError, PlatformResult, ProcessEvent, ProcessHost, ProcessId, ProcessSpec,
};

/// After a child exits, how long its pipes may stay open (a grandchild
/// holding them) before the exit is reported anyway. On Windows a
/// terminated child's tree is gone with it, so this is only waited for
/// after a child exits on its own, or when it has no job (DESIGN v2.69 B).
const PIPE_GRACE: Duration = Duration::from_secs(2);

/// Whether the "couldn't group" line was logged: once per process.
#[cfg(windows)]
static WARNED: AtomicBool = AtomicBool::new(false);

/// A child's whole process tree (#287, DESIGN v2.69 A). On Windows it is a
/// Job Object with `JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE`: [`kill`] ends
/// every process in it, and dropping it (or PowerUp quitting) ends what is
/// left. Elsewhere it is empty, and [`kill`] ends only the child, as
/// `Child::kill` does.
///
/// Making it never fails a launch: when the job can't be made or the
/// child can't join it, the tree is empty, the child runs as before, and
/// one line is logged per process.
///
/// [`kill`]: ProcessTree::kill
pub struct ProcessTree {
    #[cfg(windows)]
    job: Option<std::os::windows::io::OwnedHandle>,
}

impl ProcessTree {
    /// The tree of `child`, called right after `spawn`. What the child
    /// starts after this is in the tree too.
    pub fn contain(child: &Child) -> ProcessTree {
        #[cfg(windows)]
        {
            let (tree, warning) = Self::contain_with(child, job::make, &WARNED);
            if let Some(warning) = warning {
                eprintln!("{warning}");
            }
            tree
        }
        #[cfg(not(windows))]
        {
            let _ = child;
            ProcessTree {}
        }
    }

    /// `contain` with the job maker and the log-once flag given (the seam
    /// for the unit test). Returns the line to log, the first time only.
    #[cfg(windows)]
    fn contain_with(
        child: &Child,
        make_job: impl FnOnce(&Child) -> std::io::Result<std::os::windows::io::OwnedHandle>,
        warned: &AtomicBool,
    ) -> (ProcessTree, Option<String>) {
        match make_job(child) {
            Ok(job) => (ProcessTree { job: Some(job) }, None),
            Err(error) => {
                let first = !warned.swap(true, Ordering::Relaxed);
                let warning = first.then(|| {
                    format!(
                        "PowerUp couldn't group a helper's processes ({error}). Stopping it may leave its own helpers running."
                    )
                });
                (ProcessTree { job: None }, warning)
            }
        }
    }

    /// Ends the whole tree: the child and everything in its job, with exit
    /// code 1, the code `Child::kill` gives. With no job, or if ending it
    /// fails, it is `child.kill()`.
    pub fn kill(&self, child: &mut Child) {
        #[cfg(windows)]
        if let Some(job) = &self.job {
            if job::terminate(job) {
                return;
            }
        }
        let _ = child.kill();
    }

    /// Whether a job holds the tree. Always false off Windows.
    pub fn is_grouped(&self) -> bool {
        #[cfg(windows)]
        {
            self.job.is_some()
        }
        #[cfg(not(windows))]
        {
            false
        }
    }
}

#[cfg(windows)]
mod job {
    use std::io;
    use std::os::windows::io::{AsRawHandle, FromRawHandle, OwnedHandle};
    use std::process::Child;

    use windows_sys::Win32::System::JobObjects::{
        AssignProcessToJobObject, CreateJobObjectW, JobObjectExtendedLimitInformation,
        SetInformationJobObject, TerminateJobObject, JOBOBJECT_EXTENDED_LIMIT_INFORMATION,
        JOB_OBJECT_LIMIT_BREAKAWAY_OK, JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE,
    };

    /// A fresh job that ends its processes when its last handle closes,
    /// with `child` in it.
    pub(super) fn make(child: &Child) -> io::Result<OwnedHandle> {
        // SAFETY: no security attributes (so the handle isn't inherited)
        // and no name; the result is checked before use.
        let raw = unsafe { CreateJobObjectW(std::ptr::null(), std::ptr::null()) };
        if raw.is_null() {
            return Err(io::Error::last_os_error());
        }
        // SAFETY: a handle just made and owned here alone; OwnedHandle
        // closes it once.
        let job = unsafe { OwnedHandle::from_raw_handle(raw) };
        let mut limits = JOBOBJECT_EXTENDED_LIMIT_INFORMATION::default();
        limits.BasicLimitInformation.LimitFlags =
            JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE | JOB_OBJECT_LIMIT_BREAKAWAY_OK;
        let size = u32::try_from(std::mem::size_of_val(&limits)).unwrap_or(u32::MAX);
        // SAFETY: the job is open; the struct is the class's own and lives
        // across the call.
        let set = unsafe {
            SetInformationJobObject(
                job.as_raw_handle(),
                JobObjectExtendedLimitInformation,
                std::ptr::from_ref(&limits).cast(),
                size,
            )
        };
        if set == 0 {
            return Err(io::Error::last_os_error());
        }
        // SAFETY: both handles are open: the job here, the process for as
        // long as `child` lives.
        let assigned =
            unsafe { AssignProcessToJobObject(job.as_raw_handle(), child.as_raw_handle()) };
        if assigned == 0 {
            return Err(io::Error::last_os_error());
        }
        Ok(job)
    }

    /// Ends every process in `job`; false if Windows refused.
    pub(super) fn terminate(job: &OwnedHandle) -> bool {
        // SAFETY: the job handle is open for as long as `job` lives.
        unsafe { TerminateJobObject(job.as_raw_handle(), 1) != 0 }
    }
}

enum Output {
    Stdout(ProcessId, Vec<u8>),
    Stderr(ProcessId, Vec<u8>),
    Drained(ProcessId),
}

struct Entry {
    child: Child,
    /// Dropped with the Entry, which ends what the child left running.
    tree: ProcessTree,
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
        let tree = ProcessTree::contain(&child);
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
                tree,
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
            entry.tree.kill(&mut entry.child);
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
            // Dropping the Entry drops its tree (DESIGN v2.69 B).
            self.children.remove(&process);
            events.push(ProcessEvent::Exited { process, code });
        }
        events
    }
}

impl Drop for StdProcesses {
    fn drop(&mut self) {
        for entry in self.children.values_mut() {
            entry.tree.kill(&mut entry.child);
        }
    }
}

#[cfg(all(test, windows))]
mod tests {
    use super::*;

    /// A real program that starts no helper and runs for about 30 s.
    fn sleeper() -> Child {
        Command::new("ping")
            .args(["-n", "30", "127.0.0.1"])
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .spawn()
            .unwrap_or_else(|error| panic!("ping: {error}"))
    }

    fn exit_code(child: &mut Child) -> Option<i32> {
        child
            .wait()
            .unwrap_or_else(|error| panic!("{error}"))
            .code()
    }

    #[test]
    fn a_failed_job_never_fails_the_launch_and_warns_once() {
        // Its own flag, so no other test's job decides what is logged.
        let warned = AtomicBool::new(false);
        let refused = |_: &Child| Err(std::io::Error::from_raw_os_error(5));
        let mut first = sleeper();
        let (tree, warning) = ProcessTree::contain_with(&first, refused, &warned);
        assert!(!tree.is_grouped());
        let warning = warning.unwrap_or_else(|| panic!("the first failure is logged"));
        assert!(
            warning.starts_with("PowerUp couldn't group a helper's processes ("),
            "{warning}"
        );
        let mut second = sleeper();
        let (other, warning) = ProcessTree::contain_with(&second, refused, &warned);
        assert_eq!(warning, None, "logged once");
        assert!(matches!(first.try_wait(), Ok(None)), "the child still runs");
        tree.kill(&mut first);
        other.kill(&mut second);
        assert_eq!(exit_code(&mut first), Some(1), "Child::kill's code");
        assert_eq!(exit_code(&mut second), Some(1));
    }

    #[test]
    fn a_job_groups_the_child_and_ends_it_with_code_one() {
        let warned = AtomicBool::new(false);
        let mut child = sleeper();
        let (tree, warning) = ProcessTree::contain_with(&child, job::make, &warned);
        assert!(
            tree.is_grouped(),
            "no Job Object on this machine: {warning:?}"
        );
        assert_eq!(warning, None);
        tree.kill(&mut child);
        assert_eq!(exit_code(&mut child), Some(1), "as Child::kill gives");
    }
}
