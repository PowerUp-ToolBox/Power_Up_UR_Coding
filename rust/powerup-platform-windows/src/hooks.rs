//! The Windows hook installer host (#167, DESIGN v2.33): Claude Code's
//! settings file and the relay's configuration. The merge is the core's
//! (`hooks::register_edit`); this file reads and writes, backing the
//! settings up first as macOS does.
//!
//! Every path is injectable, so tests never see the real
//! `%USERPROFILE%\.claude\settings.json`.

use std::io;
use std::path::{Path, PathBuf};

use powerup_core::hooks::{
    register_edit, registration_state, relay_config_body, unregister_edit, InstallState,
    Registration, SettingsEdit,
};
use powerup_core::platform::{HookInstallerHost, PlatformError, PlatformResult};

/// Claude Code's user settings on this machine.
pub fn real_settings_path() -> PathBuf {
    let home = std::env::var_os("USERPROFILE")
        .or_else(|| std::env::var_os("HOME"))
        .map(PathBuf::from)
        .unwrap_or_default();
    home.join(".claude").join("settings.json")
}

/// Settings, relay configuration and the program the hooks run.
#[derive(Debug, Clone)]
pub struct WindowsHookHost {
    pub settings: PathBuf,
    pub relay_config: PathBuf,
    pub program: PathBuf,
}

impl Default for WindowsHookHost {
    fn default() -> Self {
        WindowsHookHost {
            settings: real_settings_path(),
            relay_config: crate::hook_relay::default_config_path(),
            program: std::env::current_exe().unwrap_or_default(),
        }
    }
}

fn failed(what: &str, path: &Path, error: io::Error) -> PlatformError {
    PlatformError::Failed(format!("Couldn't {what} {}: {error}", path.display()))
}

/// Writes through a temporary file beside the target, then renames it over.
fn write_atomically(path: &Path, bytes: &[u8]) -> io::Result<()> {
    if let Some(folder) = path.parent() {
        std::fs::create_dir_all(folder)?;
    }
    let temporary = path.with_extension("powerup-write");
    std::fs::write(&temporary, bytes)?;
    std::fs::rename(&temporary, path)
}

/// Copies the file to `<name>.powerup-backup-N`, the lowest free N; best
/// effort, as on macOS.
fn back_up(path: &Path) {
    if !path.exists() {
        return;
    }
    let name = path
        .file_name()
        .map(|name| name.to_string_lossy().into_owned())
        .unwrap_or_default();
    for counter in 1..=999 {
        let candidate = path.with_file_name(format!("{name}.powerup-backup-{counter}"));
        if !candidate.exists() {
            let _ = std::fs::copy(path, candidate);
            return;
        }
    }
}

/// The core's compact JSON, indented two spaces, string by string, so no
/// number or escape is ever re-spelled.
pub fn indent_json(compact: &str) -> String {
    let mut out = String::with_capacity(compact.len() * 2);
    let mut depth = 0usize;
    let mut in_string = false;
    let mut escaped = false;
    let mut characters = compact.chars().peekable();
    let newline = |out: &mut String, depth: usize| {
        out.push('\n');
        out.push_str(&"  ".repeat(depth));
    };
    while let Some(character) = characters.next() {
        if in_string {
            out.push(character);
            match (escaped, character) {
                (true, _) => escaped = false,
                (false, '\\') => escaped = true,
                (false, '"') => in_string = false,
                _ => {}
            }
            continue;
        }
        match character {
            '"' => {
                in_string = true;
                out.push(character);
            }
            '{' | '[' => {
                out.push(character);
                let closing = if character == '{' { '}' } else { ']' };
                if characters.peek() == Some(&closing) {
                    out.push(closing);
                    characters.next();
                } else {
                    depth += 1;
                    newline(&mut out, depth);
                }
            }
            '}' | ']' => {
                depth = depth.saturating_sub(1);
                newline(&mut out, depth);
                out.push(character);
            }
            ',' => {
                out.push(character);
                newline(&mut out, depth);
            }
            ':' => out.push_str(": "),
            other => out.push(other),
        }
    }
    out.push('\n');
    out
}

impl WindowsHookHost {
    /// The registration for this program, or a friendly error for a path
    /// the shells would mangle.
    pub fn registration(&self) -> PlatformResult<Registration> {
        Registration::relay(&self.program.to_string_lossy()).ok_or_else(|| {
            PlatformError::Failed(format!(
                "PowerUp's folder {} has a character Claude Code's shell would change ($, %, !, a backtick or a quote). Move PowerUp somewhere without one.",
                self.program.display()
            ))
        })
    }

    /// The hooks' state for the port and token the listener uses now.
    pub fn state(&self, port: u16, token: &str) -> PlatformResult<InstallState> {
        let registration = self.registration()?;
        let settings = self.read_settings()?;
        let config = std::fs::read(&self.relay_config).ok();
        Ok(registration_state(
            settings.as_deref(),
            &registration,
            config.as_deref(),
            &relay_config_body(i64::from(port), token),
        ))
    }

    fn apply(&mut self, edit: SettingsEdit) -> PlatformResult<()> {
        match edit {
            SettingsEdit::Unchanged => Ok(()),
            SettingsEdit::Write { json } => {
                back_up(&self.settings);
                self.write_settings(indent_json(&json).as_bytes())
            }
            SettingsEdit::Refused(refusal) => Err(PlatformError::Failed(format!(
                "{} was left as it is: {refusal:?}",
                self.settings.display()
            ))),
        }
    }

    /// Writes the relay configuration, then merges the hooks in.
    pub fn install(&mut self, port: u16, token: &str) -> PlatformResult<()> {
        let registration = self.registration()?;
        write_atomically(
            &self.relay_config,
            relay_config_body(i64::from(port), token).as_bytes(),
        )
        .map_err(|error| failed("write", &self.relay_config, error))?;
        let settings = self.read_settings()?;
        let edit = register_edit(settings.as_deref(), &registration)
            .map_err(|error| PlatformError::Failed(format!("{error:?}")))?;
        self.apply(edit)
    }

    /// Removes PowerUp's hooks (only those) and the relay configuration.
    pub fn uninstall(&mut self) -> PlatformResult<()> {
        let registration = self.registration()?;
        let settings = self.read_settings()?;
        let edit = unregister_edit(settings.as_deref(), &registration)
            .map_err(|error| PlatformError::Failed(format!("{error:?}")))?;
        self.apply(edit)?;
        let _ = std::fs::remove_file(&self.relay_config);
        Ok(())
    }
}

impl HookInstallerHost for WindowsHookHost {
    fn settings_path(&self) -> PathBuf {
        self.settings.clone()
    }

    fn read_settings(&self) -> PlatformResult<Option<Vec<u8>>> {
        match std::fs::read(&self.settings) {
            Ok(bytes) => Ok(Some(bytes)),
            Err(error) if error.kind() == io::ErrorKind::NotFound => Ok(None),
            Err(error) => Err(failed("read", &self.settings, error)),
        }
    }

    fn write_settings(&mut self, bytes: &[u8]) -> PlatformResult<()> {
        write_atomically(&self.settings, bytes)
            .map_err(|error| failed("write", &self.settings, error))
    }

    fn relay_command(&self) -> String {
        self.registration()
            .map(|registration| registration.command)
            .unwrap_or_default()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn indenting_keeps_strings_and_numbers_as_written() {
        let compact = r#"{"a":[1.50,{"b":"x, {y}: \"z\""}],"e":{},"f":[]}"#;
        let pretty = indent_json(compact);
        assert_eq!(
            pretty,
            "{\n  \"a\": [\n    1.50,\n    {\n      \"b\": \"x, {y}: \\\"z\\\"\"\n    }\n  ],\n  \"e\": {},\n  \"f\": []\n}\n"
        );
        let reparsed: serde_json::Value = serde_json::from_str(&pretty).unwrap_or_default();
        assert_eq!(
            reparsed,
            serde_json::from_str::<serde_json::Value>(compact).unwrap_or_default()
        );
    }
}
