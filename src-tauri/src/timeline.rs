use crate::models::{ExportTemplate, FacecamRegion};
use serde::{Deserialize, Serialize};
use std::path::PathBuf;

/// Modular foundation for future ~20-minute non-destructive multitrack video timelines
/// (main video, B-roll/gameplay, voice, SFX, music, subtitles, fades, ducking, LUFS).
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct TimelineProject {
    pub id: String,
    pub name: String,
    pub target_fps: f64,
    pub width: u32,
    pub height: u32,
    pub target_lufs: f32,
    pub tracks: Vec<TimelineTrack>,
}

#[derive(Debug, Clone, Copy, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum TrackKind {
    MainVideo,
    BRoll,
    Voice,
    GameAudio,
    Sfx,
    Music,
    Subtitles,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct TimelineTrack {
    pub id: String,
    pub kind: TrackKind,
    pub gain_db: f32,
    pub muted: bool,
    pub items: Vec<TimelineItem>,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct TimelineItem {
    pub id: String,
    pub source_path: PathBuf,
    pub source_in_ms: u64,
    pub source_out_ms: u64,
    pub timeline_start_ms: u64,
    pub fade_in_ms: u64,
    pub fade_out_ms: u64,
}

/// Reusable OBS framing & pacing profile persisted under `./profiles/*.json`.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct ChannelProfile {
    pub name: String,
    pub template: ExportTemplate,
    pub facecam_region: FacecamRegion,
    pub burn_subtitles: bool,
    pub padding_start_ms: u64,
    pub padding_end_ms: u64,
}
