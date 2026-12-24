//! Controller wire formats for the platform adapters that talk to the pads
//! themselves (DESIGN v2.31): the DualSense's HID input and output reports
//! and XInput's button word, turned into the built-in profiles' control ids,
//! and the battery each reports (DESIGN v2.64 B, v2.70).
//! Pure bytes in, ids out, so every rule here is tested without a pad; the
//! Windows adapter (and later Linux's) only does the reading and writing.
//!
//! The layouts are the ones Linux's `hid-playstation` driver uses, which
//! Sony's pads have followed since 2020.

use std::collections::BTreeSet;

use crate::platform::ControllerEvent;
use crate::profile::{DUALSENSE_CONTROL_IDS, XBOX_CONTROL_IDS};

/// Sony's USB vendor id.
pub const SONY_VENDOR_ID: u16 = 0x054C;
/// The DualSense and the DualSense Edge.
pub const DUALSENSE_PRODUCT_IDS: [u16; 2] = [0x0CE6, 0x0DF2];

/// Whether a HID device is a DualSense, by its USB ids.
pub fn is_dualsense(vendor_id: u16, product_id: u16) -> bool {
    vendor_id == SONY_VENDOR_ID && DUALSENSE_PRODUCT_IDS.contains(&product_id)
}

/// The DualShock 4 (the first model and the second).
pub const DUALSHOCK4_PRODUCT_IDS: [u16; 2] = [0x05C4, 0x09CC];
/// Microsoft: every Xbox pad.
pub const MICROSOFT_VENDOR_ID: u16 = 0x045E;

/// The built-in profile a pad gets from its USB ids, on Windows and Linux
/// alike (#187, DESIGN v2.49): the macOS rule (DESIGN v2.20) in ids. A
/// DualSense, its Edge and a DualShock 4 (the same buttons and touchpad)
/// are `dualsense`; Microsoft's pads `xbox`; any other pad
/// `generic-gamepad`, so a cheap pad is never named as a PS5 one.
pub fn profile_for_ids(vendor_id: u16, product_id: u16) -> &'static str {
    use crate::profile::{DUALSENSE_PROFILE_ID, GENERIC_GAMEPAD_PROFILE_ID, XBOX_PROFILE_ID};
    if is_dualsense(vendor_id, product_id)
        || (vendor_id == SONY_VENDOR_ID && DUALSHOCK4_PRODUCT_IDS.contains(&product_id))
    {
        DUALSENSE_PROFILE_ID
    } else if vendor_id == MICROSOFT_VENDOR_ID {
        XBOX_PROFILE_ID
    } else {
        GENERIC_GAMEPAD_PROFILE_ID
    }
}

/// How a DualSense is connected; the report layouts differ.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Transport {
    Usb,
    Bluetooth,
}

impl Transport {
    /// From the HID input report length the system gives: 64 over USB,
    /// 78 over Bluetooth.
    pub fn from_input_report_length(length: usize) -> Transport {
        if length >= 78 {
            Transport::Bluetooth
        } else {
            Transport::Usb
        }
    }
}

/// The HID feature report that switches a DualSense on Bluetooth from its
/// short report (no triggers, no touchpad) to the full one: reading it is
/// enough. 41 bytes with the id.
pub const DUALSENSE_CALIBRATION_FEATURE: (u8, usize) = (0x05, 41);

/// The controls held in a report's three button bytes: the d-pad hat in
/// the low nibble of the first, then the buttons, as `hid-playstation`
/// reads them.
fn dualsense_buttons(buttons: [u8; 3]) -> Vec<&'static str> {
    let [first, second, third] = buttons;
    let mut pressed = BTreeSet::new();
    // Hat: 0 up, then clockwise in eighths; 8 (or more) is centered.
    let hat = first & 0x0F;
    let (up, right, down, left) = match hat {
        0 => (true, false, false, false),
        1 => (true, true, false, false),
        2 => (false, true, false, false),
        3 => (false, true, true, false),
        4 => (false, false, true, false),
        5 => (false, false, true, true),
        6 => (false, false, false, true),
        7 => (true, false, false, true),
        _ => (false, false, false, false),
    };
    let bits: [(bool, &str); 18] = [
        (first & 0x20 != 0, "cross"),
        (first & 0x40 != 0, "circle"),
        (first & 0x10 != 0, "square"),
        (first & 0x80 != 0, "triangle"),
        (up, "dpadUp"),
        (down, "dpadDown"),
        (left, "dpadLeft"),
        (right, "dpadRight"),
        (second & 0x01 != 0, "l1"),
        (second & 0x02 != 0, "r1"),
        // The digital trigger bits: the pad's own press threshold, as
        // GameController's `isPressed` is on macOS.
        (second & 0x04 != 0, "l2"),
        (second & 0x08 != 0, "r2"),
        (second & 0x40 != 0, "l3"),
        (second & 0x80 != 0, "r3"),
        (second & 0x10 != 0, "create"),
        (second & 0x20 != 0, "options"),
        (third & 0x02 != 0, "touchpad"),
        (third & 0x01 != 0, "ps"),
    ];
    for (down, id) in bits {
        if down {
            pressed.insert(id);
        }
    }
    // Profile order, so a caller's list reads like the mapping editor.
    DUALSENSE_CONTROL_IDS
        .iter()
        .copied()
        .filter(|id| pressed.contains(id))
        .collect()
}

/// The DualSense controls held down in one input report, in profile order,
/// or `None` for a report that is not an input report (or too short).
///
/// - USB: report `0x01`, 64 bytes; buttons at bytes 8 to 10.
/// - Bluetooth full: report `0x31`, 78 bytes; one more header byte, so
///   buttons at 9 to 11.
/// - Bluetooth short: report `0x01` under 64 bytes, before the
///   calibration read; buttons at 5 to 7.
pub fn dualsense_pressed(report: &[u8]) -> Option<Vec<&'static str>> {
    let start = match (report.first(), report.len()) {
        (Some(0x01), length) if length >= 64 => 8,
        (Some(0x01), length) if length >= 10 => 5,
        (Some(0x31), length) if length >= 12 => 9,
        _ => return None,
    };
    let buttons = report.get(start..start + 3)?;
    Some(dualsense_buttons([buttons[0], buttons[1], buttons[2]]))
}

/// The battery a DualSense input report carries (DESIGN v2.64 B): the
/// level 0 to 1 and whether it is charging, or `None` for a report with no
/// status byte or a charge state that is an error.
///
/// The status byte is at offset 52 of the input report's body, as
/// `hid-playstation` reads it: index 53 of USB report `0x01` (64 bytes)
/// and index 54 of Bluetooth report `0x31` (one more header byte). The
/// short Bluetooth report has none. Its low nibble is the level in tenths
/// (`min(n * 10 + 5, 100)` percent) and its high nibble the charge state:
/// 0 discharging, 1 charging, 2 full (100%, not charging). Anything else
/// (voltage, temperature or charging errors) is no reading.
pub fn dualsense_battery(report: &[u8]) -> Option<(f64, bool)> {
    let index = match (report.first(), report.len()) {
        (Some(0x01), length) if length >= 64 => 53,
        (Some(0x31), length) if length >= 55 => 54,
        _ => return None,
    };
    let status = *report.get(index)?;
    let tenths = f64::from((status & 0x0F) * 10 + 5).min(100.0);
    match status >> 4 {
        0 => Some((tenths / 100.0, false)),
        1 => Some((tenths / 100.0, true)),
        2 => Some((1.0, false)),
        _ => None,
    }
}

/// The battery reported last for one pad, so a report that changes it is
/// passed on and the hundreds a second that repeat it are not (DESIGN
/// v2.64 B). A report with no reading keeps the last one.
#[derive(Debug, Clone, Copy, Default, PartialEq)]
pub struct BatteryTracker {
    last: Option<(f64, bool)>,
}

impl BatteryTracker {
    /// The pad's battery from this report, only when it differs from the
    /// last one reported.
    pub fn update(&mut self, report: &[u8]) -> Option<(f64, bool)> {
        let now = dualsense_battery(report)?;
        if self.last == Some(now) {
            return None;
        }
        self.last = Some(now);
        Some(now)
    }
}

/// What a pad says about its power (DESIGN v2.70): a battery reading, or
/// that it is on a cable with no battery of its own.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum PadPower {
    Battery { level: f64, charging: bool },
    Wired,
}

impl PadPower {
    /// The controller event that reports it for `device`.
    pub fn event(self, device: &str) -> ControllerEvent {
        match self {
            PadPower::Battery { level, charging } => ControllerEvent::Battery {
                device: device.to_owned(),
                level,
                charging,
            },
            PadPower::Wired => ControllerEvent::Wired {
                device: device.to_owned(),
            },
        }
    }
}

/// The power reported last for one pad, so only a change is passed on
/// (DESIGN v2.70 A): the adapters ask once a second and each event redraws
/// the status. No reading keeps the last one, as [`BatteryTracker`] does.
#[derive(Debug, Clone, Copy, Default, PartialEq)]
pub struct PowerTracker {
    last: Option<PadPower>,
}

impl PowerTracker {
    /// `now`, only when it is a reading that differs from the last one.
    pub fn update(&mut self, now: Option<PadPower>) -> Option<PadPower> {
        let now = now?;
        if self.last == Some(now) {
            return None;
        }
        self.last = Some(now);
        Some(now)
    }
}

/// XInput's `BATTERY_TYPE_*` values (`XINPUT_BATTERY_INFORMATION`), kept
/// here so the rule is tested on every OS; the Windows adapter checks them
/// against `windows-sys`'s.
pub const XINPUT_BATTERY_TYPE_DISCONNECTED: u8 = 0;
pub const XINPUT_BATTERY_TYPE_WIRED: u8 = 1;
pub const XINPUT_BATTERY_TYPE_ALKALINE: u8 = 2;
pub const XINPUT_BATTERY_TYPE_NIMH: u8 = 3;
pub const XINPUT_BATTERY_TYPE_UNKNOWN: u8 = 0xFF;
/// XInput's `BATTERY_LEVEL_*` values.
pub const XINPUT_BATTERY_LEVEL_EMPTY: u8 = 0;
pub const XINPUT_BATTERY_LEVEL_LOW: u8 = 1;
pub const XINPUT_BATTERY_LEVEL_MEDIUM: u8 = 2;
pub const XINPUT_BATTERY_LEVEL_FULL: u8 = 3;

/// The level each XInput band shows (DESIGN v2.70 B and F): a choice, not
/// a measurement, since XInput reports four levels. Each lands in a
/// different gauge tint (red under 15%, amber under 35%, green).
pub const XINPUT_BAND_EMPTY: f64 = 0.10;
pub const XINPUT_BAND_LOW: f64 = 0.30;
pub const XINPUT_BAND_MEDIUM: f64 = 0.65;
pub const XINPUT_BAND_FULL: f64 = 1.00;

/// An XInput pad's power from `XInputGetBatteryInformation` (DESIGN v2.70
/// B): wired is [`PadPower::Wired`] whatever the level; an alkaline or NiMH
/// battery is its band, never charging (XInput has no such flag); a
/// disconnected or unknown battery, another type or a level past full is
/// no reading.
pub fn xinput_battery(battery_type: u8, battery_level: u8) -> Option<PadPower> {
    match battery_type {
        XINPUT_BATTERY_TYPE_WIRED => Some(PadPower::Wired),
        XINPUT_BATTERY_TYPE_ALKALINE | XINPUT_BATTERY_TYPE_NIMH => {
            let level = match battery_level {
                XINPUT_BATTERY_LEVEL_EMPTY => XINPUT_BAND_EMPTY,
                XINPUT_BATTERY_LEVEL_LOW => XINPUT_BAND_LOW,
                XINPUT_BATTERY_LEVEL_MEDIUM => XINPUT_BAND_MEDIUM,
                XINPUT_BATTERY_LEVEL_FULL => XINPUT_BAND_FULL,
                _ => return None,
            };
            Some(PadPower::Battery {
                level,
                charging: false,
            })
        }
        _ => None,
    }
}

/// A channel 0 to 1 as a byte; NaN is off.
fn channel(value: f64) -> u8 {
    if value.is_nan() {
        return 0;
    }
    (value.clamp(0.0, 1.0) * 255.0).round() as u8
}

/// One DualSense output report: the light bar's color and both rumble
/// motors (0 stops them). Every report carries both, so a rumble never
/// resets the light.
///
/// - USB: report `0x02`, 48 bytes.
/// - Bluetooth: report `0x31`, 78 bytes, with the 4-bit sequence number
///   and the CRC-32 the pad checks (over `0xA2` and the first 74 bytes).
pub fn dualsense_output_report(
    transport: Transport,
    sequence: u8,
    light: [f64; 3],
    rumble: f64,
) -> Vec<u8> {
    // The common part, 47 bytes.
    let mut common = [0u8; 47];
    common[0] = 0x01 | 0x02; // compatible vibration, haptics select
    common[1] = 0x04; // light bar control
    let motor = channel(rumble);
    common[2] = motor; // right (small)
    common[3] = motor; // left (large)
    common[44] = channel(light[0]);
    common[45] = channel(light[1]);
    common[46] = channel(light[2]);
    match transport {
        Transport::Usb => {
            let mut report = Vec::with_capacity(48);
            report.push(0x02);
            report.extend_from_slice(&common);
            report
        }
        Transport::Bluetooth => {
            let mut report = vec![0u8; 78];
            report[0] = 0x31;
            report[1] = (sequence & 0x0F) << 4;
            report[2] = 0x10; // "HID output" tag
            report[3..50].copy_from_slice(&common);
            let mut seeded = Vec::with_capacity(75);
            seeded.push(0xA2);
            seeded.extend_from_slice(&report[..74]);
            report[74..78].copy_from_slice(&crc32(&seeded).to_le_bytes());
            report
        }
    }
}

/// CRC-32 (IEEE 802.3, the zlib one), bitwise: reports are short.
pub fn crc32(bytes: &[u8]) -> u32 {
    let mut crc = 0xFFFF_FFFFu32;
    for &byte in bytes {
        crc ^= u32::from(byte);
        for _ in 0..8 {
            let mask = (crc & 1).wrapping_neg();
            crc = (crc >> 1) ^ (0xEDB8_8320 & mask);
        }
    }
    !crc
}

/// XInput's trigger press threshold (`XINPUT_GAMEPAD_TRIGGER_THRESHOLD`).
pub const XINPUT_TRIGGER_THRESHOLD: u8 = 30;

/// The Xbox controls held down in one XInput state, in profile order. The
/// Xbox button is not in XInput's public state, so `guide` never shows
/// here; the S4 stack may bring it.
pub fn xinput_pressed(buttons: u16, left_trigger: u8, right_trigger: u8) -> Vec<&'static str> {
    let down = |mask: u16| buttons & mask != 0;
    let held: [(bool, &str); 16] = [
        (down(0x1000), "a"),
        (down(0x2000), "b"),
        (down(0x4000), "x"),
        (down(0x8000), "y"),
        (down(0x0001), "dpad-up"),
        (down(0x0002), "dpad-down"),
        (down(0x0004), "dpad-left"),
        (down(0x0008), "dpad-right"),
        (down(0x0100), "lb"),
        (down(0x0200), "rb"),
        (left_trigger > XINPUT_TRIGGER_THRESHOLD, "lt"),
        (right_trigger > XINPUT_TRIGGER_THRESHOLD, "rt"),
        (down(0x0040), "ls"),
        (down(0x0080), "rs"),
        (down(0x0020), "view"),
        (down(0x0010), "menu"),
    ];
    let pressed: BTreeSet<&str> = held
        .iter()
        .filter(|(down, _)| *down)
        .map(|(_, id)| *id)
        .collect();
    XBOX_CONTROL_IDS
        .iter()
        .copied()
        .filter(|id| pressed.contains(id))
        .collect()
}

/// The controls held down last time, so each new report becomes presses
/// and releases (a report repeats while nothing changes).
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct ControlTracker {
    held: BTreeSet<&'static str>,
}

impl ControlTracker {
    /// The changes from the last report to `now`: releases first, then
    /// presses, each in id order, so a release never lands after the press
    /// that replaced it.
    pub fn update(&mut self, now: &[&'static str]) -> Vec<(&'static str, bool)> {
        let now: BTreeSet<&'static str> = now.iter().copied().collect();
        let mut changes: Vec<(&'static str, bool)> =
            self.held.difference(&now).map(|id| (*id, false)).collect();
        changes.extend(now.difference(&self.held).map(|id| (*id, true)));
        self.held = now;
        changes
    }

    /// Releases for everything held, for a pad that went away mid-press
    /// (the hold rule's forced release does the rest).
    pub fn release_all(&mut self) -> Vec<(&'static str, bool)> {
        self.update(&[])
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn usb(buttons: [u8; 3]) -> Vec<u8> {
        let mut report = vec![0u8; 64];
        report[0] = 0x01;
        report[8..11].copy_from_slice(&buttons);
        report
    }

    #[test]
    fn a_centered_hat_and_no_buttons_hold_nothing() {
        assert_eq!(dualsense_pressed(&usb([0x08, 0, 0])), Some(vec![]));
    }

    #[test]
    fn every_dualsense_control_has_its_bit() {
        let all = dualsense_pressed(&usb([0xF0 | 0x08, 0xFF, 0x03])).unwrap_or_default();
        let without_dpad: Vec<&str> = DUALSENSE_CONTROL_IDS
            .iter()
            .copied()
            .filter(|id| !id.starts_with("dpad"))
            .collect();
        assert_eq!(all, without_dpad);
    }

    #[test]
    fn the_hat_s_diagonals_hold_two_directions() {
        let cases = [
            (0, vec!["dpadUp"]),
            (1, vec!["dpadUp", "dpadRight"]),
            (2, vec!["dpadRight"]),
            (3, vec!["dpadDown", "dpadRight"]),
            (4, vec!["dpadDown"]),
            (5, vec!["dpadDown", "dpadLeft"]),
            (6, vec!["dpadLeft"]),
            (7, vec!["dpadUp", "dpadLeft"]),
            (8, vec![]),
            (15, vec![]),
        ];
        for (hat, expected) in cases {
            assert_eq!(
                dualsense_pressed(&usb([hat, 0, 0])),
                Some(expected),
                "hat {hat}"
            );
        }
    }

    #[test]
    fn single_buttons_land_on_their_ids() {
        let cases: [([u8; 3], &str); 6] = [
            ([0x28, 0, 0], "cross"),
            ([0x48, 0, 0], "circle"),
            ([0x08, 0x04, 0], "l2"),
            ([0x08, 0x10, 0], "create"),
            ([0x08, 0, 0x01], "ps"),
            ([0x08, 0, 0x02], "touchpad"),
        ];
        for (buttons, id) in cases {
            assert_eq!(
                dualsense_pressed(&usb(buttons)),
                Some(vec![id]),
                "{buttons:?}"
            );
        }
    }

    #[test]
    fn bluetooth_reports_are_read_at_their_own_offsets() {
        let mut full = vec![0u8; 78];
        full[0] = 0x31;
        full[9..12].copy_from_slice(&[0x28, 0x01, 0x00]);
        assert_eq!(dualsense_pressed(&full), Some(vec!["cross", "l1"]));
        let mut short = vec![0u8; 10];
        short[0] = 0x01;
        short[5..8].copy_from_slice(&[0x48, 0x00, 0x00]);
        assert_eq!(dualsense_pressed(&short), Some(vec!["circle"]));
    }

    #[test]
    fn other_reports_are_not_input() {
        assert_eq!(dualsense_pressed(&[]), None);
        assert_eq!(dualsense_pressed(&[0x05; 41]), None);
        assert_eq!(dualsense_pressed(&[0x01, 0, 0]), None);
    }

    #[test]
    fn the_usb_output_report_carries_light_and_rumble() {
        let report = dualsense_output_report(Transport::Usb, 0, [1.0, 0.5, f64::NAN], 0.5);
        assert_eq!(report.len(), 48);
        assert_eq!(report[0], 0x02);
        assert_eq!(report[1], 0x03);
        assert_eq!(report[2], 0x04);
        assert_eq!((report[3], report[4]), (128, 128));
        assert_eq!(&report[45..48], &[255, 128, 0]);
    }

    #[test]
    fn the_bluetooth_output_report_is_sequenced_and_checksummed() {
        let report = dualsense_output_report(Transport::Bluetooth, 0x13, [0.0, 1.0, 0.2], 0.0);
        assert_eq!(report.len(), 78);
        assert_eq!(&report[..3], &[0x31, 0x30, 0x10], "sequence keeps 4 bits");
        assert_eq!(&report[47..50], &[0, 255, 51]);
        let mut seeded = vec![0xA2];
        seeded.extend_from_slice(&report[..74]);
        assert_eq!(report[74..78], crc32(&seeded).to_le_bytes());
    }

    #[test]
    fn crc32_is_zlib_s() {
        assert_eq!(crc32(b""), 0);
        assert_eq!(crc32(b"123456789"), 0xCBF4_3926);
    }

    #[test]
    fn xinput_buttons_and_triggers() {
        assert_eq!(xinput_pressed(0, 0, 0), Vec::<&str>::new());
        assert_eq!(xinput_pressed(0x1000 | 0x0010, 0, 0), vec!["a", "menu"]);
        assert_eq!(
            xinput_pressed(0, 30, 31),
            vec!["rt"],
            "past the threshold only"
        );
        assert_eq!(
            xinput_pressed(0xF3FF, 255, 255).len(),
            16,
            "every control but guide"
        );
    }

    #[test]
    fn only_dualsenses_are_dualsenses() {
        assert!(is_dualsense(0x054C, 0x0CE6));
        assert!(is_dualsense(0x054C, 0x0DF2));
        assert!(!is_dualsense(0x054C, 0x09CC));
        assert!(!is_dualsense(0x045E, 0x0CE6));
    }

    #[test]
    fn the_profile_rule_matches_the_macos_categories() {
        // DESIGN v2.20: DualSense and DualShock 4 → dualsense, Xbox One →
        // xbox, anything else → generic-gamepad.
        for (vendor, product, profile) in [
            (0x054C, 0x0CE6, "dualsense"),
            (0x054C, 0x0DF2, "dualsense"),
            (0x054C, 0x05C4, "dualsense"),
            (0x054C, 0x09CC, "dualsense"),
            (0x054C, 0x0268, "generic-gamepad"),
            (0x045E, 0x0B13, "xbox"),
            (0x045E, 0x02EA, "xbox"),
            (0x2DC8, 0x6012, "generic-gamepad"),
            (0x057E, 0x2009, "generic-gamepad"),
        ] {
            assert_eq!(
                profile_for_ids(vendor, product),
                profile,
                "{vendor:04x}:{product:04x}"
            );
        }
    }

    #[test]
    fn the_tracker_turns_reports_into_presses_and_releases() {
        let mut tracker = ControlTracker::default();
        assert_eq!(tracker.update(&["cross"]), [("cross", true)]);
        assert!(
            tracker.update(&["cross"]).is_empty(),
            "a repeated report changes nothing"
        );
        assert_eq!(
            tracker.update(&["circle"]),
            [("cross", false), ("circle", true)],
            "the release comes first"
        );
        assert_eq!(tracker.release_all(), [("circle", false)]);
        assert!(tracker.release_all().is_empty());
    }

    #[test]
    fn the_transport_follows_the_report_length() {
        assert_eq!(Transport::from_input_report_length(64), Transport::Usb);
        assert_eq!(
            Transport::from_input_report_length(78),
            Transport::Bluetooth
        );
    }

    fn usb_status(status: u8) -> Vec<u8> {
        let mut report = usb([0x08, 0, 0]);
        report[53] = status;
        report
    }

    #[test]
    fn the_battery_is_read_from_the_status_byte() {
        assert_eq!(dualsense_battery(&usb_status(0x00)), Some((0.05, false)));
        assert_eq!(dualsense_battery(&usb_status(0x05)), Some((0.55, false)));
        assert_eq!(dualsense_battery(&usb_status(0x09)), Some((0.95, false)));
        assert_eq!(
            dualsense_battery(&usb_status(0x0A)),
            Some((1.0, false)),
            "ten tenths and over read as full"
        );
        assert_eq!(dualsense_battery(&usb_status(0x0F)), Some((1.0, false)));
        assert_eq!(dualsense_battery(&usb_status(0x13)), Some((0.35, true)));
        assert_eq!(
            dualsense_battery(&usb_status(0x23)),
            Some((1.0, false)),
            "full is 100% and not charging, whatever the level nibble says"
        );
        for error in [0xA0, 0xB5, 0xF2, 0x30] {
            assert_eq!(dualsense_battery(&usb_status(error)), None, "{error:#x}");
        }
    }

    #[test]
    fn the_battery_byte_sits_one_further_on_bluetooth() {
        let mut full = vec![0u8; 78];
        full[0] = 0x31;
        full[53] = 0x22;
        full[54] = 0x17;
        assert_eq!(dualsense_battery(&full), Some((0.75, true)));
        let mut short = vec![0u8; 10];
        short[0] = 0x01;
        assert_eq!(
            dualsense_battery(&short),
            None,
            "the short report has no status"
        );
        assert_eq!(dualsense_battery(&full[..54]), None, "a cut report");
        assert_eq!(dualsense_battery(&[0x02; 64]), None, "not an input report");
        assert_eq!(dualsense_battery(&[]), None);
    }

    #[test]
    fn the_battery_tracker_passes_on_changes_only() {
        let mut tracker = BatteryTracker::default();
        assert_eq!(tracker.update(&usb_status(0x05)), Some((0.55, false)));
        assert_eq!(tracker.update(&usb_status(0x05)), None, "a repeat");
        assert_eq!(tracker.update(&usb_status(0xA0)), None, "no reading");
        assert_eq!(
            tracker.update(&usb_status(0x05)),
            None,
            "no reading keeps the last one"
        );
        assert_eq!(tracker.update(&usb_status(0x15)), Some((0.55, true)));
        assert_eq!(tracker.update(&usb_status(0x04)), Some((0.45, false)));
    }

    #[test]
    fn xinput_battery_maps_every_type_and_level() {
        let bands = [
            XINPUT_BAND_EMPTY,
            XINPUT_BAND_LOW,
            XINPUT_BAND_MEDIUM,
            XINPUT_BAND_FULL,
        ];
        for level in 0..=u8::MAX {
            assert_eq!(
                xinput_battery(XINPUT_BATTERY_TYPE_WIRED, level),
                Some(PadPower::Wired),
                "wired at level {level}"
            );
            for battery in [XINPUT_BATTERY_TYPE_ALKALINE, XINPUT_BATTERY_TYPE_NIMH] {
                let expected = bands.get(usize::from(level)).map(|band| PadPower::Battery {
                    level: *band,
                    charging: false,
                });
                assert_eq!(
                    xinput_battery(battery, level),
                    expected,
                    "type {battery} level {level}"
                );
            }
            for no_reading in [
                XINPUT_BATTERY_TYPE_DISCONNECTED,
                XINPUT_BATTERY_TYPE_UNKNOWN,
                4,
                0x80,
            ] {
                assert_eq!(
                    xinput_battery(no_reading, level),
                    None,
                    "type {no_reading:#x} level {level}"
                );
            }
        }
        assert_eq!(
            xinput_battery(XINPUT_BATTERY_TYPE_NIMH, XINPUT_BATTERY_LEVEL_MEDIUM),
            Some(PadPower::Battery {
                level: 0.65,
                charging: false
            })
        );
    }

    #[test]
    fn the_xinput_bands_land_in_three_tints() {
        // The gauge's thresholds (DESIGN v2.64 A): red under 15%, amber
        // under 35%, green otherwise; judged on the whole percent shown.
        let percent = |band: f64| (band * 100.0).round();
        assert!(percent(XINPUT_BAND_EMPTY) < 15.0);
        assert!((15.0..35.0).contains(&percent(XINPUT_BAND_LOW)));
        assert!(percent(XINPUT_BAND_MEDIUM) >= 35.0);
        assert!(percent(XINPUT_BAND_MEDIUM) < percent(XINPUT_BAND_FULL));
        assert_eq!(percent(XINPUT_BAND_FULL), 100.0);
    }

    #[test]
    fn the_power_tracker_passes_on_changes_only() {
        let mut tracker = PowerTracker::default();
        let low = PadPower::Battery {
            level: 0.30,
            charging: false,
        };
        assert_eq!(tracker.update(None), None, "nothing known yet");
        assert_eq!(tracker.update(Some(PadPower::Wired)), Some(PadPower::Wired));
        assert_eq!(tracker.update(Some(PadPower::Wired)), None, "a repeat");
        assert_eq!(tracker.update(Some(low)), Some(low), "unplugged");
        assert_eq!(tracker.update(None), None, "no reading keeps the last");
        assert_eq!(tracker.update(Some(low)), None);
        assert_eq!(tracker.update(Some(PadPower::Wired)), Some(PadPower::Wired));
    }

    #[test]
    fn pad_power_becomes_its_event() {
        assert_eq!(
            PadPower::Wired.event("Xbox"),
            ControllerEvent::Wired {
                device: String::from("Xbox")
            }
        );
        assert_eq!(
            PadPower::Battery {
                level: 0.5,
                charging: true
            }
            .event("Xbox"),
            ControllerEvent::Battery {
                device: String::from("Xbox"),
                level: 0.5,
                charging: true
            }
        );
    }
}
