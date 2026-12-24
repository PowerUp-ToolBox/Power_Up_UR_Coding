//! A child's whole process tree ends with it on Windows (#287, DESIGN
//! v2.69 E). The process host starts an npm-style `tree.cmd` shim, found
//! on a PATH that holds only a sandbox folder with a space in its name, so
//! its child is `cmd.exe`; the shim runs a Python fake, which starts a
//! sleeping Python of its own. Terminating the child, dropping the host,
//! or the child exiting on its own ends both Pythons, through the child's
//! Job Object.
//!
//! Windows only (elsewhere the host ends only the child), and never a
//! real `claude`, agent or npx.

#[cfg(windows)]
mod windows {
    use std::os::windows::io::{AsRawHandle, FromRawHandle, OwnedHandle};
    use std::path::{Path, PathBuf};
    use std::process::{Child, Command, Stdio};
    use std::time::{Duration, Instant};

    use powerup_core::platform::resolve::SearchEnvironment;
    use powerup_core::platform::{ProcessEvent, ProcessHost, ProcessId, ProcessSpec};
    use powerup_platform_windows::{ProcessTree, StdProcesses};
    use windows_sys::Win32::Foundation::WAIT_OBJECT_0;
    use windows_sys::Win32::System::JobObjects::IsProcessInJob;
    use windows_sys::Win32::System::Threading::{
        OpenProcess, WaitForSingleObject, PROCESS_SYNCHRONIZE,
    };

    /// How long a killed tree may take to be gone: a job's kill finishes
    /// asynchronously.
    const GONE_WITHIN: Duration = Duration::from_secs(5);

    struct Sandbox(PathBuf);

    impl Drop for Sandbox {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self.0);
        }
    }

    fn python() -> Option<&'static str> {
        ["python3", "python"].into_iter().find(|name| {
            Command::new(name)
                .arg("--version")
                .output()
                .is_ok_and(|output| output.status.success())
        })
    }

    /// The sandbox with `tree.cmd` beside the fake, and a host that finds
    /// only it. `None` without Python (never on CI).
    fn setup(name: &str) -> Option<(Sandbox, StdProcesses, PathBuf)> {
        let Some(python) = python() else {
            assert!(std::env::var_os("CI").is_none(), "CI has Python");
            eprintln!("skipped: no Python for the fake");
            return None;
        };
        assert_jobs_work(python);
        let nanos = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map_or(0, |since| since.as_nanos());
        let sandbox = Sandbox(std::env::temp_dir().join(format!(
            "powerup-tree-{name}-{}-{nanos}",
            std::process::id()
        )));
        let folder = sandbox.0.join("bin with space");
        std::fs::create_dir_all(&folder).unwrap_or_else(|e| panic!("{e}"));
        let source = concat!(env!("CARGO_MANIFEST_DIR"), "/tests/support/fake_tree.py");
        let body = std::fs::read_to_string(source).unwrap_or_else(|e| panic!("{e}"));
        std::fs::write(folder.join("fake_tree.py"), body).unwrap_or_else(|e| panic!("{e}"));
        std::fs::write(
            folder.join("tree.cmd"),
            format!("@{python} \"%~dp0fake_tree.py\" %*\r\n"),
        )
        .unwrap_or_else(|e| panic!("{e}"));
        let environment = SearchEnvironment {
            path: vec![folder],
            pathext: None,
            home: None,
            appdata: None,
        };
        let host = StdProcesses::with_environment(environment, true);
        let shim = host
            .resolve("tree")
            .unwrap_or_else(|| panic!("the shim is on PATH"));
        assert!(shim.ends_with("tree.cmd"), "{shim:?}");
        Some((sandbox, host, shim))
    }

    /// Fails with a clear message when this machine gives a child no Job
    /// Object (for example, a runner whose own job refuses another one),
    /// so that is never mistaken for a tree that survived.
    fn assert_jobs_work(python: &str) {
        let mut child = Command::new(python)
            .args(["-c", "import time; time.sleep(30)"])
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .spawn()
            .unwrap_or_else(|e| panic!("{e}"));
        let tree = ProcessTree::contain(&child);
        let grouped = tree.is_grouped() && in_a_job(&child);
        tree.kill(&mut child);
        let _ = child.wait();
        assert!(
            grouped,
            "no Job Object on this runner: ProcessTree fell back to Child::kill (see the logged line), so the tree checks can't run"
        );
    }

    fn in_a_job(child: &Child) -> bool {
        let mut result = 0;
        // SAFETY: the process handle is open while `child` lives; a null
        // job asks about any job.
        let ok =
            unsafe { IsProcessInJob(child.as_raw_handle(), std::ptr::null_mut(), &mut result) };
        ok != 0 && result != 0
    }

    fn spawn(host: &mut StdProcesses, shim: &Path, mode: &str, pidfile: &Path) -> ProcessId {
        host.spawn(&ProcessSpec {
            program: shim.to_path_buf(),
            arguments: vec![mode.to_owned(), pidfile.to_string_lossy().into_owned()],
            working_directory: None,
            remove_environment: Vec::new(),
            environment: Vec::new(),
            through_shell: true,
        })
        .unwrap_or_else(|e| panic!("{e:?}"))
    }

    /// A process found by PID and held open, so a reused PID can't pass
    /// for it.
    struct Held {
        pid: u32,
        handle: OwnedHandle,
    }

    impl Held {
        fn open(pid: u32) -> Held {
            // SAFETY: plain arguments; the result is checked.
            let raw = unsafe { OpenProcess(PROCESS_SYNCHRONIZE, 0, pid) };
            assert!(
                !raw.is_null(),
                "process {pid} is running when its PID is read"
            );
            // SAFETY: a handle just opened and owned here alone.
            let handle = unsafe { OwnedHandle::from_raw_handle(raw) };
            Held { pid, handle }
        }

        fn gone_within(&self, limit: Duration) -> bool {
            let millis = u32::try_from(limit.as_millis()).unwrap_or(u32::MAX);
            // SAFETY: the handle is open for as long as `self` lives.
            unsafe { WaitForSingleObject(self.handle.as_raw_handle(), millis) == WAIT_OBJECT_0 }
        }
    }

    /// Polls `host` (so its pipes drain) until the fake has written both
    /// PIDs, then holds both processes: the Python under `cmd.exe` and the
    /// sleeper it started.
    fn held_pids(
        host: &mut StdProcesses,
        pidfile: &Path,
        seen: &mut Vec<ProcessEvent>,
    ) -> [Held; 2] {
        let deadline = Instant::now() + Duration::from_secs(20);
        loop {
            seen.extend(host.poll());
            if let Ok(text) = std::fs::read_to_string(pidfile) {
                let pids: Vec<u32> = text
                    .split_whitespace()
                    .filter_map(|pid| pid.parse().ok())
                    .collect();
                if let [own, sleeper] = pids[..] {
                    return [Held::open(own), Held::open(sleeper)];
                }
            }
            assert!(
                Instant::now() < deadline,
                "no PIDs; events so far: {seen:?}"
            );
            std::thread::sleep(Duration::from_millis(20));
        }
    }

    fn exited(
        host: &mut StdProcesses,
        process: ProcessId,
        within: Duration,
        seen: &mut Vec<ProcessEvent>,
    ) -> Option<i32> {
        let deadline = Instant::now() + within;
        loop {
            for event in host.poll() {
                if let ProcessEvent::Exited { process: id, code } = event {
                    if id == process {
                        return code;
                    }
                }
                seen.push(event);
            }
            assert!(
                Instant::now() < deadline,
                "no exit within {within:?}; events so far: {seen:?}"
            );
            std::thread::sleep(Duration::from_millis(10));
        }
    }

    fn assert_gone(held: &[Held]) {
        for process in held {
            assert!(
                process.gone_within(GONE_WITHIN),
                "process {} outlived its tree",
                process.pid
            );
        }
    }

    #[test]
    fn terminate_ends_the_whole_tree_of_a_cmd_shim() {
        let Some((sandbox, mut host, shim)) = setup("terminate") else {
            return;
        };
        let pidfile = sandbox.0.join("pids.txt");
        let process = spawn(&mut host, &shim, "hold", &pidfile);
        let mut seen = Vec::new();
        let held = held_pids(&mut host, &pidfile, &mut seen);
        host.terminate(process);
        // The whole tree is gone, so its pipes close at once: well inside
        // the 2 s grace a held pipe would get.
        let code = exited(&mut host, process, Duration::from_millis(1500), &mut seen);
        assert_eq!(code, Some(1), "Child::kill's exit code, as before");
        assert_gone(&held);
    }

    #[test]
    fn dropping_the_host_ends_every_tree() {
        let Some((sandbox, mut host, shim)) = setup("drop") else {
            return;
        };
        let first = sandbox.0.join("first.txt");
        let second = sandbox.0.join("second.txt");
        spawn(&mut host, &shim, "hold", &first);
        spawn(&mut host, &shim, "hold", &second);
        let mut seen = Vec::new();
        let mut held: Vec<Held> = held_pids(&mut host, &first, &mut seen).into();
        held.extend(held_pids(&mut host, &second, &mut seen));
        drop(host);
        assert_gone(&held);
    }

    #[test]
    fn a_child_that_exits_takes_its_leftover_helpers_with_it() {
        let Some((sandbox, mut host, shim)) = setup("orphan") else {
            return;
        };
        let pidfile = sandbox.0.join("pids.txt");
        let process = spawn(&mut host, &shim, "orphan", &pidfile);
        let mut seen = Vec::new();
        let [own, sleeper] = held_pids(&mut host, &pidfile, &mut seen);
        let go = sandbox.0.join("pids.txt.go");
        std::fs::write(&go, "").unwrap_or_else(|e| panic!("{e}"));
        let code = exited(&mut host, process, Duration::from_secs(20), &mut seen);
        assert_eq!(code, Some(0), "it exited on its own");
        assert_gone(&[own, sleeper]);
    }
}
