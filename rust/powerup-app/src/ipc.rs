//! The typed IPC vocabulary between the web view and the app's Rust side
//! (spec #103, DESIGN v2.37). Commands come in through one Tauri command,
//! `command`; events go out as the `ui-event` event; `snapshot` returns the
//! whole state for a first render. The web view has no other way in: it
//! opens no socket (the page's CSP has no `connect-src` beyond IPC).
//!
//! Commands mirror the core's intent vocabulary by its Swift case names
//! (`Intent::name`), so a front end, a protocol client and a fixture name
//! an intent the same way. Events mirror what the session's effects change
//! on screen.

use powerup_core::intent::{Intent, VoiceCaptureMode};
use powerup_core::session::PendingPermission;
use powerup_core::transcript::TranscriptKind;
use serde::{Deserialize, Serialize};

/// What the web view asks for.
#[derive(Debug, Clone, PartialEq, Deserialize)]
#[serde(tag = "type", rename_all = "camelCase")]
pub enum UiCommand {
    /// A core intent by its Swift case name (`sendPrompt`, `approve`,
    /// `newSession` …); `text` is `sendPrompt`'s prompt.
    Intent {
        name: String,
        #[serde(default)]
        text: Option<String>,
    },
    /// The permission banner's Allow (`true`) or Deny (`false`).
    AnswerPermission { allow: bool },
    /// Run in this project folder.
    AdoptProject { path: String },
    /// The mic button and Ctrl+D (`draft`: into the prompt box) or
    /// Ctrl+Shift+D (`send`: sent when it stops): start a capture, or stop
    /// the one running whatever its mode (macOS `toggleVoiceCapture`).
    ToggleVoice { mode: VoiceMode },
}

/// Where a capture's words go.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize, Serialize)]
#[serde(rename_all = "camelCase")]
pub enum VoiceMode {
    Draft,
    Send,
}

impl VoiceMode {
    pub fn core(self) -> VoiceCaptureMode {
        match self {
            VoiceMode::Draft => VoiceCaptureMode::Draft,
            VoiceMode::Send => VoiceCaptureMode::Send,
        }
    }
}

/// The microphone's state, for the mic button and the push-to-talk banner.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Default)]
#[serde(rename_all = "camelCase")]
pub struct UiVoice {
    /// The capture running now, if any.
    pub mode: Option<VoiceMode>,
    /// A finished capture is being turned into text.
    pub transcribing: bool,
}

/// The intents a command may name: the ones the session runs, by their
/// Swift case names. The voice, speech and window intents come with their
/// screens (#172 onwards); until then they are not commands.
pub fn intent_from_command(name: &str, text: Option<&str>) -> Option<Intent> {
    Some(match name {
        "sendPrompt" => Intent::SendPrompt(text?.to_owned()),
        "approve" => Intent::Approve,
        "reject" => Intent::Reject,
        "interrupt" => Intent::Interrupt,
        "newSession" => Intent::NewSession,
        "cycleModel" => Intent::CycleModel,
        "cycleEffort" => Intent::CycleEffort,
        "cyclePermissionMode" => Intent::CyclePermissionMode,
        _ => return None,
    })
}

/// One transcript bubble.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct UiEntry {
    pub id: String,
    /// `user`, `assistant`, `tool`, `system` or `error`: the five bubble
    /// kinds.
    pub kind: &'static str,
    pub text: String,
    /// Seconds since 1970.
    pub date: f64,
}

impl UiEntry {
    pub fn kind_of(kind: TranscriptKind) -> &'static str {
        kind.name()
    }
}

/// The header's state.
#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct UiStatus {
    /// The status pill (`AppStatus::name`): `noController`, `idle`,
    /// `listening`, `thinking`, `speaking`.
    pub status: &'static str,
    /// `stopped`, `starting`, `ready`, `working`.
    pub harness_state: &'static str,
    /// The model chip (`model_chip_label`).
    pub model: String,
    pub effort: String,
    pub permission_mode: String,
    /// `builtin` or `remote`.
    pub control_mode: String,
    pub session_id: Option<String>,
    /// The session's cost so far in dollars, meaningful when
    /// `reports_cost_usd` (the cost chip, DESIGN v2.39).
    pub cost_usd: f64,
    /// Whether the harness reports dollars (built-in Claude does); when
    /// not, the chip falls back to `total_tokens`, else hides.
    pub reports_cost_usd: bool,
    pub total_tokens: u64,
    pub project_dir: Option<String>,
    /// `claude` or `acp`, and the ACP agent setting (the mode chip).
    pub harness_kind: String,
    pub acp_agent: String,
    /// The remote target (`cmux`, `app`, `frontmost`), its pinned cmux
    /// workspace and its app, for the mode chip.
    pub remote_target_kind: String,
    pub remote_workspace: Option<String>,
    pub remote_app: Option<String>,
    /// The controller chip.
    pub controller: UiController,
}

/// The controller chip's state. Until controllers reach this app (#175)
/// the slot is always empty.
#[derive(Debug, Clone, Default, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct UiController {
    pub name: Option<String>,
    pub connected: bool,
    pub is_dual_sense: bool,
    /// Why the slot is empty when a pinned controller is away (HK-047).
    pub pinned_away_note: Option<String>,
}

/// The permission banner.
#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct UiPermission {
    pub id: String,
    pub name: String,
    pub detail: String,
    pub is_destructive: bool,
    /// A first Allow came in: the button now reads Confirm.
    pub armed: bool,
}

impl From<&PendingPermission> for UiPermission {
    fn from(pending: &PendingPermission) -> Self {
        UiPermission {
            id: pending.id.clone(),
            name: pending.name.clone(),
            detail: pending.detail.clone(),
            is_destructive: pending.is_destructive,
            armed: pending.armed,
        }
    }
}

/// What changed, for the web view to show.
#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(tag = "type", rename_all = "camelCase")]
pub enum UiEvent {
    /// A bubble was added.
    Entry {
        entry: UiEntry,
    },
    /// The scrollback was replaced (a project's history restored).
    Transcript {
        entries: Vec<UiEntry>,
    },
    /// The streamed reply so far; empty clears it.
    Live {
        text: String,
    },
    Status {
        status: Box<UiStatus>,
    },
    Permission {
        pending: Option<UiPermission>,
    },
    Voice {
        voice: UiVoice,
    },
    /// A draft capture's words, for the prompt box (the web view merges
    /// them after what is already typed).
    Dictated {
        text: String,
    },
}

/// Everything the window shows, for its first render.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct Snapshot {
    pub entries: Vec<UiEntry>,
    pub live: String,
    pub status: UiStatus,
    pub permission: Option<UiPermission>,
    pub voice: UiVoice,
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn commands_read_as_the_web_view_writes_them() {
        let command: UiCommand =
            serde_json::from_str(r#"{"type":"intent","name":"sendPrompt","text":"hi"}"#).unwrap();
        assert_eq!(
            command,
            UiCommand::Intent {
                name: String::from("sendPrompt"),
                text: Some(String::from("hi"))
            }
        );
        let command: UiCommand =
            serde_json::from_str(r#"{"type":"answerPermission","allow":false}"#).unwrap();
        assert_eq!(command, UiCommand::AnswerPermission { allow: false });
        assert!(serde_json::from_str::<UiCommand>(r#"{"type":"openSocket"}"#).is_err());
    }

    #[test]
    fn intents_are_named_as_the_core_names_them() {
        for intent in [
            Intent::Approve,
            Intent::Reject,
            Intent::Interrupt,
            Intent::NewSession,
            Intent::CycleModel,
            Intent::CycleEffort,
            Intent::CyclePermissionMode,
        ] {
            assert_eq!(intent_from_command(intent.name(), None), Some(intent));
        }
        assert_eq!(
            intent_from_command("sendPrompt", Some("go")),
            Some(Intent::SendPrompt(String::from("go")))
        );
        assert_eq!(intent_from_command("sendPrompt", None), None);
        assert_eq!(intent_from_command("toggleControlMode", None), None);
    }

    #[test]
    fn events_are_tagged_for_the_web_view() {
        let event = UiEvent::Live {
            text: String::from("Hel"),
        };
        assert_eq!(
            serde_json::to_string(&event).unwrap(),
            r#"{"type":"live","text":"Hel"}"#
        );
    }
}
