//! Remote mode's keystrokes as X11 key events (#179, DESIGN v2.45). Pure:
//! the core's plan, the keyboard map and the held modifiers in, the events
//! out, so every rule here is tested on any OS; the injector only reads the
//! server's state and sends.
//!
//! XTEST presses keycodes, not characters, so each character is typed one
//! of two ways:
//!
//! - **The layout's own key**, when the active layout has the character on
//!   a key's first or second level (Shift pressed around the second). Most
//!   text goes this way, with no change to the keyboard map.
//! - **A spare keycode**, one the map leaves empty, remapped to the
//!   character's keysym on both levels (so Shift can't change it) and
//!   pressed. Spares are used in turn; before one is reused the server and
//!   clients get time to read the last press (a sync and a pause), since a
//!   client reads a key through the map as it is when it gets there. At the
//!   end the spares are emptied again.
//!
//! The modifiers held when typing starts are lifted and put back after,
//! as on Windows; lifting Alt or Super is preceded by a tap of an empty
//! spare, so lifting them alone doesn't open a menu or the overview.

use std::collections::HashMap;

use powerup_core::platform::{InjectedKey, KeyStep};

pub const XK_RETURN: u32 = 0xff0d;
pub const XK_ESCAPE: u32 = 0xff1b;
pub const XK_TAB: u32 = 0xff09;
pub const XK_SHIFT_L: u32 = 0xffe1;
/// No keysym.
pub const NO_SYMBOL: u32 = 0;

/// Pause before a key after text (Enter after a prompt), as on Windows.
pub const KEY_AFTER_TEXT_MS: u64 = 50;
/// Pause before a spare keycode is remapped again.
pub const SPARE_REUSE_MS: u64 = 20;
/// Pause before the spares are emptied at the end.
pub const SPARE_RESET_MS: u64 = 50;

/// A character's keysym: Latin-1 as itself, the rest as Unicode keysyms
/// (`0x01000000` plus the code point).
pub fn keysym_for(character: char) -> u32 {
    let code = u32::from(character);
    match code {
        0x20..=0x7e | 0xa0..=0xff => code,
        _ => 0x0100_0000 | code,
    }
}

fn key_keysym(key: InjectedKey) -> u32 {
    match key {
        InjectedKey::Enter => XK_RETURN,
        InjectedKey::Escape => XK_ESCAPE,
        InjectedKey::Tab => XK_TAB,
    }
}

/// One X11 input request, in order.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum XInput {
    /// An XTEST key press or release.
    Key {
        code: u8,
        down: bool,
    },
    /// `ChangeKeyboardMapping` of one keycode, both levels to `keysym`.
    Remap {
        code: u8,
        keysym: u32,
    },
    /// A round trip, so the server has handled everything sent.
    Sync,
    Pause(u64),
}

/// What the injector knows of the keyboard.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Keymap {
    /// Keysym → keycode and whether it is on the second (Shift) level, in
    /// the first group.
    pub keys: HashMap<u32, (u8, bool)>,
    /// Keycodes with no keysym and no modifier role.
    pub spares: Vec<u8>,
    /// A Shift keycode.
    pub shift: Option<u8>,
    /// The first group is the active one, so the layout's keys type what
    /// the map says. Otherwise every character goes through a spare.
    pub use_layout: bool,
}

impl Keymap {
    /// The map from `GetKeyboardMapping`: `per_keycode` keysyms for each
    /// keycode from `min_keycode`; `modifiers` are the keycodes with a
    /// modifier role (never spares).
    pub fn from_mapping(
        min_keycode: u8,
        per_keycode: u8,
        keysyms: &[u32],
        modifiers: &[u8],
        shift: Option<u8>,
        use_layout: bool,
    ) -> Keymap {
        let mut keymap = Keymap {
            shift,
            use_layout,
            ..Keymap::default()
        };
        if per_keycode == 0 {
            return keymap;
        }
        for (index, syms) in keysyms.chunks(usize::from(per_keycode)).enumerate() {
            let Some(code) = u8::try_from(index)
                .ok()
                .and_then(|index| min_keycode.checked_add(index))
            else {
                break;
            };
            if syms.iter().all(|sym| *sym == NO_SYMBOL) {
                if !modifiers.contains(&code) {
                    keymap.spares.push(code);
                }
                continue;
            }
            let first = syms.first().copied().unwrap_or(NO_SYMBOL);
            let second = syms.get(1).copied().unwrap_or(NO_SYMBOL);
            if first != NO_SYMBOL {
                keymap.keys.entry(first).or_insert((code, false));
            }
            if second != NO_SYMBOL {
                keymap.keys.entry(second).or_insert((code, true));
            }
        }
        keymap
    }
}

/// The modifiers as the injector reads them.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Held {
    /// Held modifier keycodes, in the order they are lifted.
    pub down: Vec<u8>,
    /// The Shift keycodes.
    pub shift: Vec<u8>,
    /// The Alt and Super keycodes (Mod1 and Mod4).
    pub alt_super: Vec<u8>,
}

/// Why a plan can't be typed.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum XPlanError {
    /// A character isn't in the layout and the map has no spare keycode.
    NoSpareKeycode,
}

struct Planner<'a> {
    keymap: &'a Keymap,
    inputs: Vec<XInput>,
    next_spare: usize,
    used_spares: Vec<u8>,
    shift_down: bool,
}

impl Planner<'_> {
    fn tap(&mut self, code: u8) {
        self.inputs.push(XInput::Key { code, down: true });
        self.inputs.push(XInput::Key { code, down: false });
    }

    fn through_spare(&mut self, keysym: u32) -> Result<(), XPlanError> {
        let spares = &self.keymap.spares;
        if spares.is_empty() {
            return Err(XPlanError::NoSpareKeycode);
        }
        let code = spares[self.next_spare % spares.len()];
        if self.next_spare >= spares.len() && self.next_spare.is_multiple_of(spares.len()) {
            self.inputs.push(XInput::Sync);
            self.inputs.push(XInput::Pause(SPARE_REUSE_MS));
        }
        self.next_spare += 1;
        if !self.used_spares.contains(&code) {
            self.used_spares.push(code);
        }
        self.inputs.push(XInput::Remap { code, keysym });
        self.tap(code);
        Ok(())
    }

    fn type_keysym(&mut self, keysym: u32) -> Result<(), XPlanError> {
        let found = if self.keymap.use_layout {
            self.keymap.keys.get(&keysym).copied()
        } else {
            None
        };
        match (found, self.keymap.shift) {
            (Some((code, shifted)), _) if shifted == self.shift_down => {
                self.tap(code);
                Ok(())
            }
            (Some((code, true)), Some(shift)) => {
                self.inputs.push(XInput::Key {
                    code: shift,
                    down: true,
                });
                self.tap(code);
                self.inputs.push(XInput::Key {
                    code: shift,
                    down: false,
                });
                Ok(())
            }
            _ => self.through_spare(keysym),
        }
    }
}

/// The X11 inputs for a plan.
pub fn x_inputs(
    steps: &[KeyStep],
    held: &Held,
    keymap: &Keymap,
) -> Result<Vec<XInput>, XPlanError> {
    let mut planner = Planner {
        keymap,
        inputs: Vec::new(),
        next_spare: 0,
        used_spares: Vec::new(),
        shift_down: false,
    };
    let mut lifted: Vec<u8> = Vec::new();
    let mut high_surrogate: Option<u16> = None;
    let mut after_text = false;
    for step in steps {
        match *step {
            KeyStep::ClearModifiers { keep_shift } => {
                lifted = held
                    .down
                    .iter()
                    .copied()
                    .filter(|code| !(keep_shift && held.shift.contains(code)))
                    .collect();
                planner.shift_down =
                    keep_shift && held.down.iter().any(|code| held.shift.contains(code));
                if lifted.iter().any(|code| held.alt_super.contains(code)) {
                    if let Some(&spare) = keymap.spares.first() {
                        planner.tap(spare);
                    }
                }
                planner
                    .inputs
                    .extend(lifted.iter().map(|&code| XInput::Key { code, down: false }));
            }
            KeyStep::RestoreModifiers => {
                planner.inputs.extend(
                    lifted
                        .iter()
                        .rev()
                        .map(|&code| XInput::Key { code, down: true }),
                );
                lifted.clear();
            }
            KeyStep::Unit(unit) => {
                let character = match (high_surrogate.take(), unit) {
                    (None, 0xD800..=0xDBFF) => {
                        high_surrogate = Some(unit);
                        continue;
                    }
                    (Some(high), 0xDC00..=0xDFFF) => char::decode_utf16([high, unit]).next(),
                    (_, unit) => char::decode_utf16([unit]).next(),
                };
                // A lone surrogate types nothing.
                if let Some(Ok(character)) = character {
                    planner.type_keysym(keysym_for(character))?;
                    after_text = true;
                }
            }
            KeyStep::Key(key) => {
                if after_text {
                    planner.inputs.push(XInput::Sync);
                    planner.inputs.push(XInput::Pause(KEY_AFTER_TEXT_MS));
                    after_text = false;
                }
                planner.type_keysym(key_keysym(key))?;
            }
            KeyStep::ShiftDown => {
                if let Some(shift) = keymap.shift {
                    planner.inputs.push(XInput::Key {
                        code: shift,
                        down: true,
                    });
                    planner.shift_down = true;
                }
            }
            KeyStep::ShiftUp => {
                if let Some(shift) = keymap.shift {
                    planner.inputs.push(XInput::Key {
                        code: shift,
                        down: false,
                    });
                    planner.shift_down = false;
                }
            }
        }
    }
    if !planner.used_spares.is_empty() {
        planner.inputs.push(XInput::Sync);
        planner.inputs.push(XInput::Pause(SPARE_RESET_MS));
        let used = std::mem::take(&mut planner.used_spares);
        planner
            .inputs
            .extend(used.into_iter().map(|code| XInput::Remap {
                code,
                keysym: NO_SYMBOL,
            }));
    }
    Ok(planner.inputs)
}

/// Whether a window belongs to the named target: its `WM_CLASS` instance
/// or class is the name or contains it, or its title contains it, ignoring
/// case (the Windows rule, with the class in place of the program).
pub fn window_matches(target: &str, class: &[String], title: &str) -> bool {
    let target = target.trim().to_lowercase();
    if target.is_empty() {
        return false;
    }
    class
        .iter()
        .any(|part| part.to_lowercase().contains(&target))
        || title.to_lowercase().contains(&target)
}

#[cfg(test)]
mod tests {
    use super::*;
    use powerup_core::platform::drive::{key_plan, typing_plan};

    /// A tiny US-like map: keycode 38 is a/A, 24 q/Q, 36 Return, 50 Shift,
    /// 64 Alt; 200–202 are empty.
    fn keymap() -> Keymap {
        let mut keysyms = vec![NO_SYMBOL; 2 * 248];
        let mut set = |code: usize, first: u32, second: u32| {
            keysyms[(code - 8) * 2] = first;
            keysyms[(code - 8) * 2 + 1] = second;
        };
        set(38, 'a' as u32, 'A' as u32);
        set(24, 'q' as u32, 'Q' as u32);
        set(36, XK_RETURN, NO_SYMBOL);
        set(50, XK_SHIFT_L, NO_SYMBOL);
        set(64, 0xffe9, NO_SYMBOL);
        let mut keymap = Keymap::from_mapping(8, 2, &keysyms, &[50, 64, 201], Some(50), true);
        keymap.spares.retain(|code| (200..=202).contains(code));
        keymap
    }

    fn key(code: u8, down: bool) -> XInput {
        XInput::Key { code, down }
    }

    #[test]
    fn the_map_finds_keys_and_spares() {
        let keymap = keymap();
        assert_eq!(keymap.keys.get(&('A' as u32)), Some(&(38, true)));
        assert_eq!(keymap.keys.get(&XK_RETURN), Some(&(36, false)));
        assert_eq!(keymap.spares, [200, 202], "201 has a modifier role");
    }

    #[test]
    fn layout_keys_type_directly_and_shift_wraps_the_second_level() {
        let inputs = x_inputs(&typing_plan("aA", true), &Held::default(), &keymap());
        assert_eq!(
            inputs,
            Ok(vec![
                key(38, true),
                key(38, false),
                key(50, true),
                key(38, true),
                key(38, false),
                key(50, false),
                XInput::Sync,
                XInput::Pause(KEY_AFTER_TEXT_MS),
                key(36, true),
                key(36, false),
            ])
        );
    }

    #[test]
    fn other_characters_go_through_spares_in_turn_and_are_emptied_after() {
        // é, then 你 and 好, then 👍 (a surrogate pair): four characters,
        // two spares, so the third reuse waits.
        let inputs = x_inputs(&typing_plan("é你好👍", false), &Held::default(), &keymap())
            .unwrap_or_default();
        let remaps: Vec<(u8, u32)> = inputs
            .iter()
            .filter_map(|input| match *input {
                XInput::Remap { code, keysym } => Some((code, keysym)),
                _ => None,
            })
            .collect();
        assert_eq!(
            remaps,
            [
                (200, 0xe9),
                (202, 0x0100_4f60),
                (200, 0x0100_597d),
                (202, 0x0101_f44d),
                (200, NO_SYMBOL),
                (202, NO_SYMBOL),
            ]
        );
        let reuse = inputs
            .iter()
            .position(|input| {
                *input
                    == XInput::Remap {
                        code: 200,
                        keysym: 0x0100_597d,
                    }
            })
            .unwrap_or_default();
        assert_eq!(
            inputs[reuse - 2..reuse],
            [XInput::Sync, XInput::Pause(SPARE_REUSE_MS)]
        );
    }

    #[test]
    fn with_shift_held_a_first_level_character_takes_a_spare() {
        let steps = [
            KeyStep::ClearModifiers { keep_shift: true },
            KeyStep::Unit('a' as u16),
            KeyStep::RestoreModifiers,
        ];
        let held = Held {
            down: vec![50],
            shift: vec![50],
            alt_super: vec![],
        };
        let inputs = x_inputs(&steps, &held, &keymap()).unwrap_or_default();
        assert_eq!(
            inputs[0],
            XInput::Remap {
                code: 200,
                keysym: 'a' as u32
            },
            "{inputs:?}"
        );
    }

    #[test]
    fn held_modifiers_are_lifted_with_a_spare_tap_and_put_back() {
        let held = Held {
            down: vec![64, 50],
            shift: vec![50],
            alt_super: vec![64],
        };
        let inputs = x_inputs(&key_plan(InjectedKey::Enter, false, true), &held, &keymap())
            .unwrap_or_default();
        assert_eq!(
            inputs,
            [
                key(200, true),
                key(200, false),
                key(64, false),
                key(50, false),
                key(36, true),
                key(36, false),
                key(50, true),
                key(64, true),
            ]
        );
    }

    #[test]
    fn another_active_group_types_everything_through_spares() {
        let mut keymap = keymap();
        keymap.use_layout = false;
        let inputs =
            x_inputs(&typing_plan("a", false), &Held::default(), &keymap).unwrap_or_default();
        assert_eq!(
            inputs[0],
            XInput::Remap {
                code: 200,
                keysym: 'a' as u32
            }
        );
        keymap.spares.clear();
        assert_eq!(
            x_inputs(&typing_plan("a", false), &Held::default(), &keymap),
            Err(XPlanError::NoSpareKeycode)
        );
    }

    #[test]
    fn windows_match_by_class_or_title() {
        let class = [
            String::from("gnome-terminal-server"),
            String::from("Gnome-terminal"),
        ];
        assert!(window_matches("gnome-terminal", &class, "~/src"));
        assert!(window_matches("src", &class, "~/src"));
        assert!(!window_matches("kitty", &class, "~/src"));
        assert!(!window_matches("  ", &class, "~/src"));
    }
}
