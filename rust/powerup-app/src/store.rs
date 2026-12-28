//! Where the app keeps its config and transcripts (DESIGN v2.37):
//! `%APPDATA%\PowerUp` on Windows, `$XDG_CONFIG_HOME/PowerUp` (else
//! `~/.config/PowerUp`) on Linux. Elsewhere (a developer's Mac) it is a
//! folder of its own, `PowerUp (Tauri dev)`, so running the Tauri app
//! never touches the macOS app's files. The formats are the macOS app's:
//! the core reads and writes both. Its `Profiles` folder holds the
//! person's profile files (DESIGN v2.60), read as macOS reads its own.

use std::io::Write;
use std::path::{Path, PathBuf};

use powerup_core::config::{encode_config, load_config, AppConfig, ConfigLoad};
use powerup_core::profile_file::{ProfileProblem, ProfileSource};
use powerup_core::transcript::{
    entry_line, file_name, load_tail, TranscriptEntry, DEFAULT_RESTORE_COUNT,
};

/// The app's folder on this OS.
pub fn default_root() -> PathBuf {
    let env = |name: &str| {
        std::env::var_os(name)
            .filter(|value| !value.is_empty())
            .map(PathBuf::from)
    };
    if cfg!(windows) {
        env("APPDATA").unwrap_or_default().join("PowerUp")
    } else if cfg!(target_os = "linux") {
        env("XDG_CONFIG_HOME")
            .or_else(|| env("HOME").map(|home| home.join(".config")))
            .unwrap_or_default()
            .join("PowerUp")
    } else {
        env("HOME")
            .unwrap_or_default()
            .join("Library")
            .join("Application Support")
            .join("PowerUp (Tauri dev)")
    }
}

/// The config file and the transcripts folder under one root.
#[derive(Debug, Clone)]
pub struct Store {
    pub root: PathBuf,
}

/// Writes `bytes` to `path` through a temporary file beside it, readable
/// by this user only on unix (config.json holds the listener token,
/// DESIGN v2.58).
fn write_atomically(path: &Path, bytes: &[u8]) -> std::io::Result<()> {
    if let Some(folder) = path.parent() {
        std::fs::create_dir_all(folder)?;
    }
    let temporary = path.with_extension("tmp");
    let _ = std::fs::remove_file(&temporary);
    let mut options = std::fs::OpenOptions::new();
    options.write(true).create_new(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt;
        options.mode(0o600);
    }
    options.open(&temporary)?.write_all(bytes)?;
    std::fs::rename(&temporary, path)
}

impl Store {
    pub fn config_path(&self) -> PathBuf {
        self.root.join("config.json")
    }

    /// The person's profiles folder (DESIGN v2.60).
    pub fn profiles_dir(&self) -> PathBuf {
        self.root.join("Profiles")
    }

    pub fn transcript_path(&self, project_dir: &str) -> PathBuf {
        self.root.join("transcripts").join(file_name(project_dir))
    }

    /// The stored config, or the defaults when there is none. A corrupt
    /// file is kept as `config.corrupt.json` and the defaults are used,
    /// so the person's file is never silently lost.
    pub fn load_config(&self) -> AppConfig {
        let path = self.config_path();
        let Ok(bytes) = std::fs::read(&path) else {
            return AppConfig::default();
        };
        match load_config(&bytes) {
            ConfigLoad::Loaded { config, .. } => config,
            ConfigLoad::Corrupt => {
                let _ = std::fs::copy(&path, self.root.join("config.corrupt.json"));
                AppConfig::default()
            }
        }
    }

    /// [`Store::load_config`] with a listener token: an empty one is
    /// minted from the system's secure random source and saved at once
    /// (macOS `ConfigStore.init`, HK-168), so the relay configuration that
    /// Install writes and the listener always share one secret. When the
    /// source fails the token stays empty: no listener, and Install says
    /// why.
    pub fn load_config_minting(&self) -> AppConfig {
        let mut config = self.load_config();
        if config.listener_token.is_empty() {
            if let Some(token) = powerup_platform_windows::hook_relay::new_token() {
                config.listener_token = token;
                let _ = self.save_config(&config);
            }
        }
        config
    }

    pub fn save_config(&self, config: &AppConfig) -> Result<(), String> {
        let text = encode_config(config).map_err(|error| error.to_string())?;
        write_atomically(&self.config_path(), text.as_bytes()).map_err(|error| error.to_string())
    }

    /// Appends one entry to a project's transcript.
    pub fn append_entry(&self, project_dir: &str, entry: &TranscriptEntry) {
        let Ok(line) = entry_line(entry) else { return };
        let path = self.transcript_path(project_dir);
        if let Some(folder) = path.parent() {
            let _ = std::fs::create_dir_all(folder);
        }
        if let Ok(mut file) = std::fs::OpenOptions::new()
            .create(true)
            .append(true)
            .open(&path)
        {
            let _ = file.write_all(line.as_bytes());
        }
    }

    /// A project's newest entries, oldest first; an overgrown file is
    /// rewritten with only its newest ones, as the core says.
    pub fn load_transcript(&self, project_dir: &str) -> Vec<TranscriptEntry> {
        let path = self.transcript_path(project_dir);
        let Ok(bytes) = std::fs::read(&path) else {
            return Vec::new();
        };
        let load = load_tail(&bytes, DEFAULT_RESTORE_COUNT);
        if let Some(rewrite) = load.rewrite {
            let _ = write_atomically(&path, rewrite.as_bytes());
        }
        load.entries
    }
}

/// The profile files directly in `dir`, for the core's loader (DESIGN
/// v2.60 B, macOS `ProfileLibrary.rescan`): only names ending in `.json`
/// (any case) that don't start with `.`, and only regular files (a link is
/// followed; subfolders are skipped). A missing folder is an empty one. A
/// file that can't be opened is a problem, as on macOS.
pub fn read_profile_sources(dir: &Path) -> (Vec<ProfileSource>, Vec<ProfileProblem>) {
    let mut sources = Vec::new();
    let mut problems = Vec::new();
    let Ok(entries) = std::fs::read_dir(dir) else {
        return (sources, problems);
    };
    for entry in entries.flatten() {
        let file_name = entry.file_name().to_string_lossy().into_owned();
        if file_name.starts_with('.') || !file_name.to_lowercase().ends_with(".json") {
            continue;
        }
        let path = entry.path();
        if !std::fs::metadata(&path).is_ok_and(|metadata| metadata.is_file()) {
            continue;
        }
        match std::fs::read(&path) {
            Ok(bytes) => sources.push(ProfileSource { file_name, bytes }),
            Err(_) => problems.push(ProfileProblem {
                file_name,
                message: String::from("PowerUp couldn't open it."),
            }),
        }
    }
    (sources, problems)
}

/// A random version-4 UUID, uppercase as `uuidString` spells it. Seeded
/// from std's per-process random hasher keys, the time and a counter: an
/// entry id, never a secret.
pub fn new_uuid() -> String {
    use std::collections::hash_map::RandomState;
    use std::hash::{BuildHasher, Hasher};
    use std::sync::atomic::{AtomicU64, Ordering};
    static COUNTER: AtomicU64 = AtomicU64::new(0);
    let count = COUNTER.fetch_add(1, Ordering::Relaxed);
    let nanos = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0, |since| since.as_nanos());
    let half = |salt: u64| {
        let mut hasher = RandomState::new().build_hasher();
        hasher.write_u128(nanos);
        hasher.write_u64(count);
        hasher.write_u64(salt);
        hasher.finish()
    };
    let mut bytes = [0u8; 16];
    bytes[..8].copy_from_slice(&half(1).to_le_bytes());
    bytes[8..].copy_from_slice(&half(2).to_le_bytes());
    bytes[6] = (bytes[6] & 0x0F) | 0x40;
    bytes[8] = (bytes[8] & 0x3F) | 0x80;
    let hex: String = bytes.iter().map(|byte| format!("{byte:02X}")).collect();
    format!(
        "{}-{}-{}-{}-{}",
        &hex[..8],
        &hex[8..12],
        &hex[12..16],
        &hex[16..20],
        &hex[20..]
    )
}

#[cfg(test)]
mod tests {
    use super::*;
    use powerup_core::transcript::TranscriptKind;

    fn sandbox(name: &str) -> Store {
        let root =
            std::env::temp_dir().join(format!("powerup-app-store-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        Store { root }
    }

    #[test]
    fn config_round_trips_and_a_corrupt_one_is_kept() {
        let store = sandbox("config");
        assert_eq!(store.load_config(), AppConfig::default());
        let config = AppConfig {
            model: String::from("opus"),
            ..AppConfig::default()
        };
        store.save_config(&config).unwrap();
        assert_eq!(store.load_config().model, "opus");
        std::fs::write(store.config_path(), b"not json").unwrap();
        assert_eq!(store.load_config(), AppConfig::default());
        assert!(store.root.join("config.corrupt.json").exists());
        let _ = std::fs::remove_dir_all(&store.root);
    }

    #[test]
    fn a_token_is_minted_once_and_kept() {
        let store = sandbox("token");
        let first = store.load_config_minting();
        assert_eq!(first.listener_token.len(), 36, "{}", first.listener_token);
        assert_eq!(
            store.load_config().listener_token,
            first.listener_token,
            "saved"
        );
        assert_eq!(
            store.load_config_minting().listener_token,
            first.listener_token,
            "kept"
        );
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            let mode = std::fs::metadata(store.config_path())
                .map(|metadata| metadata.permissions().mode())
                .unwrap_or(0o777);
            assert_eq!(mode & 0o077, 0, "config.json is private");
        }
        let _ = std::fs::remove_dir_all(&store.root);
    }

    #[test]
    fn a_transcript_is_appended_and_read_back() {
        let store = sandbox("transcript");
        for (index, text) in ["one", "two / 二"].iter().enumerate() {
            store.append_entry(
                "/work/app",
                &TranscriptEntry {
                    id: new_uuid(),
                    kind: TranscriptKind::User,
                    text: (*text).to_owned(),
                    date_seconds: 1_700_000_000.0 + index as f64,
                },
            );
        }
        let entries = store.load_transcript("/work/app");
        assert_eq!(
            entries.iter().map(|e| e.text.as_str()).collect::<Vec<_>>(),
            ["one", "two / 二"]
        );
        assert!(store.load_transcript("/elsewhere").is_empty());
        let _ = std::fs::remove_dir_all(&store.root);
    }

    #[test]
    fn the_profiles_folder_is_under_the_root() {
        let store = sandbox("profiles-dir");
        assert_eq!(store.profiles_dir(), store.root.join("Profiles"));
    }

    #[test]
    fn only_json_files_directly_in_the_folder_are_read() {
        let store = sandbox("profiles");
        let dir = store.profiles_dir();
        assert_eq!(
            read_profile_sources(&dir),
            (Vec::new(), Vec::new()),
            "a missing folder is an empty one"
        );
        std::fs::create_dir_all(dir.join("sub.json")).unwrap();
        for name in ["a.json", "B.JSON", ".hidden.json", "notes.txt"] {
            std::fs::write(dir.join(name), name.as_bytes()).unwrap();
        }
        std::fs::write(dir.join("sub.json").join("inner.json"), b"{}").unwrap();
        let (mut sources, problems) = read_profile_sources(&dir);
        sources.sort_by(|a, b| a.file_name.cmp(&b.file_name));
        assert_eq!(
            sources
                .iter()
                .map(|source| (source.file_name.as_str(), source.bytes.as_slice()))
                .collect::<Vec<_>>(),
            [("B.JSON", &b"B.JSON"[..]), ("a.json", &b"a.json"[..])]
        );
        assert!(problems.is_empty(), "{problems:?}");
        let _ = std::fs::remove_dir_all(&store.root);
    }

    #[cfg(unix)]
    #[test]
    fn a_file_that_cant_be_opened_is_a_problem() {
        use std::os::unix::fs::PermissionsExt;
        let store = sandbox("profiles-locked");
        let dir = store.profiles_dir();
        std::fs::create_dir_all(&dir).unwrap();
        let locked = dir.join("locked.json");
        std::fs::write(&locked, b"{}").unwrap();
        std::fs::set_permissions(&locked, std::fs::Permissions::from_mode(0o000)).unwrap();
        // Someone who can read anything (root) can open it anyway.
        if std::fs::read(&locked).is_err() {
            let (sources, problems) = read_profile_sources(&dir);
            assert!(sources.is_empty());
            assert_eq!(
                problems,
                [ProfileProblem {
                    file_name: String::from("locked.json"),
                    message: String::from("PowerUp couldn't open it."),
                }]
            );
        }
        let _ = std::fs::remove_dir_all(&store.root);
    }

    #[test]
    fn uuids_look_like_uuid_string() {
        let id = new_uuid();
        assert_eq!(id.len(), 36);
        assert_eq!(&id[14..15], "4");
        assert!(id
            .chars()
            .all(|c| c == '-' || c.is_ascii_hexdigit() && !c.is_ascii_lowercase()));
        assert_ne!(new_uuid(), new_uuid());
    }
}
