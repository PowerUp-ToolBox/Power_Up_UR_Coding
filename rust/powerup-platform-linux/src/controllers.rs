//! The Linux controller adapter (#178, DESIGN v2.44).
//!
//! - A DualSense is read through its raw HID node (`/dev/hidraw*`) with the
//!   core's report rules, as on Windows, so its light bar and rumble work.
//!   When that node can't be opened (no udev rule), its input node is read
//!   instead: buttons only, and the doctor message says why.
//! - Xbox and other pads are read through their input nodes
//!   (`/dev/input/event*`, [`crate::evdev`]); rumble goes through force
//!   feedback.
//! - Pads are looked for once a second through sysfs; each open node has a
//!   reader thread, and a read error means the pad is gone.
//! - A DualSense read through hidraw reports its battery in its reports
//!   (DESIGN v2.64 B). A pad read through its input node reports the
//!   battery of its kernel power supply, read on each scan (DESIGN v2.70 C).
//!
//! The control ids are the profiles' own, and every pad reports; the
//! runtime delivers only the slot's presses (ADR 0013).

#[cfg(not(target_os = "linux"))]
use powerup_core::platform::{ConnectedDevice, ControllerEvent, ControllerHost};

#[cfg(not(target_os = "linux"))]
/// Elsewhere: no pads.
#[derive(Debug, Default)]
pub struct LinuxControllers;

#[cfg(not(target_os = "linux"))]
impl LinuxControllers {
    pub fn new() -> Self {
        LinuxControllers
    }

    /// The doctor message for device permissions; none here.
    pub fn problem(&self) -> Option<String> {
        None
    }
}

#[cfg(not(target_os = "linux"))]
impl ControllerHost for LinuxControllers {
    fn connected(&self) -> Vec<ConnectedDevice> {
        Vec::new()
    }
    fn poll(&mut self) -> Vec<ControllerEvent> {
        Vec::new()
    }
    fn set_light(&mut self, _device: &str, _rgb: [f64; 3]) {}
    fn rumble(&mut self, _device: &str, _intensity: f64, _seconds: f64) {}
}

#[cfg(target_os = "linux")]
pub use imp::LinuxControllers;

#[cfg(target_os = "linux")]
mod imp {
    use std::collections::BTreeSet;
    use std::fs::{self, File, OpenOptions};
    use std::io::{ErrorKind, Read as _, Write as _};
    use std::os::fd::AsRawFd;
    use std::path::{Path, PathBuf};
    use std::sync::mpsc::{channel, Receiver, Sender};
    use std::time::{Duration, Instant};

    use powerup_core::platform::gamepad::{
        dualsense_output_report, dualsense_pressed, is_dualsense, BatteryTracker, ControlTracker,
        PadPower, PowerTracker, Transport, DUALSENSE_CALIBRATION_FEATURE,
    };
    use powerup_core::platform::{ConnectedDevice, ControllerEvent, ControllerHost};
    use powerup_core::profile::DUALSENSE_PROFILE_ID;
    use powerup_core::profile_file::DeviceIdentity;
    use powerup_core::slots::connection_identity;

    use crate::evdev::{
        event_bytes, parse_events, AbsRange, InputEvent, Layout, PadState, TriggerRanges,
        ABS_BRAKE, ABS_GAS, ABS_RZ, ABS_Z, EV_FF,
    };
    use crate::sysfs::{
        hid_ids, is_pad, pad_power_supply, permission_problem, profile_for, read_power_supply,
        Denied,
    };

    /// How often new pads are looked for, and input pads' batteries read.
    const RESCAN: Duration = Duration::from_secs(1);
    /// The kernel's power supplies.
    const POWER_SUPPLY_CLASS: &str = "/sys/class/power_supply";
    /// `struct timeval` in an input event.
    const TIME_SIZE: usize = std::mem::size_of::<libc::timeval>();
    /// A capability mask word: `unsigned long`.
    const WORD_BITS: u32 = libc::c_ulong::BITS;
    /// `FF_RUMBLE`.
    const FF_RUMBLE: u16 = 0x50;

    /// `_IOC(dir, type, nr, size)` as Linux builds it on x86 and ARM.
    const fn ioc(dir: u64, kind: u8, nr: u8, size: usize) -> u64 {
        (dir << 30) | ((size as u64) << 16) | ((kind as u64) << 8) | nr as u64
    }
    const IOC_WRITE: u64 = 1;
    const IOC_READ: u64 = 2;

    /// `struct input_absinfo`.
    #[repr(C)]
    #[derive(Default)]
    struct AbsInfo {
        value: i32,
        minimum: i32,
        maximum: i32,
        fuzz: i32,
        flat: i32,
        resolution: i32,
    }

    /// `struct ff_rumble_effect` in `ff_effect`'s union, which is 32 bytes
    /// and aligned as a pointer (its periodic member holds one).
    #[repr(C)]
    struct FfRumble {
        strong_magnitude: u16,
        weak_magnitude: u16,
        _rest: [u8; 28],
        _align: [usize; 0],
    }

    /// `struct ff_effect`: 16 bytes of header, then the union.
    #[repr(C)]
    struct FfEffect {
        kind: u16,
        id: i16,
        direction: u16,
        trigger_button: u16,
        trigger_interval: u16,
        replay_length: u16,
        replay_delay: u16,
        rumble: FfRumble,
    }

    const _: () = assert!(std::mem::size_of::<FfEffect>() == 48);

    fn abs_range(file: &File, axis: u16) -> Option<AbsRange> {
        let mut info = AbsInfo::default();
        // EVIOCGABS(abs) = _IOR('E', 0x40 + abs, struct input_absinfo)
        let request = ioc(
            IOC_READ,
            b'E',
            0x40 + axis as u8,
            std::mem::size_of::<AbsInfo>(),
        );
        // SAFETY: an open input node and an out-struct of the asked size.
        let result = unsafe { libc::ioctl(file.as_raw_fd(), request as _, &mut info) };
        (result >= 0 && info.maximum > info.minimum).then_some(AbsRange {
            min: info.minimum,
            max: info.maximum,
        })
    }

    /// The trigger axes an input node has.
    fn trigger_ranges(file: &File, abs_mask: &str) -> TriggerRanges {
        let has = |axis| crate::sysfs::mask_has(abs_mask, axis, WORD_BITS);
        let range = |first: u16, second: u16| {
            [first, second]
                .into_iter()
                .filter(|axis| has(*axis))
                .find_map(|axis| abs_range(file, axis))
        };
        TriggerRanges {
            left: range(ABS_Z, ABS_BRAKE),
            right: range(ABS_RZ, ABS_GAS),
        }
    }

    /// Reading the calibration report turns a Bluetooth DualSense's full
    /// reports on (hid-playstation already has, when it is bound).
    fn read_calibration(file: &File) {
        let (id, length) = DUALSENSE_CALIBRATION_FEATURE;
        let mut feature = vec![0u8; length];
        feature[0] = id;
        // HIDIOCGFEATURE(len) = _IOC(_IOC_WRITE | _IOC_READ, 'H', 0x07, len)
        let request = ioc(IOC_WRITE | IOC_READ, b'H', 0x07, length);
        // SAFETY: an open hidraw node and a buffer of the asked length.
        unsafe { libc::ioctl(file.as_raw_fd(), request as _, feature.as_mut_ptr()) };
    }

    enum Read {
        Bytes(PathBuf, Vec<u8>),
        Gone(PathBuf),
    }

    enum Link {
        Hidraw {
            writer: File,
            transport: Option<Transport>,
            sequence: u8,
        },
        Input {
            state: PadState,
            writer: Option<File>,
            effect: Option<i16>,
            /// The input device in sysfs, canonical (`…/input/input12`),
            /// found once when the pad joins.
            input_device: Option<PathBuf>,
            /// Its power supply's class entry, once found (DESIGN v2.70 C).
            supply: Option<PathBuf>,
            /// Its battery as last read.
            power: PowerTracker,
        },
    }

    struct Pad {
        device: ConnectedDevice,
        path: PathBuf,
        /// The pad's sysfs HID device (`…/0005:054C:0CE6.0003`), so a
        /// DualSense read through hidraw has its input node skipped.
        hid_parent: Option<PathBuf>,
        link: Link,
        tracker: ControlTracker,
        /// A DualSense's battery as last reported (hidraw only; an input
        /// pad's is in its link).
        battery: BatteryTracker,
        light: [f64; 3],
        rumble: f64,
        rumble_until: Option<Instant>,
    }

    impl Pad {
        fn write_output(&mut self) {
            match &mut self.link {
                Link::Hidraw {
                    writer,
                    transport,
                    sequence,
                } => {
                    let Some(transport) = *transport else {
                        return;
                    };
                    let report =
                        dualsense_output_report(transport, *sequence, self.light, self.rumble);
                    *sequence = sequence.wrapping_add(1) & 0x0F;
                    let _ = writer.write_all(&report);
                }
                Link::Input {
                    writer: Some(writer),
                    effect,
                    ..
                } => {
                    let magnitude =
                        (self.rumble.clamp(0.0, 1.0) * f64::from(u16::MAX)).round() as u16;
                    if magnitude == 0 {
                        if let Some(id) = *effect {
                            let stop = InputEvent {
                                kind: EV_FF,
                                code: id as u16,
                                value: 0,
                            };
                            let _ = writer.write_all(&event_bytes(stop, TIME_SIZE));
                        }
                        return;
                    }
                    let mut upload = FfEffect {
                        kind: FF_RUMBLE,
                        id: effect.unwrap_or(-1),
                        direction: 0,
                        trigger_button: 0,
                        trigger_interval: 0,
                        replay_length: 0,
                        replay_delay: 0,
                        rumble: FfRumble {
                            strong_magnitude: magnitude,
                            weak_magnitude: magnitude,
                            _rest: [0; 28],
                            _align: [],
                        },
                    };
                    // EVIOCSFF = _IOW('E', 0x80, struct ff_effect)
                    let request = ioc(IOC_WRITE, b'E', 0x80, std::mem::size_of::<FfEffect>());
                    // SAFETY: an open input node and a whole ff_effect.
                    let uploaded =
                        unsafe { libc::ioctl(writer.as_raw_fd(), request as _, &mut upload) } >= 0;
                    if uploaded {
                        *effect = Some(upload.id);
                        let play = InputEvent {
                            kind: EV_FF,
                            code: upload.id as u16,
                            value: 1,
                        };
                        let _ = writer.write_all(&event_bytes(play, TIME_SIZE));
                    }
                }
                Link::Input { writer: None, .. } => {}
            }
        }
    }

    /// The Linux controller host: most recently connected first.
    pub struct LinuxControllers {
        pads: Vec<Pad>,
        reads: Receiver<Read>,
        sender: Sender<Read>,
        last_scan: Option<Instant>,
        denied: Denied,
    }

    impl Default for LinuxControllers {
        fn default() -> Self {
            Self::new()
        }
    }

    fn read_text(path: &Path) -> String {
        fs::read_to_string(path).unwrap_or_default()
    }

    /// The HID device an input or hidraw node hangs off, if it is one.
    fn hid_parent(class_dir: &Path) -> Option<PathBuf> {
        let device = fs::canonicalize(class_dir.join("device")).ok()?;
        device
            .ancestors()
            .find(|dir| {
                dir.join("uevent").is_file() && hid_ids(&read_text(&dir.join("uevent"))).is_some()
            })
            .map(Path::to_path_buf)
    }

    fn spawn_reader(mut file: File, path: PathBuf, size: usize, sender: Sender<Read>) {
        std::thread::spawn(move || {
            let mut buffer = vec![0u8; size];
            loop {
                match file.read(&mut buffer) {
                    Ok(0) | Err(_) => {
                        let _ = sender.send(Read::Gone(path));
                        return;
                    }
                    Ok(length) => {
                        if sender
                            .send(Read::Bytes(path.clone(), buffer[..length].to_vec()))
                            .is_err()
                        {
                            return;
                        }
                    }
                }
            }
        });
    }

    impl LinuxControllers {
        pub fn new() -> Self {
            let (sender, reads) = channel();
            LinuxControllers {
                pads: Vec::new(),
                reads,
                sender,
                last_scan: None,
                denied: Denied::default(),
            }
        }

        /// The doctor message for device permissions, from the last scan.
        pub fn problem(&self) -> Option<String> {
            permission_problem(self.denied)
        }

        fn taken(&self) -> BTreeSet<String> {
            self.pads.iter().map(|pad| pad.device.id.clone()).collect()
        }

        fn add(&mut self, mut pad: Pad, kind: &str, name: &str, events: &mut Vec<ControllerEvent>) {
            let (id, display_name) = connection_identity(kind, name, &self.taken());
            pad.device.id = id;
            pad.device.display_name = display_name;
            events.push(ControllerEvent::Connected(pad.device.clone()));
            self.pads.insert(0, pad);
        }

        fn remove(&mut self, index: usize, events: &mut Vec<ControllerEvent>) {
            let mut pad = self.pads.remove(index);
            for (control, pressed) in pad.tracker.release_all() {
                events.push(ControllerEvent::Control {
                    device: pad.device.id.clone(),
                    control: control.to_owned(),
                    pressed,
                });
            }
            events.push(ControllerEvent::Disconnected { id: pad.device.id });
        }

        fn known(&self, path: &Path) -> bool {
            self.pads.iter().any(|pad| pad.path == path)
        }

        fn entries(class: &str, prefix: &str) -> Vec<PathBuf> {
            let mut found: Vec<PathBuf> = fs::read_dir(Path::new("/sys/class").join(class))
                .map(|dir| {
                    dir.flatten()
                        .map(|entry| entry.path())
                        .filter(|path| {
                            path.file_name()
                                .and_then(|name| name.to_str())
                                .is_some_and(|name| name.starts_with(prefix))
                        })
                        .collect()
                })
                .unwrap_or_default();
            found.sort();
            found
        }

        fn scan(&mut self, events: &mut Vec<ControllerEvent>) {
            let mut denied = Denied::default();
            // DualSense pads through hidraw first, so their input nodes are
            // skipped below.
            for class_dir in Self::entries("hidraw", "hidraw") {
                let Some(name) = class_dir.file_name().and_then(|n| n.to_str()) else {
                    continue;
                };
                let node = Path::new("/dev").join(name);
                if self.known(&node) {
                    continue;
                }
                let Some(ids) = hid_ids(&read_text(&class_dir.join("device/uevent"))) else {
                    continue;
                };
                if !is_dualsense(ids.vendor, ids.product) {
                    continue;
                }
                let opened = OpenOptions::new().read(true).write(true).open(&node);
                let (reader, writer) = match opened.and_then(|file| Ok((file.try_clone()?, file))) {
                    Ok(pair) => pair,
                    Err(error) => {
                        if error.kind() == ErrorKind::PermissionDenied {
                            denied.dualsense_hidraw = true;
                        }
                        continue;
                    }
                };
                if ids.bus == crate::sysfs::BUS_BLUETOOTH {
                    read_calibration(&reader);
                }
                spawn_reader(reader, node.clone(), 128, self.sender.clone());
                let name = if ids.name.is_empty() {
                    String::from("DualSense Wireless Controller")
                } else {
                    ids.name.clone()
                };
                let pad = Pad {
                    device: ConnectedDevice {
                        id: String::new(),
                        profile_id: DUALSENSE_PROFILE_ID.to_owned(),
                        display_name: String::new(),
                        identity: DeviceIdentity {
                            vendor_id: Some(i64::from(ids.vendor)),
                            product_id: Some(i64::from(ids.product)),
                            product_category: None,
                            name: name.clone(),
                        },
                    },
                    path: node,
                    hid_parent: hid_parent(&class_dir),
                    link: Link::Hidraw {
                        writer,
                        transport: None,
                        sequence: 0,
                    },
                    tracker: ControlTracker::default(),
                    battery: BatteryTracker::default(),
                    light: [0.0; 3],
                    rumble: 0.0,
                    rumble_until: None,
                };
                self.add(pad, "DualSense", &name, events);
            }
            for class_dir in Self::entries("input", "event") {
                let Some(name) = class_dir.file_name().and_then(|n| n.to_str()) else {
                    continue;
                };
                let node = Path::new("/dev/input").join(name);
                if self.known(&node) {
                    continue;
                }
                let device = class_dir.join("device");
                if !is_pad(&read_text(&device.join("capabilities/key")), WORD_BITS) {
                    continue;
                }
                let parent = hid_parent(&class_dir);
                let through_hidraw = parent.is_some()
                    && self.pads.iter().any(|pad| {
                        matches!(pad.link, Link::Hidraw { .. }) && pad.hid_parent == parent
                    });
                if through_hidraw {
                    continue;
                }
                let hex =
                    |file: &str| u16::from_str_radix(read_text(&device.join(file)).trim(), 16).ok();
                let (vendor_id, product_id) = (hex("id/vendor"), hex("id/product"));
                let (vendor, product) = (vendor_id.unwrap_or(0), product_id.unwrap_or(0));
                let profile = profile_for(vendor, product);
                let reader = match File::open(&node) {
                    Ok(file) => file,
                    Err(error) => {
                        if error.kind() == ErrorKind::PermissionDenied {
                            denied.pad_input = true;
                        }
                        continue;
                    }
                };
                let triggers =
                    trigger_ranges(&reader, &read_text(&device.join("capabilities/abs")));
                let writer = OpenOptions::new().write(true).open(&node).ok();
                let Ok(clone) = reader.try_clone() else {
                    continue;
                };
                spawn_reader(
                    clone,
                    node.clone(),
                    TIME_SIZE * 8 + 64 * 8,
                    self.sender.clone(),
                );
                let shown = read_text(&device.join("name")).trim().to_owned();
                // What a profile file's match rule sees (DESIGN v2.61 E).
                let identity = DeviceIdentity {
                    vendor_id: vendor_id.map(i64::from),
                    product_id: product_id.map(i64::from),
                    product_category: None,
                    name: shown.clone(),
                };
                let kind = match Layout::for_profile(profile) {
                    Layout::DualSense => "DualSense",
                    Layout::Xbox => "Xbox",
                    Layout::Generic => "Gamepad",
                };
                let shown = if shown.is_empty() {
                    kind.to_owned()
                } else {
                    shown
                };
                let pad = Pad {
                    device: ConnectedDevice {
                        id: String::new(),
                        profile_id: profile.to_owned(),
                        display_name: String::new(),
                        identity,
                    },
                    path: node,
                    hid_parent: parent,
                    link: Link::Input {
                        state: PadState::new(Layout::for_profile(profile), triggers),
                        writer,
                        effect: None,
                        input_device: fs::canonicalize(&device).ok(),
                        supply: None,
                        power: PowerTracker::default(),
                    },
                    tracker: ControlTracker::default(),
                    battery: BatteryTracker::default(),
                    light: [0.0; 3],
                    rumble: 0.0,
                    rumble_until: None,
                };
                drop(reader);
                self.add(pad, kind, &shown, events);
            }
            self.denied = denied;
            self.read_power_supplies(events);
        }

        /// Each input pad's battery from its kernel power supply (DESIGN
        /// v2.70 C), after its `Connected`. A pad with no supply yet looks
        /// again on every scan: `hid-input` adds its battery only after the
        /// pad's first report. A supply that went away is looked for again.
        fn read_power_supplies(&mut self, events: &mut Vec<ControllerEvent>) {
            let class_root = Path::new(POWER_SUPPLY_CLASS);
            for pad in &mut self.pads {
                let Link::Input {
                    input_device: Some(input_device),
                    supply,
                    power,
                    ..
                } = &mut pad.link
                else {
                    continue;
                };
                if supply.as_ref().is_some_and(|dir| !dir.exists()) {
                    *supply = None;
                }
                if supply.is_none() {
                    *supply = pad_power_supply(input_device, pad.hid_parent.as_deref(), class_root);
                }
                let Some(dir) = supply.as_deref() else {
                    continue;
                };
                let now = read_power_supply(dir)
                    .map(|(level, charging)| PadPower::Battery { level, charging });
                if let Some(power) = power.update(now) {
                    events.push(power.event(&pad.device.id));
                }
            }
        }

        fn drain(&mut self, events: &mut Vec<ControllerEvent>) {
            while let Ok(read) = self.reads.try_recv() {
                match read {
                    Read::Bytes(path, bytes) => {
                        let Some(pad) = self.pads.iter_mut().find(|pad| pad.path == path) else {
                            continue;
                        };
                        let (held, battery) = match &mut pad.link {
                            Link::Hidraw { transport, .. } => {
                                let Some(held) = dualsense_pressed(&bytes) else {
                                    continue;
                                };
                                if transport.is_none() {
                                    *transport =
                                        Some(Transport::from_input_report_length(bytes.len()));
                                }
                                (held, pad.battery.update(&bytes))
                            }
                            Link::Input { state, .. } => {
                                for event in parse_events(&bytes, TIME_SIZE) {
                                    state.apply(event);
                                }
                                (state.held(), None)
                            }
                        };
                        for (control, pressed) in pad.tracker.update(&held) {
                            events.push(ControllerEvent::Control {
                                device: pad.device.id.clone(),
                                control: control.to_owned(),
                                pressed,
                            });
                        }
                        // Only a change (DESIGN v2.64 B): reports come
                        // hundreds of times a second.
                        if let Some((level, charging)) = battery {
                            events.push(ControllerEvent::Battery {
                                device: pad.device.id.clone(),
                                level,
                                charging,
                            });
                        }
                    }
                    Read::Gone(path) => {
                        if let Some(index) = self.pads.iter().position(|pad| pad.path == path) {
                            self.remove(index, events);
                        }
                    }
                }
            }
        }

        fn end_rumbles(&mut self) {
            let now = Instant::now();
            for pad in &mut self.pads {
                if pad.rumble_until.is_some_and(|until| until <= now) {
                    pad.rumble_until = None;
                    pad.rumble = 0.0;
                    pad.write_output();
                }
            }
        }
    }

    impl ControllerHost for LinuxControllers {
        fn connected(&self) -> Vec<ConnectedDevice> {
            self.pads.iter().map(|pad| pad.device.clone()).collect()
        }

        fn poll(&mut self) -> Vec<ControllerEvent> {
            let mut events = Vec::new();
            self.drain(&mut events);
            if self.last_scan.is_none_or(|last| last.elapsed() >= RESCAN) {
                self.last_scan = Some(Instant::now());
                self.scan(&mut events);
            }
            self.end_rumbles();
            events
        }

        fn set_light(&mut self, device: &str, rgb: [f64; 3]) {
            if let Some(pad) = self.pads.iter_mut().find(|pad| pad.device.id == device) {
                pad.light = rgb;
                pad.write_output();
            }
        }

        fn rumble(&mut self, device: &str, intensity: f64, seconds: f64) {
            if let Some(pad) = self.pads.iter_mut().find(|pad| pad.device.id == device) {
                pad.rumble = intensity;
                pad.rumble_until = (intensity > 0.0)
                    .then(|| Instant::now() + Duration::from_secs_f64(seconds.max(0.0)));
                pad.write_output();
            }
        }
    }
}
