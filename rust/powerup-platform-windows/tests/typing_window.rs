//! Typing into a real window on Windows (#166, DESIGN v2.32). CI's Windows
//! runner has a desktop session, so `SendInput` reaches a window this test
//! owns; nothing else on the machine is typed into, because the edit box
//! must be in front first or the test stops.
#![cfg(windows)]

use std::ptr::{null, null_mut};
use std::time::{Duration, Instant};

use powerup_core::platform::drive::typing_plan;
use powerup_core::platform::{InjectionTarget, Injector};
use powerup_platform_windows::{foreground_is_own, WindowsInjector};
use windows_sys::Win32::Foundation::HWND;
use windows_sys::Win32::UI::Input::KeyboardAndMouse::{
    SendInput, SetFocus, INPUT, INPUT_0, INPUT_KEYBOARD, KEYBDINPUT, KEYEVENTF_KEYUP,
};
use windows_sys::Win32::UI::WindowsAndMessaging::{
    CreateWindowExW, DestroyWindow, DispatchMessageW, GetForegroundWindow, GetWindowTextW,
    PeekMessageW, SetForegroundWindow, ShowWindow, TranslateMessage, MSG, PM_REMOVE, SW_SHOW,
    WS_OVERLAPPEDWINDOW, WS_VISIBLE,
};

fn wide(text: &str) -> Vec<u16> {
    text.encode_utf16().chain(Some(0)).collect()
}

fn pump(for_at_most: Duration, window: HWND, until: &dyn Fn(&str) -> bool) -> String {
    let deadline = Instant::now() + for_at_most;
    loop {
        // SAFETY: the window belongs to this thread; MSG is a plain struct.
        unsafe {
            let mut message: MSG = std::mem::zeroed();
            while PeekMessageW(&mut message, null_mut(), 0, 0, PM_REMOVE) != 0 {
                TranslateMessage(&message);
                DispatchMessageW(&message);
            }
        }
        let text = window_text(window);
        if until(&text) || Instant::now() >= deadline {
            return text;
        }
        std::thread::sleep(Duration::from_millis(10));
    }
}

fn window_text(window: HWND) -> String {
    let mut buffer = [0u16; 256];
    // SAFETY: a live window and a buffer of the length given.
    let length = unsafe { GetWindowTextW(window, buffer.as_mut_ptr(), buffer.len() as i32) };
    String::from_utf16_lossy(&buffer[..length.max(0) as usize])
}

fn control(down: bool) {
    let input = INPUT {
        r#type: INPUT_KEYBOARD,
        Anonymous: INPUT_0 {
            ki: KEYBDINPUT {
                wVk: 0xA2, // left Ctrl
                wScan: 0,
                dwFlags: if down { 0 } else { KEYEVENTF_KEYUP },
                time: 0,
                dwExtraInfo: 0,
            },
        },
    };
    // SAFETY: one initialized keyboard INPUT.
    unsafe { SendInput(1, &input, std::mem::size_of::<INPUT>() as i32) };
}

#[test]
fn surrogate_pairs_and_a_held_ctrl_survive_sendinput() {
    let class = wide("EDIT");
    let title = wide("");
    // SAFETY: a top-level system edit box owned by this thread, destroyed
    // at the end.
    let window = unsafe {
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
            null_mut(),
            null(),
        )
    };
    assert!(!window.is_null(), "no edit window");
    // SAFETY: plain window calls on our own window.
    unsafe {
        ShowWindow(window, SW_SHOW);
        SetForegroundWindow(window);
        SetFocus(window);
    }
    pump(Duration::from_millis(300), window, &|_| false);
    // SAFETY: a plain query.
    if unsafe { GetForegroundWindow() } != window {
        // Never type into a window that isn't ours.
        unsafe { DestroyWindow(window) };
        assert!(
            std::env::var_os("CI").is_none(),
            "the test window could not come to the front on CI"
        );
        eprintln!("skipped: the test window could not come to the front (an interactive session?)");
        return;
    }

    // The remote worker's own-window guard asks the OS, not a webview's
    // focus flag: a plain window of this process in front (as a native
    // dialog would be) counts as PowerUp's own (DESIGN v2.56 B).
    assert!(
        foreground_is_own(),
        "a window of this process in front is its own"
    );

    // The injector itself stays process-agnostic: it types into this
    // process's window when asked.
    let mut injector = WindowsInjector;
    let text = "a😀b 中文\r\n𝄞 ok";
    injector
        .perform(&typing_plan(text, false), &InjectionTarget::Foreground)
        .unwrap_or_else(|error| panic!("{error}"));
    let expected = "a😀b 中文 𝄞 ok";
    let typed = pump(Duration::from_secs(3), window, &|text| text == expected);
    assert_eq!(
        typed, expected,
        "surrogate pairs and CJK arrive whole; the line break is flattened"
    );

    // A held Ctrl: "a" must stay a letter, not select everything.
    control(true);
    let result = injector.perform(&typing_plan("ca", false), &InjectionTarget::Foreground);
    control(false);
    result.unwrap_or_else(|error| panic!("{error}"));
    let expected = format!("{expected}ca");
    let typed = pump(Duration::from_secs(3), window, &|text| text == expected);
    // SAFETY: our own window.
    unsafe { DestroyWindow(window) };
    assert_eq!(
        typed, expected,
        "a held Ctrl does not turn text into shortcuts"
    );
}
