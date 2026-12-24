//! The activity feed (DESIGN v2.57): what each press did and where it went.
//!
//! The core can't see which control fired, and it doesn't run the intents
//! the platform carries out itself (Send Prompt Box, Speech on/off, Show
//! Window, Stop Speaking, Replay). So each app gathers the steps of one
//! press at its own effect funnel, as [`ActivityStep`]s, and asks this
//! module for the entry: [`press_entry`] turns the steps into one result
//! line, [`hook_entry`] turns an accepted Claude Code hook into a status
//! line, [`error_note_entry`] turns an Error note made outside a press into
//! a failure line (DESIGN v2.59), and [`record`] keeps the feed newest
//! first, at most [`ACTIVITY_LIMIT`] entries.
//!
//! The feed lives in each app's memory only. Nothing here reads or writes
//! anything; every function is total.

use crate::action::Action;
use crate::session::{HookKind, RemoteKey};
use crate::text::last_path_component;
use crate::transcript::TranscriptKind;

/// How many entries the feed keeps.
pub const ACTIVITY_LIMIT: usize = 20;

/// The result of a press on a control with no action.
pub const NO_JOB: &str = "has no job yet";

/// The result of a second hold press, which cancels both.
pub const CANCELLED: &str = "cancelled — two holds at once";

/// The result of a hold that ended with no words.
pub const HEARD_NOTHING: &str = "heard nothing";

/// Why a press was refused, in the words both apps use.
pub const PROMPT_BOX_EMPTY: &str = "the prompt box is empty";
pub const NOTHING_TO_REPLAY: &str = "there's no reply to replay yet";
pub const NO_FOLDER_YET: &str = "choose a project folder first";
pub const STILL_TRANSCRIBING: &str = "still writing down the last recording";

/// The control name of a Claude Code hook's status line.
pub const HOOK_SOURCE: &str = "Claude Code";

/// The control name of a remote delivery failure's line.
pub const REMOTE_SOURCE: &str = "Remote Control";

/// What a failed remote delivery says when its error is blank (the
/// transcript's words).
pub const REMOTE_FAILED: &str = "Couldn't reach the remote session.";

/// One thing that happened while a press was being carried out, as the app
/// saw it at its effect funnel. Only what really happened is a step: a send
/// the harness refused is no `SentToHarness`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ActivityStep {
    /// A transcript entry the press appended.
    Noted { kind: TranscriptKind, text: String },
    /// A user turn sent to the built-in harness (with any prefix the
    /// session added).
    SentToHarness { text: String },
    /// Text typed into the remote target, then Enter when `submit`.
    Injected { text: String, submit: bool },
    /// A key pressed in the remote target.
    PressedKey { key: RemoteKey },
    /// A waiting permission request answered.
    Answered { allow: bool },
    /// The built-in harness's turn interrupted.
    Interrupted,
    /// Dictated words put in the prompt box.
    Drafted { text: String },
    /// The app refused the press, for this reason.
    Refused { reason: String },
    /// A second hold press cancelled the capture.
    Cancelled,
}

/// What an entry reports.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ActivityKind {
    /// A press, and what it did.
    Press,
    /// A Claude Code hook the session accepted.
    Status,
    /// A remote delivery that failed after its press was recorded.
    Failure,
}

/// Where a press's words and keys go: the built-in harness's name, and the
/// remote target's label.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ActivityTarget {
    /// [`harness_target`]'s answer.
    pub harness: String,
    /// [`remote_target`]'s answer.
    pub remote: String,
}

/// One feed line's parts.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ActivityEntry {
    pub kind: ActivityKind,
    /// The control's display name, or what the line is about.
    pub control: String,
    /// The action's short label; empty for an unmapped control.
    pub action: String,
    pub result: String,
}

impl ActivityEntry {
    /// The line the feed shows: "control · action → result", or
    /// "control · result" when the action is empty.
    pub fn line(&self) -> String {
        if self.action.is_empty() {
            format!("{} · {}", self.control, self.result)
        } else {
            format!("{} · {} → {}", self.control, self.action, self.result)
        }
    }
}

/// The short label an action has in the feed; empty for `None`. Shorter
/// than the Buttons editor's names on purpose: a line names the control,
/// the action and the result.
pub fn action_label(action: &Action) -> &'static str {
    match action {
        Action::None => "",
        Action::PushToTalk => "Talk",
        Action::PushToTalkDraft => "Dictate",
        Action::SendPrompt(_) => "Send prompt",
        Action::SendDraft => "Send prompt box",
        Action::Approve => "Approve",
        Action::Reject => "Reject",
        Action::Interrupt => "Interrupt",
        Action::StopSpeaking => "Stop speaking",
        Action::ReplayLastReply => "Replay reply",
        Action::ToggleTts => "Speech on/off",
        Action::NewSession => "New session",
        Action::ShowWindow => "Show window",
        Action::CycleModel => "Cycle model",
        Action::CycleEffort => "Cycle effort",
        Action::CyclePermissionMode => "Cycle permission mode",
        Action::CycleProject => "Cycle project",
        Action::CycleFocus => "Cycle focus",
        Action::ToggleControlMode => "Switch mode",
    }
}

/// The built-in harness's name: "Claude Code", or an ACP agent's display
/// name with " (ACP)".
pub fn harness_target(harness_kind: &str, acp_agent: &str) -> String {
    if harness_kind == "acp" {
        format!(
            "{} (ACP)",
            crate::session::cycles::acp_agent_display_name(acp_agent)
        )
    } else {
        String::from("Claude Code")
    }
}

/// The remote target's label: the mode chip's words after "Remote · "
/// (`Tests/Fixtures/view/mode-chip.json` pins the two together), then
/// " · <focus>" when a remote session is focused. `cmux_workspace_ref` is
/// the pinned workspace, else the one cmux has selected; the part after its
/// last colon is the workspace's number, and none is "?".
pub fn remote_target(
    kind: &str,
    cmux_workspace_ref: Option<&str>,
    app_name: Option<&str>,
    focus_label: Option<&str>,
) -> String {
    let base = match kind {
        "cmux" => {
            let workspace = match cmux_workspace_ref.filter(|reference| !reference.is_empty()) {
                Some(reference) => match reference.rfind(':') {
                    Some(colon) => &reference[colon + 1..],
                    None => reference,
                },
                None => "?",
            };
            format!("cmux ws {workspace}")
        }
        "app" => match app_name.filter(|name| !name.is_empty()) {
            Some(name) => name.to_owned(),
            None => String::from("app"),
        },
        _ => String::from("frontmost"),
    };
    match focus_label.filter(|focus| !focus.is_empty()) {
        Some(focus) => format!("{base} · {focus}"),
        None => base,
    }
}

fn key_name(key: RemoteKey) -> &'static str {
    match key {
        RemoteKey::Enter => "Enter",
        RemoteKey::Escape => "Esc",
        RemoteKey::ShiftTab => "Shift-Tab",
    }
}

fn last_note(steps: &[ActivityStep], wanted: TranscriptKind) -> Option<&str> {
    steps.iter().rev().find_map(|step| match step {
        ActivityStep::Noted { kind, text } if *kind == wanted => Some(text.as_str()),
        _ => None,
    })
}

/// The line one delivery step gives, or `None` for a step that isn't one.
/// A send quotes the person's own words (the last User note) when there is
/// one, so the session's prefix never shows.
fn delivery(step: &ActivityStep, user: Option<&str>, target: &ActivityTarget) -> Option<String> {
    let quoted = |text: &str| user.unwrap_or(text).to_owned();
    match step {
        ActivityStep::SentToHarness { text } => {
            Some(format!("sent \"{}\" to {}", quoted(text), target.harness))
        }
        ActivityStep::Injected { text, submit: true } => {
            Some(format!("sent \"{}\" to {}", quoted(text), target.remote))
        }
        ActivityStep::Injected {
            text,
            submit: false,
        } => Some(format!("typed \"{}\" into {}", quoted(text), target.remote)),
        ActivityStep::PressedKey { key } => {
            Some(format!("pressed {} in {}", key_name(*key), target.remote))
        }
        ActivityStep::Answered { allow } => Some(String::from(if *allow {
            "answered \"Yes\""
        } else {
            "answered \"No\""
        })),
        ActivityStep::Interrupted => Some(format!("interrupted {}", target.harness)),
        ActivityStep::Drafted { text } => Some(format!("put \"{text}\" in the prompt box")),
        ActivityStep::Noted { .. } | ActivityStep::Refused { .. } | ActivityStep::Cancelled => None,
    }
}

/// The entry for one press of `control` mapped to `action`, from the steps
/// its dispatch gathered. The result is, in this order: "has no job yet"
/// for an unmapped control; the cancel; a refusal; the last error the
/// press noted; its first delivery; the last system note; else a word per
/// action (a hold that delivered nothing heard nothing).
pub fn press_entry(
    control: &str,
    action: &Action,
    steps: &[ActivityStep],
    target: &ActivityTarget,
) -> ActivityEntry {
    let entry = |result: String| ActivityEntry {
        kind: ActivityKind::Press,
        control: control.to_owned(),
        action: action_label(action).to_owned(),
        result,
    };
    if *action == Action::None {
        return entry(NO_JOB.to_owned());
    }
    if steps.contains(&ActivityStep::Cancelled) {
        return entry(CANCELLED.to_owned());
    }
    if let Some(reason) = steps.iter().rev().find_map(|step| match step {
        ActivityStep::Refused { reason } => Some(reason.clone()),
        _ => None,
    }) {
        return entry(reason);
    }
    if let Some(error) = last_note(steps, TranscriptKind::Error) {
        return entry(error.to_owned());
    }
    let user = last_note(steps, TranscriptKind::User);
    if let Some(result) = steps.iter().find_map(|step| delivery(step, user, target)) {
        return entry(result);
    }
    if let Some(note) = last_note(steps, TranscriptKind::System) {
        return entry(note.to_owned());
    }
    let fallback = if action.is_hold() {
        HEARD_NOTHING
    } else {
        match action {
            Action::StopSpeaking => "stopped speaking",
            Action::ReplayLastReply => "replayed the last reply",
            Action::ShowWindow => "showed the window",
            Action::SendDraft => "sent what's in the prompt box",
            _ => "done",
        }
    };
    entry(fallback.to_owned())
}

/// The status line for a Claude Code hook the session accepted, named by
/// the last component of the session's folder (`cwd`); `None` for
/// PostToolUse, which fires on every tool call (the turn's heartbeat, not
/// news).
pub fn hook_entry(kind: HookKind, text: Option<&str>, cwd: Option<&str>) -> Option<ActivityEntry> {
    let result = match kind {
        HookKind::UserPromptSubmit => String::from("started working"),
        HookKind::Notification => match text.map(str::trim).filter(|text| !text.is_empty()) {
            Some(text) => text.to_owned(),
            None => String::from("needs your attention"),
        },
        HookKind::Stop => String::from("finished"),
        HookKind::SessionEnd => String::from("session ended"),
        HookKind::PostToolUse => return None,
    };
    Some(ActivityEntry {
        kind: ActivityKind::Status,
        control: HOOK_SOURCE.to_owned(),
        action: last_path_component(cwd.unwrap_or_default().trim()).to_owned(),
        result,
    })
}

/// The line for a remote delivery to `target` that failed after its press
/// was recorded: its own entry, since the press's line already said where
/// the words went.
pub fn delivery_failed_entry(target: &str, message: &str) -> ActivityEntry {
    let message = message.trim();
    ActivityEntry {
        kind: ActivityKind::Failure,
        control: REMOTE_SOURCE.to_owned(),
        action: target.to_owned(),
        result: if message.is_empty() {
            REMOTE_FAILED.to_owned()
        } else {
            message.to_owned()
        },
    }
}

/// The line for an Error note the app made while no press was open (DESIGN
/// v2.59): a session error, a microphone that failed during a toggle
/// capture, a settings file that couldn't be saved. Since the window no
/// longer draws the transcript, this line is how such an error is seen.
/// The control is where input goes now: the remote target in remote mode,
/// else the harness. `None` when the message is blank. A remote delivery
/// failure is not this line: it is [`delivery_failed_entry`]'s.
pub fn error_note_entry(
    target: &ActivityTarget,
    remote_mode: bool,
    message: &str,
) -> Option<ActivityEntry> {
    let message = message.trim();
    if message.is_empty() {
        return None;
    }
    Some(ActivityEntry {
        kind: ActivityKind::Failure,
        control: if remote_mode {
            target.remote.clone()
        } else {
            target.harness.clone()
        },
        action: String::new(),
        result: message.to_owned(),
    })
}

/// The feed with `entry` added: newest first, at most [`ACTIVITY_LIMIT`].
pub fn record(feed: &[ActivityEntry], entry: ActivityEntry) -> Vec<ActivityEntry> {
    std::iter::once(entry)
        .chain(feed.iter().cloned())
        .take(ACTIVITY_LIMIT)
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn target() -> ActivityTarget {
        ActivityTarget {
            harness: harness_target("claude", "opencode"),
            remote: remote_target("cmux", Some("workspace:11"), None, None),
        }
    }

    fn note(kind: TranscriptKind, text: &str) -> ActivityStep {
        ActivityStep::Noted {
            kind,
            text: text.to_owned(),
        }
    }

    #[test]
    fn a_line_leaves_out_an_empty_action() {
        let entry = press_entry("F19", &Action::None, &[], &target());
        assert_eq!(entry.line(), "F19 · has no job yet");
        let entry = press_entry("D-Pad Up", &Action::NewSession, &[], &target());
        assert_eq!(entry.line(), "D-Pad Up · New session → done");
    }

    #[test]
    fn talk_quotes_the_persons_words_not_the_prefix() {
        let steps = [
            note(TranscriptKind::User, "Run the tests"),
            ActivityStep::SentToHarness {
                text: "ultracode\n\nRun the tests".to_owned(),
            },
        ];
        let entry = press_entry("R2 Trigger", &Action::PushToTalk, &steps, &target());
        assert_eq!(
            entry.line(),
            "R2 Trigger · Talk → sent \"Run the tests\" to Claude Code"
        );
    }

    #[test]
    fn an_error_beats_a_delivery_and_a_delivery_beats_a_note() {
        let steps = [
            note(TranscriptKind::System, "Approved (Enter)."),
            ActivityStep::PressedKey {
                key: RemoteKey::Enter,
            },
        ];
        let entry = press_entry("Cross (✕)", &Action::Approve, &steps, &target());
        assert_eq!(entry.result, "pressed Enter in cmux ws 11");
        let steps = [
            note(TranscriptKind::User, "Yes"),
            note(TranscriptKind::Error, "No Claude session is running."),
        ];
        let entry = press_entry("Cross (✕)", &Action::Approve, &steps, &target());
        assert_eq!(entry.result, "No Claude session is running.");
    }

    #[test]
    fn an_error_note_names_where_input_goes() {
        let entry = error_note_entry(&target(), false, " No Claude session is running. ");
        assert_eq!(
            entry.map(|entry| entry.line()),
            Some("Claude Code · No Claude session is running.".to_owned())
        );
        let entry = error_note_entry(&target(), true, "Couldn't save the settings.");
        assert_eq!(
            entry.map(|entry| entry.line()),
            Some("cmux ws 11 · Couldn't save the settings.".to_owned())
        );
        assert_eq!(error_note_entry(&target(), false, " \n "), None);
    }

    #[test]
    fn the_feed_is_newest_first_and_capped() {
        let mut feed = Vec::new();
        for index in 0..25 {
            let entry = press_entry(&format!("c{index}"), &Action::None, &[], &target());
            feed = record(&feed, entry);
        }
        assert_eq!(feed.len(), ACTIVITY_LIMIT);
        assert_eq!(feed[0].control, "c24");
        assert_eq!(feed[ACTIVITY_LIMIT - 1].control, "c5");
    }
}
