//! The hold rule (DESIGN v2.7 C): what a press or release on the active
//! controller does to the voice capture. Only the active controller can
//! start a hold, so there is no cross-device arbitration; ownership is the
//! control that started the hold.
//!
//! The state is a value the caller keeps and passes back in. Nothing here
//! knows about controller callbacks, the speech recognizer or haptics: the
//! OS app applies the effect it gets back.
//!
//! The Buttons editor's test mode ([`TestModeState`], DESIGN v2.55) runs the
//! same rule on a tracker of its own and only reports the effect.

use crate::action::Action;
use crate::intent::{intent_for, ControlPhase, Intent, VoiceCaptureMode};

/// The hold tracker's whole state: the control that started the running
/// hold, or `None` when the active controller owns no capture.
///
/// [`HoldState::step`] and [`HoldState::release_all`] clear the owner when
/// they end or cancel a capture. When a capture ends anywhere else (a toggle
/// stop, a denied speech permission, a vanished microphone), the caller must
/// replace its state with `HoldState::default()`, or a stale owner would
/// cancel the next capture (HK-032).
#[derive(Debug, Clone, Default, PartialEq, Eq, Hash)]
pub struct HoldState {
    pub owner: Option<String>,
}

/// What one input does to the voice capture. Name for name with the Swift
/// app's `HoldEffect`.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub enum HoldEffect {
    /// Start recording; the mode decides send-on-end or draft.
    BeginCapture(VoiceCaptureMode),
    /// The owner released: finish the capture normally.
    EndCapture,
    /// A second hold press while the controller owns a capture: the partial
    /// capture is discarded without sending or drafting.
    CancelCapture,
    /// A non-hold action fired: the caller hands its intent to the
    /// dispatcher.
    Deliver(Intent),
    /// Nothing to do: an unrelated release, a press with nothing to start,
    /// or a hold press during a capture the controller does not own.
    Ignore,
}

impl HoldEffect {
    /// The Swift case name (`beginCapture`, `endCapture`, `cancelCapture`,
    /// `deliver`, `ignore`), which the fixtures use.
    pub fn name(&self) -> &'static str {
        match self {
            HoldEffect::BeginCapture(_) => "beginCapture",
            HoldEffect::EndCapture => "endCapture",
            HoldEffect::CancelCapture => "cancelCapture",
            HoldEffect::Deliver(_) => "deliver",
            HoldEffect::Ignore => "ignore",
        }
    }
}

/// One input's outcome: the state to keep and the effect to apply.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct HoldStep {
    pub state: HoldState,
    pub effect: HoldEffect,
}

impl HoldState {
    /// The effect of one input from the active controller.
    ///
    /// A release ends the capture only when `control_id` is the owner,
    /// whatever the control is mapped to now: a mapping edit mid-hold must
    /// not strand the recorder. Every other release, including both releases
    /// after a cancel, is ignored.
    ///
    /// A press of a non-hold action delivers its intent (or is ignored for
    /// [`Action::None`]) and leaves the owner alone. A hold press while the
    /// controller owns a capture cancels it and clears the owner, so neither
    /// control's later release can send the half sentence.
    /// `toggle_capture_active` says a capture started by a source with no
    /// press/release pair (the keyboard, the mic button) is running; the
    /// controller never owned it, so a hold press then is ignored rather
    /// than treated as a second hold. Otherwise a hold press begins a
    /// capture in the action's mode and records the control as the owner.
    pub fn step(
        &self,
        action: &Action,
        control_id: &str,
        phase: ControlPhase,
        toggle_capture_active: bool,
    ) -> HoldStep {
        match phase {
            ControlPhase::Ended => {
                if self.owner.as_deref() == Some(control_id) {
                    HoldStep::idle(HoldEffect::EndCapture)
                } else {
                    self.unchanged(HoldEffect::Ignore)
                }
            }
            ControlPhase::Began => {
                let Some(mode) = action.capture_mode() else {
                    let effect = intent_for(action, ControlPhase::Began)
                        .map_or(HoldEffect::Ignore, HoldEffect::Deliver);
                    return self.unchanged(effect);
                };
                if self.owner.is_some() {
                    HoldStep::idle(HoldEffect::CancelCapture)
                } else if toggle_capture_active {
                    self.unchanged(HoldEffect::Ignore)
                } else {
                    HoldStep {
                        state: HoldState {
                            owner: Some(control_id.to_owned()),
                        },
                        effect: HoldEffect::BeginCapture(mode),
                    }
                }
            }
        }
    }

    /// Ends a hold the controller owns when it can no longer be released
    /// normally: the controller disconnected, or the Controller slot
    /// changed. It ends, never cancels (HK-031): the user was still holding,
    /// so what they said is kept. A toggle-started capture is left alone.
    pub fn release_all(&self) -> HoldStep {
        if self.owner.is_some() {
            HoldStep::idle(HoldEffect::EndCapture)
        } else {
            self.unchanged(HoldEffect::Ignore)
        }
    }

    fn unchanged(&self, effect: HoldEffect) -> HoldStep {
        HoldStep {
            state: self.clone(),
            effect,
        }
    }
}

impl HoldStep {
    fn idle(effect: HoldEffect) -> HoldStep {
        HoldStep {
            state: HoldState::default(),
            effect,
        }
    }
}

/// The Buttons editor's test mode (DESIGN v2.55): presses run through the
/// mapping and the hold rule as live ones do, but on a tracker of their own,
/// and the effect is reported, never applied. The live [`HoldState`] is
/// never read or written while it is on.
///
/// `down` holds the hold-control ids that are down now, sorted and without
/// duplicates: a pad's raw control id, or `<profile>/<control>` for a key
/// source (macOS `KeySourceService.holdControl`, the Tauri app's
/// `KEY_HOLD_PREFIX`).
#[derive(Debug, Clone, Default, PartialEq, Eq, Hash)]
pub struct TestModeState {
    pub hold: HoldState,
    pub down: Vec<String>,
}

/// What one press or release in test mode would have done.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct PressReport {
    pub control_id: String,
    pub phase: ControlPhase,
    pub action: Action,
    /// The effect the hold rule gives; reported, never applied.
    pub effect: HoldEffect,
}

/// One input's outcome in test mode: the state to keep and the report.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct TestModeStep {
    pub state: TestModeState,
    pub report: PressReport,
}

impl TestModeState {
    /// One input in test mode. The effect is exactly [`HoldState::step`]
    /// on test mode's own tracker, so the hold rule and cancel-both read
    /// as they would live. A press adds `control_id` to `down`, a release
    /// takes it out (a release of a control that isn't down leaves `down`
    /// as it is).
    pub fn step(
        &self,
        action: &Action,
        control_id: &str,
        phase: ControlPhase,
        toggle_capture_active: bool,
    ) -> TestModeStep {
        let hold = self
            .hold
            .step(action, control_id, phase, toggle_capture_active);
        let mut down = self.down.clone();
        let place = down.binary_search_by(|id| id.as_str().cmp(control_id));
        match (phase, place) {
            (ControlPhase::Began, Err(at)) => down.insert(at, control_id.to_owned()),
            (ControlPhase::Ended, Ok(at)) => {
                down.remove(at);
            }
            _ => {}
        }
        TestModeStep {
            state: TestModeState {
                hold: hold.state,
                down,
            },
            report: PressReport {
                control_id: control_id.to_owned(),
                phase,
                action: action.clone(),
                effect: hold.effect,
            },
        }
    }

    /// The Controller slot changed: every control of the pad that left is
    /// up. Only the ids starting with `key_prefix` (a key source's) stay
    /// down, and a test hold one of the pad's controls owned is dropped
    /// (nothing is reported: nothing ran). A key's test hold is kept, as a
    /// live one is (macOS `isKeySourceHold`).
    pub fn release_controller(&self, key_prefix: &str) -> TestModeState {
        let keeps = |id: &str| !key_prefix.is_empty() && id.starts_with(key_prefix);
        let hold = match self.hold.owner.as_deref() {
            Some(owner) if !keeps(owner) => HoldState::default(),
            _ => self.hold.clone(),
        };
        TestModeState {
            hold,
            down: self.down.iter().filter(|id| keeps(id)).cloned().collect(),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Swift's `HoldEffect` cases in declaration order. The match has no
    /// wildcard, so a sixth variant fails to compile here until it is given
    /// a Swift name.
    #[test]
    fn effect_names_match_swift() {
        let every = [
            HoldEffect::BeginCapture(VoiceCaptureMode::Send),
            HoldEffect::EndCapture,
            HoldEffect::CancelCapture,
            HoldEffect::Deliver(Intent::Approve),
            HoldEffect::Ignore,
        ];
        for effect in &every {
            match effect {
                HoldEffect::BeginCapture(_)
                | HoldEffect::EndCapture
                | HoldEffect::CancelCapture
                | HoldEffect::Deliver(_)
                | HoldEffect::Ignore => {}
            }
        }
        assert_eq!(
            every.iter().map(HoldEffect::name).collect::<Vec<_>>(),
            [
                "beginCapture",
                "endCapture",
                "cancelCapture",
                "deliver",
                "ignore"
            ]
        );
    }

    #[test]
    fn a_step_never_mutates_the_state_it_was_given() {
        let idle = HoldState::default();
        let began = idle.step(&Action::PushToTalk, "r2", ControlPhase::Began, false);
        assert_eq!(idle, HoldState::default());
        assert_eq!(began.state.owner.as_deref(), Some("r2"));
    }

    fn is_sorted_set(down: &[String]) -> bool {
        down.windows(2).all(|pair| pair[0] < pair[1])
    }

    #[test]
    fn a_test_step_never_mutates_the_state_it_was_given() {
        let idle = TestModeState::default();
        let began = idle.step(&Action::PushToTalk, "r2", ControlPhase::Began, false);
        assert_eq!(idle, TestModeState::default());
        assert_eq!(began.state.hold.owner.as_deref(), Some("r2"));
        assert_eq!(began.state.down, ["r2"]);
        assert_eq!(
            began.report,
            PressReport {
                control_id: String::from("r2"),
                phase: ControlPhase::Began,
                action: Action::PushToTalk,
                effect: HoldEffect::BeginCapture(VoiceCaptureMode::Send),
            }
        );
    }

    #[test]
    fn down_stays_sorted_without_duplicates() {
        let mut state = TestModeState::default();
        for id in ["r2", "cross", "keyboard/f13", "l2", "cross", "r2", "a"] {
            state = state
                .step(&Action::None, id, ControlPhase::Began, false)
                .state;
            assert!(is_sorted_set(&state.down), "{:?}", state.down);
        }
        assert_eq!(state.down, ["a", "cross", "keyboard/f13", "l2", "r2"]);
        state = state
            .step(&Action::None, "l2", ControlPhase::Ended, false)
            .state;
        assert_eq!(state.down, ["a", "cross", "keyboard/f13", "r2"]);
    }

    #[test]
    fn a_release_of_a_control_that_is_not_down_leaves_down_alone() {
        let state = TestModeState {
            hold: HoldState::default(),
            down: vec![String::from("cross")],
        };
        let step = state.step(&Action::Approve, "circle", ControlPhase::Ended, false);
        assert_eq!(step.state, state);
        assert_eq!(step.report.effect, HoldEffect::Ignore);
    }

    #[test]
    fn the_test_effect_is_the_hold_rules() {
        let cases = [
            (Action::Approve, ControlPhase::Began, false),
            (Action::PushToTalkDraft, ControlPhase::Began, false),
            (Action::PushToTalk, ControlPhase::Began, true),
            (Action::None, ControlPhase::Began, false),
            (Action::PushToTalk, ControlPhase::Ended, false),
        ];
        for owner in [None, Some(String::from("r2"))] {
            for (action, phase, toggle) in &cases {
                let hold = HoldState {
                    owner: owner.clone(),
                };
                let state = TestModeState {
                    hold: hold.clone(),
                    down: Vec::new(),
                };
                let live = hold.step(action, "r2", *phase, *toggle);
                let test = state.step(action, "r2", *phase, *toggle);
                assert_eq!(test.report.effect, live.effect);
                assert_eq!(test.state.hold, live.state);
            }
        }
    }

    #[test]
    fn a_slot_change_keeps_only_the_keys() {
        let state = TestModeState {
            hold: HoldState {
                owner: Some(String::from("r2")),
            },
            down: vec![
                String::from("cross"),
                String::from("keyboard/f13"),
                String::from("r2"),
            ],
        };
        let after = state.release_controller("keyboard/");
        assert_eq!(after.hold, HoldState::default());
        assert_eq!(after.down, ["keyboard/f13"]);

        let key_hold = TestModeState {
            hold: HoldState {
                owner: Some(String::from("keyboard/f13")),
            },
            down: vec![String::from("keyboard/f13"), String::from("r2")],
        };
        let after = key_hold.release_controller("keyboard/");
        assert_eq!(after.hold, key_hold.hold, "a key's test hold is the key's");
        assert_eq!(after.down, ["keyboard/f13"]);
        assert_eq!(
            key_hold.release_controller(""),
            TestModeState::default(),
            "no prefix: nothing is a key's"
        );
    }
}
