//! What sysfs says about a device (#178, DESIGN v2.44): the HID ids of a
//! raw HID node, an input node's key capabilities, which built-in profile
//! a pad has, and the doctor message when the device nodes can't be
//! opened. Pure text in, answers out.

use std::collections::BTreeMap;

use powerup_core::platform::gamepad::is_dualsense;
use powerup_core::profile::{DUALSENSE_PROFILE_ID, GENERIC_GAMEPAD_PROFILE_ID, XBOX_PROFILE_ID};

use crate::evdev::{BTN_GAMEPAD, BTN_JOYSTICK};

/// Microsoft's USB vendor id: an Xbox pad.
pub const MICROSOFT_VENDOR_ID: u16 = 0x045E;

/// The bus types in `HID_ID`.
pub const BUS_USB: u16 = 0x03;
pub const BUS_BLUETOOTH: u16 = 0x05;

/// `KEY=value` lines (a `uevent` file).
pub fn parse_uevent(text: &str) -> BTreeMap<String, String> {
    text.lines()
        .filter_map(|line| line.split_once('='))
        .map(|(key, value)| (key.trim().to_owned(), value.trim().to_owned()))
        .collect()
}

/// A HID device's ids from its `uevent`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct HidIds {
    pub bus: u16,
    pub vendor: u16,
    pub product: u16,
    pub name: String,
}

/// `HID_ID=0005:0000054C:00000CE6` and `HID_NAME`.
pub fn hid_ids(uevent: &str) -> Option<HidIds> {
    let fields = parse_uevent(uevent);
    let mut parts = fields.get("HID_ID")?.split(':');
    let mut next = || u32::from_str_radix(parts.next()?, 16).ok();
    let (bus, vendor, product) = (next()?, next()?, next()?);
    Some(HidIds {
        bus: u16::try_from(bus).ok()?,
        vendor: u16::try_from(vendor).ok()?,
        product: u16::try_from(product).ok()?,
        name: fields.get("HID_NAME").cloned().unwrap_or_default(),
    })
}

/// Whether bit `bit` is set in a sysfs capability mask: hexadecimal words
/// of `word_bits` each, most significant first (`capabilities/key`).
pub fn mask_has(mask: &str, bit: u16, word_bits: u32) -> bool {
    let words: Vec<&str> = mask.split_whitespace().collect();
    let index = usize::from(bit) / word_bits as usize;
    let Some(word) = words
        .len()
        .checked_sub(index + 1)
        .and_then(|at| words.get(at))
    else {
        return false;
    };
    let shift = u32::from(bit) % word_bits;
    u64::from_str_radix(word, 16).is_ok_and(|value| value >> shift & 1 == 1)
}

/// An input node is a pad when it has the gamepad buttons or the joystick
/// ones (a DualSense's touchpad and motion nodes have neither).
pub fn is_pad(key_mask: &str, word_bits: u32) -> bool {
    mask_has(key_mask, BTN_GAMEPAD, word_bits) || mask_has(key_mask, BTN_JOYSTICK, word_bits)
}

/// The built-in profile of a pad with these ids.
pub fn profile_for(vendor: u16, product: u16) -> &'static str {
    if is_dualsense(vendor, product) {
        DUALSENSE_PROFILE_ID
    } else if vendor == MICROSOFT_VENDOR_ID {
        XBOX_PROFILE_ID
    } else {
        GENERIC_GAMEPAD_PROFILE_ID
    }
}

/// What couldn't be opened on the last scan.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct Denied {
    /// A DualSense's raw HID node.
    pub dualsense_hidraw: bool,
    /// A pad's input node.
    pub pad_input: bool,
}

/// The doctor-style message for what was denied (spec #104 story 5), or
/// `None` when every pad could be opened.
pub fn permission_problem(denied: Denied) -> Option<String> {
    const RULE: &str = "Install PowerUp's udev rule (packaging/linux/70-powerup-controllers.rules; see the Linux guide), then unplug the controller and plug it in again.";
    if denied.pad_input {
        Some(format!(
            "PowerUp isn't allowed to read a connected controller (/dev/input). {RULE}"
        ))
    } else if denied.dualsense_hidraw {
        Some(format!(
            "Your DualSense's buttons work, but PowerUp isn't allowed to set its light bar and rumble (/dev/hidraw). {RULE}"
        ))
    } else {
        None
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_hidraw_uevent_gives_the_ids() {
        let uevent = "DRIVER=playstation\nHID_ID=0005:0000054C:00000CE6\nHID_NAME=DualSense Wireless Controller\nHID_UNIQ=a0:ab:51:00:00:01\n";
        assert_eq!(
            hid_ids(uevent),
            Some(HidIds {
                bus: BUS_BLUETOOTH,
                vendor: 0x054C,
                product: 0x0CE6,
                name: String::from("DualSense Wireless Controller"),
            })
        );
        assert_eq!(hid_ids("HID_NAME=x\n"), None);
        assert_eq!(hid_ids("HID_ID=zz:1:2\n"), None);
    }

    #[test]
    fn capability_masks_count_words_from_the_end() {
        // An Xbox pad's key mask (xpad): BTN_SOUTH… set in word 4 of 64 bits.
        let xpad = "7cdb000000000000 0 0 0 0";
        assert!(
            mask_has(xpad, 0x130, 64),
            "BTN_SOUTH is bit 48 of the fifth word from the end"
        );
        assert!(is_pad(xpad, 64));
        assert!(!mask_has(xpad, 0x120, 64));
        // A touchpad: BTN_LEFT and BTN_TOUCH, no pad buttons.
        assert!(!is_pad("2420 0 0 0 0 10000 0 0 0", 64));
        assert!(!is_pad("", 64));
        // 32-bit words.
        assert!(mask_has("7cdb0000 0 0 0 0 0 0 0 0 0", 0x130, 32));
    }

    #[test]
    fn profiles_come_from_the_ids() {
        assert_eq!(profile_for(0x054C, 0x0DF2), DUALSENSE_PROFILE_ID);
        assert_eq!(
            profile_for(0x054C, 0x09CC),
            GENERIC_GAMEPAD_PROFILE_ID,
            "a DualShock 4 is generic"
        );
        assert_eq!(profile_for(0x045E, 0x0B12), XBOX_PROFILE_ID);
        assert_eq!(profile_for(0x2DC8, 0x6001), GENERIC_GAMEPAD_PROFILE_ID);
    }

    #[test]
    fn a_denied_node_points_at_the_udev_rule() {
        assert_eq!(permission_problem(Denied::default()), None);
        let hidraw = permission_problem(Denied {
            dualsense_hidraw: true,
            pad_input: false,
        })
        .unwrap_or_default();
        assert!(hidraw.contains("light bar") && hidraw.contains("70-powerup-controllers.rules"));
        let input = permission_problem(Denied {
            dualsense_hidraw: true,
            pad_input: true,
        })
        .unwrap_or_default();
        assert!(
            input.contains("/dev/input"),
            "the worse problem is said: {input}"
        );
    }
}
