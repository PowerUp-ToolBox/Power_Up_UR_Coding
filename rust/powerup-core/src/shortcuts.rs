//! The Shortcuts device (ADR 0020, DESIGN v2.74): key combinations a person
//! records on their own keyboard, each a control with an action like any
//! button, which PowerUp holds as global hot keys so they work in any app,
//! press and release.
//!
//! The rules live here, the same on every OS: the key table and each OS's
//! labels, which chords may be recorded and the words for a refusal or a
//! caution, the stable ids, the list edits, the profile the editor shows and
//! which shortcuts are claimed right now. Each OS app only captures (its
//! recorder in the window, its hot-key service in the adapter) and shows.
//!
//! A shortcut always has ⌃, ⌥ or ⌘ (Ctrl, Alt or Win/Super): Shift alone is
//! not enough, so plain typing, capitals included, is never captured.

use crate::action::Action;
use crate::config::AppConfig;
use crate::mapping::resolve_action;
use crate::profile::{ControlDescriptor, ControlKind, DeviceProfile};
use crate::text;

/// The Shortcuts device's profile id, under which its mapping is stored. It
/// is not a built-in profile (its controls come from config), and no profile
/// file or registered device may use it (`profile::RESERVED_PROFILE_IDS`).
pub const SHORTCUTS_PROFILE_ID: &str = "shortcuts";

/// A shortcut's hold owner id is this prefix and its control id, as the key
/// sources' are, so a pad disconnecting never ends a shortcut's hold.
pub const SHORTCUT_HOLD_PREFIX: &str = "shortcuts/";

/// At most this many shortcuts, as many as the Macro Pad has keys (F13–F24).
pub const MAX_SHORTCUTS: usize = 12;

/// A name is cut to this many characters (grapheme clusters) after trimming.
pub const MAX_SHORTCUT_NAME: usize = 40;

/// A stored id longer than this many bytes is not read.
pub const MAX_SHORTCUT_ID: usize = 64;

/// The control id prefix; ids are `shortcut-1`, `shortcut-2`, …
const ID_PREFIX: &str = "shortcut-";

// MARK: The model

/// The modifiers held with the key. `meta` is ⌘ on macOS, Win on Windows and
/// Super on Linux.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default)]
pub struct Modifiers {
    pub ctrl: bool,
    pub alt: bool,
    pub shift: bool,
    pub meta: bool,
}

impl Modifiers {
    /// Whether ctrl, alt or meta is held: what makes a chord a shortcut.
    pub fn has_command(&self) -> bool {
        self.ctrl || self.alt || self.meta
    }

    fn is(&self, ctrl: bool, alt: bool, shift: bool, meta: bool) -> bool {
        *self
            == Modifiers {
                ctrl,
                alt,
                shift,
                meta,
            }
    }
}

/// A key combination: the modifiers and one key, named by its W3C
/// `KeyboardEvent.code` (`KeyA`, `Digit1`, `Space`, `F5`, `ArrowUp`).
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct Chord {
    pub modifiers: Modifiers,
    pub key: String,
}

/// One recorded shortcut: a control of the Shortcuts device.
///
/// `id` is stable across a rename and a re-record, so the mapping survives
/// both, and is never reused. `generation` goes up by one on each re-record
/// to a new chord: the Wayland portal id carries it
/// ([`portal_shortcut_id`]), because a desktop remembers the trigger it gave
/// a shortcut id and would keep the old one.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct KeyboardShortcut {
    pub id: String,
    pub name: Option<String>,
    pub chord: Chord,
    pub generation: u32,
}

/// The OS whose rules and labels apply.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum ShortcutOs {
    MacOs,
    Windows,
    Linux,
}

impl ShortcutOs {
    /// `"macos"`, `"windows"` or `"linux"`; anything else is not an OS.
    pub fn from_name(name: &str) -> Option<Self> {
        match name {
            "macos" => Some(ShortcutOs::MacOs),
            "windows" => Some(ShortcutOs::Windows),
            "linux" => Some(ShortcutOs::Linux),
            _ => None,
        }
    }

    /// The name [`ShortcutOs::from_name`] reads.
    pub fn name(self) -> &'static str {
        match self {
            ShortcutOs::MacOs => "macos",
            ShortcutOs::Windows => "windows",
            ShortcutOs::Linux => "linux",
        }
    }

    /// The OS this build runs on; any other OS reads as Linux.
    pub fn current() -> Self {
        if cfg!(target_os = "macos") {
            ShortcutOs::MacOs
        } else if cfg!(windows) {
            ShortcutOs::Windows
        } else {
            ShortcutOs::Linux
        }
    }

    /// The modifiers a shortcut needs, in this OS's words.
    fn command_words(self) -> &'static str {
        match self {
            ShortcutOs::MacOs => "⌃, ⌥ or ⌘",
            ShortcutOs::Windows => "Ctrl, Alt or Win",
            ShortcutOs::Linux => "Ctrl, Alt or Super",
        }
    }
}

/// What the check knows about the machine beyond its OS.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ShortcutHost {
    pub os: ShortcutOs,
    /// The system shortcuts that are on right now, when the OS can say
    /// (macOS: Carbon's `CopySymbolicHotKeys`). `None` falls back to the
    /// core's own list of the usual ones.
    pub system_chords: Option<Vec<Chord>>,
    /// VoiceOver is on (macOS), which takes ⌃⌥ with other keys first.
    pub voice_over: bool,
}

impl ShortcutHost {
    /// A host on `os` with no live system list and VoiceOver off.
    pub fn on(os: ShortcutOs) -> Self {
        ShortcutHost {
            os,
            system_chords: None,
            voice_over: false,
        }
    }
}

// MARK: The key table

/// What kind of key it is. Letters, digits and punctuation are the
/// character keys: Ctrl+Alt with one of them is AltGr on Windows.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum KeyClass {
    Letter,
    Digit,
    Punctuation,
    Function,
    Named,
}

/// One key a shortcut may use.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct ShortcutKey {
    /// The W3C `KeyboardEvent.code` name, which config stores.
    pub code: &'static str,
    pub mac_label: &'static str,
    /// The Windows and Linux label.
    pub pc_label: &'static str,
    /// macOS has the key (it has no Insert and no F21–F24).
    pub on_mac: bool,
    pub class: KeyClass,
}

impl ShortcutKey {
    /// Whether `os` has the key.
    pub fn on(&self, os: ShortcutOs) -> bool {
        os != ShortcutOs::MacOs || self.on_mac
    }

    /// The key's label on `os`.
    pub fn label(&self, os: ShortcutOs) -> &'static str {
        match os {
            ShortcutOs::MacOs => self.mac_label,
            _ => self.pc_label,
        }
    }

    /// A letter, digit or punctuation key.
    pub fn is_character(&self) -> bool {
        matches!(
            self.class,
            KeyClass::Letter | KeyClass::Digit | KeyClass::Punctuation
        )
    }
}

const fn letter(code: &'static str, label: &'static str) -> ShortcutKey {
    ShortcutKey {
        code,
        mac_label: label,
        pc_label: label,
        on_mac: true,
        class: KeyClass::Letter,
    }
}

const fn same(code: &'static str, label: &'static str, class: KeyClass) -> ShortcutKey {
    ShortcutKey {
        code,
        mac_label: label,
        pc_label: label,
        on_mac: true,
        class,
    }
}

const fn named(code: &'static str, mac: &'static str, pc: &'static str) -> ShortcutKey {
    ShortcutKey {
        code,
        mac_label: mac,
        pc_label: pc,
        on_mac: true,
        class: KeyClass::Named,
    }
}

const fn pc_only(code: &'static str, label: &'static str, class: KeyClass) -> ShortcutKey {
    ShortcutKey {
        code,
        mac_label: label,
        pc_label: label,
        on_mac: false,
        class,
    }
}

/// Every key a shortcut may use, in the order the docs list them. Escape is
/// not here (it cancels recording), nor are lone modifiers, Caps Lock, Fn,
/// the media keys and the numeric keypad.
pub const SHORTCUT_KEYS: [ShortcutKey; 85] = [
    letter("KeyA", "A"),
    letter("KeyB", "B"),
    letter("KeyC", "C"),
    letter("KeyD", "D"),
    letter("KeyE", "E"),
    letter("KeyF", "F"),
    letter("KeyG", "G"),
    letter("KeyH", "H"),
    letter("KeyI", "I"),
    letter("KeyJ", "J"),
    letter("KeyK", "K"),
    letter("KeyL", "L"),
    letter("KeyM", "M"),
    letter("KeyN", "N"),
    letter("KeyO", "O"),
    letter("KeyP", "P"),
    letter("KeyQ", "Q"),
    letter("KeyR", "R"),
    letter("KeyS", "S"),
    letter("KeyT", "T"),
    letter("KeyU", "U"),
    letter("KeyV", "V"),
    letter("KeyW", "W"),
    letter("KeyX", "X"),
    letter("KeyY", "Y"),
    letter("KeyZ", "Z"),
    same("Digit0", "0", KeyClass::Digit),
    same("Digit1", "1", KeyClass::Digit),
    same("Digit2", "2", KeyClass::Digit),
    same("Digit3", "3", KeyClass::Digit),
    same("Digit4", "4", KeyClass::Digit),
    same("Digit5", "5", KeyClass::Digit),
    same("Digit6", "6", KeyClass::Digit),
    same("Digit7", "7", KeyClass::Digit),
    same("Digit8", "8", KeyClass::Digit),
    same("Digit9", "9", KeyClass::Digit),
    same("F1", "F1", KeyClass::Function),
    same("F2", "F2", KeyClass::Function),
    same("F3", "F3", KeyClass::Function),
    same("F4", "F4", KeyClass::Function),
    same("F5", "F5", KeyClass::Function),
    same("F6", "F6", KeyClass::Function),
    same("F7", "F7", KeyClass::Function),
    same("F8", "F8", KeyClass::Function),
    same("F9", "F9", KeyClass::Function),
    same("F10", "F10", KeyClass::Function),
    same("F11", "F11", KeyClass::Function),
    same("F12", "F12", KeyClass::Function),
    same("F13", "F13", KeyClass::Function),
    same("F14", "F14", KeyClass::Function),
    same("F15", "F15", KeyClass::Function),
    same("F16", "F16", KeyClass::Function),
    same("F17", "F17", KeyClass::Function),
    same("F18", "F18", KeyClass::Function),
    same("F19", "F19", KeyClass::Function),
    same("F20", "F20", KeyClass::Function),
    pc_only("F21", "F21", KeyClass::Function),
    pc_only("F22", "F22", KeyClass::Function),
    pc_only("F23", "F23", KeyClass::Function),
    pc_only("F24", "F24", KeyClass::Function),
    named("Space", "Space", "Space"),
    named("Enter", "↩", "Enter"),
    named("Tab", "⇥", "Tab"),
    named("Backspace", "⌫", "Backspace"),
    named("Delete", "⌦", "Delete"),
    pc_only("Insert", "Insert", KeyClass::Named),
    named("Home", "↖", "Home"),
    named("End", "↘", "End"),
    named("PageUp", "⇞", "Page Up"),
    named("PageDown", "⇟", "Page Down"),
    named("ArrowUp", "↑", "Up"),
    named("ArrowDown", "↓", "Down"),
    named("ArrowLeft", "←", "Left"),
    named("ArrowRight", "→", "Right"),
    same("Minus", "-", KeyClass::Punctuation),
    same("Equal", "=", KeyClass::Punctuation),
    same("BracketLeft", "[", KeyClass::Punctuation),
    same("BracketRight", "]", KeyClass::Punctuation),
    same("Backslash", "\\", KeyClass::Punctuation),
    same("Semicolon", ";", KeyClass::Punctuation),
    same("Quote", "'", KeyClass::Punctuation),
    same("Comma", ",", KeyClass::Punctuation),
    same("Period", ".", KeyClass::Punctuation),
    same("Slash", "/", KeyClass::Punctuation),
    same("Backquote", "`", KeyClass::Punctuation),
];

/// The key with this `KeyboardEvent.code` name, compared exactly.
pub fn shortcut_key(code: &str) -> Option<&'static ShortcutKey> {
    SHORTCUT_KEYS.iter().find(|key| key.code == code)
}

/// The codes `os` has, in table order.
pub fn shortcut_key_codes(os: ShortcutOs) -> Vec<&'static str> {
    SHORTCUT_KEYS
        .iter()
        .filter(|key| key.on(os))
        .map(|key| key.code)
        .collect()
}

// MARK: Labels and text

/// The modifier names config stores, in the canonical order ctrl, alt,
/// shift, meta.
pub fn modifier_names(modifiers: &Modifiers) -> Vec<&'static str> {
    let mut names = Vec::new();
    if modifiers.ctrl {
        names.push("ctrl");
    }
    if modifiers.alt {
        names.push("alt");
    }
    if modifiers.shift {
        names.push("shift");
    }
    if modifiers.meta {
        names.push("meta");
    }
    names
}

/// The modifiers these names hold, in any order, a repeat folded; `None`
/// when one is not `ctrl`, `alt`, `shift` or `meta`.
pub fn modifiers_from_names<S: AsRef<str>>(names: &[S]) -> Option<Modifiers> {
    let mut modifiers = Modifiers::default();
    for name in names {
        match name.as_ref() {
            "ctrl" => modifiers.ctrl = true,
            "alt" => modifiers.alt = true,
            "shift" => modifiers.shift = true,
            "meta" => modifiers.meta = true,
            _ => return None,
        }
    }
    Some(modifiers)
}

/// The chord as `os` writes it: macOS glyphs in Apple's order ⌃⌥⇧⌘ with no
/// separator (`⌃⌥Space`), Windows `Ctrl+Alt+Shift+Win+Space`, Linux
/// `Ctrl+Alt+Shift+Super+Space`. A key outside the table is shown by its
/// code.
pub fn chord_label(chord: &Chord, os: ShortcutOs) -> String {
    let key = shortcut_key(&chord.key).map_or(chord.key.as_str(), |key| key.label(os));
    let m = &chord.modifiers;
    if os == ShortcutOs::MacOs {
        let mut label = String::new();
        for (on, glyph) in [(m.ctrl, "⌃"), (m.alt, "⌥"), (m.shift, "⇧"), (m.meta, "⌘")] {
            if on {
                label.push_str(glyph);
            }
        }
        label.push_str(key);
        return label;
    }
    let meta = if os == ShortcutOs::Windows {
        "Win"
    } else {
        "Super"
    };
    let mut parts: Vec<&str> = Vec::new();
    for (on, word) in [
        (m.ctrl, "Ctrl"),
        (m.alt, "Alt"),
        (m.shift, "Shift"),
        (m.meta, meta),
    ] {
        if on {
            parts.push(word);
        }
    }
    parts.push(key);
    parts.join("+")
}

/// The canonical text: the modifier names present, in canonical order, then
/// the code, joined by `+` (`ctrl+alt+Space`).
pub fn chord_text(chord: &Chord) -> String {
    let mut parts = modifier_names(&chord.modifiers);
    parts.push(&chord.key);
    parts.join("+")
}

/// A chord from its canonical text (the modifiers in any order); `None`
/// for an unknown modifier, a repeat, or a key outside the table.
pub fn parse_chord_text(text: &str) -> Option<Chord> {
    let mut parts: Vec<&str> = text.split('+').collect();
    let key = parts.pop()?;
    shortcut_key(key)?;
    let mut seen = std::collections::BTreeSet::new();
    if !parts.iter().all(|part| seen.insert(*part)) {
        return None;
    }
    Some(Chord {
        modifiers: modifiers_from_names(&parts)?,
        key: key.to_owned(),
    })
}

/// What the editor calls a shortcut: its name, else its chord's label.
pub fn display_name(shortcut: &KeyboardShortcut, os: ShortcutOs) -> String {
    shortcut
        .name
        .clone()
        .unwrap_or_else(|| chord_label(&shortcut.chord, os))
}

/// The id the Wayland GlobalShortcuts portal knows the shortcut by:
/// `<control>-g<generation>`, new on each re-record to a new chord.
pub fn portal_shortcut_id(shortcut: &KeyboardShortcut) -> String {
    format!("{}-g{}", shortcut.id, shortcut.generation)
}

/// A trimmed name cut to [`MAX_SHORTCUT_NAME`] characters; blank is none.
pub fn normalized_name(name: &str) -> Option<String> {
    let trimmed = text::trim(name);
    if trimmed.is_empty() {
        return None;
    }
    let cut = text::trim(text::grapheme_prefix(trimmed, MAX_SHORTCUT_NAME));
    Some(cut.to_owned())
}

// MARK: Validation

/// Why a chord can't be recorded. Labels are in the checking OS's style.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub enum ShortcutRefusal {
    NoModifier,
    ShiftOnly,
    MacOptionOnly,
    Escape,
    UnknownKey,
    NotOnThisOs,
    WindowsF12,
    AltGr { label: String, key: String },
    Duplicate { label: String, name: Option<String> },
    PowerUpShortcut { label: String, what: &'static str },
    SystemShortcut { label: String, from_settings: bool },
    EverydayShortcut { label: String, what: &'static str },
    TerminalShortcut { label: String, what: &'static str },
    TooMany,
}

impl ShortcutRefusal {
    /// The words the recorder shows, in `os`'s terms.
    pub fn text(&self, os: ShortcutOs) -> String {
        match self {
            ShortcutRefusal::NoModifier => format!(
                "A shortcut needs {}, so plain typing never sets it off.",
                os.command_words()
            ),
            ShortcutRefusal::ShiftOnly => {
                format!("Shift alone isn't enough: add {}.", os.command_words())
            }
            ShortcutRefusal::MacOptionOnly => {
                "macOS doesn't let apps use ⌥ alone or ⌥⇧ for a shortcut. Add ⌃ or ⌘.".to_owned()
            }
            ShortcutRefusal::Escape => {
                "Escape cancels recording, so it can't be part of a shortcut.".to_owned()
            }
            ShortcutRefusal::UnknownKey => "PowerUp can't use that key in a shortcut. Try a letter, a number, Space or an F-key.".to_owned(),
            ShortcutRefusal::NotOnThisOs => "This key can't be used on this computer.".to_owned(),
            ShortcutRefusal::WindowsF12 => {
                "Windows keeps F12 for debuggers, so it can't be part of a shortcut.".to_owned()
            }
            ShortcutRefusal::AltGr { label, key } => format!(
                "{label} is also AltGr+{key} on Windows, which types characters like @ and € on many keyboards. Add Win, or pick another."
            ),
            ShortcutRefusal::Duplicate { label, name: Some(name) } => {
                format!("{label} is already recorded as “{name}”.")
            }
            ShortcutRefusal::Duplicate { label, name: None } => {
                format!("{label} is already recorded.")
            }
            ShortcutRefusal::PowerUpShortcut { label, what } => {
                format!("{label} is PowerUp's own shortcut ({what}). Pick another.")
            }
            ShortcutRefusal::SystemShortcut { label, from_settings: true } => format!(
                "{label} is a macOS shortcut that's on in System Settings › Keyboard › Keyboard Shortcuts. Turn it off there, or pick another."
            ),
            ShortcutRefusal::SystemShortcut { label, from_settings: false } => {
                let owner = match os {
                    ShortcutOs::MacOs => "macOS",
                    ShortcutOs::Windows => "Windows",
                    ShortcutOs::Linux => "your desktop",
                };
                format!("{label} belongs to {owner}. Pick another.")
            }
            ShortcutRefusal::EverydayShortcut { label, what } => {
                format!("{label} is {what} in every app. Pick another.")
            }
            ShortcutRefusal::TerminalShortcut { label, what } => {
                format!("{label} {what} in a terminal and in Claude Code. Pick another.")
            }
            ShortcutRefusal::TooMany => format!(
                "PowerUp holds up to {MAX_SHORTCUTS} shortcuts. Remove one to record another."
            ),
        }
    }

    /// The refusal's name, for tests and logs.
    pub fn kind(&self) -> &'static str {
        match self {
            ShortcutRefusal::NoModifier => "noModifier",
            ShortcutRefusal::ShiftOnly => "shiftOnly",
            ShortcutRefusal::MacOptionOnly => "macOptionOnly",
            ShortcutRefusal::Escape => "escape",
            ShortcutRefusal::UnknownKey => "unknownKey",
            ShortcutRefusal::NotOnThisOs => "notOnThisOs",
            ShortcutRefusal::WindowsF12 => "windowsF12",
            ShortcutRefusal::AltGr { .. } => "altGr",
            ShortcutRefusal::Duplicate { .. } => "duplicate",
            ShortcutRefusal::PowerUpShortcut { .. } => "powerUpShortcut",
            ShortcutRefusal::SystemShortcut { .. } => "systemShortcut",
            ShortcutRefusal::EverydayShortcut { .. } => "everydayShortcut",
            ShortcutRefusal::TerminalShortcut { .. } => "terminalShortcut",
            ShortcutRefusal::TooMany => "tooMany",
        }
    }
}

/// A chord's canonical text and what it does.
type Named = (&'static str, &'static str);

/// PowerUp's own window shortcuts (DESIGN v2.21 C, v2.72 F) on macOS.
const MAC_POWERUP: [(&str, &str); 5] = [
    ("meta+KeyD", "Dictate"),
    ("shift+meta+KeyD", "Talk"),
    ("meta+KeyN", "New Session"),
    ("meta+Enter", "Send"),
    ("meta+Comma", "Settings"),
];

/// PowerUp's own window shortcuts on Windows and Linux (view.js
/// `shortcutFor`).
const PC_POWERUP: [(&str, &str); 5] = [
    ("ctrl+KeyD", "Dictate"),
    ("ctrl+shift+KeyD", "Talk"),
    ("ctrl+KeyN", "New Session"),
    ("ctrl+Enter", "Send"),
    ("ctrl+Comma", "Settings"),
];

/// macOS shortcuts that are always refused: app and window menu standards
/// every app answers, which no setting turns off.
const MAC_ALWAYS: [&str; 13] = [
    "meta+KeyQ",
    "meta+KeyW",
    "meta+KeyH",
    "alt+meta+KeyH",
    "meta+KeyM",
    "meta+Tab",
    "shift+meta+Tab",
    "meta+Backquote",
    "ctrl+meta+KeyQ",
    "shift+meta+KeyQ",
    "ctrl+meta+Space",
    "ctrl+meta+KeyF",
    "shift+meta+Slash",
];

/// The macOS system shortcuts System Settings can turn off (symbolic hot
/// keys), used when the app can't read which are on: Spotlight, input
/// sources, screenshots, Mission Control and the Spaces, keyboard
/// navigation, the Dock and VoiceOver.
const MAC_SYMBOLIC: [&str; 33] = [
    "meta+Space",
    "alt+meta+Space",
    "ctrl+Space",
    "ctrl+alt+Space",
    "shift+meta+Digit3",
    "shift+meta+Digit4",
    "shift+meta+Digit5",
    "ctrl+shift+meta+Digit3",
    "ctrl+shift+meta+Digit4",
    "ctrl+ArrowUp",
    "ctrl+ArrowDown",
    "ctrl+ArrowLeft",
    "ctrl+ArrowRight",
    "ctrl+Digit1",
    "ctrl+Digit2",
    "ctrl+Digit3",
    "ctrl+Digit4",
    "ctrl+Digit5",
    "ctrl+Digit6",
    "ctrl+Digit7",
    "ctrl+Digit8",
    "ctrl+Digit9",
    "ctrl+F1",
    "ctrl+F2",
    "ctrl+F3",
    "ctrl+F4",
    "ctrl+F5",
    "ctrl+F6",
    "ctrl+F7",
    "ctrl+F8",
    "alt+meta+KeyD",
    "meta+F5",
    "alt+meta+F5",
];

/// Windows' own shortcuts. Alt+Esc and Ctrl+Shift+Esc need no row: Escape
/// is never recordable.
const WINDOWS_RESERVED: [&str; 23] = [
    "alt+Tab",
    "alt+shift+Tab",
    "ctrl+alt+Tab",
    "alt+F4",
    "alt+Space",
    "ctrl+alt+Delete",
    "meta+KeyL",
    "meta+KeyD",
    "meta+KeyE",
    "meta+KeyR",
    "meta+KeyI",
    "meta+KeyX",
    "meta+KeyA",
    "meta+KeyS",
    "meta+KeyV",
    "meta+Period",
    "meta+Tab",
    "meta+Space",
    "shift+meta+KeyS",
    "meta+ArrowUp",
    "meta+ArrowDown",
    "meta+ArrowLeft",
    "meta+ArrowRight",
];

/// The Linux desktops' usual shortcuts (GNOME, KDE, the console switch).
const LINUX_RESERVED: [&str; 25] = [
    "alt+Tab",
    "alt+shift+Tab",
    "alt+F2",
    "alt+F4",
    "alt+Space",
    "ctrl+alt+Delete",
    "ctrl+alt+Backspace",
    "ctrl+alt+F1",
    "ctrl+alt+F2",
    "ctrl+alt+F3",
    "ctrl+alt+F4",
    "ctrl+alt+F5",
    "ctrl+alt+F6",
    "ctrl+alt+F7",
    "ctrl+alt+F8",
    "ctrl+alt+F9",
    "ctrl+alt+F10",
    "ctrl+alt+F11",
    "ctrl+alt+F12",
    "ctrl+alt+KeyT",
    "ctrl+alt+KeyL",
    "meta+KeyL",
    "meta+Space",
    "meta+Tab",
    "shift+meta+Tab",
];

/// The everyday editing shortcuts on macOS.
const MAC_EVERYDAY: [(&str, &str); 6] = [
    ("meta+KeyC", "Copy"),
    ("meta+KeyV", "Paste"),
    ("meta+KeyX", "Cut"),
    ("meta+KeyZ", "Undo"),
    ("shift+meta+KeyZ", "Redo"),
    ("meta+KeyA", "Select All"),
];

/// The everyday editing shortcuts on Windows and Linux.
const PC_EVERYDAY: [(&str, &str); 7] = [
    ("ctrl+KeyC", "Copy"),
    ("ctrl+KeyV", "Paste"),
    ("ctrl+KeyX", "Cut"),
    ("ctrl+KeyZ", "Undo"),
    ("ctrl+KeyY", "Redo"),
    ("ctrl+shift+KeyZ", "Redo"),
    ("ctrl+KeyA", "Select All"),
];

/// The terminal's controls, which Claude Code also answers, on every OS
/// (on Windows and Linux they are refused earlier, as Copy and Dictate).
const TERMINAL: [(&str, &str); 2] = [
    ("ctrl+KeyC", "stops what's running"),
    ("ctrl+KeyD", "ends the session"),
];

fn named_in(table: &[(&str, &'static str)], text: &str) -> Option<&'static str> {
    table.iter().find(|row| row.0 == text).map(|row| row.1)
}

/// Whether `chord` may be recorded among `existing` (the shortcut `except_id`
/// left out, for a re-record), with the caution to show when it is allowed.
///
/// The checks run in this order and the first one that fails decides:
/// Escape; a key outside the table, or not on this OS; no ctrl, alt or meta
/// (Shift alone is not enough); macOS ⌥ or ⌥⇧ alone; Windows F12; Windows
/// Ctrl+Alt on a character key without Win (that is AltGr); a chord already
/// recorded; PowerUp's own shortcuts; the system's (macOS: the live list
/// when the host has one, else the usual symbolic ones, plus the menu
/// standards); the everyday editing shortcuts; the terminal's ⌃C and ⌃D.
pub fn check_shortcut(
    chord: &Chord,
    existing: &[KeyboardShortcut],
    except_id: Option<&str>,
    host: &ShortcutHost,
) -> Result<Option<String>, ShortcutRefusal> {
    let os = host.os;
    if chord.key == "Escape" {
        return Err(ShortcutRefusal::Escape);
    }
    let key = shortcut_key(&chord.key).ok_or(ShortcutRefusal::UnknownKey)?;
    if !key.on(os) {
        return Err(ShortcutRefusal::NotOnThisOs);
    }
    structural_refusal(chord, key, os).map_or(Ok(()), Err)?;
    let label = chord_label(chord, os);
    if let Some(other) = existing
        .iter()
        .find(|s| Some(s.id.as_str()) != except_id && s.chord == *chord)
    {
        return Err(ShortcutRefusal::Duplicate {
            label,
            name: other.name.clone(),
        });
    }
    let text = chord_text(chord);
    let (powerup, everyday): (&[Named], &[Named]) = match os {
        ShortcutOs::MacOs => (&MAC_POWERUP, &MAC_EVERYDAY),
        _ => (&PC_POWERUP, &PC_EVERYDAY),
    };
    if let Some(what) = named_in(powerup, &text) {
        return Err(ShortcutRefusal::PowerUpShortcut { label, what });
    }
    if let Some(from_settings) = system_refusal(chord, &text, host, os) {
        return Err(ShortcutRefusal::SystemShortcut {
            label,
            from_settings,
        });
    }
    if let Some(what) = named_in(everyday, &text) {
        return Err(ShortcutRefusal::EverydayShortcut { label, what });
    }
    if let Some(what) = named_in(&TERMINAL, &text) {
        return Err(ShortcutRefusal::TerminalShortcut { label, what });
    }
    Ok(caution(chord, &label, host, os))
}

/// The refusals that depend only on the chord and the OS, which also decide
/// whether a stored shortcut can be claimed here ([`usable_here`]).
fn structural_refusal(chord: &Chord, key: &ShortcutKey, os: ShortcutOs) -> Option<ShortcutRefusal> {
    let m = &chord.modifiers;
    if !m.has_command() {
        return Some(if m.shift {
            ShortcutRefusal::ShiftOnly
        } else {
            ShortcutRefusal::NoModifier
        });
    }
    if os == ShortcutOs::MacOs
        && (m.is(false, true, false, false) || m.is(false, true, true, false))
    {
        return Some(ShortcutRefusal::MacOptionOnly);
    }
    if os == ShortcutOs::Windows && key.code == "F12" {
        return Some(ShortcutRefusal::WindowsF12);
    }
    if os == ShortcutOs::Windows && m.ctrl && m.alt && !m.meta && key.is_character() {
        return Some(ShortcutRefusal::AltGr {
            label: chord_label(chord, os),
            key: key.pc_label.to_owned(),
        });
    }
    None
}

/// `Some(from_settings)` when the system holds the chord.
fn system_refusal(chord: &Chord, text: &str, host: &ShortcutHost, os: ShortcutOs) -> Option<bool> {
    match os {
        ShortcutOs::MacOs => {
            if MAC_ALWAYS.contains(&text) {
                return Some(false);
            }
            match &host.system_chords {
                Some(live) => live.contains(chord).then_some(true),
                None => MAC_SYMBOLIC.contains(&text).then_some(false),
            }
        }
        ShortcutOs::Windows => WINDOWS_RESERVED.contains(&text).then_some(false),
        ShortcutOs::Linux => LINUX_RESERVED.contains(&text).then_some(false),
    }
}

/// The caution for an allowed chord, first match: Windows Ctrl+Alt+Space
/// (AltGr+Space); the primary modifier alone (⌘ or ⌘⇧ on macOS, Ctrl or
/// Ctrl+Shift elsewhere); macOS ⌃ or ⌃⇧; a Win chord; a Super chord; macOS
/// ⌃⌥ while VoiceOver is on.
fn caution(chord: &Chord, label: &str, host: &ShortcutHost, os: ShortcutOs) -> Option<String> {
    let m = &chord.modifiers;
    if os == ShortcutOs::Windows && m.ctrl && m.alt && !m.meta && chord.key == "Space" {
        return Some(format!(
            "{label} is also AltGr+Space on Windows. While PowerUp holds it, AltGr+Space won't type."
        ));
    }
    let primary_only = match os {
        ShortcutOs::MacOs => m.is(false, false, false, true) || m.is(false, false, true, true),
        _ => m.is(true, false, false, false) || m.is(true, false, true, false),
    };
    if primary_only {
        return Some(format!(
            "Many apps use {label}. While PowerUp holds it, they won't get it."
        ));
    }
    if os == ShortcutOs::MacOs
        && (m.is(true, false, false, false) || m.is(true, false, true, false))
    {
        return Some(format!(
            "Terminals and Claude Code use ⌃ keys like {label}. While PowerUp holds it, they won't get it."
        ));
    }
    if os == ShortcutOs::Windows && m.meta {
        return Some(
            "Windows keeps many Win shortcuts. If it keeps this one, PowerUp says so.".to_owned(),
        );
    }
    if os == ShortcutOs::Linux && m.meta {
        return Some(
            "Your desktop uses many Super shortcuts. If it keeps this one, PowerUp says so."
                .to_owned(),
        );
    }
    if os == ShortcutOs::MacOs && m.ctrl && m.alt && host.voice_over {
        return Some(format!(
            "VoiceOver is on and uses ⌃⌥ with other keys, so {label} may not reach PowerUp while it runs."
        ));
    }
    None
}

/// Whether a stored shortcut can be claimed on `os`: its key exists here and
/// the OS allows the chord (not macOS ⌥ alone, Windows F12 or AltGr). The
/// reserved lists are not applied to a stored shortcut, so a file another
/// OS wrote is never rewritten; such a shortcut just can't be used here.
pub fn usable_here(shortcut: &KeyboardShortcut, os: ShortcutOs) -> bool {
    shortcut_key(&shortcut.chord.key)
        .is_some_and(|key| key.on(os) && structural_refusal(&shortcut.chord, key, os).is_none())
}

// MARK: The list

/// A list edit's result: the config to save, the shortcut it touched and the
/// caution to show under the recorder, if any.
#[derive(Debug, Clone, PartialEq)]
pub struct ShortcutChange {
    pub config: AppConfig,
    pub id: String,
    pub caution: Option<String>,
}

fn id_number(id: &str) -> Option<u32> {
    let digits = id.strip_prefix(ID_PREFIX)?;
    if digits.is_empty() || !digits.bytes().all(|b| b.is_ascii_digit()) {
        return None;
    }
    digits.parse().ok()
}

/// The id the next recorded shortcut gets, and the counter to keep after
/// it. Ids are never reused: n is the stored counter, and above every n in
/// the list and among `deviceMappings.shortcuts`' keys (an older build may
/// have dropped the list and kept the mapping), so a new shortcut never
/// inherits a removed one's action or a desktop's remembered trigger.
pub fn next_shortcut_id(config: &AppConfig) -> (String, u32) {
    let mapped = config.device_mappings.get(SHORTCUTS_PROFILE_ID);
    let used: Vec<&str> = config
        .keyboard_shortcuts
        .iter()
        .map(|s| s.id.as_str())
        .chain(
            mapped
                .into_iter()
                .flat_map(|m| m.keys().map(String::as_str)),
        )
        .collect();
    let above = used
        .iter()
        .filter_map(|id| id_number(id))
        .map(|n| n.saturating_add(1))
        .max()
        .unwrap_or(1);
    let mut n = config.keyboard_shortcuts_next_id.max(above).max(1);
    // Only an id at u32::MAX can be taken here; then the first free one.
    let taken = |n: u32| used.contains(&format!("{ID_PREFIX}{n}").as_str());
    if taken(n) {
        n = (1..u32::MAX).find(|&n| !taken(n)).unwrap_or(u32::MAX);
    }
    (format!("{ID_PREFIX}{n}"), n.saturating_add(1))
}

/// Records a new shortcut at the end of the list. It starts with no action:
/// any mapping entry already under the new id is removed, so recording is
/// never claiming.
pub fn add_shortcut(
    config: &AppConfig,
    chord: Chord,
    host: &ShortcutHost,
) -> Result<ShortcutChange, ShortcutRefusal> {
    if config.keyboard_shortcuts.len() >= MAX_SHORTCUTS {
        return Err(ShortcutRefusal::TooMany);
    }
    let caution = check_shortcut(&chord, &config.keyboard_shortcuts, None, host)?;
    let (id, next) = next_shortcut_id(config);
    let mut changed = config.clone();
    changed.keyboard_shortcuts.push(KeyboardShortcut {
        id: id.clone(),
        name: None,
        chord,
        generation: 1,
    });
    changed.keyboard_shortcuts_next_id = next;
    remove_mapping(&mut changed, &id);
    Ok(ShortcutChange {
        config: changed,
        id,
        caution,
    })
}

/// Gives the shortcut `id` a new chord, keeping its id, name and mapping.
/// A new chord bumps its generation; its own chord again changes nothing.
/// An unknown id changes nothing.
pub fn rerecord_shortcut(
    config: &AppConfig,
    id: &str,
    chord: Chord,
    host: &ShortcutHost,
) -> Result<ShortcutChange, ShortcutRefusal> {
    let unchanged = |caution| ShortcutChange {
        config: config.clone(),
        id: id.to_owned(),
        caution,
    };
    let Some(index) = config.keyboard_shortcuts.iter().position(|s| s.id == id) else {
        return Ok(unchanged(None));
    };
    let caution = check_shortcut(&chord, &config.keyboard_shortcuts, Some(id), host)?;
    if config.keyboard_shortcuts[index].chord == chord {
        return Ok(unchanged(caution));
    }
    let mut changed = config.clone();
    if let Some(shortcut) = changed.keyboard_shortcuts.get_mut(index) {
        shortcut.chord = chord;
        shortcut.generation = shortcut.generation.saturating_add(1);
    }
    Ok(ShortcutChange {
        config: changed,
        id: id.to_owned(),
        caution,
    })
}

/// Names the shortcut `id`: trimmed, cut at 40 characters, blank or `None`
/// clears it. An unknown id changes nothing.
pub fn rename_shortcut(config: &AppConfig, id: &str, name: Option<&str>) -> AppConfig {
    let mut changed = config.clone();
    if let Some(shortcut) = changed.keyboard_shortcuts.iter_mut().find(|s| s.id == id) {
        shortcut.name = name.and_then(normalized_name);
    }
    changed
}

/// Removes the shortcut `id` and its mapping entry (and the `shortcuts`
/// mapping when it ends empty).
pub fn remove_shortcut(config: &AppConfig, id: &str) -> AppConfig {
    let mut changed = config.clone();
    changed.keyboard_shortcuts.retain(|s| s.id != id);
    remove_mapping(&mut changed, id);
    changed
}

fn remove_mapping(config: &mut AppConfig, id: &str) {
    if let Some(mapping) = config.device_mappings.get_mut(SHORTCUTS_PROFILE_ID) {
        mapping.remove(id);
        if mapping.is_empty() {
            config.device_mappings.remove(SHORTCUTS_PROFILE_ID);
        }
    }
}

/// The Shortcuts device's profile for the editor: one `key` control per
/// shortcut, in recording order, named by [`display_name`].
pub fn shortcuts_profile(list: &[KeyboardShortcut], os: ShortcutOs) -> DeviceProfile {
    DeviceProfile {
        id: SHORTCUTS_PROFILE_ID.to_owned(),
        display_name: "Keyboard".to_owned(),
        controls: list
            .iter()
            .map(|shortcut| ControlDescriptor {
                id: shortcut.id.clone(),
                kind: ControlKind::Key,
                display_name: display_name(shortcut, os),
                symbol_name: "command".to_owned(),
            })
            .collect(),
    }
}

/// What decides which shortcuts are claimed besides the config.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default)]
pub struct ClaimInput {
    /// The Wayland GlobalShortcuts portal binds them.
    pub portal: bool,
    /// The recorder is listening.
    pub recording: bool,
    /// The button editor's test mode is on.
    pub test_mode: bool,
}

/// The shortcuts to hold as hot keys right now, by id, in list order.
///
/// None while the switch is off. On the Wayland portal every usable
/// shortcut, recording or not: each bind asks the person again, so the
/// list only changes when they record or remove, and presses are ignored
/// while recording or unmapped. Elsewhere none while recording (so the
/// window sees the keys), every usable one in test mode (which only runs
/// while PowerUp's window is key), and otherwise each usable one with an
/// action: a shortcut left at None leaves the combination to other apps.
pub fn claimed_shortcut_ids(config: &AppConfig, os: ShortcutOs, input: ClaimInput) -> Vec<String> {
    if !config.keyboard_shortcuts_enabled {
        return Vec::new();
    }
    let usable = config
        .keyboard_shortcuts
        .iter()
        .filter(|shortcut| usable_here(shortcut, os));
    if input.portal || input.test_mode && !input.recording {
        return usable.map(|s| s.id.clone()).collect();
    }
    if input.recording {
        return Vec::new();
    }
    usable
        .filter(|s| {
            resolve_action(&config.device_mappings, SHORTCUTS_PROFILE_ID, &s.id) != Action::None
        })
        .map(|s| s.id.clone())
        .collect()
}

// MARK: Claims

/// Where a shortcut's claim stands, as its status line says
/// (`shortcutStatus`, DESIGN v2.74 G). The platform adapters report the
/// last four kinds; the others follow from the config.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub enum ShortcutClaim {
    /// No action, so it isn't held (not on Wayland).
    NotMapped,
    /// The Shortcuts switch is off.
    Off,
    /// Asked for, no answer yet.
    Pending,
    /// Wayland: the desktop's dialog is open.
    Asking,
    /// Held.
    On,
    /// Another app (or Windows) holds the chord.
    Taken,
    /// The OS refused for another reason.
    Failed,
    /// Wayland: bound, with the trigger the desktop chose.
    Desktop { trigger: String },
    /// Wayland: bound without a trigger.
    Unassigned,
    /// Wayland: the person declined the desktop's dialog.
    Declined,
    /// Not [`usable_here`].
    Unsupported,
    /// X11: the keyboard layout has no key for the chord.
    Layout,
}

impl ShortcutClaim {
    /// The view rule's claim word.
    pub fn name(&self) -> &'static str {
        match self {
            ShortcutClaim::NotMapped => "notMapped",
            ShortcutClaim::Off => "off",
            ShortcutClaim::Pending => "pending",
            ShortcutClaim::Asking => "asking",
            ShortcutClaim::On => "on",
            ShortcutClaim::Taken => "taken",
            ShortcutClaim::Failed => "failed",
            ShortcutClaim::Desktop { .. } => "desktop",
            ShortcutClaim::Unassigned => "unassigned",
            ShortcutClaim::Declined => "declined",
            ShortcutClaim::Unsupported => "unsupported",
            ShortcutClaim::Layout => "layout",
        }
    }

    /// The trigger a Wayland desktop chose, shown instead of the recorded
    /// chord once bound.
    pub fn trigger(&self) -> Option<&str> {
        match self {
            ShortcutClaim::Desktop { trigger } => Some(trigger),
            _ => None,
        }
    }
}

/// The claim the config alone decides for `shortcut`, before any adapter
/// reports: Off with the switch off, Unsupported when it can't be used
/// here, NotMapped with no action (not on the portal, which binds every
/// one); otherwise `None`, and the adapter's report (or Pending) applies.
pub fn config_claim(
    config: &AppConfig,
    shortcut: &KeyboardShortcut,
    os: ShortcutOs,
    portal: bool,
) -> Option<ShortcutClaim> {
    if !config.keyboard_shortcuts_enabled {
        return Some(ShortcutClaim::Off);
    }
    if !usable_here(shortcut, os) {
        return Some(ShortcutClaim::Unsupported);
    }
    let mapped =
        resolve_action(&config.device_mappings, SHORTCUTS_PROFILE_ID, &shortcut.id) != Action::None;
    (!mapped && !portal).then_some(ShortcutClaim::NotMapped)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::BTreeMap;

    fn chord(text: &str) -> Chord {
        parse_chord_text(text).unwrap_or_else(|| panic!("{text}"))
    }

    fn mac() -> ShortcutHost {
        ShortcutHost::on(ShortcutOs::MacOs)
    }

    #[test]
    fn the_key_table_has_each_code_once() {
        let mut codes: Vec<&str> = SHORTCUT_KEYS.iter().map(|k| k.code).collect();
        codes.sort_unstable();
        codes.dedup();
        assert_eq!(codes.len(), SHORTCUT_KEYS.len());
        assert!(shortcut_key("Escape").is_none());
        assert_eq!(shortcut_key_codes(ShortcutOs::MacOs).len(), 80);
        assert_eq!(shortcut_key_codes(ShortcutOs::Windows).len(), 85);
    }

    #[test]
    fn labels_follow_each_os() {
        let c = chord("ctrl+alt+shift+meta+PageDown");
        assert_eq!(chord_label(&c, ShortcutOs::MacOs), "⌃⌥⇧⌘⇟");
        assert_eq!(
            chord_label(&c, ShortcutOs::Windows),
            "Ctrl+Alt+Shift+Win+Page Down"
        );
        assert_eq!(
            chord_label(&c, ShortcutOs::Linux),
            "Ctrl+Alt+Shift+Super+Page Down"
        );
        assert_eq!(chord_text(&c), "ctrl+alt+shift+meta+PageDown");
        assert_eq!(
            parse_chord_text("meta+ctrl+KeyA"),
            Some(chord("ctrl+meta+KeyA"))
        );
        assert_eq!(parse_chord_text("ctrl+ctrl+KeyA"), None);
        assert_eq!(parse_chord_text("hyper+KeyA"), None);
        assert_eq!(parse_chord_text("ctrl+Escape"), None);
    }

    #[test]
    fn a_modifier_among_ctrl_alt_and_meta_is_required() {
        let none: &[KeyboardShortcut] = &[];
        assert_eq!(
            check_shortcut(&chord("KeyA"), none, None, &mac()),
            Err(ShortcutRefusal::NoModifier)
        );
        assert_eq!(
            check_shortcut(&chord("shift+KeyA"), none, None, &mac()),
            Err(ShortcutRefusal::ShiftOnly)
        );
        assert_eq!(
            check_shortcut(&chord("alt+shift+KeyA"), none, None, &mac()),
            Err(ShortcutRefusal::MacOptionOnly)
        );
        assert_eq!(
            check_shortcut(
                &chord("alt+shift+KeyA"),
                none,
                None,
                &ShortcutHost::on(ShortcutOs::Linux)
            ),
            Ok(None)
        );
    }

    #[test]
    fn the_live_mac_list_replaces_the_fallback() {
        let none: &[KeyboardShortcut] = &[];
        let space = chord("ctrl+alt+Space");
        assert!(matches!(
            check_shortcut(&space, none, None, &mac()),
            Err(ShortcutRefusal::SystemShortcut {
                from_settings: false,
                ..
            })
        ));
        let live = ShortcutHost {
            system_chords: Some(vec![]),
            ..mac()
        };
        assert_eq!(check_shortcut(&space, none, None, &live), Ok(None));
        let on = ShortcutHost {
            system_chords: Some(vec![space.clone()]),
            ..mac()
        };
        assert!(matches!(
            check_shortcut(&space, none, None, &on),
            Err(ShortcutRefusal::SystemShortcut {
                from_settings: true,
                ..
            })
        ));
        // The menu standards stay refused with a live list.
        assert!(check_shortcut(&chord("meta+KeyQ"), none, None, &live).is_err());
    }

    fn config_with(ids: &[&str]) -> AppConfig {
        let mut config = AppConfig::default();
        for (n, id) in ids.iter().enumerate() {
            config.keyboard_shortcuts.push(KeyboardShortcut {
                id: (*id).to_owned(),
                name: None,
                chord: chord(&format!("ctrl+alt+F{}", n + 1)),
                generation: 1,
            });
        }
        config
    }

    #[test]
    fn ids_are_never_reused() {
        let config = config_with(&["shortcut-1", "shortcut-4"]);
        assert_eq!(next_shortcut_id(&config), ("shortcut-5".into(), 6));
        let mut stored = AppConfig {
            keyboard_shortcuts_next_id: 9,
            ..AppConfig::default()
        };
        assert_eq!(next_shortcut_id(&stored).0, "shortcut-9");
        stored.device_mappings.insert(
            SHORTCUTS_PROFILE_ID.into(),
            BTreeMap::from([("shortcut-12".into(), Action::PushToTalk)]),
        );
        assert_eq!(next_shortcut_id(&stored).0, "shortcut-13");
        let odd = config_with(&["shortcut-007", "shortcut-x", "shortcut-"]);
        assert_eq!(next_shortcut_id(&odd).0, "shortcut-8");
        let full = config_with(&[&format!("shortcut-{}", u32::MAX)]);
        assert_eq!(next_shortcut_id(&full).0, "shortcut-1");
    }

    #[test]
    fn a_new_shortcut_drops_an_orphan_mapping() {
        let mut config = AppConfig::default();
        config.device_mappings.insert(
            SHORTCUTS_PROFILE_ID.into(),
            BTreeMap::from([("shortcut-1".into(), Action::PushToTalk)]),
        );
        // The orphan's id is skipped, so it's never inherited.
        let change = add_shortcut(&config, chord("ctrl+alt+KeyP"), &mac())
            .unwrap_or_else(|e| panic!("{e:?}"));
        assert_eq!(change.id, "shortcut-2");
        let mut config = AppConfig {
            keyboard_shortcuts_next_id: 1,
            ..AppConfig::default()
        };
        config.device_mappings.insert(
            SHORTCUTS_PROFILE_ID.into(),
            BTreeMap::from([("other".into(), Action::PushToTalk)]),
        );
        let change = add_shortcut(&config, chord("ctrl+alt+KeyP"), &mac())
            .unwrap_or_else(|e| panic!("{e:?}"));
        assert_eq!(change.id, "shortcut-1");
        assert_eq!(
            resolve_action(
                &change.config.device_mappings,
                SHORTCUTS_PROFILE_ID,
                "shortcut-1"
            ),
            Action::None
        );
    }

    #[test]
    fn a_rerecord_keeps_the_id_and_bumps_the_generation() {
        let config = add_shortcut(&AppConfig::default(), chord("ctrl+alt+KeyP"), &mac())
            .unwrap_or_else(|e| panic!("{e:?}"))
            .config;
        let same = rerecord_shortcut(&config, "shortcut-1", chord("ctrl+alt+KeyP"), &mac())
            .unwrap_or_else(|e| panic!("{e:?}"));
        assert_eq!(same.config, config);
        let moved = rerecord_shortcut(&config, "shortcut-1", chord("ctrl+alt+KeyO"), &mac())
            .unwrap_or_else(|e| panic!("{e:?}"));
        let shortcut = &moved.config.keyboard_shortcuts[0];
        assert_eq!(shortcut.id, "shortcut-1");
        assert_eq!(portal_shortcut_id(shortcut), "shortcut-1-g2");
        let unknown = rerecord_shortcut(&config, "shortcut-9", chord("ctrl+alt+KeyO"), &mac())
            .unwrap_or_else(|e| panic!("{e:?}"));
        assert_eq!(unknown.config, config);
    }

    #[test]
    fn names_are_trimmed_and_cut_by_grapheme() {
        assert_eq!(normalized_name("  Talk  "), Some("Talk".into()));
        assert_eq!(normalized_name(" \n "), None);
        let long = "👍🏽".repeat(41);
        assert_eq!(
            normalized_name(&long).map(|n| text::grapheme_count(&n)),
            Some(40)
        );
    }

    #[test]
    fn claims_follow_the_switch_recording_and_test_mode() {
        let mut config = add_shortcut(&AppConfig::default(), chord("ctrl+alt+KeyP"), &mac())
            .unwrap_or_else(|e| panic!("{e:?}"))
            .config;
        config = add_shortcut(&config, chord("ctrl+alt+KeyO"), &mac())
            .unwrap_or_else(|e| panic!("{e:?}"))
            .config;
        config.device_mappings.insert(
            SHORTCUTS_PROFILE_ID.into(),
            BTreeMap::from([("shortcut-2".into(), Action::PushToTalk)]),
        );
        let os = ShortcutOs::MacOs;
        let ids = |input| claimed_shortcut_ids(&config, os, input);
        assert_eq!(ids(ClaimInput::default()), ["shortcut-2"]);
        let recording = ClaimInput {
            recording: true,
            ..ClaimInput::default()
        };
        assert!(ids(recording).is_empty());
        let test = ClaimInput {
            test_mode: true,
            ..ClaimInput::default()
        };
        assert_eq!(ids(test), ["shortcut-1", "shortcut-2"]);
        let portal = ClaimInput {
            portal: true,
            recording: true,
            test_mode: false,
        };
        assert_eq!(ids(portal), ["shortcut-1", "shortcut-2"]);
        config.keyboard_shortcuts_enabled = false;
        assert!(claimed_shortcut_ids(&config, os, portal).is_empty());
    }
}
