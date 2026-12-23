//! Microphone capture on Windows (#169, DESIGN v2.35): 16 kHz mono 16-bit
//! through winmm's waveIn, from the Input slot's device (`wavein:N`, as
//! `devices::audio_inputs` lists them) or the system default. The driver
//! converts the format (`WAVE_MAPPED`). A thread polls ten buffers in
//! order and hands each one's bytes to a sink: a capture keeps them and
//! stop hands them back as samples; the input level meter (DESIGN v2.53)
//! keeps only the loudest RMS level and drops the bytes.

use powerup_core::platform::{AudioDevice, AudioInput, InputMeter, PlatformResult};

#[cfg(not(windows))]
mod imp {
    use powerup_core::platform::{PlatformError, PlatformResult};

    pub struct Capture;

    pub struct Meter;

    fn only_on_windows<T>() -> PlatformResult<T> {
        Err(PlatformError::Unsupported(String::from(
            "microphone capture works only on Windows",
        )))
    }

    pub fn start(_device: Option<&str>, _rate: u32) -> PlatformResult<Capture> {
        only_on_windows()
    }

    pub fn stop(_capture: Capture) -> Vec<f32> {
        Vec::new()
    }

    pub fn start_meter(_device: Option<&str>) -> PlatformResult<Meter> {
        only_on_windows()
    }

    pub fn meter_level(_meter: &Meter) -> PlatformResult<f32> {
        only_on_windows()
    }

    pub fn stop_meter(_meter: Meter) {}
}

#[cfg(windows)]
mod imp {
    use std::mem::size_of;
    use std::sync::atomic::{AtomicBool, AtomicU32, Ordering};
    use std::sync::Arc;
    use std::thread::JoinHandle;
    use std::time::{Duration, Instant};

    use powerup_core::platform::voice::{rms, samples_from_pcm16, CAPTURE_RATE};
    use powerup_core::platform::{PlatformError, PlatformResult};
    use windows_sys::Win32::Media::Audio::{
        waveInAddBuffer, waveInClose, waveInOpen, waveInPrepareHeader, waveInReset, waveInStart,
        waveInStop, waveInUnprepareHeader, CALLBACK_NULL, HWAVEIN, WAVEFORMATEX, WAVEHDR,
        WAVE_FORMAT_PCM, WAVE_MAPPED, WAVE_MAPPER, WHDR_DONE,
    };

    const BUFFERS: usize = 10;
    /// A capture's buffers are 100 ms; the meter's 50 ms, so the bar
    /// moves with speech.
    const CAPTURE_BUFFER_SECONDS: f64 = 0.1;
    const METER_BUFFER_SECONDS: f64 = 0.05;
    /// No buffer done for this long means the device went away (a buffer
    /// is done every 100 ms at most): the recording ends.
    const STALL: Duration = Duration::from_secs(2);

    struct Device(HWAVEIN);
    // SAFETY: a waveIn handle may be used from any thread; this one is
    // used by the capture thread only once handed over.
    unsafe impl Send for Device {}

    pub struct Capture {
        stop: Arc<AtomicBool>,
        thread: JoinHandle<Vec<u8>>,
    }

    /// The input level meter: the loudest RMS level since the last read,
    /// as `f32` bits (`fetch_max` on the bits orders non-negative floats
    /// as their values).
    pub struct Meter {
        stop: Arc<AtomicBool>,
        peak: Arc<AtomicU32>,
        thread: JoinHandle<()>,
    }

    fn device_id(uid: Option<&str>) -> u32 {
        uid.and_then(|uid| uid.strip_prefix("wavein:"))
            .and_then(|index| index.parse().ok())
            .unwrap_or(WAVE_MAPPER)
    }

    /// The bytes of one buffer at `rate` lasting `seconds`.
    fn buffer_bytes(rate: u32, seconds: f64) -> usize {
        ((f64::from(rate) * seconds) as usize).max(160) * 2
    }

    pub fn start(device: Option<&str>, rate: u32) -> PlatformResult<Capture> {
        let device = open(device, rate)?;
        let stop = Arc::new(AtomicBool::new(false));
        let stopping = Arc::clone(&stop);
        let bytes = buffer_bytes(rate, CAPTURE_BUFFER_SECONDS);
        let thread = std::thread::spawn(move || {
            let mut recorded = Vec::new();
            record(device, bytes, &stopping, &mut |chunk: &[u8]| {
                recorded.extend_from_slice(chunk)
            });
            recorded
        });
        Ok(Capture { stop, thread })
    }

    pub fn start_meter(device: Option<&str>) -> PlatformResult<Meter> {
        let device = open(device, CAPTURE_RATE)?;
        let stop = Arc::new(AtomicBool::new(false));
        let peak = Arc::new(AtomicU32::new(0));
        let stopping = Arc::clone(&stop);
        let loudest = Arc::clone(&peak);
        let bytes = buffer_bytes(CAPTURE_RATE, METER_BUFFER_SECONDS);
        let thread = std::thread::spawn(move || {
            record(device, bytes, &stopping, &mut |chunk: &[u8]| {
                let level = rms(&samples_from_pcm16(chunk));
                loudest.fetch_max(level.to_bits(), Ordering::Relaxed);
            });
        });
        Ok(Meter { stop, peak, thread })
    }

    pub fn meter_level(meter: &Meter) -> PlatformResult<f32> {
        if meter.thread.is_finished() {
            return Err(PlatformError::Failed(String::from(
                "The microphone stopped.",
            )));
        }
        Ok(f32::from_bits(meter.peak.swap(0, Ordering::Relaxed)))
    }

    pub fn stop_meter(meter: Meter) {
        meter.stop.store(true, Ordering::Relaxed);
        let _ = meter.thread.join();
    }

    /// Opens the device for 16-bit mono at `rate`.
    fn open(device: Option<&str>, rate: u32) -> PlatformResult<Device> {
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
        Ok(Device(handle))
    }

    /// Records until `stop`, handing each done buffer's bytes to `sink`
    /// in order; the device is closed before it returns. It ends early
    /// when the device fails (waveIn refuses to start or to take a buffer
    /// back, or no buffer is done for [`STALL`], as when the microphone is
    /// unplugged), so a meter's `level()` says the microphone stopped.
    fn record(device: Device, buffer_bytes: usize, stop: &AtomicBool, sink: &mut dyn FnMut(&[u8])) {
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
        // SAFETY: every header points into a buffer that outlives the
        // device; headers are unprepared before the buffers drop.
        unsafe {
            let mut healthy = true;
            for header in &mut headers {
                waveInPrepareHeader(handle, header.as_mut(), header_size);
                healthy &= waveInAddBuffer(handle, header.as_mut(), header_size) == 0;
            }
            healthy &= waveInStart(handle) == 0;
            let mut next = 0usize;
            // Hands on the done buffers in order: how many, and whether one
            // couldn't be queued again.
            let mut take_done =
                |headers: &mut Vec<Box<WAVEHDR>>, requeue: bool, next: &mut usize| {
                    let mut taken = 0usize;
                    let mut refused = false;
                    loop {
                        let header = &mut headers[*next];
                        let flags = header.dwFlags;
                        if flags & WHDR_DONE == 0 {
                            break;
                        }
                        let length = (header.dwBytesRecorded as usize).min(buffer_bytes);
                        sink(std::slice::from_raw_parts(header.lpData, length));
                        taken += 1;
                        header.dwBytesRecorded = 0;
                        header.dwFlags = flags & !WHDR_DONE;
                        if requeue {
                            refused |= waveInAddBuffer(handle, header.as_mut(), header_size) != 0;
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
                    }
                    (taken, refused)
                };
            let mut last_done = Instant::now();
            while healthy && !stop.load(Ordering::Relaxed) {
                let (taken, refused) = take_done(&mut headers, true, &mut next);
                if taken > 0 {
                    last_done = Instant::now();
                }
                healthy = !refused && last_done.elapsed() < STALL;
                if healthy {
                    std::thread::sleep(Duration::from_millis(10));
                }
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

/// Settings → Devices' input level meter, through winmm on Windows (the
/// same waveIn recording as a capture, 50 ms buffers at the capture rate).
/// Each buffer becomes one RMS level and is dropped.
#[derive(Default)]
pub struct WindowsInputMeter {
    running: Option<imp::Meter>,
}

impl InputMeter for WindowsInputMeter {
    fn start(&mut self, device_uid: Option<&str>) -> PlatformResult<()> {
        self.stop();
        self.running = Some(imp::start_meter(device_uid)?);
        Ok(())
    }

    fn level(&mut self) -> PlatformResult<f32> {
        match &self.running {
            Some(meter) => imp::meter_level(meter),
            None => Err(powerup_core::platform::PlatformError::Failed(String::from(
                "The meter isn't running.",
            ))),
        }
    }

    fn stop(&mut self) {
        if let Some(meter) = self.running.take() {
            imp::stop_meter(meter);
        }
    }
}

impl Drop for WindowsInputMeter {
    fn drop(&mut self) {
        self.stop();
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use powerup_core::platform::PlatformError;

    #[cfg(not(windows))]
    #[test]
    fn off_windows_the_meter_says_it_is_unsupported() {
        let mut meter = WindowsInputMeter::default();
        assert!(matches!(
            meter.start(None),
            Err(PlatformError::Unsupported(_))
        ));
        assert!(meter.level().is_err(), "not running: no level");
        meter.stop();
    }

    #[test]
    fn a_meter_that_never_started_has_no_level() {
        let mut meter = WindowsInputMeter::default();
        assert!(matches!(meter.level(), Err(PlatformError::Failed(_))));
    }
}
