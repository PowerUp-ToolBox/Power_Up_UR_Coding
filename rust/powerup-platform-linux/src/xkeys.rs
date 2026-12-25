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
//!
//! The Shortcuts device's X11 rules (#301) are here too: each shortcut
//! key's keysym, whether the layout has a key for it, and which held keys
//! are shortcut modifiers. Only [`missing_shortcut_keys`] and
//! [`wait_modifiers_up`] talk to the X server.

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

// MARK: Shortcuts (#301, DESIGN v2.74 D)
//
// The X11 key grab itself is `global-hotkey`'s (the Tauri shell's): it
// grabs each chord on the root window four times, with and without
// NumLock and CapsLock, turns on XKB's detectable autorepeat and reports a
// press once and the release. What it leaves to PowerUp is here: whether
// the layout has a key for the chord at all (the `layout` claim), and
// waiting for the person to let go of the modifiers before a send
// triggered by a shortcut's release types (critique 17).

/// One shortcut key's X11 names: the core's `KeyboardEvent.code`, the
/// keysym name (the key part of an XDG shortcuts-spec trigger) and the
/// keysym.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ShortcutKeysym {
    pub code: &'static str,
    pub name: &'static str,
    pub keysym: u32,
}

const fn ks(code: &'static str, name: &'static str, keysym: u32) -> ShortcutKeysym {
    ShortcutKeysym { code, name, keysym }
}

/// Every key of the core's shortcut table, in its order. Letters are the
/// lowercase keysyms.
pub const SHORTCUT_KEYSYMS: [ShortcutKeysym; 85] = [
    ks("KeyA", "a", 0x61),
    ks("KeyB", "b", 0x62),
    ks("KeyC", "c", 0x63),
    ks("KeyD", "d", 0x64),
    ks("KeyE", "e", 0x65),
    ks("KeyF", "f", 0x66),
    ks("KeyG", "g", 0x67),
    ks("KeyH", "h", 0x68),
    ks("KeyI", "i", 0x69),
    ks("KeyJ", "j", 0x6a),
    ks("KeyK", "k", 0x6b),
    ks("KeyL", "l", 0x6c),
    ks("KeyM", "m", 0x6d),
    ks("KeyN", "n", 0x6e),
    ks("KeyO", "o", 0x6f),
    ks("KeyP", "p", 0x70),
    ks("KeyQ", "q", 0x71),
    ks("KeyR", "r", 0x72),
    ks("KeyS", "s", 0x73),
    ks("KeyT", "t", 0x74),
    ks("KeyU", "u", 0x75),
    ks("KeyV", "v", 0x76),
    ks("KeyW", "w", 0x77),
    ks("KeyX", "x", 0x78),
    ks("KeyY", "y", 0x79),
    ks("KeyZ", "z", 0x7a),
    ks("Digit0", "0", 0x30),
    ks("Digit1", "1", 0x31),
    ks("Digit2", "2", 0x32),
    ks("Digit3", "3", 0x33),
    ks("Digit4", "4", 0x34),
    ks("Digit5", "5", 0x35),
    ks("Digit6", "6", 0x36),
    ks("Digit7", "7", 0x37),
    ks("Digit8", "8", 0x38),
    ks("Digit9", "9", 0x39),
    ks("F1", "F1", 0xffbe),
    ks("F2", "F2", 0xffbf),
    ks("F3", "F3", 0xffc0),
    ks("F4", "F4", 0xffc1),
    ks("F5", "F5", 0xffc2),
    ks("F6", "F6", 0xffc3),
    ks("F7", "F7", 0xffc4),
    ks("F8", "F8", 0xffc5),
    ks("F9", "F9", 0xffc6),
    ks("F10", "F10", 0xffc7),
    ks("F11", "F11", 0xffc8),
    ks("F12", "F12", 0xffc9),
    ks("F13", "F13", 0xffca),
    ks("F14", "F14", 0xffcb),
    ks("F15", "F15", 0xffcc),
    ks("F16", "F16", 0xffcd),
    ks("F17", "F17", 0xffce),
    ks("F18", "F18", 0xffcf),
    ks("F19", "F19", 0xffd0),
    ks("F20", "F20", 0xffd1),
    ks("F21", "F21", 0xffd2),
    ks("F22", "F22", 0xffd3),
    ks("F23", "F23", 0xffd4),
    ks("F24", "F24", 0xffd5),
    ks("Space", "space", 0x20),
    ks("Enter", "Return", XK_RETURN),
    ks("Tab", "Tab", XK_TAB),
    ks("Backspace", "BackSpace", 0xff08),
    ks("Delete", "Delete", 0xffff),
    ks("Insert", "Insert", 0xff63),
    ks("Home", "Home", 0xff50),
    ks("End", "End", 0xff57),
    ks("PageUp", "Page_Up", 0xff55),
    ks("PageDown", "Page_Down", 0xff56),
    ks("ArrowUp", "Up", 0xff52),
    ks("ArrowDown", "Down", 0xff54),
    ks("ArrowLeft", "Left", 0xff51),
    ks("ArrowRight", "Right", 0xff53),
    ks("Minus", "minus", 0x2d),
    ks("Equal", "equal", 0x3d),
    ks("BracketLeft", "bracketleft", 0x5b),
    ks("BracketRight", "bracketright", 0x5d),
    ks("Backslash", "backslash", 0x5c),
    ks("Semicolon", "semicolon", 0x3b),
    ks("Quote", "apostrophe", 0x27),
    ks("Comma", "comma", 0x2c),
    ks("Period", "period", 0x2e),
    ks("Slash", "slash", 0x2f),
    ks("Backquote", "grave", 0x60),
];

/// `leftsinglequotemark`, the keysym `global-hotkey` 0.8 grabs for Quote.
pub const XK_LEFTSINGLEQUOTEMARK: u32 = 0x0ad0;

/// The X11 names of the key with this `KeyboardEvent.code`.
pub fn shortcut_keysym(code: &str) -> Option<&'static ShortcutKeysym> {
    SHORTCUT_KEYSYMS.iter().find(|key| key.code == code)
}

/// The shortcut key a keysym names: a letter in either case.
pub fn code_for_keysym(keysym: u32) -> Option<&'static str> {
    let keysym = match keysym {
        0x41..=0x5a => keysym + 0x20,
        _ => keysym,
    };
    SHORTCUT_KEYSYMS
        .iter()
        .find(|key| key.keysym == keysym)
        .map(|key| key.code)
}

/// The keysym the X11 grab looks a key up by, so the layout check agrees
/// with it: `global-hotkey` 0.8 grabs a letter by its capital (any layout
/// with the letter has it on the Shift level) and Quote by
/// `leftsinglequotemark`, which few layouts have, so a Quote chord reads
/// `layout` on X11.
pub fn grab_keysym(code: &str) -> Option<u32> {
    let key = shortcut_keysym(code)?;
    Some(match key.keysym {
        0x61..=0x7a => key.keysym - 0x20,
        0x27 => XK_LEFTSINGLEQUOTEMARK,
        keysym => keysym,
    })
}

/// The first keycode whose keysyms (any group, any level) include
/// `keysym`, as the grab looks it up; `None` when the layout has no key
/// for it. The map is `GetKeyboardMapping`'s.
pub fn keycode_for_keysym(
    min_keycode: u8,
    per_keycode: u8,
    keysyms: &[u32],
    keysym: u32,
) -> Option<u8> {
    if per_keycode == 0 || keysym == NO_SYMBOL {
        return None;
    }
    keysyms
        .chunks(usize::from(per_keycode))
        .position(|syms| syms.contains(&keysym))
        .and_then(|index| u8::try_from(index).ok())
        .and_then(|index| min_keycode.checked_add(index))
}

/// The codes whose grab keysym no key of the map has: the shortcuts that
/// read `layout` (a non-Latin layout, or Quote).
pub fn codes_without_keycode<'a>(
    codes: &[&'a str],
    min_keycode: u8,
    per_keycode: u8,
    keysyms: &[u32],
) -> Vec<&'a str> {
    codes
        .iter()
        .copied()
        .filter(|code| {
            grab_keysym(code)
                .and_then(|keysym| keycode_for_keysym(min_keycode, per_keycode, keysyms, keysym))
                .is_none()
        })
        .collect()
}

/// How long a send triggered by a shortcut's release waits for its
/// modifiers to come up, at most.
pub const MODIFIERS_UP_TIMEOUT_MS: u64 = 1000;
/// How often it looks.
pub const MODIFIERS_UP_POLL_MS: u64 = 20;

/// Whether a key that makes up a shortcut's modifiers is down: Shift,
/// Control, Mod1 (Alt) or Mod4 (Super). `keys` is `QueryKeymap`'s bit
/// set; `rows` are `GetModifierMapping`'s keycodes by row (Shift, Lock,
/// Control, Mod1 … Mod5). Lock (CapsLock) and NumLock (Mod2) don't count.
pub fn shortcut_modifiers_down(keys: &[u8; 32], rows: &[Vec<u8>]) -> bool {
    [0, 2, 3, 6]
        .iter()
        .filter_map(|row| rows.get(*row))
        .flatten()
        .any(|&code| code != 0 && keys[usize::from(code / 8)] >> (code % 8) & 1 == 1)
}

#[cfg(not(target_os = "linux"))]
mod live {
    use powerup_core::platform::{PlatformError, PlatformResult};

    /// The codes the X11 layout has no key for: no X display here.
    pub fn missing_shortcut_keys<'a>(_codes: &[&'a str]) -> PlatformResult<Vec<&'a str>> {
        Err(PlatformError::Unsupported(String::from(
            "X11 key grabs work only on Linux",
        )))
    }

    /// Waits for the shortcut modifiers to come up: nothing to wait for
    /// here.
    pub fn wait_modifiers_up() -> bool {
        true
    }
}

#[cfg(target_os = "linux")]
mod live {
    use std::time::{Duration, Instant};

    use powerup_core::platform::{PlatformError, PlatformResult};
    use x11rb::connection::Connection;
    use x11rb::protocol::xproto::ConnectionExt as _;
    use x11rb::rust_connection::RustConnection;

    use super::{
        codes_without_keycode, shortcut_modifiers_down, MODIFIERS_UP_POLL_MS,
        MODIFIERS_UP_TIMEOUT_MS,
    };

    fn failed(what: &str, error: impl std::fmt::Display) -> PlatformError {
        PlatformError::Failed(format!("{what}: {error}"))
    }

    fn connect() -> PlatformResult<RustConnection> {
        x11rb::connect(None)
            .map(|(connection, _)| connection)
            .map_err(|error| {
                PlatformError::Unsupported(format!("shortcuts here need an X11 display ({error})"))
            })
    }

    /// The codes the active X11 keyboard map has no key for, so their grab
    /// can't be made: those shortcuts read `layout`. Read again on each
    /// call, so a layout switch is seen at the next registration.
    pub fn missing_shortcut_keys<'a>(codes: &[&'a str]) -> PlatformResult<Vec<&'a str>> {
        let connection = connect()?;
        let setup = connection.setup();
        let (min, max) = (setup.min_keycode, setup.max_keycode);
        let reply = connection
            .get_keyboard_mapping(min, max.saturating_sub(min).saturating_add(1))
            .map_err(|e| failed("keyboard map", e))?
            .reply()
            .map_err(|e| failed("keyboard map", e))?;
        Ok(codes_without_keycode(
            codes,
            min,
            reply.keysyms_per_keycode,
            &reply.keysyms,
        ))
    }

    fn modifier_rows(connection: &RustConnection) -> Option<Vec<Vec<u8>>> {
        let reply = connection.get_modifier_mapping().ok()?.reply().ok()?;
        let per = usize::from(reply.keycodes_per_modifier()).max(1);
        Some(reply.keycodes.chunks(per).map(<[u8]>::to_vec).collect())
    }

    /// Waits, at most a second and looking every 20 ms, until Ctrl, Alt,
    /// Shift and Super are all up, so text typed after a shortcut's
    /// release isn't typed with them. True when they came up, or when
    /// there is nothing to read (no X display: Wayland's portal path can't
    /// see the keyboard); false on the timeout.
    pub fn wait_modifiers_up() -> bool {
        let Ok(connection) = connect() else {
            return true;
        };
        let Some(rows) = modifier_rows(&connection) else {
            return true;
        };
        let deadline = Instant::now() + Duration::from_millis(MODIFIERS_UP_TIMEOUT_MS);
        loop {
            let Some(keys) = connection
                .query_keymap()
                .ok()
                .and_then(|cookie| cookie.reply().ok())
                .map(|reply| reply.keys)
            else {
                return true;
            };
            if !shortcut_modifiers_down(&keys, &rows) {
                return true;
            }
            if Instant::now() >= deadline {
                return false;
            }
            std::thread::sleep(Duration::from_millis(MODIFIERS_UP_POLL_MS));
        }
    }
}

pub use live::{missing_shortcut_keys, wait_modifiers_up};

#[cfg(test)]
mod tests {
    use super::*;
    use powerup_core::platform::drive::{key_plan, typing_plan};
    use powerup_core::shortcuts::{shortcut_key_codes, ShortcutOs, SHORTCUT_KEYS};

    #[test]
    fn every_shortcut_key_has_its_keysym_in_the_cores_order() {
        let codes: Vec<&str> = SHORTCUT_KEYSYMS.iter().map(|key| key.code).collect();
        let core: Vec<&str> = SHORTCUT_KEYS.iter().map(|key| key.code).collect();
        assert_eq!(codes, core);
        assert_eq!(shortcut_key_codes(ShortcutOs::Linux).len(), 85);
        let mut keysyms: Vec<u32> = SHORTCUT_KEYSYMS.iter().map(|key| key.keysym).collect();
        keysyms.sort_unstable();
        keysyms.dedup();
        assert_eq!(keysyms.len(), 85, "each keysym once");
    }

    #[test]
    fn a_code_and_its_keysym_go_both_ways() {
        for key in SHORTCUT_KEYSYMS {
            assert_eq!(code_for_keysym(key.keysym), Some(key.code), "{}", key.code);
        }
        assert_eq!(code_for_keysym(0x50), Some("KeyP"), "a capital letter");
        assert_eq!(code_for_keysym(0x6c1), None, "Cyrillic а");
        assert_eq!(shortcut_keysym("Escape"), None);
        let sample: Vec<(&str, &str, u32)> = ["Space", "KeyP", "F24", "PageUp", "Backquote"]
            .iter()
            .filter_map(|code| shortcut_keysym(code))
            .map(|key| (key.code, key.name, key.keysym))
            .collect();
        assert_eq!(
            sample,
            [
                ("Space", "space", 0x20),
                ("KeyP", "p", 0x70),
                ("F24", "F24", 0xffd5),
                ("PageUp", "Page_Up", 0xff55),
                ("Backquote", "grave", 0x60),
            ]
        );
    }

    #[test]
    fn the_grab_looks_letters_up_by_their_capital_and_quote_by_its_mark() {
        assert_eq!(grab_keysym("KeyP"), Some(0x50));
        assert_eq!(grab_keysym("Digit1"), Some(0x31));
        assert_eq!(grab_keysym("Quote"), Some(XK_LEFTSINGLEQUOTEMARK));
        assert_eq!(grab_keysym("Space"), Some(0x20));
        assert_eq!(grab_keysym("NumpadAdd"), None);
    }

    /// A map with two keysyms a keycode from 8: 33 p/P, 65 space, 10
    /// 1/exclam, 48 apostrophe/quotedbl, and in the second group (the
    /// third column) 34 Cyrillic х.
    fn mapping() -> Vec<u32> {
        let mut keysyms = vec![NO_SYMBOL; 4 * 248];
        let mut set =
            |code: usize, column: usize, keysym: u32| keysyms[(code - 8) * 4 + column] = keysym;
        set(33, 0, 0x70);
        set(33, 1, 0x50);
        set(65, 0, 0x20);
        set(10, 0, 0x31);
        set(10, 1, 0x21);
        set(48, 0, 0x27);
        set(48, 1, 0x22);
        set(34, 2, 0x6c8);
        keysyms
    }

    #[test]
    fn a_keysym_finds_its_keycode_in_any_group_or_level() {
        let map = mapping();
        assert_eq!(keycode_for_keysym(8, 4, &map, 0x50), Some(33));
        assert_eq!(keycode_for_keysym(8, 4, &map, 0x6c8), Some(34));
        assert_eq!(keycode_for_keysym(8, 4, &map, 0x71), None);
        assert_eq!(keycode_for_keysym(8, 4, &map, NO_SYMBOL), None);
        assert_eq!(keycode_for_keysym(8, 0, &map, 0x50), None);
    }

    #[test]
    fn a_key_the_layout_lacks_reads_layout() {
        let map = mapping();
        assert_eq!(
            codes_without_keycode(&["KeyP", "Space", "Digit1", "KeyQ", "Quote"], 8, 4, &map),
            ["KeyQ", "Quote"]
        );
        // A Russian-only layout: no Latin capital anywhere.
        let mut cyrillic = vec![NO_SYMBOL; 2 * 248];
        cyrillic[(33 - 8) * 2] = 0x6da;
        cyrillic[(33 - 8) * 2 + 1] = 0x6fa;
        assert_eq!(codes_without_keycode(&["KeyP"], 8, 2, &cyrillic), ["KeyP"]);
    }

    #[test]
    fn only_the_shortcut_modifiers_hold_a_send_back() {
        // Rows: Shift 50, Lock 66, Control 37, Mod1 64, Mod2 77 (NumLock),
        // Mod3 none, Mod4 133, Mod5 none.
        let rows = vec![
            vec![50, 0],
            vec![66],
            vec![37],
            vec![64],
            vec![77],
            vec![],
            vec![133],
            vec![],
        ];
        let down = |codes: &[u8]| {
            let mut keys = [0u8; 32];
            for &code in codes {
                keys[usize::from(code / 8)] |= 1 << (code % 8);
            }
            keys
        };
        assert!(!shortcut_modifiers_down(&down(&[]), &rows));
        assert!(
            !shortcut_modifiers_down(&down(&[66, 77, 65]), &rows),
            "locks and Space"
        );
        for code in [50, 37, 64, 133] {
            assert!(shortcut_modifiers_down(&down(&[code]), &rows), "{code}");
        }
        assert!(
            !shortcut_modifiers_down(&down(&[0]), &rows),
            "keycode 0 is no key"
        );
    }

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
