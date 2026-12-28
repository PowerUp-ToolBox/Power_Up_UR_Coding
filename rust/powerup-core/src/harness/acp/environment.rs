//! The variables removed from a spawned ACP agent's environment (HK-127),
//! and the PATH it gets (HK-128).
//!
//! The Claude bridge refuses to run inside a Claude Code session (verified
//! live on 2026-08-27), and PowerUp is often started from one, so the
//! nesting markers must not reach the agent. The platform builds the
//! agent's environment from its own: it removes what this list names (an
//! exact name, or a name with one of the prefixes, compared as
//! [`is_scrubbed`] does) and adds its own install locations to PATH. macOS
//! builds that PATH itself (`ACPAdapter.agentEnvironment`); Windows and
//! Linux use [`agent_path`] (DESIGN v2.67 B).
//!
//! Windows compares variable names case-insensitively, so there
//! `ClaudeCode` is the same variable as `CLAUDECODE`: [`is_scrubbed_on`]
//! with `windows` set compares that way (DESIGN v2.67 B settles the old
//! "slice 3.1 decides" note). macOS and Linux keep the case-sensitive
//! rule, the Swift parity rule.

use std::path::{Path, PathBuf};

use crate::text;

/// Names removed exactly.
pub const SCRUBBED_NAMES: [&str; 2] = ["CLAUDECODE", "CLAUDE_PID"];

/// Every name with one of these prefixes is removed.
pub const SCRUBBED_PREFIXES: [&str; 1] = ["CLAUDE_CODE_"];

/// Whether the variable `name` is removed: an exact name, or a prefix
/// matched by whole clusters as Swift's `hasPrefix` matched it, so a
/// combining mark after `CLAUDE_CODE_` keeps the variable. Case-sensitive.
pub fn is_scrubbed(name: &str) -> bool {
    SCRUBBED_NAMES.contains(&name)
        || SCRUBBED_PREFIXES
            .iter()
            .any(|prefix| text::starts_with_clusters(name, prefix))
}

/// [`is_scrubbed`] as `windows` compares names: on Windows ASCII
/// case-insensitively, as Windows itself does, so `ClaudeCode` and
/// `claude_code_x` are removed too; elsewhere exactly as [`is_scrubbed`].
pub fn is_scrubbed_on(name: &str, windows: bool) -> bool {
    if windows {
        is_scrubbed(&name.to_ascii_uppercase())
    } else {
        is_scrubbed(name)
    }
}

/// The PATH separator: `;` on Windows, `:` elsewhere.
fn separator(windows: bool) -> char {
    if windows {
        ';'
    } else {
        ':'
    }
}

/// The agent's PATH (HK-128 on Windows and Linux): the inherited `existing`
/// one (macOS's fallback `/usr/bin:/bin:/usr/sbin:/sbin` when there is
/// none, nothing on Windows), then the resolved program's own folder, then
/// the platform's `extras`, each appended only when it isn't there yet
/// (ASCII case-insensitively on Windows). The program's folder matters for
/// npx: the `node` beside it is found even when the app was started with a
/// short PATH (nvm, `%APPDATA%\npm`). Empty pieces are dropped.
pub fn agent_path(
    existing: Option<&str>,
    program_dir: Option<&Path>,
    extras: &[PathBuf],
    windows: bool,
) -> String {
    let separator = separator(windows);
    let fallback = if windows {
        ""
    } else {
        "/usr/bin:/bin:/usr/sbin:/sbin"
    };
    let mut pieces: Vec<String> = existing
        .unwrap_or(fallback)
        .split(separator)
        .filter(|piece| !piece.is_empty())
        .map(str::to_owned)
        .collect();
    let added = program_dir
        .into_iter()
        .chain(extras.iter().map(PathBuf::as_path))
        .map(|folder| folder.to_string_lossy().into_owned());
    for folder in added {
        if folder.is_empty() {
            continue;
        }
        let present = pieces.iter().any(|piece| {
            if windows {
                piece.eq_ignore_ascii_case(&folder)
            } else {
                *piece == folder
            }
        });
        if !present {
            pieces.push(folder);
        }
    }
    pieces.join(&separator.to_string())
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The #154 acceptance criterion: the list is the Swift app's, exactly
    /// (ACPAdapter.agentEnvironment(from:) at dddf9c6). The Swift suite has
    /// the twin test once the bridge carries the list.
    #[test]
    fn the_scrub_list_is_the_swift_list() {
        assert_eq!(SCRUBBED_NAMES, ["CLAUDECODE", "CLAUDE_PID"]);
        assert_eq!(SCRUBBED_PREFIXES, ["CLAUDE_CODE_"]);
    }

    #[test]
    fn names_are_exact_and_prefixes_whole() {
        assert!(is_scrubbed("CLAUDECODE"));
        assert!(is_scrubbed("CLAUDE_CODE_SESSION_ID"));
        assert!(!is_scrubbed("CLAUDECODE_X"));
        assert!(!is_scrubbed("CLAUDE_CODE"));
        assert!(!is_scrubbed("CLAUDE_CODE_\u{301}X"));
        assert!(!is_scrubbed("claudecode"));
    }

    #[test]
    fn windows_scrubs_any_casing_and_elsewhere_only_the_exact_one() {
        for name in ["ClaudeCode", "claudecode", "Claude_Pid", "claude_code_x"] {
            assert!(is_scrubbed_on(name, true), "{name}");
            assert!(!is_scrubbed_on(name, false), "{name}");
        }
        for windows in [true, false] {
            assert!(is_scrubbed_on("CLAUDECODE", windows));
            assert!(is_scrubbed_on("CLAUDE_CODE_SESSION_ID", windows));
            assert!(!is_scrubbed_on("CLAUDECODE_X", windows));
            assert!(!is_scrubbed_on("CLAUDE_CODE", windows));
            assert!(!is_scrubbed_on("PATH", windows));
        }
    }

    #[test]
    fn the_path_gains_the_program_folder_and_the_extras_once() {
        let extras = [
            PathBuf::from("/usr/local/bin"),
            PathBuf::from("/home/me/.local/bin"),
        ];
        assert_eq!(
            agent_path(
                Some("/usr/bin:/usr/local/bin"),
                Some(Path::new("/home/me/.nvm/bin")),
                &extras,
                false
            ),
            "/usr/bin:/usr/local/bin:/home/me/.nvm/bin:/home/me/.local/bin"
        );
        assert_eq!(
            agent_path(None, None, &[], false),
            "/usr/bin:/bin:/usr/sbin:/sbin",
            "macOS's fallback"
        );
        let extras = [PathBuf::from(r"C:\Users\me\AppData\Roaming\npm")];
        assert_eq!(
            agent_path(
                Some(r"C:\Windows;c:\users\me\appdata\roaming\NPM"),
                Some(Path::new(r"C:\Program Files\nodejs")),
                &extras,
                true
            ),
            r"C:\Windows;c:\users\me\appdata\roaming\NPM;C:\Program Files\nodejs",
            "Windows compares folders without case and joins with ;"
        );
        assert_eq!(
            agent_path(None, Some(Path::new("")), &[], true),
            "",
            "nothing on Windows, and an empty folder is dropped"
        );
    }
}
