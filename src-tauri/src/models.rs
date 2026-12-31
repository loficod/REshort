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

/// Global reel/short duration boundaries enforced across prompts, Rust resolver, and UI.
pub const MIN_REEL_DURATION_MS: u64 = 30_000;
pub const MAX_REEL_DURATION_MS: u64 = 90_000;

#[derive(Debug, Clone, Copy, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum AiProviderKind {
    LocalVulkan,
    Gemini,
    OpenAiCompatible,
}

/// Persisted AI provider configuration (stored outside git under `%APPDATA%\REshort\providers.json`).
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct AiProviderConfig {
    pub id: String,
    pub name: String,
    pub kind: AiProviderKind,
    /// Endpoint base URL (unused for `LocalVulkan`; defaults to Gemini / OpenAI URLs).
    pub base_url: String,
    /// Model identifier (e.g. `gemini-3.8-flash`, `openai/gpt-4.1-mini`, `llama-3.3-70b-versatile`).
    pub model: String,
    /// API key kept only in local AppData config; never logged or returned raw to the frontend.
    #[serde(default)]
    pub api_key: Option<String>,
    /// Optional cost per 1M input tokens (USD) for spend estimation.
    #[serde(default)]
    pub input_cost_per_million: Option<f64>,
    /// Optional cost per 1M output tokens (USD) for spend estimation.
    #[serde(default)]
    pub output_cost_per_million: Option<f64>,
}

/// Sanitized provider view sent over Tauri IPC without exposing raw API keys.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct AiProviderPublic {
    pub id: String,
    pub name: String,
    pub kind: AiProviderKind,
    pub base_url: String,
    pub model: String,
    pub has_api_key: bool,
    pub api_key_preview: Option<String>,
    pub input_cost_per_million: Option<f64>,
    pub output_cost_per_million: Option<f64>,
}

impl From<&AiProviderConfig> for AiProviderPublic {
    fn from(cfg: &AiProviderConfig) -> Self {
        let trimmed_key = cfg
            .api_key
            .as_deref()
            .map(str::trim)
            .filter(|k| !k.is_empty());
        let api_key_preview = trimmed_key.map(mask_api_key);
        Self {
            id: cfg.id.clone(),
            name: cfg.name.clone(),
            kind: cfg.kind,
            base_url: cfg.base_url.clone(),
            model: cfg.model.clone(),
            has_api_key: trimmed_key.is_some(),
            api_key_preview,
            input_cost_per_million: cfg.input_cost_per_million,
            output_cost_per_million: cfg.output_cost_per_million,
        }
    }
}

/// Masks an API key so only the last 4 characters are visible in the UI.
pub fn mask_api_key(key: &str) -> String {
    let chars: Vec<char> = key.chars().collect();
    if chars.len() <= 6 {
        return "••••".to_string();
    }
    let tail: String = chars[chars.len() - 4..].iter().collect();
    format!("••••{tail}")
}

/// Exact token counters for a single LLM request or accumulated across stages.
#[derive(Debug, Clone, Copy, Default, Serialize, Deserialize, PartialEq, Eq)]
pub struct TokenUsage {
    pub input_tokens: u64,
    pub output_tokens: u64,
    #[serde(default)]
    pub thought_tokens: u64,
    #[serde(default)]
    pub cached_tokens: u64,
    pub total_tokens: u64,
}

impl TokenUsage {
    pub fn add(&mut self, other: TokenUsage) {
        self.input_tokens = self.input_tokens.saturating_add(other.input_tokens);
        self.output_tokens = self.output_tokens.saturating_add(other.output_tokens);
        self.thought_tokens = self.thought_tokens.saturating_add(other.thought_tokens);
        self.cached_tokens = self.cached_tokens.saturating_add(other.cached_tokens);
        let computed = other
            .input_tokens
            .saturating_add(other.output_tokens)
            .saturating_add(other.thought_tokens);
        let step_total = if other.total_tokens > 0 {
            other.total_tokens
        } else {
            computed
        };
        self.total_tokens = self.total_tokens.saturating_add(step_total);
    }
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct StageTokenUsage {
    pub stage: String,
    pub calls: u32,
    pub usage: TokenUsage,
}

/// Aggregated token consumption persisted at `./data/<hash>/usage.json`.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct TokenUsageReport {
    pub vod_hash: String,
    pub provider_id: String,
    pub provider_name: String,
    pub provider_kind: AiProviderKind,
    pub model: String,
    pub analyze_calls: u32,
    pub subtitle_ai_calls: u32,
    pub total: TokenUsage,
    pub by_stage: Vec<StageTokenUsage>,
    pub estimated_cost_usd: Option<f64>,
    pub updated_at_epoch_secs: u64,
}

impl TokenUsageReport {
    pub fn new(vod_hash: String, provider: &AiProviderConfig) -> Self {
        let now = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map(|d| d.as_secs())
            .unwrap_or(0);
        Self {
            vod_hash,
            provider_id: provider.id.clone(),
            provider_name: provider.name.clone(),
            provider_kind: provider.kind,
            model: provider.model.clone(),
            analyze_calls: 0,
            subtitle_ai_calls: 0,
            total: TokenUsage::default(),
            by_stage: Vec::new(),
            estimated_cost_usd: None,
            updated_at_epoch_secs: now,
        }
    }

    pub fn record_stage(
        &mut self,
        stage: &str,
        usage: TokenUsage,
        provider: &AiProviderConfig,
        is_subtitle_stage: bool,
    ) {
        self.total.add(usage);
        if is_subtitle_stage {
            self.subtitle_ai_calls = self.subtitle_ai_calls.saturating_add(1);
        } else {
            self.analyze_calls = self.analyze_calls.saturating_add(1);
        }

        if let Some(existing) = self.by_stage.iter_mut().find(|s| s.stage == stage) {
            existing.calls = existing.calls.saturating_add(1);
            existing.usage.add(usage);
        } else {
            self.by_stage.push(StageTokenUsage {
                stage: stage.to_string(),
                calls: 1,
                usage,
            });
        }

        self.estimated_cost_usd = estimate_cost_usd(self.total, provider);
        self.updated_at_epoch_secs = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map(|d| d.as_secs())
            .unwrap_or(0);
    }
}

pub fn estimate_cost_usd(usage: TokenUsage, provider: &AiProviderConfig) -> Option<f64> {
    if provider.kind == AiProviderKind::LocalVulkan {
        return Some(0.0);
    }
    if provider.input_cost_per_million.is_none() && provider.output_cost_per_million.is_none() {
        return None;
    }
    let in_rate = provider.input_cost_per_million.unwrap_or(0.0).max(0.0);
    let out_rate = provider.output_cost_per_million.unwrap_or(0.0).max(0.0);
    let billable_in = usage.input_tokens.saturating_sub(usage.cached_tokens) as f64;
    let billable_out = usage.output_tokens.saturating_add(usage.thought_tokens) as f64;
    let cost = (billable_in / 1_000_000.0) * in_rate + (billable_out / 1_000_000.0) * out_rate;
    Some((cost * 1_000_000.0).round() / 1_000_000.0)
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ProviderTestResult {
    pub ok: bool,
    pub latency_ms: u64,
    pub message: String,
    pub usage: Option<TokenUsage>,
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
