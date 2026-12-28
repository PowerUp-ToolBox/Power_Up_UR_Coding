//! What sysfs says about a device (#178, DESIGN v2.44): the HID ids of a
//! raw HID node, an input node's key capabilities, which built-in profile
//! a pad has, the doctor message when the device nodes can't be opened,
//! and a pad's battery from its kernel power supply (DESIGN v2.70 C).
//! Pure text in, answers out, except [`pad_power_supply`] and
//! [`read_power_supply`], which read a sysfs tree given by its root so a
//! test can hand them a temp folder.

use std::collections::BTreeMap;
use std::fs;
use std::path::{Path, PathBuf};

use powerup_core::platform::gamepad::profile_for_ids;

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

/// The built-in profile of a pad with these ids: the core's rule, shared
/// with Windows (`gamepad::profile_for_ids`, DESIGN v2.49).
pub fn profile_for(vendor: u16, product: u16) -> &'static str {
    profile_for_ids(vendor, product)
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

/// A power supply's battery from its `capacity`, `capacity_level` and
/// `status` files (DESIGN v2.70 C): the level 0 to 1 and whether it is
/// charging, or `None` with no reading.
///
/// `capacity` is a whole percent, clamped to 0 to 100. Without it (or when
/// it isn't a number), `capacity_level` gives a band: `Critical` 0.10,
/// `Low` 0.30, `Normal` 0.65, `High` 0.85, `Full` 1.00; `Unknown` is no
/// reading. `status` `Charging` is charging; `Full` with a reading is 100%
/// and not charging, as the DualSense rule reads it.
pub fn power_supply_reading(
    capacity: Option<&str>,
    capacity_level: Option<&str>,
    status: Option<&str>,
) -> Option<(f64, bool)> {
    let from_capacity = capacity
        .and_then(|text| text.trim().parse::<i64>().ok())
        .map(|percent| percent.clamp(0, 100) as f64 / 100.0);
    let level = from_capacity.or_else(|| match capacity_level.map(str::trim) {
        Some("Critical") => Some(0.10),
        Some("Low") => Some(0.30),
        Some("Normal") => Some(0.65),
        Some("High") => Some(0.85),
        Some("Full") => Some(1.00),
        _ => None,
    })?;
    match status.map(str::trim) {
        Some("Charging") => Some((level, true)),
        Some("Full") => Some((1.0, false)),
        _ => Some((level, false)),
    }
}

/// A sysfs attribute, trimmed; `None` when it can't be read.
fn attribute(dir: &Path, name: &str) -> Option<String> {
    fs::read_to_string(dir.join(name))
        .ok()
        .map(|text| text.trim().to_owned())
}

/// The power supply that is a pad's own battery (DESIGN v2.70 C), as an
/// entry of `class_root` (`/sys/class/power_supply` in production), or
/// `None` when it has none.
///
/// The walk is the canonical input device itself, then its ancestors. It
/// ends after the HID parent, or after the first node with an `idVendor`
/// file (the USB device, so `xpad`'s supply on the USB interface below it
/// is on the way), or before a folder named `devices` (`/sys/devices`, the
/// root). An entry matches when its `type` is `Battery`, its `scope` is
/// absent or `Device`, and its canonical `device` is a node of the walk;
/// a laptop's battery or another pad's never is. Of several, the lowest
/// name wins.
pub fn pad_power_supply(
    input_device: &Path,
    hid_parent: Option<&Path>,
    class_root: &Path,
) -> Option<PathBuf> {
    let input = fs::canonicalize(input_device).ok()?;
    let hid = hid_parent.and_then(|dir| fs::canonicalize(dir).ok());
    let mut walk: Vec<&Path> = Vec::new();
    for node in input.ancestors() {
        if node.file_name().is_none_or(|name| name == "devices") {
            break;
        }
        walk.push(node);
        if hid.as_deref() == Some(node) || node.join("idVendor").is_file() {
            break;
        }
    }
    let mut entries: Vec<PathBuf> = fs::read_dir(class_root)
        .ok()?
        .flatten()
        .map(|entry| entry.path())
        .collect();
    entries.sort();
    entries.into_iter().find(|entry| {
        attribute(entry, "type").as_deref() == Some("Battery")
            && attribute(entry, "scope").is_none_or(|scope| scope == "Device")
            && fs::canonicalize(entry.join("device"))
                .is_ok_and(|device| walk.contains(&device.as_path()))
    })
}

/// A power supply folder's battery, read now (DESIGN v2.70 C). A file that
/// can't be read counts as missing: a `hid-input` battery answers an error
/// until the pad's first report.
pub fn read_power_supply(dir: &Path) -> Option<(f64, bool)> {
    power_supply_reading(
        attribute(dir, "capacity").as_deref(),
        attribute(dir, "capacity_level").as_deref(),
        attribute(dir, "status").as_deref(),
    )
}

#[cfg(test)]
mod tests {
    use super::*;
    use powerup_core::profile::{
        DUALSENSE_PROFILE_ID, GENERIC_GAMEPAD_PROFILE_ID, XBOX_PROFILE_ID,
    };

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
            DUALSENSE_PROFILE_ID,
            "a DualShock 4 has the DualSense's buttons, as on macOS"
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

    #[test]
    fn a_power_supply_reads_its_capacity_then_its_level() {
        type Files = (
            Option<&'static str>,
            Option<&'static str>,
            Option<&'static str>,
        );
        let cases: [(Files, Option<(f64, bool)>); 11] = [
            (
                (Some("57\n"), None, Some("Discharging\n")),
                Some((0.57, false)),
            ),
            (
                (Some("57"), Some("Normal"), Some("Charging")),
                Some((0.57, true)),
            ),
            ((Some("100"), None, Some("Full")), Some((1.0, false))),
            ((Some("80"), None, Some("Full")), Some((1.0, false))),
            (
                (None, Some("Low\n"), Some("Discharging")),
                Some((0.30, false)),
            ),
            ((None, Some("Critical"), None), Some((0.10, false))),
            (
                (None, Some("High"), Some("Not charging")),
                Some((0.85, false)),
            ),
            ((Some("150"), None, None), Some((1.0, false))),
            ((Some("-3"), None, None), Some((0.0, false))),
            (
                (Some("lots"), Some("Full"), Some("Unknown")),
                Some((1.0, false)),
            ),
            ((None, Some("Unknown"), Some("Charging")), None),
        ];
        for ((capacity, level, status), expected) in cases {
            assert_eq!(
                power_supply_reading(capacity, level, status),
                expected,
                "{capacity:?} {level:?} {status:?}"
            );
        }
        assert_eq!(power_supply_reading(None, None, None), None);
        assert_eq!(
            power_supply_reading(None, None, Some("Full")),
            None,
            "a status alone is no reading"
        );
    }

    /// A temp sysfs tree: `devices/…` folders and `class/power_supply`
    /// entries that link to them, as the kernel lays them out.
    #[cfg(unix)]
    struct Tree {
        root: PathBuf,
    }

    #[cfg(unix)]
    impl Tree {
        fn new(name: &str) -> Tree {
            let root =
                std::env::temp_dir().join(format!("powerup-sysfs-{name}-{}", std::process::id()));
            let _ = fs::remove_dir_all(&root);
            let _ = fs::create_dir_all(root.join("sys/class/power_supply"));
            Tree { root }
        }

        fn class(&self) -> PathBuf {
            self.root.join("sys/class/power_supply")
        }

        /// A device folder under `sys/devices`, made with its parents.
        fn device(&self, path: &str) -> PathBuf {
            let dir = self.root.join("sys/devices").join(path);
            let _ = fs::create_dir_all(&dir);
            dir
        }

        fn usb_device(&self, path: &str) -> PathBuf {
            let dir = self.device(path);
            let _ = fs::write(dir.join("idVendor"), "045e\n");
            dir
        }

        /// A supply under `parent/power_supply/name`, its `device` link
        /// back to `parent`, and the class entry linking to it.
        fn supply(&self, parent: &Path, name: &str, kind: &str, scope: Option<&str>) {
            let dir = parent.join("power_supply").join(name);
            let _ = fs::create_dir_all(&dir);
            let _ = std::os::unix::fs::symlink(parent, dir.join("device"));
            let _ = fs::write(dir.join("type"), format!("{kind}\n"));
            if let Some(scope) = scope {
                let _ = fs::write(dir.join("scope"), format!("{scope}\n"));
            }
            let _ = fs::write(dir.join("capacity"), "42\n");
            let _ = std::os::unix::fs::symlink(&dir, self.class().join(name));
        }

        fn found(&self, input: &Path, hid: Option<&Path>) -> Option<String> {
            pad_power_supply(input, hid, &self.class())
                .and_then(|path| path.file_name()?.to_str().map(str::to_owned))
        }
    }

    #[cfg(unix)]
    impl Drop for Tree {
        fn drop(&mut self) {
            let _ = fs::remove_dir_all(&self.root);
        }
    }

    #[cfg(unix)]
    #[test]
    fn pad_power_supply_finds_a_dualsense_s_battery_on_its_hid_device() {
        let tree = Tree::new("dualsense");
        let hid = tree.device("virtual/misc/uhid/0005:054C:0CE6.0003");
        let input = tree.device("virtual/misc/uhid/0005:054C:0CE6.0003/input/input12");
        tree.supply(
            &hid,
            "ps-controller-battery-a0:ab:51:00:00:01",
            "Battery",
            Some("Device"),
        );
        // The laptop's battery and its charger never match.
        let acpi = tree.device("LNXSYSTM:00/LNXSYBUS:00/PNP0C0A:00");
        tree.supply(&acpi, "BAT0", "Battery", Some("System"));
        tree.supply(&acpi, "AC", "Mains", None);
        assert_eq!(
            tree.found(&input, Some(&hid)).as_deref(),
            Some("ps-controller-battery-a0:ab:51:00:00:01")
        );
        let entry = tree.class().join("ps-controller-battery-a0:ab:51:00:00:01");
        let _ = fs::write(entry.join("status"), "Charging\n");
        assert_eq!(read_power_supply(&entry), Some((0.42, true)));
    }

    #[cfg(unix)]
    #[test]
    fn pad_power_supply_finds_a_hid_input_battery() {
        let tree = Tree::new("hidinput");
        let hid = tree.device("pci0000:00/0000:00:14.0/usb1/1-2/1-2:1.0/0003:2DC8:6012.0004");
        let input = tree
            .device("pci0000:00/0000:00:14.0/usb1/1-2/1-2:1.0/0003:2DC8:6012.0004/input/input9");
        let _ = fs::write(hid.join("../../idVendor"), "2dc8\n");
        tree.supply(&hid, "hid-e4:17:d8:00:00:01-battery", "Battery", None);
        assert_eq!(
            tree.found(&input, Some(&hid)).as_deref(),
            Some("hid-e4:17:d8:00:00:01-battery"),
            "no scope counts as the device's own"
        );
    }

    #[cfg(unix)]
    #[test]
    fn pad_power_supply_finds_xpad_s_supply_on_the_usb_interface() {
        let tree = Tree::new("xpad");
        let usb = tree.usb_device("pci0000:00/0000:00:14.0/usb1/1-1");
        let interface = tree.device("pci0000:00/0000:00:14.0/usb1/1-1/1-1:1.0");
        let input = tree.device("pci0000:00/0000:00:14.0/usb1/1-1/1-1:1.0/input/input7");
        tree.supply(&interface, "xpad-battery-0", "Battery", Some("Device"));
        assert_eq!(
            tree.found(&input, None).as_deref(),
            Some("xpad-battery-0"),
            "no HID parent: the walk goes up to the USB device"
        );
        // A supply on the USB device itself is on the walk too.
        tree.supply(&usb, "a-usb-battery", "Battery", None);
        assert_eq!(
            tree.found(&input, None).as_deref(),
            Some("a-usb-battery"),
            "of several, the lowest name"
        );
    }

    #[cfg(unix)]
    #[test]
    fn pad_power_supply_never_takes_another_pad_s_or_one_past_the_usb_device() {
        let tree = Tree::new("others");
        // The Xbox 360 wireless receiver: one interface per pad.
        tree.usb_device("pci0000:00/0000:00:14.0/usb1/1-3");
        let first = tree.device("pci0000:00/0000:00:14.0/usb1/1-3/1-3:1.0");
        let second_input = tree.device("pci0000:00/0000:00:14.0/usb1/1-3/1-3:1.2/input/input8");
        tree.supply(&first, "xpad-battery-0", "Battery", Some("Device"));
        assert_eq!(tree.found(&second_input, None), None, "a sibling's supply");
        // A supply on the hub or bus above the USB device is past the walk.
        let bus = tree.device("pci0000:00/0000:00:14.0/usb1");
        tree.supply(&bus, "on-the-bus", "Battery", None);
        assert_eq!(
            tree.found(&second_input, None),
            None,
            "the walk ends at idVendor"
        );
        // A HID parent ends the walk before the USB side.
        let hid = tree.device("pci0000:00/0000:00:14.0/usb1/1-3/1-3:1.2/0003:045E:0719.0001");
        let hid_input = tree
            .device("pci0000:00/0000:00:14.0/usb1/1-3/1-3:1.2/0003:045E:0719.0001/input/input10");
        let interface = tree.device("pci0000:00/0000:00:14.0/usb1/1-3/1-3:1.2");
        tree.supply(&interface, "on-the-interface", "Battery", None);
        assert_eq!(
            tree.found(&hid_input, Some(&hid)),
            None,
            "past the HID parent"
        );
        assert_eq!(
            tree.found(&second_input, None).as_deref(),
            Some("on-the-interface")
        );
        // A virtual pad (uinput) with neither stops before the root.
        let virtual_input = tree.device("virtual/input/input30");
        let devices = tree.root.join("sys/devices");
        tree.supply(&devices, "on-the-root", "Battery", None);
        assert_eq!(tree.found(&virtual_input, None), None);
        // A Mains supply on the pad itself is not a battery.
        let mains_input = tree.device("virtual/input/input31");
        tree.supply(&mains_input, "pad-mains", "Mains", None);
        tree.supply(&mains_input, "pad-system", "Battery", Some("System"));
        assert_eq!(tree.found(&mains_input, None), None);
        assert_eq!(
            pad_power_supply(&mains_input, None, &tree.root.join("missing")),
            None
        );
    }
}
