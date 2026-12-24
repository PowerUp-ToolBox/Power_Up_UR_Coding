//! The Controller and Output slots in the app (#174, DESIGN v2.40): stand-ins
//! for a system without them, and the controller names the window shows.
//! The slot rule itself is the core's (`slots::select_active_controller`).
//! The Output speaker's came-and-went notes (#276, DESIGN v2.66 D) are
//! [`AvailabilityTracker`], a port of macOS `AudioAvailabilityTracker`.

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

/// What a chosen audio device did since the last check.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Availability {
    BecameUnavailable,
    BecameAvailable,
}

/// Whether the chosen audio device came or went (HK-046; macOS
/// `AudioAvailabilityTracker`). Nothing chosen (the system default) is
/// always available; a change of choice rebaselines silently, since
/// picking a device is not an unplug; only an unplug or return of the
/// same choice is a transition. Kept free of any device list, so the
/// Input slot can use it too.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AvailabilityTracker {
    last_uid: Option<String>,
    last_available: bool,
}

impl Default for AvailabilityTracker {
    fn default() -> Self {
        AvailabilityTracker {
            last_uid: None,
            last_available: true,
        }
    }
}

impl AvailabilityTracker {
    /// The transition to announce, if any, for this choice and whether it
    /// is present now.
    pub fn check(&mut self, configured: Option<&str>, available: bool) -> Option<Availability> {
        let same = configured.is_some() && configured == self.last_uid.as_deref();
        let was_available = std::mem::replace(&mut self.last_available, available);
        self.last_uid = configured.map(str::to_owned);
        if !same {
            return None;
        }
        match (was_available, available) {
            (true, false) => Some(Availability::BecameUnavailable),
            (false, true) => Some(Availability::BecameAvailable),
            _ => None,
        }
    }
}

/// The System note when the chosen speaker goes away (macOS's words).
pub const SPEAKER_GONE_NOTE: &str =
    "🔊 Your chosen speaker disconnected — speaking through the system default until it returns.";

/// The System note when the chosen speaker comes back (macOS's words).
pub fn speaker_back_note(name: Option<&str>) -> String {
    format!(
        "🔊 {} is back — speaking through it again.",
        name.unwrap_or("Your chosen speaker")
    )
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

    // The Swift AudioDeviceTests cases, ported.
    #[test]
    fn an_unplug_announces_once() {
        let mut tracker = AvailabilityTracker::default();
        assert_eq!(tracker.check(Some("out-1"), true), None);
        assert_eq!(
            tracker.check(Some("out-1"), false),
            Some(Availability::BecameUnavailable)
        );
        assert_eq!(
            tracker.check(Some("out-1"), false),
            None,
            "still gone: quiet"
        );
    }

    #[test]
    fn a_return_announces() {
        let mut tracker = AvailabilityTracker::default();
        tracker.check(Some("out-1"), true);
        tracker.check(Some("out-1"), false);
        assert_eq!(
            tracker.check(Some("out-1"), true),
            Some(Availability::BecameAvailable)
        );
        assert_eq!(tracker.check(Some("out-1"), true), None);
    }

    #[test]
    fn a_selection_change_rebaselines_silently() {
        let mut tracker = AvailabilityTracker::default();
        tracker.check(Some("out-1"), true);
        assert_eq!(
            tracker.check(Some("out-2"), false),
            None,
            "a new pick that starts out gone is not an unplug"
        );
        assert_eq!(
            tracker.check(Some("out-2"), true),
            Some(Availability::BecameAvailable)
        );
    }

    #[test]
    fn the_system_default_never_announces() {
        let mut tracker = AvailabilityTracker::default();
        assert_eq!(tracker.check(None, true), None);
        assert_eq!(tracker.check(None, false), None);
        assert_eq!(tracker.check(None, true), None);
    }

    #[test]
    fn the_speaker_notes_are_macos_words() {
        assert_eq!(
            speaker_back_note(Some("WH-1000XM4")),
            "🔊 WH-1000XM4 is back — speaking through it again."
        );
        assert_eq!(
            speaker_back_note(None),
            "🔊 Your chosen speaker is back — speaking through it again."
        );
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
