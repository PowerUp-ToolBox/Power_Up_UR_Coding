//! The Shortcuts device (ADR 0020, DESIGN v2.74): the key table and labels,
//! the recording check and its words, the list edits, the profile, which
//! shortcuts are claimed and the key dedup, for the macOS app. A chord
//! crosses as its modifier names and `KeyboardEvent.code`; an OS as
//! `"macos"`, `"windows"` or `"linux"`, and any other name is an error.

use powerup_core::shortcuts::{
    self, Chord, ClaimInput, KeyboardShortcut, ShortcutHost, ShortcutOs, ShortcutRefusal,
};
use powerup_core::CoreError;

use crate::config::CoreAppConfig;
use crate::device::{CoreKeyEvent, CoreKeyState, CoreKeyStep};
use crate::mapping::CoreDeviceProfile;
use crate::{contain, CoreBridgeError};

/// A key combination: the modifier names (`ctrl`, `alt`, `shift`, `meta`)
/// and the key's `KeyboardEvent.code`.
#[derive(Debug, Clone, PartialEq, Eq, Hash, uniffi::Record)]
pub struct CoreChord {
    pub modifiers: Vec<String>,
    pub key: String,
}

/// One recorded shortcut, as `config.json` keeps it.
#[derive(Debug, Clone, PartialEq, Eq, Hash, uniffi::Record)]
pub struct CoreKeyboardShortcut {
    pub id: String,
    pub name: Option<String>,
    /// In canonical order: ctrl, alt, shift, meta.
    pub modifiers: Vec<String>,
    pub key: String,
    pub generation: u32,
}

/// What the check knows about the machine: its OS, the system shortcuts on
/// right now when the OS can say (macOS's symbolic hot keys; `None` falls
/// back to the core's list), and whether VoiceOver is on.
#[derive(Debug, Clone, PartialEq, Eq, uniffi::Record)]
pub struct CoreShortcutHost {
    pub os: String,
    pub system_chords: Option<Vec<CoreChord>>,
    pub voice_over: bool,
}

/// A recording check's verdict: the refusal's kind and words, or the
/// caution to show with an allowed chord (both `None` for a plain yes).
#[derive(Debug, Clone, PartialEq, Eq, uniffi::Record)]
pub struct CoreShortcutCheck {
    pub refusal: Option<String>,
    pub text: Option<String>,
    pub caution: Option<String>,
}

/// A list edit's result. On a refusal `config` is the one passed in and
/// `refusal`/`text` say why; otherwise `config` is the one to save, `id` the
/// shortcut it touched and `caution` the line to show, if any.
#[derive(Debug, Clone, PartialEq, uniffi::Record)]
pub struct CoreShortcutOutcome {
    pub config: CoreAppConfig,
    pub id: Option<String>,
    pub caution: Option<String>,
    pub refusal: Option<String>,
    pub text: Option<String>,
}

fn failed(message: String) -> CoreError {
    CoreError::Failed { message }
}

fn os(name: &str) -> Result<ShortcutOs, CoreError> {
    ShortcutOs::from_name(name).ok_or_else(|| failed(format!("unknown OS \"{name}\"")))
}

fn chord(chord: CoreChord) -> Result<Chord, CoreError> {
    let modifiers = shortcuts::modifiers_from_names(&chord.modifiers)
        .ok_or_else(|| failed(format!("unknown modifier in {:?}", chord.modifiers)))?;
    Ok(Chord {
        modifiers,
        key: chord.key,
    })
}

fn host(host: CoreShortcutHost) -> Result<ShortcutHost, CoreError> {
    Ok(ShortcutHost {
        os: os(&host.os)?,
        system_chords: host
            .system_chords
            .map(|list| list.into_iter().map(chord).collect::<Result<Vec<_>, _>>())
            .transpose()?,
        voice_over: host.voice_over,
    })
}

impl From<KeyboardShortcut> for CoreKeyboardShortcut {
    fn from(shortcut: KeyboardShortcut) -> Self {
        CoreKeyboardShortcut {
            modifiers: shortcuts::modifier_names(&shortcut.chord.modifiers)
                .into_iter()
                .map(str::to_owned)
                .collect(),
            key: shortcut.chord.key,
            id: shortcut.id,
            name: shortcut.name,
            generation: shortcut.generation,
        }
    }
}

/// The core shortcut, or `None` when a modifier name is unknown.
pub(crate) fn to_core_shortcut(shortcut: CoreKeyboardShortcut) -> Option<KeyboardShortcut> {
    Some(KeyboardShortcut {
        chord: Chord {
            modifiers: shortcuts::modifiers_from_names(&shortcut.modifiers)?,
            key: shortcut.key,
        },
        id: shortcut.id,
        name: shortcut.name,
        generation: shortcut.generation,
    })
}

fn to_core_list(list: Vec<CoreKeyboardShortcut>) -> Result<Vec<KeyboardShortcut>, CoreError> {
    list.into_iter()
        .map(|shortcut| {
            let id = shortcut.id.clone();
            to_core_shortcut(shortcut)
                .ok_or_else(|| failed(format!("shortcut {id} has an unknown modifier")))
        })
        .collect()
}

fn outcome(
    config: CoreAppConfig,
    os: ShortcutOs,
    result: Result<shortcuts::ShortcutChange, ShortcutRefusal>,
) -> CoreShortcutOutcome {
    match result {
        Ok(change) => CoreShortcutOutcome {
            config: change.config.into(),
            id: Some(change.id),
            caution: change.caution,
            refusal: None,
            text: None,
        },
        Err(refusal) => CoreShortcutOutcome {
            config,
            id: None,
            caution: None,
            refusal: Some(refusal.kind().to_owned()),
            text: Some(refusal.text(os)),
        },
    }
}

/// The chord as `os` labels it (`shortcuts::chord_label`).
#[uniffi::export]
pub fn shortcut_label(chord: CoreChord, os: String) -> Result<String, CoreBridgeError> {
    contain(|| Ok(shortcuts::chord_label(&self::chord(chord)?, self::os(&os)?)))
}

/// The chord's canonical text, `ctrl+alt+Space` (`shortcuts::chord_text`).
#[uniffi::export]
pub fn shortcut_chord_text(chord: CoreChord) -> Result<String, CoreBridgeError> {
    contain(|| Ok(shortcuts::chord_text(&self::chord(chord)?)))
}

/// A chord from its canonical text, or `None` (`shortcuts::parse_chord_text`).
#[uniffi::export]
pub fn shortcut_parse_chord(text: String) -> Result<Option<CoreChord>, CoreBridgeError> {
    contain(|| {
        Ok(shortcuts::parse_chord_text(&text).map(|chord| CoreChord {
            modifiers: shortcuts::modifier_names(&chord.modifiers)
                .into_iter()
                .map(str::to_owned)
                .collect(),
            key: chord.key,
        }))
    })
}

/// Whether `chord` may be recorded among `existing` (`except_id` left out
/// for a re-record), and the caution (`shortcuts::check_shortcut`).
#[uniffi::export]
pub fn shortcut_check(
    chord: CoreChord,
    existing: Vec<CoreKeyboardShortcut>,
    except_id: Option<String>,
    host: CoreShortcutHost,
) -> Result<CoreShortcutCheck, CoreBridgeError> {
    contain(|| {
        let host = self::host(host)?;
        let existing = to_core_list(existing)?;
        Ok(
            match shortcuts::check_shortcut(
                &self::chord(chord)?,
                &existing,
                except_id.as_deref(),
                &host,
            ) {
                Ok(caution) => CoreShortcutCheck {
                    refusal: None,
                    text: None,
                    caution,
                },
                Err(refusal) => CoreShortcutCheck {
                    refusal: Some(refusal.kind().to_owned()),
                    text: Some(refusal.text(host.os)),
                    caution: None,
                },
            },
        )
    })
}

/// Records a new shortcut (`shortcuts::add_shortcut`).
#[uniffi::export]
pub fn shortcut_add(
    config: CoreAppConfig,
    chord: CoreChord,
    host: CoreShortcutHost,
) -> Result<CoreShortcutOutcome, CoreBridgeError> {
    contain(|| {
        let host = self::host(host)?;
        let chord = self::chord(chord)?;
        let result = shortcuts::add_shortcut(&config.clone().into(), chord, &host);
        Ok(outcome(config, host.os, result))
    })
}

/// Gives a shortcut a new chord (`shortcuts::rerecord_shortcut`).
#[uniffi::export]
pub fn shortcut_rerecord(
    config: CoreAppConfig,
    id: String,
    chord: CoreChord,
    host: CoreShortcutHost,
) -> Result<CoreShortcutOutcome, CoreBridgeError> {
    contain(|| {
        let host = self::host(host)?;
        let chord = self::chord(chord)?;
        let result = shortcuts::rerecord_shortcut(&config.clone().into(), &id, chord, &host);
        Ok(outcome(config, host.os, result))
    })
}

/// Names a shortcut; blank or `None` clears it (`shortcuts::rename_shortcut`).
#[uniffi::export]
pub fn shortcut_rename(
    config: CoreAppConfig,
    id: String,
    name: Option<String>,
) -> Result<CoreAppConfig, CoreBridgeError> {
    contain(|| Ok(shortcuts::rename_shortcut(&config.into(), &id, name.as_deref()).into()))
}

/// Removes a shortcut and its mapping entry (`shortcuts::remove_shortcut`).
#[uniffi::export]
pub fn shortcut_remove(
    config: CoreAppConfig,
    id: String,
) -> Result<CoreAppConfig, CoreBridgeError> {
    contain(|| Ok(shortcuts::remove_shortcut(&config.into(), &id).into()))
}

/// The Shortcuts device's profile (`shortcuts::shortcuts_profile`).
#[uniffi::export]
pub fn shortcuts_profile(
    list: Vec<CoreKeyboardShortcut>,
    os: String,
) -> Result<CoreDeviceProfile, CoreBridgeError> {
    contain(|| Ok(shortcuts::shortcuts_profile(&to_core_list(list)?, self::os(&os)?).into()))
}

/// Whether a stored shortcut can be claimed on `os` (`shortcuts::usable_here`).
#[uniffi::export]
pub fn shortcut_usable(
    shortcut: CoreKeyboardShortcut,
    os: String,
) -> Result<bool, CoreBridgeError> {
    contain(|| {
        let shortcut = to_core_list(vec![shortcut])?;
        let os = self::os(&os)?;
        Ok(shortcut.iter().all(|s| shortcuts::usable_here(s, os)))
    })
}

/// The shortcut's name, else its label (`shortcuts::display_name`).
#[uniffi::export]
pub fn shortcut_display_name(
    shortcut: CoreKeyboardShortcut,
    os: String,
) -> Result<String, CoreBridgeError> {
    contain(|| {
        let os = self::os(&os)?;
        Ok(to_core_list(vec![shortcut])?
            .first()
            .map(|s| shortcuts::display_name(s, os))
            .unwrap_or_default())
    })
}

/// The shortcut's Wayland portal id (`shortcuts::portal_shortcut_id`).
#[uniffi::export]
pub fn shortcut_portal_id(shortcut: CoreKeyboardShortcut) -> Result<String, CoreBridgeError> {
    contain(|| {
        Ok(to_core_list(vec![shortcut])?
            .first()
            .map(shortcuts::portal_shortcut_id)
            .unwrap_or_default())
    })
}

/// The ids to hold as hot keys now (`shortcuts::claimed_shortcut_ids`).
#[uniffi::export]
pub fn shortcut_claimed_ids(
    config: CoreAppConfig,
    os: String,
    portal: bool,
    recording: bool,
    test_mode: bool,
) -> Result<Vec<String>, CoreBridgeError> {
    contain(|| {
        Ok(shortcuts::claimed_shortcut_ids(
            &config.into(),
            self::os(&os)?,
            ClaimInput {
                portal,
                recording,
                test_mode,
            },
        ))
    })
}

/// The claim the config alone decides for the shortcut `id`, as the view
/// rule's word, or `None` when the adapter's report applies
/// (`shortcuts::config_claim`); `None` for an unknown id too.
#[uniffi::export]
pub fn shortcut_config_claim(
    config: CoreAppConfig,
    id: String,
    os: String,
    portal: bool,
) -> Result<Option<String>, CoreBridgeError> {
    contain(|| {
        let os = self::os(&os)?;
        let config: powerup_core::config::AppConfig = config.into();
        Ok(config
            .keyboard_shortcuts
            .iter()
            .find(|s| s.id == id)
            .and_then(|s| shortcuts::config_claim(&config, s, os, portal))
            .map(|claim| claim.name().to_owned()))
    })
}

/// One shortcut key event through the key dedup (`keys::KeyState::step_known`):
/// `known` says whether the id is a recorded shortcut now.
#[uniffi::export]
pub fn shortcut_key_step(
    state: CoreKeyState,
    known: bool,
    event: CoreKeyEvent,
) -> Result<CoreKeyStep, CoreBridgeError> {
    contain(|| {
        let state = powerup_core::keys::KeyState { held: state.held };
        let event = powerup_core::keys::KeyEvent {
            key: event.key,
            down: event.down,
            is_repeat: event.is_repeat,
            has_command_modifier: false,
        };
        let step = state.step_known(known, &event);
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

/// The key codes `os` has, in the table's order (`shortcuts::shortcut_key_codes`).
#[uniffi::export]
pub fn shortcut_key_codes(os: String) -> Result<Vec<String>, CoreBridgeError> {
    contain(|| {
        Ok(shortcuts::shortcut_key_codes(self::os(&os)?)
            .into_iter()
            .map(str::to_owned)
            .collect())
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn space() -> CoreChord {
        CoreChord {
            modifiers: vec!["ctrl".into(), "alt".into()],
            key: "Space".into(),
        }
    }

    fn linux() -> CoreShortcutHost {
        CoreShortcutHost {
            os: "linux".into(),
            system_chords: None,
            voice_over: false,
        }
    }

    #[test]
    fn a_shortcut_is_recorded_named_and_removed_through_the_bridge() {
        let config = crate::config::default_config().unwrap_or_else(|e| panic!("{e:?}"));
        let added =
            shortcut_add(config.clone(), space(), linux()).unwrap_or_else(|e| panic!("{e:?}"));
        assert_eq!(added.id.as_deref(), Some("shortcut-1"));
        assert_eq!(added.config.keyboard_shortcuts.len(), 1);
        assert_eq!(added.config.keyboard_shortcuts_next_id, 2);
        let named = shortcut_rename(added.config, "shortcut-1".into(), Some(" Talk ".into()))
            .unwrap_or_else(|e| panic!("{e:?}"));
        assert_eq!(named.keyboard_shortcuts[0].name.as_deref(), Some("Talk"));
        let again =
            shortcut_add(named.clone(), space(), linux()).unwrap_or_else(|e| panic!("{e:?}"));
        assert_eq!(again.refusal.as_deref(), Some("duplicate"));
        assert_eq!(again.config, named);
        let removed =
            shortcut_remove(named, "shortcut-1".into()).unwrap_or_else(|e| panic!("{e:?}"));
        assert!(removed.keyboard_shortcuts.is_empty());
    }

    #[test]
    fn labels_and_unknown_names_cross_the_bridge() {
        assert_eq!(
            shortcut_label(space(), "macos".into()).unwrap_or_else(|e| panic!("{e:?}")),
            "⌃⌥Space"
        );
        assert!(shortcut_label(space(), "beos".into()).is_err());
        let bad = CoreChord {
            modifiers: vec!["hyper".into()],
            key: "KeyA".into(),
        };
        assert!(shortcut_chord_text(bad).is_err());
        assert_eq!(
            shortcut_parse_chord("alt+ctrl+Space".into()).unwrap_or_else(|e| panic!("{e:?}")),
            Some(space())
        );
    }

    #[test]
    fn a_shortcut_key_steps_once_per_hold() {
        let event = |down| CoreKeyEvent {
            key: "shortcut-1".into(),
            down,
            is_repeat: false,
            has_command_modifier: true,
        };
        let down = shortcut_key_step(CoreKeyState::default(), true, event(true))
            .unwrap_or_else(|e| panic!("{e:?}"));
        assert_eq!(down.control.as_deref(), Some("shortcut-1"));
        let again = shortcut_key_step(down.state.clone(), true, event(true))
            .unwrap_or_else(|e| panic!("{e:?}"));
        assert_eq!(again.control, None);
        let up =
            shortcut_key_step(down.state, true, event(false)).unwrap_or_else(|e| panic!("{e:?}"));
        assert!(up.state.held.is_empty());
    }
}
