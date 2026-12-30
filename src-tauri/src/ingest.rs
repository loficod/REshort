use crate::hash::{compute_vod_hash, HashError};
use crate::models::{AudioTrackInfo, VodMetadata};
use crate::proc_util::configure_std_command;
use serde::Deserialize;
use std::collections::HashMap;
use std::path::Path;
use std::process::Command;
use thiserror::Error;

#[derive(Debug, Error)]
pub enum IngestError {
    #[error("Failed to run `{tool}`: {source}")]
    Spawn {
        tool: &'static str,
        #[source]
        source: std::io::Error,
    },
    #[error("`{tool}` exited with status {code:?}: {stderr}")]
    NonZeroExit {
        tool: &'static str,
        code: Option<i32>,
        stderr: String,
    },
    #[error("Failed to parse ffprobe JSON output: {0}")]
    InvalidProbeJson(#[from] serde_json::Error),
    #[error("No video stream found in input file")]
    NoVideoStream,
    #[error("Failed to hash VOD file: {0}")]
    Hash(#[from] HashError),
    #[error("I/O error: {0}")]
    Io(#[from] std::io::Error),
}

#[derive(Debug, Deserialize)]
struct FfprobeOutput {
    #[serde(default)]
    streams: Vec<FfprobeStream>,
    format: FfprobeFormat,
}

#[derive(Debug, Deserialize)]
struct FfprobeStream {
    index: usize,
    codec_type: Option<String>,
    codec_name: Option<String>,
    width: Option<u32>,
    height: Option<u32>,
    r_frame_rate: Option<String>,
    avg_frame_rate: Option<String>,
    channels: Option<u32>,
    sample_rate: Option<String>,
    #[serde(default)]
    tags: HashMap<String, String>,
}

#[derive(Debug, Deserialize)]
struct FfprobeFormat {
    duration: Option<String>,
    size: Option<String>,
}

/// Builds `ffprobe` arguments without using a shell.
pub fn build_ffprobe_args(vod_path: &Path) -> Vec<String> {
    vec![
        "-v".to_string(),
        "quiet".to_string(),
        "-print_format".to_string(),
        "json".to_string(),
        "-show_format".to_string(),
        "-show_streams".to_string(),
        vod_path.to_string_lossy().into_owned(),
    ]
}

/// Builds `ffmpeg` arguments to extract a single audio stream as 16 kHz mono PCM WAV.
pub fn build_extract_wav_args(
    vod_path: &Path,
    audio_stream_index: usize,
    output_wav: &Path,
) -> Vec<String> {
    vec![
        "-y".to_string(),
        "-i".to_string(),
        vod_path.to_string_lossy().into_owned(),
        "-map".to_string(),
        format!("0:{audio_stream_index}"),
        "-vn".to_string(),
        "-ac".to_string(),
        "1".to_string(),
        "-ar".to_string(),
        "16000".to_string(),
        "-c:a".to_string(),
        "pcm_s16le".to_string(),
        output_wav.to_string_lossy().into_owned(),
    ]
}

/// Runs `ffprobe`, detects OBS multitrack audio streams, and computes the fast BLAKE3 hash.
pub fn probe_vod(ffprobe_bin: &Path, vod_path: &Path) -> Result<VodMetadata, IngestError> {
    let args = build_ffprobe_args(vod_path);
    let mut cmd = Command::new(ffprobe_bin);
    configure_std_command(&mut cmd);
    let output = cmd
        .args(&args)
        .output()
        .map_err(|source| IngestError::Spawn {
            tool: "ffprobe",
            source,
        })?;

    if !output.status.success() {
        return Err(IngestError::NonZeroExit {
            tool: "ffprobe",
            code: output.status.code(),
            stderr: String::from_utf8_lossy(&output.stderr).trim().to_string(),
        });
    }

    let json = String::from_utf8_lossy(&output.stdout);
    let mut metadata = parse_ffprobe_json(&json, vod_path)?;

    if metadata.file_size_bytes == 0 {
        metadata.file_size_bytes = std::fs::metadata(vod_path)?.len();
    }
    metadata.hash = compute_vod_hash(vod_path, metadata.duration_sec)?;

    Ok(metadata)
}

/// Parses `ffprobe` JSON output into `VodMetadata` (hash left empty until computed from disk).
pub fn parse_ffprobe_json(json: &str, vod_path: &Path) -> Result<VodMetadata, IngestError> {
    let parsed: FfprobeOutput = serde_json::from_str(json)?;

    let video = parsed
        .streams
        .iter()
        .find(|s| s.codec_type.as_deref() == Some("video"))
        .ok_or(IngestError::NoVideoStream)?;

    let duration_sec = parsed
        .format
        .duration
        .as_deref()
        .and_then(|s| s.parse::<f64>().ok())
        .unwrap_or(0.0);

    let file_size_bytes = parsed
        .format
        .size
        .as_deref()
        .and_then(|s| s.parse::<u64>().ok())
        .unwrap_or(0);

    let fps = video
        .avg_frame_rate
        .as_deref()
        .and_then(parse_fraction)
        .or_else(|| video.r_frame_rate.as_deref().and_then(parse_fraction))
        .unwrap_or(0.0);

    let mut audio_tracks = Vec::new();
    let mut audio_index = 0usize;
    for stream in &parsed.streams {
        if stream.codec_type.as_deref() == Some("audio") {
            let title = stream
                .tags
                .get("title")
                .or_else(|| stream.tags.get("TITLE"))
                .cloned();
            let language = stream
                .tags
                .get("language")
                .or_else(|| stream.tags.get("LANGUAGE"))
                .cloned();
            audio_tracks.push(AudioTrackInfo {
                stream_index: stream.index,
                audio_index,
                codec: stream.codec_name.clone().unwrap_or_default(),
                channels: stream.channels.unwrap_or(0),
                sample_rate: stream
                    .sample_rate
                    .as_deref()
                    .and_then(|s| s.parse::<u32>().ok())
                    .unwrap_or(0),
                title,
                language,
            });
            audio_index += 1;
        }
    }

    let (mic_stream_index, game_stream_index) = detect_obs_tracks(&audio_tracks);

    Ok(VodMetadata {
        hash: String::new(),
        source_path: vod_path.to_path_buf(),
        file_size_bytes,
        duration_sec,
        width: video.width.unwrap_or(0),
        height: video.height.unwrap_or(0),
        fps,
        video_codec: video.codec_name.clone().unwrap_or_default(),
        audio_tracks,
        mic_stream_index,
        game_stream_index,
    })
}

/// Detects likely microphone and game/mix stream indices from OBS track metadata.
///
/// Returns `(mic_stream_index, game_stream_index)`.
pub fn detect_obs_tracks(tracks: &[AudioTrackInfo]) -> (Option<usize>, Option<usize>) {
    if tracks.is_empty() {
        return (None, None);
    }

    let mic_keywords = ["mic", "micro", "micrófono", "microfono", "voz", "voice"];
    let game_keywords = [
        "game",
        "juego",
        "desktop",
        "escritorio",
        "mix",
        "mezcla",
        "system",
        "sistema",
    ];

    let mut mic = tracks
        .iter()
        .find(|t| title_matches(t.title.as_deref(), &mic_keywords))
        .map(|t| t.stream_index);

    let mut game = tracks
        .iter()
        .find(|t| title_matches(t.title.as_deref(), &game_keywords))
        .map(|t| t.stream_index);

    // Reasonable fallbacks when OBS track titles were not customized.
    if tracks.len() == 1 {
        if mic.is_none() {
            mic = Some(tracks[0].stream_index);
        }
        if game.is_none() {
            game = Some(tracks[0].stream_index);
        }
    } else if mic.is_none() && game.is_none() {
        // Common OBS convention: Track 1 is mix/game, Track 2 is mic (or vice versa).
        game = Some(tracks[0].stream_index);
        mic = Some(tracks[1].stream_index);
    } else if mic.is_none() {
        mic = tracks
            .iter()
            .find(|t| Some(t.stream_index) != game)
            .map(|t| t.stream_index);
    } else if game.is_none() {
        game = tracks
            .iter()
            .find(|t| Some(t.stream_index) != mic)
            .map(|t| t.stream_index);
    }

    (mic, game)
}

fn title_matches(title: Option<&str>, keywords: &[&str]) -> bool {
    let Some(t) = title else {
        return false;
    };
    let lower = t.to_lowercase();
    keywords.iter().any(|kw| lower.contains(kw))
}

fn parse_fraction(value: &str) -> Option<f64> {
    let (num, den) = value.split_once('/')?;
    let n = num.parse::<f64>().ok()?;
    let d = den.parse::<f64>().ok()?;
    if d == 0.0 {
        None
    } else {
        Some(n / d)
    }
}

/// Extracts the requested audio stream to a 16 kHz mono 16-bit PCM WAV file for VAD/Whisper/RMS.
pub fn extract_wav_16k_mono(
    ffmpeg_bin: &Path,
    vod_path: &Path,
    audio_stream_index: usize,
    output_wav: &Path,
) -> Result<(), IngestError> {
    if let Some(parent) = output_wav.parent() {
        if !parent.as_os_str().is_empty() {
            std::fs::create_dir_all(parent)?;
        }
    }

    let args = build_extract_wav_args(vod_path, audio_stream_index, output_wav);
    let mut cmd = Command::new(ffmpeg_bin);
    configure_std_command(&mut cmd);
    let output = cmd
        .args(&args)
        .output()
        .map_err(|source| IngestError::Spawn {
            tool: "ffmpeg",
            source,
        })?;

    if !output.status.success() {
        return Err(IngestError::NonZeroExit {
            tool: "ffmpeg",
            code: output.status.code(),
            stderr: String::from_utf8_lossy(&output.stderr).trim().to_string(),
        });
    }

    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_obs_multitrack_ffprobe_json() {
        let sample = r#"{
            "streams": [
                {
                    "index": 0,
                    "codec_type": "video",
                    "codec_name": "hevc",
                    "width": 1920,
                    "height": 1080,
                    "avg_frame_rate": "60/1",
                    "r_frame_rate": "60/1"
                },
                {
                    "index": 1,
                    "codec_type": "audio",
                    "codec_name": "aac",
                    "channels": 2,
                    "sample_rate": "48000",
                    "tags": { "title": "Game Desktop" }
                },
                {
                    "index": 2,
                    "codec_type": "audio",
                    "codec_name": "aac",
                    "channels": 1,
                    "sample_rate": "48000",
                    "tags": { "title": "Micrófono Principal", "language": "spa" }
                }
            ],
            "format": {
                "duration": "7200.50",
                "size": "15482000000"
            }
        }"#;

        let meta = parse_ffprobe_json(sample, Path::new("C:/VODs/stream.mkv")).unwrap();
        assert_eq!(meta.width, 1920);
        assert_eq!(meta.height, 1080);
        assert_eq!(meta.fps, 60.0);
        assert_eq!(meta.duration_sec, 7200.5);
        assert_eq!(meta.audio_tracks.len(), 2);
        assert_eq!(meta.game_stream_index, Some(1));
        assert_eq!(meta.mic_stream_index, Some(2));
        assert_eq!(meta.audio_tracks[1].language.as_deref(), Some("spa"));
    }

    #[test]
    fn builds_safe_extract_wav_args() {
        let args = build_extract_wav_args(
            Path::new("C:/My Videos/zombies stream.mkv"),
            2,
            Path::new("C:/data/abc/mic.wav"),
        );
        assert!(args.contains(&"0:2".to_string()));
        assert!(args.contains(&"16000".to_string()));
        assert!(args.contains(&"pcm_s16le".to_string()));
        assert_eq!(args.last().map(String::as_str), Some("C:/data/abc/mic.wav"));
    }
}
