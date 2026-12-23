//! The remote typing path on Windows, from the shared fixtures to the key
//! events (#166, DESIGN v2.32).

use powerup_core::platform::drive::typing_plan;
use powerup_platform_windows::injector::{inputs_for, WinInput};
use serde_json::Value;

fn typed(inputs: &[WinInput]) -> String {
    let units: Vec<u16> = inputs
        .iter()
        .filter_map(|input| match input {
            WinInput::Unicode { unit, down: true } => Some(*unit),
            _ => None,
        })
        .collect();
    String::from_utf16(&units).unwrap_or_else(|error| panic!("a pair was split: {error}"))
}

/// The 1.3 line-break table (`text-safety/line-breaks.json`): what the
/// Windows injector types for each dictation is the flattened text, unit
/// for unit, and Enter only when submitting.
#[test]
fn the_line_break_fixtures_drive_the_injector() {
    let path = concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/../../Tests/Fixtures/text-safety/line-breaks.json"
    );
    let text = std::fs::read_to_string(path).unwrap_or_else(|error| panic!("{path}: {error}"));
    let table: Value =
        serde_json::from_str(&text).unwrap_or_else(|error| panic!("{path}: {error}"));
    let cases = table["cases"]
        .as_array()
        .unwrap_or_else(|| panic!("{path}: no cases"));
    assert!(!cases.is_empty());
    for case in cases {
        let name = case["name"].as_str().unwrap_or_default();
        let input = case["input"]
            .as_str()
            .unwrap_or_else(|| panic!("{name}: input"));
        let expected = case["expected"]
            .as_str()
            .unwrap_or_else(|| panic!("{name}: expected"));
        for submit in [false, true] {
            let inputs = inputs_for(&typing_plan(input, submit), &[]);
            let typed_text = typed(&inputs);
            // A dictation that flattens to blanks types nothing at all.
            let expected_text = if expected.trim().is_empty() {
                ""
            } else {
                expected
            };
            assert_eq!(typed_text, expected_text, "{name} (submit {submit})");
            let enters = inputs
                .iter()
                .filter(|input| {
                    matches!(
                        input,
                        WinInput::Key {
                            vk: 0x0D,
                            down: true
                        }
                    )
                })
                .count();
            let expected_enters = usize::from(submit && !expected_text.is_empty());
            assert_eq!(
                enters, expected_enters,
                "{name} (submit {submit}): Enter count"
            );
        }
    }
}
