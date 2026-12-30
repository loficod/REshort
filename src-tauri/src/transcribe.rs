use crate::models::{AudioPeak, EnergyLevel, TranscriptSegment, WordTimestamp};
use serde::Deserialize;
use std::path::{Path, PathBuf};
use std::process::Command;
use thiserror::Error;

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
    /// CPU threads for pre/post-processing.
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

#[derive(Debug, Error)]
pub enum TranscribeError {
    #[error("Failed to spawn `whisper-cli`: {0}")]
    Spawn(#[source] std::io::Error),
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
/// Uses `-ojf` to get token-level offsets for word-level `.ass` captions.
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
        "-np".to_string(), // reduce noisy stderr progress spam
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

/// Runs `whisper-cli` (Vulkan) sequentially, parses numbered `#ID` segments with word
/// timestamps, and persists them to `<cache_dir>/transcript.json`.
pub fn transcribe_with_cache(
    config: &TranscribeConfig,
    wav_path: &Path,
    cache_dir: &Path,
    force_rerun: bool,
) -> Result<Vec<TranscriptSegment>, TranscribeError> {
    let cache_path = cache_dir.join(TRANSCRIPT_CACHE_FILE);
    if !force_rerun && cache_path.exists() {
        return load_transcript_cache(&cache_path);
    }

    std::fs::create_dir_all(cache_dir)?;
    let output_prefix = cache_dir.join("whisper_raw");
    let raw_json_path = cache_dir.join("whisper_raw.json");

    let args = build_whisper_args(config, wav_path, &output_prefix);
    let output = Command::new(&config.whisper_bin)
        .args(&args)
        .output()
        .map_err(TranscribeError::Spawn)?;

    if !output.status.success() {
        return Err(TranscribeError::NonZeroExit {
            code: output.status.code(),
            stderr: String::from_utf8_lossy(&output.stderr).trim().to_string(),
        });
    }

    let raw_json = std::fs::read_to_string(&raw_json_path)?;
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
/// Special tokens like `[_BEG_]`, `[_EOT_]`, or `[_TT_123]` are skipped.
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
    fn builds_whisper_args_with_vad_and_threads() {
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
        assert!(args.contains(&"--vad".to_string()));
        assert!(args.contains(&"-vm".to_string()));
        assert!(args.contains(&"C:/models/ggml-silero-v5.1.2.bin".to_string()));
        assert!(args.contains(&"-t".to_string()));
        assert!(args.contains(&"8".to_string()));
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
        assert_eq!(segments[0].words[1].start_ms, 1245400);
        assert_eq!(segments[0].words[1].end_ms, 1246200);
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
