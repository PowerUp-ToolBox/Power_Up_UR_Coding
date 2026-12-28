//! The hook installer host (#167, DESIGN v2.33, v2.58): Claude Code's
//! settings file and the relay's configuration, on Windows and (since
//! #266) Linux. The merge is the core's (`hooks::register_edit`); this
//! file reads and writes, backing the settings up first as macOS does.
//!
//! Every path is injectable, so tests never see the real
//! `%USERPROFILE%\.claude\settings.json` or `~/.claude/settings.json`.

use std::io::{self, Write};
use std::path::{Path, PathBuf};

use powerup_core::hooks::{
    is_registered, register_edit, registration_state, relay_config_body, unregister_edit,
    InstallState, Registration, SettingsEdit, SettingsRefusal,
};
use powerup_core::platform::{HookInstallerHost, PlatformError, PlatformResult};

/// Claude Code's user settings on this machine, in its home folder. A
/// Claude Code settings folder the person chose replaces it (DESIGN v2.71);
/// `CLAUDE_CONFIG_DIR` never does.
pub fn real_settings_path() -> PathBuf {
    let home = std::env::var_os("USERPROFILE")
        .or_else(|| std::env::var_os("HOME"))
        .map(PathBuf::from)
        .unwrap_or_default();
    home.join(".claude").join("settings.json")
}

/// The name of the file beside the relay configuration that records the
/// hook command last registered (DESIGN v2.58 A).
pub const COMMAND_RECORD_NAME: &str = "hook-command.txt";

/// The name of the file beside the command record that lists the
/// settings files PowerUp installed its hooks into, one path per line
/// (DESIGN v2.71 D). A record named otherwise (`hook-command-dev.txt`) has
/// its own list (`hook-settings-dev.txt`).
pub const SETTINGS_RECORD_NAME: &str = "hook-settings.txt";

/// Settings, relay configuration, the program the hooks run, and the
/// record of the command last registered.
#[derive(Debug, Clone)]
pub struct WindowsHookHost {
    pub settings: PathBuf,
    pub relay_config: PathBuf,
    pub program: PathBuf,
    /// The hook command the last Install registered. A program that moved
    /// since (an unzipped folder, an AppImage) reads its old entries as
    /// PowerUp's: Settings says out of date, Install replaces them and
    /// Remove takes them out (DESIGN v2.58 A).
    pub command_record: PathBuf,
}

impl Default for WindowsHookHost {
    fn default() -> Self {
        let relay_config = crate::hook_relay::default_config_path();
        WindowsHookHost {
            settings: real_settings_path(),
            command_record: relay_config.with_file_name(COMMAND_RECORD_NAME),
            relay_config,
            program: std::env::current_exe().unwrap_or_default(),
        }
    }
}

/// A Windows path without the verbatim prefix `canonicalize` and some
/// launchers add: `\\?\C:\x` is `C:\x`, `\\?\UNC\srv\share` is
/// `\\srv\share`. Anything else is returned as it is. Neither Git Bash
/// nor `cmd` runs a command spelled `"//?/C:/…"`.
pub fn strip_verbatim(path: &Path) -> PathBuf {
    let text = path.to_string_lossy();
    if let Some(rest) = text.strip_prefix(r"\\?\UNC\") {
        return PathBuf::from(format!(r"\\{rest}"));
    }
    match text.strip_prefix(r"\\?\") {
        Some(rest) => PathBuf::from(rest),
        None => path.to_path_buf(),
    }
}

fn failed(what: &str, path: &Path, error: io::Error) -> PlatformError {
    PlatformError::Failed(format!("Couldn't {what} {}: {error}", path.display()))
}

/// How a written file's permissions are set.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Access {
    /// Only this user may read it (unix 0600): the relay configuration
    /// holds the listener token.
    Private,
    /// As the file it replaces was; a new file is private.
    AsBefore,
}

/// The file a write lands on: a symlinked settings file (dotfiles kept
/// with stow or chezmoi) is written through to its target, so the link
/// stays a link.
fn write_target(path: &Path) -> PathBuf {
    let is_link = std::fs::symlink_metadata(path)
        .map(|metadata| metadata.file_type().is_symlink())
        .unwrap_or(false);
    if !is_link {
        return path.to_path_buf();
    }
    if let Ok(resolved) = std::fs::canonicalize(path) {
        return resolved;
    }
    // A dangling link: its target, relative to the link's folder.
    match std::fs::read_link(path) {
        Ok(target) if target.is_absolute() => target,
        Ok(target) => path
            .parent()
            .map_or_else(|| target.clone(), |folder| folder.join(&target)),
        Err(_) => path.to_path_buf(),
    }
}

/// Writes through a temporary file beside the target, then renames it
/// over (a symlink's target, so the link stays).
fn write_atomically(path: &Path, bytes: &[u8], access: Access) -> io::Result<()> {
    let path = write_target(path);
    if let Some(folder) = path.parent() {
        std::fs::create_dir_all(folder)?;
    }
    let before = std::fs::metadata(&path)
        .ok()
        .map(|metadata| metadata.permissions());
    let temporary = path.with_extension("powerup-write");
    let _ = std::fs::remove_file(&temporary);
    let mut options = std::fs::OpenOptions::new();
    options.write(true).create_new(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt;
        options.mode(0o600);
    }
    let written = options.open(&temporary).and_then(|mut file| {
        file.write_all(bytes)?;
        file.sync_all()
    });
    if let Err(error) = written {
        let _ = std::fs::remove_file(&temporary);
        return Err(error);
    }
    // Windows' only permission is read-only, which would make the rename
    // fail; the original's mode is a unix matter.
    #[cfg(unix)]
    if let (Access::AsBefore, Some(before)) = (access, before) {
        std::fs::set_permissions(&temporary, before)?;
    }
    #[cfg(not(unix))]
    let _ = (access, before);
    std::fs::rename(&temporary, &path).inspect_err(|_| {
        let _ = std::fs::remove_file(&temporary);
    })
}

/// A refused edit in the person's words.
fn refusal_text(settings: &Path, refusal: &SettingsRefusal) -> String {
    let why = match refusal {
        SettingsRefusal::InvalidJson => String::from("it isn't a JSON object PowerUp can read"),
        SettingsRefusal::HooksNotAnObject => String::from("its \"hooks\" value isn't an object"),
        SettingsRefusal::EventNotAnArray { event } => {
            format!("its \"{event}\" hooks aren't a list")
        }
    };
    format!(
        "{} was left as it is: {why}. Fix the file, then try again.",
        settings.display()
    )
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

/// The same file, however it was spelled: equal paths, or paths that
/// both resolve to one file.
pub fn same_file(a: &Path, b: &Path) -> bool {
    a == b
        || matches!(
            (std::fs::canonicalize(a), std::fs::canonicalize(b)),
            (Ok(a), Ok(b)) if a == b
        )
}

fn read_settings_at(settings: &Path) -> PlatformResult<Option<Vec<u8>>> {
    match std::fs::read(settings) {
        Ok(bytes) => Ok(Some(bytes)),
        Err(error) if error.kind() == io::ErrorKind::NotFound => Ok(None),
        Err(error) => Err(failed("read", settings, error)),
    }
}

/// Carries out the core's edit on `settings`: a numbered backup first,
/// then the atomic write (a symlink's target, so the link stays).
fn apply_at(settings: &Path, edit: SettingsEdit) -> PlatformResult<()> {
    match edit {
        SettingsEdit::Unchanged => Ok(()),
        SettingsEdit::Write { json } => {
            back_up(settings);
            write_atomically(settings, indent_json(&json).as_bytes(), Access::AsBefore)
                .map_err(|error| failed("write", settings, error))
        }
        SettingsEdit::Refused(refusal) => {
            Err(PlatformError::Failed(refusal_text(settings, &refusal)))
        }
    }
}

impl WindowsHookHost {
    /// The list of settings files Install wrote, beside the command record.
    pub fn settings_record(&self) -> PathBuf {
        // `hook-command-dev.txt` gives `hook-settings-dev.txt`; a name
        // without "command" gets the default name, never its own.
        let name = self
            .command_record
            .file_name()
            .map(|name| name.to_string_lossy().into_owned())
            .map(|name| (name.replace("command", "settings"), name))
            .filter(|(settings, command)| settings != command)
            .map_or_else(
                || String::from(SETTINGS_RECORD_NAME),
                |(settings, _)| settings,
            );
        self.command_record.with_file_name(name)
    }

    /// The settings files PowerUp installed its hooks into and hasn't
    /// removed them from since, in the order they were first installed.
    pub fn recorded_settings(&self) -> Vec<PathBuf> {
        let Ok(text) = std::fs::read_to_string(self.settings_record()) else {
            return Vec::new();
        };
        let mut paths: Vec<PathBuf> = Vec::new();
        for line in text.lines().map(str::trim).filter(|line| !line.is_empty()) {
            let path = PathBuf::from(line);
            if path.is_absolute() && !paths.iter().any(|known| same_file(known, &path)) {
                paths.push(path);
            }
        }
        paths
    }

    fn write_settings_record(&self, paths: &[PathBuf]) -> PlatformResult<()> {
        let record = self.settings_record();
        if paths.is_empty() {
            let _ = std::fs::remove_file(&record);
            return Ok(());
        }
        let text: String = paths
            .iter()
            .map(|path| format!("{}\n", path.display()))
            .collect();
        write_atomically(&record, text.as_bytes(), Access::Private)
            .map_err(|error| failed("write", &record, error))
    }

    fn forget_settings(&self, settings: &Path) {
        let paths = self.recorded_settings();
        let kept: Vec<PathBuf> = paths
            .iter()
            .filter(|path| !same_file(path, settings))
            .cloned()
            .collect();
        if kept.len() != paths.len() {
            let _ = self.write_settings_record(&kept);
        }
    }

    /// Whether `settings` registers this program's hooks (a moved
    /// program's included). False when the file can't be read, isn't
    /// JSON, or this program can't be registered.
    pub fn registers(&self, settings: &Path) -> bool {
        let Ok(registration) = self.registration() else {
            return false;
        };
        read_settings_at(settings).is_ok_and(|bytes| is_registered(bytes.as_deref(), &registration))
    }

    /// Removes PowerUp's hooks from another settings file (an old Claude
    /// Code settings folder), with the same backup, symlink and atomic
    /// rules, and forgets it. The relay configuration, the command record
    /// and `self.settings` are left alone (DESIGN v2.71 D).
    pub fn uninstall_from(&mut self, settings: &Path) -> PlatformResult<()> {
        let registration = self.registration()?;
        let bytes = read_settings_at(settings)?;
        let edit = unregister_edit(bytes.as_deref(), &registration)
            .map_err(|error| PlatformError::Failed(format!("{error:?}")))?;
        apply_at(settings, edit)?;
        self.forget_settings(settings);
        Ok(())
    }

    /// The command the last Install registered, when it differs from
    /// `command`.
    fn recorded_command(&self, command: &str) -> Option<String> {
        let recorded = std::fs::read_to_string(&self.command_record).ok()?;
        let recorded = recorded.trim();
        (!recorded.is_empty() && recorded != command).then(|| recorded.to_owned())
    }

    /// The registration for this program, with the recorded command of a
    /// program that moved as its legacy spelling, or a friendly error for
    /// a path the shells would mangle.
    pub fn registration(&self) -> PlatformResult<Registration> {
        let program = strip_verbatim(&self.program);
        let text = program.to_string_lossy();
        // Inside a POSIX double-quoted string a backslash escapes, and the
        // relay command would turn it into a slash: a different program.
        if cfg!(not(windows)) && text.contains('\\') {
            return Err(PlatformError::Failed(format!(
                "PowerUp's folder {} has a backslash, which Claude Code's shell would change. Move PowerUp somewhere without one.",
                program.display()
            )));
        }
        let mut registration = Registration::relay(&text).ok_or_else(|| {
            PlatformError::Failed(format!(
                "PowerUp's folder {} has a character Claude Code's shell would change ($, %, !, a backtick or a quote). Move PowerUp somewhere without one.",
                program.display()
            ))
        })?;
        registration.legacy = self.recorded_command(&registration.command);
        Ok(registration)
    }

    /// Keeps the relay configuration in step with the listener (macOS
    /// syncListener's "rewrite the script, never settings.json"): when the
    /// settings register this program's hooks and the configuration's
    /// bytes differ, only the configuration is rewritten. The settings are
    /// read, never written, and no backup is taken. True when it wrote.
    pub fn refresh_config(&mut self, port: u16, token: &str) -> PlatformResult<bool> {
        let registration = self.registration()?;
        let settings = self.read_settings()?;
        if !is_registered(settings.as_deref(), &registration) {
            return Ok(false);
        }
        let expected = relay_config_body(i64::from(port), token);
        if std::fs::read(&self.relay_config).ok().as_deref() == Some(expected.as_bytes()) {
            return Ok(false);
        }
        write_atomically(&self.relay_config, expected.as_bytes(), Access::Private)
            .map_err(|error| failed("write", &self.relay_config, error))?;
        Ok(true)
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
        apply_at(&self.settings, edit)
    }

    /// Writes the relay configuration, merges the hooks in (replacing a
    /// moved program's), then records the command and adds the settings
    /// file to the list of files PowerUp installed into.
    pub fn install(&mut self, port: u16, token: &str) -> PlatformResult<()> {
        let registration = self.registration()?;
        write_atomically(
            &self.relay_config,
            relay_config_body(i64::from(port), token).as_bytes(),
            Access::Private,
        )
        .map_err(|error| failed("write", &self.relay_config, error))?;
        let settings = self.read_settings()?;
        let edit = register_edit(settings.as_deref(), &registration)
            .map_err(|error| PlatformError::Failed(format!("{error:?}")))?;
        self.apply(edit)?;
        write_atomically(
            &self.command_record,
            format!("{}\n", registration.command).as_bytes(),
            Access::Private,
        )
        .map_err(|error| failed("write", &self.command_record, error))?;
        let mut recorded = self.recorded_settings();
        if !recorded.iter().any(|path| same_file(path, &self.settings)) {
            recorded.push(self.settings.clone());
            self.write_settings_record(&recorded)?;
        }
        Ok(())
    }

    /// Removes PowerUp's hooks (only those, a moved program's included),
    /// the relay configuration and the command record, and takes the
    /// settings file off the install list. Hooks left in an old settings
    /// folder go quiet then: their relay configuration is gone.
    pub fn uninstall(&mut self) -> PlatformResult<()> {
        let registration = self.registration()?;
        let settings = self.read_settings()?;
        let edit = unregister_edit(settings.as_deref(), &registration)
            .map_err(|error| PlatformError::Failed(format!("{error:?}")))?;
        self.apply(edit)?;
        let _ = std::fs::remove_file(&self.relay_config);
        let _ = std::fs::remove_file(&self.command_record);
        let settings = self.settings.clone();
        self.forget_settings(&settings);
        Ok(())
    }
}

impl HookInstallerHost for WindowsHookHost {
    fn settings_path(&self) -> PathBuf {
        self.settings.clone()
    }

    fn read_settings(&self) -> PlatformResult<Option<Vec<u8>>> {
        read_settings_at(&self.settings)
    }

    fn write_settings(&mut self, bytes: &[u8]) -> PlatformResult<()> {
        write_atomically(&self.settings, bytes, Access::AsBefore)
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
    fn the_verbatim_prefix_is_stripped() {
        assert_eq!(
            strip_verbatim(Path::new(r"\\?\C:\Power Up\powerup.exe")),
            PathBuf::from(r"C:\Power Up\powerup.exe")
        );
        assert_eq!(
            strip_verbatim(Path::new(r"\\?\UNC\srv\share\powerup.exe")),
            PathBuf::from(r"\\srv\share\powerup.exe")
        );
        assert_eq!(
            strip_verbatim(Path::new("/opt/PowerUp/powerup")),
            PathBuf::from("/opt/PowerUp/powerup")
        );
    }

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
