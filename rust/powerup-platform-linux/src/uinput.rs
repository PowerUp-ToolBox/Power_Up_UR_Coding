//! The uinput virtual keyboard (#180, DESIGN v2.46, ADR 0009): typing on
//! a Wayland desktop with no Remote Desktop portal, only after the person
//! turns it on. It is never the default.
//!
//! uinput sends key codes, not characters, and the desktop applies the
//! person's layout to them, so PowerUp can type only what it can spell on
//! a US layout: printable ASCII, Enter, Escape and Tab. Any other character
//! stops the typing before anything is sent, with a message, rather than
//! typing the wrong thing.

use powerup_core::platform::{InjectedKey, KeyStep};

/// What the consent switch says (spec #104: what the device can do and that
/// it is global, in the pattern of the macOS Accessibility prompt).
pub const CONSENT_TEXT: &str = "Turning this on lets PowerUp type into any window through a virtual keyboard (uinput), on any app, without your desktop asking each time. Any program you run can use the same device once its udev rule is installed, so turn it on only if you trust what runs on this computer. It can type only English (US) letters, digits and punctuation. cmux needs none of this.";

pub const KEY_ESC: u16 = 1;
pub const KEY_TAB: u16 = 15;
pub const KEY_ENTER: u16 = 28;
pub const KEY_LEFTSHIFT: u16 = 42;

/// The US-layout key for a printable ASCII character, and whether Shift is
/// needed.
pub fn us_key(character: char) -> Option<(u16, bool)> {
    const ROW_DIGITS: &str = "1234567890";
    const DIGITS_SHIFTED: &str = "!@#$%^&*()";
    const LETTERS: [(char, u16); 26] = [
        ('a', 30),
        ('b', 48),
        ('c', 46),
        ('d', 32),
        ('e', 18),
        ('f', 33),
        ('g', 34),
        ('h', 35),
        ('i', 23),
        ('j', 36),
        ('k', 37),
        ('l', 38),
        ('m', 50),
        ('n', 49),
        ('o', 24),
        ('p', 25),
        ('q', 16),
        ('r', 19),
        ('s', 31),
        ('t', 20),
        ('u', 22),
        ('v', 47),
        ('w', 17),
        ('x', 45),
        ('y', 21),
        ('z', 44),
    ];
    const PUNCTUATION: [(char, char, u16); 11] = [
        ('-', '_', 12),
        ('=', '+', 13),
        ('[', '{', 26),
        (']', '}', 27),
        (';', ':', 39),
        ('\'', '"', 40),
        ('`', '~', 41),
        ('\\', '|', 43),
        (',', '<', 51),
        ('.', '>', 52),
        ('/', '?', 53),
    ];
    if character == ' ' {
        return Some((57, false));
    }
    if let Some(at) = ROW_DIGITS.find(character) {
        return Some((2 + at as u16, false));
    }
    if let Some(at) = DIGITS_SHIFTED.find(character) {
        return Some((2 + at as u16, true));
    }
    let lower = character.to_ascii_lowercase();
    if let Some((_, code)) = LETTERS.iter().find(|(letter, _)| *letter == lower) {
        return Some((*code, character.is_ascii_uppercase()));
    }
    PUNCTUATION.iter().find_map(|(plain, shifted, code)| {
        (character == *plain)
            .then_some((*code, false))
            .or((character == *shifted).then_some((*code, true)))
    })
}

pub fn injected_key(key: InjectedKey) -> u16 {
    match key {
        InjectedKey::Enter => KEY_ENTER,
        InjectedKey::Escape => KEY_ESC,
        InjectedKey::Tab => KEY_TAB,
    }
}

/// One uinput key event, or a pause.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum UInput {
    Key { code: u16, down: bool },
    Pause(u64),
}

/// The uinput events for a plan, or the first character it can't type.
pub fn uinput_events(steps: &[KeyStep]) -> Result<Vec<UInput>, char> {
    let mut events = Vec::new();
    let mut shift_down = false;
    let mut after_text = false;
    let tap = |events: &mut Vec<UInput>, code| {
        events.push(UInput::Key { code, down: true });
        events.push(UInput::Key { code, down: false });
    };
    for step in steps {
        match *step {
            // The modifiers a person holds can't be read through uinput;
            // the device's own are released at every step's end.
            KeyStep::ClearModifiers { .. } | KeyStep::RestoreModifiers => {}
            KeyStep::Unit(unit) => {
                let character = char::from_u32(u32::from(unit)).unwrap_or('\u{FFFD}');
                let (code, shifted) = us_key(character).ok_or(character)?;
                if shifted && !shift_down {
                    events.push(UInput::Key {
                        code: KEY_LEFTSHIFT,
                        down: true,
                    });
                    tap(&mut events, code);
                    events.push(UInput::Key {
                        code: KEY_LEFTSHIFT,
                        down: false,
                    });
                } else if !shifted && shift_down {
                    return Err(character);
                } else {
                    tap(&mut events, code);
                }
                after_text = true;
            }
            KeyStep::Key(key) => {
                if after_text {
                    events.push(UInput::Pause(50));
                    after_text = false;
                }
                tap(&mut events, injected_key(key));
            }
            KeyStep::ShiftDown => {
                events.push(UInput::Key {
                    code: KEY_LEFTSHIFT,
                    down: true,
                });
                shift_down = true;
            }
            KeyStep::ShiftUp => {
                events.push(UInput::Key {
                    code: KEY_LEFTSHIFT,
                    down: false,
                });
                shift_down = false;
            }
        }
    }
    Ok(events)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_us_layout_spells_ascii() {
        assert_eq!(us_key('a'), Some((30, false)));
        assert_eq!(us_key('A'), Some((30, true)));
        assert_eq!(us_key('0'), Some((11, false)));
        assert_eq!(us_key(')'), Some((11, true)));
        assert_eq!(us_key('~'), Some((41, true)));
        assert_eq!(us_key('é'), None);
        let printable = (0x20u8..0x7f).map(char::from);
        assert!(
            printable.clone().all(|c| us_key(c).is_some()),
            "every printable ASCII character"
        );
        let mut seen = std::collections::HashSet::new();
        assert!(
            printable.map(us_key).all(|key| seen.insert(key)),
            "no two share a key and level"
        );
    }

    #[test]
    fn a_plan_types_ascii_and_stops_before_anything_else() {
        use powerup_core::platform::drive::typing_plan;
        let events = uinput_events(&typing_plan("Hi", true)).unwrap_or_default();
        assert_eq!(
            events,
            [
                UInput::Key {
                    code: KEY_LEFTSHIFT,
                    down: true
                },
                UInput::Key {
                    code: 35,
                    down: true
                },
                UInput::Key {
                    code: 35,
                    down: false
                },
                UInput::Key {
                    code: KEY_LEFTSHIFT,
                    down: false
                },
                UInput::Key {
                    code: 23,
                    down: true
                },
                UInput::Key {
                    code: 23,
                    down: false
                },
                UInput::Pause(50),
                UInput::Key {
                    code: KEY_ENTER,
                    down: true
                },
                UInput::Key {
                    code: KEY_ENTER,
                    down: false
                },
            ]
        );
        assert_eq!(uinput_events(&typing_plan("café", true)), Err('é'));
    }

    #[test]
    fn the_consent_says_what_it_grants() {
        for needle in ["any window", "any program", "udev rule", "cmux"] {
            assert!(CONSENT_TEXT.to_lowercase().contains(needle), "{needle}");
        }
    }
}

#[cfg(not(target_os = "linux"))]
mod imp {
    use powerup_core::platform::{
        InjectionTarget, Injector, KeyStep, PlatformError, PlatformResult,
    };

    /// Elsewhere: types nothing.
    #[derive(Debug, Default)]
    pub struct UinputInjector;

    impl UinputInjector {
        pub fn new() -> Self {
            UinputInjector
        }
    }

    impl Injector for UinputInjector {
        fn perform(&mut self, _steps: &[KeyStep], _target: &InjectionTarget) -> PlatformResult<()> {
            Err(PlatformError::Unsupported(String::from(
                "uinput is Linux's",
            )))
        }
        fn shift_held(&self) -> bool {
            false
        }
    }
}

#[cfg(target_os = "linux")]
mod imp {
    use std::fs::{File, OpenOptions};
    use std::io::Write as _;
    use std::os::fd::AsRawFd;
    use std::time::Duration;

    use powerup_core::platform::{
        InjectionTarget, Injector, KeyStep, PlatformError, PlatformResult,
    };

    use super::{uinput_events, UInput, KEY_LEFTSHIFT};
    use crate::evdev::{event_bytes, InputEvent, EV_KEY, EV_SYN};

    const TIME_SIZE: usize = std::mem::size_of::<libc::timeval>();
    /// The highest key code the device announces (the US layout's and
    /// Enter, Escape and Tab are all below it).
    const LAST_KEY: u16 = 127;

    const fn ioc(dir: u64, nr: u8, size: usize) -> u64 {
        (dir << 30) | ((size as u64) << 16) | ((b'U' as u64) << 8) | nr as u64
    }
    const UI_DEV_CREATE: u64 = ioc(0, 1, 0);
    const UI_DEV_DESTROY: u64 = ioc(0, 2, 0);
    const UI_DEV_SETUP: u64 = ioc(1, 3, std::mem::size_of::<UinputSetup>());
    const UI_SET_EVBIT: u64 = ioc(1, 100, std::mem::size_of::<libc::c_int>());
    const UI_SET_KEYBIT: u64 = ioc(1, 101, std::mem::size_of::<libc::c_int>());

    /// `struct uinput_setup`.
    #[repr(C)]
    struct UinputSetup {
        bustype: u16,
        vendor: u16,
        product: u16,
        version: u16,
        name: [u8; 80],
        ff_effects_max: u32,
    }

    fn failed(error: impl std::fmt::Display) -> PlatformError {
        PlatformError::Failed(format!(
            "PowerUp's virtual keyboard couldn't start ({error}). Install packaging/linux/71-powerup-uinput.rules (see the Linux guide), then log out and back in."
        ))
    }

    fn ioctl(file: &File, request: u64, argument: libc::c_ulong) -> std::io::Result<()> {
        // SAFETY: an open uinput node; each request takes an int or nothing.
        let result = unsafe { libc::ioctl(file.as_raw_fd(), request as _, argument) };
        if result < 0 {
            Err(std::io::Error::last_os_error())
        } else {
            Ok(())
        }
    }

    /// Typing through a uinput virtual keyboard, only after the person
    /// turned it on (the app checks the consent before making one).
    #[derive(Default)]
    pub struct UinputInjector {
        device: Option<File>,
    }

    impl UinputInjector {
        pub fn new() -> Self {
            UinputInjector::default()
        }

        fn device(&mut self) -> PlatformResult<&mut File> {
            if self.device.is_none() {
                let file = OpenOptions::new()
                    .write(true)
                    .open("/dev/uinput")
                    .map_err(failed)?;
                ioctl(&file, UI_SET_EVBIT, libc::c_ulong::from(EV_KEY)).map_err(failed)?;
                for code in 1..=LAST_KEY {
                    ioctl(&file, UI_SET_KEYBIT, libc::c_ulong::from(code)).map_err(failed)?;
                }
                let mut setup = UinputSetup {
                    bustype: 0x06, // BUS_VIRTUAL
                    vendor: 0,
                    product: 0,
                    version: 1,
                    name: [0; 80],
                    ff_effects_max: 0,
                };
                let name = b"PowerUp virtual keyboard";
                setup.name[..name.len()].copy_from_slice(name);
                // SAFETY: an open uinput node and a whole uinput_setup.
                let result = unsafe { libc::ioctl(file.as_raw_fd(), UI_DEV_SETUP as _, &setup) };
                if result < 0 {
                    return Err(failed(std::io::Error::last_os_error()));
                }
                ioctl(&file, UI_DEV_CREATE, 0).map_err(failed)?;
                // The desktop needs a moment to pick the new keyboard up.
                std::thread::sleep(Duration::from_millis(300));
                self.device = Some(file);
            }
            self.device
                .as_mut()
                .ok_or_else(|| PlatformError::Failed(String::from("no virtual keyboard")))
        }
    }

    impl Drop for UinputInjector {
        fn drop(&mut self) {
            if let Some(file) = &self.device {
                let _ = ioctl(file, UI_DEV_DESTROY, 0);
            }
        }
    }

    fn write(file: &mut File, code: u16, down: bool) -> std::io::Result<()> {
        let mut bytes = event_bytes(
            InputEvent {
                kind: EV_KEY,
                code,
                value: i32::from(down),
            },
            TIME_SIZE,
        );
        bytes.extend(event_bytes(
            InputEvent {
                kind: EV_SYN,
                code: 0,
                value: 0,
            },
            TIME_SIZE,
        ));
        file.write_all(&bytes)
    }

    impl Injector for UinputInjector {
        fn perform(&mut self, steps: &[KeyStep], target: &InjectionTarget) -> PlatformResult<()> {
            if steps.is_empty() {
                return Ok(());
            }
            if let InjectionTarget::App(name) = target {
                return Err(PlatformError::Unsupported(format!(
                    "On Wayland PowerUp can't bring “{name}” forward; click into it first, or use cmux."
                )));
            }
            let events = uinput_events(steps).map_err(|character| {
                PlatformError::Failed(format!(
                    "The virtual keyboard can type only English (US) letters, digits and punctuation, not “{character}”. Nothing was typed; cmux can send any text."
                ))
            })?;
            let device = self.device()?;
            let mut shift_down = false;
            for event in events {
                match event {
                    UInput::Key { code, down } => {
                        if code == KEY_LEFTSHIFT {
                            shift_down = down;
                        }
                        write(device, code, down).map_err(failed)?;
                        std::thread::sleep(Duration::from_millis(2));
                    }
                    UInput::Pause(milliseconds) => {
                        std::thread::sleep(Duration::from_millis(milliseconds))
                    }
                }
            }
            if shift_down {
                write(device, KEY_LEFTSHIFT, false).map_err(failed)?;
            }
            Ok(())
        }

        fn shift_held(&self) -> bool {
            false
        }
    }
}

pub use imp::UinputInjector;
