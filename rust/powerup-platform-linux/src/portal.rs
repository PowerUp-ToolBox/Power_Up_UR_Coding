//! The desktop portals (#180, DESIGN v2.46, ADR 0009): which ones the
//! session offers, typing through the Remote Desktop portal, and the
//! F13–F24 keys through the Global Shortcuts portal. D-Bus through `zbus`'s
//! blocking API.
//!
//! A portal request answers on a `Request` object whose path PowerUp names
//! itself (`handle_token`), so it listens there before asking. Remote
//! Desktop asks the person once; its `restore_token` is kept
//! ([`crate::prefs`]) so later runs don't ask again where the desktop
//! allows it.

use powerup_core::platform::{InjectedKey, KeyStep};

use crate::xkeys::{keysym_for, XK_ESCAPE, XK_RETURN, XK_SHIFT_L, XK_TAB};

/// What hears each F13–F24 press and release: the control id and whether
/// it went down.
pub type KeyCallback = Box<dyn FnMut(&str, bool) + Send>;

pub const PORTAL_BUS: &str = "org.freedesktop.portal.Desktop";
pub const PORTAL_PATH: &str = "/org/freedesktop/portal/desktop";
pub const REMOTE_DESKTOP: &str = "org.freedesktop.portal.RemoteDesktop";
pub const GLOBAL_SHORTCUTS: &str = "org.freedesktop.portal.GlobalShortcuts";

/// The path a portal request answers on: the caller's unique name without
/// its `:` and with `.` as `_`, then the token.
pub fn request_path(unique_name: &str, token: &str) -> String {
    let sender = unique_name.trim_start_matches(':').replace('.', "_");
    format!("/org/freedesktop/portal/desktop/request/{sender}/{token}")
}

/// One Remote Desktop keysym press or release, or a pause.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PortalKey {
    Keysym { keysym: u32, down: bool },
    Pause(u64),
}

/// The keysyms for a plan. The desktop types each keysym through its own
/// layout; the person's held modifiers can't be read through the portal.
pub fn portal_keys(steps: &[KeyStep]) -> Vec<PortalKey> {
    let mut keys = Vec::new();
    let mut high: Option<u16> = None;
    let mut after_text = false;
    let tap = |keys: &mut Vec<PortalKey>, keysym| {
        keys.push(PortalKey::Keysym { keysym, down: true });
        keys.push(PortalKey::Keysym {
            keysym,
            down: false,
        });
    };
    for step in steps {
        match *step {
            KeyStep::ClearModifiers { .. } | KeyStep::RestoreModifiers => {}
            KeyStep::Unit(unit) => {
                let character = match (high.take(), unit) {
                    (None, 0xD800..=0xDBFF) => {
                        high = Some(unit);
                        continue;
                    }
                    (Some(first), 0xDC00..=0xDFFF) => char::decode_utf16([first, unit]).next(),
                    (_, unit) => char::decode_utf16([unit]).next(),
                };
                if let Some(Ok(character)) = character {
                    tap(&mut keys, keysym_for(character));
                    after_text = true;
                }
            }
            KeyStep::Key(key) => {
                if after_text {
                    keys.push(PortalKey::Pause(50));
                    after_text = false;
                }
                let keysym = match key {
                    InjectedKey::Enter => XK_RETURN,
                    InjectedKey::Escape => XK_ESCAPE,
                    InjectedKey::Tab => XK_TAB,
                };
                tap(&mut keys, keysym);
            }
            KeyStep::ShiftDown => keys.push(PortalKey::Keysym {
                keysym: XK_SHIFT_L,
                down: true,
            }),
            KeyStep::ShiftUp => keys.push(PortalKey::Keysym {
                keysym: XK_SHIFT_L,
                down: false,
            }),
        }
    }
    keys
}

/// The keyboard profile's keys as portal shortcuts: id, description and
/// the preferred trigger the desktop offers to bind.
pub fn shortcut_list() -> Vec<(String, String, String)> {
    powerup_core::profile::KEYBOARD_CONTROL_IDS
        .iter()
        .map(|id| {
            let key = id.to_uppercase();
            (id.to_string(), format!("PowerUp: {key}"), key)
        })
        .collect()
}

#[cfg(not(target_os = "linux"))]
mod imp {
    use powerup_core::platform::{
        InjectionTarget, Injector, KeyStep, PlatformError, PlatformResult,
    };

    /// Which portals the session offers: none here.
    pub fn portals_available() -> (bool, bool) {
        (false, false)
    }

    /// Elsewhere: types nothing.
    #[derive(Debug, Default)]
    pub struct PortalInjector;

    impl PortalInjector {
        pub fn new(_restore_token: Option<String>) -> Self {
            PortalInjector
        }
        pub fn restore_token(&self) -> Option<String> {
            None
        }
    }

    impl Injector for PortalInjector {
        fn perform(&mut self, _steps: &[KeyStep], _target: &InjectionTarget) -> PlatformResult<()> {
            Err(PlatformError::Unsupported(String::from(
                "the desktop portals are Linux's",
            )))
        }
        fn shift_held(&self) -> bool {
            false
        }
    }

    /// The F13–F24 keys through the Global Shortcuts portal: not here.
    pub fn listen_shortcuts(
        _on_key: super::KeyCallback,
    ) -> PlatformResult<std::thread::JoinHandle<()>> {
        Err(PlatformError::Unsupported(String::from(
            "the desktop portals are Linux's",
        )))
    }
}

#[cfg(target_os = "linux")]
mod imp {
    use std::collections::HashMap;
    use std::time::Duration;

    use powerup_core::platform::{
        InjectionTarget, Injector, KeyStep, PlatformError, PlatformResult,
    };
    use zbus::blocking::{proxy::Builder, Connection, Proxy};
    use zbus::proxy::CacheProperties;
    use zbus::zvariant::{OwnedObjectPath, OwnedValue, Value};

    use super::{
        portal_keys, request_path, shortcut_list, PortalKey, GLOBAL_SHORTCUTS, PORTAL_BUS,
        PORTAL_PATH, REMOTE_DESKTOP,
    };

    fn failed(what: &str, error: impl std::fmt::Display) -> PlatformError {
        PlatformError::Failed(format!("{what}: {error}"))
    }

    fn proxy<'a>(
        connection: &Connection,
        path: &'a str,
        interface: &'a str,
    ) -> zbus::Result<Proxy<'a>> {
        Builder::new(connection)
            .destination(PORTAL_BUS)?
            .path(path)?
            .interface(interface)?
            .cache_properties(CacheProperties::No)
            .build()
    }

    fn has_interface(connection: &Connection, interface: &str) -> bool {
        proxy(connection, PORTAL_PATH, interface)
            .and_then(|proxy| proxy.get_property::<u32>("version"))
            .is_ok()
    }

    /// Which portals the session offers: Remote Desktop and Global
    /// Shortcuts. No session bus means neither.
    pub fn portals_available() -> (bool, bool) {
        match Connection::session() {
            Ok(connection) => (
                has_interface(&connection, REMOTE_DESKTOP),
                has_interface(&connection, GLOBAL_SHORTCUTS),
            ),
            Err(_) => (false, false),
        }
    }

    type Options<'a> = HashMap<&'a str, Value<'a>>;

    fn token(name: &str) -> String {
        format!("powerup_{name}_{}", std::process::id())
    }

    /// Calls a portal method that answers through a `Request`, and waits
    /// for the answer: the results, or why it was refused.
    fn request<B>(
        connection: &Connection,
        interface: &str,
        method: &str,
        token: &str,
        body: &B,
    ) -> PlatformResult<HashMap<String, OwnedValue>>
    where
        B: serde::Serialize + zbus::zvariant::DynamicType,
    {
        let unique = connection
            .unique_name()
            .map(|name| name.to_string())
            .ok_or_else(|| PlatformError::Failed(String::from("no D-Bus name")))?;
        let path = request_path(&unique, token);
        let answer = proxy(connection, &path, "org.freedesktop.portal.Request")
            .map_err(|e| failed("the desktop portal", e))?;
        let mut responses = answer
            .receive_signal("Response")
            .map_err(|e| failed("the desktop portal", e))?;
        let caller = proxy(connection, PORTAL_PATH, interface)
            .map_err(|e| failed("the desktop portal", e))?;
        let _: OwnedObjectPath = caller
            .call(method, body)
            .map_err(|e| failed("the desktop portal", e))?;
        let message = responses.next().ok_or_else(|| {
            PlatformError::Failed(String::from("the desktop portal didn't answer"))
        })?;
        let (code, results): (u32, HashMap<String, OwnedValue>) = message
            .body()
            .deserialize()
            .map_err(|e| failed("the desktop portal", e))?;
        match code {
            0 => Ok(results),
            1 => Err(PlatformError::Failed(String::from(
                "Typing into other apps wasn't allowed: the desktop's prompt was declined.",
            ))),
            _ => Err(PlatformError::Failed(String::from(
                "The desktop portal couldn't start.",
            ))),
        }
    }

    fn session_handle(results: &HashMap<String, OwnedValue>) -> PlatformResult<OwnedObjectPath> {
        let value = results
            .get("session_handle")
            .ok_or_else(|| PlatformError::Failed(String::from("the portal gave no session")))?;
        // The handle comes as a string in some portal versions, a path in
        // others.
        if let Ok(text) = String::try_from(value.clone()) {
            return OwnedObjectPath::try_from(text).map_err(|e| failed("the portal session", e));
        }
        OwnedObjectPath::try_from(value.clone()).map_err(|e| failed("the portal session", e))
    }

    /// A Remote Desktop session with the keyboard.
    struct Session {
        connection: Connection,
        handle: OwnedObjectPath,
    }

    /// Typing through the Remote Desktop portal: the desktop asks the
    /// person once a session (or once, with a restore token), then PowerUp
    /// sends keysyms. The session starts on first use.
    pub struct PortalInjector {
        session: Option<Session>,
        restore_token: Option<String>,
    }

    impl PortalInjector {
        pub fn new(restore_token: Option<String>) -> Self {
            PortalInjector {
                session: None,
                restore_token,
            }
        }

        /// The token to keep for the next run, once a session started.
        pub fn restore_token(&self) -> Option<String> {
            self.restore_token.clone()
        }

        fn start(&mut self) -> PlatformResult<&Session> {
            if self.session.is_none() {
                let connection = Connection::session().map_err(|e| failed("the session bus", e))?;
                let create_token = token("create");
                let mut options: Options = HashMap::new();
                options.insert("handle_token", Value::from(create_token.as_str()));
                options.insert("session_handle_token", Value::from("powerup"));
                let created = request(
                    &connection,
                    REMOTE_DESKTOP,
                    "CreateSession",
                    &create_token,
                    &(options,),
                )?;
                let handle = session_handle(&created)?;
                let select_token = token("select");
                let mut options: Options = HashMap::new();
                options.insert("handle_token", Value::from(select_token.as_str()));
                options.insert("types", Value::from(1u32)); // keyboard
                options.insert("persist_mode", Value::from(2u32)); // until revoked
                if let Some(saved) = &self.restore_token {
                    options.insert("restore_token", Value::from(saved.as_str()));
                }
                request(
                    &connection,
                    REMOTE_DESKTOP,
                    "SelectDevices",
                    &select_token,
                    &(&handle, options),
                )?;
                let start_token = token("start");
                let mut options: Options = HashMap::new();
                options.insert("handle_token", Value::from(start_token.as_str()));
                let started = request(
                    &connection,
                    REMOTE_DESKTOP,
                    "Start",
                    &start_token,
                    &(&handle, "", options),
                )?;
                if let Some(saved) = started
                    .get("restore_token")
                    .and_then(|value| String::try_from(value.clone()).ok())
                {
                    self.restore_token = Some(saved);
                }
                self.session = Some(Session { connection, handle });
            }
            self.session
                .as_ref()
                .ok_or_else(|| PlatformError::Failed(String::from("no portal session")))
        }
    }

    impl Injector for PortalInjector {
        fn perform(&mut self, steps: &[KeyStep], target: &InjectionTarget) -> PlatformResult<()> {
            if steps.is_empty() {
                return Ok(());
            }
            if let InjectionTarget::App(name) = target {
                // Wayland lets no app raise another's window.
                return Err(PlatformError::Unsupported(format!(
                    "On Wayland PowerUp can't bring “{name}” forward; click into it first, or use cmux."
                )));
            }
            let session = self.start()?;
            let keyboard = proxy(&session.connection, PORTAL_PATH, REMOTE_DESKTOP)
                .map_err(|e| failed("the desktop portal", e))?;
            for key in portal_keys(steps) {
                match key {
                    PortalKey::Keysym { keysym, down } => {
                        let options: Options = HashMap::new();
                        let keysym = i32::try_from(keysym).unwrap_or_default();
                        keyboard
                            .call_method(
                                "NotifyKeyboardKeysym",
                                &(&session.handle, options, keysym, u32::from(down)),
                            )
                            .map_err(|e| failed("typing", e))?;
                    }
                    PortalKey::Pause(milliseconds) => {
                        std::thread::sleep(Duration::from_millis(milliseconds))
                    }
                }
            }
            Ok(())
        }

        fn shift_held(&self) -> bool {
            false
        }
    }

    /// The F13–F24 keys through the Global Shortcuts portal: binds them
    /// (the desktop shows its own dialog to confirm or change the keys),
    /// then a thread reports each press and release to `on_key` with the
    /// keyboard profile's control id.
    pub fn listen_shortcuts(
        mut on_key: super::KeyCallback,
    ) -> PlatformResult<std::thread::JoinHandle<()>> {
        let connection = Connection::session().map_err(|e| failed("the session bus", e))?;
        let create_token = token("shortcuts");
        let mut options: Options = HashMap::new();
        options.insert("handle_token", Value::from(create_token.as_str()));
        options.insert("session_handle_token", Value::from("powerup_keys"));
        let created = request(
            &connection,
            GLOBAL_SHORTCUTS,
            "CreateSession",
            &create_token,
            &(options,),
        )?;
        let handle = session_handle(&created)?;
        let shortcuts: Vec<(String, HashMap<&str, Value>)> = shortcut_list()
            .into_iter()
            .map(|(id, description, trigger)| {
                let mut details: HashMap<&str, Value> = HashMap::new();
                details.insert("description", Value::from(description));
                details.insert("preferred_trigger", Value::from(trigger));
                (id, details)
            })
            .collect();
        let bind_token = token("bind");
        let mut options: Options = HashMap::new();
        options.insert("handle_token", Value::from(bind_token.as_str()));
        request(
            &connection,
            GLOBAL_SHORTCUTS,
            "BindShortcuts",
            &bind_token,
            &(&handle, shortcuts, "", options),
        )?;
        let shortcuts = proxy(&connection, PORTAL_PATH, GLOBAL_SHORTCUTS)
            .map_err(|e| failed("the desktop portal", e))?;
        let activated = shortcuts
            .receive_signal("Activated")
            .map_err(|e| failed("the desktop portal", e))?;
        let deactivated = shortcuts
            .receive_signal("Deactivated")
            .map_err(|e| failed("the desktop portal", e))?;
        let (sender, keys) = std::sync::mpsc::channel::<(String, bool)>();
        for (signals, pressed) in [(activated, true), (deactivated, false)] {
            let sender = sender.clone();
            let ours = handle.clone();
            std::thread::spawn(move || {
                for message in signals {
                    let Ok((session, id, _time, _options)) = message.body().deserialize::<(
                        OwnedObjectPath,
                        String,
                        u64,
                        HashMap<String, OwnedValue>,
                    )>() else {
                        continue;
                    };
                    if session == ours && sender.send((id, pressed)).is_err() {
                        return;
                    }
                }
            });
        }
        Ok(std::thread::spawn(move || {
            // The connection lives as long as the keys are listened to.
            let _connection = connection;
            for (id, pressed) in keys {
                on_key(&id, pressed);
            }
        }))
    }
}

pub use imp::{listen_shortcuts, portals_available, PortalInjector};

#[cfg(test)]
mod tests {
    use super::*;
    use powerup_core::platform::drive::{key_plan, typing_plan};

    #[test]
    fn a_request_answers_on_the_callers_own_path() {
        assert_eq!(
            request_path(":1.42", "powerup_start_7"),
            "/org/freedesktop/portal/desktop/request/1_42/powerup_start_7"
        );
    }

    #[test]
    fn a_plan_becomes_keysyms_the_desktop_types_through_its_layout() {
        let keys = portal_keys(&typing_plan("é👍", true));
        let pressed: Vec<u32> = keys
            .iter()
            .filter_map(|key| match *key {
                PortalKey::Keysym { keysym, down: true } => Some(keysym),
                _ => None,
            })
            .collect();
        assert_eq!(pressed, [0xe9, 0x0101_f44d, XK_RETURN]);
        assert!(
            keys.contains(&PortalKey::Pause(50)),
            "Enter waits after text"
        );
        let shifted = portal_keys(&key_plan(InjectedKey::Tab, true, false));
        assert_eq!(
            shifted.first(),
            Some(&PortalKey::Keysym {
                keysym: XK_SHIFT_L,
                down: true
            })
        );
    }

    #[test]
    fn the_shortcuts_are_the_keyboard_profiles_keys() {
        let list = shortcut_list();
        assert_eq!(list.len(), 12);
        assert_eq!(
            list[0],
            (
                String::from("f13"),
                String::from("PowerUp: F13"),
                String::from("F13")
            )
        );
    }
}
