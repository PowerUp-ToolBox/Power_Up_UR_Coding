//! The X11 injector (#179, DESIGN v2.45): remote mode's keystrokes through
//! XTEST. The core makes the plan; [`crate::xkeys`] turns it into key
//! events; this part reads the keyboard map and the held modifiers, brings
//! a named window forward and sends. On Wayland the probe chooses the
//! portal or cmux instead (#180), so this needs an X display.

#[cfg(not(target_os = "linux"))]
use powerup_core::platform::{InjectionTarget, Injector, KeyStep, PlatformError, PlatformResult};

/// Elsewhere: types nothing.
#[cfg(not(target_os = "linux"))]
#[derive(Debug, Default)]
pub struct X11Injector;

#[cfg(not(target_os = "linux"))]
impl X11Injector {
    pub fn new() -> Self {
        X11Injector
    }
}

#[cfg(not(target_os = "linux"))]
impl Injector for X11Injector {
    fn perform(&mut self, _steps: &[KeyStep], _target: &InjectionTarget) -> PlatformResult<()> {
        Err(PlatformError::Unsupported(String::from(
            "XTEST typing works only on Linux",
        )))
    }
    fn shift_held(&self) -> bool {
        false
    }
}

#[cfg(target_os = "linux")]
pub use imp::X11Injector;

#[cfg(target_os = "linux")]
mod imp {
    use std::time::{Duration, Instant};

    use powerup_core::platform::{
        InjectionTarget, Injector, KeyStep, PlatformError, PlatformResult,
    };
    use x11rb::connection::Connection;
    use x11rb::protocol::xkb::{self, ConnectionExt as _};
    use x11rb::protocol::xproto::{
        Atom, AtomEnum, ClientMessageEvent, ConnectionExt as _, EventMask, InputFocus, MapState,
        Window, KEY_PRESS_EVENT, KEY_RELEASE_EVENT,
    };
    use x11rb::protocol::xtest::ConnectionExt as _;
    use x11rb::rust_connection::RustConnection;
    use x11rb::wrapper::ConnectionExt as _;

    use crate::xkeys::{window_matches, x_inputs, Held, Keymap, XInput, XPlanError, XK_SHIFT_L};

    fn failed(what: &str, error: impl std::fmt::Display) -> PlatformError {
        PlatformError::Failed(format!("{what}: {error}"))
    }

    /// The X11 injector. It connects on first use (the `DISPLAY` of the
    /// session) and keeps the connection.
    #[derive(Default)]
    pub struct X11Injector {
        connection: Option<(RustConnection, usize)>,
    }

    impl X11Injector {
        pub fn new() -> Self {
            X11Injector::default()
        }

        fn connect(&mut self) -> PlatformResult<&(RustConnection, usize)> {
            if self.connection.is_none() {
                let (connection, screen) = x11rb::connect(None).map_err(|error| {
                    PlatformError::Unsupported(format!(
                        "typing into other apps needs an X11 display ({error})"
                    ))
                })?;
                connection
                    .xtest_get_version(2, 2)
                    .map_err(|e| failed("XTEST", e))?
                    .reply()
                    .map_err(|_| {
                        PlatformError::Unsupported(String::from(
                            "this X server has no XTEST extension",
                        ))
                    })?;
                self.connection = Some((connection, screen));
            }
            self.connection
                .as_ref()
                .ok_or_else(|| PlatformError::Failed(String::from("no X11 connection")))
        }
    }

    fn root(connection: &RustConnection, screen: usize) -> PlatformResult<Window> {
        connection
            .setup()
            .roots
            .get(screen)
            .map(|screen| screen.root)
            .ok_or_else(|| PlatformError::Failed(String::from("no X11 screen")))
    }

    /// The modifier keycodes by row: Shift, Lock, Control, Mod1 … Mod5.
    fn modifier_rows(connection: &RustConnection) -> PlatformResult<Vec<Vec<u8>>> {
        let reply = connection
            .get_modifier_mapping()
            .map_err(|e| failed("modifier map", e))?
            .reply()
            .map_err(|e| failed("modifier map", e))?;
        let per = usize::from(reply.keycodes_per_modifier()).max(1);
        Ok(reply
            .keycodes
            .chunks(per)
            .map(|row| row.iter().copied().filter(|code| *code != 0).collect())
            .collect())
    }

    fn keys_down(connection: &RustConnection) -> PlatformResult<[u8; 32]> {
        Ok(connection
            .query_keymap()
            .map_err(|e| failed("key state", e))?
            .reply()
            .map_err(|e| failed("key state", e))?
            .keys)
    }

    fn is_down(keys: &[u8; 32], code: u8) -> bool {
        keys[usize::from(code / 8)] >> (code % 8) & 1 == 1
    }

    /// Whether the first keyboard group is the active one (no XKB: yes).
    fn first_group_active(connection: &RustConnection) -> bool {
        let Ok(Ok(_)) = connection
            .xkb_use_extension(1, 0)
            .map(|cookie| cookie.reply())
        else {
            return true;
        };
        connection
            .xkb_get_state(xkb::ID::USE_CORE_KBD.into())
            .ok()
            .and_then(|cookie| cookie.reply().ok())
            .is_none_or(|state| u8::from(state.group) == 0)
    }

    fn keymap(connection: &RustConnection, rows: &[Vec<u8>]) -> PlatformResult<Keymap> {
        let setup = connection.setup();
        let (min, max) = (setup.min_keycode, setup.max_keycode);
        let reply = connection
            .get_keyboard_mapping(min, max - min + 1)
            .map_err(|e| failed("keyboard map", e))?
            .reply()
            .map_err(|e| failed("keyboard map", e))?;
        let modifiers: Vec<u8> = rows.iter().flatten().copied().collect();
        let mut keymap = Keymap::from_mapping(
            min,
            reply.keysyms_per_keycode,
            &reply.keysyms,
            &modifiers,
            None,
            first_group_active(connection),
        );
        keymap.shift = keymap
            .keys
            .get(&XK_SHIFT_L)
            .map(|(code, _)| *code)
            .or_else(|| rows.first().and_then(|row| row.first().copied()));
        Ok(keymap)
    }

    fn text_property(
        connection: &RustConnection,
        window: Window,
        property: Atom,
        kind: Atom,
    ) -> Vec<u8> {
        connection
            .get_property(false, window, property, kind, 0, 1024)
            .ok()
            .and_then(|cookie| cookie.reply().ok())
            .map(|reply| reply.value)
            .unwrap_or_default()
    }

    fn atom(connection: &RustConnection, name: &str) -> Option<Atom> {
        connection
            .intern_atom(false, name.as_bytes())
            .ok()?
            .reply()
            .ok()
            .map(|reply| reply.atom)
    }

    /// Whether a window is one of PowerUp's own (its `_NET_WM_PID`): typing
    /// into it would put the text in PowerUp's prompt box, and an Enter
    /// would send it back.
    fn is_own(connection: &RustConnection, window: Window, pid: Option<Atom>) -> bool {
        let Some(pid) = pid else {
            return false;
        };
        connection
            .get_property(false, window, pid, AtomEnum::CARDINAL, 0, 1)
            .ok()
            .and_then(|cookie| cookie.reply().ok())
            .and_then(|reply| reply.value32().and_then(|mut values| values.next()))
            .is_some_and(|value| value == std::process::id())
    }

    /// Finds the named window (the window manager's client list, or the
    /// root's children when there is no window manager) and focuses it.
    fn bring_forward(connection: &RustConnection, root: Window, name: &str) -> PlatformResult<()> {
        let client_list = atom(connection, "_NET_CLIENT_LIST");
        let listed: Vec<Window> = client_list
            .and_then(|list| {
                connection
                    .get_property(false, root, list, AtomEnum::WINDOW, 0, 4096)
                    .ok()?
                    .reply()
                    .ok()
            })
            .and_then(|reply| reply.value32().map(Iterator::collect))
            .unwrap_or_default();
        let managed = !listed.is_empty();
        let windows = if managed {
            listed
        } else {
            connection
                .query_tree(root)
                .map_err(|e| failed("window list", e))?
                .reply()
                .map_err(|e| failed("window list", e))?
                .children
        };
        let utf8 = atom(connection, "UTF8_STRING").unwrap_or(AtomEnum::STRING.into());
        let net_name = atom(connection, "_NET_WM_NAME");
        let net_pid = atom(connection, "_NET_WM_PID");
        // Without a window manager, a window not yet mapped can't take the
        // focus.
        let viewable = |window: Window| {
            managed
                || connection
                    .get_window_attributes(window)
                    .ok()
                    .and_then(|cookie| cookie.reply().ok())
                    .is_some_and(|attributes| attributes.map_state == MapState::VIEWABLE)
        };
        let window = windows
            .into_iter()
            .filter(|&window| viewable(window))
            .filter(|&window| !is_own(connection, window, net_pid))
            .find(|&window| {
                let class: Vec<String> = text_property(
                    connection,
                    window,
                    AtomEnum::WM_CLASS.into(),
                    AtomEnum::STRING.into(),
                )
                .split(|byte| *byte == 0)
                .filter(|part| !part.is_empty())
                .map(|part| String::from_utf8_lossy(part).into_owned())
                .collect();
                let mut title = net_name
                    .map(|atom| text_property(connection, window, atom, utf8))
                    .unwrap_or_default();
                if title.is_empty() {
                    title = text_property(
                        connection,
                        window,
                        AtomEnum::WM_NAME.into(),
                        AtomEnum::STRING.into(),
                    );
                }
                window_matches(name, &class, &String::from_utf8_lossy(&title))
            });
        let Some(window) = window else {
            return Err(PlatformError::Failed(format!(
                "No window of “{name}” is open."
            )));
        };
        if let (true, Some(active)) = (managed, atom(connection, "_NET_ACTIVE_WINDOW")) {
            // Source 2: a pager, which window managers obey.
            let event = ClientMessageEvent::new(32, window, active, [2, 0, 0, 0, 0]);
            let mask = EventMask::SUBSTRUCTURE_REDIRECT | EventMask::SUBSTRUCTURE_NOTIFY;
            connection
                .send_event(false, root, mask, event)
                .map_err(|e| failed("activating the window", e))?;
        } else {
            connection
                .set_input_focus(InputFocus::PARENT, window, x11rb::CURRENT_TIME)
                .map_err(|e| failed("focusing the window", e))?
                .check()
                .map_err(|e| failed("focusing the window", e))?;
        }
        connection
            .sync()
            .map_err(|e| failed("focusing the window", e))?;
        // Give the window manager a moment to hand the focus over.
        let until = Instant::now() + Duration::from_millis(400);
        while Instant::now() < until {
            let focused = connection
                .get_input_focus()
                .ok()
                .and_then(|cookie| cookie.reply().ok())
                .is_some_and(|reply| reply.focus == window);
            if focused {
                break;
            }
            std::thread::sleep(Duration::from_millis(20));
        }
        Ok(())
    }

    fn send(connection: &RustConnection, root: Window, inputs: &[XInput]) -> PlatformResult<()> {
        for input in inputs {
            match *input {
                XInput::Key { code, down } => {
                    let kind = if down {
                        KEY_PRESS_EVENT
                    } else {
                        KEY_RELEASE_EVENT
                    };
                    connection
                        .xtest_fake_input(kind, code, x11rb::CURRENT_TIME, root, 0, 0, 0)
                        .map_err(|e| failed("typing", e))?;
                }
                XInput::Remap { code, keysym } => {
                    connection
                        .change_keyboard_mapping(1, code, 2, &[keysym, keysym])
                        .map_err(|e| failed("typing", e))?;
                }
                XInput::Sync => connection.sync().map_err(|e| failed("typing", e))?,
                XInput::Pause(milliseconds) => {
                    connection.flush().map_err(|e| failed("typing", e))?;
                    std::thread::sleep(Duration::from_millis(milliseconds));
                }
            }
        }
        connection.sync().map_err(|e| failed("typing", e))
    }

    impl Injector for X11Injector {
        fn perform(&mut self, steps: &[KeyStep], target: &InjectionTarget) -> PlatformResult<()> {
            if steps.is_empty() {
                return Ok(());
            }
            let (connection, screen) = self.connect()?;
            let root = root(connection, *screen)?;
            if let InjectionTarget::App(name) = target {
                bring_forward(connection, root, name)?;
            }
            let rows = modifier_rows(connection)?;
            let keymap = keymap(connection, &rows)?;
            let keys = keys_down(connection)?;
            let row = |index: usize| rows.get(index).cloned().unwrap_or_default();
            // Shift, Control and Mod1 … Mod5; never Lock.
            let clearable: Vec<u8> = [0, 2, 3, 4, 5, 6, 7].into_iter().flat_map(row).collect();
            let held = Held {
                down: clearable
                    .into_iter()
                    .filter(|code| is_down(&keys, *code))
                    .collect(),
                shift: row(0),
                alt_super: [row(3), row(6)].concat(),
            };
            let inputs =
                x_inputs(steps, &held, &keymap).map_err(|XPlanError::NoSpareKeycode| {
                    PlatformError::Failed(String::from(
                        "Your keyboard map has no free key for characters outside its layout.",
                    ))
                })?;
            send(connection, root, &inputs)
        }

        fn shift_held(&self) -> bool {
            let Some((connection, _)) = &self.connection else {
                return false;
            };
            let (Ok(rows), Ok(keys)) = (modifier_rows(connection), keys_down(connection)) else {
                return false;
            };
            rows.first()
                .is_some_and(|shift| shift.iter().any(|code| is_down(&keys, *code)))
        }
    }
}
