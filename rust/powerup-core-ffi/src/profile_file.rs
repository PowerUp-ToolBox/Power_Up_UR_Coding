//! Profile files (DESIGN v2.24): one file's reading, the profiles folder's
//! load and the match rule, as uniffi records with a `Core` prefix. The
//! reserved `report` object crosses as its JSON text.

use std::collections::HashMap;

use powerup_core::profile_file::{
    self, DeviceIdentity, LoadedProfile, ProfileFile, ProfileMatch, ProfileSource,
};

use powerup_core::profile::DeviceProfile;

use crate::mapping::{CoreAction, CoreDeviceProfile};
use crate::{contain, CoreBridgeError};

#[derive(Debug, Clone, PartialEq, Eq, uniffi::Record)]
pub struct CoreProfileMatch {
    pub vendor_id: Option<i64>,
    pub product_id: Option<i64>,
    pub product_category: Option<String>,
    pub name_pattern: Option<String>,
}

#[derive(Debug, Clone, PartialEq, uniffi::Record)]
pub struct CoreProfileFile {
    pub profile: CoreDeviceProfile,
    pub default_mapping: HashMap<String, CoreAction>,
    pub match_rule: Option<CoreProfileMatch>,
    /// The reserved report object's JSON text, kept and never interpreted.
    pub report_json: Option<String>,
}

/// One file read: the file, or the sentence to show beside its name.
#[derive(Debug, Clone, PartialEq, uniffi::Record)]
pub struct CoreProfileParse {
    pub file: Option<CoreProfileFile>,
    pub error: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, uniffi::Record)]
pub struct CoreProfileSource {
    pub file_name: String,
    pub bytes: Vec<u8>,
}

#[derive(Debug, Clone, PartialEq, uniffi::Record)]
pub struct CoreLoadedProfile {
    pub file_name: String,
    pub file: CoreProfileFile,
}

#[derive(Debug, Clone, PartialEq, Eq, uniffi::Record)]
pub struct CoreProfileProblem {
    pub file_name: String,
    pub message: String,
}

#[derive(Debug, Clone, PartialEq, uniffi::Record)]
pub struct CoreProfileLoad {
    pub profiles: Vec<CoreLoadedProfile>,
    pub problems: Vec<CoreProfileProblem>,
}

#[derive(Debug, Clone, PartialEq, Eq, uniffi::Record)]
pub struct CoreDeviceIdentity {
    pub vendor_id: Option<i64>,
    pub product_id: Option<i64>,
    pub product_category: Option<String>,
    pub name: String,
}

impl From<ProfileMatch> for CoreProfileMatch {
    fn from(rule: ProfileMatch) -> Self {
        CoreProfileMatch {
            vendor_id: rule.vendor_id,
            product_id: rule.product_id,
            product_category: rule.product_category,
            name_pattern: rule.name_pattern,
        }
    }
}

impl From<CoreProfileMatch> for ProfileMatch {
    fn from(rule: CoreProfileMatch) -> Self {
        ProfileMatch {
            vendor_id: rule.vendor_id,
            product_id: rule.product_id,
            product_category: rule.product_category,
            name_pattern: rule.name_pattern,
        }
    }
}

impl From<ProfileFile> for CoreProfileFile {
    fn from(file: ProfileFile) -> Self {
        CoreProfileFile {
            profile: file.profile.into(),
            default_mapping: file
                .default_mapping
                .into_iter()
                .map(|(control, action)| (control, action.into()))
                .collect(),
            match_rule: file.match_rule.map(Into::into),
            report_json: file.report.map(|report| report.to_string()),
        }
    }
}

/// Reads one profile file's text (`profile_file::parse_profile_file`).
#[uniffi::export]
pub fn parse_profile_file(text: String) -> Result<CoreProfileParse, CoreBridgeError> {
    contain(|| {
        Ok(match profile_file::parse_profile_file(&text) {
            Ok(file) => CoreProfileParse {
                file: Some(file.into()),
                error: None,
            },
            Err(message) => CoreProfileParse {
                file: None,
                error: Some(message),
            },
        })
    })
}

/// Loads the profiles folder's files (`profile_file::load_profiles`).
#[uniffi::export]
pub fn load_profiles(sources: Vec<CoreProfileSource>) -> Result<CoreProfileLoad, CoreBridgeError> {
    contain(|| {
        let load = profile_file::load_profiles(
            sources
                .into_iter()
                .map(|source| ProfileSource {
                    file_name: source.file_name,
                    bytes: source.bytes,
                })
                .collect(),
        );
        Ok(CoreProfileLoad {
            profiles: load
                .profiles
                .into_iter()
                .map(|loaded| CoreLoadedProfile {
                    file_name: loaded.file_name,
                    file: loaded.file.into(),
                })
                .collect(),
            problems: load
                .problems
                .into_iter()
                .map(|problem| CoreProfileProblem {
                    file_name: problem.file_name,
                    message: problem.message,
                })
                .collect(),
        })
    })
}

/// A loaded profile as the match rule sees it: its id and its match.
#[derive(Debug, Clone, PartialEq, Eq, uniffi::Record)]
pub struct CoreProfileCandidate {
    pub profile_id: String,
    pub match_rule: Option<CoreProfileMatch>,
}

/// The id of the candidate that attaches to a device, given in load order,
/// or none (`profile_file::matching_profile`).
#[uniffi::export]
pub fn matching_profile_id(
    candidates: Vec<CoreProfileCandidate>,
    device: CoreDeviceIdentity,
) -> Result<Option<String>, CoreBridgeError> {
    contain(|| {
        let profiles: Vec<LoadedProfile> = candidates
            .into_iter()
            .map(|candidate| LoadedProfile {
                file_name: String::new(),
                file: ProfileFile {
                    profile: DeviceProfile {
                        id: candidate.profile_id,
                        display_name: String::new(),
                        controls: Vec::new(),
                    },
                    default_mapping: Default::default(),
                    match_rule: candidate.match_rule.map(Into::into),
                    report: None,
                },
            })
            .collect();
        let device = DeviceIdentity {
            vendor_id: device.vendor_id,
            product_id: device.product_id,
            product_category: device.product_category,
            name: device.name,
        };
        Ok(profile_file::matching_profile(&profiles, &device).map(|p| p.file.profile.id.clone()))
    })
}
