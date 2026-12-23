//! Where a harness program is found (DESIGN v2.34): the candidates in
//! order, for the platform's process host to try. Pure, so the Windows
//! rules are tested on every OS.
//!
//! macOS (`ClaudeService.resolveClaudeBinary`) tries the Settings path, a
//! login-shell lookup, then the usual install places; a login shell has no
//! Windows counterpart, so there PATH is searched the way `cmd` does, with
//! every PATHEXT extension, and never the current folder.

use std::path::PathBuf;

/// The environment the rules read.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct SearchEnvironment {
    /// `PATH`, split already.
    pub path: Vec<PathBuf>,
    /// `PATHEXT` on Windows, e.g. `.COM;.EXE;.BAT;.CMD`.
    pub pathext: Option<String>,
    /// `USERPROFILE` on Windows, `HOME` elsewhere.
    pub home: Option<PathBuf>,
    /// `APPDATA` (Windows: where npm puts its global shims).
    pub appdata: Option<PathBuf>,
}

/// The extensions a bare Windows program name may take, in PATHEXT order;
/// `cmd`'s default when PATHEXT is unset or empty.
pub fn windows_extensions(pathext: Option<&str>) -> Vec<String> {
    let listed: Vec<String> = pathext
        .unwrap_or_default()
        .split(';')
        .map(str::trim)
        .filter(|extension| extension.starts_with('.') && extension.len() > 1)
        .map(str::to_lowercase)
        .collect();
    if listed.is_empty() {
        [".com", ".exe", ".bat", ".cmd"].map(String::from).to_vec()
    } else {
        listed
    }
}

/// Whether a Windows program must run through the command interpreter: a
/// batch file, as npm's global shims (`claude.cmd`, `npx.cmd`) are.
pub fn is_batch_file(program: &std::path::Path) -> bool {
    program
        .extension()
        .and_then(|extension| extension.to_str())
        .is_some_and(|extension| {
            extension.eq_ignore_ascii_case("cmd") || extension.eq_ignore_ascii_case("bat")
        })
}

/// Every place to look for `program`, first match wins.
///
/// - Windows: each PATH folder with the name as given when it already has
///   an extension, else with each PATHEXT extension; then the native
///   installer's `~\.local\bin`, npm's `%APPDATA%\npm` shim and the local
///   install `~\.claude\local`, each as `.exe` then `.cmd`.
/// - Elsewhere: each PATH folder, then macOS's install places
///   (`~/.claude/local`, Homebrew, `/usr/local/bin`, `~/.local/bin`,
///   `~/.npm-global/bin`).
pub fn program_candidates(
    program: &str,
    environment: &SearchEnvironment,
    windows: bool,
) -> Vec<PathBuf> {
    let program = program.trim();
    if program.is_empty() {
        return Vec::new();
    }
    let mut candidates = Vec::new();
    if windows {
        let has_extension = std::path::Path::new(program).extension().is_some();
        let extensions = windows_extensions(environment.pathext.as_deref());
        let names: Vec<String> = if has_extension {
            vec![program.to_owned()]
        } else {
            extensions
                .iter()
                .map(|extension| format!("{program}{extension}"))
                .collect()
        };
        for folder in &environment.path {
            candidates.extend(names.iter().map(|name| folder.join(name)));
        }
        let installed = [".exe", ".cmd"].map(|extension| {
            if has_extension {
                program.to_owned()
            } else {
                format!("{program}{extension}")
            }
        });
        if let Some(home) = &environment.home {
            candidates.extend(
                installed
                    .iter()
                    .map(|name| home.join(".local").join("bin").join(name)),
            );
        }
        if let Some(appdata) = &environment.appdata {
            candidates.extend(installed.iter().map(|name| appdata.join("npm").join(name)));
        }
        if let Some(home) = &environment.home {
            candidates.extend(
                installed
                    .iter()
                    .map(|name| home.join(".claude").join("local").join(name)),
            );
        }
    } else {
        candidates.extend(environment.path.iter().map(|folder| folder.join(program)));
        if let Some(home) = &environment.home {
            candidates.push(home.join(".claude").join("local").join(program));
        }
        candidates.push(PathBuf::from("/opt/homebrew/bin").join(program));
        candidates.push(PathBuf::from("/usr/local/bin").join(program));
        if let Some(home) = &environment.home {
            candidates.push(home.join(".local").join("bin").join(program));
            candidates.push(home.join(".npm-global").join("bin").join(program));
        }
    }
    let mut seen = std::collections::HashSet::new();
    candidates.retain(|candidate| seen.insert(candidate.clone()));
    candidates
}

#[cfg(test)]
mod tests {
    use super::*;

    fn windows_environment() -> SearchEnvironment {
        SearchEnvironment {
            path: vec![
                PathBuf::from(r"C:\Windows\system32"),
                PathBuf::from(r"C:\Tools"),
            ],
            pathext: Some(String::from(".COM;.EXE;.BAT;.CMD")),
            home: Some(PathBuf::from(r"C:\Users\ana")),
            appdata: Some(PathBuf::from(r"C:\Users\ana\AppData\Roaming")),
        }
    }

    #[test]
    fn windows_searches_path_with_every_extension_then_the_install_places() {
        let candidates = program_candidates("claude", &windows_environment(), true);
        let shown: Vec<String> = candidates
            .iter()
            .map(|path| path.to_string_lossy().replace('/', "\\"))
            .collect();
        assert_eq!(shown[0], r"C:\Windows\system32\claude.com");
        assert_eq!(shown[3], r"C:\Windows\system32\claude.cmd");
        assert_eq!(shown[4], r"C:\Tools\claude.com");
        assert_eq!(
            &shown[8..],
            [
                r"C:\Users\ana\.local\bin\claude.exe",
                r"C:\Users\ana\.local\bin\claude.cmd",
                r"C:\Users\ana\AppData\Roaming\npm\claude.exe",
                r"C:\Users\ana\AppData\Roaming\npm\claude.cmd",
                r"C:\Users\ana\.claude\local\claude.exe",
                r"C:\Users\ana\.claude\local\claude.cmd",
            ]
        );
        assert!(
            !shown.iter().any(|path| !path.contains('\\')),
            "never the current folder"
        );
    }

    #[test]
    fn a_name_with_an_extension_is_taken_as_given() {
        let candidates = program_candidates("npx.cmd", &windows_environment(), true);
        assert!(
            candidates.iter().all(|path| path.ends_with("npx.cmd")),
            "{candidates:?}"
        );
    }

    #[test]
    fn pathext_falls_back_to_cmd_s_default() {
        assert_eq!(windows_extensions(None), [".com", ".exe", ".bat", ".cmd"]);
        assert_eq!(
            windows_extensions(Some(" ; ")),
            [".com", ".exe", ".bat", ".cmd"]
        );
        assert_eq!(windows_extensions(Some(".EXE;.PS1")), [".exe", ".ps1"]);
    }

    #[test]
    fn elsewhere_path_comes_first_then_macos_s_places() {
        let environment = SearchEnvironment {
            path: vec![PathBuf::from("/usr/bin")],
            home: Some(PathBuf::from("/home/ana")),
            ..Default::default()
        };
        let candidates = program_candidates("claude", &environment, false);
        assert_eq!(candidates[0], PathBuf::from("/usr/bin/claude"));
        assert_eq!(
            candidates[1],
            PathBuf::from("/home/ana/.claude/local/claude")
        );
        assert_eq!(
            candidates.last(),
            Some(&PathBuf::from("/home/ana/.npm-global/bin/claude"))
        );
    }

    #[test]
    fn batch_files_are_npm_shims() {
        assert!(is_batch_file(std::path::Path::new(r"C:\npm\claude.cmd")));
        assert!(is_batch_file(std::path::Path::new("x.BAT")));
        assert!(!is_batch_file(std::path::Path::new("claude.exe")));
        assert!(program_candidates("  ", &windows_environment(), true).is_empty());
    }
}
