//! What the Linux adapters keep between runs (#180, DESIGN v2.46), in
//! `linux.json` beside the config: the person's consent to the uinput
//! virtual keyboard (off until they turn it on) and the Remote Desktop
//! portal's restore token, so the desktop asks once rather than each run.
//! The core's config schema is not widened for them.

use std::path::Path;

use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct LinuxPrefs {
    /// The person turned the uinput virtual keyboard on, after its consent
    /// text. Off by default.
    pub uinput_consented: bool,
    /// The Remote Desktop portal's `restore_token` from the last session.
    pub remote_desktop_restore_token: Option<String>,
}

impl LinuxPrefs {
    /// The prefs at `path`; the defaults when it is missing or unreadable.
    pub fn load(path: &Path) -> LinuxPrefs {
        std::fs::read(path)
            .ok()
            .and_then(|bytes| serde_json::from_slice(&bytes).ok())
            .unwrap_or_default()
    }

    pub fn save(&self, path: &Path) -> std::io::Result<()> {
        if let Some(folder) = path.parent() {
            std::fs::create_dir_all(folder)?;
        }
        let bytes = serde_json::to_vec_pretty(self).map_err(std::io::Error::other)?;
        let temporary = path.with_extension("tmp");
        std::fs::write(&temporary, bytes)?;
        std::fs::rename(&temporary, path)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn prefs_round_trip_and_default_to_off() {
        let dir = std::env::temp_dir().join(format!("powerup-prefs-{}", std::process::id()));
        let path = dir.join("linux.json");
        assert_eq!(LinuxPrefs::load(&path), LinuxPrefs::default());
        assert!(
            !LinuxPrefs::default().uinput_consented,
            "off until turned on"
        );
        let prefs = LinuxPrefs {
            uinput_consented: true,
            remote_desktop_restore_token: Some(String::from("token")),
        };
        prefs.save(&path).unwrap_or_else(|e| panic!("{e}"));
        assert_eq!(LinuxPrefs::load(&path), prefs);
        std::fs::write(&path, b"{not json").unwrap_or_else(|e| panic!("{e}"));
        assert_eq!(
            LinuxPrefs::load(&path),
            LinuxPrefs::default(),
            "unreadable reads as off"
        );
        let _ = std::fs::remove_dir_all(&dir);
    }
}
