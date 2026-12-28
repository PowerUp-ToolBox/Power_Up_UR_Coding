//! The Claude adapter on top of a process host (DESIGN v2.34): what
//! `ClaudeService` does on macOS, for every other platform. The adapter
//! decides everything (`harness::claude::adapter`); this carries out its
//! effects on a [`ProcessHost`] and feeds back what the process did.

use std::collections::{BTreeMap, VecDeque};
use std::time::{Duration, Instant};

use super::resolve::is_batch_file;
use super::{ProcessEvent, ProcessHost, ProcessId, ProcessSpec};
use crate::harness::claude::adapter::{ClaudeAdapter, ClaudeAdapterEffect, ClaudeSnapshot};
use crate::harness::claude::lines::LineBuffer;
use crate::harness::claude::parse::events_from_line;
use crate::harness::{HarnessConfiguration, HarnessEvent, HarnessState};

/// How much stderr is kept per process (macOS keeps 16 MiB and shows the
/// last 500 characters); only the tail is ever shown.
pub(crate) const STDERR_KEPT: usize = 64 * 1024;
pub(crate) const STDERR_SHOWN_CHARS: usize = 500;

struct Running {
    generation: u64,
    lines: LineBuffer,
    stderr: Vec<u8>,
}

/// The Claude adapter driven over a process host.
pub struct ClaudeDriver {
    adapter: ClaudeAdapter,
    snapshot: ClaudeSnapshot,
    /// Every process still running, the current one included.
    running: BTreeMap<ProcessId, Running>,
    /// The process of the current generation.
    current: Option<ProcessId>,
    kill_at: Vec<(ProcessId, Instant)>,
}

/// The trimmed end of a stderr, at most `chars` characters.
pub(crate) fn tail(stderr: &[u8], chars: usize) -> String {
    let text = String::from_utf8_lossy(stderr);
    let text = text.trim();
    let count = text.chars().count();
    text.chars().skip(count.saturating_sub(chars)).collect()
}

impl ClaudeDriver {
    /// A stopped driver; `request_prefix` makes control request ids unique
    /// (the adapter's own rule).
    pub fn new(request_prefix: String) -> Self {
        let adapter = ClaudeAdapter::new(request_prefix);
        let snapshot = adapter.snapshot();
        ClaudeDriver {
            adapter,
            snapshot,
            running: BTreeMap::new(),
            current: None,
            kill_at: Vec::new(),
        }
    }

    /// What the adapter published last.
    pub fn snapshot(&self) -> &ClaudeSnapshot {
        &self.snapshot
    }

    pub fn is_running(&self) -> bool {
        self.current.is_some() && self.snapshot.state != HarnessState::Stopped
    }

    pub fn start(
        &mut self,
        host: &mut dyn ProcessHost,
        configuration: &HarnessConfiguration,
    ) -> Vec<HarnessEvent> {
        let effects = self.adapter.start(configuration);
        self.run(host, effects)
    }

    pub fn send(&mut self, host: &mut dyn ProcessHost, text: &str) -> Vec<HarnessEvent> {
        let effects = self.adapter.send(text, self.current.is_some());
        self.run(host, effects)
    }

    pub fn set_model(&mut self, host: &mut dyn ProcessHost, model: &str) -> Vec<HarnessEvent> {
        let effects = self.adapter.set_model(model, self.current.is_some());
        self.run(host, effects)
    }

    pub fn set_permission_mode(
        &mut self,
        host: &mut dyn ProcessHost,
        mode: &str,
    ) -> Vec<HarnessEvent> {
        let effects = self
            .adapter
            .set_permission_mode(mode, self.current.is_some());
        self.run(host, effects)
    }

    pub fn interrupt(&mut self, host: &mut dyn ProcessHost) -> Vec<HarnessEvent> {
        let effects = self.adapter.interrupt(self.current.is_some());
        self.run(host, effects)
    }

    pub fn stop(&mut self, host: &mut dyn ProcessHost) -> Vec<HarnessEvent> {
        let effects = self.adapter.stop();
        self.run(host, effects)
    }

    /// Whether `process` is one of this driver's, the current one or one
    /// still shutting down (DESIGN v2.67 E).
    pub fn owns(&self, process: ProcessId) -> bool {
        self.running.contains_key(&process)
    }

    /// Carries out the grace kills due by `now`. The Claude adapter has no
    /// timer of its own, so nothing is reported.
    pub fn tick(&mut self, host: &mut dyn ProcessHost, now: Instant) {
        let due: Vec<ProcessId> = self
            .kill_at
            .iter()
            .filter(|(_, at)| *at <= now)
            .map(|(process, _)| *process)
            .collect();
        self.kill_at.retain(|(_, at)| *at > now);
        for process in due {
            if self.running.contains_key(&process) {
                host.terminate(process);
            }
        }
    }

    /// One event of the host. An event of a process this driver doesn't
    /// own is ignored, so a runtime routes each event by [`Self::owns`].
    pub fn handle(&mut self, host: &mut dyn ProcessHost, event: ProcessEvent) -> Vec<HarnessEvent> {
        let mut events = Vec::new();
        match event {
            ProcessEvent::Stdout { process, bytes } => {
                let Some(running) = self.running.get_mut(&process) else {
                    return events;
                };
                let generation = running.generation;
                let lines = running.lines.ingest(&bytes);
                for line in lines {
                    events.extend(self.feed_line(host, generation, &line));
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
                let Some(mut running) = self.running.remove(&process) else {
                    return events;
                };
                if let Some(line) = running.lines.flush() {
                    events.extend(self.feed_line(host, running.generation, &line));
                }
                if self.current == Some(process) {
                    self.current = None;
                }
                self.kill_at.retain(|(killed, _)| *killed != process);
                let exit_code = code.unwrap_or(-1);
                let effects = self.adapter.terminated(
                    running.generation,
                    exit_code,
                    code == Some(0),
                    &tail(&running.stderr, STDERR_SHOWN_CHARS),
                );
                events.extend(self.run(host, effects));
            }
        }
        events
    }

    /// What the processes did since the last call, and the grace kills
    /// that are due: [`Self::tick`], then every event of the host through
    /// [`Self::handle`]. Only for a host this driver has to itself; with
    /// another driver on the same host, poll the host once and route.
    pub fn poll(&mut self, host: &mut dyn ProcessHost) -> Vec<HarnessEvent> {
        self.tick(host, Instant::now());
        let mut events = Vec::new();
        for event in host.poll() {
            events.extend(self.handle(host, event));
        }
        events
    }

    fn feed_line(
        &mut self,
        host: &mut dyn ProcessHost,
        generation: u64,
        line: &[u8],
    ) -> Vec<HarnessEvent> {
        let mut events = Vec::new();
        for event in events_from_line(line) {
            let effects = self.adapter.stdout_event(generation, event);
            events.extend(self.run(host, effects));
        }
        events
    }

    fn run(
        &mut self,
        host: &mut dyn ProcessHost,
        effects: Vec<ClaudeAdapterEffect>,
    ) -> Vec<HarnessEvent> {
        let mut queue: VecDeque<ClaudeAdapterEffect> = effects.into();
        let mut events = Vec::new();
        while let Some(effect) = queue.pop_front() {
            match effect {
                ClaudeAdapterEffect::Publish(snapshot) => self.snapshot = snapshot,
                ClaudeAdapterEffect::ResolveBinary {
                    generation,
                    binary_path_override,
                } => {
                    let chosen = binary_path_override
                        .map(|path| path.trim().to_owned())
                        .filter(|path| !path.is_empty())
                        .map(std::path::PathBuf::from)
                        .filter(|path| path.is_file())
                        .or_else(|| host.resolve("claude"));
                    let path = chosen.map(|path| path.to_string_lossy().into_owned());
                    queue.extend(self.adapter.binary_resolved(generation, path));
                }
                ClaudeAdapterEffect::Spawn {
                    generation,
                    executable,
                    arguments,
                    project_dir,
                } => {
                    let program = std::path::PathBuf::from(&executable);
                    let spec = ProcessSpec {
                        through_shell: is_batch_file(&program),
                        program,
                        arguments,
                        working_directory: (!project_dir.is_empty()).then(|| project_dir.into()),
                        remove_environment: Vec::new(),
                        environment: Vec::new(),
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
                            queue.extend(self.adapter.spawned(generation));
                        }
                        Err(error) => {
                            queue.extend(self.adapter.spawn_failed(
                                generation,
                                &executable,
                                &error.to_string(),
                            ));
                        }
                    }
                }
                ClaudeAdapterEffect::WriteStdin(bytes) => {
                    let result = match self.current {
                        Some(process) => host.write(process, &bytes),
                        None => Err(super::PlatformError::Failed(String::from("no process"))),
                    };
                    if let Err(error) = result {
                        queue.extend(self.adapter.stdin_write_failed(&error.to_string()));
                    }
                }
                ClaudeAdapterEffect::CloseStdin => {
                    if let Some(process) = self.current {
                        host.close_stdin(process);
                    }
                }
                ClaudeAdapterEffect::TerminateAfterGrace { seconds } => {
                    if let Some(process) = self.current {
                        let grace = Duration::from_secs_f64(seconds.clamp(0.0, 60.0));
                        self.kill_at.push((process, Instant::now() + grace));
                    }
                }
                ClaudeAdapterEffect::Emit(event) => events.push(event),
            }
        }
        events
    }
}
