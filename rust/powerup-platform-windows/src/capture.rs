//! Microphone capture on Windows (#169, DESIGN v2.35): 16 kHz mono 16-bit
//! through winmm's waveIn, from the Input slot's device (`wavein:N`, as
//! `devices::audio_inputs` lists them) or the system default. The driver
//! converts the format (`WAVE_MAPPED`). A thread polls ten 100 ms buffers
//! in order and keeps what they recorded; stop hands it back as samples.

use powerup_core::platform::{AudioDevice, AudioInput, PlatformResult};

#[cfg(not(windows))]
mod imp {
    use powerup_core::platform::{PlatformError, PlatformResult};

    pub struct Capture;

    pub fn start(_device: Option<&str>, _rate: u32) -> PlatformResult<Capture> {
        Err(PlatformError::Unsupported(String::from(
            "microphone capture works only on Windows",
        )))
    }

    pub fn stop(_capture: Capture) -> Vec<f32> {
        Vec::new()
    }
}

#[cfg(windows)]
mod imp {
    use std::mem::size_of;
    use std::sync::atomic::{AtomicBool, Ordering};
    use std::sync::Arc;
    use std::thread::JoinHandle;
    use std::time::Duration;

    use powerup_core::platform::voice::samples_from_pcm16;
    use powerup_core::platform::{PlatformError, PlatformResult};
    use windows_sys::Win32::Media::Audio::{
        waveInAddBuffer, waveInClose, waveInOpen, waveInPrepareHeader, waveInReset, waveInStart,
        waveInStop, waveInUnprepareHeader, CALLBACK_NULL, HWAVEIN, WAVEFORMATEX, WAVEHDR,
        WAVE_FORMAT_PCM, WAVE_MAPPED, WAVE_MAPPER, WHDR_DONE,
    };

    const BUFFERS: usize = 10;
    const BUFFER_SECONDS: f64 = 0.1;

    struct Device(HWAVEIN);
    // SAFETY: a waveIn handle may be used from any thread; this one is
    // used by the capture thread only once handed over.
    unsafe impl Send for Device {}

    pub struct Capture {
        stop: Arc<AtomicBool>,
        thread: JoinHandle<Vec<u8>>,
    }

    fn device_id(uid: Option<&str>) -> u32 {
        uid.and_then(|uid| uid.strip_prefix("wavein:"))
            .and_then(|index| index.parse().ok())
            .unwrap_or(WAVE_MAPPER)
    }

    pub fn start(device: Option<&str>, rate: u32) -> PlatformResult<Capture> {
        let id = device_id(device);
        let format = WAVEFORMATEX {
            wFormatTag: WAVE_FORMAT_PCM as u16,
            nChannels: 1,
            nSamplesPerSec: rate,
            nAvgBytesPerSec: rate * 2,
            nBlockAlign: 2,
            wBitsPerSample: 16,
            cbSize: 0,
        };
        let mut handle: HWAVEIN = std::ptr::null_mut();
        let flags = if id == WAVE_MAPPER {
            CALLBACK_NULL
        } else {
            CALLBACK_NULL | WAVE_MAPPED
        };
        // SAFETY: plain out-pointer and format struct; no callback.
        let result = unsafe { waveInOpen(&mut handle, id, &format, 0, 0, flags) };
        if result != 0 || handle.is_null() {
            return Err(PlatformError::Failed(format!(
                "Couldn't open the microphone (error {result}). Check Settings → Privacy → Microphone."
            )));
        }
        let device = Device(handle);
        let stop = Arc::new(AtomicBool::new(false));
        let stopping = Arc::clone(&stop);
        let buffer_bytes = ((f64::from(rate) * BUFFER_SECONDS) as usize).max(160) * 2;
        let thread = std::thread::spawn(move || record(device, buffer_bytes, &stopping));
        Ok(Capture { stop, thread })
    }

    fn record(device: Device, buffer_bytes: usize, stop: &AtomicBool) -> Vec<u8> {
        let handle = device.0;
        let header_size = size_of::<WAVEHDR>() as u32;
        let mut buffers: Vec<Vec<u8>> = (0..BUFFERS).map(|_| vec![0u8; buffer_bytes]).collect();
        // Boxed, so each header keeps its address while the driver holds it.
        let mut headers: Vec<Box<WAVEHDR>> = buffers
            .iter_mut()
            .map(|buffer| {
                Box::new(WAVEHDR {
                    lpData: buffer.as_mut_ptr(),
                    dwBufferLength: buffer.len() as u32,
                    dwBytesRecorded: 0,
                    dwUser: 0,
                    dwFlags: 0,
                    dwLoops: 0,
                    lpNext: std::ptr::null_mut(),
                    reserved: 0,
                })
            })
            .collect();
        let mut recorded = Vec::new();
        // SAFETY: every header points into a buffer that outlives the
        // device; headers are unprepared before the buffers drop.
        unsafe {
            for header in &mut headers {
                waveInPrepareHeader(handle, header.as_mut(), header_size);
                waveInAddBuffer(handle, header.as_mut(), header_size);
            }
            waveInStart(handle);
            let mut next = 0usize;
            let mut take_done =
                |headers: &mut Vec<Box<WAVEHDR>>, requeue: bool, next: &mut usize| loop {
                    let header = &mut headers[*next];
                    let flags = header.dwFlags;
                    if flags & WHDR_DONE == 0 {
                        break;
                    }
                    let length = (header.dwBytesRecorded as usize).min(buffer_bytes);
                    recorded.extend_from_slice(std::slice::from_raw_parts(header.lpData, length));
                    header.dwBytesRecorded = 0;
                    header.dwFlags = flags & !WHDR_DONE;
                    if requeue {
                        waveInAddBuffer(handle, header.as_mut(), header_size);
                    } else {
                        header.dwFlags = 0;
                    }
                    *next = (*next + 1) % BUFFERS;
                    if !requeue
                        && headers.iter().all(|header| {
                            let flags = header.dwFlags;
                            flags & WHDR_DONE == 0
                        })
                    {
                        break;
                    }
                };
            while !stop.load(Ordering::Relaxed) {
                take_done(&mut headers, true, &mut next);
                std::thread::sleep(Duration::from_millis(10));
            }
            waveInStop(handle);
            // Reset hands back every queued buffer, marked done.
            waveInReset(handle);
            take_done(&mut headers, false, &mut next);
            for header in &mut headers {
                waveInUnprepareHeader(handle, header.as_mut(), header_size);
            }
            waveInClose(handle);
        }
        drop(headers);
        drop(buffers);
        recorded
    }

    pub fn stop(capture: Capture) -> Vec<f32> {
        capture.stop.store(true, Ordering::Relaxed);
        capture
            .thread
            .join()
            .map(|bytes| samples_from_pcm16(&bytes))
            .unwrap_or_default()
    }
}

/// The microphone, through winmm on Windows.
#[derive(Default)]
pub struct WindowsAudioInput {
    running: Option<imp::Capture>,
}

impl AudioInput for WindowsAudioInput {
    fn devices(&self) -> PlatformResult<Vec<AudioDevice>> {
        crate::devices::audio_inputs()
    }

    fn start(&mut self, device_uid: Option<&str>, sample_rate: u32) -> PlatformResult<()> {
        if let Some(previous) = self.running.take() {
            imp::stop(previous);
        }
        self.running = Some(imp::start(device_uid, sample_rate)?);
        Ok(())
    }

    fn stop(&mut self) -> Vec<f32> {
        self.running.take().map(imp::stop).unwrap_or_default()
    }
}
