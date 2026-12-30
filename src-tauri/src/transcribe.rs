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
fn merge_tokens_into_words(
    tokens: &[WhisperToken],
    seg_start_ms: u64,
    seg_end_ms: u64,
) -> Vec<WordTimestamp> {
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

    let words = normalize_word_timestamps_to_segment(words, seg_start_ms, seg_end_ms);
    words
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
