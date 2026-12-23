//! Voice capture rules for the platforms that bring their own recognizer
//! (#169, DESIGN v2.35): the audio handed to it, the engine's command line
//! and output, and what an empty capture does. Pure, so every rule is
//! tested on every OS; the Windows crate only captures, runs and reads.
//!
//! The engine is whisper.cpp's `whisper-cli`, one process per utterance,
//! as spike S5 measures it; the arguments are the spike's own.

use std::path::Path;

/// The rate every capture is handed to the recognizer at.
pub const CAPTURE_RATE: u32 = 16_000;

/// Less than this much audio is no utterance: the engine is not started.
pub const MINIMUM_SECONDS: f64 = 0.3;

/// The error haptic: two short buzzes, 0.14 s apart (macOS:
/// `AppState.errorHaptic`): (delay from the first, intensity, seconds).
pub const ERROR_HAPTIC: [(f64, f64, f64); 2] = [(0.0, 0.9, 0.06), (0.14, 0.9, 0.06)];

/// What a finished capture leads to.
#[derive(Debug, Clone, PartialEq)]
pub enum CaptureOutcome {
    /// Send this as the prompt.
    Send(String),
    /// Nothing usable was heard: play [`ERROR_HAPTIC`] and send nothing
    /// (macOS: "buzz twice so the user knows without looking").
    NothingHeard,
}

/// The outcome of a transcript (`None`: the engine gave nothing).
pub fn capture_outcome(transcript: Option<&str>) -> CaptureOutcome {
    match transcript.map(str::trim).filter(|text| !text.is_empty()) {
        Some(text) => CaptureOutcome::Send(text.to_owned()),
        None => CaptureOutcome::NothingHeard,
    }
}

/// Whether `samples` at `rate` are long enough to transcribe.
pub fn long_enough(samples: usize, rate: u32) -> bool {
    rate > 0 && samples as f64 / f64::from(rate) >= MINIMUM_SECONDS
}

/// Interleaved frames to mono at [`CAPTURE_RATE`]: channels averaged, then
/// resampled linearly. Enough for speech; the engine resamples nothing.
pub fn to_capture_rate(interleaved: &[f32], channels: u16, rate: u32) -> Vec<f32> {
    let channels = usize::from(channels.max(1));
    let mono: Vec<f32> = interleaved
        .chunks(channels)
        .map(|frame| frame.iter().sum::<f32>() / frame.len() as f32)
        .collect();
    if rate == CAPTURE_RATE || rate == 0 || mono.is_empty() {
        return mono;
    }
    let ratio = f64::from(rate) / f64::from(CAPTURE_RATE);
    let length = ((mono.len() as f64) / ratio).floor() as usize;
    (0..length)
        .map(|index| {
            let position = index as f64 * ratio;
            let left = position.floor() as usize;
            let right = (left + 1).min(mono.len() - 1);
            let weight = (position - left as f64) as f32;
            mono[left] * (1.0 - weight) + mono[right] * weight
        })
        .collect()
}

/// Mono samples (-1 to 1) as a 16-bit PCM WAV file.
pub fn pcm16_wav(samples: &[f32], rate: u32) -> Vec<u8> {
    let data_bytes = (samples.len() * 2) as u32;
    let mut wav = Vec::with_capacity(44 + samples.len() * 2);
    wav.extend_from_slice(b"RIFF");
    wav.extend_from_slice(&(36 + data_bytes).to_le_bytes());
    wav.extend_from_slice(b"WAVEfmt ");
    wav.extend_from_slice(&16u32.to_le_bytes());
    wav.extend_from_slice(&1u16.to_le_bytes()); // PCM
    wav.extend_from_slice(&1u16.to_le_bytes()); // mono
    wav.extend_from_slice(&rate.to_le_bytes());
    wav.extend_from_slice(&(rate * 2).to_le_bytes());
    wav.extend_from_slice(&2u16.to_le_bytes());
    wav.extend_from_slice(&16u16.to_le_bytes());
    wav.extend_from_slice(b"data");
    wav.extend_from_slice(&data_bytes.to_le_bytes());
    for sample in samples {
        let value = if sample.is_nan() {
            0.0
        } else {
            sample.clamp(-1.0, 1.0)
        };
        wav.extend_from_slice(&((value * f32::from(i16::MAX)).round() as i16).to_le_bytes());
    }
    wav
}

/// 16-bit little-endian PCM bytes as samples.
pub fn samples_from_pcm16(bytes: &[u8]) -> Vec<f32> {
    let (pairs, _) = bytes.as_chunks::<2>();
    pairs
        .iter()
        .map(|pair| f32::from(i16::from_le_bytes(*pair)) / 32768.0)
        .collect()
}

/// The root-mean-square level of one buffer, 0 to 1: what the input level
/// meter keeps of it (DESIGN v2.53). Non-finite samples are left out, an
/// empty buffer is silence, and a clipped one reads 1.
pub fn rms(samples: &[f32]) -> f32 {
    let (sum, count) = samples.iter().filter(|sample| sample.is_finite()).fold(
        (0.0f64, 0usize),
        |(sum, count), sample| {
            let value = f64::from(*sample);
            (sum + value * value, count + 1)
        },
    );
    if count == 0 {
        return 0.0;
    }
    ((sum / count as f64).sqrt() as f32).clamp(0.0, 1.0)
}

/// The `whisper-cli` arguments for one utterance, the spike's own (S5,
/// `run-whisper.ps1`): no timestamps, the text written to
/// `<output_prefix>.txt`. `language` is a code or `auto`.
pub fn whisper_arguments(
    model: &Path,
    wav: &Path,
    output_prefix: &Path,
    language: &str,
    threads: u32,
    prompt: Option<&str>,
) -> Vec<String> {
    let language = match language.trim() {
        "" => "auto",
        other => other,
    };
    let mut arguments = vec![
        String::from("-m"),
        model.to_string_lossy().into_owned(),
        String::from("-f"),
        wav.to_string_lossy().into_owned(),
        String::from("-l"),
        language.to_owned(),
        String::from("-t"),
        threads.clamp(1, 64).to_string(),
        String::from("-nt"),
        String::from("-otxt"),
        String::from("-of"),
        output_prefix.to_string_lossy().into_owned(),
    ];
    if let Some(prompt) = prompt.map(str::trim).filter(|prompt| !prompt.is_empty()) {
        arguments.push(String::from("--prompt"));
        arguments.push(prompt.to_owned());
    }
    arguments
}

/// The language whisper is asked for from a locale: `zh-CN` is `zh`, a
/// blank or `auto` one detects it.
pub fn whisper_language(locale: &str) -> String {
    let code = locale
        .trim()
        .split(['-', '_'])
        .next()
        .unwrap_or_default()
        .to_lowercase();
    if code.is_empty() || code == "auto" {
        String::from("auto")
    } else {
        code
    }
}

/// Whisper's text as a prompt: its non-speech markers (`[BLANK_AUDIO]`,
/// `[MUSIC]`, `(silence)`, `[ Silence ]` …) removed, lines joined, spaces
/// collapsed.
pub fn clean_transcript(raw: &str) -> String {
    let mut text = String::with_capacity(raw.len());
    let mut depth: Option<char> = None;
    for character in raw.chars() {
        match (depth, character) {
            (None, '[') => depth = Some(']'),
            (None, '(') => depth = Some(')'),
            (Some(close), c) if c == close => depth = None,
            (Some(_), _) => {}
            (None, c) => text.push(c),
        }
    }
    text.split_whitespace().collect::<Vec<_>>().join(" ")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn an_empty_transcript_is_the_error_haptic_and_nothing_else() {
        assert_eq!(capture_outcome(None), CaptureOutcome::NothingHeard);
        assert_eq!(capture_outcome(Some(" \n ")), CaptureOutcome::NothingHeard);
        assert_eq!(
            capture_outcome(Some(" run the tests ")),
            CaptureOutcome::Send(String::from("run the tests"))
        );
        assert_eq!(ERROR_HAPTIC.len(), 2);
    }

    #[test]
    fn the_meter_level_is_the_buffers_rms() {
        assert_eq!(rms(&[]), 0.0, "an empty buffer is silence");
        assert_eq!(rms(&[0.0; 64]), 0.0);
        assert_eq!(
            rms(&[1.0, -1.0, 1.0, -1.0]),
            1.0,
            "a full-scale square wave"
        );
        assert_eq!(rms(&[0.5, -0.5]), 0.5);
        assert_eq!(
            rms(&[0.5, f32::NAN, -0.5, f32::INFINITY]),
            0.5,
            "non-finite samples are left out"
        );
        assert_eq!(rms(&[f32::NAN]), 0.0);
        assert_eq!(rms(&[2.0, -3.0]), 1.0, "a clipped buffer reads 1");
    }

    #[test]
    fn whisper_markers_are_not_speech() {
        assert_eq!(clean_transcript("[BLANK_AUDIO]\n"), "");
        assert_eq!(clean_transcript(" [ Silence ] (music)  "), "");
        assert_eq!(
            clean_transcript("把 parseConfig\n改成 async [MUSIC] 吧"),
            "把 parseConfig 改成 async 吧"
        );
    }

    #[test]
    fn the_arguments_are_the_spike_s() {
        let arguments = whisper_arguments(
            Path::new("m.bin"),
            Path::new("a.wav"),
            Path::new("out"),
            "",
            0,
            Some(" parseConfig "),
        );
        assert_eq!(
            arguments,
            [
                "-m",
                "m.bin",
                "-f",
                "a.wav",
                "-l",
                "auto",
                "-t",
                "1",
                "-nt",
                "-otxt",
                "-of",
                "out",
                "--prompt",
                "parseConfig"
            ]
        );
        assert_eq!(whisper_language("zh-CN"), "zh");
        assert_eq!(whisper_language("en_US"), "en");
        assert_eq!(whisper_language(" "), "auto");
    }

    #[test]
    fn a_wav_has_the_header_whisper_reads() {
        let wav = pcm16_wav(&[0.0, 1.0, -1.0, f32::NAN], CAPTURE_RATE);
        assert_eq!(&wav[..4], b"RIFF");
        assert_eq!(&wav[8..16], b"WAVEfmt ");
        assert_eq!(
            u32::from_le_bytes([wav[24], wav[25], wav[26], wav[27]]),
            16_000
        );
        assert_eq!(u32::from_le_bytes([wav[40], wav[41], wav[42], wav[43]]), 8);
        assert_eq!(samples_from_pcm16(&wav[44..]).len(), 4);
        assert_eq!(i16::from_le_bytes([wav[46], wav[47]]), i16::MAX);
        assert_eq!(i16::from_le_bytes([wav[50], wav[51]]), 0, "NaN is silence");
    }

    #[test]
    fn capture_is_mixed_down_and_resampled() {
        let stereo_48k: Vec<f32> = (0..9600).flat_map(|_| [0.5, -0.5]).collect();
        let mono = to_capture_rate(&stereo_48k, 2, 48_000);
        assert_eq!(mono.len(), 3200, "0.2 s at 16 kHz");
        assert!(mono.iter().all(|sample| sample.abs() < 1e-6));
        assert_eq!(
            to_capture_rate(&[0.25; 10], 1, CAPTURE_RATE),
            vec![0.25; 10]
        );
        assert!(to_capture_rate(&[], 2, 44_100).is_empty());
    }

    #[test]
    fn a_tap_is_too_short_to_transcribe() {
        assert!(!long_enough(1600, CAPTURE_RATE), "0.1 s");
        assert!(long_enough(4800, CAPTURE_RATE), "0.3 s");
        assert!(!long_enough(4800, 0));
    }
}
