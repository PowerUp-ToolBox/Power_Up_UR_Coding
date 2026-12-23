//! The plugin inventory over the bridge (`powerup_core::inventory`, DESIGN
//! v2.28).

use std::collections::HashMap;

use powerup_core::config::AppConfig;
use powerup_core::inventory::{
    self, InventoryInput, PluginEntry, PluginKind, PluginSource, PluginState, RegisteredDevice,
    UserProfile,
};
use powerup_core::profile_file::ProfileProblem;

use crate::config::CoreAppConfig;
use crate::profile_file::CoreProfileProblem;
use crate::{contain, CoreBridgeError};

#[derive(Debug, Clone, Copy, PartialEq, Eq, uniffi::Enum)]
pub enum CorePluginKind {
    Profile,
    Harness,
}

impl From<CorePluginKind> for PluginKind {
    fn from(kind: CorePluginKind) -> Self {
        match kind {
            CorePluginKind::Profile => PluginKind::Profile,
            CorePluginKind::Harness => PluginKind::Harness,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, uniffi::Enum)]
pub enum CorePluginSource {
    BuiltIn,
    UserFile { file_name: String },
    Connection { connection: u64 },
}

#[derive(Debug, Clone, PartialEq, Eq, uniffi::Enum)]
pub enum CorePluginState {
    On,
    Off,
    Unavailable { reason: String },
    Failed { error: String },
}

#[derive(Debug, Clone, PartialEq, Eq, uniffi::Record)]
pub struct CorePluginEntry {
    pub kind: CorePluginKind,
    pub id: String,
    pub display_name: String,
    pub source: CorePluginSource,
    pub state: CorePluginState,
    pub trusted: Option<bool>,
    /// The key a toggle writes to `disabledPlugins`.
    pub key: String,
}

impl From<PluginEntry> for CorePluginEntry {
    fn from(entry: PluginEntry) -> Self {
        CorePluginEntry {
            key: entry.key(),
            kind: match entry.kind {
                PluginKind::Profile => CorePluginKind::Profile,
                PluginKind::Harness => CorePluginKind::Harness,
            },
            id: entry.id,
            display_name: entry.display_name,
            source: match entry.source {
                PluginSource::BuiltIn => CorePluginSource::BuiltIn,
                PluginSource::UserFile { file_name } => CorePluginSource::UserFile { file_name },
                PluginSource::Connection { connection } => {
                    CorePluginSource::Connection { connection }
                }
            },
            state: match entry.state {
                PluginState::On => CorePluginState::On,
                PluginState::Off => CorePluginState::Off,
                PluginState::Unavailable { reason } => CorePluginState::Unavailable { reason },
                PluginState::Failed { error } => CorePluginState::Failed { error },
            },
            trusted: entry.trusted,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, uniffi::Record)]
pub struct CoreUserProfile {
    pub file_name: String,
    pub id: String,
    pub display_name: String,
}

#[derive(Debug, Clone, PartialEq, Eq, uniffi::Record)]
pub struct CoreRegisteredDevice {
    pub connection: u64,
    pub profile_id: String,
    pub display_name: String,
}

#[derive(Debug, Clone, PartialEq, Eq, uniffi::Record)]
pub struct CoreInventoryInput {
    pub disabled: Vec<String>,
    pub trusted: Vec<String>,
    pub user_profiles: Vec<CoreUserProfile>,
    pub problems: Vec<CoreProfileProblem>,
    pub registered: Vec<CoreRegisteredDevice>,
    /// Plugin key to the reason this platform can't run it.
    pub unavailable: HashMap<String, String>,
}

/// The plugin list (`inventory::inventory`).
#[uniffi::export]
pub fn plugin_inventory(
    input: CoreInventoryInput,
) -> Result<Vec<CorePluginEntry>, CoreBridgeError> {
    contain(|| {
        let input = InventoryInput {
            disabled: input.disabled,
            trusted: input.trusted,
            user_profiles: input
                .user_profiles
                .into_iter()
                .map(|p| UserProfile {
                    file_name: p.file_name,
                    id: p.id,
                    display_name: p.display_name,
                })
                .collect(),
            problems: input
                .problems
                .into_iter()
                .map(|p| ProfileProblem {
                    file_name: p.file_name,
                    message: p.message,
                })
                .collect(),
            registered: input
                .registered
                .into_iter()
                .map(|d| RegisteredDevice {
                    connection: d.connection,
                    profile_id: d.profile_id,
                    display_name: d.display_name,
                })
                .collect(),
            unavailable: input.unavailable.into_iter().collect(),
        };
        Ok(inventory::inventory(&input)
            .into_iter()
            .map(CorePluginEntry::from)
            .collect())
    })
}

/// `<kind>:<id>` (`inventory::plugin_key`).
#[uniffi::export]
pub fn plugin_key(kind: CorePluginKind, id: String) -> Result<String, CoreBridgeError> {
    contain(|| Ok(inventory::plugin_key(kind.into(), &id)))
}

/// The configuration with a plugin turned on or off.
#[uniffi::export]
pub fn set_plugin_enabled(
    config: CoreAppConfig,
    key: String,
    enabled: bool,
) -> Result<CoreAppConfig, CoreBridgeError> {
    contain(|| {
        let config = AppConfig::from(config);
        Ok(inventory::set_plugin_enabled(&config, &key, enabled).into())
    })
}

/// The configuration with a registered device's profile trusted or not.
#[uniffi::export]
pub fn set_device_trusted(
    config: CoreAppConfig,
    profile_id: String,
    trusted: bool,
) -> Result<CoreAppConfig, CoreBridgeError> {
    contain(|| {
        let config = AppConfig::from(config);
        Ok(inventory::set_device_trusted(&config, &profile_id, trusted).into())
    })
}
