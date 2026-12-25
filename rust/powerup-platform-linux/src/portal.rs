//! The desktop portals (#180, DESIGN v2.46, ADR 0009): which ones the
//! session offers, typing through the Remote Desktop portal, and the
//! F13–F24 keys and the Shortcuts device (#301, ADR 0020) through the
//! Global Shortcuts portal. D-Bus through `zbus`'s blocking API.
//!
//! A portal request answers on a `Request` object whose path PowerUp names
//! itself (`handle_token`), so it listens there before asking. Remote
//! Desktop asks the person once; its `restore_token` is kept
//! ([`crate::prefs`]) so later runs don't ask again where the desktop
//! allows it.

use std::collections::BTreeMap;

use powerup_core::platform::{InjectedKey, KeyStep};
use powerup_core::shortcuts::{
    display_name, portal_shortcut_id, Chord, KeyboardShortcut, ShortcutClaim, ShortcutOs,
};

use crate::xkeys::{keysym_for, shortcut_keysym, XK_ESCAPE, XK_RETURN, XK_SHIFT_L, XK_TAB};

/// What hears each F13–F24 key's or shortcut's press and release: the
/// control id and whether it went down.
pub type KeyCallback = Box<dyn FnMut(&str, bool) + Send>;

pub const PORTAL_BUS: &str = "org.freedesktop.portal.Desktop";
pub const PORTAL_PATH: &str = "/org/freedesktop/portal/desktop";
pub const REMOTE_DESKTOP: &str = "org.freedesktop.portal.RemoteDesktop";
pub const GLOBAL_SHORTCUTS: &str = "org.freedesktop.portal.GlobalShortcuts";

/// The path a portal request answers on: the caller's unique name without
/// its `:` and with `.` as `_`, then the token.
pub fn request_path(unique_name: &str, token: &str) -> String {
    format!("{}/{token}", request_namespace(unique_name))
}

/// Where every request of this caller answers: the path its requests'
/// paths start with.
pub fn request_namespace(unique_name: &str) -> String {
    let sender = unique_name.trim_start_matches(':').replace('.', "_");
    format!("/org/freedesktop/portal/desktop/request/{sender}")
}

/// Where the portal's sessions live.
pub const SESSION_NAMESPACE: &str = "/org/freedesktop/portal/desktop/session";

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

// MARK: The Shortcuts device (#301, DESIGN v2.74 D, ADR 0020)

/// What hears the shortcuts session's claims: each wanted shortcut's
/// claim by its control id, the whole list each time it changes.
pub type ClaimCallback = Box<dyn FnMut(BTreeMap<String, ShortcutClaim>) + Send>;

/// The XDG shortcuts-spec trigger for a chord, which the desktop offers to
/// bind: `CTRL`, `ALT`, `SHIFT` and `LOGO` (Super) joined by `+`, then the
/// keysym name (`CTRL+ALT+space`, `LOGO+F5`). `None` for a key outside the
/// table.
pub fn xdg_trigger(chord: &Chord) -> Option<String> {
    let key = shortcut_keysym(&chord.key)?;
    let m = &chord.modifiers;
    let mut parts: Vec<&str> = [
        (m.ctrl, "CTRL"),
        (m.alt, "ALT"),
        (m.shift, "SHIFT"),
        (m.meta, "LOGO"),
    ]
    .iter()
    .filter(|(on, _)| *on)
    .map(|(_, name)| *name)
    .collect();
    parts.push(key.name);
    Some(parts.join("+"))
}

/// One shortcut as the GlobalShortcuts portal is asked to bind it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PortalShortcut {
    /// The id the desktop knows it by: [`portal_shortcut_id`], new on each
    /// re-record to a new chord.
    pub id: String,
    /// The Shortcuts device's control id, which keys and claims report.
    pub control: String,
    /// What the desktop's dialog and settings call it.
    pub description: String,
    /// The recorded chord as an XDG trigger: only a preference, the
    /// desktop has the final say.
    pub preferred_trigger: Option<String>,
}

/// A recorded shortcut as the portal is asked to bind it. The description
/// is "PowerUp: " and the shortcut's name, else its chord's label.
pub fn portal_shortcut(shortcut: &KeyboardShortcut) -> PortalShortcut {
    PortalShortcut {
        id: portal_shortcut_id(shortcut),
        control: shortcut.id.clone(),
        description: format!("PowerUp: {}", display_name(shortcut, ShortcutOs::Linux)),
        preferred_trigger: xdg_trigger(&shortcut.chord),
    }
}

/// Whether two portal lists bind the same: the same portal ids, controls
/// and preferred triggers, in order. The description is left out, so a
/// rename never closes the session and asks the person again (the new
/// name goes with the next bind that does change something).
pub fn same_binding(a: &[PortalShortcut], b: &[PortalShortcut]) -> bool {
    a.len() == b.len()
        && a.iter().zip(b).all(|(a, b)| {
            a.id == b.id && a.control == b.control && a.preferred_trigger == b.preferred_trigger
        })
}

/// The portal list for the claimed ids (`claimed_shortcut_ids` with the
/// portal), in the list's order: what the session should bind.
pub fn portal_shortcut_list(
    shortcuts: &[KeyboardShortcut],
    claimed: &[String],
) -> Vec<PortalShortcut> {
    shortcuts
        .iter()
        .filter(|shortcut| claimed.contains(&shortcut.id))
        .map(portal_shortcut)
        .collect()
}

/// `CreateSession`'s options (`a{sv}`, every value a string).
pub fn create_session_options(token: &str, session_token: &str) -> Vec<(&'static str, String)> {
    vec![
        ("handle_token", token.to_owned()),
        ("session_handle_token", session_token.to_owned()),
    ]
}

/// `BindShortcuts`' shortcuts (`a(sa{sv})`, every value a string): each
/// portal id with its description and, when there is one, its preferred
/// trigger.
pub fn bind_entries(shortcuts: &[PortalShortcut]) -> Vec<(String, Vec<(&'static str, String)>)> {
    shortcuts
        .iter()
        .map(|shortcut| {
            let mut details = vec![("description", shortcut.description.clone())];
            if let Some(trigger) = &shortcut.preferred_trigger {
                details.push(("preferred_trigger", trigger.clone()));
            }
            (shortcut.id.clone(), details)
        })
        .collect()
}

/// The token at the end of a request's path.
pub fn request_token(path: &str) -> Option<&str> {
    path.rsplit_once('/')
        .map(|(_, token)| token)
        .filter(|token| !token.is_empty())
}

/// A shortcut as the desktop reports it bound: its portal id and its
/// `trigger_description`, if any.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct BoundShortcut {
    pub id: String,
    pub trigger: Option<String>,
}

/// A request's `Response`: the code (0 done, 1 the person declined, 2
/// anything else) and what the shortcuts session reads from its results.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PortalAnswer {
    pub code: u32,
    pub session_handle: Option<String>,
    pub shortcuts: Option<Vec<BoundShortcut>>,
}

/// What reaches the shortcuts session, from PowerUp or the desktop.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum PortalEvent {
    /// The newest list to bind (the latest-wanted slot): an empty one
    /// closes the session.
    Wanted(Vec<PortalShortcut>),
    /// Ask Again: bind the list again, even if it didn't change.
    AskAgain,
    /// A request answered.
    Answered {
        token: String,
        answer: PortalAnswer,
    },
    /// A request's method call failed: no answer is coming.
    CallFailed {
        token: String,
    },
    Activated {
        session: String,
        id: String,
    },
    Deactivated {
        session: String,
        id: String,
    },
    ShortcutsChanged {
        session: String,
        shortcuts: Vec<BoundShortcut>,
    },
    /// The desktop closed the session.
    SessionClosed {
        session: String,
    },
    /// PowerUp quits, or the shell no longer wants the session.
    Stop,
}

/// What the shortcuts session does, in order.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum PortalStep {
    CreateSession {
        token: String,
        session_token: String,
    },
    BindShortcuts {
        token: String,
        session: String,
        shortcuts: Vec<PortalShortcut>,
    },
    /// `org.freedesktop.portal.Request.Close` on a pending request, which
    /// ends its dialog; no `Response` follows.
    CloseRequest {
        token: String,
    },
    /// `org.freedesktop.portal.Session.Close`.
    CloseSession {
        session: String,
    },
    /// A shortcut went down or up, by control id.
    Key {
        control: String,
        pressed: bool,
    },
    Claims(BTreeMap<String, ShortcutClaim>),
}

#[derive(Debug, Clone, PartialEq, Eq)]
enum Phase {
    Idle,
    Creating { token: String },
    Binding { token: String, session: String },
    Bound { session: String },
}

/// The Wayland shortcuts session's rules (critique 8), pure: events in,
/// steps out. One session binds one list, so a new list closes the old
/// session (its pending bind first) and binds in a new one; a list that
/// arrives while a session is being created is bound into that session
/// once it exists. A declined or failed bind isn't retried until the list
/// changes or Ask Again. Every shortcut held when its session ends is
/// released first (a forced release), so no hold is left on.
#[derive(Debug, Clone)]
pub struct ShortcutsSession {
    pid: u32,
    count: u64,
    wanted: Vec<PortalShortcut>,
    bound: Vec<PortalShortcut>,
    phase: Phase,
    held: Vec<String>,
    claims: BTreeMap<String, ShortcutClaim>,
}

impl ShortcutsSession {
    /// A session with nothing bound; `pid` makes the tokens this
    /// process's own.
    pub fn new(pid: u32) -> Self {
        ShortcutsSession {
            pid,
            count: 0,
            wanted: Vec::new(),
            bound: Vec::new(),
            phase: Phase::Idle,
            held: Vec::new(),
            claims: BTreeMap::new(),
        }
    }

    /// The portal ids held down now.
    pub fn held(&self) -> &[String] {
        &self.held
    }

    /// The steps for one event.
    pub fn handle(&mut self, event: PortalEvent) -> Vec<PortalStep> {
        let mut steps = Vec::new();
        match event {
            PortalEvent::Wanted(list) => {
                let rebind = !same_binding(&list, &self.wanted);
                self.wanted = list;
                if rebind {
                    self.restart(&mut steps);
                }
            }
            PortalEvent::AskAgain => {
                if !matches!(self.phase, Phase::Creating { .. } | Phase::Binding { .. }) {
                    self.restart(&mut steps);
                }
            }
            PortalEvent::Answered { token, answer } => self.answered(&token, answer, &mut steps),
            PortalEvent::CallFailed { token } => {
                if self.pending_token() == Some(token.as_str()) {
                    self.end(&mut steps, ShortcutClaim::Failed);
                }
            }
            PortalEvent::Activated { session, id } => {
                if self.session() == Some(session.as_str()) && !self.held.contains(&id) {
                    if let Some(control) = self.control(&id) {
                        self.held.push(id);
                        steps.push(PortalStep::Key {
                            control,
                            pressed: true,
                        });
                    }
                }
            }
            PortalEvent::Deactivated { id, .. } => {
                if let Some(index) = self.held.iter().position(|held| *held == id) {
                    self.held.remove(index);
                    if let Some(control) = self.control(&id) {
                        steps.push(PortalStep::Key {
                            control,
                            pressed: false,
                        });
                    }
                }
            }
            PortalEvent::ShortcutsChanged { session, shortcuts } => {
                if matches!(&self.phase, Phase::Bound { session: ours } if *ours == session) {
                    let claims = bound_claims(&self.bound, &shortcuts);
                    self.report(claims, &mut steps);
                }
            }
            PortalEvent::SessionClosed { session } => {
                if self.session() == Some(session.as_str()) {
                    self.release_held(&mut steps);
                    if let Phase::Binding { token, .. } = &self.phase {
                        steps.push(PortalStep::CloseRequest {
                            token: token.clone(),
                        });
                    }
                    self.phase = Phase::Idle;
                    let claims = self.every(&self.bound, ShortcutClaim::Failed);
                    self.report(claims, &mut steps);
                }
            }
            PortalEvent::Stop => {
                self.close(&mut steps);
                self.wanted.clear();
                self.bound.clear();
            }
        }
        steps
    }

    fn pending_token(&self) -> Option<&str> {
        match &self.phase {
            Phase::Creating { token } | Phase::Binding { token, .. } => Some(token),
            _ => None,
        }
    }

    fn session(&self) -> Option<&str> {
        match &self.phase {
            Phase::Binding { session, .. } | Phase::Bound { session } => Some(session),
            _ => None,
        }
    }

    fn control(&self, id: &str) -> Option<String> {
        self.bound
            .iter()
            .find(|shortcut| shortcut.id == id)
            .map(|shortcut| shortcut.control.clone())
    }

    fn next_token(&mut self, what: &str) -> String {
        self.count += 1;
        format!("powerup_{what}_{}_{}", self.pid, self.count)
    }

    fn every(
        &self,
        list: &[PortalShortcut],
        claim: ShortcutClaim,
    ) -> BTreeMap<String, ShortcutClaim> {
        list.iter()
            .map(|shortcut| (shortcut.control.clone(), claim.clone()))
            .collect()
    }

    fn report(&mut self, claims: BTreeMap<String, ShortcutClaim>, steps: &mut Vec<PortalStep>) {
        if claims != self.claims {
            self.claims = claims.clone();
            steps.push(PortalStep::Claims(claims));
        }
    }

    fn release_held(&mut self, steps: &mut Vec<PortalStep>) {
        for id in std::mem::take(&mut self.held) {
            if let Some(control) = self.control(&id) {
                steps.push(PortalStep::Key {
                    control,
                    pressed: false,
                });
            }
        }
    }

    /// Ends whatever session there is: the held shortcuts released, a
    /// pending request closed, then the session.
    fn close(&mut self, steps: &mut Vec<PortalStep>) {
        self.release_held(steps);
        match std::mem::replace(&mut self.phase, Phase::Idle) {
            Phase::Idle => {}
            Phase::Creating { token } => steps.push(PortalStep::CloseRequest { token }),
            Phase::Binding { token, session } => {
                steps.push(PortalStep::CloseRequest { token });
                steps.push(PortalStep::CloseSession { session });
            }
            Phase::Bound { session } => steps.push(PortalStep::CloseSession { session }),
        }
    }

    /// Binds the wanted list afresh. A session being created takes it once
    /// it exists.
    fn restart(&mut self, steps: &mut Vec<PortalStep>) {
        if matches!(self.phase, Phase::Creating { .. }) {
            let claims = self.every(&self.wanted, ShortcutClaim::Pending);
            self.report(claims, steps);
            return;
        }
        self.close(steps);
        self.bound.clear();
        if self.wanted.is_empty() {
            self.report(BTreeMap::new(), steps);
            return;
        }
        let token = self.next_token("create");
        let session_token = format!("powerup_shortcuts_{}", self.count);
        steps.push(PortalStep::CreateSession {
            token: token.clone(),
            session_token,
        });
        self.phase = Phase::Creating { token };
        let claims = self.every(&self.wanted, ShortcutClaim::Pending);
        self.report(claims, steps);
    }

    /// The pending request failed or was declined: its session closed, the
    /// claims say so.
    fn end(&mut self, steps: &mut Vec<PortalStep>, claim: ShortcutClaim) {
        let list = if self.bound.is_empty() {
            self.wanted.clone()
        } else {
            self.bound.clone()
        };
        if let Phase::Binding { session, .. } = std::mem::replace(&mut self.phase, Phase::Idle) {
            self.release_held(steps);
            steps.push(PortalStep::CloseSession { session });
        }
        let claims = self.every(&list, claim);
        self.report(claims, steps);
    }

    fn answered(&mut self, token: &str, answer: PortalAnswer, steps: &mut Vec<PortalStep>) {
        if self.pending_token() != Some(token) {
            return;
        }
        let refusal = match answer.code {
            0 => None,
            1 => Some(ShortcutClaim::Declined),
            _ => Some(ShortcutClaim::Failed),
        };
        match self.phase.clone() {
            Phase::Creating { .. } => {
                if let Some(claim) = refusal {
                    self.end(steps, claim);
                    return;
                }
                let Some(session) = answer.session_handle else {
                    self.end(steps, ShortcutClaim::Failed);
                    return;
                };
                if self.wanted.is_empty() {
                    self.phase = Phase::Idle;
                    steps.push(PortalStep::CloseSession { session });
                    self.report(BTreeMap::new(), steps);
                    return;
                }
                let token = self.next_token("bind");
                self.bound = self.wanted.clone();
                steps.push(PortalStep::BindShortcuts {
                    token: token.clone(),
                    session: session.clone(),
                    shortcuts: self.bound.clone(),
                });
                self.phase = Phase::Binding { token, session };
                let claims = self.every(&self.bound, ShortcutClaim::Asking);
                self.report(claims, steps);
            }
            Phase::Binding { session, .. } => {
                if let Some(claim) = refusal {
                    self.end(steps, claim);
                    return;
                }
                self.phase = Phase::Bound { session };
                let claims = bound_claims(&self.bound, &answer.shortcuts.unwrap_or_default());
                self.report(claims, steps);
            }
            Phase::Idle | Phase::Bound { .. } => {}
        }
    }
}

/// Each wanted shortcut's claim from what the desktop bound: its trigger
/// (`desktop`), bound without one, or left out (`unassigned`).
pub fn bound_claims(
    wanted: &[PortalShortcut],
    bound: &[BoundShortcut],
) -> BTreeMap<String, ShortcutClaim> {
    wanted
        .iter()
        .map(|shortcut| {
            let trigger = bound
                .iter()
                .find(|bound| bound.id == shortcut.id)
                .and_then(|bound| bound.trigger.as_deref())
                .map(str::trim)
                .filter(|trigger| !trigger.is_empty());
            let claim = match trigger {
                Some(trigger) => ShortcutClaim::Desktop {
                    trigger: trigger.to_owned(),
                },
                None => ShortcutClaim::Unassigned,
            };
            (shortcut.control.clone(), claim)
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

    /// The Shortcuts device through the Global Shortcuts portal: not here.
    #[derive(Debug)]
    pub struct ShortcutsWorker;

    impl ShortcutsWorker {
        pub fn start(
            _on_key: super::KeyCallback,
            _on_claims: super::ClaimCallback,
        ) -> PlatformResult<Self> {
            Err(PlatformError::Unsupported(String::from(
                "the desktop portals are Linux's",
            )))
        }
        pub fn bind(&self, _shortcuts: Vec<super::PortalShortcut>) {}
        pub fn ask_again(&self) {}
        pub fn close(self) {}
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

    /// What the person reads when they decline the desktop's prompt for
    /// typing into other apps.
    const TYPING_DECLINED: &str =
        "Typing into other apps wasn't allowed: the desktop's prompt was declined.";
    /// The same for the F13–F24 keys.
    const KEYS_DECLINED: &str =
        "The F13–F24 keys weren't allowed: the desktop's prompt was declined.";

    /// Calls a portal method that answers through a `Request`, and waits
    /// for the answer: the results, or why it was refused (`declined`, the
    /// caller's words, when the person said no).
    fn request<B>(
        connection: &Connection,
        interface: &str,
        method: &str,
        token: &str,
        body: &B,
        declined: &str,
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
            1 => Err(PlatformError::Failed(declined.to_owned())),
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
                    TYPING_DECLINED,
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
                    TYPING_DECLINED,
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
                    TYPING_DECLINED,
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
            KEYS_DECLINED,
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
            KEYS_DECLINED,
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
    // MARK: The Shortcuts device's session (#301)

    use std::collections::VecDeque;
    use std::sync::mpsc::{self, Sender};
    use std::sync::{Arc, Mutex, PoisonError};

    use zbus::blocking::MessageIterator;
    use zbus::message::Type as MessageType;
    use zbus::zvariant::ObjectPath;
    use zbus::MatchRule;

    use super::{
        bind_entries, create_session_options, request_namespace, request_token, BoundShortcut,
        PortalAnswer, PortalEvent, PortalShortcut, PortalStep, ShortcutsSession, SESSION_NAMESPACE,
    };

    const REQUEST: &str = "org.freedesktop.portal.Request";
    const SESSION: &str = "org.freedesktop.portal.Session";

    enum Message {
        /// The slot has a newer list.
        Wake,
        AskAgain,
        Stop,
        Event(PortalEvent),
    }

    type Slot = Arc<Mutex<Option<Vec<PortalShortcut>>>>;
    /// Shortcuts with their details, as the portal sends them (`a(sa{sv})`).
    type Details = Vec<(String, HashMap<String, OwnedValue>)>;
    /// `BindShortcuts`' body: `(o a(sa{sv}) s a{sv})`.
    type BindBody<'a> = (
        ObjectPath<'a>,
        Vec<(String, HashMap<&'static str, Value<'a>>)>,
        &'static str,
        Options<'a>,
    );

    /// The Shortcuts device through the Global Shortcuts portal (critique
    /// 8): one thread owns the session and does every D-Bus call, so no
    /// call ever runs on the shell's main thread. [`ShortcutsWorker::bind`]
    /// puts the newest list in a slot; the thread binds one at a time, so
    /// lists sent while it works are skipped for the newest. Keys reach
    /// `on_key` and claims `on_claims` on that thread, by control id.
    pub struct ShortcutsWorker {
        sender: Sender<Message>,
        slot: Slot,
    }

    impl std::fmt::Debug for ShortcutsWorker {
        fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
            f.write_str("ShortcutsWorker")
        }
    }

    /// The text in a value, through any variant wrapping it.
    fn text(value: &Value<'_>) -> Option<String> {
        match value {
            Value::Str(text) => Some(text.as_str().to_owned()),
            Value::ObjectPath(path) => Some(path.as_str().to_owned()),
            Value::Value(inner) => text(inner),
            _ => None,
        }
    }

    /// A trigger from a bound shortcut's details.
    fn trigger(details: &HashMap<String, OwnedValue>) -> Option<String> {
        details
            .get("trigger_description")
            .and_then(|value| text(value))
    }

    /// The bound shortcuts in a `BindShortcuts` answer (`a(sa{sv})`).
    fn bound_from_value(value: &Value<'_>) -> Option<Vec<BoundShortcut>> {
        let Value::Array(array) = value else {
            return match value {
                Value::Value(inner) => bound_from_value(inner),
                _ => None,
            };
        };
        Some(
            array
                .iter()
                .filter_map(|item| {
                    let Value::Structure(entry) = item else {
                        return None;
                    };
                    let id = entry.fields().first().and_then(text)?;
                    let trigger = match entry.fields().get(1) {
                        Some(Value::Dict(details)) => details
                            .iter()
                            .find(|(key, _)| text(key).as_deref() == Some("trigger_description"))
                            .and_then(|(_, value)| text(value)),
                        _ => None,
                    };
                    Some(BoundShortcut { id, trigger })
                })
                .collect(),
        )
    }

    fn answer(message: &zbus::Message) -> Option<PortalEvent> {
        let header = message.header();
        let token = request_token(header.path()?.as_str())?.to_owned();
        let (code, results): (u32, HashMap<String, OwnedValue>) =
            message.body().deserialize().ok()?;
        Some(PortalEvent::Answered {
            token,
            answer: PortalAnswer {
                code,
                session_handle: results.get("session_handle").and_then(|value| text(value)),
                shortcuts: results
                    .get("shortcuts")
                    .and_then(|value| bound_from_value(value)),
            },
        })
    }

    fn key(message: &zbus::Message, pressed: bool) -> Option<PortalEvent> {
        let (session, id, _time, _options): (
            OwnedObjectPath,
            String,
            u64,
            HashMap<String, OwnedValue>,
        ) = message.body().deserialize().ok()?;
        let session = session.as_str().to_owned();
        Some(if pressed {
            PortalEvent::Activated { session, id }
        } else {
            PortalEvent::Deactivated { session, id }
        })
    }

    fn changed(message: &zbus::Message) -> Option<PortalEvent> {
        let (session, shortcuts): (OwnedObjectPath, Details) = message.body().deserialize().ok()?;
        Some(PortalEvent::ShortcutsChanged {
            session: session.as_str().to_owned(),
            shortcuts: shortcuts
                .into_iter()
                .map(|(id, details)| BoundShortcut {
                    trigger: trigger(&details),
                    id,
                })
                .collect(),
        })
    }

    fn closed(message: &zbus::Message) -> Option<PortalEvent> {
        let header = message.header();
        Some(PortalEvent::SessionClosed {
            session: header.path()?.as_str().to_owned(),
        })
    }

    /// Hands each message an iterator yields, read, to the worker; ends
    /// when the worker is gone.
    fn forward<I>(
        messages: I,
        sender: Sender<Message>,
        read: impl Fn(&zbus::Message) -> Option<PortalEvent> + Send + 'static,
    ) where
        I: Iterator<Item = zbus::Message> + Send + 'static,
    {
        std::thread::spawn(move || {
            for message in messages {
                if let Some(event) = read(&message) {
                    if sender.send(Message::Event(event)).is_err() {
                        return;
                    }
                }
            }
        });
    }

    fn signals(
        connection: &Connection,
        interface: &'static str,
        member: &'static str,
        namespace: &str,
    ) -> zbus::Result<MessageIterator> {
        let rule = MatchRule::builder()
            .msg_type(MessageType::Signal)
            .sender(PORTAL_BUS)?
            .interface(interface)?
            .member(member)?
            .path_namespace(namespace.to_owned())?
            .build();
        MessageIterator::for_match_rule(rule, connection, None)
    }

    /// `BindShortcuts`' body for this session's list.
    fn bind_body<'a>(
        session: &'a str,
        shortcuts: &'a [PortalShortcut],
        token: &'a str,
    ) -> zbus::zvariant::Result<BindBody<'a>> {
        let session = ObjectPath::try_from(session)?;
        let entries = bind_entries(shortcuts)
            .into_iter()
            .map(|(id, details)| {
                let details = details
                    .into_iter()
                    .map(|(key, value)| (key, Value::from(value)))
                    .collect();
                (id, details)
            })
            .collect();
        let mut options: Options = HashMap::new();
        options.insert("handle_token", Value::from(token));
        Ok((session, entries, "", options))
    }

    /// `CreateSession`'s body: `(a{sv})`.
    fn create_body(token: &str, session_token: &str) -> (HashMap<&'static str, Value<'static>>,) {
        (create_session_options(token, session_token)
            .into_iter()
            .map(|(key, value)| (key, Value::from(value)))
            .collect(),)
    }

    /// Does one step; a call that failed comes back as the event saying so.
    fn run(
        connection: &Connection,
        unique: &str,
        step: PortalStep,
        on_key: &mut super::KeyCallback,
        on_claims: &mut super::ClaimCallback,
    ) -> Option<PortalEvent> {
        match step {
            PortalStep::CreateSession {
                token,
                session_token,
            } => {
                let called = proxy(connection, PORTAL_PATH, GLOBAL_SHORTCUTS).and_then(|caller| {
                    caller.call::<_, _, OwnedObjectPath>(
                        "CreateSession",
                        &create_body(&token, &session_token),
                    )
                });
                called.is_err().then_some(PortalEvent::CallFailed { token })
            }
            PortalStep::BindShortcuts {
                token,
                session,
                shortcuts,
            } => {
                let called = bind_body(&session, &shortcuts, &token)
                    .map_err(zbus::Error::from)
                    .and_then(|body| {
                        proxy(connection, PORTAL_PATH, GLOBAL_SHORTCUTS).and_then(|caller| {
                            caller.call::<_, _, OwnedObjectPath>("BindShortcuts", &body)
                        })
                    });
                called.is_err().then_some(PortalEvent::CallFailed { token })
            }
            PortalStep::CloseRequest { token } => {
                let path = request_path(unique, &token);
                if let Ok(request) = proxy(connection, &path, REQUEST) {
                    let _ = request.call_method("Close", &());
                }
                None
            }
            PortalStep::CloseSession { session } => {
                if let Ok(session) = proxy(connection, &session, SESSION) {
                    let _ = session.call_method("Close", &());
                }
                None
            }
            PortalStep::Key { control, pressed } => {
                on_key(&control, pressed);
                None
            }
            PortalStep::Claims(claims) => {
                on_claims(claims);
                None
            }
        }
    }

    impl ShortcutsWorker {
        /// Connects to the session bus, listens for the portal's answers
        /// and signals, and starts the thread. Nothing is bound until
        /// [`ShortcutsWorker::bind`].
        pub fn start(
            mut on_key: super::KeyCallback,
            mut on_claims: super::ClaimCallback,
        ) -> PlatformResult<Self> {
            let connection = Connection::session().map_err(|e| failed("the session bus", e))?;
            let unique = connection
                .unique_name()
                .map(|name| name.to_string())
                .ok_or_else(|| PlatformError::Failed(String::from("no D-Bus name")))?;
            let (sender, messages) = mpsc::channel::<Message>();
            let portal = |e| failed("the desktop portal", e);
            forward(
                signals(
                    &connection,
                    REQUEST,
                    "Response",
                    &request_namespace(&unique),
                )
                .map_err(portal)?
                .filter_map(Result::ok),
                sender.clone(),
                answer,
            );
            forward(
                signals(&connection, SESSION, "Closed", SESSION_NAMESPACE)
                    .map_err(portal)?
                    .filter_map(Result::ok),
                sender.clone(),
                closed,
            );
            let shortcuts = proxy(&connection, PORTAL_PATH, GLOBAL_SHORTCUTS).map_err(portal)?;
            forward(
                shortcuts.receive_signal("Activated").map_err(portal)?,
                sender.clone(),
                |message| key(message, true),
            );
            forward(
                shortcuts.receive_signal("Deactivated").map_err(portal)?,
                sender.clone(),
                |message| key(message, false),
            );
            forward(
                shortcuts
                    .receive_signal("ShortcutsChanged")
                    .map_err(portal)?,
                sender.clone(),
                changed,
            );
            let slot: Slot = Arc::new(Mutex::new(None));
            let wanted = Arc::clone(&slot);
            std::thread::spawn(move || {
                let mut session = ShortcutsSession::new(std::process::id());
                for message in messages {
                    let event = match message {
                        Message::Wake => {
                            let newest =
                                wanted.lock().unwrap_or_else(PoisonError::into_inner).take();
                            match newest {
                                Some(list) => PortalEvent::Wanted(list),
                                None => continue,
                            }
                        }
                        Message::AskAgain => PortalEvent::AskAgain,
                        Message::Stop => PortalEvent::Stop,
                        Message::Event(event) => event,
                    };
                    let stop = event == PortalEvent::Stop;
                    let mut events = VecDeque::from([event]);
                    while let Some(event) = events.pop_front() {
                        for step in session.handle(event) {
                            events.extend(run(
                                &connection,
                                &unique,
                                step,
                                &mut on_key,
                                &mut on_claims,
                            ));
                        }
                    }
                    if stop {
                        return;
                    }
                }
            });
            Ok(ShortcutsWorker { sender, slot })
        }

        /// Binds this list instead of the last: the shortcuts the session
        /// should hold (an empty list closes it). The same list again does
        /// nothing.
        pub fn bind(&self, shortcuts: Vec<PortalShortcut>) {
            *self.slot.lock().unwrap_or_else(PoisonError::into_inner) = Some(shortcuts);
            let _ = self.sender.send(Message::Wake);
        }

        /// Ask Again: binds the list again, so the desktop shows its dialog
        /// after a decline or a failure.
        pub fn ask_again(&self) {
            let _ = self.sender.send(Message::AskAgain);
        }

        /// Ends the session on the worker's thread (every held shortcut
        /// released first) and lets the thread end. Doesn't wait for it.
        pub fn close(self) {
            let _ = self.sender.send(Message::Stop);
        }
    }

    impl Drop for ShortcutsWorker {
        fn drop(&mut self) {
            let _ = self.sender.send(Message::Stop);
        }
    }

    #[cfg(test)]
    mod tests {
        use super::*;
        use zbus::zvariant::DynamicType;

        fn shortcut(id: &str, trigger: Option<&str>) -> PortalShortcut {
            PortalShortcut {
                id: format!("{id}-g1"),
                control: id.to_owned(),
                description: format!("PowerUp: {id}"),
                preferred_trigger: trigger.map(str::to_owned),
            }
        }

        #[test]
        fn the_bodies_have_the_portals_signatures() {
            let list = [
                shortcut("shortcut-1", Some("CTRL+ALT+p")),
                shortcut("shortcut-2", None),
            ];
            let body = bind_body(
                "/org/freedesktop/portal/desktop/session/1_42/powerup_shortcuts_1",
                &list,
                "powerup_bind_7_2",
            )
            .unwrap_or_else(|e| panic!("{e}"));
            assert_eq!(body.signature().to_string_no_parens(), "oa(sa{sv})sa{sv}");
            assert_eq!(body.1[0].1.len(), 2);
            assert_eq!(body.1[1].1.len(), 1, "no preferred trigger");
            assert!(bind_body("not a path", &list, "t").is_err());
            assert_eq!(
                create_body("t", "s").signature().to_string_no_parens(),
                "a{sv}"
            );
        }

        #[test]
        fn a_bind_answer_reads_each_trigger() {
            let entry = |id: &str, trigger: Option<&str>| {
                let mut details: HashMap<String, Value<'static>> = HashMap::new();
                details.insert(
                    String::from("description"),
                    Value::from(String::from("PowerUp")),
                );
                if let Some(trigger) = trigger {
                    details.insert(
                        String::from("trigger_description"),
                        Value::from(trigger.to_owned()),
                    );
                }
                (id.to_owned(), details)
            };
            let value = Value::from(vec![
                entry("shortcut-1-g1", Some("Ctrl+Alt+P")),
                entry("shortcut-2-g3", None),
            ]);
            assert_eq!(
                bound_from_value(&Value::Value(Box::new(value))),
                Some(vec![
                    BoundShortcut {
                        id: String::from("shortcut-1-g1"),
                        trigger: Some(String::from("Ctrl+Alt+P")),
                    },
                    BoundShortcut {
                        id: String::from("shortcut-2-g3"),
                        trigger: None,
                    },
                ])
            );
            assert_eq!(bound_from_value(&Value::from(7u32)), None);
        }
    }
}

pub use imp::{listen_shortcuts, portals_available, PortalInjector, ShortcutsWorker};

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

    // MARK: The Shortcuts device

    use powerup_core::shortcuts::{parse_chord_text, SHORTCUT_KEYS};

    fn recorded(id: &str, chord: &str, name: Option<&str>, generation: u32) -> KeyboardShortcut {
        KeyboardShortcut {
            id: id.to_owned(),
            name: name.map(str::to_owned),
            chord: parse_chord_text(chord).unwrap_or_else(|| panic!("{chord}")),
            generation,
        }
    }

    #[test]
    fn a_chord_becomes_an_xdg_trigger() {
        let trigger = |text: &str| parse_chord_text(text).and_then(|chord| xdg_trigger(&chord));
        assert_eq!(trigger("ctrl+alt+Space").as_deref(), Some("CTRL+ALT+space"));
        assert_eq!(trigger("meta+F5").as_deref(), Some("LOGO+F5"));
        assert_eq!(
            trigger("ctrl+alt+shift+meta+PageDown").as_deref(),
            Some("CTRL+ALT+SHIFT+LOGO+Page_Down")
        );
        assert_eq!(trigger("alt+shift+KeyP").as_deref(), Some("ALT+SHIFT+p"));
        assert_eq!(trigger("ctrl+Quote").as_deref(), Some("CTRL+apostrophe"));
        let unknown = Chord {
            modifiers: Default::default(),
            key: String::from("NumpadAdd"),
        };
        assert_eq!(xdg_trigger(&unknown), None);
        for key in SHORTCUT_KEYS {
            let chord = Chord {
                modifiers: Default::default(),
                key: key.code.to_owned(),
            };
            assert!(xdg_trigger(&chord).is_some(), "{}", key.code);
        }
    }

    #[test]
    fn a_recorded_shortcut_is_asked_for_by_its_portal_id() {
        let named = recorded("shortcut-3", "ctrl+alt+KeyP", Some("Talk"), 2);
        assert_eq!(
            portal_shortcut(&named),
            PortalShortcut {
                id: String::from("shortcut-3-g2"),
                control: String::from("shortcut-3"),
                description: String::from("PowerUp: Talk"),
                preferred_trigger: Some(String::from("CTRL+ALT+p")),
            }
        );
        let plain = recorded("shortcut-1", "meta+F5", None, 1);
        assert_eq!(portal_shortcut(&plain).description, "PowerUp: Super+F5");
        let list = [plain, named];
        let wanted = portal_shortcut_list(&list, &[String::from("shortcut-3")]);
        assert_eq!(wanted.len(), 1);
        assert_eq!(wanted[0].control, "shortcut-3");
    }

    #[test]
    fn the_portal_messages_carry_the_tokens_and_details() {
        assert_eq!(
            create_session_options("powerup_create_7_1", "powerup_shortcuts_1"),
            [
                ("handle_token", String::from("powerup_create_7_1")),
                ("session_handle_token", String::from("powerup_shortcuts_1")),
            ]
        );
        let list = [
            portal_shortcut(&recorded("shortcut-1", "ctrl+alt+Space", None, 1)),
            PortalShortcut {
                preferred_trigger: None,
                ..portal_shortcut(&recorded("shortcut-2", "ctrl+alt+KeyP", None, 4))
            },
        ];
        assert_eq!(
            bind_entries(&list),
            [
                (
                    String::from("shortcut-1-g1"),
                    vec![
                        ("description", String::from("PowerUp: Ctrl+Alt+Space")),
                        ("preferred_trigger", String::from("CTRL+ALT+space")),
                    ]
                ),
                (
                    String::from("shortcut-2-g4"),
                    vec![("description", String::from("PowerUp: Ctrl+Alt+P"))]
                ),
            ]
        );
        assert_eq!(
            request_token(&request_path(":1.42", "powerup_bind_7_2")),
            Some("powerup_bind_7_2")
        );
        assert_eq!(
            request_namespace(":1.42"),
            "/org/freedesktop/portal/desktop/request/1_42"
        );
        assert_eq!(request_token("/a/"), None);
    }

    fn wanted(ids: &[&str]) -> Vec<PortalShortcut> {
        ids.iter()
            .map(|id| portal_shortcut(&recorded(id, "ctrl+alt+KeyP", None, 1)))
            .collect()
    }

    fn claims(pairs: &[(&str, ShortcutClaim)]) -> PortalStep {
        PortalStep::Claims(
            pairs
                .iter()
                .map(|(id, claim)| (id.to_string(), claim.clone()))
                .collect(),
        )
    }

    const SESSION: &str = "/org/freedesktop/portal/desktop/session/1_42/powerup_shortcuts_1";

    fn created(token: &str) -> PortalEvent {
        PortalEvent::Answered {
            token: token.to_owned(),
            answer: PortalAnswer {
                code: 0,
                session_handle: Some(SESSION.to_owned()),
                shortcuts: None,
            },
        }
    }

    fn bound(token: &str, code: u32, shortcuts: &[(&str, Option<&str>)]) -> PortalEvent {
        PortalEvent::Answered {
            token: token.to_owned(),
            answer: PortalAnswer {
                code,
                session_handle: None,
                shortcuts: Some(
                    shortcuts
                        .iter()
                        .map(|(id, trigger)| BoundShortcut {
                            id: id.to_string(),
                            trigger: trigger.map(str::to_owned),
                        })
                        .collect(),
                ),
            },
        }
    }

    /// A session bound to shortcut-1 and shortcut-2, the desktop's
    /// triggers reported.
    fn bound_session() -> ShortcutsSession {
        let mut session = ShortcutsSession::new(7);
        session.handle(PortalEvent::Wanted(wanted(&["shortcut-1", "shortcut-2"])));
        session.handle(created("powerup_create_7_1"));
        session.handle(bound(
            "powerup_bind_7_2",
            0,
            &[
                ("shortcut-1-g1", Some("Ctrl+Alt+P")),
                ("shortcut-2-g1", None),
            ],
        ));
        session
    }

    #[test]
    fn a_list_is_bound_in_a_new_session_and_the_desktops_triggers_reported() {
        let mut session = ShortcutsSession::new(7);
        let list = wanted(&["shortcut-1", "shortcut-2"]);
        assert_eq!(
            session.handle(PortalEvent::Wanted(list.clone())),
            [
                PortalStep::CreateSession {
                    token: String::from("powerup_create_7_1"),
                    session_token: String::from("powerup_shortcuts_1"),
                },
                claims(&[
                    ("shortcut-1", ShortcutClaim::Pending),
                    ("shortcut-2", ShortcutClaim::Pending)
                ]),
            ]
        );
        assert_eq!(
            session.handle(created("powerup_create_7_1")),
            [
                PortalStep::BindShortcuts {
                    token: String::from("powerup_bind_7_2"),
                    session: SESSION.to_owned(),
                    shortcuts: list,
                },
                claims(&[
                    ("shortcut-1", ShortcutClaim::Asking),
                    ("shortcut-2", ShortcutClaim::Asking)
                ]),
            ]
        );
        assert_eq!(
            session.handle(bound(
                "powerup_bind_7_2",
                0,
                &[
                    ("shortcut-1-g1", Some("Ctrl+Alt+P")),
                    ("shortcut-2-g1", Some(" "))
                ]
            )),
            [claims(&[
                (
                    "shortcut-1",
                    ShortcutClaim::Desktop {
                        trigger: String::from("Ctrl+Alt+P")
                    }
                ),
                ("shortcut-2", ShortcutClaim::Unassigned),
            ])]
        );
        assert_eq!(
            session.handle(PortalEvent::Wanted(wanted(&["shortcut-1", "shortcut-2"]))),
            [],
            "the same list binds nothing"
        );
    }

    #[test]
    fn keys_go_down_once_and_up_once_by_control_id() {
        let mut session = bound_session();
        let down = || PortalEvent::Activated {
            session: SESSION.to_owned(),
            id: String::from("shortcut-1-g1"),
        };
        let key = |pressed| PortalStep::Key {
            control: String::from("shortcut-1"),
            pressed,
        };
        assert_eq!(session.handle(down()), [key(true)]);
        assert_eq!(session.handle(down()), [], "a repeat does nothing");
        assert_eq!(
            session.handle(PortalEvent::Activated {
                session: String::from("/another"),
                id: String::from("shortcut-2-g1"),
            }),
            [],
            "another session's key"
        );
        assert_eq!(
            session.handle(PortalEvent::Activated {
                session: SESSION.to_owned(),
                id: String::from("f13"),
            }),
            [],
            "an id this session didn't bind"
        );
        assert_eq!(session.held(), ["shortcut-1-g1"]);
        let up = PortalEvent::Deactivated {
            session: SESSION.to_owned(),
            id: String::from("shortcut-1-g1"),
        };
        assert_eq!(session.handle(up.clone()), [key(false)]);
        assert_eq!(session.handle(up), [], "a second release does nothing");
    }

    #[test]
    fn a_new_list_releases_held_keys_closes_the_bind_and_starts_again() {
        let mut session = bound_session();
        session.handle(PortalEvent::Activated {
            session: SESSION.to_owned(),
            id: String::from("shortcut-1-g1"),
        });
        assert_eq!(
            session.handle(PortalEvent::Wanted(wanted(&["shortcut-2"]))),
            [
                PortalStep::Key {
                    control: String::from("shortcut-1"),
                    pressed: false
                },
                PortalStep::CloseSession {
                    session: SESSION.to_owned()
                },
                PortalStep::CreateSession {
                    token: String::from("powerup_create_7_3"),
                    session_token: String::from("powerup_shortcuts_3"),
                },
                claims(&[("shortcut-2", ShortcutClaim::Pending)]),
            ]
        );
    }

    #[test]
    fn a_list_sent_while_the_dialog_is_open_cancels_it() {
        let mut session = ShortcutsSession::new(7);
        session.handle(PortalEvent::Wanted(wanted(&["shortcut-1"])));
        session.handle(created("powerup_create_7_1"));
        let steps = session.handle(PortalEvent::Wanted(wanted(&["shortcut-1", "shortcut-2"])));
        assert_eq!(
            steps[..3],
            [
                PortalStep::CloseRequest {
                    token: String::from("powerup_bind_7_2")
                },
                PortalStep::CloseSession {
                    session: SESSION.to_owned()
                },
                PortalStep::CreateSession {
                    token: String::from("powerup_create_7_3"),
                    session_token: String::from("powerup_shortcuts_3"),
                },
            ]
        );
        assert_eq!(
            session.handle(bound("powerup_bind_7_2", 0, &[])),
            [],
            "the cancelled bind's answer is stale"
        );
    }

    #[test]
    fn a_rename_alone_keeps_the_session_and_asks_nothing() {
        let mut session = bound_session();
        let mut renamed = wanted(&["shortcut-1", "shortcut-2"]);
        renamed[0].description = String::from("PowerUp: Talk");
        assert!(same_binding(
            &renamed,
            &wanted(&["shortcut-1", "shortcut-2"])
        ));
        assert_eq!(
            session.handle(PortalEvent::Wanted(renamed.clone())),
            [],
            "no session closed, no dialog shown again"
        );
        // The new name goes with the next bind that changes something.
        let mut more = renamed;
        more.extend(wanted(&["shortcut-3"]));
        let steps = session.handle(PortalEvent::Wanted(more.clone()));
        assert!(steps.contains(&PortalStep::CloseSession {
            session: SESSION.to_owned()
        }));
        let steps = session.handle(created("powerup_create_7_3"));
        assert_eq!(
            steps[0],
            PortalStep::BindShortcuts {
                token: String::from("powerup_bind_7_4"),
                session: SESSION.to_owned(),
                shortcuts: more,
            }
        );
        // A new chord is a new portal id and a new trigger: that rebinds.
        let mut moved = wanted(&["shortcut-1"]);
        moved[0].preferred_trigger = Some(String::from("CTRL+ALT+q"));
        assert!(!same_binding(&moved, &wanted(&["shortcut-1"])));
    }

    #[test]
    fn lists_sent_while_a_session_is_created_bind_only_the_newest() {
        let mut session = ShortcutsSession::new(7);
        session.handle(PortalEvent::Wanted(wanted(&["shortcut-1"])));
        assert_eq!(
            session.handle(PortalEvent::Wanted(wanted(&["shortcut-2"]))),
            [claims(&[("shortcut-2", ShortcutClaim::Pending)])],
            "no second session"
        );
        session.handle(PortalEvent::Wanted(wanted(&["shortcut-3"])));
        let steps = session.handle(created("powerup_create_7_1"));
        assert_eq!(
            steps[0],
            PortalStep::BindShortcuts {
                token: String::from("powerup_bind_7_2"),
                session: SESSION.to_owned(),
                shortcuts: wanted(&["shortcut-3"]),
            }
        );
        // Emptied before the session existed: it is closed at once.
        let mut session = ShortcutsSession::new(7);
        session.handle(PortalEvent::Wanted(wanted(&["shortcut-1"])));
        assert_eq!(
            session.handle(PortalEvent::Wanted(Vec::new())),
            [PortalStep::Claims(BTreeMap::new())]
        );
        assert_eq!(
            session.handle(created("powerup_create_7_1")),
            [PortalStep::CloseSession {
                session: SESSION.to_owned()
            }]
        );
    }

    #[test]
    fn a_declined_dialog_waits_for_ask_again() {
        let mut session = ShortcutsSession::new(7);
        session.handle(PortalEvent::Wanted(wanted(&["shortcut-1"])));
        session.handle(created("powerup_create_7_1"));
        assert_eq!(
            session.handle(bound("powerup_bind_7_2", 1, &[])),
            [
                PortalStep::CloseSession {
                    session: SESSION.to_owned()
                },
                claims(&[("shortcut-1", ShortcutClaim::Declined)]),
            ]
        );
        assert_eq!(
            session.handle(PortalEvent::Wanted(wanted(&["shortcut-1"]))),
            [],
            "the same list doesn't ask again by itself"
        );
        let steps = session.handle(PortalEvent::AskAgain);
        assert_eq!(
            steps[0],
            PortalStep::CreateSession {
                token: String::from("powerup_create_7_3"),
                session_token: String::from("powerup_shortcuts_3"),
            }
        );
        assert_eq!(
            session.handle(PortalEvent::AskAgain),
            [],
            "not while a session is being created"
        );
    }

    #[test]
    fn a_failure_reads_failed() {
        let mut session = ShortcutsSession::new(7);
        session.handle(PortalEvent::Wanted(wanted(&["shortcut-1"])));
        assert_eq!(
            session.handle(PortalEvent::CallFailed {
                token: String::from("powerup_create_7_1")
            }),
            [claims(&[("shortcut-1", ShortcutClaim::Failed)])]
        );
        let mut session = ShortcutsSession::new(7);
        session.handle(PortalEvent::Wanted(wanted(&["shortcut-1"])));
        session.handle(created("powerup_create_7_1"));
        assert_eq!(
            session.handle(bound("powerup_bind_7_2", 2, &[])),
            [
                PortalStep::CloseSession {
                    session: SESSION.to_owned()
                },
                claims(&[("shortcut-1", ShortcutClaim::Failed)]),
            ]
        );
        let mut session = ShortcutsSession::new(7);
        session.handle(PortalEvent::Wanted(wanted(&["shortcut-1"])));
        assert_eq!(
            session.handle(PortalEvent::Answered {
                token: String::from("powerup_create_7_1"),
                answer: PortalAnswer {
                    code: 0,
                    session_handle: None,
                    shortcuts: None,
                },
            }),
            [claims(&[("shortcut-1", ShortcutClaim::Failed)])],
            "no session handle"
        );
    }

    #[test]
    fn the_desktop_closing_the_session_releases_and_fails_every_shortcut() {
        let mut session = bound_session();
        session.handle(PortalEvent::Activated {
            session: SESSION.to_owned(),
            id: String::from("shortcut-2-g1"),
        });
        assert_eq!(
            session.handle(PortalEvent::SessionClosed {
                session: String::from("/another")
            }),
            []
        );
        assert_eq!(
            session.handle(PortalEvent::SessionClosed {
                session: SESSION.to_owned()
            }),
            [
                PortalStep::Key {
                    control: String::from("shortcut-2"),
                    pressed: false
                },
                claims(&[
                    ("shortcut-1", ShortcutClaim::Failed),
                    ("shortcut-2", ShortcutClaim::Failed)
                ]),
            ]
        );
        assert_eq!(
            session.handle(PortalEvent::Activated {
                session: SESSION.to_owned(),
                id: String::from("shortcut-1-g1"),
            }),
            [],
            "a closed session's keys"
        );
        assert_eq!(
            session.handle(PortalEvent::AskAgain)[0],
            PortalStep::CreateSession {
                token: String::from("powerup_create_7_3"),
                session_token: String::from("powerup_shortcuts_3"),
            }
        );
    }

    #[test]
    fn the_desktop_changing_a_trigger_updates_its_claim() {
        let mut session = bound_session();
        assert_eq!(
            session.handle(PortalEvent::ShortcutsChanged {
                session: SESSION.to_owned(),
                shortcuts: vec![
                    BoundShortcut {
                        id: String::from("shortcut-1-g1"),
                        trigger: Some(String::from("Ctrl+Alt+P")),
                    },
                    BoundShortcut {
                        id: String::from("shortcut-2-g1"),
                        trigger: Some(String::from("Super+K")),
                    },
                ],
            }),
            [claims(&[
                (
                    "shortcut-1",
                    ShortcutClaim::Desktop {
                        trigger: String::from("Ctrl+Alt+P")
                    }
                ),
                (
                    "shortcut-2",
                    ShortcutClaim::Desktop {
                        trigger: String::from("Super+K")
                    }
                ),
            ])]
        );
    }

    #[test]
    fn stop_releases_closes_and_forgets() {
        let mut session = bound_session();
        session.handle(PortalEvent::Activated {
            session: SESSION.to_owned(),
            id: String::from("shortcut-1-g1"),
        });
        assert_eq!(
            session.handle(PortalEvent::Stop),
            [
                PortalStep::Key {
                    control: String::from("shortcut-1"),
                    pressed: false
                },
                PortalStep::CloseSession {
                    session: SESSION.to_owned()
                },
            ]
        );
        assert_eq!(session.handle(PortalEvent::Stop), [], "twice is once");
        // An empty list closes the session too, and reports no claims.
        let mut session = bound_session();
        assert_eq!(
            session.handle(PortalEvent::Wanted(Vec::new())),
            [
                PortalStep::CloseSession {
                    session: SESSION.to_owned()
                },
                PortalStep::Claims(BTreeMap::new()),
            ]
        );
    }
}
