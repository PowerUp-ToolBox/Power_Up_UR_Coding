//! The activity feed's rules (DESIGN v2.57): the labels, the targets, how
//! the steps of one press become its result line, the hook status lines and
//! the feed's order and cap. The remote target is pinned against
//! `Tests/Fixtures/view/mode-chip.json`, so the feed names a target the way
//! the mode chip does on every OS.

mod support;

use powerup_core::action::Action;
use powerup_core::activity::{
    action_label, delivery_failed_entry, error_note_entry, harness_target, hook_entry, press_entry,
    record, remote_target, ActivityEntry, ActivityKind, ActivityStep, ActivityTarget,
    ACTIVITY_LIMIT, CANCELLED, HEARD_NOTHING, NO_JOB, REMOTE_FAILED,
};
use powerup_core::session::{HookKind, RemoteKey, TranscriptKind};
use support::case_table;

fn claude() -> ActivityTarget {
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

fn line(control: &str, action: &Action, steps: &[ActivityStep]) -> String {
    press_entry(control, action, steps, &claude()).line()
}

#[test]
fn every_action_has_a_short_label() {
    let labels = [
        (Action::None, ""),
        (Action::PushToTalk, "Talk"),
        (Action::PushToTalkDraft, "Dictate"),
        (Action::SendPrompt("x".to_owned()), "Send prompt"),
        (Action::SendDraft, "Send prompt box"),
        (Action::Approve, "Approve"),
        (Action::Reject, "Reject"),
        (Action::Interrupt, "Interrupt"),
        (Action::StopSpeaking, "Stop speaking"),
        (Action::ReplayLastReply, "Replay reply"),
        (Action::ToggleTts, "Speech on/off"),
        (Action::NewSession, "New session"),
        (Action::ShowWindow, "Show window"),
        (Action::CycleModel, "Cycle model"),
        (Action::CycleEffort, "Cycle effort"),
        (Action::CyclePermissionMode, "Cycle permission mode"),
        (Action::CycleProject, "Cycle project"),
        (Action::CycleFocus, "Cycle focus"),
        (Action::ToggleControlMode, "Switch mode"),
    ];
    assert_eq!(labels.len(), powerup_core::action::WIRE_NAMES.len());
    for (action, label) in labels {
        assert_eq!(action_label(&action), label, "{action:?}");
    }
}

#[test]
fn the_harness_is_claude_code_or_the_acp_agent() {
    assert_eq!(harness_target("claude", "opencode"), "Claude Code");
    assert_eq!(harness_target("acp", "opencode"), "opencode (ACP)");
    assert_eq!(
        harness_target("acp", "claudeBridge"),
        "Claude Code (ACP bridge) (ACP)"
    );
    assert_eq!(harness_target("acp", "mine"), "mine (ACP)");
}

#[test]
fn the_remote_target_is_named_as_the_mode_chip_names_it() {
    let table = case_table("view", "mode-chip.json");
    let mut remote_cases = 0;
    for case in &table.cases {
        if case.input["controlMode"] != "remote" {
            continue;
        }
        remote_cases += 1;
        let label = case.expected["label"].as_str().unwrap_or_default();
        let expected = label.strip_prefix("Remote · ").unwrap_or(label);
        let actual = remote_target(
            case.input["remoteTargetKind"].as_str().unwrap_or_default(),
            case.input["cmuxWorkspaceRef"].as_str(),
            case.input["appName"].as_str(),
            None,
        );
        assert_eq!(actual, expected, "{} ({})", case.name, case.reason);
    }
    assert!(remote_cases >= 3, "the table has remote cases");
}

#[test]
fn the_remote_target_names_its_focus() {
    assert_eq!(
        remote_target("cmux", Some("workspace:11"), None, None),
        "cmux ws 11"
    );
    assert_eq!(remote_target("cmux", None, None, None), "cmux ws ?");
    assert_eq!(remote_target("cmux", Some(""), None, None), "cmux ws ?");
    assert_eq!(
        remote_target("cmux", Some("ABC-123"), None, None),
        "cmux ws ABC-123"
    );
    assert_eq!(
        remote_target("app", None, Some("Terminal"), None),
        "Terminal"
    );
    assert_eq!(remote_target("app", None, Some(""), None), "app");
    assert_eq!(remote_target("frontmost", None, None, None), "frontmost");
    assert_eq!(
        remote_target("cmux", Some("workspace:11"), None, Some("my-app")),
        "cmux ws 11 · my-app"
    );
    assert_eq!(
        remote_target("frontmost", None, None, Some("")),
        "frontmost"
    );
}

#[test]
fn talk_and_dictate() {
    let talk = [
        note(TranscriptKind::User, "Run the tests"),
        ActivityStep::SentToHarness {
            text: "ultracode\n\nRun the tests".to_owned(),
        },
    ];
    assert_eq!(
        line("R2 Trigger", &Action::PushToTalk, &talk),
        "R2 Trigger · Talk → sent \"Run the tests\" to Claude Code"
    );
    let dictate = [ActivityStep::Drafted {
        text: "fix the bug".to_owned(),
    }];
    assert_eq!(
        line("L2 Trigger", &Action::PushToTalkDraft, &dictate),
        "L2 Trigger · Dictate → put \"fix the bug\" in the prompt box"
    );
    assert_eq!(
        press_entry("R2 Trigger", &Action::PushToTalk, &[], &claude()).result,
        HEARD_NOTHING
    );
    assert_eq!(
        press_entry(
            "L2 Trigger",
            &Action::PushToTalkDraft,
            &[ActivityStep::Cancelled],
            &claude()
        )
        .result,
        CANCELLED
    );
}

#[test]
fn send_prompt_and_approve() {
    let send = [
        note(TranscriptKind::User, "Continue"),
        ActivityStep::SentToHarness {
            text: "Continue".to_owned(),
        },
    ];
    assert_eq!(
        line(
            "D-Pad Up",
            &Action::SendPrompt("Continue".to_owned()),
            &send
        ),
        "D-Pad Up · Send prompt → sent \"Continue\" to Claude Code"
    );
    let answered = [
        ActivityStep::Answered { allow: true },
        note(TranscriptKind::System, "Approved."),
    ];
    assert_eq!(
        line("Cross (✕)", &Action::Approve, &answered),
        "Cross (✕) · Approve → answered \"Yes\""
    );
    let denied = [ActivityStep::Answered { allow: false }];
    assert_eq!(
        press_entry("Circle (○)", &Action::Reject, &denied, &claude()).result,
        "answered \"No\""
    );
    let yes = [
        note(TranscriptKind::User, "Yes"),
        ActivityStep::SentToHarness {
            text: "Yes".to_owned(),
        },
    ];
    assert_eq!(
        line("Cross (✕)", &Action::Approve, &yes),
        "Cross (✕) · Approve → sent \"Yes\" to Claude Code"
    );
    let armed = [note(
        TranscriptKind::System,
        "⚠️ Destructive action — press ✕ again to confirm, or ○ to deny.",
    )];
    assert_eq!(
        press_entry("Cross (✕)", &Action::Approve, &armed, &claude()).result,
        "⚠️ Destructive action — press ✕ again to confirm, or ○ to deny."
    );
}

#[test]
fn interrupt_here_and_in_the_remote_target() {
    let interrupted = [
        ActivityStep::Interrupted,
        note(TranscriptKind::System, "Interrupt sent."),
    ];
    assert_eq!(
        line("Circle (○)", &Action::Interrupt, &interrupted),
        "Circle (○) · Interrupt → interrupted Claude Code"
    );
    let remote = [
        note(TranscriptKind::System, "Interrupt sent (Esc)."),
        ActivityStep::PressedKey {
            key: RemoteKey::Escape,
        },
    ];
    assert_eq!(
        line("Circle (○)", &Action::Interrupt, &remote),
        "Circle (○) · Interrupt → pressed Esc in cmux ws 11"
    );
    let shift_tab = [ActivityStep::PressedKey {
        key: RemoteKey::ShiftTab,
    }];
    assert_eq!(
        press_entry(
            "Triangle",
            &Action::CyclePermissionMode,
            &shift_tab,
            &claude()
        )
        .result,
        "pressed Shift-Tab in cmux ws 11"
    );
}

#[test]
fn remote_text_is_sent_or_typed() {
    let sent = [
        note(TranscriptKind::User, "Continue"),
        ActivityStep::Injected {
            text: "Continue".to_owned(),
            submit: true,
        },
    ];
    assert_eq!(
        line(
            "D-Pad Up",
            &Action::SendPrompt("Continue".to_owned()),
            &sent
        ),
        "D-Pad Up · Send prompt → sent \"Continue\" to cmux ws 11"
    );
    let typed = [
        note(
            TranscriptKind::System,
            "Dictated into the remote session — send it with L1, ✕, or Enter there: fix it",
        ),
        ActivityStep::Injected {
            text: "fix it".to_owned(),
            submit: false,
        },
    ];
    assert_eq!(
        line("L2 Trigger", &Action::PushToTalkDraft, &typed),
        "L2 Trigger · Dictate → typed \"fix it\" into cmux ws 11"
    );
}

#[test]
fn unmapped_refused_errors_and_notes() {
    assert_eq!(line("F19", &Action::None, &[]), format!("F19 · {NO_JOB}"));
    let steps = [
        note(TranscriptKind::User, "Run it"),
        note(
            TranscriptKind::Error,
            "No Claude session is running. Choose a project folder to start one.",
        ),
    ];
    assert_eq!(
        press_entry("R2 Trigger", &Action::PushToTalk, &steps, &claude()).result,
        "No Claude session is running. Choose a project folder to start one."
    );
    let refused = [ActivityStep::Refused {
        reason: "the prompt box is empty".to_owned(),
    }];
    assert_eq!(
        press_entry("L1", &Action::SendDraft, &refused, &claude()).result,
        "the prompt box is empty"
    );
    let note_only = [note(TranscriptKind::System, "Model → opus")];
    assert_eq!(
        line("Triangle", &Action::CycleModel, &note_only),
        "Triangle · Cycle model → Model → opus"
    );
    for (action, result) in [
        (Action::StopSpeaking, "stopped speaking"),
        (Action::ReplayLastReply, "replayed the last reply"),
        (Action::ShowWindow, "showed the window"),
        (Action::SendDraft, "sent what's in the prompt box"),
        (Action::NewSession, "done"),
    ] {
        assert_eq!(press_entry("x", &action, &[], &claude()).result, result);
    }
}

#[test]
fn hooks_give_status_lines() {
    let line = |kind, text| hook_entry(kind, text, Some("/Users/me/my-app")).map(|e| e.line());
    assert_eq!(
        line(HookKind::Stop, None),
        Some("Claude Code · my-app → finished".to_owned())
    );
    assert_eq!(
        line(HookKind::UserPromptSubmit, Some("hi")),
        Some("Claude Code · my-app → started working".to_owned())
    );
    assert_eq!(
        line(
            HookKind::Notification,
            Some("Claude needs your permission to use Bash")
        ),
        Some("Claude Code · my-app → Claude needs your permission to use Bash".to_owned())
    );
    assert_eq!(
        line(HookKind::Notification, Some("  ")),
        Some("Claude Code · my-app → needs your attention".to_owned())
    );
    assert_eq!(
        line(HookKind::SessionEnd, None),
        Some("Claude Code · my-app → session ended".to_owned())
    );
    assert_eq!(line(HookKind::PostToolUse, Some("Bash")), None);
    let entry = hook_entry(HookKind::Stop, None, None);
    assert_eq!(
        entry.as_ref().map(ActivityEntry::line),
        Some("Claude Code · finished".to_owned())
    );
    assert_eq!(entry.map(|e| e.kind), Some(ActivityKind::Status));
}

#[test]
fn a_failed_delivery_is_its_own_entry() {
    let entry = delivery_failed_entry("cmux ws 11", " Couldn't find the cmux CLI. ");
    assert_eq!(entry.kind, ActivityKind::Failure);
    assert_eq!(
        entry.line(),
        "Remote Control · cmux ws 11 → Couldn't find the cmux CLI."
    );
    assert_eq!(delivery_failed_entry("frontmost", "").result, REMOTE_FAILED);
}

#[test]
fn an_error_note_outside_a_press_is_a_failure_line() {
    // DESIGN v2.59 F: the window draws no transcript, so an Error note no
    // press owns is a line of its own, naming where input goes.
    let entry = error_note_entry(
        &claude(),
        false,
        "  No Claude session is running — send a message to start one.  ",
    )
    .expect("a message makes an entry");
    assert_eq!(entry.kind, ActivityKind::Failure);
    assert_eq!(entry.action, "");
    assert_eq!(
        entry.line(),
        "Claude Code · No Claude session is running — send a message to start one."
    );
    let acp = ActivityTarget {
        harness: harness_target("acp", "opencode"),
        remote: remote_target("frontmost", None, None, None),
    };
    assert_eq!(
        error_note_entry(&acp, false, "The agent stopped.").map(|e| e.line()),
        Some("opencode (ACP) · The agent stopped.".to_owned())
    );
    // Remote mode names the remote target, never the harness PowerUp
    // doesn't run there.
    assert_eq!(
        error_note_entry(&claude(), true, "Speech recognition isn't allowed yet.")
            .map(|e| e.line()),
        Some("cmux ws 11 · Speech recognition isn't allowed yet.".to_owned())
    );
    assert_eq!(
        error_note_entry(&acp, true, "x").map(|e| e.control),
        Some("frontmost".to_owned())
    );
    assert_eq!(error_note_entry(&claude(), false, ""), None);
    assert_eq!(error_note_entry(&claude(), true, " \t\n"), None);
}

#[test]
fn the_feed_keeps_the_newest_twenty() {
    let mut feed: Vec<ActivityEntry> = Vec::new();
    for index in 0..25 {
        feed = record(
            &feed,
            press_entry(&format!("press {index}"), &Action::None, &[], &claude()),
        );
    }
    assert_eq!(ACTIVITY_LIMIT, 20);
    assert_eq!(feed.len(), 20);
    let controls: Vec<&str> = feed.iter().map(|e| e.control.as_str()).collect();
    assert_eq!(controls.first(), Some(&"press 24"));
    assert_eq!(controls.last(), Some(&"press 5"));
}
