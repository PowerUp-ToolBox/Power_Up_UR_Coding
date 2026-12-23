//! Linux input events (`/dev/input/event*`) as the built-in profiles'
//! control ids (#178, DESIGN v2.44). Pure: event bytes in, held controls
//! out, so every rule here is tested on any OS; the adapter only reads.
//!
//! The codes are the kernel's (`linux/input-event-codes.h`). Three layouts:
//!
//! - **DualSense**, as `hid-playstation` reports it. The adapter uses it
//!   only when the pad's raw HID device can't be opened (no udev rule):
//!   buttons work, the light bar and rumble don't.
//! - **Xbox**, as `xpad` reports it: X is `BTN_X` and Y is `BTN_Y`, which
//!   the kernel's gamepad spec also names `BTN_NORTH` and `BTN_WEST`; xpad
//!   predates the spec, so its X (the left button) is "north".
//! - **Generic**, by the gamepad spec's positions (south, east, west,
//!   north), plus the older joystick buttons (`BTN_TRIGGER` …) as numbered
//!   buttons.

use std::collections::BTreeSet;

use powerup_core::profile::{
    DUALSENSE_CONTROL_IDS, DUALSENSE_PROFILE_ID, GENERIC_GAMEPAD_CONTROL_IDS, XBOX_CONTROL_IDS,
    XBOX_PROFILE_ID,
};

pub const EV_SYN: u16 = 0x00;
pub const EV_KEY: u16 = 0x01;
pub const EV_ABS: u16 = 0x03;
pub const EV_FF: u16 = 0x15;

pub const BTN_JOYSTICK: u16 = 0x120;
pub const BTN_GAMEPAD: u16 = 0x130;
const BTN_TRIGGER: u16 = 0x120;
const BTN_THUMB: u16 = 0x121;
const BTN_THUMB2: u16 = 0x122;
const BTN_TOP: u16 = 0x123;
const BTN_TOP2: u16 = 0x124;
const BTN_PINKIE: u16 = 0x125;
const BTN_SOUTH: u16 = 0x130;
const BTN_EAST: u16 = 0x131;
/// `BTN_NORTH` and xpad's `BTN_X`.
const BTN_0X133: u16 = 0x133;
/// `BTN_WEST` and xpad's `BTN_Y`.
const BTN_0X134: u16 = 0x134;
const BTN_TL: u16 = 0x136;
const BTN_TR: u16 = 0x137;
const BTN_TL2: u16 = 0x138;
const BTN_TR2: u16 = 0x139;
const BTN_SELECT: u16 = 0x13a;
const BTN_START: u16 = 0x13b;
const BTN_MODE: u16 = 0x13c;
const BTN_THUMBL: u16 = 0x13d;
const BTN_THUMBR: u16 = 0x13e;
const BTN_DPAD_UP: u16 = 0x220;
const BTN_DPAD_DOWN: u16 = 0x221;
const BTN_DPAD_LEFT: u16 = 0x222;
const BTN_DPAD_RIGHT: u16 = 0x223;

pub const ABS_Z: u16 = 0x02;
pub const ABS_RZ: u16 = 0x05;
pub const ABS_GAS: u16 = 0x09;
pub const ABS_BRAKE: u16 = 0x0a;
const ABS_HAT0X: u16 = 0x10;
const ABS_HAT0Y: u16 = 0x11;

/// A trigger counts as pressed past this share of its travel: XInput's
/// threshold (30 of 255), as the Windows adapter uses it.
pub const TRIGGER_THRESHOLD: f64 = 30.0 / 255.0;

/// One `struct input_event`, without its time.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct InputEvent {
    pub kind: u16,
    pub code: u16,
    pub value: i32,
}

/// The events in what one `read` returned. Each record is the time
/// (`time_size` bytes: 16 on 64-bit systems) then type, code and value; a
/// short tail is left out.
pub fn parse_events(bytes: &[u8], time_size: usize) -> Vec<InputEvent> {
    let record = time_size + 8;
    bytes
        .chunks_exact(record)
        .map(|chunk| {
            let rest = &chunk[time_size..];
            InputEvent {
                kind: u16::from_ne_bytes([rest[0], rest[1]]),
                code: u16::from_ne_bytes([rest[2], rest[3]]),
                value: i32::from_ne_bytes([rest[4], rest[5], rest[6], rest[7]]),
            }
        })
        .collect()
}

/// One `struct input_event` as bytes, for writing (force feedback) and for
/// tests.
pub fn event_bytes(event: InputEvent, time_size: usize) -> Vec<u8> {
    let mut bytes = vec![0u8; time_size];
    bytes.extend_from_slice(&event.kind.to_ne_bytes());
    bytes.extend_from_slice(&event.code.to_ne_bytes());
    bytes.extend_from_slice(&event.value.to_ne_bytes());
    bytes
}

/// How a pad's codes read as controls.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Layout {
    DualSense,
    Xbox,
    Generic,
}

impl Layout {
    pub fn for_profile(profile_id: &str) -> Layout {
        match profile_id {
            DUALSENSE_PROFILE_ID => Layout::DualSense,
            XBOX_PROFILE_ID => Layout::Xbox,
            _ => Layout::Generic,
        }
    }

    fn order(self) -> &'static [&'static str] {
        match self {
            Layout::DualSense => &DUALSENSE_CONTROL_IDS,
            Layout::Xbox => &XBOX_CONTROL_IDS,
            Layout::Generic => &GENERIC_GAMEPAD_CONTROL_IDS,
        }
    }

    /// Up, down, left, right.
    fn dpad(self) -> [&'static str; 4] {
        match self {
            Layout::DualSense => ["dpadUp", "dpadDown", "dpadLeft", "dpadRight"],
            Layout::Xbox | Layout::Generic => ["dpad-up", "dpad-down", "dpad-left", "dpad-right"],
        }
    }

    /// Left, right.
    fn triggers(self) -> [&'static str; 2] {
        match self {
            Layout::DualSense => ["l2", "r2"],
            Layout::Xbox => ["lt", "rt"],
            Layout::Generic => ["left-trigger", "right-trigger"],
        }
    }

    /// The control a key code is, if any. The digital trigger buttons and
    /// the D-pad buttons are handled with the axes.
    pub fn key_control(self, code: u16) -> Option<&'static str> {
        let id = match (self, code) {
            (Layout::DualSense, BTN_SOUTH) => "cross",
            (Layout::DualSense, BTN_EAST) => "circle",
            (Layout::DualSense, BTN_0X133) => "triangle",
            (Layout::DualSense, BTN_0X134) => "square",
            (Layout::DualSense, BTN_TL) => "l1",
            (Layout::DualSense, BTN_TR) => "r1",
            (Layout::DualSense, BTN_SELECT) => "create",
            (Layout::DualSense, BTN_START) => "options",
            (Layout::DualSense, BTN_MODE) => "ps",
            (Layout::DualSense, BTN_THUMBL) => "l3",
            (Layout::DualSense, BTN_THUMBR) => "r3",
            (Layout::Xbox, BTN_SOUTH) => "a",
            (Layout::Xbox, BTN_EAST) => "b",
            (Layout::Xbox, BTN_0X133) => "x",
            (Layout::Xbox, BTN_0X134) => "y",
            (Layout::Xbox, BTN_TL) => "lb",
            (Layout::Xbox, BTN_TR) => "rb",
            (Layout::Xbox, BTN_SELECT) => "view",
            (Layout::Xbox, BTN_START) => "menu",
            (Layout::Xbox, BTN_MODE) => "guide",
            (Layout::Xbox, BTN_THUMBL) => "ls",
            (Layout::Xbox, BTN_THUMBR) => "rs",
            (Layout::Generic, BTN_SOUTH | BTN_TRIGGER) => "button-1",
            (Layout::Generic, BTN_EAST | BTN_THUMB) => "button-2",
            (Layout::Generic, BTN_0X134 | BTN_THUMB2) => "button-3",
            (Layout::Generic, BTN_0X133 | BTN_TOP) => "button-4",
            (Layout::Generic, BTN_TL | BTN_TOP2) => "button-5",
            (Layout::Generic, BTN_TR | BTN_PINKIE) => "button-6",
            (Layout::Generic, BTN_SELECT) => "select",
            (Layout::Generic, BTN_START) => "start",
            (Layout::Generic, BTN_MODE) => "home",
            (Layout::Generic, BTN_THUMBL) => "left-stick",
            (Layout::Generic, BTN_THUMBR) => "right-stick",
            _ => return None,
        };
        Some(id)
    }
}

/// An axis's range, from `EVIOCGABS`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct AbsRange {
    pub min: i32,
    pub max: i32,
}

impl AbsRange {
    /// Past [`TRIGGER_THRESHOLD`] of the travel. An empty range reads any
    /// positive value as pressed.
    fn pressed(self, value: i32) -> bool {
        let span = f64::from(self.max) - f64::from(self.min);
        if span <= 0.0 {
            return value > 0;
        }
        (f64::from(value) - f64::from(self.min)) / span > TRIGGER_THRESHOLD
    }
}

/// The ranges of a pad's trigger axes: `ABS_Z`/`ABS_RZ` (xpad,
/// hid-playstation) or `ABS_BRAKE`/`ABS_GAS` (some generic pads).
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct TriggerRanges {
    pub left: Option<AbsRange>,
    pub right: Option<AbsRange>,
}

/// What one pad holds down now.
#[derive(Debug, Clone)]
pub struct PadState {
    layout: Layout,
    triggers: TriggerRanges,
    keys: BTreeSet<&'static str>,
    dpad_keys: [bool; 4],
    hat: (i32, i32),
    trigger_keys: [bool; 2],
    trigger_axes: [bool; 2],
}

impl PadState {
    pub fn new(layout: Layout, triggers: TriggerRanges) -> PadState {
        PadState {
            layout,
            triggers,
            keys: BTreeSet::new(),
            dpad_keys: [false; 4],
            hat: (0, 0),
            trigger_keys: [false; 2],
            trigger_axes: [false; 2],
        }
    }

    /// Takes one event in. Sync and unknown events change nothing.
    pub fn apply(&mut self, event: InputEvent) {
        let down = event.value != 0;
        match (event.kind, event.code) {
            (EV_KEY, BTN_DPAD_UP) => self.dpad_keys[0] = down,
            (EV_KEY, BTN_DPAD_DOWN) => self.dpad_keys[1] = down,
            (EV_KEY, BTN_DPAD_LEFT) => self.dpad_keys[2] = down,
            (EV_KEY, BTN_DPAD_RIGHT) => self.dpad_keys[3] = down,
            (EV_KEY, BTN_TL2) => self.trigger_keys[0] = down,
            (EV_KEY, BTN_TR2) => self.trigger_keys[1] = down,
            (EV_KEY, code) => {
                if let Some(id) = self.layout.key_control(code) {
                    if down {
                        self.keys.insert(id);
                    } else {
                        self.keys.remove(id);
                    }
                }
            }
            (EV_ABS, ABS_HAT0X) => self.hat.0 = event.value.signum(),
            (EV_ABS, ABS_HAT0Y) => self.hat.1 = event.value.signum(),
            (EV_ABS, ABS_Z | ABS_BRAKE) => {
                if let Some(range) = self.triggers.left {
                    self.trigger_axes[0] = range.pressed(event.value);
                }
            }
            (EV_ABS, ABS_RZ | ABS_GAS) => {
                if let Some(range) = self.triggers.right {
                    self.trigger_axes[1] = range.pressed(event.value);
                }
            }
            _ => {}
        }
    }

    /// The controls held now, in profile order.
    pub fn held(&self) -> Vec<&'static str> {
        let mut held = self.keys.clone();
        let [up, down, left, right] = self.layout.dpad();
        let dpad = [
            self.dpad_keys[0] || self.hat.1 < 0,
            self.dpad_keys[1] || self.hat.1 > 0,
            self.dpad_keys[2] || self.hat.0 < 0,
            self.dpad_keys[3] || self.hat.0 > 0,
        ];
        for (on, id) in dpad.into_iter().zip([up, down, left, right]) {
            if on {
                held.insert(id);
            }
        }
        let [left_trigger, right_trigger] = self.layout.triggers();
        if self.trigger_keys[0] || self.trigger_axes[0] {
            held.insert(left_trigger);
        }
        if self.trigger_keys[1] || self.trigger_axes[1] {
            held.insert(right_trigger);
        }
        self.layout
            .order()
            .iter()
            .copied()
            .filter(|id| held.contains(id))
            .collect()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn key(code: u16, value: i32) -> InputEvent {
        InputEvent {
            kind: EV_KEY,
            code,
            value,
        }
    }

    fn abs(code: u16, value: i32) -> InputEvent {
        InputEvent {
            kind: EV_ABS,
            code,
            value,
        }
    }

    #[test]
    fn records_parse_with_the_time_left_out() {
        let mut bytes = event_bytes(key(BTN_SOUTH, 1), 16);
        bytes.extend(event_bytes(
            InputEvent {
                kind: EV_SYN,
                code: 0,
                value: 0,
            },
            16,
        ));
        bytes.extend([0u8; 5]);
        assert_eq!(
            parse_events(&bytes, 16),
            [
                key(BTN_SOUTH, 1),
                InputEvent {
                    kind: EV_SYN,
                    code: 0,
                    value: 0
                }
            ],
            "a short tail is left out"
        );
        assert_eq!(
            parse_events(&event_bytes(abs(ABS_HAT0X, -1), 8), 8),
            [abs(ABS_HAT0X, -1)]
        );
    }

    #[test]
    fn an_xbox_pad_reads_as_xpad_reports_it() {
        let ranges = TriggerRanges {
            left: Some(AbsRange { min: 0, max: 1023 }),
            right: Some(AbsRange { min: 0, max: 1023 }),
        };
        let mut pad = PadState::new(Layout::for_profile(XBOX_PROFILE_ID), ranges);
        for event in [
            key(BTN_SOUTH, 1),
            key(BTN_0X133, 1),
            abs(ABS_HAT0Y, -1),
            abs(ABS_RZ, 900),
        ] {
            pad.apply(event);
        }
        assert_eq!(pad.held(), ["a", "x", "dpad-up", "rt"]);
        pad.apply(abs(ABS_RZ, 100));
        assert!(
            !pad.held().contains(&"rt"),
            "under the threshold (30/255 of 1023 is 120)"
        );
        pad.apply(abs(ABS_RZ, 121));
        assert!(pad.held().contains(&"rt"));
        pad.apply(key(BTN_0X133, 0));
        pad.apply(abs(ABS_HAT0Y, 0));
        assert_eq!(pad.held(), ["a", "rt"]);
    }

    #[test]
    fn a_dualsense_reads_as_hid_playstation_reports_it() {
        let mut pad = PadState::new(Layout::DualSense, TriggerRanges::default());
        for event in [
            key(BTN_0X134, 1),
            key(BTN_0X133, 1),
            key(BTN_TR2, 1),
            abs(ABS_HAT0X, 1),
            key(BTN_MODE, 1),
        ] {
            pad.apply(event);
        }
        assert_eq!(pad.held(), ["square", "triangle", "dpadRight", "r2", "ps"]);
    }

    #[test]
    fn a_generic_pad_goes_by_position_and_old_joysticks_by_number() {
        let mut pad = PadState::new(Layout::Generic, TriggerRanges::default());
        for event in [
            key(BTN_0X133, 1),
            key(BTN_0X134, 1),
            key(BTN_DPAD_LEFT, 1),
            key(BTN_MODE, 1),
        ] {
            pad.apply(event);
        }
        assert_eq!(pad.held(), ["button-3", "button-4", "dpad-left", "home"]);
        let mut joystick = PadState::new(Layout::Generic, TriggerRanges::default());
        joystick.apply(key(BTN_TRIGGER, 1));
        joystick.apply(key(BTN_PINKIE, 1));
        assert_eq!(joystick.held(), ["button-1", "button-6"]);
        joystick.apply(key(0x2c0, 1));
        assert_eq!(
            joystick.held(),
            ["button-1", "button-6"],
            "an unknown key changes nothing"
        );
    }

    #[test]
    fn a_trigger_without_a_range_needs_its_button() {
        let mut pad = PadState::new(Layout::Generic, TriggerRanges::default());
        pad.apply(abs(ABS_Z, 255));
        assert!(pad.held().is_empty(), "no range read: the axis is ignored");
        pad.apply(key(BTN_TL2, 1));
        assert_eq!(pad.held(), ["left-trigger"]);
    }
}
