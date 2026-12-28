//! Settings → Devices' Open Bluetooth Settings on Linux (DESIGN v2.53).
//! There is no one way to open a desktop's Bluetooth panel, so PowerUp
//! tries the panels it knows, the session's own desktop first:
//! GNOME's Settings, KDE's System Settings, COSMIC's Settings, then
//! blueman. When none is installed the button is off and the window
//! points at the desktop's settings or `bluetoothctl`.
//!
//! It also holds the desktop's opener for a folder or a link (DESIGN
//! v2.60 E): `xdg-open`, else `gio open`.
//!
//! The choices are pure and tested on every OS; only `open_settings` and
//! `open_target` start a program.

use std::ffi::{OsStr, OsString};

use powerup_core::platform::{PlatformError, PlatformResult};

/// The panels PowerUp knows: (program, arguments), in the order tried
/// when the desktop says nothing.
const PANELS: [(&str, &[&str]); 4] = [
    ("gnome-control-center", &["bluetooth"]),
    ("systemsettings", &["kcm_bluetooth"]),
    ("cosmic-settings", &["bluetooth"]),
    ("blueman-manager", &[]),
];

/// The index in [`PANELS`] of the desktop's own panel, by the session's
/// `XDG_CURRENT_DESKTOP` (a colon-separated list, `ubuntu:GNOME`).
fn own_panel(desktop: &str) -> Option<usize> {
    desktop
        .split(':')
        .map(|name| name.trim().to_ascii_lowercase())
        .find_map(|name| match name.as_str() {
            "gnome" | "unity" | "ubuntu" | "pop" => Some(0),
            "kde" => Some(1),
            "cosmic" => Some(2),
            _ => None,
        })
}

/// The command that opens Bluetooth settings on this desktop: its own
/// panel first, then the others, the first one `on_path` finds. `None`
/// when none is installed.
pub fn settings_command(
    desktop: &str,
    on_path: impl Fn(&str) -> bool,
) -> Option<(String, Vec<String>)> {
    let mut order: Vec<usize> = (0..PANELS.len()).collect();
    if let Some(first) = own_panel(desktop) {
        order.retain(|index| *index != first);
        order.insert(0, first);
    }
    order
        .into_iter()
        .filter_map(|index| PANELS.get(index))
        .find(|(program, _)| on_path(program))
        .map(|(program, arguments)| {
            (
                (*program).to_owned(),
                arguments
                    .iter()
                    .map(|argument| (*argument).to_owned())
                    .collect(),
            )
        })
}

/// The command for this session, found on the `PATH`.
pub fn session_command() -> Option<(String, Vec<String>)> {
    let desktop = std::env::var("XDG_CURRENT_DESKTOP").unwrap_or_default();
    settings_command(&desktop, |program| crate::capture::find(program).is_some())
}

/// Opens this desktop's Bluetooth settings. The panel runs on its own; it
/// is reaped on a thread so it never lingers as a zombie. A failure holds
/// only the system's words: the runtime adds what failed.
pub fn open_settings() -> PlatformResult<()> {
    let (program, arguments) = session_command().ok_or_else(|| {
        PlatformError::Unsupported(String::from(
            "a Bluetooth settings panel (GNOME, KDE, COSMIC or blueman)",
        ))
    })?;
    let mut child = std::process::Command::new(&program)
        .args(&arguments)
        .stdin(std::process::Stdio::null())
        .stdout(std::process::Stdio::null())
        .stderr(std::process::Stdio::null())
        .spawn()
        .map_err(|error| PlatformError::Failed(error.to_string()))?;
    std::thread::spawn(move || {
        let _ = child.wait();
    });
    Ok(())
}

/// The command that opens a folder or a link with the person's default
/// app: `xdg-open <target>`, else `gio open <target>`, the first one
/// `on_path` finds. `None` when neither is installed.
pub fn open_command(
    target: &OsStr,
    on_path: impl Fn(&str) -> bool,
) -> Option<(String, Vec<OsString>)> {
    if on_path("xdg-open") {
        Some((String::from("xdg-open"), vec![target.to_owned()]))
    } else if on_path("gio") {
        Some((
            String::from("gio"),
            vec![OsString::from("open"), target.to_owned()],
        ))
    } else {
        None
    }
}

/// Whether this system has an opener on the `PATH`.
pub fn can_open() -> bool {
    open_command(OsStr::new("."), |program| {
        crate::capture::find(program).is_some()
    })
    .is_some()
}

/// Opens a folder or a link with the person's default app. The opener
/// runs on its own and is reaped on a thread, as [`open_settings`] does. A
/// failure holds only the system's words: the runtime adds what failed.
pub fn open_target(target: &OsStr) -> PlatformResult<()> {
    let (program, arguments) =
        open_command(target, |program| crate::capture::find(program).is_some()).ok_or_else(
            || PlatformError::Unsupported(String::from("xdg-open or gio (to open files)")),
        )?;
    let mut child = std::process::Command::new(&program)
        .args(&arguments)
        .stdin(std::process::Stdio::null())
        .stdout(std::process::Stdio::null())
        .stderr(std::process::Stdio::null())
        .spawn()
        .map_err(|error| PlatformError::Failed(error.to_string()))?;
    std::thread::spawn(move || {
        let _ = child.wait();
    });
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn all(_: &str) -> bool {
        true
    }

    fn command(program: &str, arguments: &[&str]) -> Option<(String, Vec<String>)> {
        Some((
            program.to_owned(),
            arguments.iter().map(|a| (*a).to_owned()).collect(),
        ))
    }

    #[test]
    fn the_desktops_own_panel_comes_first() {
        assert_eq!(
            settings_command("KDE", all),
            command("systemsettings", &["kcm_bluetooth"])
        );
        assert_eq!(
            settings_command("ubuntu:GNOME", all),
            command("gnome-control-center", &["bluetooth"])
        );
        assert_eq!(
            settings_command("COSMIC", all),
            command("cosmic-settings", &["bluetooth"])
        );
        assert_eq!(
            settings_command("", all),
            command("gnome-control-center", &["bluetooth"]),
            "no desktop named: GNOME's first"
        );
    }

    #[test]
    fn an_unknown_desktop_takes_the_first_panel_installed() {
        assert_eq!(
            settings_command("XFCE", |program| program == "blueman-manager"),
            command("blueman-manager", &[])
        );
        assert_eq!(
            settings_command("KDE", |program| program == "gnome-control-center"),
            command("gnome-control-center", &["bluetooth"]),
            "the desktop's own panel isn't installed: the next one"
        );
    }

    #[test]
    fn nothing_installed_is_none() {
        assert_eq!(settings_command("GNOME", |_| false), None);
    }

    #[test]
    fn a_target_opens_with_xdg_open_else_gio() {
        let folder = OsStr::new("/home/me/.config/PowerUp/Profiles");
        assert_eq!(
            open_command(folder, all),
            Some((String::from("xdg-open"), vec![folder.to_owned()]))
        );
        assert_eq!(
            open_command(folder, |program| program == "gio"),
            Some((
                String::from("gio"),
                vec![OsString::from("open"), folder.to_owned()]
            ))
        );
        assert_eq!(open_command(folder, |_| false), None);
    }
}
