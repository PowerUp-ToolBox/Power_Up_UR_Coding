//! The Controller and Output slots in the app (#174, DESIGN v2.40): stand-ins
//! for a system without them, and the controller names the window shows.
//! The slot rule itself is the core's (`slots::select_active_controller`).

use powerup_core::platform::{
    ConnectedDevice, ControllerEvent, ControllerHost, PlatformError, PlatformResult,
    SpeechSynthesizer, Voice,
};

/// No controller support: nothing ever connects.
#[derive(Debug, Default)]
pub struct NoControllers;

impl ControllerHost for NoControllers {
    fn connected(&self) -> Vec<ConnectedDevice> {
        Vec::new()
    }
    fn poll(&mut self) -> Vec<ControllerEvent> {
        Vec::new()
    }
    fn set_light(&mut self, _device: &str, _rgb: [f64; 3]) {}
    fn rumble(&mut self, _device: &str, _intensity: f64, _seconds: f64) {}
}

/// No speech output: every reply stays on screen.
#[derive(Debug, Default)]
pub struct NoSpeech;

impl SpeechSynthesizer for NoSpeech {
    fn voices(&self) -> Vec<Voice> {
        Vec::new()
    }
    fn speak(&mut self, _text: &str, _voice: Option<&str>, _rate: f64) -> PlatformResult<()> {
        Err(PlatformError::Unsupported(String::from(
            "there is no speech output on this system yet",
        )))
    }
    fn stop(&mut self) {}
    fn is_speaking(&self) -> bool {
        false
    }
}

/// The picker name of a controller id: `<kind>/<name>` reads as the name,
/// `<kind>/<name>#2` as "<name> 2" (macOS `ControllerService.displayName`).
pub fn display_name_for_id(id: &str) -> String {
    let Some((_, name)) = id.split_once('/') else {
        return id.to_owned();
    };
    if name.is_empty() {
        return id.to_owned();
    }
    if let Some((base, ordinal)) = name.rsplit_once('#') {
        let spaced = base.chars().last().is_some_and(char::is_whitespace);
        if !base.is_empty() && !spaced && ordinal.parse::<u32>().is_ok_and(|n| n >= 2) {
            return format!("{base} {ordinal}");
        }
    }
    name.to_owned()
}

/// Why the Controller slot is empty while a controller is connected: it is
/// pinned to one that is away (HK-047, macOS `pinnedControllerAwayNote`).
/// `name` names the pin as the Controller picker does, so both say the
/// same (a registered device's is its profile's name, DESIGN v2.63 D).
pub fn pinned_away_note(
    connected: &[ConnectedDevice],
    active: Option<&str>,
    pinned: Option<&str>,
    name: impl FnOnce(&str) -> String,
) -> Option<String> {
    let pinned = pinned?;
    if active.is_some() || connected.is_empty() || connected.iter().any(|pad| pad.id == pinned) {
        return None;
    }
    Some(format!(
        "{} isn't connected — choose Automatic in Settings → Devices to use another controller",
        name(pinned)
    ))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn pad(id: &str) -> ConnectedDevice {
        ConnectedDevice {
            id: id.to_owned(),
            profile_id: String::from("dualsense"),
            display_name: display_name_for_id(id),
            ..Default::default()
        }
    }

    #[test]
    fn display_names_read_as_macos_writes_them() {
        assert_eq!(display_name_for_id("dualsense/DualSense"), "DualSense");
        assert_eq!(display_name_for_id("dualsense/DualSense#2"), "DualSense 2");
        assert_eq!(display_name_for_id("dualsense/DualSense#1"), "DualSense#1");
        assert_eq!(display_name_for_id("dualsense/Pad #2"), "Pad #2");
        assert_eq!(display_name_for_id("plain"), "plain");
        assert_eq!(display_name_for_id("kind/"), "kind/");
    }

    #[test]
    fn the_away_note_shows_only_when_a_pin_empties_the_slot() {
        let connected = [pad("dualsense/DualSense#2")];
        assert_eq!(
            pinned_away_note(
                &connected,
                None,
                Some("dualsense/DualSense"),
                display_name_for_id
            )
            .as_deref(),
            Some("DualSense isn't connected — choose Automatic in Settings → Devices to use another controller")
        );
        assert_eq!(
            pinned_away_note(&connected, None, None, display_name_for_id),
            None,
            "Automatic"
        );
        assert_eq!(
            pinned_away_note(&[], None, Some("x/y"), display_name_for_id),
            None,
            "nothing connected: pairing steps"
        );
        assert_eq!(
            pinned_away_note(
                &connected,
                Some("dualsense/DualSense#2"),
                Some("dualsense/DualSense#2"),
                display_name_for_id
            ),
            None
        );
    }
}
