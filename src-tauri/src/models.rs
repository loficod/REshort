use serde::{Deserialize, Serialize};
use std::path::PathBuf;

/// Metadata extracted from a VOD file via `ffprobe` plus its fast BLAKE3 fingerprint.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct VodMetadata {
    pub hash: String,
    pub source_path: PathBuf,
    pub file_size_bytes: u64,
    pub duration_sec: f64,
    pub width: u32,
    pub height: u32,
    pub fps: f64,
    pub video_codec: String,
    pub audio_tracks: Vec<AudioTrackInfo>,
    /// Stream index (`0:<idx>`) detected as clean microphone track, if available.
    pub mic_stream_index: Option<usize>,
    /// Stream index (`0:<idx>`) detected as game/desktop/mix track, if available.
    pub game_stream_index: Option<usize>,
}

/// Information about a single audio track inside the VOD container (e.g. OBS multitrack MKV).
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct AudioTrackInfo {
    /// Global container stream index used in FFmpeg `-map 0:<stream_index>`.
    pub stream_index: usize,
    /// Zero-based index among audio streams only.
    pub audio_index: usize,
    pub codec: String,
    pub channels: u32,
    pub sample_rate: u32,
    pub title: Option<String>,
    pub language: Option<String>,
}

/// Word-level timing emitted by `whisper.cpp` (Vulkan).
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct WordTimestamp {
    pub word: String,
    pub start_ms: u64,
    pub end_ms: u64,
}

/// Numbered transcript segment anchored by `id` so the LLM never invents raw timestamps.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct TranscriptSegment {
    pub id: u32,
    pub start_ms: u64,
    pub end_ms: u64,
    pub text: String,
    #[serde(default)]
    pub words: Vec<WordTimestamp>,
}

#[derive(Debug, Clone, Copy, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "SCREAMING_SNAKE_CASE")]
pub enum EnergyLevel {
    Low,
    Medium,
    High,
}

/// Audio energy peak computed in pure Rust from PCM RMS.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct AudioPeak {
    pub start_ms: u64,
    pub end_ms: u64,
    pub rms_db: f32,
    pub peak_db: f32,
    pub level: EnergyLevel,
}

/// Contiguous dead-air / silence interval detected from RMS energy.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct SilenceRange {
    pub start_ms: u64,
    pub end_ms: u64,
    pub duration_ms: u64,
}

/// Optional external signal from chat JSON or creator stream markers.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct ChatMarker {
    pub timestamp_ms: u64,
    pub source: String,
    pub label: String,
    #[serde(default = "default_intensity")]
    pub intensity: f32,
}

fn default_intensity() -> f32 {
    1.0
}

/// Aggregated Phase 1 signals saved in `./data/<hash>/signals.json`.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct SignalsReport {
    pub rms_window_ms: u64,
    pub silence_threshold_db: f32,
    pub min_silence_ms: u64,
    pub peaks: Vec<AudioPeak>,
    pub silences: Vec<SilenceRange>,
    #[serde(default)]
    pub markers: Vec<ChatMarker>,
}

#[derive(Debug, Clone, Copy, Serialize, Deserialize, PartialEq, Eq)]
pub enum AspectRatio {
    #[serde(rename = "9:16")]
    Vertical9x16,
    #[serde(rename = "16:9")]
    Horizontal16x9,
}

/// Exact contract returned by the local LLM viral selector (`llama-server` structured output).
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct ClipCandidate {
    pub id: String,
    pub title: String,
    pub hook: String,
    pub reason: String,
    pub viral_score: u8,
    pub start_seg_id: u32,
    pub end_seg_id: u32,
    pub aspect_ratio: AspectRatio,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct ClipSelectionResponse {
    pub clips: Vec<ClipCandidate>,
}

/// A `ClipCandidate` whose `start_seg_id` / `end_seg_id` have been deterministically
/// resolved by Rust into exact clamped millisecond boundaries.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct ResolvedClip {
    pub candidate: ClipCandidate,
    pub start_ms: u64,
    pub end_ms: u64,
}

/// Normalized rectangle (0.0..=1.0) or pixel coordinates for OBS facecam crop.
#[derive(Debug, Clone, Copy, Serialize, Deserialize, PartialEq)]
pub struct FacecamRegion {
    pub x: f32,
    pub y: f32,
    pub width: f32,
    pub height: f32,
}

#[derive(Debug, Clone, Copy, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum VideoEncoder {
    H264Amf,
    HevcAmf,
    Av1Amf,
}

impl VideoEncoder {
    pub fn ffmpeg_name(self) -> &'static str {
        match self {
            Self::H264Amf => "h264_amf",
            Self::HevcAmf => "hevc_amf",
            Self::Av1Amf => "av1_amf",
        }
    }
}

#[derive(Debug, Clone, Copy, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum ExportTemplate {
    /// 9:16 CapCut signature style: blurred gameplay background on top, wider gameplay
    /// anchored at bottom (~65% height), and floating centered facecam with drop shadow straddling the seam.
    CapcutFloatingCam,
    /// 9:16: Facecam top + gameplay zoomed/cropped to fill bottom.
    SplitFacecam,
    /// 9:16: Facecam top + full 16:9 gameplay centered in bottom with blurred top/bottom fill.
    SplitFacecamBlurred,
    /// 9:16: Full 16:9 clip centered vertically with blurred top/bottom fill.
    BlurredBackground,
    /// Standard 16:9 landscape export.
    Full16x9,
}

#[derive(Debug, Clone, Copy, Serialize, Deserialize, PartialEq, Eq, Default)]
#[serde(rename_all = "snake_case")]
pub enum SubtitleStylePreset {
    #[default]
    HormoziPop,
    AppleGlass,
    NeonGamer,
    FireHype,
    MinimalPro,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct ExportConfig {
    pub encoder: VideoEncoder,
    pub template: ExportTemplate,
    pub aspect_ratio: AspectRatio,
    pub burn_subtitles: bool,
    #[serde(default)]
    pub subtitle_preset: SubtitleStylePreset,
    /// Optional AI-selected emphasis words to highlight with extra pop color/scale.
    #[serde(default)]
    pub emphasis_words: Vec<String>,
    pub facecam_region: Option<FacecamRegion>,
    /// Optional floating-cam layout proportions (defaults match the CapCut signature style).
    #[serde(default)]
    pub floating_cam_layout: Option<FloatingCamLayout>,
    pub output_dir: PathBuf,
    pub padding_start_ms: u64,
    pub padding_end_ms: u64,
}

/// Customizable proportions for `ExportTemplate::CapcutFloatingCam`.
#[derive(Debug, Clone, Copy, Serialize, Deserialize, PartialEq)]
pub struct FloatingCamLayout {
    /// Fraction of 1920px height occupied by the crisp bottom gameplay (`0.45..=0.78`, default `0.65`).
    pub gameplay_height_ratio: f32,
    /// Fraction of 1080px width occupied by the centered floating facecam (`0.40..=0.80`, default `0.58`).
    pub cam_width_ratio: f32,
    /// Top Y offset of the floating facecam as fraction of 1920px height (`0.08..=0.40`, default `0.195`).
    pub cam_y_ratio: f32,
}

impl Default for FloatingCamLayout {
    fn default() -> Self {
        Self {
            gameplay_height_ratio: 0.65,
            cam_width_ratio: 0.58,
            cam_y_ratio: 0.195,
        }
    }
}
