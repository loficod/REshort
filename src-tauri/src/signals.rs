use crate::models::{AudioPeak, ChatMarker, EnergyLevel, SignalsReport, SilenceRange};
use serde_json::Value;
use std::fs::File;
use std::io::{Read, Seek, SeekFrom};
use std::path::Path;
use thiserror::Error;

#[derive(Debug, Clone)]
pub struct SignalsConfig {
    /// Analysis window in milliseconds (e.g. 250 ms).
    pub rms_window_ms: u64,
    /// Threshold below which a window is considered silence (dBFS).
    pub silence_threshold_db: f32,
    /// Minimum contiguous silence duration to emit a `SilenceRange` (e.g. 1500 ms).
    pub min_silence_ms: u64,
    /// RMS dBFS threshold for `EnergyLevel::Medium`.
    pub medium_peak_db: f32,
    /// RMS dBFS threshold for `EnergyLevel::High`.
    pub high_peak_db: f32,
}

impl Default for SignalsConfig {
    fn default() -> Self {
        Self {
            rms_window_ms: 250,
            silence_threshold_db: -38.0,
            min_silence_ms: 1500,
            medium_peak_db: -22.0,
            high_peak_db: -12.0,
        }
    }
}

#[derive(Debug, Error)]
pub enum SignalsError {
    #[error("I/O error: {0}")]
    Io(#[from] std::io::Error),
    #[error("Invalid WAV file: {0}")]
    InvalidWav(&'static str),
    #[error("Unsupported WAV format (expected 16-bit PCM)")]
    UnsupportedWavFormat,
    #[error("Invalid markers/chat JSON: {0}")]
    InvalidJson(#[from] serde_json::Error),
}

/// Reads a 16-bit PCM mono/stereo WAV file by scanning RIFF chunks properly.
pub fn read_pcm16_wav(path: &Path) -> Result<(u32, Vec<i16>), SignalsError> {
    let mut file = File::open(path)?;
    let mut header = [0u8; 12];
    file.read_exact(&mut header)?;

    if &header[0..4] != b"RIFF" || &header[8..12] != b"WAVE" {
        return Err(SignalsError::InvalidWav("missing RIFF/WAVE header"));
    }

    let mut sample_rate = 0u32;
    let mut audio_format = 0u16;
    let mut bits_per_sample = 0u16;
    let mut channels = 1u16;
    let mut raw_pcm: Option<Vec<u8>> = None;

    loop {
        let mut chunk_header = [0u8; 8];
        match file.read_exact(&mut chunk_header) {
            Ok(()) => {}
            Err(e) if e.kind() == std::io::ErrorKind::UnexpectedEof => break,
            Err(e) => return Err(SignalsError::Io(e)),
        }

        let chunk_id = &chunk_header[0..4];
        let chunk_size = u32::from_le_bytes([
            chunk_header[4],
            chunk_header[5],
            chunk_header[6],
            chunk_header[7],
        ]) as u64;

        if chunk_id == b"fmt " {
            let mut fmt_buf = vec![0u8; chunk_size as usize];
            file.read_exact(&mut fmt_buf)?;
            if fmt_buf.len() < 16 {
                return Err(SignalsError::InvalidWav("fmt chunk too short"));
            }
            audio_format = u16::from_le_bytes([fmt_buf[0], fmt_buf[1]]);
            channels = u16::from_le_bytes([fmt_buf[2], fmt_buf[3]]);
            sample_rate = u32::from_le_bytes([fmt_buf[4], fmt_buf[5], fmt_buf[6], fmt_buf[7]]);
            bits_per_sample = u16::from_le_bytes([fmt_buf[14], fmt_buf[15]]);
        } else if chunk_id == b"data" {
            let mut data_buf = vec![0u8; chunk_size as usize];
            file.read_exact(&mut data_buf)?;
            raw_pcm = Some(data_buf);
        } else {
            file.seek(SeekFrom::Current(chunk_size as i64))?;
        }

        // RIFF chunks are word-aligned (even byte offset).
        if chunk_size % 2 == 1 {
            let _ = file.seek(SeekFrom::Current(1));
        }
    }

    if audio_format != 1 || bits_per_sample != 16 || sample_rate == 0 {
        return Err(SignalsError::UnsupportedWavFormat);
    }

    let bytes = raw_pcm.ok_or(SignalsError::InvalidWav("missing data chunk"))?;
    let mut samples = Vec::with_capacity(bytes.len() / (2 * channels.max(1) as usize));

    if channels <= 1 {
        for pair in bytes.chunks_exact(2) {
            samples.push(i16::from_le_bytes([pair[0], pair[1]]));
        }
    } else {
        // Mix down multi-channel frames to mono average.
        let frame_bytes = 2 * channels as usize;
        for frame in bytes.chunks_exact(frame_bytes) {
            let mut sum = 0i32;
            for ch in 0..channels as usize {
                sum += i16::from_le_bytes([frame[ch * 2], frame[ch * 2 + 1]]) as i32;
            }
            samples.push((sum / channels as i32) as i16);
        }
    }

    Ok((sample_rate, samples))
}

/// Computes RMS peaks and contiguous silence intervals in pure Rust.
pub fn analyze_pcm_rms(
    samples: &[i16],
    sample_rate: u32,
    config: &SignalsConfig,
) -> (Vec<AudioPeak>, Vec<SilenceRange>) {
    if samples.is_empty() || sample_rate == 0 || config.rms_window_ms == 0 {
        return (Vec::new(), Vec::new());
    }

    let window_samples = ((sample_rate as u64 * config.rms_window_ms) / 1000).max(1) as usize;
    let mut peaks = Vec::new();
    let mut silences = Vec::new();
    let mut current_silence_start: Option<u64> = None;

    for (idx, chunk) in samples.chunks(window_samples).enumerate() {
        let start_ms = (idx as u64 * window_samples as u64 * 1000) / sample_rate as u64;
        let end_ms = ((idx as u64 * window_samples as u64 + chunk.len() as u64) * 1000)
            / sample_rate as u64;

        let mut sum_sq = 0.0f64;
        let mut max_abs = 0.0f32;
        for &s in chunk {
            let norm = (s as f32) / (i16::MAX as f32);
            let abs = norm.abs();
            if abs > max_abs {
                max_abs = abs;
            }
            sum_sq += (norm as f64) * (norm as f64);
        }

        let rms = (sum_sq / chunk.len() as f64).sqrt() as f32;
        let rms_db = amplitude_to_dbfs(rms);
        let peak_db = amplitude_to_dbfs(max_abs);

        let level = if rms_db >= config.high_peak_db {
            EnergyLevel::High
        } else if rms_db >= config.medium_peak_db {
            EnergyLevel::Medium
        } else {
            EnergyLevel::Low
        };

        peaks.push(AudioPeak {
            start_ms,
            end_ms,
            rms_db,
            peak_db,
            level,
        });

        if rms_db < config.silence_threshold_db {
            if current_silence_start.is_none() {
                current_silence_start = Some(start_ms);
            }
        } else if let Some(s_start) = current_silence_start.take() {
            let duration_ms = start_ms.saturating_sub(s_start);
            if duration_ms >= config.min_silence_ms {
                silences.push(SilenceRange {
                    start_ms: s_start,
                    end_ms: start_ms,
                    duration_ms,
                });
            }
        }
    }

    if let Some(s_start) = current_silence_start {
        let end_ms = (samples.len() as u64 * 1000) / sample_rate as u64;
        let duration_ms = end_ms.saturating_sub(s_start);
        if duration_ms >= config.min_silence_ms {
            silences.push(SilenceRange {
                start_ms: s_start,
                end_ms,
                duration_ms,
            });
        }
    }

    (peaks, silences)
}

/// Converts normalized linear amplitude `[0.0, 1.0]` to dBFS (clamped at `-96.0`).
pub fn amplitude_to_dbfs(amp: f32) -> f32 {
    if amp <= 0.0000158 {
        -96.0
    } else {
        (20.0 * amp.log10()).clamp(-96.0, 0.0)
    }
}

/// Builds a full `SignalsReport` from a WAV file and optional chat/marker JSON.
pub fn build_signals_report(
    wav_path: &Path,
    markers_path: Option<&Path>,
    config: &SignalsConfig,
) -> Result<SignalsReport, SignalsError> {
    let (sample_rate, samples) = read_pcm16_wav(wav_path)?;
    let (peaks, silences) = analyze_pcm_rms(&samples, sample_rate, config);
    let markers = match markers_path {
        Some(path) => parse_chat_or_markers(path)?,
        None => Vec::new(),
    };

    Ok(SignalsReport {
        rms_window_ms: config.rms_window_ms,
        silence_threshold_db: config.silence_threshold_db,
        min_silence_ms: config.min_silence_ms,
        peaks,
        silences,
        markers,
    })
}

/// Parses optional chat JSON (Twitch-style `comments`) or generic marker arrays.
pub fn parse_chat_or_markers(path: &Path) -> Result<Vec<ChatMarker>, SignalsError> {
    let raw = std::fs::read_to_string(path)?;
    parse_chat_or_markers_str(&raw)
}

pub fn parse_chat_or_markers_str(json: &str) -> Result<Vec<ChatMarker>, SignalsError> {
    let value: Value = serde_json::from_str(json)?;
    let mut markers = Vec::new();

    if let Some(items) = value.as_array() {
        for item in items {
            if let Some(marker) = extract_generic_marker(item) {
                markers.push(marker);
            }
        }
    } else if let Some(comments) = value.get("comments").and_then(Value::as_array) {
        for comment in comments {
            let offset_sec = comment
                .get("content_offset_seconds")
                .and_then(Value::as_f64)
                .unwrap_or(0.0);
            let body = comment
                .get("message")
                .and_then(|m| m.get("body"))
                .and_then(Value::as_str)
                .unwrap_or("")
                .trim()
                .to_string();
            if !body.is_empty() {
                markers.push(ChatMarker {
                    timestamp_ms: (offset_sec.max(0.0) * 1000.0).round() as u64,
                    source: "chat".to_string(),
                    label: body,
                    intensity: 1.0,
                });
            }
        }
    } else if let Some(items) = value.get("markers").and_then(Value::as_array) {
        for item in items {
            if let Some(marker) = extract_generic_marker(item) {
                markers.push(marker);
            }
        }
    }

    markers.sort_by_key(|m| m.timestamp_ms);
    Ok(markers)
}

fn extract_generic_marker(item: &Value) -> Option<ChatMarker> {
    let timestamp_ms = item
        .get("timestamp_ms")
        .and_then(Value::as_u64)
        .or_else(|| {
            item.get("time_sec")
                .and_then(Value::as_f64)
                .map(|s| (s.max(0.0) * 1000.0).round() as u64)
        })?;

    let label = item
        .get("label")
        .or_else(|| item.get("text"))
        .and_then(Value::as_str)
        .unwrap_or("marker")
        .to_string();

    let source = item
        .get("source")
        .and_then(Value::as_str)
        .unwrap_or("marker")
        .to_string();

    let intensity = item
        .get("intensity")
        .and_then(Value::as_f64)
        .map(|v| v as f32)
        .unwrap_or(1.0);

    Some(ChatMarker {
        timestamp_ms,
        source,
        label,
        intensity,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::Write;
    use tempfile::NamedTempFile;

    #[test]
    fn detects_silence_and_high_rms_peaks() {
        let sample_rate = 16_000u32;
        let mut samples = Vec::new();
        // 2 seconds of silence
        samples.extend(std::iter::repeat(0i16).take(sample_rate as usize * 2));
        // 1 second of loud tone (~ -3 dBFS peak)
        for i in 0..sample_rate as usize {
            let t = i as f32 / sample_rate as f32;
            let val = (2.0 * std::f32::consts::PI * 440.0 * t).sin() * 20_000.0;
            samples.push(val as i16);
        }

        let cfg = SignalsConfig::default();
        let (peaks, silences) = analyze_pcm_rms(&samples, sample_rate, &cfg);

        assert_eq!(silences.len(), 1);
        assert!(silences[0].duration_ms >= 1500);
        assert!(peaks.iter().any(|p| p.level == EnergyLevel::High));
    }

    #[test]
    fn reads_wav_with_extra_junk_chunk() {
        let mut tmp = NamedTempFile::new().unwrap();
        let samples = [0i16, 1000, -1000, 12000];
        let data_len = (samples.len() * 2) as u32;
        let junk = b"LIST";
        let junk_len = 4u32;
        let total_size = 4 + (8 + 16) + (8 + junk_len) + (8 + data_len);

        tmp.write_all(b"RIFF").unwrap();
        tmp.write_all(&total_size.to_le_bytes()).unwrap();
        tmp.write_all(b"WAVE").unwrap();

        // fmt chunk (PCM 16kHz mono 16-bit)
        tmp.write_all(b"fmt ").unwrap();
        tmp.write_all(&16u32.to_le_bytes()).unwrap();
        tmp.write_all(&1u16.to_le_bytes()).unwrap(); // PCM
        tmp.write_all(&1u16.to_le_bytes()).unwrap(); // mono
        tmp.write_all(&16_000u32.to_le_bytes()).unwrap();
        tmp.write_all(&32_000u32.to_le_bytes()).unwrap(); // byte rate
        tmp.write_all(&2u16.to_le_bytes()).unwrap(); // block align
        tmp.write_all(&16u16.to_le_bytes()).unwrap(); // bits

        // extra chunk
        tmp.write_all(junk).unwrap();
        tmp.write_all(&junk_len.to_le_bytes()).unwrap();
        tmp.write_all(b"test").unwrap();

        // data chunk
        tmp.write_all(b"data").unwrap();
        tmp.write_all(&data_len.to_le_bytes()).unwrap();
        for s in samples {
            tmp.write_all(&s.to_le_bytes()).unwrap();
        }
        tmp.flush().unwrap();

        let (sr, decoded) = read_pcm16_wav(tmp.path()).unwrap();
        assert_eq!(sr, 16_000);
        assert_eq!(decoded, samples);
    }

    #[test]
    fn parses_twitch_style_chat_and_generic_markers() {
        let chat = r#"{
            "comments": [
                { "content_offset_seconds": 124.5, "message": { "body": "NO PUEDE SER" } },
                { "content_offset_seconds": 12.0, "message": { "body": "hola" } }
            ]
        }"#;
        let parsed = parse_chat_or_markers_str(chat).unwrap();
        assert_eq!(parsed.len(), 2);
        assert_eq!(parsed[0].timestamp_ms, 12_000);
        assert_eq!(parsed[1].timestamp_ms, 124_500);
        assert_eq!(parsed[1].label, "NO PUEDE SER");

        let generic = r#"[
            { "time_sec": 30.25, "text": "clutch ronda 20" }
        ]"#;
        let parsed_generic = parse_chat_or_markers_str(generic).unwrap();
        assert_eq!(parsed_generic.len(), 1);
        assert_eq!(parsed_generic[0].timestamp_ms, 30_250);
    }
}
