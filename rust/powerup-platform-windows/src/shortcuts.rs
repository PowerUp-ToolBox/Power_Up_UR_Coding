//! The Shortcuts device on Windows (#301, ADR 0020, DESIGN v2.74 D).
//!
//! The Tauri shell claims each recorded chord with `global-hotkey`
//! (`RegisterHotKey` with `MOD_NOREPEAT` for the press, a
//! `GetAsyncKeyState` poll for the release). This file is what it needs
//! around that:
//!
//! - the chord ↔ virtual-key mapping: [`virtual_key`], [`chord_keys`],
//!   [`hot_key_modifiers`] and back, [`chord_from_hot_key`] (what a
//!   `WM_HOTKEY` carries). Pure, tested on every OS;
//! - the menu mask: a chord with Alt (and no Ctrl) or Win would open the
//!   app's menu bar or the Start menu when it is let go, because the app in
//!   front sees the modifier go down and up with no key between.
//!   [`needs_menu_mask`] says when, [`mask_menu_key`] taps the injector's
//!   unassigned key (`vk::MASK`) right after the press;
//! - [`wait_modifiers_up`]: remote typing triggered by a shortcut's release
//!   waits until Ctrl, Alt, Shift and Win are all up, so the typed text never
//!   turns into shortcuts (plan item 17);
//! - [`SessionWatch`]: a lock, a disconnect or a suspend ends every held
//!   shortcut (forced release, plan item 11), because the release poll may
//!   never see the key go up across them.

use std::time::Duration;

use powerup_core::shortcuts::{
    shortcut_key, Chord, KeyClass, Modifiers, ShortcutOs, SHORTCUT_KEYS,
};

use crate::injector::vk;

// MARK: Chords and virtual keys

/// `RegisterHotKey`'s modifier flags (`HOT_KEY_MODIFIERS`).
pub mod hot_key {
    pub const MOD_ALT: u32 = 0x0001;
    pub const MOD_CONTROL: u32 = 0x0002;
    pub const MOD_SHIFT: u32 = 0x0004;
    pub const MOD_WIN: u32 = 0x0008;
    /// No `WM_HOTKEY` for autorepeat: one press per hold.
    pub const MOD_NOREPEAT: u32 = 0x4000;
}

/// The named keys' virtual-key codes (`VK_SPACE`, `VK_OEM_1`, …). The
/// punctuation codes are the US layout's positions, as `global-hotkey`
/// maps them; the recorder picks the code from the layout (plan item 18).
const NAMED_KEYS: [(&str, u16); 25] = [
    ("Space", 0x20),
    ("Enter", 0x0D),
    ("Tab", 0x09),
    ("Backspace", 0x08),
    ("Delete", 0x2E),
    ("Insert", 0x2D),
    ("Home", 0x24),
    ("End", 0x23),
    ("PageUp", 0x21),
    ("PageDown", 0x22),
    ("ArrowUp", 0x26),
    ("ArrowDown", 0x28),
    ("ArrowLeft", 0x25),
    ("ArrowRight", 0x27),
    ("Minus", 0xBD),
    ("Equal", 0xBB),
    ("BracketLeft", 0xDB),
    ("BracketRight", 0xDD),
    ("Backslash", 0xDC),
    ("Semicolon", 0xBA),
    ("Quote", 0xDE),
    ("Comma", 0xBC),
    ("Period", 0xBE),
    ("Slash", 0xBF),
    ("Backquote", 0xC0),
];

/// The virtual-key code of a key in the core's key table (a W3C
/// `KeyboardEvent.code` name); `None` for anything the table doesn't have.
/// Letters are `VK_A`…`VK_Z`, digits `VK_0`…`VK_9`, F1…F24 `VK_F1`…`VK_F24`.
pub fn virtual_key(code: &str) -> Option<u16> {
    let key = shortcut_key(code)?;
    match key.class {
        KeyClass::Letter => single_ascii(code.strip_prefix("Key")?, |c| c.is_ascii_uppercase()),
        KeyClass::Digit => single_ascii(code.strip_prefix("Digit")?, |c| c.is_ascii_digit()),
        KeyClass::Function => {
            let number: u16 = code.strip_prefix('F')?.parse().ok()?;
            (1..=24).contains(&number).then(|| 0x70 + number - 1)
        }
        KeyClass::Punctuation | KeyClass::Named => NAMED_KEYS
            .iter()
            .find(|(name, _)| *name == code)
            .map(|&(_, vk_code)| vk_code),
    }
}

/// A one-character ASCII suffix that passes `is`, as its code (which is the
/// virtual key for letters and digits).
fn single_ascii(suffix: &str, is: impl Fn(char) -> bool) -> Option<u16> {
    let mut chars = suffix.chars();
    match (chars.next(), chars.next()) {
        (Some(c), None) if is(c) => Some(c as u16),
        _ => None,
    }
}

/// The key a virtual-key code stands for in the core's key table: the
/// reverse of [`virtual_key`].
pub fn key_for_virtual_key(vk_code: u16) -> Option<&'static str> {
    SHORTCUT_KEYS
        .iter()
        .filter(|key| key.on(ShortcutOs::Windows))
        .map(|key| key.code)
        .find(|code| virtual_key(code) == Some(vk_code))
}

/// The keys of a chord as Windows presses them: the left-hand modifier
/// keys in the order Ctrl, Alt, Shift, Win, then the key.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ChordKeys {
    pub modifiers: Vec<u16>,
    pub key: u16,
}

/// The keys to press for `chord`; `None` when its key isn't in the table.
pub fn chord_keys(chord: &Chord) -> Option<ChordKeys> {
    let key = virtual_key(&chord.key)?;
    let held = [
        (chord.modifiers.ctrl, vk::LCONTROL),
        (chord.modifiers.alt, vk::LMENU),
        (chord.modifiers.shift, vk::LSHIFT),
        (chord.modifiers.meta, vk::LWIN),
    ];
    Some(ChordKeys {
        modifiers: held
            .iter()
            .filter(|(on, _)| *on)
            .map(|&(_, code)| code)
            .collect(),
        key,
    })
}

/// The flags `RegisterHotKey` takes for these modifiers, with
/// `MOD_NOREPEAT` (as `global-hotkey` registers them).
pub fn hot_key_modifiers(modifiers: &Modifiers) -> u32 {
    let mut flags = hot_key::MOD_NOREPEAT;
    if modifiers.ctrl {
        flags |= hot_key::MOD_CONTROL;
    }
    if modifiers.alt {
        flags |= hot_key::MOD_ALT;
    }
    if modifiers.shift {
        flags |= hot_key::MOD_SHIFT;
    }
    if modifiers.meta {
        flags |= hot_key::MOD_WIN;
    }
    flags
}

/// The chord a hot key stands for: `WM_HOTKEY`'s low word of `lParam` (the
/// modifier flags; `MOD_NOREPEAT` is ignored) and its high word (the virtual
/// key). `None` for a key that isn't in the table.
pub fn chord_from_hot_key(flags: u32, vk_code: u16) -> Option<Chord> {
    let key = key_for_virtual_key(vk_code)?;
    Some(Chord {
        modifiers: Modifiers {
            ctrl: flags & hot_key::MOD_CONTROL != 0,
            alt: flags & hot_key::MOD_ALT != 0,
            shift: flags & hot_key::MOD_SHIFT != 0,
            meta: flags & hot_key::MOD_WIN != 0,
        },
        key: key.to_owned(),
    })
}

// MARK: The menu mask

/// Whether letting go of the chord's modifiers alone would open the app's
/// menu bar (Alt without Ctrl) or the Start menu (Win): then the press is
/// followed by [`mask_menu_key`].
pub fn needs_menu_mask(modifiers: &Modifiers) -> bool {
    (modifiers.alt && !modifiers.ctrl) || modifiers.meta
}

/// Taps the unassigned virtual key `0xE8` (down, up) with `SendInput`, as
/// AutoHotkey's menu mask key does, so the app in front sees a key between
/// the modifier's down and up. Called right after the press, while the
/// chord is still held. Best effort: when Windows blocks the input (an
/// elevated window in front) the menu may open. Off Windows: does nothing.
pub fn mask_menu_key() {
    #[cfg(windows)]
    {
        let _ = crate::injector::tap_mask();
    }
}

// MARK: Waiting for the modifiers

/// How long remote typing waits for the modifiers to be let go.
pub const MODIFIER_WAIT: Duration = Duration::from_secs(1);
/// How often it looks.
pub const MODIFIER_POLL: Duration = Duration::from_millis(20);

/// Waits (at most [`MODIFIER_WAIT`], every [`MODIFIER_POLL`]) until Ctrl,
/// Alt, Shift and Win, left and right, are all up. True when they are,
/// false when the wait ran out. Off Windows: true at once.
pub fn wait_modifiers_up() -> bool {
    wait_modifiers_up_for(MODIFIER_WAIT)
}

/// [`wait_modifiers_up`] with another limit.
pub fn wait_modifiers_up_for(at_most: Duration) -> bool {
    #[cfg(windows)]
    {
        use crate::injector::{key_down, MODIFIERS};
        wait_until(
            || !MODIFIERS.iter().any(|&code| key_down(code)),
            at_most,
            MODIFIER_POLL,
            std::thread::sleep,
        )
    }
    #[cfg(not(windows))]
    {
        let _ = at_most;
        true
    }
}

/// Asks `done` until it says yes or `at_most` has been slept away in steps
/// of `poll`. True when `done` said yes. (Only Windows waits; the tests
/// run it everywhere.)
#[cfg_attr(not(windows), allow(dead_code))]
fn wait_until(
    mut done: impl FnMut() -> bool,
    at_most: Duration,
    poll: Duration,
    mut sleep: impl FnMut(Duration),
) -> bool {
    let mut waited = Duration::ZERO;
    loop {
        if done() {
            return true;
        }
        if waited >= at_most || poll.is_zero() {
            return false;
        }
        sleep(poll);
        waited += poll;
    }
}

// MARK: Lock, disconnect and suspend

/// What [`SessionWatch`] reports. Each one ends every held shortcut.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum SessionEvent {
    /// The session was locked (Win+L, or the lock screen came up).
    Locked,
    /// The session left this screen: a console or remote disconnect, or a
    /// sign-out.
    Disconnected,
    /// The machine is going to sleep.
    Suspending,
}

/// The window messages and codes [`session_event`] reads (their
/// `windows-sys` names).
pub mod session {
    pub const WM_WTSSESSION_CHANGE: u32 = 0x02B1;
    pub const WM_POWERBROADCAST: u32 = 0x0218;
    pub const WTS_CONSOLE_DISCONNECT: usize = 0x2;
    pub const WTS_REMOTE_DISCONNECT: usize = 0x4;
    pub const WTS_SESSION_LOGOFF: usize = 0x6;
    pub const WTS_SESSION_LOCK: usize = 0x7;
    pub const PBT_APMSUSPEND: usize = 0x4;
}

/// The event a window message stands for: `WM_WTSSESSION_CHANGE` with a
/// lock, disconnect or sign-out, or `WM_POWERBROADCAST` with a suspend.
/// Anything else (an unlock, a resume, other messages) is `None`.
pub fn session_event(message: u32, wparam: usize) -> Option<SessionEvent> {
    use session::*;
    match (message, wparam) {
        (WM_WTSSESSION_CHANGE, WTS_SESSION_LOCK) => Some(SessionEvent::Locked),
        (
            WM_WTSSESSION_CHANGE,
            WTS_CONSOLE_DISCONNECT | WTS_REMOTE_DISCONNECT | WTS_SESSION_LOGOFF,
        ) => Some(SessionEvent::Disconnected),
        (WM_POWERBROADCAST, PBT_APMSUSPEND) => Some(SessionEvent::Suspending),
        _ => None,
    }
}

#[cfg(not(windows))]
mod watch {
    use powerup_core::platform::{PlatformError, PlatformResult};

    use super::SessionEvent;

    /// Off Windows: never starts.
    #[derive(Debug)]
    pub struct SessionWatch {
        _private: (),
    }

    impl SessionWatch {
        pub fn start(
            _on_event: impl FnMut(SessionEvent) + Send + 'static,
        ) -> PlatformResult<SessionWatch> {
            Err(PlatformError::Unsupported(String::from(
                "watching the session works only on Windows",
            )))
        }

        pub fn stop(self) {}
    }
}

#[cfg(windows)]
mod watch {
    use std::cell::RefCell;
    use std::panic::{catch_unwind, AssertUnwindSafe};
    use std::ptr::{null, null_mut};
    use std::sync::mpsc;
    use std::thread::JoinHandle;

    use powerup_core::platform::{PlatformError, PlatformResult};
    use windows_sys::Win32::Foundation::{HWND, LPARAM, LRESULT, WPARAM};
    use windows_sys::Win32::System::LibraryLoader::GetModuleHandleW;
    use windows_sys::Win32::System::RemoteDesktop::{
        WTSRegisterSessionNotification, WTSUnRegisterSessionNotification, NOTIFY_FOR_THIS_SESSION,
    };
    use windows_sys::Win32::UI::WindowsAndMessaging::{
        CreateWindowExW, DefWindowProcW, DestroyWindow, DispatchMessageW, GetMessageW,
        PostMessageW, PostQuitMessage, RegisterClassW, TranslateMessage, MSG, WM_CLOSE, WM_DESTROY,
        WM_POWERBROADCAST, WNDCLASSW, WS_EX_TOOLWINDOW, WS_POPUP,
    };

    use super::{session_event, SessionEvent};

    /// The watch window's class and title.
    pub const CLASS: &str = "PowerUpSessionWatch";
    pub const TITLE: &str = "PowerUp session watch";

    type Callback = Box<dyn FnMut(SessionEvent) + Send>;

    thread_local! {
        /// Each watch has its own thread, so its callback lives there.
        static CALLBACK: RefCell<Option<Callback>> = const { RefCell::new(None) };
    }

    fn wide(text: &str) -> Vec<u16> {
        text.encode_utf16().chain(Some(0)).collect()
    }

    unsafe extern "system" fn watch_proc(
        window: HWND,
        message: u32,
        wparam: WPARAM,
        lparam: LPARAM,
    ) -> LRESULT {
        if let Some(event) = session_event(message, wparam) {
            let _ = CALLBACK.try_with(|slot| {
                if let Ok(mut slot) = slot.try_borrow_mut() {
                    if let Some(callback) = slot.as_mut() {
                        // A panic must not cross into Windows.
                        let _ = catch_unwind(AssertUnwindSafe(|| callback(event)));
                    }
                }
            });
        }
        match message {
            WM_CLOSE => {
                // SAFETY: this thread's own window.
                unsafe { DestroyWindow(window) };
                0
            }
            WM_DESTROY => {
                // SAFETY: plain calls for this thread's own window.
                unsafe {
                    WTSUnRegisterSessionNotification(window);
                    PostQuitMessage(0);
                }
                0
            }
            // TRUE: PowerUp never holds up a suspend.
            WM_POWERBROADCAST => 1,
            // SAFETY: the arguments Windows passed in.
            _ => unsafe { DefWindowProcW(window, message, wparam, lparam) },
        }
    }

    fn run(callback: Callback, ready: mpsc::Sender<Result<usize, String>>) {
        let _ = CALLBACK.try_with(|slot| {
            if let Ok(mut slot) = slot.try_borrow_mut() {
                *slot = Some(callback);
            }
        });
        let class = wide(CLASS);
        let title = wide(TITLE);
        // SAFETY: a class and a hidden window owned by this thread, with
        // buffers that outlive the calls; the message loop runs until the
        // window is destroyed.
        unsafe {
            let instance = GetModuleHandleW(null());
            let class_info = WNDCLASSW {
                lpfnWndProc: Some(watch_proc),
                hInstance: instance,
                lpszClassName: class.as_ptr(),
                ..std::mem::zeroed()
            };
            // Fails when an earlier watch registered it: the class is the
            // same, so that's fine.
            RegisterClassW(&class_info);
            // A hidden, unowned top-level window: WM_POWERBROADCAST is sent
            // to those (a message-only window never gets it).
            let window = CreateWindowExW(
                WS_EX_TOOLWINDOW,
                class.as_ptr(),
                title.as_ptr(),
                WS_POPUP,
                0,
                0,
                0,
                0,
                null_mut(),
                null_mut(),
                instance,
                null(),
            );
            if window.is_null() {
                let _ = ready.send(Err(String::from(
                    "Couldn't watch for the screen locking: Windows refused the window.",
                )));
                return;
            }
            if WTSRegisterSessionNotification(window, NOTIFY_FOR_THIS_SESSION) == 0 {
                DestroyWindow(window);
                let _ = ready.send(Err(String::from(
                    "Couldn't watch for the screen locking: Windows refused.",
                )));
                return;
            }
            if ready.send(Ok(window as usize)).is_err() {
                DestroyWindow(window);
                return;
            }
            let mut message: MSG = std::mem::zeroed();
            while GetMessageW(&mut message, null_mut(), 0, 0) > 0 {
                TranslateMessage(&message);
                DispatchMessageW(&message);
            }
        }
        let _ = CALLBACK.try_with(|slot| {
            if let Ok(mut slot) = slot.try_borrow_mut() {
                slot.take();
            }
        });
    }

    /// Watches this session for a lock, a disconnect, a sign-out or a
    /// suspend, and calls back on its own thread for each. It ends with
    /// [`SessionWatch::stop`] or when dropped.
    #[derive(Debug)]
    pub struct SessionWatch {
        /// The watch window (an `HWND`, kept as a number to cross threads).
        window: usize,
        thread: Option<JoinHandle<()>>,
    }

    impl SessionWatch {
        /// Starts the watch thread and its hidden window.
        pub fn start(
            on_event: impl FnMut(SessionEvent) + Send + 'static,
        ) -> PlatformResult<SessionWatch> {
            let (ready, started) = mpsc::channel();
            let callback: Callback = Box::new(on_event);
            let thread = std::thread::Builder::new()
                .name(String::from("powerup-session-watch"))
                .spawn(move || run(callback, ready))
                .map_err(|error| {
                    PlatformError::Failed(format!("Couldn't watch for the screen locking: {error}"))
                })?;
            match started.recv() {
                Ok(Ok(window)) => Ok(SessionWatch {
                    window,
                    thread: Some(thread),
                }),
                Ok(Err(text)) => {
                    let _ = thread.join();
                    Err(PlatformError::Failed(text))
                }
                Err(_) => {
                    let _ = thread.join();
                    Err(PlatformError::Failed(String::from(
                        "Couldn't watch for the screen locking.",
                    )))
                }
            }
        }

        /// Ends the watch: closes the window and waits for its thread.
        pub fn stop(mut self) {
            self.end();
        }

        fn end(&mut self) {
            if let Some(thread) = self.thread.take() {
                // SAFETY: posting to a window handle is safe even when it
                // has gone; then the thread has already ended.
                unsafe { PostMessageW(self.window as HWND, WM_CLOSE, 0, 0) };
                let _ = thread.join();
            }
        }
    }

    impl Drop for SessionWatch {
        fn drop(&mut self) {
            self.end();
        }
    }
}

pub use watch::SessionWatch;
#[cfg(windows)]
pub use watch::{CLASS as SESSION_WATCH_CLASS, TITLE as SESSION_WATCH_TITLE};

#[cfg(test)]
mod tests {
    use super::*;
    use powerup_core::shortcuts::{check_shortcut, ShortcutHost};

    fn chord(ctrl: bool, alt: bool, shift: bool, meta: bool, key: &str) -> Chord {
        Chord {
            modifiers: Modifiers {
                ctrl,
                alt,
                shift,
                meta,
            },
            key: key.to_owned(),
        }
    }

    #[test]
    fn every_key_windows_has_a_virtual_key_of_its_own() {
        let codes: Vec<&str> = SHORTCUT_KEYS
            .iter()
            .filter(|key| key.on(ShortcutOs::Windows))
            .map(|key| key.code)
            .collect();
        assert_eq!(codes.len(), 85, "Windows has every key in the table");
        let mut seen = std::collections::HashSet::new();
        for code in codes {
            let vk_code = virtual_key(code).unwrap_or_else(|| panic!("{code} has no virtual key"));
            assert!(seen.insert(vk_code), "{code} shares {vk_code:#04x}");
            assert_eq!(
                key_for_virtual_key(vk_code),
                Some(code),
                "{code} round trip"
            );
        }
    }

    #[test]
    fn virtual_keys_are_the_windows_codes() {
        // The values global-hotkey's key_to_vk registers.
        let table = [
            ("KeyA", 0x41),
            ("KeyP", 0x50),
            ("KeyZ", 0x5A),
            ("Digit0", 0x30),
            ("Digit9", 0x39),
            ("F1", 0x70),
            ("F9", 0x78),
            ("F12", 0x7B),
            ("F13", 0x7C),
            ("F19", 0x82),
            ("F24", 0x87),
            ("Space", 0x20),
            ("Enter", 0x0D),
            ("Tab", 0x09),
            ("Backspace", 0x08),
            ("Delete", 0x2E),
            ("Insert", 0x2D),
            ("Home", 0x24),
            ("End", 0x23),
            ("PageUp", 0x21),
            ("PageDown", 0x22),
            ("ArrowLeft", 0x25),
            ("ArrowUp", 0x26),
            ("ArrowRight", 0x27),
            ("ArrowDown", 0x28),
            ("Semicolon", 0xBA),
            ("Equal", 0xBB),
            ("Comma", 0xBC),
            ("Minus", 0xBD),
            ("Period", 0xBE),
            ("Slash", 0xBF),
            ("Backquote", 0xC0),
            ("BracketLeft", 0xDB),
            ("Backslash", 0xDC),
            ("BracketRight", 0xDD),
            ("Quote", 0xDE),
        ];
        for (code, expected) in table {
            assert_eq!(virtual_key(code), Some(expected), "{code}");
        }
    }

    #[test]
    fn keys_outside_the_table_have_no_virtual_key() {
        for code in [
            "",
            "Escape",
            "ShiftLeft",
            "ControlLeft",
            "MetaLeft",
            "AltLeft",
            "CapsLock",
            "Numpad1",
            "F25",
            "F0",
            "Keya",
            "KeyAA",
            "Digit10",
            "MediaPlayPause",
            "keya",
        ] {
            assert_eq!(virtual_key(code), None, "{code:?}");
        }
        for vk_code in [
            0x00,
            vk::ESCAPE,
            vk::LSHIFT,
            vk::LCONTROL,
            vk::LMENU,
            vk::LWIN,
            vk::MASK,
            0x14,
            0x61,
            0x88,
            0xB3,
        ] {
            assert_eq!(key_for_virtual_key(vk_code), None, "{vk_code:#04x}");
        }
    }

    #[test]
    fn a_chord_presses_left_hand_modifiers_in_order_then_its_key() {
        assert_eq!(
            chord_keys(&chord(true, true, true, true, "Space")),
            Some(ChordKeys {
                modifiers: vec![vk::LCONTROL, vk::LMENU, vk::LSHIFT, vk::LWIN],
                key: 0x20,
            })
        );
        assert_eq!(
            chord_keys(&chord(false, true, false, false, "KeyP")),
            Some(ChordKeys {
                modifiers: vec![vk::LMENU],
                key: 0x50,
            })
        );
        assert_eq!(
            chord_keys(&chord(true, false, false, false, "Escape")),
            None
        );
    }

    #[test]
    fn hot_key_flags_round_trip_every_modifier_set() {
        for bits in 0u8..16 {
            let modifiers = Modifiers {
                ctrl: bits & 1 != 0,
                alt: bits & 2 != 0,
                shift: bits & 4 != 0,
                meta: bits & 8 != 0,
            };
            let flags = hot_key_modifiers(&modifiers);
            assert_ne!(flags & hot_key::MOD_NOREPEAT, 0, "always no repeat");
            let back = chord_from_hot_key(flags, 0x78).unwrap_or_else(|| panic!("F9"));
            assert_eq!(back.modifiers, modifiers);
            assert_eq!(back.key, "F9");
            // WM_HOTKEY's lParam carries the flags without MOD_NOREPEAT.
            let back = chord_from_hot_key(flags & !hot_key::MOD_NOREPEAT, 0x78);
            assert_eq!(back.map(|chord| chord.modifiers), Some(modifiers));
        }
        assert_eq!(
            hot_key_modifiers(&chord(true, true, false, false, "Space").modifiers),
            0x4003
        );
        assert_eq!(
            hot_key_modifiers(&chord(false, false, true, true, "Space").modifiers),
            0x400C
        );
        assert_eq!(chord_from_hot_key(0x0003, vk::ESCAPE), None);
    }

    #[test]
    fn chords_round_trip_through_the_hot_key_for_every_key() {
        for key in SHORTCUT_KEYS
            .iter()
            .filter(|key| key.on(ShortcutOs::Windows))
        {
            let original = chord(true, true, false, false, key.code);
            let keys = chord_keys(&original).unwrap_or_else(|| panic!("{}", key.code));
            let back = chord_from_hot_key(hot_key_modifiers(&original.modifiers), keys.key);
            assert_eq!(back.as_ref(), Some(&original), "{}", key.code);
        }
    }

    #[test]
    fn alt_without_ctrl_or_any_win_chord_needs_the_menu_mask() {
        // (ctrl, alt, shift, meta) → needs the mask
        let table = [
            ((false, true, false, false), true),  // Alt+P: the menu bar
            ((false, true, true, false), true),   // Alt+Shift+P
            ((true, true, false, false), false),  // Ctrl+Alt: Ctrl cancels the menu
            ((true, true, true, false), false),   // Ctrl+Alt+Shift
            ((false, false, false, true), true),  // Win+P: the Start menu
            ((true, false, false, true), true),   // Ctrl+Win
            ((true, true, true, true), true),     // all four
            ((true, false, false, false), false), // Ctrl+P
            ((true, false, true, false), false),  // Ctrl+Shift+P
            ((false, false, true, false), false), // Shift alone (never a shortcut)
        ];
        for ((ctrl, alt, shift, meta), expected) in table {
            let modifiers = Modifiers {
                ctrl,
                alt,
                shift,
                meta,
            };
            assert_eq!(needs_menu_mask(&modifiers), expected, "{modifiers:?}");
        }
    }

    #[test]
    fn the_mask_tap_is_the_injectors_unassigned_key() {
        use crate::injector::{WinInput, MASK_TAP};
        assert_eq!(
            MASK_TAP,
            [
                WinInput::Key {
                    vk: 0xE8,
                    down: true
                },
                WinInput::Key {
                    vk: 0xE8,
                    down: false
                },
            ]
        );
    }

    #[test]
    fn the_wait_stops_as_soon_as_the_modifiers_are_up() {
        let mut asked = 0;
        let mut slept = Vec::new();
        let up = wait_until(
            || {
                asked += 1;
                asked == 3
            },
            MODIFIER_WAIT,
            MODIFIER_POLL,
            |step| slept.push(step),
        );
        assert!(up);
        assert_eq!(asked, 3);
        assert_eq!(slept, vec![MODIFIER_POLL; 2]);
    }

    #[test]
    fn the_wait_gives_up_after_a_second_of_held_modifiers() {
        let mut asked = 0;
        let mut slept = Duration::ZERO;
        let up = wait_until(
            || {
                asked += 1;
                false
            },
            MODIFIER_WAIT,
            MODIFIER_POLL,
            |step| slept += step,
        );
        assert!(!up);
        assert_eq!(slept, Duration::from_secs(1), "1 s in 20 ms steps");
        assert_eq!(
            asked, 51,
            "once before each of the 50 sleeps, and once after"
        );
        // A zero poll never spins.
        assert!(!wait_until(|| false, MODIFIER_WAIT, Duration::ZERO, |_| {}));
        // Already up: no sleep at all.
        let mut slept = 0;
        assert!(wait_until(
            || true,
            MODIFIER_WAIT,
            MODIFIER_POLL,
            |_| slept += 1
        ));
        assert_eq!(slept, 0);
    }

    #[cfg(not(windows))]
    #[test]
    fn off_windows_nothing_waits_masks_or_watches() {
        assert!(wait_modifiers_up());
        mask_menu_key();
        assert!(SessionWatch::start(|_| {}).is_err());
    }

    #[test]
    fn a_lock_a_disconnect_or_a_suspend_ends_the_holds() {
        use session::*;
        let table = [
            (
                WM_WTSSESSION_CHANGE,
                WTS_SESSION_LOCK,
                Some(SessionEvent::Locked),
            ),
            (
                WM_WTSSESSION_CHANGE,
                WTS_CONSOLE_DISCONNECT,
                Some(SessionEvent::Disconnected),
            ),
            (
                WM_WTSSESSION_CHANGE,
                WTS_REMOTE_DISCONNECT,
                Some(SessionEvent::Disconnected),
            ),
            (
                WM_WTSSESSION_CHANGE,
                WTS_SESSION_LOGOFF,
                Some(SessionEvent::Disconnected),
            ),
            (WM_WTSSESSION_CHANGE, 0x8, None), // WTS_SESSION_UNLOCK
            (WM_WTSSESSION_CHANGE, 0x1, None), // WTS_CONSOLE_CONNECT
            (WM_WTSSESSION_CHANGE, 0x5, None), // WTS_SESSION_LOGON
            (
                WM_POWERBROADCAST,
                PBT_APMSUSPEND,
                Some(SessionEvent::Suspending),
            ),
            (WM_POWERBROADCAST, 0x7, None),   // PBT_APMRESUMESUSPEND
            (WM_POWERBROADCAST, 0x12, None),  // PBT_APMRESUMEAUTOMATIC
            (0x0100, WTS_SESSION_LOCK, None), // WM_KEYDOWN
        ];
        for (message, wparam, expected) in table {
            assert_eq!(
                session_event(message, wparam),
                expected,
                "{message:#x} {wparam:#x}"
            );
        }
    }

    #[cfg(windows)]
    #[test]
    fn the_codes_are_windows_own() {
        use windows_sys::Win32::UI::Input::KeyboardAndMouse as kb;
        use windows_sys::Win32::UI::WindowsAndMessaging as wm;
        assert_eq!(hot_key::MOD_ALT, kb::MOD_ALT);
        assert_eq!(hot_key::MOD_CONTROL, kb::MOD_CONTROL);
        assert_eq!(hot_key::MOD_SHIFT, kb::MOD_SHIFT);
        assert_eq!(hot_key::MOD_WIN, kb::MOD_WIN);
        assert_eq!(hot_key::MOD_NOREPEAT, kb::MOD_NOREPEAT);
        assert_eq!(virtual_key("F19"), Some(kb::VK_F19));
        assert_eq!(virtual_key("Quote"), Some(kb::VK_OEM_7));
        assert_eq!(virtual_key("PageDown"), Some(kb::VK_NEXT));
        assert_eq!(session::WM_WTSSESSION_CHANGE, wm::WM_WTSSESSION_CHANGE);
        assert_eq!(session::WM_POWERBROADCAST, wm::WM_POWERBROADCAST);
        assert_eq!(session::WTS_SESSION_LOCK, wm::WTS_SESSION_LOCK as usize);
        assert_eq!(session::WTS_SESSION_LOGOFF, wm::WTS_SESSION_LOGOFF as usize);
        assert_eq!(
            session::WTS_CONSOLE_DISCONNECT,
            wm::WTS_CONSOLE_DISCONNECT as usize
        );
        assert_eq!(
            session::WTS_REMOTE_DISCONNECT,
            wm::WTS_REMOTE_DISCONNECT as usize
        );
        assert_eq!(session::PBT_APMSUSPEND, wm::PBT_APMSUSPEND as usize);
    }

    #[test]
    fn the_integration_test_chords_are_ones_powerup_records() {
        // tests/shortcuts_window.rs presses these on CI.
        let host = ShortcutHost::on(ShortcutOs::Windows);
        for chord in [
            chord(true, true, true, false, "F19"),
            chord(false, true, false, false, "F20"),
        ] {
            assert!(
                check_shortcut(&chord, &[], None, &host).is_ok(),
                "{chord:?}"
            );
            assert!(chord_keys(&chord).is_some());
        }
    }
}
