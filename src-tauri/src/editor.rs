use crate::models::{
    ExportConfig, ExportTemplate, FacecamRegion, FloatingCamLayout, ResolvedClip, VideoEncoder,
};
use crate::proc_util::configure_tokio_command;
use crate::subtitles::escape_ffmpeg_ass_path;
use serde::{Deserialize, Serialize};
use std::path::{Path, PathBuf};
use std::process::Stdio;
use thiserror::Error;
use tokio::io::{AsyncBufReadExt, BufReader};
use tokio::process::Command;
use tokio::sync::watch;

/// Progress snapshot emitted from FFmpeg `-progress pipe:1 -nostats` for Tauri IPC (`ffmpeg-progress`).
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct FfmpegProgress {
    pub clip_id: String,
    pub out_time_ms: u64,
    pub duration_ms: u64,
    pub percent: f32,
    pub speed: Option<String>,
    pub finished: bool,
}

#[derive(Debug, Error)]
pub enum EditorError {
    #[error("Invalid clip time range: start ({start_ms} ms) >= end ({end_ms} ms)")]
    InvalidRange { start_ms: u64, end_ms: u64 },
    #[error("Failed to spawn `ffmpeg`: {0}")]
    Spawn(#[source] std::io::Error),
    #[error("Export cancelled by user")]
    Cancelled,
    #[error("`ffmpeg` exited with status {code:?}: {stderr}")]
    NonZeroExit { code: Option<i32>, stderr: String },
    #[error("I/O error: {0}")]
    Io(#[from] std::io::Error),
}

/// Default normalized facecam crop (top-right webcam region on a 16:9 OBS canvas).
pub fn default_facecam_region() -> FacecamRegion {
    FacecamRegion {
        x: 0.72,
        y: 0.04,
        width: 0.26,
        height: 0.30,
    }
}

/// Sanitizes a normalized `FacecamRegion` to stay strictly inside `[0.0, 1.0]`.
fn clamp_facecam(region: FacecamRegion) -> FacecamRegion {
    let x = region.x.clamp(0.0, 0.95);
    let y = region.y.clamp(0.0, 0.95);
    let width = region.width.clamp(0.05, 1.0 - x);
    let height = region.height.clamp(0.05, 1.0 - y);
    FacecamRegion {
        x,
        y,
        width,
        height,
    }
}

fn round_even(v: f32, min: u32, max: u32) -> u32 {
    let clamped = (v.round() as u32).clamp(min, max);
    clamped & !1
}

/// Builds the FFmpeg `-filter_complex` graph for the chosen export template and optional `.ass` subtitles.
///
/// Output video stream label is always `[vout]`.
pub fn build_filter_complex(
    template: ExportTemplate,
    facecam: Option<FacecamRegion>,
    floating_layout: Option<FloatingCamLayout>,
    ass_path: Option<&Path>,
) -> String {
    let ass_suffix = ass_path
        .map(|p| format!(",ass=filename='{}'", escape_ffmpeg_ass_path(p)))
        .unwrap_or_default();

    match template {
        ExportTemplate::CapcutFloatingCam => {
            let fc = clamp_facecam(facecam.unwrap_or_else(default_facecam_region));
            let layout = floating_layout.unwrap_or_default();

            let game_h = round_even(1920.0 * layout.gameplay_height_ratio.clamp(0.45, 0.78), 864, 1500);
            let game_y = 1920 - game_h;

            let cam_w = round_even(1080.0 * layout.cam_width_ratio.clamp(0.40, 0.80), 432, 864);
            // Preserve a clean 4:3 portrait-friendly streamer cam box (matching the CapCut reference).
            let cam_h = round_even((cam_w as f32) * 0.74, 320, 680);
            let cam_x = (1080 - cam_w) / 2;
            let cam_y = round_even(1920.0 * layout.cam_y_ratio.clamp(0.08, 0.40), 150, 760);

            // Subtle drop shadow behind the floating facecam (offset slightly down-left like CapCut).
            let sh_w = cam_w + 14;
            let sh_h = cam_h + 14;
            let sh_x = cam_x.saturating_sub(14);
            let sh_y = cam_y + 12;

            format!(
                "[0:v]setpts=PTS-STARTPTS,split=3[src_bg][src_game][src_cam];\
                 [src_bg]scale=1080:1920:force_original_aspect_ratio=increase,crop=1080:1920,boxblur=28:6[bg];\
                 [src_game]scale=1080:{game_h}:force_original_aspect_ratio=increase,crop=1080:{game_h}[game];\
                 [bg][game]overlay=0:{game_y},drawbox=x={sh_x}:y={sh_y}:w={sh_w}:h={sh_h}:color=black@0.45:t=fill[base];\
                 [src_cam]crop=iw*{:.4}:ih*{:.4}:iw*{:.4}:ih*{:.4},scale={cam_w}:{cam_h}:force_original_aspect_ratio=increase,crop={cam_w}:{cam_h}[cam];\
                 [base][cam]overlay={cam_x}:{cam_y}{ass_suffix}[vout]",
                fc.width, fc.height, fc.x, fc.y
            )
        }
        ExportTemplate::SplitFacecam => {
            let fc = clamp_facecam(facecam.unwrap_or_else(default_facecam_region));
            // Reset PTS to 0.000 before `ass=` so burned subtitles stay frame-locked to audio.
            format!(
                "[0:v]setpts=PTS-STARTPTS,split=2[src_cam][src_game];\
                 [src_cam]crop=iw*{:.4}:ih*{:.4}:iw*{:.4}:ih*{:.4},scale=1080:640:force_original_aspect_ratio=increase,crop=1080:640[top];\
                 [src_game]scale=1080:1280:force_original_aspect_ratio=increase,crop=1080:1280[bot];\
                 [top][bot]vstack=inputs=2{ass_suffix}[vout]",
                fc.width, fc.height, fc.x, fc.y
            )
        }
        ExportTemplate::SplitFacecamBlurred => {
            let fc = clamp_facecam(facecam.unwrap_or_else(default_facecam_region));
            // Reset PTS to 0.000 before `ass=` so burned subtitles stay frame-locked to audio.
            format!(
                "[0:v]setpts=PTS-STARTPTS,split=3[src_cam][src_bg][src_fg];\
                 [src_cam]crop=iw*{:.4}:ih*{:.4}:iw*{:.4}:ih*{:.4},scale=1080:640:force_original_aspect_ratio=increase,crop=1080:640[top];\
                 [src_bg]scale=1080:1280:force_original_aspect_ratio=increase,crop=1080:1280,boxblur=22:5[bot_blur];\
                 [src_fg]scale=1080:-2[bot_fg];\
                 [bot_blur][bot_fg]overlay=(W-w)/2:(H-h)/2[bot];\
                 [top][bot]vstack=inputs=2{ass_suffix}[vout]",
                fc.width, fc.height, fc.x, fc.y
            )
        }
        ExportTemplate::BlurredBackground => {
            // 1080x1920 blurred background + centered 16:9 foreground with PTS reset to 0.000.
            format!(
                "[0:v]setpts=PTS-STARTPTS,split=2[bg][fg];\
                 [bg]scale=1080:1920:force_original_aspect_ratio=increase,crop=1080:1920,boxblur=20:5[bg_blur];\
                 [fg]scale=1080:-2[fg_scaled];\
                 [bg_blur][fg_scaled]overlay=(W-w)/2:(H-h)/2{ass_suffix}[vout]"
            )
        }
        ExportTemplate::Full16x9 => {
            format!(
                "[0:v]setpts=PTS-STARTPTS,scale=1920:1080:force_original_aspect_ratio=decrease,pad=1920:1080:(ow-iw)/2:(oh-ih)/2{ass_suffix}[vout]"
            )
        }
    }
}

/// Returns encoder-specific AMD AMF quality flags tuned for fast, clean MP4 exports on RDNA 4.
pub fn amf_encoder_args(encoder: VideoEncoder) -> Vec<String> {
    match encoder {
        VideoEncoder::H264Amf => vec![
            "-c:v".to_string(),
            "h264_amf".to_string(),
            "-quality".to_string(),
            "quality".to_string(),
            "-rc".to_string(),
            "cqp".to_string(),
            "-qp_i".to_string(),
            "20".to_string(),
            "-qp_p".to_string(),
            "22".to_string(),
            "-pix_fmt".to_string(),
            "yuv420p".to_string(),
        ],
        VideoEncoder::HevcAmf => vec![
            "-c:v".to_string(),
            "hevc_amf".to_string(),
            "-quality".to_string(),
            "quality".to_string(),
            "-rc".to_string(),
            "cqp".to_string(),
            "-qp_i".to_string(),
            "22".to_string(),
            "-qp_p".to_string(),
            "24".to_string(),
            "-pix_fmt".to_string(),
            "yuv420p".to_string(),
        ],
        VideoEncoder::Av1Amf => vec![
            "-c:v".to_string(),
            "av1_amf".to_string(),
            "-quality".to_string(),
            "quality".to_string(),
            "-rc".to_string(),
            "cqp".to_string(),
            "-qp_i".to_string(),
            "24".to_string(),
            "-qp_p".to_string(),
            "26".to_string(),
            "-pix_fmt".to_string(),
            "yuv420p".to_string(),
        ],
    }
}

/// Builds safe `ffmpeg` CLI arguments (without invoking a shell) for exporting a resolved clip
/// using AMD AMF and live progress reporting (`-progress pipe:1 -nostats`).
pub fn build_export_ffmpeg_args(
    vod_path: &Path,
    clip: &ResolvedClip,
    config: &ExportConfig,
    ass_path: Option<&Path>,
    audio_stream_index: Option<usize>,
    output_mp4: &Path,
) -> Result<Vec<String>, EditorError> {
    if clip.end_ms <= clip.start_ms {
        return Err(EditorError::InvalidRange {
            start_ms: clip.start_ms,
            end_ms: clip.end_ms,
        });
    }

    let start_sec = clip.start_ms as f64 / 1000.0;
    let duration_sec = (clip.end_ms - clip.start_ms) as f64 / 1000.0;
    let active_ass = if config.burn_subtitles { ass_path } else { None };
    let filter_complex = build_filter_complex(
        config.template,
        config.facecam_region,
        config.floating_cam_layout,
        active_ass,
    );

    let mut args = vec![
        "-y".to_string(),
        "-hide_banner".to_string(),
        "-nostats".to_string(),
        "-progress".to_string(),
        "pipe:1".to_string(),
        "-ss".to_string(),
        format!("{start_sec:.3}"),
        "-i".to_string(),
        vod_path.to_string_lossy().into_owned(),
        "-t".to_string(),
        format!("{duration_sec:.3}"),
        "-filter_complex".to_string(),
        filter_complex,
        "-map".to_string(),
        "[vout]".to_string(),
    ];

    if let Some(a_idx) = audio_stream_index {
        args.push("-map".to_string());
        args.push(format!("0:{a_idx}"));
    } else {
        args.push("-map".to_string());
        args.push("0:a:0?".to_string());
    }

    args.extend(amf_encoder_args(config.encoder));

    args.extend([
        "-af".to_string(),
        "asetpts=PTS-STARTPTS".to_string(),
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

/// Stateful parser for FFmpeg `-progress pipe:1` key=value lines.
#[derive(Debug, Default)]
pub struct ProgressAccumulator {
    out_time_ms: u64,
    speed: Option<String>,
}

impl ProgressAccumulator {
    /// Feeds a single line from FFmpeg `-progress pipe:1`.
    /// Returns `Some(FfmpegProgress)` whenever a block finishes (`progress=continue` or `progress=end`).
    pub fn feed_line(
        &mut self,
        line: &str,
        clip_id: &str,
        duration_ms: u64,
    ) -> Option<FfmpegProgress> {
        let (key, val) = line.trim().split_once('=')?;
        match key {
            "out_time_us" | "out_time_ms" => {
                // Note: FFmpeg's `out_time_ms` is actually microseconds in many builds, matching `out_time_us`.
                if let Ok(us) = val.trim().parse::<i64>() {
                    if us >= 0 {
                        self.out_time_ms = (us as u64) / 1000;
                    }
                }
                None
            }
            "speed" => {
                let s = val.trim();
                if !s.is_empty() && s != "N/A" {
                    self.speed = Some(s.to_string());
                }
                None
            }
            "progress" => {
                let finished = val.trim() == "end";
                let percent = if finished {
                    100.0
                } else if duration_ms > 0 {
                    ((self.out_time_ms as f64 / duration_ms as f64) * 100.0).clamp(0.0, 99.9) as f32
                } else {
                    0.0
                };
                Some(FfmpegProgress {
                    clip_id: clip_id.to_string(),
                    out_time_ms: if finished { duration_ms } else { self.out_time_ms },
                    duration_ms,
                    percent,
                    speed: self.speed.clone(),
                    finished,
                })
            }
            _ => None,
        }
    }
}

/// Builds a filesystem-safe MP4 filename inside `config.output_dir` for a clip.
pub fn output_path_for_clip(output_dir: &Path, clip: &ResolvedClip) -> PathBuf {
    let safe_title: String = clip
        .candidate
        .title
        .chars()
        .map(|c| {
            if c.is_ascii_alphanumeric() || c == '-' || c == '_' {
                c
            } else if c.is_whitespace() {
                '_'
            } else {
                '_'
            }
        })
        .collect::<String>()
        .trim_matches('_')
        .chars()
        .take(48)
        .collect();

    let filename = if safe_title.is_empty() {
        format!("{}.mp4", clip.candidate.id)
    } else {
        format!("{}_{}.mp4", clip.candidate.id, safe_title)
    };
    output_dir.join(filename)
}

/// Executes FFmpeg with AMD AMF asynchronously, streaming `-progress pipe:1` events
/// to `on_progress` and aborting cleanly if `cancel_rx` signals `true`.
pub async fn export_clip<F>(
    ffmpeg_bin: &Path,
    vod_path: &Path,
    clip: &ResolvedClip,
    config: &ExportConfig,
    ass_path: Option<&Path>,
    audio_stream_index: Option<usize>,
    mut cancel_rx: Option<watch::Receiver<bool>>,
    mut on_progress: F,
) -> Result<PathBuf, EditorError>
where
    F: FnMut(FfmpegProgress),
{
    std::fs::create_dir_all(&config.output_dir)?;
    let output_mp4 = output_path_for_clip(&config.output_dir, clip);
    let args = build_export_ffmpeg_args(
        vod_path,
        clip,
        config,
        ass_path,
        audio_stream_index,
        &output_mp4,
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

    let duration_ms = clip.end_ms.saturating_sub(clip.start_ms);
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

            let read_result = if let Some(rx) = &mut cancel_rx {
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

            match read_result {
                Some(Ok(0)) => break,
                Some(Ok(_)) => {
                    if let Some(ev) = acc.feed_line(&line, &clip.candidate.id, duration_ms) {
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

    Ok(output_mp4)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::models::{AspectRatio, ClipCandidate};

    fn sample_clip() -> ResolvedClip {
        ResolvedClip {
            candidate: ClipCandidate {
                id: "clip_01".to_string(),
                title: "Clutch Ronda 30!".to_string(),
                hook: "No te lo vas a creer".to_string(),
                reason: "Arco completo".to_string(),
                viral_score: 95,
                start_seg_id: 10,
                end_seg_id: 20,
                aspect_ratio: AspectRatio::Vertical9x16,
            },
            start_ms: 120_500,
            end_ms: 155_500,
        }
    }

    fn sample_config(template: ExportTemplate, encoder: VideoEncoder) -> ExportConfig {
        ExportConfig {
            encoder,
            template,
            aspect_ratio: AspectRatio::Vertical9x16,
            burn_subtitles: true,
            subtitle_preset: crate::models::SubtitleStylePreset::HormoziPop,
            emphasis_words: Vec::new(),
            facecam_region: Some(FacecamRegion {
                x: 0.70,
                y: 0.05,
                width: 0.28,
                height: 0.30,
            }),
            floating_cam_layout: None,
            output_dir: PathBuf::from(r"C:\Exports"),
            padding_start_ms: 300,
            padding_end_ms: 300,
        }
    }

    #[test]
    fn builds_split_facecam_filter_with_escaped_windows_ass_path() {
        let ass = Path::new(r"C:\Users\contr\data\hash\clip_01.ass");
        let graph = build_filter_complex(
            ExportTemplate::SplitFacecam,
            Some(FacecamRegion {
                x: 0.70,
                y: 0.05,
                width: 0.28,
                height: 0.30,
            }),
            None,
            Some(ass),
        );
        assert!(graph.contains("vstack=inputs=2"));
        assert!(graph.contains(r"ass=filename='C\:/Users/contr/data/hash/clip_01.ass'[vout]"));
    }

    #[test]
    fn builds_blurred_background_split_blurred_capcut_floating_and_full_16x9_filters() {
        let blur = build_filter_complex(ExportTemplate::BlurredBackground, None, None, None);
        assert!(blur.contains("boxblur=20:5"));
        assert!(blur.contains("overlay=(W-w)/2:(H-h)/2[vout]"));

        let split_blur =
            build_filter_complex(ExportTemplate::SplitFacecamBlurred, None, None, None);
        assert!(split_blur.contains("split=3[src_cam][src_bg][src_fg]"));
        assert!(split_blur.contains("boxblur=22:5[bot_blur]"));
        assert!(split_blur.contains("vstack=inputs=2[vout]"));

        let capcut = build_filter_complex(ExportTemplate::CapcutFloatingCam, None, None, None);
        assert!(capcut.contains("boxblur=28:6[bg]"));
        assert!(capcut.contains("drawbox="));
        assert!(capcut.contains("[base][cam]overlay="));
        assert!(capcut.ends_with("[vout]"));

        let full = build_filter_complex(ExportTemplate::Full16x9, None, None, None);
        assert!(full.contains("scale=1920:1080"));
        assert!(full.ends_with("[vout]"));
    }

    #[test]
    fn builds_amf_ffmpeg_args_for_all_encoders() {
        let clip = sample_clip();
        let vod = Path::new(r"C:\VODs\zombies.mkv");
        let ass = Path::new(r"C:\data\abc\clip_01.ass");
        let out = Path::new(r"C:\Exports\clip_01.mp4");

        for (enc, expected) in [
            (VideoEncoder::H264Amf, "h264_amf"),
            (VideoEncoder::HevcAmf, "hevc_amf"),
            (VideoEncoder::Av1Amf, "av1_amf"),
        ] {
            let cfg = sample_config(ExportTemplate::SplitFacecam, enc);
            let args = build_export_ffmpeg_args(vod, &clip, &cfg, Some(ass), Some(1), out).unwrap();
            assert!(args.windows(2).any(|w| w == ["-c:v", expected]));
            assert!(args.windows(2).any(|w| w == ["-progress", "pipe:1"]));
            assert!(args.contains(&"-nostats".to_string()));
            assert!(args.windows(2).any(|w| w == ["-map", "0:1"]));
            assert!(args.windows(2).any(|w| w == ["-movflags", "+faststart"]));
        }
    }

    #[test]
    fn parses_ffmpeg_progress_pipe_lines() {
        let mut acc = ProgressAccumulator::default();
        assert!(acc.feed_line("out_time_us=17500000", "clip_01", 35_000).is_none());
        assert!(acc.feed_line("speed=4.2x", "clip_01", 35_000).is_none());

        let mid = acc
            .feed_line("progress=continue", "clip_01", 35_000)
            .expect("expected progress event");
        assert_eq!(mid.out_time_ms, 17_500);
        assert!((mid.percent - 50.0).abs() < 0.1);
        assert_eq!(mid.speed.as_deref(), Some("4.2x"));
        assert!(!mid.finished);

        let end = acc
            .feed_line("progress=end", "clip_01", 35_000)
            .expect("expected end event");
        assert_eq!(end.percent, 100.0);
        assert!(end.finished);
    }
}
