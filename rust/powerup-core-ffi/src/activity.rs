//! The activity feed (DESIGN v2.57): the uniffi faces of
//! `powerup_core::activity`'s types, with a `Core` prefix (DESIGN v2.11 B).
//! The app gathers a press's steps at its effect funnel and asks here for
//! the entry; the feed itself stays in the app's memory.

use powerup_core::action::Action;
use powerup_core::activity::{
    self, ActivityEntry, ActivityKind, ActivityStep, ActivityTarget, ACTIVITY_LIMIT,
    NOTHING_TO_REPLAY, NO_FOLDER_YET, PROMPT_BOX_EMPTY, STILL_TRANSCRIBING,
};
use powerup_core::session::RemoteKey;

use crate::mapping::CoreAction;
use crate::session::{CoreHookKind, CoreRemoteKey};
use crate::transcript::CoreTranscriptKind;
use crate::{contain, CoreBridgeError};

/// One thing that happened while a press was carried out.
#[derive(Debug, Clone, PartialEq, Eq, uniffi::Enum)]
pub enum CoreActivityStep {
    Noted {
        kind: CoreTranscriptKind,
        text: String,
    },
    SentToHarness {
        text: String,
    },
    Injected {
        text: String,
        submit: bool,
    },
    PressedKey {
        key: CoreRemoteKey,
    },
    Answered {
        allow: bool,
    },
    Interrupted,
    Drafted {
        text: String,
    },
    Refused {
        reason: String,
    },
    Cancelled,
}

/// What an entry reports.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, uniffi::Enum)]
pub enum CoreActivityKind {
    Press,
    Status,
    Failure,
}

/// Where a press's words and keys go.
#[derive(Debug, Clone, PartialEq, Eq, uniffi::Record)]
pub struct CoreActivityTarget {
    pub harness: String,
    pub remote: String,
}

/// One feed entry, with its line.
#[derive(Debug, Clone, PartialEq, Eq, uniffi::Record)]
pub struct CoreActivityEntry {
    pub kind: CoreActivityKind,
    pub control: String,
    pub action: String,
    pub result: String,
    pub line: String,
}

fn remote_key(key: CoreRemoteKey) -> RemoteKey {
    match key {
        CoreRemoteKey::Enter => RemoteKey::Enter,
        CoreRemoteKey::Escape => RemoteKey::Escape,
        CoreRemoteKey::ShiftTab => RemoteKey::ShiftTab,
    }
}

impl From<CoreActivityStep> for ActivityStep {
    fn from(step: CoreActivityStep) -> Self {
        match step {
            CoreActivityStep::Noted { kind, text } => ActivityStep::Noted {
                kind: kind.into(),
                text,
            },
            CoreActivityStep::SentToHarness { text } => ActivityStep::SentToHarness { text },
            CoreActivityStep::Injected { text, submit } => ActivityStep::Injected { text, submit },
            CoreActivityStep::PressedKey { key } => ActivityStep::PressedKey {
                key: remote_key(key),
            },
            CoreActivityStep::Answered { allow } => ActivityStep::Answered { allow },
            CoreActivityStep::Interrupted => ActivityStep::Interrupted,
            CoreActivityStep::Drafted { text } => ActivityStep::Drafted { text },
            CoreActivityStep::Refused { reason } => ActivityStep::Refused { reason },
            CoreActivityStep::Cancelled => ActivityStep::Cancelled,
        }
    }
}

impl From<ActivityKind> for CoreActivityKind {
    fn from(kind: ActivityKind) -> Self {
        match kind {
            ActivityKind::Press => CoreActivityKind::Press,
            ActivityKind::Status => CoreActivityKind::Status,
            ActivityKind::Failure => CoreActivityKind::Failure,
        }
    }
}

impl From<CoreActivityKind> for ActivityKind {
    fn from(kind: CoreActivityKind) -> Self {
        match kind {
            CoreActivityKind::Press => ActivityKind::Press,
            CoreActivityKind::Status => ActivityKind::Status,
            CoreActivityKind::Failure => ActivityKind::Failure,
        }
    }
}

impl From<ActivityEntry> for CoreActivityEntry {
    fn from(entry: ActivityEntry) -> Self {
        let line = entry.line();
        CoreActivityEntry {
            kind: entry.kind.into(),
            control: entry.control,
            action: entry.action,
            result: entry.result,
            line,
        }
    }
}

/// The line is derived, so it is read back from the parts.
impl From<CoreActivityEntry> for ActivityEntry {
    fn from(entry: CoreActivityEntry) -> Self {
        ActivityEntry {
            kind: entry.kind.into(),
            control: entry.control,
            action: entry.action,
            result: entry.result,
        }
    }
}

/// A refusal both apps word the same way (`activity`'s refusal
/// constants), for a `Refused` step.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, uniffi::Enum)]
pub enum CoreActivityRefusal {
    PromptBoxEmpty,
    NothingToReplay,
    NoFolderYet,
    StillTranscribing,
}

/// The words of one refusal (`activity::PROMPT_BOX_EMPTY` and the rest).
#[uniffi::export]
pub fn activity_refusal(refusal: CoreActivityRefusal) -> Result<String, CoreBridgeError> {
    contain(|| {
        Ok(match refusal {
            CoreActivityRefusal::PromptBoxEmpty => PROMPT_BOX_EMPTY,
            CoreActivityRefusal::NothingToReplay => NOTHING_TO_REPLAY,
            CoreActivityRefusal::NoFolderYet => NO_FOLDER_YET,
            CoreActivityRefusal::StillTranscribing => STILL_TRANSCRIBING,
        }
        .to_owned())
    })
}

/// How many entries the feed keeps (`activity::ACTIVITY_LIMIT`).
#[uniffi::export]
pub fn activity_limit() -> Result<u32, CoreBridgeError> {
    contain(|| Ok(u32::try_from(ACTIVITY_LIMIT).unwrap_or(u32::MAX)))
}

/// An action's short feed label (`activity::action_label`).
#[uniffi::export]
pub fn activity_action_label(action: CoreAction) -> Result<String, CoreBridgeError> {
    contain(|| Ok(activity::action_label(&Action::from(action)).to_owned()))
}

/// The built-in harness's name (`activity::harness_target`).
#[uniffi::export]
pub fn activity_harness_target(
    harness_kind: String,
    acp_agent: String,
) -> Result<String, CoreBridgeError> {
    contain(|| Ok(activity::harness_target(&harness_kind, &acp_agent)))
}

/// The remote target's label (`activity::remote_target`).
#[uniffi::export]
pub fn activity_remote_target(
    kind: String,
    cmux_workspace_ref: Option<String>,
    app_name: Option<String>,
    focus_label: Option<String>,
) -> Result<String, CoreBridgeError> {
    contain(|| {
        Ok(activity::remote_target(
            &kind,
            cmux_workspace_ref.as_deref(),
            app_name.as_deref(),
            focus_label.as_deref(),
        ))
    })
}

/// One press's entry from its steps (`activity::press_entry`).
#[uniffi::export]
pub fn activity_press_entry(
    control: String,
    action: CoreAction,
    steps: Vec<CoreActivityStep>,
    target: CoreActivityTarget,
) -> Result<CoreActivityEntry, CoreBridgeError> {
    contain(|| {
        let steps: Vec<ActivityStep> = steps.into_iter().map(Into::into).collect();
        let target = ActivityTarget {
            harness: target.harness,
            remote: target.remote,
        };
        Ok(activity::press_entry(&control, &Action::from(action), &steps, &target).into())
    })
}

/// An accepted hook's status line, or none (`activity::hook_entry`).
#[uniffi::export]
pub fn activity_hook_entry(
    kind: CoreHookKind,
    text: Option<String>,
    cwd: Option<String>,
) -> Result<Option<CoreActivityEntry>, CoreBridgeError> {
    contain(|| {
        Ok(activity::hook_entry(kind.into(), text.as_deref(), cwd.as_deref()).map(Into::into))
    })
}

/// A failed remote delivery's entry (`activity::delivery_failed_entry`).
#[uniffi::export]
pub fn activity_delivery_failed_entry(
    target: String,
    message: String,
) -> Result<CoreActivityEntry, CoreBridgeError> {
    contain(|| Ok(activity::delivery_failed_entry(&target, &message).into()))
}

/// An Error note made outside a press, as its own failure line, naming
/// the remote target in remote mode, else the harness; `None` for a blank
/// message (`activity::error_note_entry`, DESIGN v2.59).
#[uniffi::export]
pub fn activity_error_note_entry(
    target: CoreActivityTarget,
    remote_mode: bool,
    message: String,
) -> Result<Option<CoreActivityEntry>, CoreBridgeError> {
    contain(|| {
        let target = ActivityTarget {
            harness: target.harness,
            remote: target.remote,
        };
        Ok(activity::error_note_entry(&target, remote_mode, &message).map(Into::into))
    })
}

/// The feed with `entry` added, newest first and capped
/// (`activity::record`).
#[uniffi::export]
pub fn activity_record(
    feed: Vec<CoreActivityEntry>,
    entry: CoreActivityEntry,
) -> Result<Vec<CoreActivityEntry>, CoreBridgeError> {
    contain(|| {
        let feed: Vec<ActivityEntry> = feed.into_iter().map(Into::into).collect();
        Ok(activity::record(&feed, entry.into())
            .into_iter()
            .map(Into::into)
            .collect())
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_bridge_makes_and_records_entries() {
        let target = CoreActivityTarget {
            harness: activity_harness_target("claude".into(), "opencode".into()).unwrap(),
            remote: activity_remote_target(
                "cmux".into(),
                Some("workspace:11".into()),
                None,
                Some("my-app".into()),
            )
            .unwrap(),
        };
        assert_eq!(target.remote, "cmux ws 11 · my-app");
        let entry = activity_press_entry(
            "Circle (○)".into(),
            CoreAction::Interrupt,
            vec![CoreActivityStep::PressedKey {
                key: CoreRemoteKey::Escape,
            }],
            target,
        )
        .unwrap();
        assert_eq!(
            entry.line,
            "Circle (○) · Interrupt → pressed Esc in cmux ws 11 · my-app"
        );
        let hook = activity_hook_entry(CoreHookKind::Stop, None, Some("/w/app".into()))
            .unwrap()
            .unwrap();
        assert_eq!(hook.kind, CoreActivityKind::Status);
        let feed = activity_record(vec![entry.clone()], hook.clone()).unwrap();
        assert_eq!(feed, vec![hook, entry]);
        assert_eq!(activity_limit().unwrap(), 20);
        assert_eq!(
            activity_refusal(CoreActivityRefusal::PromptBoxEmpty).unwrap(),
            PROMPT_BOX_EMPTY
        );
        assert_eq!(
            activity_refusal(CoreActivityRefusal::NothingToReplay).unwrap(),
            NOTHING_TO_REPLAY
        );
        assert_eq!(activity_action_label(CoreAction::None).unwrap(), "");
        let both = CoreActivityTarget {
            harness: "Claude Code".into(),
            remote: "cmux ws 11".into(),
        };
        let note = activity_error_note_entry(both.clone(), false, " Oops. ".into())
            .unwrap()
            .unwrap();
        assert_eq!(note.kind, CoreActivityKind::Failure);
        assert_eq!(note.line, "Claude Code · Oops.");
        assert_eq!(
            activity_error_note_entry(both.clone(), true, "Oops.".into())
                .unwrap()
                .map(|entry| entry.control),
            Some("cmux ws 11".to_owned())
        );
        assert_eq!(
            activity_error_note_entry(both, false, "  ".into()).unwrap(),
            None
        );
        assert_eq!(
            activity_delivery_failed_entry("frontmost".into(), "".into())
                .unwrap()
                .kind,
            CoreActivityKind::Failure
        );
    }
}
