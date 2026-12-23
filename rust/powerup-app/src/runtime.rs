//! The app's runtime (DESIGN v2.37): the core's session rules
//! (`SessionMachine`) driving the Claude adapter over a process host, with
//! the transcript and the header state the window shows. This is
//! AppState's `execute` for the Tauri app: each effect is carried out in
//! order, and an effect that makes the adapter report events at once feeds
//! them back into the session, whose effects run before the rest.
//!
//! Generic over the process host, so the IPC tests drive it with the
//! core's `MockProcesses` and the app with the real one.

use powerup_core::config::AppConfig;
use powerup_core::harness::{HarnessEvent, HarnessKind, HarnessState};
use powerup_core::intent::Intent;
use powerup_core::platform::claude_driver::ClaudeDriver;
use powerup_core::platform::voice::{capture_outcome, CaptureOutcome, CAPTURE_RATE};
use powerup_core::platform::{AudioDevice, AudioInput, PlatformError, PlatformResult, ProcessHost};
use powerup_core::session::{
    ConfigChange, HarnessSnapshot, PendingPermission, SessionContext, SessionEffect,
    SessionMachine, SessionSettings, TranscriptKind,
};
use powerup_core::status::{derived_is_working, derived_status, model_chip_label};
use powerup_core::transcript::TranscriptEntry;

use crate::ipc::{
    intent_from_command, Snapshot, UiCommand, UiController, UiEntry, UiEvent, UiPermission,
    UiStatus, UiVoice, VoiceMode,
};
use crate::store::{new_uuid, Store};

/// The window keeps at most this many bubbles (the macOS app's limit).
pub const MAX_ENTRIES: usize = 800;

/// The bubble that marks where a restored history ends (not stored).
pub const RESTORED_MARKER: &str = "Earlier conversation restored — New Session starts clean.";

/// Seconds between 1970 and Foundation's reference date, the session's
/// clock.
const SECONDS_FROM_1970_TO_2001: f64 = 978_307_200.0;

fn seconds_since_1970() -> f64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0.0, |since| since.as_secs_f64())
}

/// The session's settings, read from the config at every call (HK-165).
pub fn session_settings(config: &AppConfig) -> SessionSettings {
    SessionSettings {
        harness_kind: config.harness_kind.clone(),
        acp_agent: config.acp_agent.clone(),
        acp_custom_command: config.acp_custom_command.clone(),
        control_mode: config.control_mode.clone(),
        model: config.model.clone(),
        model_cycle: config.model_cycle.clone(),
        effort: config.effort.clone(),
        permission_mode: config.permission_mode.clone(),
        project_dir: config.project_dir.clone(),
        last_session_id: config.last_session_id.clone(),
        session_ids_by_project: config.session_ids_by_project.clone(),
        recent_project_dirs: config.recent_project_dirs.clone(),
        claude_path: config.claude_path.clone(),
        remote_auto_submit: config.remote_auto_submit,
    }
}

/// One config change, as AppState applies it.
pub fn apply_change(config: &mut AppConfig, change: ConfigChange) {
    match change {
        ConfigChange::Model(value) => config.model = value,
        ConfigChange::Effort(value) => config.effort = value,
        ConfigChange::PermissionMode(value) => config.permission_mode = value,
        ConfigChange::ControlMode(value) => config.control_mode = value,
        ConfigChange::ProjectDir(path) => config.project_dir = Some(path),
        ConfigChange::LastSessionId(id) => config.last_session_id = id,
        ConfigChange::ProjectSessionId {
            project_dir,
            session_id,
        } => match session_id {
            Some(id) => {
                config.session_ids_by_project.insert(project_dir, id);
            }
            None => {
                config.session_ids_by_project.remove(&project_dir);
            }
        },
        ConfigChange::RecentProjectDirs(paths) => config.recent_project_dirs = paths,
    }
}

fn harness_state_name(state: HarnessState) -> &'static str {
    match state {
        HarnessState::Stopped => "stopped",
        HarnessState::Starting => "starting",
        HarnessState::Ready => "ready",
        HarnessState::Working => "working",
    }
}

/// A finished capture for the recognizer, which runs off the runtime's
/// lock (it takes seconds); its answer comes back through
/// [`Runtime::transcribed`].
#[derive(Debug, Clone, PartialEq)]
pub struct TranscribeJob {
    pub mode: VoiceMode,
    pub samples: Vec<f32>,
    pub sample_rate: u32,
    /// The Voice setting's locale, as the recognizer takes it.
    pub locale: String,
}

/// No microphone: every start says so.
#[derive(Debug, Default)]
pub struct NoAudio;

impl AudioInput for NoAudio {
    fn devices(&self) -> PlatformResult<Vec<AudioDevice>> {
        Ok(Vec::new())
    }
    fn start(&mut self, _device_uid: Option<&str>, _sample_rate: u32) -> PlatformResult<()> {
        Err(PlatformError::Unsupported(String::from(
            "there is no microphone support on this system yet",
        )))
    }
    fn stop(&mut self) -> Vec<f32> {
        Vec::new()
    }
}

/// The session, the Claude driver, the microphone and what the window shows.
pub struct Runtime<P: ProcessHost, A: AudioInput = NoAudio> {
    pub host: P,
    pub audio: A,
    voice: UiVoice,
    job: Option<TranscribeJob>,
    config: AppConfig,
    /// `None`: nothing is read or written on disk (tests).
    store: Option<Store>,
    session: SessionMachine,
    driver: ClaudeDriver,
    entries: Vec<UiEntry>,
    live: String,
    pending: Option<PendingPermission>,
    last_reply: String,
    /// The project folder whose transcript new entries go to.
    transcript_project: Option<String>,
    effort_restart_due: bool,
    last_status: Option<UiStatus>,
}

impl<P: ProcessHost> Runtime<P, NoAudio> {
    /// A runtime without a microphone.
    pub fn new(host: P, config: AppConfig, store: Option<Store>) -> Self {
        Runtime::with_audio(host, NoAudio, config, store)
    }
}

impl<P: ProcessHost, A: AudioInput> Runtime<P, A> {
    pub fn with_audio(host: P, audio: A, config: AppConfig, store: Option<Store>) -> Self {
        let session = SessionMachine::new(&session_settings(&config));
        Runtime {
            host,
            audio,
            voice: UiVoice::default(),
            job: None,
            config,
            store,
            session,
            driver: ClaudeDriver::new(format!("powerup-app-{}", std::process::id())),
            entries: Vec::new(),
            live: String::new(),
            pending: None,
            last_reply: String::new(),
            transcript_project: None,
            effort_restart_due: false,
            last_status: None,
        }
    }

    pub fn config(&self) -> &AppConfig {
        &self.config
    }

    pub fn last_reply(&self) -> &str {
        &self.last_reply
    }

    fn context(&self) -> SessionContext {
        let claude = self.driver.snapshot();
        SessionContext {
            settings: session_settings(&self.config),
            claude: HarnessSnapshot {
                state: claude.state,
                session_id: claude.session_id.clone(),
                model_name: claude.model_name.clone(),
                supports_effort: true,
            },
            acp: None,
            acp_agent_command: None,
            now: seconds_since_1970() - SECONDS_FROM_1970_TO_2001,
        }
    }

    /// App launch: the project's history, then the session if one can
    /// start (AppState's order).
    pub fn launch(&mut self) -> Vec<UiEvent> {
        let mut out = Vec::new();
        if let Some(project) = self.config.project_dir.clone() {
            self.show_project(&project, true, &mut out);
        }
        let effects = self.session.start_session_if_needed(&self.context());
        self.carry_out(effects, &mut out);
        self.finish(&mut out);
        out
    }

    /// One command from the web view.
    pub fn command(&mut self, command: UiCommand) -> Vec<UiEvent> {
        let mut out = Vec::new();
        let effects = match command {
            UiCommand::Intent { name, text } => match intent_from_command(&name, text.as_deref()) {
                Some(intent) => self.session.handle_intent(&self.context(), &intent),
                None => Vec::new(),
            },
            UiCommand::AnswerPermission { allow } => self
                .session
                .answer_pending_permission(&self.context(), allow),
            UiCommand::ToggleVoice { mode } => self.toggle_voice(mode, &mut out),
            UiCommand::AdoptProject { path } => match placed_folder(&path) {
                Some(path) => self.session.adopt_project(&self.context(), &path, true),
                None => {
                    self.append(
                        TranscriptKind::Error,
                        &format!("{path} isn't a folder PowerUp can open."),
                        &mut out,
                    );
                    Vec::new()
                }
            },
        };
        self.carry_out(effects, &mut out);
        self.finish(&mut out);
        out
    }

    /// The capture that just ended, for the recognizer; taken once.
    pub fn take_job(&mut self) -> Option<TranscribeJob> {
        self.job.take()
    }

    /// Where input can go: a project folder, or remote mode (macOS
    /// `canAcceptInput`).
    pub fn can_accept_input(&self) -> bool {
        self.config.project_dir.is_some() || self.config.control_mode == "remote"
    }

    /// Start a capture, or stop the running one whatever its mode. The
    /// session sees the begin and end intents (they disarm a pending
    /// Confirm); the capture itself is the platform's.
    fn toggle_voice(&mut self, mode: VoiceMode, out: &mut Vec<UiEvent>) -> Vec<SessionEffect> {
        if let Some(running) = self.voice.mode {
            let effects = self
                .session
                .handle_intent(&self.context(), &Intent::EndVoiceCapture);
            let samples = self.audio.stop();
            self.voice = UiVoice {
                mode: None,
                transcribing: true,
            };
            self.job = Some(TranscribeJob {
                mode: running,
                samples,
                sample_rate: CAPTURE_RATE,
                locale: self.config.locale_id.clone(),
            });
            out.push(UiEvent::Voice { voice: self.voice });
            return effects;
        }
        if !self.can_accept_input() || self.voice.transcribing {
            return Vec::new();
        }
        let effects = self
            .session
            .handle_intent(&self.context(), &Intent::BeginVoiceCapture(mode.core()));
        match self
            .audio
            .start(self.config.audio_input_uid.as_deref(), CAPTURE_RATE)
        {
            Ok(()) => {
                self.voice = UiVoice {
                    mode: Some(mode),
                    transcribing: false,
                };
                out.push(UiEvent::Voice { voice: self.voice });
            }
            Err(error) => {
                let message = format!("Couldn't start the microphone: {error}");
                self.append(TranscriptKind::Error, &message, out);
            }
        }
        effects
    }

    /// The recognizer's answer for a capture. Words in draft mode go to
    /// the prompt box, in send mode to the session; nothing heard is the
    /// error haptic and nothing else (DESIGN v2.35).
    pub fn transcribed(&mut self, mode: VoiceMode, result: Result<String, String>) -> Vec<UiEvent> {
        let mut out = Vec::new();
        self.voice.transcribing = false;
        out.push(UiEvent::Voice { voice: self.voice });
        match result {
            Err(error) => self.append(TranscriptKind::Error, &error, &mut out),
            Ok(text) => match (capture_outcome(Some(&text)), mode) {
                (CaptureOutcome::Send(text), VoiceMode::Draft) => {
                    out.push(UiEvent::Dictated { text })
                }
                (CaptureOutcome::Send(text), VoiceMode::Send) => {
                    let effects = self
                        .session
                        .handle_intent(&self.context(), &Intent::SendPrompt(text));
                    self.carry_out(effects, &mut out);
                }
                (CaptureOutcome::NothingHeard, _) => {
                    self.carry_out(vec![SessionEffect::ErrorHaptic], &mut out)
                }
            },
        }
        self.finish(&mut out);
        out
    }

    /// What the harness did since the last call.
    pub fn poll(&mut self) -> Vec<UiEvent> {
        let mut out = Vec::new();
        let events = self.driver.poll(&mut self.host);
        self.feed(events, &mut out);
        self.finish(&mut out);
        out
    }

    /// One event from the harness, delivered as `poll` delivers the
    /// driver's. The ACP adapter's events will come this way; today it is
    /// how the tests reach a permission request, which the Claude adapter
    /// never emits.
    pub fn harness_event(&mut self, event: HarnessEvent) -> Vec<UiEvent> {
        let mut out = Vec::new();
        self.feed(vec![event], &mut out);
        self.finish(&mut out);
        out
    }

    /// The app is quitting: the session ends as the session rules say.
    pub fn shutdown(&mut self) {
        let effects = self.session.shutdown(&self.context());
        let mut out = Vec::new();
        self.carry_out(effects, &mut out);
    }

    pub fn snapshot(&self) -> Snapshot {
        Snapshot {
            entries: self.entries.clone(),
            live: self.live.clone(),
            status: self.status(),
            permission: self.pending.as_ref().map(UiPermission::from),
            voice: self.voice,
        }
    }

    pub fn status(&self) -> UiStatus {
        let claude = self.driver.snapshot();
        let remote = self.config.control_mode == "remote";
        let working = derived_is_working(claude.state, remote, false);
        UiStatus {
            status: derived_status(false, self.voice.mode.is_some(), false, working).name(),
            harness_state: harness_state_name(claude.state),
            model: model_chip_label(&self.config.model, claude.model_name.as_deref()),
            effort: self.config.effort.clone(),
            permission_mode: self.config.permission_mode.clone(),
            control_mode: self.config.control_mode.clone(),
            session_id: claude.session_id.clone(),
            cost_usd: claude.total_cost_usd,
            reports_cost_usd: true,
            total_tokens: 0,
            project_dir: self.config.project_dir.clone(),
            harness_kind: self.config.harness_kind.clone(),
            acp_agent: self.config.acp_agent.clone(),
            remote_target_kind: self.config.remote_target_kind.clone(),
            remote_workspace: self.config.remote_cmux_workspace.clone(),
            remote_app: self.config.remote_app_bundle_id.clone(),
            controller: UiController::default(),
        }
    }

    /// The end of a delivery: a deferred effort restart, then the header
    /// if it changed.
    fn finish(&mut self, out: &mut Vec<UiEvent>) {
        if std::mem::take(&mut self.effort_restart_due) {
            let effects = self.session.deferred_effort_restart(&self.context());
            self.carry_out(effects, out);
        }
        self.update_status(out);
    }

    fn update_status(&mut self, out: &mut Vec<UiEvent>) {
        let status = self.status();
        if self.last_status.as_ref() != Some(&status) {
            self.last_status = Some(status.clone());
            out.push(UiEvent::Status {
                status: Box::new(status),
            });
        }
    }

    fn feed(&mut self, events: Vec<HarnessEvent>, out: &mut Vec<UiEvent>) {
        for event in events {
            let effects = self
                .session
                .harness_event(&self.context(), HarnessKind::Claude, event);
            self.carry_out(effects, out);
        }
    }

    fn carry_out(&mut self, effects: Vec<SessionEffect>, out: &mut Vec<UiEvent>) {
        for effect in effects {
            match effect {
                SessionEffect::StartHarness { harness: HarnessKind::Claude, configuration } => {
                    let events = self.driver.start(&mut self.host, &configuration);
                    self.feed(events, out);
                }
                SessionEffect::StartHarness { harness: HarnessKind::Acp, .. } => self.append(
                    TranscriptKind::Error,
                    "ACP agents aren't in this version of the app yet. Choose Claude Code in Settings.",
                    out,
                ),
                SessionEffect::SendToHarness { harness, text } => {
                    if harness == HarnessKind::Claude && self.driver.is_running() {
                        let events = self.driver.send(&mut self.host, &text);
                        self.feed(events, out);
                    } else {
                        let effects = self.session.send_refused(&self.context());
                        self.carry_out(effects, out);
                    }
                }
                SessionEffect::InterruptHarness { harness: HarnessKind::Claude } => {
                    let events = self.driver.interrupt(&mut self.host);
                    self.feed(events, out);
                }
                SessionEffect::SetHarnessModel { harness: HarnessKind::Claude, model } => {
                    let events = self.driver.set_model(&mut self.host, &model);
                    self.feed(events, out);
                }
                SessionEffect::SetHarnessPermissionMode { harness: HarnessKind::Claude, mode } => {
                    let events = self.driver.set_permission_mode(&mut self.host, &mode);
                    self.feed(events, out);
                }
                SessionEffect::StopHarness { harness: HarnessKind::Claude } => {
                    let events = self.driver.stop(&mut self.host);
                    self.feed(events, out);
                }
                SessionEffect::ChangeConfig(change) => {
                    apply_change(&mut self.config, change);
                    self.save_config(out);
                }
                SessionEffect::AppendTranscript { kind, text } => self.append(kind, &text, out),
                SessionEffect::ShowProjectTranscript { project_dir, restore_history } => {
                    self.show_project(&project_dir, restore_history, out)
                }
                SessionEffect::AppendLiveReply(text) => {
                    self.live.push_str(&text);
                    out.push(UiEvent::Live { text: self.live.clone() });
                }
                SessionEffect::ClearLiveReply => {
                    if !self.live.is_empty() {
                        self.live.clear();
                        out.push(UiEvent::Live { text: String::new() });
                    }
                }
                SessionEffect::SetLastReply(text) => self.last_reply = text,
                SessionEffect::PendingPermissionChanged(pending) => {
                    out.push(UiEvent::Permission {
                        pending: pending.as_ref().map(UiPermission::from),
                    });
                    self.pending = pending;
                }
                SessionEffect::DeferEffortRestart => self.effort_restart_due = true,
                SessionEffect::UpdateStatus => self.update_status(out),
                // ACP's own effects never come for the Claude kind; speech,
                // haptics, remote mode and summaries come with their
                // tickets (#172 onwards, #180).
                _ => {}
            }
        }
    }

    fn save_config(&mut self, out: &mut Vec<UiEvent>) {
        let Some(store) = &self.store else { return };
        if let Err(error) = store.save_config(&self.config) {
            let message = format!("Couldn't save the settings: {error}");
            self.append(TranscriptKind::Error, &message, out);
        }
    }

    fn append(&mut self, kind: TranscriptKind, text: &str, out: &mut Vec<UiEvent>) {
        let text = text.trim();
        if text.is_empty() {
            return;
        }
        let entry = TranscriptEntry {
            id: new_uuid(),
            kind,
            text: text.to_owned(),
            date_seconds: seconds_since_1970(),
        };
        if let (Some(store), Some(project)) = (&self.store, &self.transcript_project) {
            store.append_entry(project, &entry);
        }
        let entry = ui_entry(&entry);
        self.entries.push(entry.clone());
        let overflow = self.entries.len().saturating_sub(MAX_ENTRIES);
        self.entries.drain(..overflow);
        out.push(UiEvent::Entry { entry });
    }

    fn show_project(&mut self, project_dir: &str, restore_history: bool, out: &mut Vec<UiEvent>) {
        self.transcript_project = Some(project_dir.to_owned());
        if !restore_history {
            return;
        }
        let mut entries: Vec<UiEntry> = self
            .store
            .as_ref()
            .map(|store| store.load_transcript(project_dir))
            .unwrap_or_default()
            .iter()
            .map(ui_entry)
            .collect();
        if !entries.is_empty() {
            let overflow = entries.len().saturating_sub(MAX_ENTRIES - 1);
            entries.drain(..overflow);
            entries.push(UiEntry {
                id: new_uuid(),
                kind: TranscriptKind::System.name(),
                text: String::from(RESTORED_MARKER),
                date: seconds_since_1970(),
            });
        }
        self.entries = entries.clone();
        out.push(UiEvent::Transcript { entries });
    }
}

fn ui_entry(entry: &TranscriptEntry) -> UiEntry {
    UiEntry {
        id: entry.id.clone(),
        kind: UiEntry::kind_of(entry.kind),
        text: entry.text.clone(),
        date: entry.date_seconds,
    }
}

/// A folder as the platform places it: absolute, symlinks resolved, and
/// on Windows without the `\\?\` prefix `canonicalize` adds.
pub fn placed_folder(path: &str) -> Option<String> {
    let path = path.trim();
    if path.is_empty() {
        return None;
    }
    let canonical = std::fs::canonicalize(path)
        .ok()
        .filter(|path| path.is_dir())?;
    let text = canonical.to_string_lossy().into_owned();
    Some(
        text.strip_prefix(r"\\?\")
            .map(str::to_owned)
            .unwrap_or(text),
    )
}
