export const MIN_REEL_MS = 30_000;
export const MAX_REEL_MS = 90_000;

export type AiProviderKind = "local_vulkan" | "gemini" | "open_ai_compatible";

export interface AiProviderPublic {
  id: string;
  name: string;
  kind: AiProviderKind;
  base_url: string;
  model: string;
  has_api_key: boolean;
  api_key_preview: string | null;
  input_cost_per_million: number | null;
  output_cost_per_million: number | null;
}

export interface AiProviderSavePayload {
  id: string;
  name: string;
  kind: AiProviderKind;
  base_url: string;
  model: string;
  api_key?: string | null;
  input_cost_per_million?: number | null;
  output_cost_per_million?: number | null;
}

export interface TokenUsage {
  input_tokens: number;
  output_tokens: number;
  thought_tokens: number;
  cached_tokens: number;
  total_tokens: number;
}

export interface StageTokenUsage {
  stage: string;
  calls: number;
  usage: TokenUsage;
}

export interface TokenUsageReport {
  vod_hash: string;
  provider_id: string;
  provider_name: string;
  provider_kind: AiProviderKind;
  model: string;
  analyze_calls: number;
  subtitle_ai_calls: number;
  total: TokenUsage;
  by_stage: StageTokenUsage[];
  estimated_cost_usd: number | null;
  updated_at_epoch_secs: number;
}

export interface ProviderTestResult {
  ok: boolean;
  latency_ms: number;
  message: string;
  usage: TokenUsage | null;
}

export function formatTokenCount(n: number): string {
  return new Intl.NumberFormat("es-ES").format(Math.max(0, Math.round(n)));
}

export type AspectRatio = "9:16" | "16:9";
export type VideoEncoder = "h264_amf" | "hevc_amf" | "av1_amf";
export type ExportTemplate =
  | "capcut_floating_cam"
  | "split_facecam"
  | "split_facecam_blurred"
  | "blurred_background"
  | "full16x9";

export interface FloatingCamLayout {
  gameplay_height_ratio: number;
  cam_width_ratio: number;
  cam_y_ratio: number;
}

export type SubtitleStylePreset =
  | "hormozi_pop"
  | "apple_glass"
  | "neon_gamer"
  | "fire_hype"
  | "minimal_pro";

export interface AudioTrackInfo {
  stream_index: number;
  audio_index: number;
  codec: string;
  channels: number;
  sample_rate: number;
  title: string | null;
  language: string | null;
}

export interface VodMetadata {
  hash: string;
  source_path: string;
  file_size_bytes: number;
  duration_sec: number;
  width: number;
  height: number;
  fps: number;
  video_codec: string;
  audio_tracks: AudioTrackInfo[];
  mic_stream_index: number | null;
  game_stream_index: number | null;
}

export interface InspectVodResult {
  metadata: VodMetadata;
  frame_url: string;
  frame_time_sec: number;
}

export interface WordTimestamp {
  word: string;
  start_ms: number;
  end_ms: number;
}

export interface TranscriptSegment {
  id: number;
  start_ms: number;
  end_ms: number;
  text: string;
  words: WordTimestamp[];
}

export interface ClipCandidate {
  id: string;
  title: string;
  hook: string;
  reason: string;
  viral_score: number;
  start_seg_id: number;
  end_seg_id: number;
  aspect_ratio: AspectRatio;
}

export interface ResolvedClip {
  candidate: ClipCandidate;
  start_ms: number;
  end_ms: number;
}

export interface FacecamRegion {
  x: number;
  y: number;
  width: number;
  height: number;
}

export interface ExportConfig {
  encoder: VideoEncoder;
  template: ExportTemplate;
  aspect_ratio: AspectRatio;
  burn_subtitles: boolean;
  subtitle_preset: SubtitleStylePreset;
  emphasis_words: string[];
  facecam_region: FacecamRegion | null;
  floating_cam_layout?: FloatingCamLayout | null;
  output_dir: string;
  padding_start_ms: number;
  padding_end_ms: number;
}

export interface ToolPaths {
  ffmpeg_bin: string;
  ffprobe_bin: string;
  whisper_bin: string;
  whisper_model: string;
  vad_model: string | null;
  llama_server_bin: string;
  llama_model: string;
}

export interface AnalyzeVodResult {
  job_id: string;
  metadata: VodMetadata;
  segments: TranscriptSegment[];
  clips: ResolvedClip[];
  cache_dir: string;
  usage: TokenUsageReport;
}

export type ChapterRole = "intro_hook" | "main_act" | "highlight" | "outro";

export interface ResolvedLongChapter {
  id: string;
  title: string;
  summary: string;
  role: ChapterRole;
  start_seg_id: number;
  end_seg_id: number;
  start_ms: number;
  end_ms: number;
  enabled: boolean;
}

export interface LongVideoSettings {
  min_duration_ms: number;
  max_duration_ms: number;
  trim_silences: boolean;
  min_silence_ms: number;
  silence_padding_ms: number;
  normalize_lufs: boolean;
  target_lufs: number;
}

export interface TimelineItem {
  id: string;
  source_path: string;
  source_in_ms: number;
  source_out_ms: number;
  timeline_start_ms: number;
  fade_in_ms: number;
  fade_out_ms: number;
}

export interface TimelineTrack {
  id: string;
  kind: string;
  gain_db: number;
  muted: boolean;
  items: TimelineItem[];
}

export interface TimelineProject {
  id: string;
  name: string;
  target_fps: number;
  width: number;
  height: number;
  target_lufs: number;
  tracks: TimelineTrack[];
}

export interface LongVideoPlan {
  video_title: string;
  video_description: string;
  chapters: ResolvedLongChapter[];
  raw_duration_ms: number;
  edited_duration_ms: number;
  silences_removed_ms: number;
  cuts_count: number;
  timeline: TimelineProject;
}

export interface CachedVodSummary {
  hash: string;
  metadata: VodMetadata;
  clip_count: number;
  clips: ResolvedClip[];
  segments: TranscriptSegment[];
  usage: TokenUsageReport | null;
  long_video_plan: LongVideoPlan | null;
}

export interface ChannelProfile {
  name: string;
  template: ExportTemplate;
  facecam_region: FacecamRegion;
  burn_subtitles: boolean;
  padding_start_ms: number;
  padding_end_ms: number;
}

export interface FfmpegProgress {
  clip_id: string;
  out_time_ms: number;
  duration_ms: number;
  percent: number;
  speed: string | null;
  finished: boolean;
}

export interface JobStatusEvent {
  job_id: string;
  state: "queued" | "running" | "completed" | "cancelled" | "failed";
  stage: string;
  progress_percent: number;
  message: string;
}

export interface PipelineLogEvent {
  stage: string;
  message: string;
}

export interface ExportBatchProgressEvent {
  job_id: string;
  clip_index: number;
  total_clips: number;
  clip_id: string;
  clip_percent: number;
  overall_percent: number;
  speed: string | null;
  eta_seconds: number | null;
  finished: boolean;
}

export interface SubtitleSegmentPatch {
  id: number;
  text: string;
}

export interface SubtitleEnhancementResponse {
  corrected_segments: SubtitleSegmentPatch[];
  emphasis_words: string[];
  recommended_preset: SubtitleStylePreset;
  style_reason: string;
}

export function formatMs(ms: number): string {
  const safe = Math.max(0, Math.floor(ms));
  const totalSec = Math.floor(safe / 1000);
  const mins = Math.floor(totalSec / 60);
  const secs = totalSec % 60;
  const tenths = Math.floor((safe % 1000) / 100);
  return `${String(mins).padStart(2, "0")}:${String(secs).padStart(2, "0")}.${tenths}`;
}

export function formatSecClock(sec: number): string {
  const safe = Math.max(0, Math.floor(sec));
  const hrs = Math.floor(safe / 3600);
  const mins = Math.floor((safe % 3600) / 60);
  const secs = safe % 60;
  if (hrs > 0) {
    return `${hrs}:${String(mins).padStart(2, "0")}:${String(secs).padStart(2, "0")}`;
  }
  return `${String(mins).padStart(2, "0")}:${String(secs).padStart(2, "0")}`;
}

export function formatEta(seconds: number | null): string {
  if (seconds === null || !Number.isFinite(seconds) || seconds <= 0) return "";
  const s = Math.ceil(seconds);
  if (s < 60) return `~${s}s restantes`;
  const m = Math.floor(s / 60);
  const rem = s % 60;
  return `~${m}m ${rem}s restantes`;
}
