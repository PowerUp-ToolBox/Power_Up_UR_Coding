//! The plugin inventory (spec #109, DESIGN v2.28): every profile and harness
//! adapter PowerUp knows, where each came from, and whether it is on. It is
//! a pure projection of the configuration, the profiles folder's scan, the
//! registered devices and what the platform can't run, so every app shows
//! the same list. Toggles and trust edits write through to the
//! configuration here too, so the list is the only place plugin state lives.

use std::collections::{BTreeMap, BTreeSet};

use crate::config::{AppConfig, ACP_AGENTS};
use crate::profile::{built_in_profile, BUILT_IN_PROFILE_IDS};
use crate::profile_file::{LoadedProfile, ProfileProblem};
use crate::session::cycles::acp_agent_display_name;

/// What a plugin adds.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PluginKind {
    Profile,
    Harness,
}

impl PluginKind {
    /// The name in a plugin key and on the wire.
    pub fn name(self) -> &'static str {
        match self {
            PluginKind::Profile => "profile",
            PluginKind::Harness => "harness",
        }
    }
}

/// Where a plugin came from.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum PluginSource {
    /// Compiled into the core.
    BuiltIn,
    /// A file in the profiles folder, by name.
    UserFile { file_name: String },
    /// A device a protocol connection registered.
    Connection { connection: u64 },
}

/// Whether a plugin is in use.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum PluginState {
    On,
    /// The person turned it off: pickers hide it.
    Off,
    /// This platform can't run it, and why.
    Unavailable {
        reason: String,
    },
    /// Its file didn't load, and why.
    Failed {
        error: String,
    },
}

/// One row of the list.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PluginEntry {
    pub kind: PluginKind,
    /// The profile id, the harness id (`claude`, `acp:<agent>`), or for a
    /// failed file its file name.
    pub id: String,
    pub display_name: String,
    pub source: PluginSource,
    pub state: PluginState,
    /// Whether a registered device may start the microphone; `None` for
    /// every other entry.
    pub trusted: Option<bool>,
}

impl PluginEntry {
    /// The key a toggle writes to `disabledPlugins`.
    pub fn key(&self) -> String {
        plugin_key(self.kind, &self.id)
    }
}

/// `<kind>:<id>`, as `disabledPlugins` holds it.
pub fn plugin_key(kind: PluginKind, id: &str) -> String {
    format!("{}:{id}", kind.name())
}

/// A profile the folder's scan kept.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct UserProfile {
    pub file_name: String,
    pub id: String,
    pub display_name: String,
}

impl From<&LoadedProfile> for UserProfile {
    fn from(loaded: &LoadedProfile) -> Self {
        UserProfile {
            file_name: loaded.file_name.clone(),
            id: loaded.file.profile.id.clone(),
            display_name: loaded.file.profile.display_name.clone(),
        }
    }
}

/// A device a protocol connection registered.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RegisteredDevice {
    pub connection: u64,
    pub profile_id: String,
    pub display_name: String,
}

/// What the inventory is projected from.
#[derive(Debug, Clone, Default)]
pub struct InventoryInput {
    /// `disabledPlugins` and `trustedDeviceProfiles` of the configuration.
    pub disabled: Vec<String>,
    pub trusted: Vec<String>,
    /// The profiles folder's scan, kept files and skipped ones.
    pub user_profiles: Vec<UserProfile>,
    pub problems: Vec<ProfileProblem>,
    pub registered: Vec<RegisteredDevice>,
    /// Plugins this platform can't run, by key, with the reason.
    pub unavailable: BTreeMap<String, String>,
}

/// The harness ids: the Claude adapter, then one per ACP agent.
pub fn harness_ids() -> Vec<String> {
    let mut ids = vec![String::from("claude")];
    ids.extend(ACP_AGENTS.iter().map(|agent| format!("acp:{agent}")));
    ids
}

fn harness_display_name(id: &str) -> String {
    match id.strip_prefix("acp:") {
        Some(agent) => acp_agent_display_name(agent),
        None => String::from("Claude Code"),
    }
}

/// The list, in this order: the built-in profiles in the core's order, the
/// profiles folder's files in name order (kept and failed together), the
/// registered devices by connection, then the harness adapters. A failed
/// file is `Failed` whatever else holds; otherwise a plugin the platform
/// can't run is `Unavailable`, a disabled one `Off`, and the rest `On`.
pub fn inventory(input: &InventoryInput) -> Vec<PluginEntry> {
    let disabled: BTreeSet<&str> = input.disabled.iter().map(String::as_str).collect();
    let state = |kind: PluginKind, id: &str| {
        let key = plugin_key(kind, id);
        if let Some(reason) = input.unavailable.get(&key) {
            PluginState::Unavailable {
                reason: reason.clone(),
            }
        } else if disabled.contains(key.as_str()) {
            PluginState::Off
        } else {
            PluginState::On
        }
    };
    let mut entries = Vec::new();
    for id in BUILT_IN_PROFILE_IDS {
        let display_name = built_in_profile(id).map_or_else(|| id.to_owned(), |p| p.display_name);
        entries.push(PluginEntry {
            kind: PluginKind::Profile,
            id: id.to_owned(),
            display_name,
            source: PluginSource::BuiltIn,
            state: state(PluginKind::Profile, id),
            trusted: None,
        });
    }
    let mut files: Vec<PluginEntry> = input
        .user_profiles
        .iter()
        .map(|profile| PluginEntry {
            kind: PluginKind::Profile,
            id: profile.id.clone(),
            display_name: profile.display_name.clone(),
            source: PluginSource::UserFile {
                file_name: profile.file_name.clone(),
            },
            state: state(PluginKind::Profile, &profile.id),
            trusted: None,
        })
        .chain(input.problems.iter().map(|problem| PluginEntry {
            kind: PluginKind::Profile,
            id: problem.file_name.clone(),
            display_name: problem.file_name.clone(),
            source: PluginSource::UserFile {
                file_name: problem.file_name.clone(),
            },
            state: PluginState::Failed {
                error: problem.message.clone(),
            },
            trusted: None,
        }))
        .collect();
    files.sort_by(|a, b| match (&a.source, &b.source) {
        (PluginSource::UserFile { file_name: x }, PluginSource::UserFile { file_name: y }) => {
            x.as_bytes().cmp(y.as_bytes())
        }
        _ => std::cmp::Ordering::Equal,
    });
    entries.extend(files);
    let mut registered = input.registered.clone();
    registered.sort_by_key(|device| device.connection);
    for device in registered {
        entries.push(PluginEntry {
            kind: PluginKind::Profile,
            state: state(PluginKind::Profile, &device.profile_id),
            trusted: Some(input.trusted.contains(&device.profile_id)),
            id: device.profile_id,
            display_name: device.display_name,
            source: PluginSource::Connection {
                connection: device.connection,
            },
        });
    }
    for id in harness_ids() {
        entries.push(PluginEntry {
            kind: PluginKind::Harness,
            display_name: harness_display_name(&id),
            source: PluginSource::BuiltIn,
            state: state(PluginKind::Harness, &id),
            trusted: None,
            id,
        });
    }
    entries
}

/// Whether pickers show the plugin with this key: every key but a disabled
/// one.
pub fn is_plugin_enabled(config: &AppConfig, key: &str) -> bool {
    !config
        .disabled_plugins
        .iter()
        .any(|disabled| disabled == key)
}

/// The configuration with the plugin turned on or off: `disabledPlugins`
/// stays sorted, without repeats. An empty key changes nothing.
pub fn set_plugin_enabled(config: &AppConfig, key: &str, enabled: bool) -> AppConfig {
    let mut next = config.clone();
    if !key.is_empty() {
        next.disabled_plugins = toggled(&config.disabled_plugins, key, !enabled);
    }
    next
}

/// The configuration with a registered device's profile trusted or not:
/// `trustedDeviceProfiles` stays sorted, without repeats. An empty id
/// changes nothing.
pub fn set_device_trusted(config: &AppConfig, profile_id: &str, trusted: bool) -> AppConfig {
    let mut next = config.clone();
    if !profile_id.is_empty() {
        next.trusted_device_profiles =
            toggled(&config.trusted_device_profiles, profile_id, trusted);
    }
    next
}

fn toggled(list: &[String], item: &str, present: bool) -> Vec<String> {
    let mut set: BTreeSet<String> = list.iter().cloned().collect();
    if present {
        set.insert(item.to_owned());
    } else {
        set.remove(item);
    }
    set.into_iter().collect()
}
