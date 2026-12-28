//! Key presses to control phases (spec #107, DESIGN v2.21): what one key
//! event from the keyboard or media-keys profile does, before the hold rule
//! sees it.
//!
//! A key reports a down, any number of autorepeat downs while held, and an
//! up. Only the first down of a hold is a press and only the up of a key
//! that was pressed is a release, so one hold of F13 is exactly one capture
//! however long the key repeats. A key pressed together with ⌘, ⌃ or ⌥ is
//! someone's shortcut, not a press; its release is still honoured if the
//! press was taken. The state is a value the caller keeps, as for the hold
//! tracker.

use crate::intent::ControlPhase;
use crate::profile::built_in_profile;

/// One key event, as an OS adapter reports it after naming the key by its
/// control id (`f13`, `play-pause`).
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct KeyEvent {
    /// The control id of the key on `profile_id`.
    pub key: String,
    /// True for a key down (an autorepeat included), false for a key up.
    pub down: bool,
    /// True for an autorepeat down.
    pub is_repeat: bool,
    /// True when ⌘, ⌃ or ⌥ (Ctrl or Alt on Windows and Linux) was held.
    /// Shift does not count: a pedal that sends ⇧F13 still presses F13.
    pub has_command_modifier: bool,
}

/// The keys of one profile that are held right now, in press order.
#[derive(Debug, Clone, Default, PartialEq, Eq, Hash)]
pub struct KeyState {
    pub held: Vec<String>,
}

/// One event's outcome: the state to keep and the control phase to hand the
/// hold rule, if any.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct KeyStep {
    pub state: KeyState,
    pub phase: Option<(String, ControlPhase)>,
}

impl KeyState {
    /// What `event` from the profile `profile_id` does. A key the profile
    /// does not have, an autorepeat, a second down of a held key, a down with
    /// a command modifier and an up of a key that is not held all do nothing.
    pub fn step(&self, profile_id: &str, event: &KeyEvent) -> KeyStep {
        let known = built_in_profile(profile_id)
            .is_some_and(|profile| profile.controls.iter().any(|c| c.id == event.key));
        self.step_known(known, event)
    }

    /// [`KeyState::step`] for a profile whose controls come from config (the
    /// Shortcuts device, DESIGN v2.74 C): `known` says whether the event's
    /// key is one of its controls now. A shortcut's event comes with
    /// `has_command_modifier: false`, since the chord is the whole point.
    pub fn step_known(&self, known: bool, event: &KeyEvent) -> KeyStep {
        let held = self.held.iter().any(|key| key == &event.key);
        let mut state = self.clone();
        let phase = if !known {
            None
        } else if event.down {
            if event.is_repeat || held || event.has_command_modifier {
                None
            } else {
                state.held.push(event.key.clone());
                Some((event.key.clone(), ControlPhase::Began))
            }
        } else if held {
            state.held.retain(|key| key != &event.key);
            Some((event.key.clone(), ControlPhase::Ended))
        } else {
            None
        };
        KeyStep { state, phase }
    }

    /// The releases to deliver when the source stops (the profile is turned
    /// off, the event tap is disabled): every held key, in press order. The
    /// state to keep afterwards is `KeyState::default()`.
    pub fn release_all(&self) -> Vec<String> {
        self.held.clone()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn key(key: &str, down: bool) -> KeyEvent {
        KeyEvent {
            key: key.to_owned(),
            down,
            is_repeat: false,
            has_command_modifier: false,
        }
    }

    #[test]
    fn a_held_key_is_one_press_and_one_release() {
        let mut state = KeyState::default();
        let mut phases = Vec::new();
        let repeat = KeyEvent {
            is_repeat: true,
            ..key("f13", true)
        };
        for event in [key("f13", true), repeat.clone(), repeat, key("f13", false)] {
            let step = state.step("keyboard", &event);
            state = step.state;
            phases.extend(step.phase);
        }
        assert_eq!(
            phases,
            vec![
                ("f13".to_owned(), ControlPhase::Began),
                ("f13".to_owned(), ControlPhase::Ended)
            ]
        );
        assert!(state.held.is_empty());
    }

    #[test]
    fn a_known_key_steps_like_a_built_in_one() {
        let down = KeyState::default().step_known(true, &key("shortcut-1", true));
        assert_eq!(
            down.phase,
            Some(("shortcut-1".to_owned(), ControlPhase::Began))
        );
        assert_eq!(
            down.state.step_known(true, &key("shortcut-1", true)).phase,
            None
        );
        let up = down.state.step_known(true, &key("shortcut-1", false));
        assert_eq!(
            up.phase,
            Some(("shortcut-1".to_owned(), ControlPhase::Ended))
        );
        assert_eq!(
            KeyState::default()
                .step_known(false, &key("shortcut-1", true))
                .phase,
            None
        );
    }

    #[test]
    fn a_key_of_another_profile_is_ignored() {
        let step = KeyState::default().step("keyboard", &key("play-pause", true));
        assert_eq!(step.phase, None);
        assert!(step.state.held.is_empty());
    }
}
