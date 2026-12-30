use crate::models::{AudioPeak, EnergyLevel, TranscriptSegment, WordTimestamp};
use crate::proc_util::configure_tokio_command;
use serde::Deserialize;
use std::path::{Path, PathBuf};
use std::process::Stdio;
use thiserror::Error;
use tokio::io::{AsyncBufReadExt, BufReader};
use tokio::process::Command as TokioCommand;
use tokio::sync::watch;

pub const TRANSCRIPT_CACHE_FILE: &str = "transcript.json";

#[derive(Debug, Clone)]
pub struct TranscribeConfig {
    /// Path to `whisper-cli` (Vulkan build).
    pub whisper_bin: PathBuf,
    /// Path to the GGML Whisper model (e.g. `ggml-large-v3-turbo-q5_0.bin`).
    pub model_path: PathBuf,
    /// Optional path to a Silero VAD GGML model for `whisper.cpp` built-in VAD.
    pub vad_model_path: Option<PathBuf>,
    /// ISO language code (e.g. `"es"`, `"en"`, or `"auto"`).
    pub language: String,
    /// CPU threads for VAD / host pre-processing.
    pub threads: Option<u32>,
    /// Extra CLI flags (e.g. verified via smoke test against the local build).
    pub extra_args: Vec<String>,
}

impl TranscribeConfig {
    pub fn new(whisper_bin: PathBuf, model_path: PathBuf) -> Self {
        Self {
            whisper_bin,
            model_path,
            vad_model_path: None,
            language: "es".to_string(),
            threads: None,
            extra_args: Vec::new(),
        }
    }
}

#[derive(Debug, Clone)]
pub struct WhisperProgressEvent {
    pub percent: Option<f32>,
    pub log_line: String,
}

#[derive(Debug, Error)]
pub enum TranscribeError {
    #[error("Failed to spawn `whisper-cli`: {0}")]
    Spawn(#[source] std::io::Error),
    #[error("Transcription cancelled by user")]
    Cancelled,
    #[error("`whisper-cli` exited with status {code:?}: {stderr}")]
    NonZeroExit {
        code: Option<i32>,
        stderr: String,
    },
    #[error("Failed to parse whisper JSON output: {0}")]
    InvalidJson(#[from] serde_json::Error),
    #[error("I/O error: {0}")]
    Io(#[from] std::io::Error),
}

/// Raw JSON schema emitted by `whisper-cli -ojf` (full JSON with token offsets).
#[derive(Debug, Deserialize)]
struct WhisperFullOutput {
    #[serde(default)]
    transcription: Vec<WhisperSegment>,
}

#[derive(Debug, Deserialize)]
struct WhisperSegment {
    offsets: WhisperOffsets,
    #[serde(default)]
    text: String,
    #[serde(default)]
    tokens: Vec<WhisperToken>,
}

#[derive(Debug, Deserialize)]
struct WhisperOffsets {
    from: u64,
    to: u64,
}

#[derive(Debug, Deserialize)]
struct WhisperToken {
    #[serde(default)]
    text: String,
    offsets: Option<WhisperOffsets>,
    /// Acoustic Dynamic Time Warping timestamp in centiseconds (`-1` when DTW is disabled).
    #[serde(default = "default_neg_one")]
    t_dtw: i64,
}

fn default_neg_one() -> i64 {
    -1
}

/// Infers `whisper-cli -dtw <preset>` from the GGML model filename.
pub fn dtw_preset_from_model_path(model_path: &Path) -> Option<&'static str> {
    let name = model_path
        .file_name()
        .and_then(|s| s.to_str())
        .unwrap_or("")
        .to_ascii_lowercase();
    if name.contains("large-v3-turbo") || name.contains("large.v3.turbo") {
        Some("large.v3.turbo")
    } else if name.contains("large-v3") {
        Some("large.v3")
    } else if name.contains("large-v2") {
        Some("large.v2")
    } else if name.contains("large-v1") {
        Some("large.v1")
    } else if name.contains("medium.en") {
        Some("medium.en")
    } else if name.contains("medium") {
        Some("medium")
    } else if name.contains("small.en") {
        Some("small.en")
    } else if name.contains("small") {
        Some("small")
    } else if name.contains("base.en") {
        Some("base.en")
    } else if name.contains("base") {
        Some("base")
    } else if name.contains("tiny.en") {
        Some("tiny.en")
    } else if name.contains("tiny") {
        Some("tiny")
    } else {
        None
    }
}

/// Extracts the exact clip audio cut (`-ss`/`-t` matching `editor.rs`) and runs `whisper-cli`
/// **without VAD** and **with acoustic DTW (`-nfa -dtw`)** so every word's timestamp matches
/// the exact spoken syllable in clip-relative `[0, clip_duration_ms]` coordinates.
pub async fn align_clip_subtitles_dtw(
    ffmpeg_bin: &Path,
    whisper_bin: &Path,
    model_path: &Path,
    vod_path: &Path,
    audio_stream_index: Option<usize>,
    clip_start_ms: u64,
    clip_end_ms: u64,
    language: &str,
    work_dir: &Path,
    clip_id: &str,
) -> Result<Vec<TranscriptSegment>, TranscribeError> {
    if clip_end_ms <= clip_start_ms {
        return Ok(Vec::new());
    }

    tokio::fs::create_dir_all(work_dir).await?;
    let start_sec = clip_start_ms as f64 / 1000.0;
    let duration_sec = (clip_end_ms - clip_start_ms) as f64 / 1000.0;
    let clip_wav = work_dir.join(format!("{clip_id}_{clip_start_ms}_{clip_end_ms}.wav"));
    let out_prefix = work_dir.join(format!("{clip_id}_{clip_start_ms}_{clip_end_ms}_dtw"));
    let out_json = work_dir.join(format!("{clip_id}_{clip_start_ms}_{clip_end_ms}_dtw.json"));

    // 1. Extract the exact clip audio using the same -ss / -t cut as export_clip.
    let mut ff_args = vec![
        "-y".to_string(),
        "-hide_banner".to_string(),
        "-loglevel".to_string(),
        "error".to_string(),
        "-ss".to_string(),
        format!("{start_sec:.3}"),
        "-i".to_string(),
        vod_path.to_string_lossy().into_owned(),
        "-t".to_string(),
        format!("{duration_sec:.3}"),
        "-vn".to_string(),
    ];
    if let Some(a_idx) = audio_stream_index {
        ff_args.push("-map".to_string());
        ff_args.push(format!("0:{a_idx}"));
    } else {
        ff_args.push("-map".to_string());
        ff_args.push("0:a:0?".to_string());
    }
    ff_args.extend([
        "-ac".to_string(),
        "1".to_string(),
        "-ar".to_string(),
        "16000".to_string(),
        "-c:a".to_string(),
        "pcm_s16le".to_string(),
        clip_wav.to_string_lossy().into_owned(),
    ]);

    let mut ff_cmd = TokioCommand::new(ffmpeg_bin);
    configure_tokio_command(&mut ff_cmd);
    let ff_out = ff_cmd
        .args(&ff_args)
        .output()
        .await
        .map_err(TranscribeError::Spawn)?;
    if !ff_out.status.success() {
        return Err(TranscribeError::NonZeroExit {
            code: ff_out.status.code(),
            stderr: String::from_utf8_lossy(&ff_out.stderr).trim().to_string(),
        });
    }

    // 2. Run whisper-cli directly on the short clip WITHOUT VAD and WITH acoustic DTW.
    let mut w_args = vec![
        "-m".to_string(),
        model_path.to_string_lossy().into_owned(),
        "-f".to_string(),
        clip_wav.to_string_lossy().into_owned(),
        "-l".to_string(),
        if language.trim().is_empty() {
            "es".to_string()
        } else {
            language.to_string()
        },
        "-ojf".to_string(),
        "-of".to_string(),
        out_prefix.to_string_lossy().into_owned(),
    ];
    if let Some(preset) = dtw_preset_from_model_path(model_path) {
        w_args.push("-nfa".to_string()); // DTW requires flash attention disabled
        w_args.push("-dtw".to_string());
        w_args.push(preset.to_string());
    }

    let mut w_cmd = TokioCommand::new(whisper_bin);
    configure_tokio_command(&mut w_cmd);
    let w_out = w_cmd
        .args(&w_args)
        .output()
        .await
        .map_err(TranscribeError::Spawn)?;
    if !w_out.status.success() {
        let _ = tokio::fs::remove_file(&clip_wav).await;
        return Err(TranscribeError::NonZeroExit {
            code: w_out.status.code(),
            stderr: String::from_utf8_lossy(&w_out.stderr).trim().to_string(),
        });
    }

    let raw_json = tokio::fs::read_to_string(&out_json).await?;
    let _ = tokio::fs::remove_file(&clip_wav).await;
    let _ = tokio::fs::remove_file(&out_json).await;

    parse_whisper_json(&raw_json)
}

/// Builds `whisper-cli` arguments without invoking a shell.
///
/// Uses `-ojf` for token-level timestamps and `-pp` so real percentage progress
/// can be streamed live to the UI.
pub fn build_whisper_args(
    config: &TranscribeConfig,
    wav_path: &Path,
    output_prefix: &Path,
) -> Vec<String> {
    let mut args = vec![
        "-m".to_string(),
        config.model_path.to_string_lossy().into_owned(),
        "-f".to_string(),
        wav_path.to_string_lossy().into_owned(),
        "-l".to_string(),
        config.language.clone(),
        "-ojf".to_string(),
        "-of".to_string(),
        output_prefix.to_string_lossy().into_owned(),
        "-pp".to_string(), // emit live `progress = XX%` lines
    ];

    if let Some(threads) = config.threads {
        args.push("-t".to_string());
        args.push(threads.to_string());
    }

    if let Some(vad_model) = &config.vad_model_path {
        args.push("--vad".to_string());
        args.push("-vm".to_string());
        args.push(vad_model.to_string_lossy().into_owned());
    }

    args.extend(config.extra_args.iter().cloned());
    args
}

/// Parses `whisper-cli -pp` progress lines such as
/// `whisper_print_progress_callback: progress =  35%`.
pub fn parse_whisper_progress_percent(line: &str) -> Option<f32> {
    let idx = line.find("progress")?;
    let after = &line[idx..];
    let eq_idx = after.find('=')?;
    let num_part = after[eq_idx + 1..].trim();
    let pct_str = num_part.split('%').next()?.trim();
    let val = pct_str.parse::<f32>().ok()?;
    Some(val.clamp(0.0, 100.0))
}

/// Runs `whisper-cli` asynchronously with live stderr progress streaming,
/// `CREATE_NO_WINDOW` on Windows, and immediate cancellation support.
pub async fn transcribe_with_cache_streaming<F>(
    config: &TranscribeConfig,
    wav_path: &Path,
    cache_dir: &Path,
    force_rerun: bool,
    mut cancel_rx: Option<watch::Receiver<bool>>,
    mut on_event: F,
) -> Result<Vec<TranscriptSegment>, TranscribeError>
where
    F: FnMut(WhisperProgressEvent),
{
    let cache_path = cache_dir.join(TRANSCRIPT_CACHE_FILE);
    if !force_rerun && cache_path.exists() {
        on_event(WhisperProgressEvent {
            percent: Some(100.0),
            log_line: "Transcripción cargada desde caché local (transcript.json).".to_string(),
        });
        return load_transcript_cache(&cache_path);
    }

    tokio::fs::create_dir_all(cache_dir).await?;
    let output_prefix = cache_dir.join("whisper_raw");
    let raw_json_path = cache_dir.join("whisper_raw.json");

    let args = build_whisper_args(config, wav_path, &output_prefix);
    let mut cmd = TokioCommand::new(&config.whisper_bin);
    configure_tokio_command(&mut cmd);
    let mut child = cmd
        .args(&args)
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .kill_on_drop(true)
        .spawn()
        .map_err(TranscribeError::Spawn)?;

    // Drain stdout asynchronously so pipe buffers never stall the process.
    let stdout_task = child.stdout.take().map(|out| {
        tokio::spawn(async move {
            let mut reader = BufReader::new(out);
            let mut line = String::new();
            while reader.read_line(&mut line).await.unwrap_or(0) > 0 {
                line.clear();
            }
        })
    });

    let mut stderr_tail: Vec<String> = Vec::new();
    if let Some(err_stream) = child.stderr.take() {
        let mut reader = BufReader::new(err_stream);
        let mut line = String::new();

        loop {
            if let Some(rx) = &cancel_rx {
                if *rx.borrow() {
                    let _ = child.kill().await;
                    let _ = child.wait().await;
                    return Err(TranscribeError::Cancelled);
                }
            }

            let read_res = if let Some(rx) = &mut cancel_rx {
                tokio::select! {
                    res = reader.read_line(&mut line) => Some(res),
                    _ = rx.changed() => {
                        if *rx.borrow() {
                            let _ = child.kill().await;
                            let _ = child.wait().await;
                            return Err(TranscribeError::Cancelled);
                        }
                        None
                    }
                }
            } else {
                Some(reader.read_line(&mut line).await)
            };

            match read_res {
                Some(Ok(0)) => break,
                Some(Ok(_)) => {
                    let trimmed = line.trim().to_string();
                    line.clear();
                    if trimmed.is_empty() {
                        continue;
                    }
                    if stderr_tail.len() >= 40 {
                        stderr_tail.remove(0);
                    }
                    stderr_tail.push(trimmed.clone());

                    let pct = parse_whisper_progress_percent(&trimmed);
                    let interesting = pct.is_some()
                        || trimmed.contains("Vulkan")
                        || trimmed.contains("backend")
                        || trimmed.contains("Final speech segments")
                        || trimmed.contains("total time")
                        || trimmed.contains("error")
                        || trimmed.contains("GPU");
                    if interesting {
                        on_event(WhisperProgressEvent {
                            percent: pct,
                            log_line: trimmed,
                        });
                    }
                }
                Some(Err(e)) => return Err(TranscribeError::Io(e)),
                None => continue,
            }
        }
    }

    if let Some(t) = stdout_task {
        let _ = t.await;
    }

    let status = child.wait().await?;
    if !status.success() {
        return Err(TranscribeError::NonZeroExit {
            code: status.code(),
            stderr: stderr_tail.join("\n"),
        });
    }

    let raw_json = tokio::fs::read_to_string(&raw_json_path).await?;
    let segments = parse_whisper_json(&raw_json)?;
    save_transcript_cache(&cache_path, &segments)?;
    Ok(segments)
}

/// Loads cached numbered segments from disk.
pub fn load_transcript_cache(cache_path: &Path) -> Result<Vec<TranscriptSegment>, TranscribeError> {
    let raw = std::fs::read_to_string(cache_path)?;
    let segments: Vec<TranscriptSegment> = serde_json::from_str(&raw)?;
    Ok(segments)
}

/// Saves numbered segments to `<cache_dir>/transcript.json`.
pub fn save_transcript_cache(
    cache_path: &Path,
    segments: &[TranscriptSegment],
) -> Result<(), TranscribeError> {
    if let Some(parent) = cache_path.parent() {
        if !parent.as_os_str().is_empty() {
            std::fs::create_dir_all(parent)?;
        }
    }
    let json = serde_json::to_string_pretty(segments)?;
    std::fs::write(cache_path, json)?;
    Ok(())
}

/// Parses `whisper-cli -ojf` JSON into numbered `TranscriptSegment` items with merged words.
pub fn parse_whisper_json(json: &str) -> Result<Vec<TranscriptSegment>, TranscribeError> {
    let parsed: WhisperFullOutput = serde_json::from_str(json)?;
    let mut segments = Vec::with_capacity(parsed.transcription.len());

    let mut next_id = 1u32;
    for raw_seg in parsed.transcription {
        let text = raw_seg.text.trim().to_string();
        if text.is_empty() {
            continue;
        }

        let words = merge_tokens_into_words(&raw_seg.tokens, raw_seg.offsets.from, raw_seg.offsets.to);
        segments.push(TranscriptSegment {
            id: next_id,
            start_ms: raw_seg.offsets.from,
            end_ms: raw_seg.offsets.to.max(raw_seg.offsets.from),
            text,
            words,
        });
        next_id += 1;
    }

    Ok(segments)
}

/// Merges Whisper subword tokens into clean word-level timestamps.
///
/// Prefers acoustic `t_dtw` timestamps (centiseconds -> ms) when DTW is enabled,
/// yielding ~20-50 ms voice-to-word synchronization instead of coarse segment offsets.
fn merge_tokens_into_words(
    tokens: &[WhisperToken],
    seg_start_ms: u64,
    seg_end_ms: u64,
) -> Vec<WordTimestamp> {
    let has_dtw = tokens
        .iter()
        .any(|t| !is_special_token(&t.text) && t.t_dtw >= 0);

    if has_dtw {
        let mut raw_words: Vec<(String, u64, u64)> = Vec::new();
        for token in tokens {
            let raw = token.text.as_str();
            if is_special_token(raw) {
                continue;
            }
            let starts_new_word = raw.starts_with(' ') || raw_words.is_empty();
            let trimmed = raw.trim();
            if trimmed.is_empty() {
                continue;
            }
            let center_ms = if token.t_dtw >= 0 {
                (token.t_dtw as u64).saturating_mul(10)
            } else if let Some(off) = &token.offsets {
                off.from
            } else {
                seg_start_ms
            };

            if starts_new_word {
                raw_words.push((trimmed.to_string(), center_ms, center_ms));
            } else if let Some(last) = raw_words.last_mut() {
                last.0.push_str(trimmed);
                last.2 = last.2.max(center_ms);
            }
        }

        // Convert acoustic DTW centers into clean monotonic [start_ms, end_ms] word spans.
        let lead_in_ms = 60u64;
        let tail_hold_ms = 260u64;
        let mut words: Vec<WordTimestamp> = Vec::with_capacity(raw_words.len());

        for i in 0..raw_words.len() {
            let (ref text, first_c, last_c) = raw_words[i];
            let mut start_ms = first_c.saturating_sub(lead_in_ms);
            if let Some(prev) = words.last() {
                if start_ms < prev.end_ms {
                    start_ms = prev.end_ms;
                }
            }

            let mut end_ms = if i + 1 < raw_words.len() {
                let next_start = raw_words[i + 1].1.saturating_sub(lead_in_ms);
                // Bridge short natural speech pauses cleanly, but cap long pauses at tail_hold_ms.
                if next_start > start_ms && next_start.saturating_sub(last_c) <= 450 {
                    next_start
                } else {
                    last_c.saturating_add(tail_hold_ms).min(next_start.max(start_ms + 80))
                }
            } else {
                last_c.saturating_add(tail_hold_ms).max(seg_end_ms.min(last_c.saturating_add(400)))
            };

            if end_ms <= start_ms {
                end_ms = start_ms.saturating_add(80);
            }

            words.push(WordTimestamp {
                word: text.clone(),
                start_ms,
                end_ms,
            });
        }

        return words;
    }

    let mut words: Vec<WordTimestamp> = Vec::new();

    for token in tokens {
        let raw = token.text.as_str();
        if is_special_token(raw) {
            continue;
        }

        let starts_new_word = raw.starts_with(' ') || words.is_empty();
        let trimmed = raw.trim();
        if trimmed.is_empty() {
            continue;
        }

        let (t_start, t_end) = match &token.offsets {
            Some(off) => (off.from, off.to.max(off.from)),
            None => (seg_start_ms, seg_end_ms.max(seg_start_ms)),
        };

        if starts_new_word {
            words.push(WordTimestamp {
                word: trimmed.to_string(),
                start_ms: t_start,
                end_ms: t_end,
            });
        } else if let Some(last) = words.last_mut() {
            last.word.push_str(trimmed);
            last.end_ms = last.end_ms.max(t_end);
        }
    }

    normalize_word_timestamps_to_segment(words, seg_start_ms, seg_end_ms)
}

/// Remaps word timestamps into `[seg_start_ms, seg_end_ms]` when `whisper.cpp --vad`
/// emits token offsets in VAD-compressed time while segment offsets are in real VOD time.
pub fn normalize_word_timestamps_to_segment(
    mut words: Vec<WordTimestamp>,
    seg_start_ms: u64,
    seg_end_ms: u64,
) -> Vec<WordTimestamp> {
    if words.is_empty() || seg_end_ms <= seg_start_ms {
        return words;
    }

    let w_min = words.iter().map(|w| w.start_ms).min().unwrap_or(0);
    let w_max = words.iter().map(|w| w.end_ms).max().unwrap_or(0);

    // Already aligned with segment timeline (within a small tolerance).
    let tolerance_ms = 750u64;
    if w_min >= seg_start_ms.saturating_sub(tolerance_ms)
        && w_max <= seg_end_ms.saturating_add(tolerance_ms)
    {
        return words;
    }

    let seg_span = seg_end_ms.saturating_sub(seg_start_ms);
    let word_span = w_max.saturating_sub(w_min);
    let count = words.len() as u64;

    if word_span == 0 {
        for (idx, w) in words.iter_mut().enumerate() {
            w.start_ms = seg_start_ms + (seg_span * idx as u64) / count;
            w.end_ms = seg_start_ms + (seg_span * (idx as u64 + 1)) / count;
        }
    } else {
        for w in &mut words {
            let rel_s = w.start_ms.saturating_sub(w_min);
            let rel_e = w.end_ms.saturating_sub(w_min).max(rel_s);
            let mapped_s = seg_start_ms + (rel_s.saturating_mul(seg_span)) / word_span;
            let mapped_e = seg_start_ms + (rel_e.saturating_mul(seg_span)) / word_span;
            w.start_ms = mapped_s.min(seg_end_ms);
            w.end_ms = mapped_e.max(w.start_ms).min(seg_end_ms);
        }
    }

    words
}

fn is_special_token(token: &str) -> bool {
    let t = token.trim();
    t.starts_with("[_") && t.ends_with(']')
}

/// Formats segments as `#ID [MM:SS] [RMS:NIVEL] texto` for the viral selector LLM.
pub fn format_segments_for_llm(segments: &[TranscriptSegment], peaks: &[AudioPeak]) -> String {
    let mut out = String::new();
    for seg in segments {
        let level = peak_level_for_range(peaks, seg.start_ms, seg.end_ms);
        let level_tag = match level {
            EnergyLevel::High => "ALTO",
            EnergyLevel::Medium => "MEDIO",
            EnergyLevel::Low => "BAJO",
        };
        let ts = format_mm_ss(seg.start_ms);
        out.push_str(&format!("#{} [{}] [RMS:{}] {}\n", seg.id, ts, level_tag, seg.text));
    }
    out
}

fn peak_level_for_range(peaks: &[AudioPeak], start_ms: u64, end_ms: u64) -> EnergyLevel {
    let mut best = EnergyLevel::Low;
    for peak in peaks {
        if peak.end_ms < start_ms {
            continue;
        }
        if peak.start_ms > end_ms {
            break;
        }
        match peak.level {
            EnergyLevel::High => return EnergyLevel::High,
            EnergyLevel::Medium => best = EnergyLevel::Medium,
            EnergyLevel::Low => {}
        }
    }
    best
}

pub fn format_mm_ss(ms: u64) -> String {
    let total_sec = ms / 1000;
    let mins = total_sec / 60;
    let secs = total_sec % 60;
    format!("{mins:02}:{secs:02}")
}

#[cfg(test)]
mod tests {
    use super::*;
    use tempfile::tempdir;

    #[test]
    fn builds_whisper_args_with_vad_threads_and_progress() {
        let mut cfg = TranscribeConfig::new(
            PathBuf::from("C:/bin/whisper-cli.exe"),
            PathBuf::from("C:/models/ggml-large-v3-turbo-q5_0.bin"),
        );
        cfg.vad_model_path = Some(PathBuf::from("C:/models/ggml-silero-v5.1.2.bin"));
        cfg.threads = Some(8);
        cfg.language = "es".to_string();

        let args = build_whisper_args(
            &cfg,
            Path::new("C:/data/abc/mic.wav"),
            Path::new("C:/data/abc/whisper_raw"),
        );

        assert!(args.contains(&"-ojf".to_string()));
        assert!(args.contains(&"-pp".to_string()));
        assert!(args.contains(&"--vad".to_string()));
        assert!(args.contains(&"-vm".to_string()));
        assert!(args.contains(&"C:/models/ggml-silero-v5.1.2.bin".to_string()));
        assert!(args.contains(&"-t".to_string()));
        assert!(args.contains(&"8".to_string()));
    }

    #[test]
    fn parses_whisper_progress_lines() {
        assert_eq!(
            parse_whisper_progress_percent("whisper_print_progress_callback: progress =  35%"),
            Some(35.0)
        );
        assert_eq!(
            parse_whisper_progress_percent("whisper_print_progress_callback: progress = 100%"),
            Some(100.0)
        );
        assert_eq!(parse_whisper_progress_percent("random log line"), None);
    }

    #[test]
    fn parses_whisper_ojf_and_merges_subword_tokens() {
        let raw = r#"{
            "transcription": [
                {
                    "offsets": { "from": 1245000, "to": 1247500 },
                    "text": " No puede ser",
                    "tokens": [
                        { "text": "[_BEG_]", "offsets": { "from": 1245000, "to": 1245000 } },
                        { "text": " No", "offsets": { "from": 1245000, "to": 1245400 } },
                        { "text": " pue", "offsets": { "from": 1245400, "to": 1245800 } },
                        { "text": "de", "offsets": { "from": 1245800, "to": 1246200 } },
                        { "text": " ser", "offsets": { "from": 1246200, "to": 1247000 } },
                        { "text": "[_TT_100]", "offsets": { "from": 1247000, "to": 1247500 } }
                    ]
                },
                {
                    "offsets": { "from": 1248000, "to": 1249000 },
                    "text": "   ",
                    "tokens": []
                }
            ]
        }"#;

        let segments = parse_whisper_json(raw).unwrap();
        assert_eq!(segments.len(), 1);
        assert_eq!(segments[0].id, 1);
        assert_eq!(segments[0].text, "No puede ser");
        assert_eq!(segments[0].words.len(), 3);
        assert_eq!(segments[0].words[0].word, "No");
        assert_eq!(segments[0].words[1].word, "puede");
        assert_eq!(segments[0].words[2].word, "ser");
    }

    #[test]
    fn parses_acoustic_dtw_token_timestamps_and_detects_model_preset() {
        assert_eq!(
            dtw_preset_from_model_path(Path::new("models/ggml-large-v3-turbo-q5_0.bin")),
            Some("large.v3.turbo")
        );
        assert_eq!(
            dtw_preset_from_model_path(Path::new("models/ggml-medium.bin")),
            Some("medium")
        );

        let raw = r#"{
            "transcription": [
                {
                    "offsets": { "from": 6000, "to": 8000 },
                    "text": " te veo",
                    "tokens": [
                        { "text": " te", "offsets": { "from": 6000, "to": 7000 }, "t_dtw": 454 },
                        { "text": " veo", "offsets": { "from": 7000, "to": 8000 }, "t_dtw": 482 }
                    ]
                }
            ]
        }"#;

        let segs = parse_whisper_json(raw).unwrap();
        assert_eq!(segs.len(), 1);
        assert_eq!(segs[0].words.len(), 2);
        assert_eq!(segs[0].words[0].word, "te");
        assert_eq!(segs[0].words[0].start_ms, 4480); // 4540 - 60ms lead-in
        assert_eq!(segs[0].words[1].word, "veo");
        assert_eq!(segs[0].words[1].start_ms, 4760); // 4820 - 60ms lead-in
        assert!(segs[0].words[1].end_ms > segs[0].words[1].start_ms);
    }

    #[test]
    fn formats_segments_with_rms_tags_and_roundtrips_cache() {
        let segments = vec![TranscriptSegment {
            id: 142,
            start_ms: 1_245_000,
            end_ms: 1_247_500,
            text: "¡Cuidado detrás!".to_string(),
            words: Vec::new(),
        }];
        let peaks = vec![AudioPeak {
            start_ms: 1_245_000,
            end_ms: 1_246_000,
            rms_db: -9.5,
            peak_db: -2.0,
            level: EnergyLevel::High,
        }];

        let formatted = format_segments_for_llm(&segments, &peaks);
        assert_eq!(formatted, "#142 [20:45] [RMS:ALTO] ¡Cuidado detrás!\n");

        let dir = tempdir().unwrap();
        let cache_path = dir.path().join(TRANSCRIPT_CACHE_FILE);
        save_transcript_cache(&cache_path, &segments).unwrap();
        let loaded = load_transcript_cache(&cache_path).unwrap();
        assert_eq!(loaded, segments);
    }
}
