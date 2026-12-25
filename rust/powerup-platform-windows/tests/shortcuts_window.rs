//! A Shortcuts chord claimed for real on Windows (#301, DESIGN v2.74 D).
//!
//! The chord is claimed the way the Tauri shell claims it (`global-hotkey`:
//! `RegisterHotKey` for the press, a `GetAsyncKeyState` poll for the
//! release), then pressed and let go with `SendInput`, using the keys
//! `shortcuts::chord_keys` maps it to. The keys go to a window this test
//! owns, which must be in front first or the test stops, so nothing else on
//! the machine gets them. It runs only on CI (the `CI` variable): on a
//! person's own Windows machine it would press keys and take a hot key.
//! The chords are ones nothing else uses: Ctrl+Alt+Shift+F19 and Alt+F20.
#![cfg(windows)]

use std::cell::RefCell;
use std::ptr::{null, null_mut};
use std::str::FromStr;
use std::sync::mpsc;
use std::time::{Duration, Instant};

use global_hotkey::hotkey::{Code, HotKey, Modifiers as HotKeyModifiers};
use global_hotkey::{GlobalHotKeyEvent, GlobalHotKeyManager, HotKeyState};
use powerup_core::shortcuts::{Chord, Modifiers};
use powerup_platform_windows::shortcuts::{
    chord_keys, mask_menu_key, needs_menu_mask, session, wait_modifiers_up, wait_modifiers_up_for,
    SessionEvent, SessionWatch, SESSION_WATCH_CLASS, SESSION_WATCH_TITLE,
};
use windows_sys::Win32::Foundation::{HWND, LPARAM, LRESULT, WPARAM};
use windows_sys::Win32::System::LibraryLoader::GetModuleHandleW;
use windows_sys::Win32::UI::Input::KeyboardAndMouse::{
    SendInput, SetFocus, INPUT, INPUT_0, INPUT_KEYBOARD, KEYBDINPUT, KEYEVENTF_EXTENDEDKEY,
    KEYEVENTF_KEYUP,
};
use windows_sys::Win32::UI::WindowsAndMessaging::{
    CreateWindowExW, DefWindowProcW, DestroyWindow, DispatchMessageW, FindWindowW,
    GetForegroundWindow, PeekMessageW, PostMessageW, RegisterClassW, SetForegroundWindow,
    ShowWindow, TranslateMessage, MSG, PM_REMOVE, SC_KEYMENU, SW_SHOW, WM_KEYDOWN, WM_SYSCOMMAND,
    WM_SYSKEYDOWN, WNDCLASSW, WS_OVERLAPPEDWINDOW, WS_VISIBLE,
};

const MASK: u16 = 0xE8;

fn wide(text: &str) -> Vec<u16> {
    text.encode_utf16().chain(Some(0)).collect()
}

/// What the test window saw.
#[derive(Debug, Default)]
struct Seen {
    /// The virtual keys of WM_KEYDOWN and WM_SYSKEYDOWN, in order.
    keys_down: Vec<u16>,
    /// WM_SYSCOMMAND SC_KEYMENU: Alt let go alone, the menu bar opening.
    menu_opened: usize,
}

thread_local! {
    static SEEN: RefCell<Seen> = RefCell::new(Seen::default());
}

unsafe extern "system" fn test_proc(
    window: HWND,
    message: u32,
    wparam: WPARAM,
    lparam: LPARAM,
) -> LRESULT {
    match message {
        WM_KEYDOWN | WM_SYSKEYDOWN => {
            let _ = SEEN.try_with(|seen| {
                if let Ok(mut seen) = seen.try_borrow_mut() {
                    seen.keys_down.push(wparam as u16);
                }
            });
        }
        WM_SYSCOMMAND if (wparam as u32 & 0xFFF0) == SC_KEYMENU => {
            let _ = SEEN.try_with(|seen| {
                if let Ok(mut seen) = seen.try_borrow_mut() {
                    seen.menu_opened += 1;
                }
            });
            // Never enter menu mode, so the pump keeps running.
            return 0;
        }
        _ => {}
    }
    // SAFETY: the arguments Windows passed in.
    unsafe { DefWindowProcW(window, message, wparam, lparam) }
}

/// The test's own window, in front and focused; destroyed when dropped.
struct TestWindow(HWND);

impl TestWindow {
    /// `None` when it can't come to the front (keys must never go elsewhere).
    fn in_front() -> Option<TestWindow> {
        let class = wide("PowerUpShortcutsTest");
        let title = wide("PowerUp shortcuts test");
        // SAFETY: a class and a window owned by this thread, with buffers
        // that outlive the calls.
        let window = unsafe {
            let instance = GetModuleHandleW(null());
            let class_info = WNDCLASSW {
                lpfnWndProc: Some(test_proc),
                hInstance: instance,
                lpszClassName: class.as_ptr(),
                ..std::mem::zeroed()
            };
            RegisterClassW(&class_info);
            CreateWindowExW(
                0,
                class.as_ptr(),
                title.as_ptr(),
                WS_OVERLAPPEDWINDOW | WS_VISIBLE,
                100,
                100,
                480,
                160,
                null_mut(),
                null_mut(),
                instance,
                null(),
            )
        };
        assert!(!window.is_null(), "no test window");
        let window = TestWindow(window);
        // SAFETY: plain window calls on our own window.
        unsafe {
            ShowWindow(window.0, SW_SHOW);
            SetForegroundWindow(window.0);
            SetFocus(window.0);
        }
        pump(Duration::from_millis(300), &mut || false);
        // SAFETY: a plain query.
        (unsafe { GetForegroundWindow() } == window.0).then_some(window)
    }
}

impl Drop for TestWindow {
    fn drop(&mut self) {
        // SAFETY: our own window.
        unsafe { DestroyWindow(self.0) };
    }
}

/// Runs this thread's messages (the test window's and global-hotkey's,
/// whose window belongs to this thread too) until `until` or the deadline.
fn pump(for_at_most: Duration, until: &mut dyn FnMut() -> bool) -> bool {
    let deadline = Instant::now() + for_at_most;
    loop {
        // SAFETY: windows of this thread; MSG is a plain struct.
        unsafe {
            let mut message: MSG = std::mem::zeroed();
            while PeekMessageW(&mut message, null_mut(), 0, 0, PM_REMOVE) != 0 {
                TranslateMessage(&message);
                DispatchMessageW(&message);
            }
        }
        if until() {
            return true;
        }
        if Instant::now() >= deadline {
            return false;
        }
        std::thread::sleep(Duration::from_millis(10));
    }
}

fn seen<T>(read: impl FnOnce(&Seen) -> T) -> T {
    SEEN.with(|seen| read(&seen.borrow()))
}

/// Keys this test pressed; every one still down is let go when dropped,
/// so a failing test never leaves a modifier stuck on the runner.
#[derive(Default)]
struct Pressed(Vec<u16>);

/// Sends one key event; false when Windows refused it.
fn send_key(vk_code: u16, down: bool) -> bool {
    let mut flags = if down { 0 } else { KEYEVENTF_KEYUP };
    if matches!(vk_code, 0x5B | 0x5C | 0xA3 | 0xA5) {
        flags |= KEYEVENTF_EXTENDEDKEY;
    }
    let input = INPUT {
        r#type: INPUT_KEYBOARD,
        Anonymous: INPUT_0 {
            ki: KEYBDINPUT {
                wVk: vk_code,
                wScan: 0,
                dwFlags: flags,
                time: 0,
                dwExtraInfo: 0,
            },
        },
    };
    // SAFETY: one initialized keyboard INPUT.
    unsafe { SendInput(1, &input, std::mem::size_of::<INPUT>() as i32) == 1 }
}

impl Pressed {
    fn key(&mut self, vk_code: u16, down: bool) {
        assert!(send_key(vk_code, down), "SendInput refused {vk_code:#04x}");
        if down {
            self.0.push(vk_code);
        } else {
            self.0.retain(|&code| code != vk_code);
        }
    }
}

impl Drop for Pressed {
    fn drop(&mut self) {
        // Never panics: a panic here, during a failing test, would abort.
        for vk_code in std::mem::take(&mut self.0).into_iter().rev() {
            send_key(vk_code, false);
        }
    }
}

/// The hot key the Tauri shell registers for a chord (main.rs
/// `shortcut_for`: ctrl → CONTROL, alt → ALT, shift → SHIFT, meta → SUPER).
fn hot_key(chord: &Chord) -> HotKey {
    let mut modifiers = HotKeyModifiers::empty();
    if chord.modifiers.ctrl {
        modifiers |= HotKeyModifiers::CONTROL;
    }
    if chord.modifiers.alt {
        modifiers |= HotKeyModifiers::ALT;
    }
    if chord.modifiers.shift {
        modifiers |= HotKeyModifiers::SHIFT;
    }
    if chord.modifiers.meta {
        modifiers |= HotKeyModifiers::SUPER;
    }
    let code = Code::from_str(&chord.key).unwrap_or_else(|_| panic!("no code {}", chord.key));
    HotKey::new(Some(modifiers), code)
}

/// The next press or release of hot key `id`, pumping meanwhile.
fn next_state(id: u32, for_at_most: Duration) -> Option<HotKeyState> {
    let mut state = None;
    pump(for_at_most, &mut || {
        while let Ok(event) = GlobalHotKeyEvent::receiver().try_recv() {
            if event.id == id {
                state = Some(event.state);
                return true;
            }
        }
        false
    });
    state
}

/// Claims `chord`, presses it, checks the press, lets the key go, checks
/// the release, lets the modifiers go and gives the claim back.
fn press_and_release(manager: &GlobalHotKeyManager, chord: &Chord) {
    let keys = chord_keys(chord).unwrap_or_else(|| panic!("no keys for {chord:?}"));
    let hot_key = hot_key(chord);
    manager
        .register(hot_key)
        .unwrap_or_else(|error| panic!("couldn't claim {chord:?}: {error}"));
    SEEN.with(|seen| *seen.borrow_mut() = Seen::default());

    let mut pressed = Pressed::default();
    for &modifier in &keys.modifiers {
        pressed.key(modifier, true);
    }
    pressed.key(keys.key, true);
    assert_eq!(
        next_state(hot_key.id(), Duration::from_secs(3)),
        Some(HotKeyState::Pressed),
        "{chord:?}: the press arrives"
    );
    if needs_menu_mask(&chord.modifiers) {
        mask_menu_key();
        assert!(
            pump(Duration::from_secs(2), &mut || seen(|seen| seen
                .keys_down
                .contains(&MASK))),
            "{chord:?}: the menu mask reaches the window in front"
        );
    }
    assert!(
        !wait_modifiers_up_for(Duration::from_millis(100)),
        "{chord:?}: the modifiers are still held"
    );

    pressed.key(keys.key, false);
    assert_eq!(
        next_state(hot_key.id(), Duration::from_secs(3)),
        Some(HotKeyState::Released),
        "{chord:?}: the release arrives once the key is up"
    );
    for &modifier in keys.modifiers.iter().rev() {
        pressed.key(modifier, false);
    }
    assert!(wait_modifiers_up(), "{chord:?}: every modifier is up");
    pump(Duration::from_millis(200), &mut || false);

    seen(|seen| {
        assert!(
            !seen.keys_down.contains(&keys.key),
            "{chord:?}: the claimed key never reaches the window in front: {seen:?}"
        );
        for modifier in &keys.modifiers {
            // A window's key messages name Shift, Ctrl and Alt without
            // their side (VK_SHIFT, VK_CONTROL, VK_MENU); Win keeps it.
            let message_key = match *modifier {
                0xA0 | 0xA1 => 0x10,
                0xA2 | 0xA3 => 0x11,
                0xA4 | 0xA5 => 0x12,
                other => other,
            };
            assert!(
                seen.keys_down.contains(&message_key),
                "{chord:?}: the window in front saw {modifier:#04x} go down: {seen:?}"
            );
        }
        if needs_menu_mask(&chord.modifiers) {
            assert_eq!(
                seen.menu_opened, 0,
                "{chord:?}: letting Alt go doesn't open the menu bar"
            );
        }
    });
    manager
        .unregister(hot_key)
        .unwrap_or_else(|error| panic!("couldn't give {chord:?} back: {error}"));
}

#[test]
fn a_claimed_chord_reports_its_press_and_its_release() {
    if std::env::var_os("CI").is_none() {
        eprintln!("skipped: runs only on CI, where pressing keys and claiming a hot key is safe");
        return;
    }
    let Some(_window) = TestWindow::in_front() else {
        panic!("the test window could not come to the front on CI");
    };
    let manager =
        GlobalHotKeyManager::new().unwrap_or_else(|error| panic!("no hot key manager: {error}"));
    let chords = [
        // Ctrl+Alt+Shift: no menu mask.
        Chord {
            modifiers: Modifiers {
                ctrl: true,
                alt: true,
                shift: true,
                meta: false,
            },
            key: String::from("F19"),
        },
        // Alt alone: the menu mask.
        Chord {
            modifiers: Modifiers {
                ctrl: false,
                alt: true,
                shift: false,
                meta: false,
            },
            key: String::from("F20"),
        },
    ];
    for chord in &chords {
        press_and_release(&manager, chord);
    }
}

#[test]
fn the_session_watch_reports_a_lock_and_a_suspend_and_stops() {
    let (sender, events) = mpsc::channel();
    let watch = SessionWatch::start(move |event| {
        let _ = sender.send(event);
    })
    .unwrap_or_else(|error| panic!("{error}"));
    let class = wide(SESSION_WATCH_CLASS);
    let title = wide(SESSION_WATCH_TITLE);
    // SAFETY: a plain lookup of the watch's own hidden window.
    let window = unsafe { FindWindowW(class.as_ptr(), title.as_ptr()) };
    assert!(!window.is_null(), "the watch has its window");

    // The messages Windows would send; nothing is really locked.
    // SAFETY: posting to the watch's own window.
    unsafe {
        PostMessageW(
            window,
            session::WM_WTSSESSION_CHANGE,
            session::WTS_SESSION_LOCK,
            0,
        );
        PostMessageW(window, session::WM_WTSSESSION_CHANGE, 0x8, 0); // unlock: nothing
        PostMessageW(
            window,
            session::WM_POWERBROADCAST,
            session::PBT_APMSUSPEND,
            0,
        );
    }
    let wait = Duration::from_secs(3);
    assert_eq!(events.recv_timeout(wait).ok(), Some(SessionEvent::Locked));
    assert_eq!(
        events.recv_timeout(wait).ok(),
        Some(SessionEvent::Suspending)
    );

    watch.stop();
    // SAFETY: a plain lookup.
    let window = unsafe { FindWindowW(class.as_ptr(), title.as_ptr()) };
    assert!(window.is_null(), "stopping closes the window");
    assert!(
        events.recv_timeout(Duration::from_millis(100)).is_err(),
        "and the callback is gone"
    );
}
