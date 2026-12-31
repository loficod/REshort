use crate::editor::{amf_encoder_args, EditorError, FfmpegProgress, ProgressAccumulator};
use crate::models::{ExportTemplate, FacecamRegion, SilenceRange, TranscriptSegment, VideoEncoder};
use crate::proc_util::configure_tokio_command;
use serde::{Deserialize, Serialize};
use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::process::Stdio;
use tokio::io::{AsyncBufReadExt, BufReader};
use tokio::process::Command;
use tokio::sync::watch;

pub const LONG_VIDEO_PLAN_CACHE_FILE: &str = "long_video_plan.json";
pub const DEFAULT_LONG_MIN_MS: u64 = 10 * 60 * 1000;
pub const DEFAULT_LONG_MAX_MS: u64 = 20 * 60 * 1000;

/// Non-destructive multitrack timeline model for ~10–20 minute edited YouTube videos.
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

#[derive(Debug, Clone, Copy, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum ChapterRole {
    IntroHook,
    MainAct,
    Highlight,
    Outro,
}

/// LLM-returned chapter anchor before deterministic millisecond resolution.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct LongChapterCandidate {
    pub id: String,
    pub title: String,
    pub summary: String,
    pub role: ChapterRole,
    pub start_seg_id: u32,
    pub end_seg_id: u32,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct LongVideoPlanResponse {
    pub video_title: String,
    pub video_description: String,
    pub chapters: Vec<LongChapterCandidate>,
}

/// Resolved chapter with exact source bounds and UI toggle state.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct ResolvedLongChapter {
    pub id: String,
    pub title: String,
    pub summary: String,
    pub role: ChapterRole,
    pub start_seg_id: u32,
    pub end_seg_id: u32,
    pub start_ms: u64,
    pub end_ms: u64,
    #[serde(default = "default_enabled")]
    pub enabled: bool,
}

fn default_enabled() -> bool {
    true
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct LongVideoSettings {
    pub min_duration_ms: u64,
    pub max_duration_ms: u64,
    pub trim_silences: bool,
    /// Dead-air gaps longer than this threshold are removed during compilation.
    pub min_silence_ms: u64,
    /// Safety margin kept before/after speech around each jump cut.
    pub silence_padding_ms: u64,
    pub normalize_lufs: bool,
    pub target_lufs: f32,
}

impl Default for LongVideoSettings {
    fn default() -> Self {
        Self {
            min_duration_ms: DEFAULT_LONG_MIN_MS,
            max_duration_ms: DEFAULT_LONG_MAX_MS,
            trim_silences: true,
            min_silence_ms: 1500,
            silence_padding_ms: 180,
            normalize_lufs: true,
            target_lufs: -14.0,
        }
    }
}

/// Full compiled long-video plan persisted at `./data/<hash>/long_video_plan.json`.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct LongVideoPlan {
    pub video_title: String,
    pub video_description: String,
    pub chapters: Vec<ResolvedLongChapter>,
    pub raw_duration_ms: u64,
    pub edited_duration_ms: u64,
    pub silences_removed_ms: u64,
    pub cuts_count: usize,
    pub timeline: TimelineProject,
}

/// Splits a `[start_ms, end_ms]` chapter around long silence ranges while preserving
/// `silence_padding_ms` around speech so syllables are never clipped.
pub fn split_range_around_silences(
    start_ms: u64,
    end_ms: u64,
    silences: &[SilenceRange],
    min_silence_ms: u64,
    padding_ms: u64,
) -> Vec<(u64, u64)> {
    if end_ms <= start_ms {
        return Vec::new();
    }

    let mut cut_intervals: Vec<(u64, u64)> = silences
        .iter()
        .filter(|s| s.duration_ms >= min_silence_ms && s.end_ms > start_ms && s.start_ms < end_ms)
        .filter_map(|s| {
            let cut_s = s.start_ms.saturating_add(padding_ms).max(start_ms);
            let cut_e = s.end_ms.saturating_sub(padding_ms).min(end_ms);
            // Only cut if at least 350 ms of dead air remains after preserving speech margins.
            if cut_e > cut_s && cut_e.saturating_sub(cut_s) >= 350 {
                Some((cut_s, cut_e))
            } else {
                None
            }
        })
        .collect();

    if cut_intervals.is_empty() {
        return vec![(start_ms, end_ms)];
    }

    cut_intervals.sort_by_key(|r| r.0);

    // Merge overlapping cut intervals cleanly.
    let mut merged: Vec<(u64, u64)> = Vec::new();
    for (cs, ce) in cut_intervals {
        if let Some(last) = merged.last_mut() {
            if cs <= last.1 {
                last.1 = last.1.max(ce);
                continue;
            }
        }
        merged.push((cs, ce));
    }

    let mut kept = Vec::new();
    let mut cursor = start_ms;
    for (cs, ce) in merged {
        if cs > cursor && cs.saturating_sub(cursor) >= 250 {
            kept.push((cursor, cs));
        }
        cursor = cursor.max(ce);
    }
    if end_ms > cursor && end_ms.saturating_sub(cursor) >= 250 {
        kept.push((cursor, end_ms));
    }

    if kept.is_empty() {
        vec![(start_ms, end_ms)]
    } else {
        kept
    }
}

/// Resolves LLM chapter anchors (`#ID`) into millisecond bounds and discards invalid entries.
pub fn resolve_long_chapters(
    candidates: &[LongChapterCandidate],
    segments: &[TranscriptSegment],
    vod_duration_ms: u64,
    padding_start_ms: u64,
    padding_end_ms: u64,
) -> Vec<ResolvedLongChapter> {
    let by_id: HashMap<u32, &TranscriptSegment> = segments.iter().map(|s| (s.id, s)).collect();
    let mut resolved = Vec::new();

    for (idx, cand) in candidates.iter().enumerate() {
        if cand.start_seg_id > cand.end_seg_id {
            continue;
        }
        let Some(start_seg) = by_id.get(&cand.start_seg_id) else {
            continue;
        };
        let Some(end_seg) = by_id.get(&cand.end_seg_id) else {
            continue;
        };

        let start_ms = start_seg.start_ms.saturating_sub(padding_start_ms);
        let mut end_ms = end_seg.end_ms.saturating_add(padding_end_ms);
        if vod_duration_ms > 0 {
            end_ms = end_ms.min(vod_duration_ms);
        }
        if end_ms <= start_ms {
            continue;
        }

        resolved.push(ResolvedLongChapter {
            id: format!("ch_{:02}", idx + 1),
            title: cand.title.clone(),
            summary: cand.summary.clone(),
            role: cand.role,
            start_seg_id: cand.start_seg_id,
            end_seg_id: cand.end_seg_id,
            start_ms,
            end_ms,
            enabled: true,
        });
    }

    resolved
}

/// Compiles enabled chapters into a deterministic, non-destructive `TimelineProject`
/// applying optional dead-air silence jump cuts and calculating real duration savings.
pub fn compile_long_video_timeline(
    vod_path: &Path,
    video_title: String,
    video_description: String,
    chapters: Vec<ResolvedLongChapter>,
    silences: &[SilenceRange],
    settings: &LongVideoSettings,
) -> LongVideoPlan {
    let mut video_items = Vec::new();
    let mut timeline_cursor = 0u64;
    let mut raw_duration_ms = 0u64;
    let mut item_counter = 1usize;

    for ch in chapters.iter().filter(|c| c.enabled && c.end_ms > c.start_ms) {
        let ch_dur = ch.end_ms.saturating_sub(ch.start_ms);
        raw_duration_ms = raw_duration_ms.saturating_add(ch_dur);

        let sub_ranges = if settings.trim_silences {
            split_range_around_silences(
                ch.start_ms,
                ch.end_ms,
                silences,
                settings.min_silence_ms,
                settings.silence_padding_ms,
            )
        } else {
            vec![(ch.start_ms, ch.end_ms)]
        };

        for (seg_in, seg_out) in sub_ranges {
            let dur = seg_out.saturating_sub(seg_in);
            if dur < 200 {
                continue;
            }
            video_items.push(TimelineItem {
                id: format!("seg_{item_counter:03}"),
                source_path: vod_path.to_path_buf(),
                source_in_ms: seg_in,
                source_out_ms: seg_out,
                timeline_start_ms: timeline_cursor,
                fade_in_ms: if item_counter == 1 { 200 } else { 30 },
                fade_out_ms: 30,
            });
            timeline_cursor = timeline_cursor.saturating_add(dur);
            item_counter += 1;
        }
    }

    let edited_duration_ms = timeline_cursor;
    let silences_removed_ms = raw_duration_ms.saturating_sub(edited_duration_ms);
    let cuts_count = video_items.len();

    let timeline = TimelineProject {
        id: format!("long_{}", uuid::Uuid::new_v4().simple()),
        name: video_title.clone(),
        target_fps: 60.0,
        width: 1920,
        height: 1080,
        target_lufs: settings.target_lufs,
        tracks: vec![TimelineTrack {
            id: "track_main".to_string(),
            kind: TrackKind::MainVideo,
            gain_db: 0.0,
            muted: false,
            items: video_items,
        }],
    };

    LongVideoPlan {
        video_title,
        video_description,
        chapters,
        raw_duration_ms,
        edited_duration_ms,
        silences_removed_ms,
        cuts_count,
        timeline,
    }
}

/// Builds a safe, shell-free FFmpeg `-filter_complex` concat command for compiling
/// a multi-segment `TimelineProject` into a single 16:9 MP4 using AMD AMF.
pub fn build_long_video_ffmpeg_args(
    vod_path: &Path,
    items: &[TimelineItem],
    audio_stream_index: Option<usize>,
    encoder: VideoEncoder,
    normalize_lufs: bool,
    target_lufs: f32,
    output_mp4: &Path,
) -> Result<Vec<String>, EditorError> {
    if items.is_empty() {
        return Err(EditorError::InvalidRange {
            start_ms: 0,
            end_ms: 0,
        });
    }

    // Limit extreme concat graphs for FFmpeg stability (keep up to 64 segments per render).
    let active_items = if items.len() > 64 { &items[..64] } else { items };
    let audio_sel = audio_stream_index
        .map(|i| format!("0:{i}"))
        .unwrap_or_else(|| "0:a:0".to_string());

    let mut graph = String::new();
    let mut concat_inputs = String::new();

    for (idx, item) in active_items.iter().enumerate() {
        let start_s = item.source_in_ms as f64 / 1000.0;
        let end_s = item.source_out_ms as f64 / 1000.0;
        graph.push_str(&format!(
            "[0:v]trim=start={start_s:.3}:end={end_s:.3},setpts=PTS-STARTPTS[v{idx}];\
             [{audio_sel}]atrim=start={start_s:.3}:end={end_s:.3},asetpts=PTS-STARTPTS[a{idx}];"
        ));
        concat_inputs.push_str(&format!("[v{idx}][a{idx}]"));
    }

    let n = active_items.len();
    if normalize_lufs {
        graph.push_str(&format!(
            "{concat_inputs}concat=n={n}:v=1:a=1[vcat][acat];\
             [vcat]scale=1920:1080:force_original_aspect_ratio=decrease,pad=1920:1080:(ow-iw)/2:(oh-ih)/2[vout];\
             [acat]loudnorm=I={target_lufs:.1}:TP=-1.5:LRA=11[aout]"
        ));
    } else {
        graph.push_str(&format!(
            "{concat_inputs}concat=n={n}:v=1:a=1[vcat][aout];\
             [vcat]scale=1920:1080:force_original_aspect_ratio=decrease,pad=1920:1080:(ow-iw)/2:(oh-ih)/2[vout]"
        ));
    }

    let mut args = vec![
        "-y".to_string(),
        "-hide_banner".to_string(),
        "-nostats".to_string(),
        "-progress".to_string(),
        "pipe:1".to_string(),
        "-i".to_string(),
        vod_path.to_string_lossy().into_owned(),
        "-filter_complex".to_string(),
        graph,
        "-map".to_string(),
        "[vout]".to_string(),
        "-map".to_string(),
        "[aout]".to_string(),
    ];
    args.extend(amf_encoder_args(encoder));
    args.extend([
        "-c:a".to_string(),
        "aac".to_string(),
        "-b:a".to_string(),
        "192k".to_string(),
        "-movflags".to_string(),
        "+faststart".to_string(),
        output_mp4.to_string_lossy().into_owned(),
    ]);

    Ok(args)
}

/// Generates a CMX3600 `.edl` rough-cut file compatible with DaVinci Resolve / Premiere / CapCut workflows.
pub fn generate_cmx3600_edl(plan: &LongVideoPlan, vod_path: &Path, fps: f64) -> String {
    let safe_fps = if fps.is_finite() && fps > 1.0 { fps.round() as u64 } else { 60 };
    let reel = vod_path
        .file_name()
        .and_then(|s| s.to_str())
        .unwrap_or("VOD");

    let mut out = format!("TITLE: {}\nFCM: NON-DROP FRAME\n\n", plan.video_title);
    let Some(track) = plan.timeline.tracks.first() else {
        return out;
    };

    for (idx, item) in track.items.iter().enumerate() {
        let dur = item.source_out_ms.saturating_sub(item.source_in_ms);
        let src_in = ms_to_smpte(item.source_in_ms, safe_fps);
        let src_out = ms_to_smpte(item.source_out_ms, safe_fps);
        let rec_in = ms_to_smpte(item.timeline_start_ms, safe_fps);
        let rec_out = ms_to_smpte(item.timeline_start_ms.saturating_add(dur), safe_fps);
        out.push_str(&format!(
            "{:03}  AX       AA/V  C        {} {} {} {}\n* FROM CLIP NAME: {}\n",
            idx + 1,
            src_in,
            src_out,
            rec_in,
            rec_out,
            reel
        ));
    }
    out
}

fn ms_to_smpte(ms: u64, fps: u64) -> String {
    let total_sec = ms / 1000;
    let rem_ms = ms % 1000;
    let frame = (rem_ms * fps) / 1000;
    let secs = total_sec % 60;
    let mins = (total_sec / 60) % 60;
    let hrs = total_sec / 3600;
    format!("{hrs:02}:{mins:02}:{secs:02}:{frame:02}")
}

/// Executes the compiled long-video FFmpeg render asynchronously with live progress & cancellation.
pub async fn export_long_video_mp4<F>(
    ffmpeg_bin: &Path,
    vod_path: &Path,
    plan: &LongVideoPlan,
    audio_stream_index: Option<usize>,
    encoder: VideoEncoder,
    normalize_lufs: bool,
    output_mp4: &Path,
    mut cancel_rx: Option<watch::Receiver<bool>>,
    mut on_progress: F,
) -> Result<PathBuf, EditorError>
where
    F: FnMut(FfmpegProgress),
{
    if let Some(parent) = output_mp4.parent() {
        if !parent.as_os_str().is_empty() {
            std::fs::create_dir_all(parent)?;
        }
    }

    let items = plan
        .timeline
        .tracks
        .first()
        .map(|t| t.items.as_slice())
        .unwrap_or(&[]);
    let args = build_long_video_ffmpeg_args(
        vod_path,
        items,
        audio_stream_index,
        encoder,
        normalize_lufs,
        plan.timeline.target_lufs,
        output_mp4,
    )?;

    let mut cmd = Command::new(ffmpeg_bin);
    configure_tokio_command(&mut cmd);
    let mut child = cmd
        .args(&args)
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .kill_on_drop(true)
        .spawn()
        .map_err(EditorError::Spawn)?;

    let stdout = child.stdout.take();
    let stderr = child.stderr.take();

    let stderr_task = tokio::spawn(async move {
        let mut buf = String::new();
        if let Some(err_stream) = stderr {
            let mut reader = BufReader::new(err_stream);
            let mut line = String::new();
            while reader.read_line(&mut line).await.unwrap_or(0) > 0 {
                buf.push_str(&line);
                line.clear();
            }
        }
        buf
    });

    let duration_ms = plan.edited_duration_ms.max(1);
    let mut acc = ProgressAccumulator::default();

    if let Some(out_stream) = stdout {
        let mut reader = BufReader::new(out_stream);
        let mut line = String::new();
        loop {
            if let Some(rx) = &cancel_rx {
                if *rx.borrow() {
                    let _ = child.kill().await;
                    let _ = child.wait().await;
                    return Err(EditorError::Cancelled);
                }
            }

            let read_res = if let Some(rx) = &mut cancel_rx {
                tokio::select! {
                    res = reader.read_line(&mut line) => Some(res),
                    _ = rx.changed() => {
                        if *rx.borrow() {
                            let _ = child.kill().await;
                            let _ = child.wait().await;
                            return Err(EditorError::Cancelled);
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
                    if let Some(ev) = acc.feed_line(&line, "long_video", duration_ms) {
                        on_progress(ev);
                    }
                    line.clear();
                }
                Some(Err(e)) => return Err(EditorError::Io(e)),
                None => continue,
            }
        }
    }

    let status = child.wait().await?;
    let stderr_text = stderr_task.await.unwrap_or_default();
    if !status.success() {
        return Err(EditorError::NonZeroExit {
            code: status.code(),
            stderr: stderr_text.trim().to_string(),
        });
    }

    Ok(output_mp4.to_path_buf())
}

pub fn load_long_video_plan_cache(cache_dir: &Path) -> Option<LongVideoPlan> {
    let raw = std::fs::read_to_string(cache_dir.join(LONG_VIDEO_PLAN_CACHE_FILE)).ok()?;
    serde_json::from_str(&raw).ok()
}

pub fn save_long_video_plan_cache(cache_dir: &Path, plan: &LongVideoPlan) -> Result<(), std::io::Error> {
    std::fs::create_dir_all(cache_dir)?;
    let json = serde_json::to_string_pretty(plan)?;
    std::fs::write(cache_dir.join(LONG_VIDEO_PLAN_CACHE_FILE), json)?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn splits_chapter_around_long_silences_with_padding() {
        let silences = vec![SilenceRange {
            start_ms: 10_000,
            end_ms: 14_000,
            duration_ms: 4_000,
        }];
        let parts = split_range_around_silences(0, 20_000, &silences, 1500, 200);
        assert_eq!(parts, vec![(0, 10_200), (13_800, 20_000)]);
    }

    #[test]
    fn compiles_long_video_timeline_ffmpeg_args_and_edl() {
        let vod = Path::new(r"C:\VODs\stream.mp4");
        let chapters = vec![
            ResolvedLongChapter {
                id: "ch_01".to_string(),
                title: "Intro Hook".to_string(),
                summary: "Arranque tenso".to_string(),
                role: ChapterRole::IntroHook,
                start_seg_id: 1,
                end_seg_id: 10,
                start_ms: 0,
                end_ms: 30_000,
                enabled: true,
            },
            ResolvedLongChapter {
                id: "ch_02".to_string(),
                title: "Clímax".to_string(),
                summary: "Batalla final".to_string(),
                role: ChapterRole::Highlight,
                start_seg_id: 20,
                end_seg_id: 40,
                start_ms: 60_000,
                end_ms: 120_000,
                enabled: true,
            },
        ];
        let silences = vec![SilenceRange {
            start_ms: 70_000,
            end_ms: 75_000,
            duration_ms: 5_000,
        }];

        let plan = compile_long_video_timeline(
            vod,
            "Partida Épica".to_string(),
            "Resumen 10-20 min".to_string(),
            chapters,
            &silences,
            &LongVideoSettings::default(),
        );

        assert_eq!(plan.raw_duration_ms, 90_000);
        assert!(plan.silences_removed_ms >= 4_000);
        assert_eq!(plan.cuts_count, 3);

        let args = build_long_video_ffmpeg_args(
            vod,
            &plan.timeline.tracks[0].items,
            Some(1),
            VideoEncoder::H264Amf,
            true,
            -14.0,
            Path::new(r"C:\Exports\long.mp4"),
        )
        .unwrap();
        assert!(args.iter().any(|a| a.contains("concat=n=3:v=1:a=1")));
        assert!(args.iter().any(|a| a.contains("loudnorm=I=-14.0")));

        let edl = generate_cmx3600_edl(&plan, vod, 60.0);
        assert!(edl.contains("TITLE: Partida Épica"));
        assert!(edl.contains("001  AX       AA/V  C"));
        assert!(edl.contains("003  AX       AA/V  C"));
    }
}
