//! Finding the speech engine (#172, DESIGN v2.38): whisper.cpp's
//! `whisper-cli` beside the app or on PATH, and a model the person
//! downloaded (DESIGN v2.35: never fetched on its own).

use std::path::{Path, PathBuf};

use powerup_core::platform::ModelStore;

/// The models dictation uses, best first.
pub const MODEL_PREFERENCE: [&str; 2] = ["small", "base"];

/// The engine's executable name on this OS.
pub fn cli_name() -> &'static str {
    if cfg!(windows) {
        "whisper-cli.exe"
    } else {
        "whisper-cli"
    }
}

/// `whisper-cli` and the model to run it with, or the friendly reason
/// dictation can't run yet. `beside_app` is the app's own folder;
/// `on_path` what the process host resolved for `whisper-cli`.
pub fn find_engine(
    beside_app: Option<&Path>,
    on_path: Option<PathBuf>,
    models: &dyn ModelStore,
) -> Result<(PathBuf, PathBuf), String> {
    let cli = beside_app
        .map(|folder| folder.join(cli_name()))
        .filter(|path| path.is_file())
        .or(on_path)
        .ok_or_else(|| {
            String::from(
                "Dictation needs whisper.cpp's whisper-cli. Put it next to PowerUp or on your PATH (docs/voice.md).",
            )
        })?;
    let model = MODEL_PREFERENCE
        .iter()
        .find_map(|id| models.path(id))
        .ok_or_else(|| {
            String::from(
                "Dictation needs a speech model, downloaded once (about 150 to 490 MB). See docs/voice.md.",
            )
        })?;
    Ok((cli, model))
}

#[cfg(test)]
mod tests {
    use super::*;
    use powerup_core::platform::mock::MockModels;
    use powerup_core::platform::ModelInfo;

    fn sandbox(name: &str) -> PathBuf {
        let folder =
            std::env::temp_dir().join(format!("powerup-app-voice-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&folder);
        std::fs::create_dir_all(&folder).unwrap();
        folder
    }

    fn models(installed: &[&str]) -> MockModels {
        MockModels {
            models: ["base", "small"]
                .iter()
                .map(|id| ModelInfo {
                    id: (*id).to_owned(),
                    bytes: 1,
                    installed: installed.contains(id),
                })
                .collect(),
            calls: Vec::new(),
        }
    }

    #[test]
    fn the_engine_beside_the_app_wins_and_small_is_preferred() {
        let folder = sandbox("beside");
        std::fs::write(folder.join(cli_name()), b"").unwrap();
        let on_path = Some(PathBuf::from("/elsewhere/whisper-cli"));
        let (cli, model) =
            find_engine(Some(&folder), on_path, &models(&["base", "small"])).unwrap();
        assert_eq!(cli, folder.join(cli_name()));
        assert_eq!(model, PathBuf::from("mock/models/small"));
        let _ = std::fs::remove_dir_all(&folder);
    }

    #[test]
    fn what_is_missing_is_said_plainly() {
        let folder = sandbox("missing");
        let error = find_engine(Some(&folder), None, &models(&[])).unwrap_err();
        assert!(error.contains("whisper-cli"), "{error}");
        let on_path = || Some(PathBuf::from("/bin/whisper-cli"));
        let error = find_engine(Some(&folder), on_path(), &models(&[])).unwrap_err();
        assert!(error.contains("speech model"), "{error}");
        let (cli, model) = find_engine(None, on_path(), &models(&["base"])).unwrap();
        assert_eq!(
            (cli, model),
            (
                PathBuf::from("/bin/whisper-cli"),
                PathBuf::from("mock/models/base")
            )
        );
        let _ = std::fs::remove_dir_all(&folder);
    }
}
