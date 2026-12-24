//! What the machine has, for the developer harness: microphones, speakers
//! and HID game controllers. Stack-neutral on purpose: it uses the plain
//! Windows device APIs, so it lists the same pads whichever controller stack
//! spike S4 picks. On other systems every list is `Unsupported`.

use powerup_core::platform::{AudioDevice, PlatformResult};

/// A HID game controller (usage page 1, joystick or gamepad).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct GameController {
    pub name: String,
    pub vendor_id: u16,
    pub product_id: u16,
    /// The device interface path, which is stable while it stays plugged in.
    pub path: String,
}

/// Which built-in profile a controller gets, by its USB ids: the core's
/// rule, shared with Linux (`gamepad::profile_for_ids`, DESIGN v2.49).
pub fn likely_profile(vendor_id: u16, product_id: u16) -> &'static str {
    powerup_core::platform::gamepad::profile_for_ids(vendor_id, product_id)
}

/// UTF-16 up to its first NUL.
pub fn wide_to_string(wide: &[u16]) -> String {
    let end = wide
        .iter()
        .position(|&unit| unit == 0)
        .unwrap_or(wide.len());
    String::from_utf16_lossy(&wide[..end])
}

#[cfg(not(windows))]
mod imp {
    use super::GameController;
    use powerup_core::platform::{AudioDevice, PlatformError, PlatformResult};

    fn only_on_windows<T>() -> PlatformResult<T> {
        Err(PlatformError::Unsupported(String::from(
            "listing devices this way works only on Windows",
        )))
    }

    pub fn audio_inputs() -> PlatformResult<Vec<AudioDevice>> {
        only_on_windows()
    }
    pub fn audio_outputs() -> PlatformResult<Vec<AudioDevice>> {
        only_on_windows()
    }
    pub fn game_controllers() -> PlatformResult<Vec<GameController>> {
        only_on_windows()
    }
}

#[cfg(windows)]
mod imp {
    use std::mem::size_of;
    use std::ptr::{null, null_mut};

    use super::{wide_to_string, GameController};
    use powerup_core::platform::{AudioDevice, PlatformResult};
    use windows_sys::core::GUID;
    use windows_sys::Win32::Devices::DeviceAndDriverInstallation::{
        SetupDiDestroyDeviceInfoList, SetupDiEnumDeviceInterfaces, SetupDiGetClassDevsW,
        SetupDiGetDeviceInterfaceDetailW, DIGCF_DEVICEINTERFACE, DIGCF_PRESENT,
        SP_DEVICE_INTERFACE_DATA, SP_DEVICE_INTERFACE_DETAIL_DATA_W,
    };
    use windows_sys::Win32::Devices::HumanInterfaceDevice::{
        HidD_FreePreparsedData, HidD_GetAttributes, HidD_GetHidGuid, HidD_GetPreparsedData,
        HidD_GetProductString, HidP_GetCaps, HIDD_ATTRIBUTES, HIDP_CAPS, HIDP_STATUS_SUCCESS,
        PHIDP_PREPARSED_DATA,
    };
    use windows_sys::Win32::Foundation::{CloseHandle, INVALID_HANDLE_VALUE};
    use windows_sys::Win32::Media::Audio::{
        waveInGetDevCapsW, waveInGetNumDevs, waveOutGetDevCapsW, waveOutGetNumDevs, WAVEINCAPSW,
        WAVEOUTCAPSW,
    };
    use windows_sys::Win32::Storage::FileSystem::{
        CreateFileW, FILE_SHARE_READ, FILE_SHARE_WRITE, OPEN_EXISTING,
    };

    /// `MMSYSERR_NOERROR`.
    const NO_ERROR: u32 = 0;
    /// HID usage page "Generic Desktop", usages joystick and gamepad.
    const GENERIC_DESKTOP: u16 = 0x01;
    const JOYSTICK: u16 = 0x04;
    const GAMEPAD: u16 = 0x05;

    // winmm reports names of at most 31 characters; enough for a listing.
    // The capture adapter (#167) uses the full endpoint names.

    pub fn audio_inputs() -> PlatformResult<Vec<AudioDevice>> {
        // SAFETY: the count and each caps struct come straight from winmm,
        // with the struct's own size.
        let count = unsafe { waveInGetNumDevs() };
        let mut devices = Vec::new();
        for index in 0..count {
            let mut caps: WAVEINCAPSW = unsafe { std::mem::zeroed() };
            let result = unsafe {
                waveInGetDevCapsW(index as usize, &mut caps, size_of::<WAVEINCAPSW>() as u32)
            };
            if result == NO_ERROR {
                let name = caps.szPname;
                devices.push(AudioDevice {
                    uid: format!("wavein:{index}"),
                    name: wide_to_string(&name),
                    is_default: index == 0,
                });
            }
        }
        Ok(devices)
    }

    pub fn audio_outputs() -> PlatformResult<Vec<AudioDevice>> {
        // SAFETY: as for the inputs.
        let count = unsafe { waveOutGetNumDevs() };
        let mut devices = Vec::new();
        for index in 0..count {
            let mut caps: WAVEOUTCAPSW = unsafe { std::mem::zeroed() };
            let result = unsafe {
                waveOutGetDevCapsW(index as usize, &mut caps, size_of::<WAVEOUTCAPSW>() as u32)
            };
            if result == NO_ERROR {
                let name = caps.szPname;
                devices.push(AudioDevice {
                    uid: format!("waveout:{index}"),
                    name: wide_to_string(&name),
                    is_default: index == 0,
                });
            }
        }
        Ok(devices)
    }

    /// The device path of one interface, from SetupAPI.
    fn interface_path(set: isize, interface: &SP_DEVICE_INTERFACE_DATA) -> Option<Vec<u16>> {
        let mut required = 0u32;
        // SAFETY: the first call only asks for the size.
        unsafe {
            SetupDiGetDeviceInterfaceDetailW(
                set,
                interface,
                null_mut(),
                0,
                &mut required,
                null_mut(),
            );
        }
        if (required as usize) < size_of::<SP_DEVICE_INTERFACE_DETAIL_DATA_W>() {
            return None;
        }
        // u32 storage keeps the struct's alignment.
        let mut buffer = vec![0u32; (required as usize).div_ceil(4)];
        let detail = buffer
            .as_mut_ptr()
            .cast::<SP_DEVICE_INTERFACE_DETAIL_DATA_W>();
        // SAFETY: the buffer is at least `required` bytes and aligned; cbSize
        // is the fixed part's size, as the API asks.
        let ok = unsafe {
            (*detail).cbSize = size_of::<SP_DEVICE_INTERFACE_DETAIL_DATA_W>() as u32;
            SetupDiGetDeviceInterfaceDetailW(
                set,
                interface,
                detail,
                required,
                null_mut(),
                null_mut(),
            )
        };
        if ok == 0 {
            return None;
        }
        // The path starts 4 bytes in (after cbSize) and runs to a NUL.
        let units = (required as usize - 4) / 2;
        // SAFETY: within the buffer filled above.
        let path =
            unsafe { std::slice::from_raw_parts(detail.cast::<u8>().add(4).cast::<u16>(), units) };
        let end = path.iter().position(|&unit| unit == 0).unwrap_or(units);
        let mut owned = path[..end].to_vec();
        owned.push(0);
        Some(owned)
    }

    /// One HID device's ids, name and top-level usage, opened without
    /// access rights (enough for attributes), or `None` when it won't open.
    fn describe(path: &[u16]) -> Option<GameController> {
        // SAFETY: a NUL-terminated path; access 0 asks for no read or write.
        let handle = unsafe {
            CreateFileW(
                path.as_ptr(),
                0,
                FILE_SHARE_READ | FILE_SHARE_WRITE,
                null(),
                OPEN_EXISTING,
                0,
                null_mut(),
            )
        };
        if handle == INVALID_HANDLE_VALUE {
            return None;
        }
        let mut attributes = HIDD_ATTRIBUTES {
            Size: size_of::<HIDD_ATTRIBUTES>() as u32,
            ..Default::default()
        };
        let mut preparsed: PHIDP_PREPARSED_DATA = 0;
        let mut name = [0u16; 127];
        // SAFETY: the handle is open; each out-pointer is a live local.
        let found = unsafe {
            let mut found = None;
            if HidD_GetAttributes(handle, &mut attributes)
                && HidD_GetPreparsedData(handle, &mut preparsed)
            {
                let mut caps: HIDP_CAPS = std::mem::zeroed();
                let usable = HidP_GetCaps(preparsed, &mut caps) == HIDP_STATUS_SUCCESS
                    && caps.UsagePage == GENERIC_DESKTOP
                    && (caps.Usage == JOYSTICK || caps.Usage == GAMEPAD);
                HidD_FreePreparsedData(preparsed);
                if usable {
                    HidD_GetProductString(
                        handle,
                        name.as_mut_ptr().cast(),
                        (name.len() * 2) as u32,
                    );
                    found = Some(());
                }
            }
            CloseHandle(handle);
            found
        };
        found.map(|()| GameController {
            name: wide_to_string(&name),
            vendor_id: attributes.VendorID,
            product_id: attributes.ProductID,
            path: wide_to_string(path),
        })
    }

    pub fn game_controllers() -> PlatformResult<Vec<GameController>> {
        let mut guid: GUID = unsafe { std::mem::zeroed() };
        // SAFETY: fills the HID interface class GUID.
        unsafe { HidD_GetHidGuid(&mut guid) };
        // SAFETY: every present HID interface; the set is destroyed below.
        let set = unsafe {
            SetupDiGetClassDevsW(
                &guid,
                null(),
                null_mut(),
                DIGCF_PRESENT | DIGCF_DEVICEINTERFACE,
            )
        };
        if set == -1 {
            return Ok(Vec::new());
        }
        let mut controllers = Vec::new();
        for index in 0.. {
            let mut interface = SP_DEVICE_INTERFACE_DATA {
                cbSize: size_of::<SP_DEVICE_INTERFACE_DATA>() as u32,
                ..Default::default()
            };
            // SAFETY: enumerates the set until it runs out.
            if unsafe { SetupDiEnumDeviceInterfaces(set, null(), &guid, index, &mut interface) }
                == 0
            {
                break;
            }
            if let Some(controller) =
                interface_path(set, &interface).and_then(|path| describe(&path))
            {
                controllers.push(controller);
            }
        }
        // SAFETY: the set from SetupDiGetClassDevsW above.
        unsafe { SetupDiDestroyDeviceInfoList(set) };
        Ok(controllers)
    }
}

/// The microphones, winmm's order (the first is the default).
pub fn audio_inputs() -> PlatformResult<Vec<AudioDevice>> {
    imp::audio_inputs()
}

/// The speakers, winmm's order (the first is the default).
pub fn audio_outputs() -> PlatformResult<Vec<AudioDevice>> {
    imp::audio_outputs()
}

/// The HID game controllers present now.
pub fn game_controllers() -> PlatformResult<Vec<GameController>> {
    imp::game_controllers()
}

/// Settings → Devices' Open Bluetooth Settings (DESIGN v2.53): the
/// Settings app's Bluetooth & devices page. Explorer opens the
/// `ms-settings:` link and exits; its exit code means nothing, so it is
/// reaped on a thread and not read. A failure holds only the system's
/// words: the runtime adds what failed.
#[cfg(windows)]
pub fn open_bluetooth_settings() -> PlatformResult<()> {
    let mut child = std::process::Command::new("explorer.exe")
        .arg("ms-settings:bluetooth")
        .spawn()
        .map_err(|error| powerup_core::platform::PlatformError::Failed(error.to_string()))?;
    std::thread::spawn(move || {
        let _ = child.wait();
    });
    Ok(())
}

/// Settings → Devices' Open Bluetooth Settings: only on Windows.
#[cfg(not(windows))]
pub fn open_bluetooth_settings() -> PlatformResult<()> {
    Err(powerup_core::platform::PlatformError::Unsupported(
        String::from("opening Bluetooth settings this way works only on Windows"),
    ))
}

/// Settings → Plugins' Show Folder (DESIGN v2.60): Explorer opens the
/// folder. As with [`open_bluetooth_settings`], its exit code means
/// nothing, so it is reaped on a thread and not read.
#[cfg(windows)]
pub fn open_folder(path: &std::path::Path) -> PlatformResult<()> {
    let mut child = std::process::Command::new("explorer.exe")
        .arg(path)
        .spawn()
        .map_err(|error| powerup_core::platform::PlatformError::Failed(error.to_string()))?;
    std::thread::spawn(move || {
        let _ = child.wait();
    });
    Ok(())
}

/// Settings → Plugins' Show Folder: only on Windows here.
#[cfg(not(windows))]
pub fn open_folder(_path: &std::path::Path) -> PlatformResult<()> {
    Err(powerup_core::platform::PlatformError::Unsupported(
        String::from("opening a folder this way works only on Windows"),
    ))
}

/// A link in the Last reply card (DESIGN v2.64 C): the default browser
/// opens it, through `ShellExecuteW`'s "open" (no `rundll32` or `cmd`, so
/// no shell ever reads the address). The runtime has checked it is a web
/// address. It waits for the shell, so the app calls it off the main
/// thread; COM is set up for this thread first, as the shell asks.
#[cfg(windows)]
pub fn open_link(url: &str) -> PlatformResult<()> {
    use windows_sys::Win32::System::Com::{
        CoInitializeEx, CoUninitialize, COINIT_APARTMENTTHREADED, COINIT_DISABLE_OLE1DDE,
    };
    use windows_sys::Win32::UI::Shell::ShellExecuteW;
    use windows_sys::Win32::UI::WindowsAndMessaging::SW_SHOWNORMAL;

    let wide = |text: &str| -> Vec<u16> { text.encode_utf16().chain(Some(0)).collect() };
    let operation = wide("open");
    let file = wide(url);
    // SAFETY: no reserved pointer; a thread may initialize COM once.
    let initialized = unsafe {
        CoInitializeEx(
            std::ptr::null(),
            (COINIT_APARTMENTTHREADED | COINIT_DISABLE_OLE1DDE) as u32,
        )
    };
    // SAFETY: both strings are NUL-terminated and outlive the call; the
    // other pointers may be null.
    let result = unsafe {
        ShellExecuteW(
            std::ptr::null_mut(),
            operation.as_ptr(),
            file.as_ptr(),
            std::ptr::null(),
            std::ptr::null(),
            SW_SHOWNORMAL,
        )
    };
    if initialized >= 0 {
        // SAFETY: paired with the successful CoInitializeEx above.
        unsafe { CoUninitialize() };
    }
    // Above 32 is success; the rest are the shell's error codes.
    let code = result as isize;
    if code > 32 {
        Ok(())
    } else {
        Err(powerup_core::platform::PlatformError::Failed(format!(
            "the shell refused it (error {code})"
        )))
    }
}

/// A link in the Last reply card: only on Windows here.
#[cfg(not(windows))]
pub fn open_link(_url: &str) -> PlatformResult<()> {
    Err(powerup_core::platform::PlatformError::Unsupported(
        String::from("opening a link this way works only on Windows"),
    ))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_dualsense_is_recognised_by_its_ids() {
        assert_eq!(likely_profile(0x054C, 0x0CE6), "dualsense");
        assert_eq!(likely_profile(0x054C, 0x0DF2), "dualsense");
        assert_eq!(likely_profile(0x045E, 0x0B13), "xbox");
        assert_eq!(
            likely_profile(0x054C, 0x09CC),
            "dualsense",
            "a DualShock 4 has the DualSense's buttons, as on macOS"
        );
        assert_eq!(likely_profile(0x2DC8, 0x6012), "generic-gamepad");
    }

    #[test]
    fn wide_strings_stop_at_the_first_nul() {
        let wide: Vec<u16> = "Pad\0junk".encode_utf16().collect();
        assert_eq!(wide_to_string(&wide), "Pad");
        assert_eq!(wide_to_string(&[]), "");
    }

    #[cfg(not(windows))]
    #[test]
    fn elsewhere_the_lists_say_they_are_windows_only() {
        assert!(audio_inputs().is_err());
        assert!(game_controllers().is_err());
        assert!(open_folder(std::path::Path::new(".")).is_err());
    }

    #[cfg(windows)]
    #[test]
    fn on_windows_the_lists_run_without_devices() {
        // A CI runner has no microphone or pad; the calls must still work.
        assert!(audio_inputs().is_ok());
        assert!(audio_outputs().is_ok());
        assert!(game_controllers().is_ok());
    }
}
