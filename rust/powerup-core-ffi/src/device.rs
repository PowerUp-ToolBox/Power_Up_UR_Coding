//! The device half of the device layer (slice 2.2): the Controller slot rule
//! and the hold rule, and the Buttons editor's test mode (DESIGN v2.55).
//!
//! As in `mapping`, the types are the uniffi faces of their `powerup-core`
//! twins with a `Core` prefix (DESIGN v2.11 B), converted both ways with
//! exhaustive matches. The hold state is a value: Swift passes it in and
//! keeps the one that comes back, so the bridge holds no state of its own.

use powerup_core::hold::{
    HoldEffect, HoldState, HoldStep, PressReport, TestModeState, TestModeStep,
};
use powerup_core::slots::{self, ConnectedController};

use crate::mapping::{CoreAction, CoreControlPhase, CoreIntent, CoreVoiceCaptureMode};
use crate::{contain, CoreBridgeError};

/// A controller that is connected right now.
#[derive(Debug, Clone, PartialEq, Eq, Hash, uniffi::Record)]
pub struct CoreConnectedController {
    pub id: String,
    pub profile_id: String,
    pub display_name: String,
}

/// The hold tracker's whole state: the control that owns the running hold.
#[derive(Debug, Clone, Default, PartialEq, Eq, Hash, uniffi::Record)]
pub struct CoreHoldState {
    pub owner: Option<String>,
}

/// What one input does to the voice capture, case for case with
/// `powerup_core::hold::HoldEffect`.
#[derive(Debug, Clone, PartialEq, Eq, Hash, uniffi::Enum)]
pub enum CoreHoldEffect {
    BeginCapture { mode: CoreVoiceCaptureMode },
    EndCapture,
    CancelCapture,
    Deliver { intent: CoreIntent },
    Ignore,
}

/// One input's outcome: the state to keep and the effect to apply.
#[derive(Debug, Clone, PartialEq, Eq, Hash, uniffi::Record)]
pub struct CoreHoldStep {
    pub state: CoreHoldState,
    pub effect: CoreHoldEffect,
}

impl From<ConnectedController> for CoreConnectedController {
    fn from(controller: ConnectedController) -> Self {
        CoreConnectedController {
            id: controller.id,
            profile_id: controller.profile_id,
            display_name: controller.display_name,
        }
    }
}

impl From<CoreConnectedController> for ConnectedController {
    fn from(controller: CoreConnectedController) -> Self {
        ConnectedController {
            id: controller.id,
            profile_id: controller.profile_id,
            display_name: controller.display_name,
        }
    }
}

impl From<HoldState> for CoreHoldState {
    fn from(state: HoldState) -> Self {
        CoreHoldState { owner: state.owner }
    }
}

impl From<CoreHoldState> for HoldState {
    fn from(state: CoreHoldState) -> Self {
        HoldState { owner: state.owner }
    }
}

impl From<HoldEffect> for CoreHoldEffect {
    fn from(effect: HoldEffect) -> Self {
        match effect {
            HoldEffect::BeginCapture(mode) => CoreHoldEffect::BeginCapture { mode: mode.into() },
            HoldEffect::EndCapture => CoreHoldEffect::EndCapture,
            HoldEffect::CancelCapture => CoreHoldEffect::CancelCapture,
            HoldEffect::Deliver(intent) => CoreHoldEffect::Deliver {
                intent: intent.into(),
            },
            HoldEffect::Ignore => CoreHoldEffect::Ignore,
        }
    }
}

impl From<CoreHoldEffect> for HoldEffect {
    fn from(effect: CoreHoldEffect) -> Self {
        match effect {
            CoreHoldEffect::BeginCapture { mode } => HoldEffect::BeginCapture(mode.into()),
            CoreHoldEffect::EndCapture => HoldEffect::EndCapture,
            CoreHoldEffect::CancelCapture => HoldEffect::CancelCapture,
            CoreHoldEffect::Deliver { intent } => HoldEffect::Deliver(intent.into()),
            CoreHoldEffect::Ignore => HoldEffect::Ignore,
        }
    }
}

impl From<HoldStep> for CoreHoldStep {
    fn from(step: HoldStep) -> Self {
        CoreHoldStep {
            state: step.state.into(),
            effect: step.effect.into(),
        }
    }
}

/// Test mode's whole state (`hold::TestModeState`): the test tracker's
/// owner and the hold-control ids that are down, sorted.
#[derive(Debug, Clone, Default, PartialEq, Eq, Hash, uniffi::Record)]
pub struct CoreTestModeState {
    pub owner: Option<String>,
    pub down: Vec<String>,
}

/// What one press or release in test mode would have done
/// (`hold::PressReport`).
#[derive(Debug, Clone, PartialEq, Eq, Hash, uniffi::Record)]
pub struct CorePressReport {
    pub control_id: String,
    pub phase: CoreControlPhase,
    pub action: CoreAction,
    pub effect: CoreHoldEffect,
}

/// One input's outcome in test mode: the state to keep and the report.
#[derive(Debug, Clone, PartialEq, Eq, Hash, uniffi::Record)]
pub struct CoreTestModeStep {
    pub state: CoreTestModeState,
    pub report: CorePressReport,
}

impl From<TestModeState> for CoreTestModeState {
    fn from(state: TestModeState) -> Self {
        CoreTestModeState {
            owner: state.hold.owner,
            down: state.down,
        }
    }
}

impl From<CoreTestModeState> for TestModeState {
    fn from(state: CoreTestModeState) -> Self {
        TestModeState {
            hold: HoldState { owner: state.owner },
            down: state.down,
        }
    }
}

impl From<PressReport> for CorePressReport {
    fn from(report: PressReport) -> Self {
        CorePressReport {
            control_id: report.control_id,
            phase: report.phase.into(),
            action: report.action.into(),
            effect: report.effect.into(),
        }
    }
}

impl From<TestModeStep> for CoreTestModeStep {
    fn from(step: TestModeStep) -> Self {
        CoreTestModeStep {
            state: step.state.into(),
            report: step.report.into(),
        }
    }
}

/// The controller that fills the Controller slot, or none when it is empty
/// (`slots::select_active_controller`; HK-016, HK-017).
#[uniffi::export]
pub fn select_active_controller(
    most_recently_connected_first: Vec<CoreConnectedController>,
    pinned_id: Option<String>,
) -> Result<Option<CoreConnectedController>, CoreBridgeError> {
    contain(|| {
        let connected: Vec<ConnectedController> = most_recently_connected_first
            .into_iter()
            .map(Into::into)
            .collect();
        Ok(
            slots::select_active_controller(&connected, pinned_id.as_deref())
                .cloned()
                .map(Into::into),
        )
    })
}

/// The id and picker name of a controller that just connected
/// (`slots::connection_identity`, HK-015).
#[derive(Debug, Clone, PartialEq, Eq, uniffi::Record)]
pub struct CoreConnectionIdentity {
    pub id: String,
    pub display_name: String,
}

#[uniffi::export]
pub fn connection_identity(
    kind: String,
    name: String,
    taken: Vec<String>,
) -> Result<CoreConnectionIdentity, CoreBridgeError> {
    contain(|| {
        let taken: std::collections::BTreeSet<String> = taken.into_iter().collect();
        let (id, display_name) = slots::connection_identity(&kind, &name, &taken);
        Ok(CoreConnectionIdentity { id, display_name })
    })
}

/// The effect of one input from the active controller, and the state to keep
/// (`hold::HoldState::step`).
#[uniffi::export]
pub fn hold_tracker_step(
    state: CoreHoldState,
    action: CoreAction,
    control_id: String,
    phase: CoreControlPhase,
    toggle_capture_active: bool,
) -> Result<CoreHoldStep, CoreBridgeError> {
    contain(|| {
        let state = HoldState::from(state);
        Ok(state
            .step(
                &action.into(),
                &control_id,
                phase.into(),
                toggle_capture_active,
            )
            .into())
    })
}

/// Ends a hold the active controller owns when it can no longer be released
/// normally (`hold::HoldState::release_all`).
#[uniffi::export]
pub fn hold_tracker_release_all(state: CoreHoldState) -> Result<CoreHoldStep, CoreBridgeError> {
    contain(|| Ok(HoldState::from(state).release_all().into()))
}

/// One input in the Buttons editor's test mode (`hold::TestModeState::step`):
/// the state to keep and what the input would have done. Nothing is
/// applied (DESIGN v2.55).
#[uniffi::export]
pub fn test_mode_step(
    state: CoreTestModeState,
    action: CoreAction,
    control_id: String,
    phase: CoreControlPhase,
    toggle_capture_active: bool,
) -> Result<CoreTestModeStep, CoreBridgeError> {
    contain(|| {
        let state = TestModeState::from(state);
        Ok(state
            .step(
                &action.into(),
                &control_id,
                phase.into(),
                toggle_capture_active,
            )
            .into())
    })
}

#[cfg(test)]
mod tests {
    use powerup_core::intent::{Intent, VoiceCaptureMode};

    use super::*;

    #[test]
    fn every_effect_round_trips_through_the_bridge_type() {
        let every = [
            HoldEffect::BeginCapture(VoiceCaptureMode::Send),
            HoldEffect::BeginCapture(VoiceCaptureMode::Draft),
            HoldEffect::EndCapture,
            HoldEffect::CancelCapture,
            HoldEffect::Deliver(Intent::SendPrompt("Continue".to_string())),
            HoldEffect::Ignore,
        ];
        for effect in every {
            assert_eq!(
                HoldEffect::from(CoreHoldEffect::from(effect.clone())),
                effect
            );
        }
        for owner in [None, Some("r2".to_string())] {
            let state = HoldState { owner };
            assert_eq!(HoldState::from(CoreHoldState::from(state.clone())), state);
        }
        let controller = ConnectedController {
            id: "pad-1".to_string(),
            profile_id: "dualsense".to_string(),
            display_name: "DualSense".to_string(),
        };
        assert_eq!(
            ConnectedController::from(CoreConnectedController::from(controller.clone())),
            controller
        );
    }

    #[test]
    fn test_mode_types_round_trip_through_the_bridge() {
        for state in [
            TestModeState::default(),
            TestModeState {
                hold: HoldState {
                    owner: Some("r2".to_string()),
                },
                down: vec!["keyboard/f13".to_string(), "r2".to_string()],
            },
        ] {
            assert_eq!(
                TestModeState::from(CoreTestModeState::from(state.clone())),
                state
            );
        }
        let report = PressReport {
            control_id: "r2".to_string(),
            phase: powerup_core::intent::ControlPhase::Began,
            action: powerup_core::action::Action::PushToTalk,
            effect: HoldEffect::BeginCapture(VoiceCaptureMode::Send),
        };
        assert_eq!(
            CorePressReport::from(report),
            CorePressReport {
                control_id: "r2".to_string(),
                phase: CoreControlPhase::Began,
                action: CoreAction::PushToTalk,
                effect: CoreHoldEffect::BeginCapture {
                    mode: CoreVoiceCaptureMode::Send
                },
            }
        );
    }

    #[test]
    fn the_test_mode_rule_answers_like_the_core() {
        let began = test_mode_step(
            CoreTestModeState::default(),
            CoreAction::PushToTalk,
            "r2".to_string(),
            CoreControlPhase::Began,
            false,
        );
        let owned = CoreTestModeState {
            owner: Some("r2".to_string()),
            down: vec!["r2".to_string()],
        };
        assert_eq!(
            began,
            Ok(CoreTestModeStep {
                state: owned.clone(),
                report: CorePressReport {
                    control_id: "r2".to_string(),
                    phase: CoreControlPhase::Began,
                    action: CoreAction::PushToTalk,
                    effect: CoreHoldEffect::BeginCapture {
                        mode: CoreVoiceCaptureMode::Send
                    },
                },
            })
        );
        let cancelled = test_mode_step(
            owned,
            CoreAction::PushToTalk,
            "l2".to_string(),
            CoreControlPhase::Began,
            false,
        );
        assert_eq!(
            cancelled.map(|step| (step.state, step.report.effect)),
            Ok((
                CoreTestModeState {
                    owner: None,
                    down: vec!["l2".to_string(), "r2".to_string()],
                },
                CoreHoldEffect::CancelCapture
            ))
        );
    }

    fn pad(id: &str, name: &str) -> CoreConnectedController {
        CoreConnectedController {
            id: id.to_string(),
            profile_id: "dualsense".to_string(),
            display_name: name.to_string(),
        }
    }

    #[test]
    fn the_slot_rule_answers_like_the_core() {
        let connected = vec![
            pad("couch", "Couch"),
            pad("desk", "Desk"),
            pad("desk", "Twin"),
        ];
        let select = |pin: Option<&str>| {
            select_active_controller(connected.clone(), pin.map(str::to_string))
        };
        assert_eq!(select(None), Ok(Some(pad("couch", "Couch"))));
        assert_eq!(select(Some("desk")), Ok(Some(pad("desk", "Desk"))));
        assert_eq!(select(Some("gone")), Ok(None));
        assert_eq!(select(Some("")), Ok(None));
        assert_eq!(select_active_controller(Vec::new(), None), Ok(None));
    }

    #[test]
    fn the_hold_rule_answers_like_the_core() {
        let idle = CoreHoldState::default();
        let began = hold_tracker_step(
            idle.clone(),
            CoreAction::PushToTalkDraft,
            "r2".to_string(),
            CoreControlPhase::Began,
            false,
        );
        let owned = CoreHoldState {
            owner: Some("r2".to_string()),
        };
        assert_eq!(
            began,
            Ok(CoreHoldStep {
                state: owned.clone(),
                effect: CoreHoldEffect::BeginCapture {
                    mode: CoreVoiceCaptureMode::Draft
                },
            })
        );
        assert_eq!(
            hold_tracker_step(
                owned.clone(),
                CoreAction::Approve,
                "cross".to_string(),
                CoreControlPhase::Began,
                false,
            ),
            Ok(CoreHoldStep {
                state: owned.clone(),
                effect: CoreHoldEffect::Deliver {
                    intent: CoreIntent::Approve
                },
            })
        );
        assert_eq!(
            hold_tracker_step(
                owned.clone(),
                CoreAction::PushToTalk,
                "l2".to_string(),
                CoreControlPhase::Began,
                false,
            ),
            Ok(CoreHoldStep {
                state: idle.clone(),
                effect: CoreHoldEffect::CancelCapture,
            })
        );
        assert_eq!(
            hold_tracker_release_all(owned),
            Ok(CoreHoldStep {
                state: idle.clone(),
                effect: CoreHoldEffect::EndCapture,
            })
        );
        assert_eq!(
            hold_tracker_release_all(idle.clone()),
            Ok(CoreHoldStep {
                state: idle,
                effect: CoreHoldEffect::Ignore,
            })
        );
    }
}

// MARK: keys (DESIGN v2.21)

/// One key event, the uniffi face of `powerup_core::keys::KeyEvent`.
#[derive(Debug, Clone, PartialEq, Eq, Hash, uniffi::Record)]
pub struct CoreKeyEvent {
    pub key: String,
    pub down: bool,
    pub is_repeat: bool,
    pub has_command_modifier: bool,
}

/// The keys held right now, in press order.
#[derive(Debug, Clone, Default, PartialEq, Eq, Hash, uniffi::Record)]
pub struct CoreKeyState {
    pub held: Vec<String>,
}

/// One key event's outcome: the state to keep, and the control and phase to
/// hand the hold rule, or none.
#[derive(Debug, Clone, PartialEq, Eq, Hash, uniffi::Record)]
pub struct CoreKeyStep {
    pub state: CoreKeyState,
    pub control: Option<String>,
    pub phase: Option<CoreControlPhase>,
}

/// What one key event from the profile does (`keys::KeyState::step`).
#[uniffi::export]
pub fn key_step(
    profile_id: String,
    state: CoreKeyState,
    event: CoreKeyEvent,
) -> Result<CoreKeyStep, CoreBridgeError> {
    contain(|| {
        let state = powerup_core::keys::KeyState { held: state.held };
        let event = powerup_core::keys::KeyEvent {
            key: event.key,
            down: event.down,
            is_repeat: event.is_repeat,
            has_command_modifier: event.has_command_modifier,
        };
        let step = state.step(&profile_id, &event);
        let (control, phase) = match step.phase {
            Some((control, phase)) => (Some(control), Some(phase.into())),
            None => (None, None),
        };
        Ok(CoreKeyStep {
            state: CoreKeyState {
                held: step.state.held,
            },
            control,
            phase,
        })
    })
}

/// The releases to deliver when the key source stops: every held key, in
/// press order (`keys::KeyState::release_all`).
#[uniffi::export]
pub fn key_release_all(state: CoreKeyState) -> Result<Vec<String>, CoreBridgeError> {
    contain(|| Ok(powerup_core::keys::KeyState { held: state.held }.release_all()))
}
