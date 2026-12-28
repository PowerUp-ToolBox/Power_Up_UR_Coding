//! The capability probe (#177, DESIGN v2.43, ADR 0009): which way PowerUp
//! types into other apps, hears the F13–F24 keys and takes the media keys
//! on this Linux session, and what it tells the person. Pure: the session's environment and the
//! portals it offers in, the paths and the message out.
//!
//! - X11 gives them outright: XTEST typing and key grabs, the media keys'
//!   included.
//! - Wayland gives them only through the desktop's portals: the Remote
//!   Desktop portal for typing (a consent prompt), the Global Shortcuts
//!   portal for the keys.
//! - Without the Remote Desktop portal (Sway and other wlroots desktops),
//!   typing is unsupported, said plainly, and cmux is the way. uinput is a
//!   fallback only after its own consent, never the default.
//! - Wayland never gives the media keys: the portal can't take only the
//!   mapped ones (DESIGN v2.62 C).
//! - cmux needs no typing at all, so it is preferred whenever it is there.

use serde::{Deserialize, Serialize};

/// The kind of graphical session.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum SessionType {
    X11,
    Wayland,
    /// No display: a text console, SSH, or an environment that says
    /// nothing.
    Unknown,
}

/// The desktop, for the message only: what the session offers comes from
/// its portals, not its name.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Desktop {
    Gnome,
    Kde,
    /// Sway, river, Wayfire, labwc, Hyprland and the like.
    Wlroots,
    Other,
}

/// What the probe is given: the session's environment variables and what
/// was found on the session bus and the machine.
#[derive(Debug, Clone, Default, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct Session {
    /// `XDG_SESSION_TYPE`.
    #[serde(default)]
    pub xdg_session_type: Option<String>,
    /// `XDG_CURRENT_DESKTOP`, a colon-separated list.
    #[serde(default)]
    pub xdg_current_desktop: Option<String>,
    /// `WAYLAND_DISPLAY`.
    #[serde(default)]
    pub wayland_display: Option<String>,
    /// `DISPLAY`.
    #[serde(default)]
    pub display: Option<String>,
    /// The desktop portal offers `org.freedesktop.portal.RemoteDesktop`.
    #[serde(default)]
    pub remote_desktop_portal: bool,
    /// The desktop portal offers `org.freedesktop.portal.GlobalShortcuts`.
    #[serde(default)]
    pub global_shortcuts_portal: bool,
    /// The person turned on the uinput fallback (its own consent).
    #[serde(default)]
    pub uinput_consented: bool,
    /// `/dev/uinput` can be opened for writing.
    #[serde(default)]
    pub uinput_writable: bool,
    /// `cmux` is on the PATH.
    #[serde(default)]
    pub cmux: bool,
}

impl Session {
    /// The session read from this process's environment, with what the
    /// caller found on the bus and the machine.
    pub fn from_env(get: impl Fn(&str) -> Option<String>) -> Session {
        Session {
            xdg_session_type: get("XDG_SESSION_TYPE"),
            xdg_current_desktop: get("XDG_CURRENT_DESKTOP"),
            wayland_display: get("WAYLAND_DISPLAY"),
            display: get("DISPLAY"),
            ..Session::default()
        }
    }
}

/// How remote mode types into other apps here.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub enum TypingPath {
    /// X11's XTEST extension.
    Xtest,
    /// The Remote Desktop portal, after the desktop's consent prompt.
    Portal,
    /// A virtual keyboard through `/dev/uinput`, after PowerUp's own
    /// consent.
    Uinput,
    /// Not possible here: cmux is the way.
    Unsupported,
}

/// How the keyboard profile's F13–F24 keys are heard here.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub enum KeysPath {
    /// X11 key grabs.
    X11Grabs,
    /// The Global Shortcuts portal.
    Portal,
    /// Not here: Settings → Devices says so.
    Unavailable,
}

/// Whether the media keys (play/pause, track and volume) can be taken
/// here (DESIGN v2.62 C). A mapped one is grabbed and the rest keep their
/// normal job, so this needs a way to take one key at a time.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub enum MediaKeysPath {
    /// X11 key grabs on the XF86Audio keysyms.
    X11Grabs,
    /// Not here: Wayland (the Global Shortcuts portal binds one fixed list
    /// a session and the desktop picks the triggers) or no display.
    Unavailable,
}

/// The probe's answer.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Capabilities {
    pub session_type: SessionType,
    pub desktop: Desktop,
    pub typing: TypingPath,
    pub keys: KeysPath,
    /// How the media keys are taken here.
    pub media_keys: MediaKeysPath,
    /// cmux is there, so remote mode should drive it rather than type.
    pub prefer_cmux: bool,
    /// The uinput fallback may be offered (behind its own consent).
    pub offer_uinput: bool,
    /// What Settings → Where Input Goes tells the person.
    pub message: String,
}

/// The session's kind. `XDG_SESSION_TYPE` decides when it names one;
/// otherwise a Wayland display, then an X display (`startx` from a console
/// leaves `XDG_SESSION_TYPE=tty` with `DISPLAY` set).
pub fn session_type(session: &Session) -> SessionType {
    let named = session
        .xdg_session_type
        .as_deref()
        .map(str::to_ascii_lowercase);
    let present = |value: &Option<String>| value.as_deref().is_some_and(|v| !v.trim().is_empty());
    match named.as_deref() {
        Some("wayland") => SessionType::Wayland,
        Some("x11") => SessionType::X11,
        _ if present(&session.wayland_display) => SessionType::Wayland,
        _ if present(&session.display) => SessionType::X11,
        _ => SessionType::Unknown,
    }
}

/// The desktop named first in `XDG_CURRENT_DESKTOP` that PowerUp knows
/// (`ubuntu:GNOME` is GNOME).
pub fn desktop(session: &Session) -> Desktop {
    const WLROOTS: [&str; 7] = [
        "sway", "river", "wayfire", "labwc", "hyprland", "dwl", "cage",
    ];
    let names = session.xdg_current_desktop.as_deref().unwrap_or_default();
    names
        .split(':')
        .map(|name| name.trim().to_ascii_lowercase())
        .find_map(|name| match name.as_str() {
            "gnome" | "gnome-classic" | "gnome-flashback" => Some(Desktop::Gnome),
            "kde" | "plasma" => Some(Desktop::Kde),
            name if WLROOTS.contains(&name) => Some(Desktop::Wlroots),
            _ => None,
        })
        .unwrap_or(Desktop::Other)
}

/// The paths this session allows, and what to tell the person.
pub fn probe(session: &Session) -> Capabilities {
    let session_type = session_type(session);
    let desktop = desktop(session);
    let cmux = session.cmux;
    let (typing, keys, offer_uinput) = match session_type {
        SessionType::X11 => (TypingPath::Xtest, KeysPath::X11Grabs, false),
        SessionType::Wayland => {
            let keys = if session.global_shortcuts_portal {
                KeysPath::Portal
            } else {
                KeysPath::Unavailable
            };
            if session.remote_desktop_portal {
                (TypingPath::Portal, keys, false)
            } else if session.uinput_consented && session.uinput_writable {
                (TypingPath::Uinput, keys, true)
            } else {
                (TypingPath::Unsupported, keys, true)
            }
        }
        SessionType::Unknown => (TypingPath::Unsupported, KeysPath::Unavailable, false),
    };
    let use_cmux = if cmux {
        "cmux is installed, so PowerUp drives it directly: no typing needed."
    } else {
        "cmux works everywhere: PowerUp drives it directly, with no typing needed."
    };
    let typing_text = match typing {
        TypingPath::Xtest => String::from("PowerUp can type into other apps on this X11 desktop."),
        TypingPath::Portal => String::from(
            "PowerUp can type into other apps after you allow it: your desktop asks once each session (Remote Desktop).",
        ),
        TypingPath::Uinput => String::from(
            "PowerUp types into other apps through its virtual keyboard (uinput), as you allowed.",
        ),
        TypingPath::Unsupported if session_type == SessionType::Unknown => format!(
            "No desktop session was found (no X11 or Wayland display), so PowerUp can't type into other apps. {use_cmux}"
        ),
        TypingPath::Unsupported if session.uinput_consented => format!(
            "PowerUp can't open /dev/uinput for its virtual keyboard. Add the udev rule from the Linux guide, then log out and back in. {use_cmux}"
        ),
        TypingPath::Unsupported => format!(
            "This desktop doesn't let apps type into other windows, so PowerUp can't type here. {use_cmux}"
        ),
    };
    let media_keys = if session_type == SessionType::X11 {
        MediaKeysPath::X11Grabs
    } else {
        MediaKeysPath::Unavailable
    };
    // Only Wayland needs a word on the keys: X11 grabs them outright, and
    // with no session there is nothing to grab.
    let keys_text = match (session_type, keys) {
        (SessionType::Wayland, KeysPath::Portal) => {
            " The F13–F24 keys go through your desktop's shortcut settings."
        }
        (SessionType::Wayland, _) => " The F13–F24 keys aren't available on this desktop.",
        _ => "",
    };
    Capabilities {
        session_type,
        desktop,
        typing,
        keys,
        media_keys,
        prefer_cmux: cmux,
        offer_uinput,
        message: format!("{typing_text}{keys_text}"),
    }
}

/// Whether `program` is on the `PATH`.
fn on_path(program: &str) -> bool {
    std::env::var_os("PATH")
        .is_some_and(|paths| std::env::split_paths(&paths).any(|dir| dir.join(program).is_file()))
}

/// Whether `/dev/uinput` can be opened for writing (Linux; elsewhere no).
pub fn uinput_writable() -> bool {
    cfg!(target_os = "linux")
        && std::fs::OpenOptions::new()
            .write(true)
            .open("/dev/uinput")
            .is_ok()
}

/// This session as it is now: the environment, the portals on the session
/// bus, the uinput consent and access, and cmux. The portal lookup is a
/// D-Bus round trip, so call it off the UI's lock.
pub fn detect(uinput_consented: bool) -> Session {
    let mut session = Session::from_env(|name| std::env::var(name).ok());
    if session_type(&session) == SessionType::Wayland {
        let (remote_desktop, global_shortcuts) = crate::portal::portals_available();
        session.remote_desktop_portal = remote_desktop;
        session.global_shortcuts_portal = global_shortcuts;
    }
    session.uinput_consented = uinput_consented;
    session.uinput_writable = uinput_writable();
    session.cmux = on_path("cmux");
    session
}
