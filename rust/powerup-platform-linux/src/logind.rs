//! The moments every held key must be let go (#301, critique 11, DESIGN
//! v2.74 D): the machine going to sleep and the session locking, as
//! systemd-logind says on the system bus. A key's release can't arrive
//! while the machine sleeps or the lock screen has the keyboard, so the
//! shell ends each hold itself (a forced release) on either: the Shortcuts
//! device's, and the Macro Pad's and Media Remote's the same way.
//!
//! - **Sleep:** `org.freedesktop.login1.Manager.PrepareForSleep(true)`
//!   (`false` is the wake, which needs nothing).
//! - **Lock:** the session's `org.freedesktop.login1.Session.Lock`, which
//!   `loginctl lock-session` and some desktops send, and its `LockedHint`
//!   turning true, which the desktops whose own lock screen never sends
//!   `Lock` (GNOME, KDE) set.
//!
//! Which signal means what is pure and tested on every OS; listening needs
//! Linux.

/// Why every held key is let go.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Pause {
    Sleep,
    Lock,
}

/// What hears each pause.
pub type PauseCallback = Box<dyn FnMut(Pause) + Send>;

pub const LOGIND_BUS: &str = "org.freedesktop.login1";
pub const LOGIND_PATH: &str = "/org/freedesktop/login1";
pub const MANAGER: &str = "org.freedesktop.login1.Manager";
pub const SESSION: &str = "org.freedesktop.login1.Session";
pub const PROPERTIES: &str = "org.freedesktop.DBus.Properties";

/// A logind signal PowerUp reads.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum LogindSignal {
    /// `PrepareForSleep`: true before the sleep, false after the wake.
    PrepareForSleep(bool),
    /// The session's `Lock`.
    Lock,
    /// The session's `LockedHint` changed to this.
    LockedHint(bool),
}

/// The pause a signal means, if any.
pub fn pause_for(signal: &LogindSignal) -> Option<Pause> {
    match signal {
        LogindSignal::PrepareForSleep(true) => Some(Pause::Sleep),
        LogindSignal::Lock | LogindSignal::LockedHint(true) => Some(Pause::Lock),
        LogindSignal::PrepareForSleep(false) | LogindSignal::LockedHint(false) => None,
    }
}

/// Which of the signals a message is, by its interface and member, and
/// whether it must come from PowerUp's own session to count (`Lock` and
/// `PropertiesChanged` do; `PrepareForSleep` is the machine's).
pub fn wanted_signal(interface: &str, member: &str) -> Option<bool> {
    match (interface, member) {
        (MANAGER, "PrepareForSleep") => Some(false),
        (SESSION, "Lock") | (PROPERTIES, "PropertiesChanged") => Some(true),
        _ => None,
    }
}

#[cfg(not(target_os = "linux"))]
mod imp {
    use powerup_core::platform::{PlatformError, PlatformResult};

    /// logind is Linux's: nothing to listen to here.
    pub fn listen_pauses(
        _on_pause: super::PauseCallback,
    ) -> PlatformResult<std::thread::JoinHandle<()>> {
        Err(PlatformError::Unsupported(String::from(
            "logind is Linux's",
        )))
    }
}

#[cfg(target_os = "linux")]
mod imp {
    use std::collections::HashMap;

    use powerup_core::platform::{PlatformError, PlatformResult};
    use zbus::blocking::{Connection, MessageIterator, Proxy};
    use zbus::message::Type as MessageType;
    use zbus::zvariant::{OwnedObjectPath, OwnedValue, Value};
    use zbus::MatchRule;

    use super::{
        pause_for, wanted_signal, LogindSignal, LOGIND_BUS, LOGIND_PATH, MANAGER, SESSION,
    };

    fn failed(what: &str, error: impl std::fmt::Display) -> PlatformError {
        PlatformError::Failed(format!("{what}: {error}"))
    }

    /// PowerUp's own logind session: the caller's, else the user's display
    /// session (`auto`), else `XDG_SESSION_ID`'s. An app a desktop starts
    /// in its own scope has no session of its own, so `auto` matters.
    fn own_session(connection: &Connection) -> Option<String> {
        let manager = Proxy::new(connection, LOGIND_BUS, LOGIND_PATH, MANAGER).ok()?;
        let by_id = |id: &str| -> Option<String> {
            manager
                .call::<_, _, OwnedObjectPath>("GetSession", &(id,))
                .ok()
                .map(|path| path.as_str().to_owned())
        };
        by_id("auto").or_else(|| {
            std::env::var("XDG_SESSION_ID")
                .ok()
                .and_then(|id| by_id(&id))
        })
    }

    fn signal(message: &zbus::Message, session: Option<&str>) -> Option<LogindSignal> {
        let header = message.header();
        let interface = header.interface()?.as_str();
        let member = header.member()?.as_str();
        if wanted_signal(interface, member)? {
            let path = header.path()?.as_str();
            if Some(path) != session {
                return None;
            }
        }
        match member {
            "PrepareForSleep" => {
                let (starting,): (bool,) = message.body().deserialize().ok()?;
                Some(LogindSignal::PrepareForSleep(starting))
            }
            "Lock" => Some(LogindSignal::Lock),
            _ => {
                let (changed_interface, changed, _invalidated): (
                    String,
                    HashMap<String, OwnedValue>,
                    Vec<String>,
                ) = message.body().deserialize().ok()?;
                if changed_interface != SESSION {
                    return None;
                }
                match changed.get("LockedHint").map(|value| &**value) {
                    Some(Value::Bool(locked)) => Some(LogindSignal::LockedHint(*locked)),
                    _ => None,
                }
            }
        }
    }

    /// Listens to logind on the system bus and calls `on_pause` on its own
    /// thread before each sleep and on each lock. Without PowerUp's own
    /// session only sleep is heard.
    pub fn listen_pauses(
        mut on_pause: super::PauseCallback,
    ) -> PlatformResult<std::thread::JoinHandle<()>> {
        let connection = Connection::system().map_err(|e| failed("the system bus", e))?;
        let session = own_session(&connection);
        let rule = MatchRule::builder()
            .msg_type(MessageType::Signal)
            .sender(LOGIND_BUS)
            .map_err(|e| failed("logind", e))?
            .build();
        let messages = MessageIterator::for_match_rule(rule, &connection, None)
            .map_err(|e| failed("logind", e))?;
        Ok(std::thread::spawn(move || {
            // The connection lives as long as logind is listened to.
            let _connection = connection;
            for message in messages.filter_map(Result::ok) {
                if let Some(pause) =
                    signal(&message, session.as_deref()).and_then(|signal| pause_for(&signal))
                {
                    on_pause(pause);
                }
            }
        }))
    }
}

pub use imp::listen_pauses;

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn sleeping_and_locking_let_every_key_go_and_waking_doesnt() {
        assert_eq!(
            pause_for(&LogindSignal::PrepareForSleep(true)),
            Some(Pause::Sleep)
        );
        assert_eq!(pause_for(&LogindSignal::PrepareForSleep(false)), None);
        assert_eq!(pause_for(&LogindSignal::Lock), Some(Pause::Lock));
        assert_eq!(
            pause_for(&LogindSignal::LockedHint(true)),
            Some(Pause::Lock)
        );
        assert_eq!(pause_for(&LogindSignal::LockedHint(false)), None);
    }

    #[test]
    fn only_the_sessions_own_lock_counts() {
        assert_eq!(wanted_signal(MANAGER, "PrepareForSleep"), Some(false));
        assert_eq!(wanted_signal(SESSION, "Lock"), Some(true));
        assert_eq!(wanted_signal(PROPERTIES, "PropertiesChanged"), Some(true));
        assert_eq!(wanted_signal(SESSION, "Unlock"), None);
        assert_eq!(wanted_signal(MANAGER, "SessionNew"), None);
    }
}
