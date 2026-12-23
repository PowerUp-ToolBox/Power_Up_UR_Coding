//! The release bundle's config (#182, DESIGN v2.48): what the Linux
//! packages carry exists, and the deb's post-install script only prints
//! the udev note, so no rule is ever installed silently.

use std::path::{Path, PathBuf};

use serde_json::Value;

fn app_dir() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR"))
}

fn release_config() -> Value {
    let path = app_dir().join("tauri.release.conf.json");
    let text = std::fs::read_to_string(&path).unwrap_or_else(|e| panic!("{}: {e}", path.display()));
    serde_json::from_str(&text).unwrap_or_else(|e| panic!("{e}"))
}

fn exists(relative: &str) -> bool {
    Path::new(&app_dir()).join(relative).is_file()
}

#[test]
fn the_linux_packages_carry_the_udev_templates() {
    let config = release_config();
    let bundle = &config["bundle"];
    assert_eq!(bundle["active"], true);
    assert_eq!(bundle["targets"], serde_json::json!(["deb", "appimage"]));
    for package in ["deb", "appimage"] {
        let files = bundle["linux"][package]["files"]
            .as_object()
            .unwrap_or_else(|| panic!("{package} has no files"));
        for rule in ["70-powerup-controllers.rules", "71-powerup-uinput.rules"] {
            let source = files
                .get(&format!("/usr/share/powerup/udev/{rule}"))
                .and_then(Value::as_str)
                .unwrap_or_else(|| panic!("{package} lacks {rule}"));
            assert!(exists(source), "{package}: {source}");
        }
        assert!(
            files.keys().all(|target| !target.starts_with("/etc/")),
            "{package} installs no rule itself"
        );
        for source in files.values().filter_map(Value::as_str) {
            assert!(exists(source), "{package}: {source}");
        }
    }
    let script = bundle["linux"]["deb"]["postInstallScript"]
        .as_str()
        .unwrap_or_default();
    assert!(exists(script), "{script}");
}

#[test]
fn the_deb_note_only_prints() {
    let config = release_config();
    let script = config["bundle"]["linux"]["deb"]["postInstallScript"]
        .as_str()
        .unwrap_or_default();
    let text = std::fs::read_to_string(app_dir().join(script)).unwrap_or_else(|e| panic!("{e}"));
    assert!(text.contains("sudo cp /usr/share/powerup/udev/70-powerup-controllers.rules"));
    assert!(
        text.contains("any program you run type into"),
        "the uinput rule's warning"
    );
    // Outside the note's here-document, the script runs only `cat` and
    // `exit`.
    let mut in_note = false;
    for line in text.lines().map(str::trim) {
        if in_note {
            in_note = line != "NOTE";
            continue;
        }
        if line.is_empty() || line.starts_with('#') {
            continue;
        }
        if line == "cat <<'NOTE'" {
            in_note = true;
        } else {
            assert_eq!(line, "exit 0", "the post-install script runs: {line}");
        }
    }
    assert!(!in_note, "the note is closed");
}
