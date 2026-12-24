//! The Windows controller adapter (#165, DESIGN v2.31).
//!
//! - DualSense pads, over USB and Bluetooth, through raw HID. One reader
//!   thread per pad blocks on `ReadFile`; light and rumble go out as output
//!   reports on a second handle (a synchronous handle serializes its I/O,
//!   so a pending read would hold up every write).
//! - Xbox pads through XInput, polled; their battery is asked for once a
//!   second, as a band or "wired" (DESIGN v2.70 B).
//! - Other HID gamepads are listed by `powerup-dev devices` but not driven
//!   yet: the generic profile waits for spike S4's stack.
//!
//! The wire formats, the press tracking and the ids are the core's
//! (`platform::gamepad`, `slots::connection_identity`); this file only
//! moves bytes. Off Windows it is an empty host.

#[cfg(not(windows))]
use powerup_core::platform::{ConnectedDevice, ControllerEvent, ControllerHost};

#[cfg(windows)]
pub use imp::WindowsControllers;

/// Off Windows: no controllers.
#[cfg(not(windows))]
#[derive(Debug, Default)]
pub struct WindowsControllers;

#[cfg(not(windows))]
impl WindowsControllers {
    pub fn new() -> Self {
        WindowsControllers
    }
}

#[cfg(not(windows))]
impl ControllerHost for WindowsControllers {
    fn connected(&self) -> Vec<ConnectedDevice> {
        Vec::new()
    }
    fn poll(&mut self) -> Vec<ControllerEvent> {
        Vec::new()
    }
    fn set_light(&mut self, _device: &str, _rgb: [f64; 3]) {}
    fn rumble(&mut self, _device: &str, _intensity: f64, _seconds: f64) {}
}

#[cfg(windows)]
mod imp {
    use std::collections::BTreeSet;
    use std::mem::size_of;
    use std::ptr::{null, null_mut};
    use std::sync::mpsc::{channel, Receiver, Sender};
    use std::time::{Duration, Instant};

    use powerup_core::platform::gamepad::{
        dualsense_output_report, dualsense_pressed, is_dualsense, xinput_battery, xinput_pressed,
        BatteryTracker, ControlTracker, PowerTracker, Transport, DUALSENSE_CALIBRATION_FEATURE,
    };
    use powerup_core::platform::{ConnectedDevice, ControllerEvent, ControllerHost};
    use powerup_core::profile::{DUALSENSE_PROFILE_ID, XBOX_PROFILE_ID};
    use powerup_core::profile_file::DeviceIdentity;
    use powerup_core::slots::connection_identity;
    use windows_sys::Win32::Devices::HumanInterfaceDevice::{
        HidD_FreePreparsedData, HidD_GetFeature, HidD_GetPreparsedData, HidP_GetCaps, HIDP_CAPS,
        HIDP_STATUS_SUCCESS, PHIDP_PREPARSED_DATA,
    };
    use windows_sys::Win32::Foundation::{
        CloseHandle, GENERIC_READ, GENERIC_WRITE, HANDLE, INVALID_HANDLE_VALUE,
    };
    use windows_sys::Win32::Storage::FileSystem::{
        CreateFileW, ReadFile, WriteFile, FILE_SHARE_READ, FILE_SHARE_WRITE, OPEN_EXISTING,
    };
    use windows_sys::Win32::UI::Input::XboxController::{
        XInputGetBatteryInformation, XInputGetState, XInputSetState, BATTERY_DEVTYPE_GAMEPAD,
        XINPUT_BATTERY_INFORMATION, XINPUT_STATE, XINPUT_VIBRATION,
    };

    use crate::devices::game_controllers;

    /// `ERROR_SUCCESS`.
    const SUCCESS: u32 = 0;
    /// XInput's four user slots.
    const XINPUT_SLOTS: u32 = 4;
    /// How often a new pad is looked for; reports themselves are not
    /// polled.
    const RESCAN: Duration = Duration::from_secs(1);

    /// A handle that may cross to the reader thread: each is used by one
    /// thread only.
    struct Handle(HANDLE);
    // SAFETY: a Win32 file handle is a process-wide kernel object reference;
    // each `Handle` is used by exactly one thread.
    unsafe impl Send for Handle {}

    impl Drop for Handle {
        fn drop(&mut self) {
            // SAFETY: opened by CreateFileW and closed once, here.
            unsafe { CloseHandle(self.0) };
        }
    }

    fn open(path: &[u16], access: u32) -> Option<Handle> {
        // SAFETY: a NUL-terminated device path.
        let handle = unsafe {
            CreateFileW(
                path.as_ptr(),
                access,
                FILE_SHARE_READ | FILE_SHARE_WRITE,
                null(),
                OPEN_EXISTING,
                0,
                null_mut(),
            )
        };
        (handle != INVALID_HANDLE_VALUE).then_some(Handle(handle))
    }

    /// The HID input and output report lengths, with the report id byte.
    fn report_lengths(handle: &Handle) -> Option<(usize, usize)> {
        let mut preparsed: PHIDP_PREPARSED_DATA = 0;
        // SAFETY: the handle is open; preparsed data is freed right after.
        unsafe {
            if !HidD_GetPreparsedData(handle.0, &mut preparsed) {
                return None;
            }
            let mut caps: HIDP_CAPS = std::mem::zeroed();
            let ok = HidP_GetCaps(preparsed, &mut caps) == HIDP_STATUS_SUCCESS;
            HidD_FreePreparsedData(preparsed);
            ok.then_some((
                usize::from(caps.InputReportByteLength),
                usize::from(caps.OutputReportByteLength),
            ))
        }
    }

    /// What a reader thread sends: a report, or that the pad is gone.
    enum Read {
        Report(String, Vec<u8>),
        Gone(String),
    }

    enum Link {
        Hid {
            /// The device interface path, which finds it on a rescan.
            path: String,
            writer: Handle,
            transport: Transport,
            sequence: u8,
        },
        XInput {
            slot: u32,
        },
    }

    struct Pad {
        device: ConnectedDevice,
        link: Link,
        tracker: ControlTracker,
        /// A DualSense's battery as last reported (HID only).
        battery: BatteryTracker,
        /// An XInput pad's power as last asked for (DESIGN v2.70 B).
        power: PowerTracker,
        light: [f64; 3],
        rumble: f64,
        rumble_until: Option<Instant>,
    }

    impl Pad {
        /// Sends the light and the motors as they are now.
        fn write_output(&mut self) {
            match &mut self.link {
                Link::Hid {
                    writer,
                    transport,
                    sequence,
                    ..
                } => {
                    let report =
                        dualsense_output_report(*transport, *sequence, self.light, self.rumble);
                    *sequence = sequence.wrapping_add(1) & 0x0F;
                    let mut written = 0u32;
                    // SAFETY: the write handle is open; the buffer outlives
                    // the synchronous call. A failed write is a gone pad,
                    // which the reader reports.
                    unsafe {
                        WriteFile(
                            writer.0,
                            report.as_ptr(),
                            report.len() as u32,
                            &mut written,
                            null_mut(),
                        );
                    }
                }
                Link::XInput { slot } => {
                    let speed = (self.rumble.clamp(0.0, 1.0) * f64::from(u16::MAX)).round() as u16;
                    let vibration = XINPUT_VIBRATION {
                        wLeftMotorSpeed: speed,
                        wRightMotorSpeed: speed,
                    };
                    // SAFETY: a plain struct for an XInput slot.
                    unsafe { XInputSetState(*slot, &vibration) };
                }
            }
        }
    }

    /// The Windows controller host: most recently connected first.
    pub struct WindowsControllers {
        pads: Vec<Pad>,
        reads: Receiver<Read>,
        sender: Sender<Read>,
        last_scan: Option<Instant>,
    }

    impl Default for WindowsControllers {
        fn default() -> Self {
            Self::new()
        }
    }

    impl WindowsControllers {
        pub fn new() -> Self {
            let (sender, reads) = channel();
            WindowsControllers {
                pads: Vec::new(),
                reads,
                sender,
                last_scan: None,
            }
        }

        fn taken(&self) -> BTreeSet<String> {
            self.pads.iter().map(|pad| pad.device.id.clone()).collect()
        }

        /// A new pad. `ids` are its HID vendor and product ids; an XInput
        /// pad has none, so a profile file's id rules never match it, only
        /// its name rule (DESIGN v2.61 E).
        fn add(
            &mut self,
            kind: &str,
            name: &str,
            profile_id: &str,
            ids: Option<(u16, u16)>,
            link: Link,
            events: &mut Vec<ControllerEvent>,
        ) {
            let (id, display_name) = connection_identity(kind, name, &self.taken());
            let device = ConnectedDevice {
                id,
                profile_id: profile_id.to_owned(),
                display_name,
                identity: DeviceIdentity {
                    vendor_id: ids.map(|(vendor, _)| i64::from(vendor)),
                    product_id: ids.map(|(_, product)| i64::from(product)),
                    product_category: None,
                    name: name.to_owned(),
                },
            };
            events.push(ControllerEvent::Connected(device.clone()));
            self.pads.insert(
                0,
                Pad {
                    device,
                    link,
                    tracker: ControlTracker::default(),
                    battery: BatteryTracker::default(),
                    power: PowerTracker::default(),
                    light: [0.0; 3],
                    rumble: 0.0,
                    rumble_until: None,
                },
            );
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

        fn scan_hid(&mut self, events: &mut Vec<ControllerEvent>) {
            let Ok(found) = game_controllers() else {
                return;
            };
            for controller in found {
                if !is_dualsense(controller.vendor_id, controller.product_id) {
                    continue;
                }
                let known = self.pads.iter().any(
                    |pad| matches!(&pad.link, Link::Hid { path, .. } if *path == controller.path),
                );
                if known {
                    continue;
                }
                let wide: Vec<u16> = controller.path.encode_utf16().chain(Some(0)).collect();
                let (Some(reader), Some(writer)) = (
                    open(&wide, GENERIC_READ | GENERIC_WRITE),
                    open(&wide, GENERIC_READ | GENERIC_WRITE),
                ) else {
                    continue;
                };
                let Some((input_length, _)) = report_lengths(&reader) else {
                    continue;
                };
                let transport = Transport::from_input_report_length(input_length);
                if transport == Transport::Bluetooth {
                    // Reading the calibration report turns on full reports.
                    let (id, length) = DUALSENSE_CALIBRATION_FEATURE;
                    let mut feature = vec![0u8; length];
                    feature[0] = id;
                    // SAFETY: the buffer is the report's length.
                    unsafe {
                        HidD_GetFeature(reader.0, feature.as_mut_ptr().cast(), length as u32)
                    };
                }
                spawn_reader(
                    reader,
                    controller.path.clone(),
                    input_length,
                    self.sender.clone(),
                );
                let name = if controller.name.is_empty() {
                    "DualSense Wireless Controller"
                } else {
                    &controller.name
                };
                let link = Link::Hid {
                    path: controller.path.clone(),
                    writer,
                    transport,
                    sequence: 0,
                };
                self.add(
                    "DualSense",
                    name,
                    DUALSENSE_PROFILE_ID,
                    Some((controller.vendor_id, controller.product_id)),
                    link,
                    events,
                );
            }
        }

        fn poll_xinput(&mut self, rescan: bool, events: &mut Vec<ControllerEvent>) {
            for slot in 0..XINPUT_SLOTS {
                let index = self
                    .pads
                    .iter()
                    .position(|pad| matches!(pad.link, Link::XInput { slot: s } if s == slot));
                // An empty slot is only looked at on a rescan: XInputGetState
                // on an empty slot is slow.
                if index.is_none() && !rescan {
                    continue;
                }
                let mut state: XINPUT_STATE = unsafe { std::mem::zeroed() };
                // SAFETY: a plain out-struct.
                let connected = unsafe { XInputGetState(slot, &mut state) } == SUCCESS;
                match (index, connected) {
                    (None, true) => self.add(
                        "Xbox",
                        "Xbox Controller",
                        XBOX_PROFILE_ID,
                        None,
                        Link::XInput { slot },
                        events,
                    ),
                    (Some(index), false) => {
                        self.remove(index, events);
                        continue;
                    }
                    _ => {}
                }
                let Some(pad) = self
                    .pads
                    .iter_mut()
                    .find(|pad| matches!(pad.link, Link::XInput { slot: s } if s == slot))
                else {
                    continue;
                };
                let pad_state = state.Gamepad;
                let held = xinput_pressed(
                    pad_state.wButtons,
                    pad_state.bLeftTrigger,
                    pad_state.bRightTrigger,
                );
                for (control, pressed) in pad.tracker.update(&held) {
                    events.push(ControllerEvent::Control {
                        device: pad.device.id.clone(),
                        control: control.to_owned(),
                        pressed,
                    });
                }
                // The battery once a second (DESIGN v2.70 B). A pad is only
                // added on a rescan, so its first answer follows its
                // Connected in the same poll.
                if rescan {
                    let mut info = XINPUT_BATTERY_INFORMATION::default();
                    // SAFETY: a plain out-struct for an XInput slot.
                    let asked = unsafe {
                        XInputGetBatteryInformation(slot, BATTERY_DEVTYPE_GAMEPAD, &mut info)
                    } == SUCCESS;
                    let now = asked
                        .then(|| xinput_battery(info.BatteryType, info.BatteryLevel))
                        .flatten();
                    if let Some(power) = pad.power.update(now) {
                        events.push(power.event(&pad.device.id));
                    }
                }
            }
        }

        fn drain_reads(&mut self, events: &mut Vec<ControllerEvent>) {
            while let Ok(read) = self.reads.try_recv() {
                match read {
                    Read::Report(path, report) => {
                        let Some(held) = dualsense_pressed(&report) else {
                            continue;
                        };
                        let Some(pad) = self.pads.iter_mut().find(
                            |pad| matches!(&pad.link, Link::Hid { path: p, .. } if *p == path),
                        ) else {
                            continue;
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
                        if let Some((level, charging)) = pad.battery.update(&report) {
                            events.push(ControllerEvent::Battery {
                                device: pad.device.id.clone(),
                                level,
                                charging,
                            });
                        }
                    }
                    Read::Gone(path) => {
                        if let Some(index) = self.pads.iter().position(
                            |pad| matches!(&pad.link, Link::Hid { path: p, .. } if *p == path),
                        ) {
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

    fn spawn_reader(reader: Handle, path: String, length: usize, sender: Sender<Read>) {
        std::thread::spawn(move || {
            // The whole handle moves here (a closure would take only the
            // field, which is not Send), and closes when the thread ends.
            let reader = reader;
            let mut buffer = vec![0u8; length.max(1)];
            loop {
                let mut read = 0u32;
                // SAFETY: the buffer is the input report's length; the
                // handle stays open until this thread ends.
                let ok = unsafe {
                    ReadFile(
                        reader.0,
                        buffer.as_mut_ptr(),
                        buffer.len() as u32,
                        &mut read,
                        null_mut(),
                    )
                };
                if ok == 0 {
                    let _ = sender.send(Read::Gone(path));
                    return;
                }
                let report = buffer[..read as usize].to_vec();
                if sender.send(Read::Report(path.clone(), report)).is_err() {
                    return; // the host is gone
                }
            }
        });
    }

    impl ControllerHost for WindowsControllers {
        fn connected(&self) -> Vec<ConnectedDevice> {
            self.pads.iter().map(|pad| pad.device.clone()).collect()
        }

        fn poll(&mut self) -> Vec<ControllerEvent> {
            let mut events = Vec::new();
            let rescan = self.last_scan.is_none_or(|last| last.elapsed() >= RESCAN);
            if rescan {
                self.last_scan = Some(Instant::now());
                self.scan_hid(&mut events);
            }
            self.drain_reads(&mut events);
            self.poll_xinput(rescan, &mut events);
            self.end_rumbles();
            events
        }

        fn set_light(&mut self, device: &str, rgb: [f64; 3]) {
            if let Some(pad) = self.pads.iter_mut().find(|pad| pad.device.id == device) {
                if pad.light != rgb {
                    pad.light = rgb;
                    pad.write_output();
                }
            }
        }

        fn rumble(&mut self, device: &str, intensity: f64, seconds: f64) {
            if let Some(pad) = self.pads.iter_mut().find(|pad| pad.device.id == device) {
                pad.rumble = intensity.clamp(0.0, 1.0);
                // The motors run until told to stop; poll stops them.
                pad.rumble_until =
                    Some(Instant::now() + Duration::from_secs_f64(seconds.clamp(0.0, 5.0)));
                pad.write_output();
            }
        }
    }

    // Size checks the compiler can't do for us.
    const _: () = assert!(size_of::<XINPUT_VIBRATION>() == 4);
    const _: () = assert!(size_of::<XINPUT_BATTERY_INFORMATION>() == 2);

    // The core's XInput battery values are windows-sys's (DESIGN v2.70 B).
    const _: () = {
        use powerup_core::platform::gamepad as core;
        use windows_sys::Win32::UI::Input::XboxController as xinput;
        assert!(core::XINPUT_BATTERY_TYPE_DISCONNECTED == xinput::BATTERY_TYPE_DISCONNECTED);
        assert!(core::XINPUT_BATTERY_TYPE_WIRED == xinput::BATTERY_TYPE_WIRED);
        assert!(core::XINPUT_BATTERY_TYPE_ALKALINE == xinput::BATTERY_TYPE_ALKALINE);
        assert!(core::XINPUT_BATTERY_TYPE_NIMH == xinput::BATTERY_TYPE_NIMH);
        assert!(core::XINPUT_BATTERY_TYPE_UNKNOWN == xinput::BATTERY_TYPE_UNKNOWN);
        assert!(core::XINPUT_BATTERY_LEVEL_EMPTY == xinput::BATTERY_LEVEL_EMPTY);
        assert!(core::XINPUT_BATTERY_LEVEL_LOW == xinput::BATTERY_LEVEL_LOW);
        assert!(core::XINPUT_BATTERY_LEVEL_MEDIUM == xinput::BATTERY_LEVEL_MEDIUM);
        assert!(core::XINPUT_BATTERY_LEVEL_FULL == xinput::BATTERY_LEVEL_FULL);
    };
}
