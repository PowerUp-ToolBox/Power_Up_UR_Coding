//! Plays `Tests/Fixtures/linux/probe.json` against the capability probe,
//! and checks the Linux guide's matrix against the same table, so the
//! documentation cannot drift from the code (spec #104 story 11).
//!
//! `POWERUP_WRITE_MATRIX=1 cargo test -p powerup-platform-linux` rewrites
//! the matrix from the table.

use std::fs;
use std::path::PathBuf;

use powerup_platform_linux::probe::{probe, KeysPath, MediaKeysPath, Session, TypingPath};
use serde_json::Value;

fn repo() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../..")
}

fn table() -> Value {
    let path = repo().join("Tests/Fixtures/linux/probe.json");
    let text = fs::read_to_string(&path).unwrap_or_else(|e| panic!("{}: {e}", path.display()));
    serde_json::from_str(&text).unwrap_or_else(|e| panic!("{}: {e}", path.display()))
}

fn cases() -> Vec<Value> {
    table()["cases"].as_array().cloned().unwrap_or_default()
}

#[test]
fn every_probe_case_matches() {
    let cases = cases();
    assert!(
        cases.len() >= 5,
        "the table covers X11, GNOME, KDE, wlroots and unknown"
    );
    for case in cases {
        let name = case["name"].as_str().unwrap_or_default();
        let session: Session =
            serde_json::from_value(case["input"].clone()).unwrap_or_else(|e| panic!("{name}: {e}"));
        let answer = serde_json::to_value(probe(&session)).unwrap_or_else(|e| panic!("{e}"));
        assert_eq!(answer, case["expected"], "{name}");
    }
}

#[test]
fn the_environment_is_read_as_the_probe_reads_it() {
    let session = Session::from_env(|name| match name {
        "XDG_SESSION_TYPE" => Some(String::from("wayland")),
        "XDG_CURRENT_DESKTOP" => Some(String::from("KDE")),
        _ => None,
    });
    let answer = probe(&session);
    assert_eq!(
        answer.typing,
        TypingPath::Unsupported,
        "no portal was found"
    );
    assert_eq!(answer.keys, KeysPath::Unavailable);
    assert_eq!(answer.media_keys, MediaKeysPath::Unavailable);
}

#[test]
fn media_keys_are_taken_only_on_x11() {
    for case in cases() {
        let name = case["name"].as_str().unwrap_or_default();
        let expected = &case["expected"];
        let x11 = expected["sessionType"] == "x11";
        let wanted = if x11 { "x11Grabs" } else { "unavailable" };
        assert_eq!(expected["mediaKeys"], wanted, "{name}");
    }
}

fn typing_label(typing: &str) -> &'static str {
    match typing {
        "xtest" => "Yes (XTEST)",
        "portal" => "After your desktop's prompt (Remote Desktop portal)",
        "uinput" => "After you allow the virtual keyboard (uinput)",
        _ => "No: use cmux",
    }
}

fn keys_label(keys: &str) -> &'static str {
    match keys {
        "x11Grabs" => "Yes (key grabs)",
        "portal" => "Yes (Global Shortcuts portal)",
        _ => "No",
    }
}

fn media_keys_label(media_keys: &str) -> &'static str {
    match media_keys {
        "x11Grabs" => "Yes (key grabs, mapped keys only)",
        _ => "No",
    }
}

const BEGIN: &str = "<!-- probe-matrix:begin (generated from Tests/Fixtures/linux/probe.json) -->";
const END: &str = "<!-- probe-matrix:end -->";

fn matrix() -> String {
    let mut text = String::from(
        "| Session | Typing into other apps | F13–F24 keys | Media keys | What PowerUp says |\n|---|---|---|---|---|\n",
    );
    for case in cases() {
        let expected = &case["expected"];
        text.push_str(&format!(
            "| {} | {} | {} | {} | {} |\n",
            case["name"].as_str().unwrap_or_default(),
            typing_label(expected["typing"].as_str().unwrap_or_default()),
            keys_label(expected["keys"].as_str().unwrap_or_default()),
            media_keys_label(expected["mediaKeys"].as_str().unwrap_or_default()),
            expected["message"].as_str().unwrap_or_default(),
        ));
    }
    text
}

#[test]
fn the_linux_guide_matrix_matches_the_table() {
    let path = repo().join("docs/windows-linux.md");
    // A Windows checkout may have CRLF line endings; the matrix is
    // compared as lines.
    let doc = fs::read_to_string(&path)
        .unwrap_or_else(|e| panic!("{}: {e}", path.display()))
        .replace("\r\n", "\n");
    let (Some(begin), Some(end)) = (doc.find(BEGIN), doc.find(END)) else {
        panic!("{}: the probe matrix markers are missing", path.display());
    };
    let current = &doc[begin + BEGIN.len()..end];
    let wanted = format!("\n{}", matrix());
    if current != wanted {
        if std::env::var_os("POWERUP_WRITE_MATRIX").is_some() {
            let updated = format!("{}{BEGIN}{wanted}{}", &doc[..begin], &doc[end..]);
            fs::write(&path, updated).unwrap_or_else(|e| panic!("{e}"));
            return;
        }
        panic!(
            "docs/windows-linux.md's matrix differs from Tests/Fixtures/linux/probe.json; \
             run POWERUP_WRITE_MATRIX=1 cargo test -p powerup-platform-linux"
        );
    }
}
