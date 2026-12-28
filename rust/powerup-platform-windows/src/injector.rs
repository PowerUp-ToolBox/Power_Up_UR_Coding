//! The Windows injector (#166, DESIGN v2.32): remote mode's keystrokes
//! through `SendInput`.
//!
//! The core makes the plan (`platform::drive::typing_plan`, `key_plan`):
//! line breaks flattened, modifiers cleared, one Unicode event per UTF-16
//! unit, Enter, modifiers restored. [`inputs_for`] turns the plan into
//! Windows key events, a pure function tested on every OS. The Windows part
//! only reads the held modifiers, brings a named window forward and sends.

use powerup_core::platform::{InjectedKey, KeyStep};

/// Virtual-key codes this file uses.
pub mod vk {
    pub const SHIFT: u16 = 0x10;
    pub const TAB: u16 = 0x09;
    pub const RETURN: u16 = 0x0D;
    pub const ESCAPE: u16 = 0x1B;
    pub const LSHIFT: u16 = 0xA0;
    pub const RSHIFT: u16 = 0xA1;
    pub const LCONTROL: u16 = 0xA2;
    pub const RCONTROL: u16 = 0xA3;
    pub const LMENU: u16 = 0xA4;
    pub const RMENU: u16 = 0xA5;
    pub const LWIN: u16 = 0x5B;
    pub const RWIN: u16 = 0x5C;
    /// Unassigned: pressed before Alt or Win is lifted, so lifting them
    /// alone doesn't open the Start menu or a menu bar.
    pub const MASK: u16 = 0xE8;
}

/// The modifiers that are cleared, in the order they are lifted.
pub const MODIFIERS: [u16; 8] = [
    vk::LCONTROL,
    vk::RCONTROL,
    vk::LMENU,
    vk::RMENU,
    vk::LWIN,
    vk::RWIN,
    vk::LSHIFT,
    vk::RSHIFT,
];

/// One Windows key event, or a pause between them.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum WinInput {
    Key {
        vk: u16,
        down: bool,
    },
    Unicode {
        unit: u16,
        down: bool,
    },
    /// Milliseconds: 50 before Enter after text, as macOS waits; 2 between
    /// chunks of text.
    Pause(u32),
}

/// The menu-mask tap: [`vk::MASK`] down and up. Sent before Alt or Win is
/// lifted, and right after a Shortcuts chord with Alt or Win is pressed
/// (`shortcuts::mask_menu_key`, DESIGN v2.74 D), so the app in front never
/// sees Alt or Win go down and up alone.
pub(crate) const MASK_TAP: [WinInput; 2] = [
    WinInput::Key {
        vk: vk::MASK,
        down: true,
    },
    WinInput::Key {
        vk: vk::MASK,
        down: false,
    },
];

/// How many UTF-16 units go in one `SendInput` before a short pause
/// (macOS: 20 per event); a pair is never split.
pub const CHUNK_UNITS: usize = 20;

fn is_high_surrogate(unit: u16) -> bool {
    (0xD800..=0xDBFF).contains(&unit)
}

fn key_code(key: InjectedKey) -> u16 {
    match key {
        InjectedKey::Enter => vk::RETURN,
        InjectedKey::Escape => vk::ESCAPE,
        InjectedKey::Tab => vk::TAB,
    }
}

/// Whether a virtual key needs `KEYEVENTF_EXTENDEDKEY`.
pub fn is_extended(vk_code: u16) -> bool {
    matches!(vk_code, vk::RCONTROL | vk::RMENU | vk::LWIN | vk::RWIN)
}

/// The Windows key events for a plan, given the modifiers held now
/// (from [`MODIFIERS`]).
///
/// - `ClearModifiers` lifts each held one (Shift kept with `keep_shift`),
///   after a mask key when Alt or Win is among them. `RestoreModifiers`
///   presses back what was lifted, in reverse.
/// - `Unit` is a Unicode down and up; a pause every [`CHUNK_UNITS`] units,
///   never inside a surrogate pair.
/// - `Key` waits 50 ms after text, then a down and up.
pub fn inputs_for(steps: &[KeyStep], held: &[u16]) -> Vec<WinInput> {
    let mut inputs = Vec::new();
    let mut lifted: Vec<u16> = Vec::new();
    let mut units_in_chunk = 0usize;
    let mut after_text = false;
    let mut last_unit = 0u16;
    for step in steps {
        match *step {
            KeyStep::ClearModifiers { keep_shift } => {
                lifted = MODIFIERS
                    .iter()
                    .copied()
                    .filter(|code| held.contains(code))
                    .filter(|code| !(keep_shift && matches!(*code, vk::LSHIFT | vk::RSHIFT)))
                    .collect();
                if lifted
                    .iter()
                    .any(|code| matches!(*code, vk::LMENU | vk::RMENU | vk::LWIN | vk::RWIN))
                {
                    inputs.extend(MASK_TAP);
                }
                inputs.extend(lifted.iter().map(|&code| WinInput::Key {
                    vk: code,
                    down: false,
                }));
            }
            KeyStep::RestoreModifiers => {
                inputs.extend(lifted.iter().rev().map(|&code| WinInput::Key {
                    vk: code,
                    down: true,
                }));
                lifted.clear();
            }
            KeyStep::Unit(unit) => {
                if units_in_chunk >= CHUNK_UNITS && !is_high_surrogate(last_unit) {
                    inputs.push(WinInput::Pause(2));
                    units_in_chunk = 0;
                }
                inputs.push(WinInput::Unicode { unit, down: true });
                inputs.push(WinInput::Unicode { unit, down: false });
                units_in_chunk += 1;
                last_unit = unit;
                after_text = true;
            }
            KeyStep::Key(key) => {
                if after_text {
                    inputs.push(WinInput::Pause(50));
                    after_text = false;
                }
                let code = key_code(key);
                inputs.push(WinInput::Key {
                    vk: code,
                    down: true,
                });
                inputs.push(WinInput::Key {
                    vk: code,
                    down: false,
                });
            }
            KeyStep::ShiftDown => inputs.push(WinInput::Key {
                vk: vk::SHIFT,
                down: true,
            }),
            KeyStep::ShiftUp => inputs.push(WinInput::Key {
                vk: vk::SHIFT,
                down: false,
            }),
        }
    }
    inputs
}

/// Whether a window belongs to the named target: the program's file name
/// without `.exe` (`WindowsTerminal`, `wezterm-gui`) or its title contains
/// the name, ignoring case.
pub fn window_matches(target: &str, program_path: &str, title: &str) -> bool {
    let target = target.trim().to_lowercase();
    if target.is_empty() {
        return false;
    }
    let program = program_path
        .rsplit(['\\', '/'])
        .next()
        .unwrap_or_default()
        .to_lowercase();
    let program = program.strip_suffix(".exe").unwrap_or(&program);
    program == target || program.contains(&target) || title.to_lowercase().contains(&target)
}

#[cfg(not(windows))]
mod imp {
    use powerup_core::platform::{
        InjectionTarget, Injector, KeyStep, PlatformError, PlatformResult,
    };

    /// Off Windows: types nothing.
    #[derive(Debug, Default)]
    pub struct WindowsInjector;

    /// Off Windows there is no foreground window to ask about.
    pub fn foreground_is_own() -> bool {
        false
    }

    impl Injector for WindowsInjector {
        fn perform(&mut self, _steps: &[KeyStep], _target: &InjectionTarget) -> PlatformResult<()> {
            Err(PlatformError::Unsupported(String::from(
                "typing works only on Windows",
            )))
        }
        fn shift_held(&self) -> bool {
            false
        }
    }
}

#[cfg(windows)]
mod imp {
    use std::mem::size_of;
    use std::time::Duration;

    use powerup_core::platform::{
        InjectionTarget, Injector, KeyStep, PlatformError, PlatformResult,
    };
    use windows_sys::core::BOOL;
    use windows_sys::Win32::Foundation::{CloseHandle, HWND, LPARAM};
    use windows_sys::Win32::System::Threading::{
        AttachThreadInput, GetCurrentProcessId, GetCurrentThreadId, OpenProcess,
        QueryFullProcessImageNameW, PROCESS_QUERY_LIMITED_INFORMATION,
    };
    use windows_sys::Win32::UI::Input::KeyboardAndMouse::{
        GetAsyncKeyState, SendInput, INPUT, INPUT_0, INPUT_KEYBOARD, KEYBDINPUT,
        KEYEVENTF_EXTENDEDKEY, KEYEVENTF_KEYUP, KEYEVENTF_UNICODE,
    };
    use windows_sys::Win32::UI::WindowsAndMessaging::{
        EnumWindows, GetForegroundWindow, GetWindowTextW, GetWindowThreadProcessId,
        IsWindowVisible, SetForegroundWindow,
    };

    use super::{inputs_for, is_extended, window_matches, WinInput, MODIFIERS};
    use crate::devices::wide_to_string;

    /// Whether a key is down now, by `GetAsyncKeyState`.
    pub(crate) fn key_down(vk_code: u16) -> bool {
        // SAFETY: a plain query; the high bit is "down now".
        (unsafe { GetAsyncKeyState(i32::from(vk_code)) } as u16 & 0x8000) != 0
    }

    fn record(input: WinInput) -> Option<INPUT> {
        let (vk_code, scan, flags) = match input {
            WinInput::Key { vk, down } => {
                let mut flags = if down { 0 } else { KEYEVENTF_KEYUP };
                if is_extended(vk) {
                    flags |= KEYEVENTF_EXTENDEDKEY;
                }
                (vk, 0, flags)
            }
            WinInput::Unicode { unit, down } => (
                0,
                unit,
                KEYEVENTF_UNICODE | if down { 0 } else { KEYEVENTF_KEYUP },
            ),
            WinInput::Pause(_) => return None,
        };
        Some(INPUT {
            r#type: INPUT_KEYBOARD,
            Anonymous: INPUT_0 {
                ki: KEYBDINPUT {
                    wVk: vk_code,
                    wScan: scan,
                    dwFlags: flags,
                    time: 0,
                    dwExtraInfo: 0,
                },
            },
        })
    }

    fn send(batch: &[INPUT]) -> PlatformResult<()> {
        if batch.is_empty() {
            return Ok(());
        }
        // SAFETY: a slice of fully initialized keyboard INPUTs.
        let sent = unsafe {
            SendInput(
                batch.len() as u32,
                batch.as_ptr(),
                size_of::<INPUT>() as i32,
            )
        };
        if sent as usize == batch.len() {
            Ok(())
        } else {
            // Blocked by UIPI: the window in front runs elevated.
            Err(PlatformError::Failed(String::from(
                "Windows didn't let PowerUp type there. If that window runs as administrator, run PowerUp the same way.",
            )))
        }
    }

    /// Sends [`MASK_TAP`](super::MASK_TAP).
    pub(crate) fn tap_mask() -> PlatformResult<()> {
        send(
            &super::MASK_TAP
                .into_iter()
                .filter_map(record)
                .collect::<Vec<_>>(),
        )
    }

    /// The process a window belongs to.
    fn window_process(window: HWND) -> u32 {
        let mut process_id = 0u32;
        // SAFETY: a plain query; a stale handle leaves the id at 0.
        unsafe { GetWindowThreadProcessId(window, &mut process_id) };
        process_id
    }

    /// Whether a window is one of PowerUp's own: typing into it would put
    /// the text in PowerUp's prompt box, and an Enter would send it back.
    fn is_own(window: HWND) -> bool {
        // SAFETY: a plain query.
        window_process(window) == unsafe { GetCurrentProcessId() }
    }

    /// Whether the window in front belongs to this process: any of
    /// PowerUp's windows, its web view's child windows and its native
    /// dialogs (a folder picker) alike. The OS answers, so it doesn't hang
    /// on a window's focus flag, which WebView2's child window takes from
    /// the top-level window (DESIGN v2.56 B). No window in front is false.
    pub fn foreground_is_own() -> bool {
        // SAFETY: a plain query; it may return a null handle.
        let window = unsafe { GetForegroundWindow() };
        !window.is_null() && is_own(window)
    }

    fn program_path(window: HWND) -> String {
        let process_id = window_process(window);
        // SAFETY: a window handle from EnumWindows; the process handle is
        // closed below.
        unsafe {
            let process = OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, 0, process_id);
            if process.is_null() {
                return String::new();
            }
            let mut buffer = [0u16; 1024];
            let mut length = buffer.len() as u32;
            let ok = QueryFullProcessImageNameW(process, 0, buffer.as_mut_ptr(), &mut length);
            CloseHandle(process);
            if ok == 0 {
                return String::new();
            }
            String::from_utf16_lossy(&buffer[..length as usize])
        }
    }

    struct Search {
        target: String,
        found: Option<HWND>,
    }

    unsafe extern "system" fn visit(window: HWND, context: LPARAM) -> BOOL {
        // SAFETY: `context` is the `Search` passed to EnumWindows below,
        // alive for the whole enumeration.
        let search = unsafe { &mut *(context as *mut Search) };
        if unsafe { IsWindowVisible(window) } == 0 || is_own(window) {
            return 1;
        }
        let mut title = [0u16; 512];
        let length = unsafe { GetWindowTextW(window, title.as_mut_ptr(), title.len() as i32) };
        let title = wide_to_string(&title[..length.max(0) as usize]);
        if window_matches(&search.target, &program_path(window), &title) {
            search.found = Some(window);
            return 0; // stop
        }
        1
    }

    /// Brings the target's first visible window forward.
    fn bring_forward(target: &str) -> PlatformResult<()> {
        let mut search = Search {
            target: target.to_owned(),
            found: None,
        };
        // SAFETY: the callback only reads windows and writes `search`.
        unsafe { EnumWindows(Some(visit), &mut search as *mut Search as LPARAM) };
        let Some(window) = search.found else {
            return Err(PlatformError::Failed(format!(
                "Couldn't find a {target} window. Is it open?"
            )));
        };
        // SAFETY: plain window calls. Windows lets a process take the
        // foreground only in some cases; a key event sent first is one, and
        // joining the foreground thread's input is the fallback.
        unsafe {
            tap_mask()?;
            if SetForegroundWindow(window) == 0 {
                let foreground_thread =
                    GetWindowThreadProcessId(GetForegroundWindow(), std::ptr::null_mut());
                let own = GetCurrentThreadId();
                AttachThreadInput(own, foreground_thread, 1);
                SetForegroundWindow(window);
                AttachThreadInput(own, foreground_thread, 0);
            }
            if GetForegroundWindow() != window {
                return Err(PlatformError::Failed(format!(
                    "Couldn't bring {target} to the front."
                )));
            }
        }
        std::thread::sleep(Duration::from_millis(50));
        Ok(())
    }

    /// Types into the window in front, or a named one brought forward.
    #[derive(Debug, Default)]
    pub struct WindowsInjector;

    impl Injector for WindowsInjector {
        fn perform(&mut self, steps: &[KeyStep], target: &InjectionTarget) -> PlatformResult<()> {
            if steps.is_empty() {
                return Ok(());
            }
            // The injector stays process-agnostic for `Foreground` (the
            // app's RemoteWorker refuses while a PowerUp window has focus,
            // DESIGN v2.56 B; tests/typing_window.rs types into a window of
            // its own process). A named target never picks one of this
            // process's windows: `visit` leaves them out.
            if let InjectionTarget::App(name) = target {
                bring_forward(name)?;
            }
            let held: Vec<u16> = MODIFIERS
                .iter()
                .copied()
                .filter(|&code| key_down(code))
                .collect();
            let mut batch = Vec::new();
            for input in inputs_for(steps, &held) {
                match input {
                    WinInput::Pause(milliseconds) => {
                        send(&batch)?;
                        batch.clear();
                        std::thread::sleep(Duration::from_millis(u64::from(milliseconds)));
                    }
                    other => batch.extend(record(other)),
                }
            }
            send(&batch)
        }

        fn shift_held(&self) -> bool {
            key_down(super::vk::SHIFT)
        }
    }
}

pub use imp::{foreground_is_own, WindowsInjector};
#[cfg(windows)]
pub(crate) use imp::{key_down, tap_mask};

#[cfg(test)]
mod tests {
    use super::*;
    use powerup_core::platform::drive::{key_plan, typing_plan};

    fn units(inputs: &[WinInput]) -> Vec<u16> {
        inputs
            .iter()
            .filter_map(|input| match input {
                WinInput::Unicode { unit, down: true } => Some(*unit),
                _ => None,
            })
            .collect()
    }

    #[cfg(not(windows))]
    #[test]
    fn off_windows_the_window_in_front_is_never_powerups() {
        assert!(!foreground_is_own());
    }

    #[test]
    fn text_is_one_unicode_event_per_unit_with_pairs_in_order() {
        let text = "a😀中";
        let inputs = inputs_for(&typing_plan(text, false), &[]);
        assert_eq!(units(&inputs), text.encode_utf16().collect::<Vec<_>>());
        assert_eq!(
            inputs.len(),
            2 * 4,
            "down and up for a, two surrogates and 中"
        );
    }

    #[test]
    fn a_held_ctrl_is_lifted_and_put_back() {
        let inputs = inputs_for(&typing_plan("c", false), &[vk::LCONTROL]);
        assert_eq!(
            inputs,
            [
                WinInput::Key {
                    vk: vk::LCONTROL,
                    down: false
                },
                WinInput::Unicode {
                    unit: u16::from(b'c'),
                    down: true
                },
                WinInput::Unicode {
                    unit: u16::from(b'c'),
                    down: false
                },
                WinInput::Key {
                    vk: vk::LCONTROL,
                    down: true
                },
            ]
        );
    }

    #[test]
    fn lifting_alt_or_win_presses_the_mask_key_first() {
        let inputs = inputs_for(&typing_plan("x", false), &[vk::LWIN, vk::RMENU]);
        assert_eq!(
            &inputs[..4],
            [
                WinInput::Key {
                    vk: vk::MASK,
                    down: true
                },
                WinInput::Key {
                    vk: vk::MASK,
                    down: false
                },
                WinInput::Key {
                    vk: vk::RMENU,
                    down: false
                },
                WinInput::Key {
                    vk: vk::LWIN,
                    down: false
                },
            ]
        );
        assert_eq!(
            &inputs[6..],
            [
                WinInput::Key {
                    vk: vk::LWIN,
                    down: true
                },
                WinInput::Key {
                    vk: vk::RMENU,
                    down: true
                },
            ],
            "restored in reverse"
        );
    }

    #[test]
    fn enter_waits_after_text() {
        let inputs = inputs_for(&typing_plan("ok", true), &[]);
        assert_eq!(
            &inputs[4..],
            [
                WinInput::Pause(50),
                WinInput::Key {
                    vk: vk::RETURN,
                    down: true
                },
                WinInput::Key {
                    vk: vk::RETURN,
                    down: false
                },
            ]
        );
    }

    #[test]
    fn long_text_pauses_between_chunks_but_never_inside_a_pair() {
        // 19 letters, then an emoji whose pair straddles the 20th unit.
        let text = format!("{}😀b", "a".repeat(19));
        let inputs = inputs_for(&typing_plan(&text, false), &[]);
        let pause = inputs
            .iter()
            .position(|input| *input == WinInput::Pause(2))
            .unwrap_or_default();
        let before = units(&inputs[..pause]);
        assert_eq!(before.len(), 21, "the pair stays in one chunk");
        assert_eq!(units(&inputs), text.encode_utf16().collect::<Vec<_>>());
    }

    #[test]
    fn shift_tab_with_shift_held_keeps_it_down() {
        let held = [vk::LSHIFT, vk::LCONTROL];
        let inputs = inputs_for(&key_plan(InjectedKey::Tab, true, true), &held);
        assert_eq!(
            inputs,
            [
                WinInput::Key {
                    vk: vk::LCONTROL,
                    down: false
                },
                WinInput::Key {
                    vk: vk::TAB,
                    down: true
                },
                WinInput::Key {
                    vk: vk::TAB,
                    down: false
                },
                WinInput::Key {
                    vk: vk::LCONTROL,
                    down: true
                },
            ],
            "Shift is never lifted, Ctrl is"
        );
    }

    #[test]
    fn shift_tab_without_shift_presses_it_around_tab() {
        let inputs = inputs_for(&key_plan(InjectedKey::Tab, true, false), &[]);
        assert_eq!(
            inputs,
            [
                WinInput::Key {
                    vk: vk::SHIFT,
                    down: true
                },
                WinInput::Key {
                    vk: vk::TAB,
                    down: true
                },
                WinInput::Key {
                    vk: vk::TAB,
                    down: false
                },
                WinInput::Key {
                    vk: vk::SHIFT,
                    down: false
                },
            ]
        );
    }

    #[test]
    fn only_right_hand_and_win_keys_are_extended() {
        assert!(is_extended(vk::RCONTROL) && is_extended(vk::RMENU) && is_extended(vk::LWIN));
        assert!(!is_extended(vk::LCONTROL) && !is_extended(vk::LSHIFT) && !is_extended(vk::RETURN));
    }

    #[test]
    fn windows_match_by_program_or_title() {
        let terminal =
            r"C:\Program Files\WindowsApps\Microsoft.WindowsTerminal\WindowsTerminal.exe";
        assert!(window_matches("WindowsTerminal", terminal, "PowerShell"));
        assert!(window_matches("windowsterminal", terminal, ""));
        assert!(window_matches("wezterm", r"C:\wezterm\wezterm-gui.exe", ""));
        assert!(window_matches(
            "claude",
            r"C:\x\pwsh.exe",
            "claude — PowerShell"
        ));
        assert!(!window_matches("", terminal, "anything"));
        assert!(!window_matches("alacritty", terminal, "PowerShell"));
    }
}
