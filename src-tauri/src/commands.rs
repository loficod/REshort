use crate::editor::{export_clip, FfmpegProgress};
use crate::hash::cache_dir_for_hash;
use crate::ingest::{extract_wav_16k_mono, probe_vod};
use crate::jobs::{JobManager, JobState, JobStatusEvent};
use crate::models::{ExportConfig, ResolvedClip, SignalsReport, TranscriptSegment, VodMetadata};
use crate::preview::{remux_preview_segment, PreviewServer};
use crate::ranker::{
    load_clips_cache, rank_clips_with_cache, LlamaServerConfig, MapReduceConfig,
};
use crate::signals::{build_signals_report, SignalsConfig};
use crate::subtitles::{write_ass_file, SubtitleConfig};
use crate::timeline::ChannelProfile;
use crate::transcribe::{load_transcript_cache, transcribe_with_cache, TranscribeConfig};
use serde::{Deserialize, Serialize};
use std::path::{Path, PathBuf};
use tauri::{AppHandle, Emitter, State};
use uuid::Uuid;

pub struct AppState {
    pub jobs: JobManager,
    pub preview_server: PreviewServer,
    pub data_root: PathBuf,
    pub profiles_root: PathBuf,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ToolPaths {
    pub ffmpeg_bin: PathBuf,
    pub ffprobe_bin: PathBuf,
    pub whisper_bin: PathBuf,
    pub whisper_model: PathBuf,
    pub vad_model: Option<PathBuf>,
    pub llama_server_bin: PathBuf,
    pub llama_model: PathBuf,
}

impl Default for ToolPaths {
    fn default() -> Self {
        Self {
            ffmpeg_bin: PathBuf::from("ffmpeg"),
            ffprobe_bin: PathBuf::from("ffprobe"),
            whisper_bin: PathBuf::from("src-tauri/binaries/whisper/whisper-cli.exe"),
            whisper_model: PathBuf::from("models/ggml-large-v3-turbo-q5_0.bin"),
            vad_model: Some(PathBuf::from("models/ggml-silero-v5.1.2.bin")),
            llama_server_bin: PathBuf::from("src-tauri/binaries/llama/llama-server.exe"),
            llama_model: PathBuf::from("models/Qwen3-14B-Q4_K_M.gguf"),
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct AnalyzeVodRequest {
    pub vod_path: PathBuf,
    pub chat_or_markers_path: Option<PathBuf>,
    pub mic_stream_override: Option<usize>,
    pub language: String,
    pub force_rerun: bool,
    pub tools: ToolPaths,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct AnalyzeVodResult {
    pub job_id: String,
    pub metadata: VodMetadata,
    pub signals: SignalsReport,
    pub segments: Vec<TranscriptSegment>,
    pub clips: Vec<ResolvedClip>,
    pub cache_dir: PathBuf,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ExportClipsRequest {
    pub vod_path: PathBuf,
    pub vod_hash: String,
    pub clips: Vec<ResolvedClip>,
    pub segments: Vec<TranscriptSegment>,
    pub config: ExportConfig,
    pub audio_stream_index: Option<usize>,
    pub ffmpeg_bin: Option<PathBuf>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ExportClipsResult {
    pub job_id: String,
    pub exported_files: Vec<PathBuf>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct CachedVodSummary {
    pub hash: String,
    pub metadata: VodMetadata,
    pub clip_count: usize,
    pub clips: Vec<ResolvedClip>,
    pub segments: Vec<TranscriptSegment>,
}

fn emit_job_status(
    app: &AppHandle,
    job_id: Uuid,
    state: JobState,
    stage: &str,
    progress_percent: f32,
    message: impl Into<String>,
) {
    let payload = JobStatusEvent {
        job_id: job_id.to_string(),
        state,
        stage: stage.to_string(),
        progress_percent,
        message: message.into(),
    };
    let _ = app.emit("job-status", payload);
}

#[tauri::command]
pub async fn analyze_vod(
    app: AppHandle,
    state: State<'_, AppState>,
    req: AnalyzeVodRequest,
) -> Result<AnalyzeVodResult, String> {
    let (job_id, cancel_rx) = state.jobs.create_job().await;
    let _gpu_permit = state.jobs.acquire_gpu_slot().await;
    state.jobs.set_state(job_id, JobState::Running).await;

    emit_job_status(
        &app,
        job_id,
        JobState::Running,
        "ingest",
        5.0,
        "Analizando pistas OBS y calculando huella BLAKE3...",
    );

    let ffprobe_bin = req.tools.ffprobe_bin.clone();
    let vod_path = req.vod_path.clone();
    let metadata = tokio::task::spawn_blocking(move || probe_vod(&ffprobe_bin, &vod_path))
        .await
        .map_err(|e| e.to_string())?
        .map_err(|e| e.to_string())?;

    let cache_dir = cache_dir_for_hash(&state.data_root, &metadata.hash);
    tokio::fs::create_dir_all(&cache_dir)
        .await
        .map_err(|e| e.to_string())?;

    // Persist metadata for cache browsing.
    let meta_path = cache_dir.join("metadata.json");
    let meta_json = serde_json::to_string_pretty(&metadata).map_err(|e| e.to_string())?;
    tokio::fs::write(&meta_path, meta_json)
        .await
        .map_err(|e| e.to_string())?;

    if *cancel_rx.borrow() {
        state.jobs.set_state(job_id, JobState::Cancelled).await;
        return Err("Trabajo cancelado por el usuario".to_string());
    }

    // Extract WAV 16 kHz mono for mic track (and signals).
    emit_job_status(
        &app,
        job_id,
        JobState::Running,
        "audio",
        18.0,
        "Extrayendo pista de audio WAV 16 kHz mono y calculando picos RMS...",
    );

    let mic_stream = req
        .mic_stream_override
        .or(metadata.mic_stream_index)
        .or(metadata.game_stream_index)
        .ok_or_else(|| "El archivo VOD no contiene pistas de audio".to_string())?;

    let mic_wav = cache_dir.join("mic_16k.wav");
    if req.force_rerun || !mic_wav.exists() {
        let ffmpeg_bin = req.tools.ffmpeg_bin.clone();
        let vod = req.vod_path.clone();
        let wav_out = mic_wav.clone();
        tokio::task::spawn_blocking(move || extract_wav_16k_mono(&ffmpeg_bin, &vod, mic_stream, &wav_out))
            .await
            .map_err(|e| e.to_string())?
            .map_err(|e| e.to_string())?;
    }

    let signals_path = cache_dir.join("signals.json");
    let signals = if !req.force_rerun && signals_path.exists() {
        let raw = tokio::fs::read_to_string(&signals_path)
            .await
            .map_err(|e| e.to_string())?;
        serde_json::from_str(&raw).map_err(|e| e.to_string())?
    } else {
        let wav_clone = mic_wav.clone();
        let markers_clone = req.chat_or_markers_path.clone();
        let report = tokio::task::spawn_blocking(move || {
            build_signals_report(
                &wav_clone,
                markers_clone.as_deref(),
                &SignalsConfig::default(),
            )
        })
        .await
        .map_err(|e| e.to_string())?
        .map_err(|e| e.to_string())?;
        let json = serde_json::to_string_pretty(&report).map_err(|e| e.to_string())?;
        tokio::fs::write(&signals_path, json)
            .await
            .map_err(|e| e.to_string())?;
        report
    };

    if *cancel_rx.borrow() {
        state.jobs.set_state(job_id, JobState::Cancelled).await;
        return Err("Trabajo cancelado por el usuario".to_string());
    }

    // Stage 2: Whisper Vulkan transcription (exits process before LLM starts).
    emit_job_status(
        &app,
        job_id,
        JobState::Running,
        "transcribe",
        42.0,
        "Transcribiendo voz con Silero VAD + whisper-cli (Vulkan)...",
    );

    let mut t_cfg = TranscribeConfig::new(req.tools.whisper_bin.clone(), req.tools.whisper_model.clone());
    t_cfg.vad_model_path = req.tools.vad_model.clone();
    t_cfg.language = if req.language.trim().is_empty() {
        "es".to_string()
    } else {
        req.language.clone()
    };

    let wav_for_stt = mic_wav.clone();
    let cache_for_stt = cache_dir.clone();
    let force_stt = req.force_rerun;
    let segments = tokio::task::spawn_blocking(move || {
        transcribe_with_cache(&t_cfg, &wav_for_stt, &cache_for_stt, force_stt)
    })
    .await
    .map_err(|e| e.to_string())?
    .map_err(|e| e.to_string())?;

    if *cancel_rx.borrow() {
        state.jobs.set_state(job_id, JobState::Cancelled).await;
        return Err("Trabajo cancelado por el usuario".to_string());
    }

    // Stage 3: Map-Reduce Viral Selection via llama-server (Vulkan), then stop server.
    emit_job_status(
        &app,
        job_id,
        JobState::Running,
        "rank",
        72.0,
        "Seleccionando clips virales con llama-server (Vulkan Map-Reduce)...",
    );

    let llama_cfg = LlamaServerConfig::new(req.tools.llama_server_bin, req.tools.llama_model);
    let vod_duration_ms = (metadata.duration_sec.max(0.0) * 1000.0).round() as u64;
    let clips = rank_clips_with_cache(
        &llama_cfg,
        &MapReduceConfig::default(),
        &segments,
        &signals.peaks,
        &signals.silences,
        vod_duration_ms,
        &cache_dir,
        req.force_rerun,
    )
    .await
    .map_err(|e| e.to_string())?;

    state.jobs.set_state(job_id, JobState::Completed).await;
    emit_job_status(
        &app,
        job_id,
        JobState::Completed,
        "done",
        100.0,
        format!("Análisis completado: {} clips virales detectados.", clips.len()),
    );

    Ok(AnalyzeVodResult {
        job_id: job_id.to_string(),
        metadata,
        signals,
        segments,
        clips,
        cache_dir,
    })
}

#[tauri::command]
pub async fn export_clips(
    app: AppHandle,
    state: State<'_, AppState>,
    req: ExportClipsRequest,
) -> Result<ExportClipsResult, String> {
    let (job_id, cancel_rx) = state.jobs.create_job().await;
    let _gpu_permit = state.jobs.acquire_gpu_slot().await;
    state.jobs.set_state(job_id, JobState::Running).await;

    let ffmpeg_bin = req.ffmpeg_bin.unwrap_or_else(|| PathBuf::from("ffmpeg"));
    let cache_dir = cache_dir_for_hash(&state.data_root, &req.vod_hash);
    let subs_dir = cache_dir.join("subtitles");
    let mut exported_files = Vec::new();
    let total = req.clips.len().max(1);

    for (idx, clip) in req.clips.iter().enumerate() {
        if *cancel_rx.borrow() {
            state.jobs.set_state(job_id, JobState::Cancelled).await;
            emit_job_status(&app, job_id, JobState::Cancelled, "export", 0.0, "Exportación cancelada.");
            return Err("Exportación cancelada por el usuario".to_string());
        }

        let overall_pct = (idx as f32 / total as f32) * 100.0;
        emit_job_status(
            &app,
            job_id,
            JobState::Running,
            "export",
            overall_pct,
            format!("Exportando {} ({}/{})...", clip.candidate.id, idx + 1, total),
        );

        let ass_path = if req.config.burn_subtitles {
            let p = subs_dir.join(format!("{}.ass", clip.candidate.id));
            write_ass_file(
                &p,
                &req.segments,
                clip.start_ms,
                clip.end_ms,
                &SubtitleConfig::default(),
                None,
            )
            .map_err(|e| e.to_string())?;
            Some(p)
        } else {
            None
        };

        let app_clone = app.clone();
        let out_file = export_clip(
            &ffmpeg_bin,
            &req.vod_path,
            clip,
            &req.config,
            ass_path.as_deref(),
            req.audio_stream_index,
            Some(cancel_rx.clone()),
            move |progress: FfmpegProgress| {
                let _ = app_clone.emit("ffmpeg-progress", progress);
            },
        )
        .await
        .map_err(|e| e.to_string())?;

        exported_files.push(out_file);
    }

    state.jobs.set_state(job_id, JobState::Completed).await;
    emit_job_status(
        &app,
        job_id,
        JobState::Completed,
        "done",
        100.0,
        format!("{} clips exportados con AMD AMF.", exported_files.len()),
    );

    Ok(ExportClipsResult {
        job_id: job_id.to_string(),
        exported_files,
    })
}

#[tauri::command]
pub async fn cancel_job(state: State<'_, AppState>, job_id: String) -> Result<bool, String> {
    let uuid = Uuid::parse_str(&job_id).map_err(|e| format!("UUID inválido: {e}"))?;
    Ok(state.jobs.cancel_job(uuid).await)
}

#[tauri::command]
pub async fn get_cache(state: State<'_, AppState>) -> Result<Vec<CachedVodSummary>, String> {
    let mut results = Vec::new();
    if !state.data_root.exists() {
        return Ok(results);
    }

    let entries = std::fs::read_dir(&state.data_root).map_err(|e| e.to_string())?;
    for entry in entries.flatten() {
        let dir = entry.path();
        if !dir.is_dir() {
            continue;
        }
        let meta_path = dir.join("metadata.json");
        if !meta_path.exists() {
            continue;
        }
        let Ok(meta_raw) = std::fs::read_to_string(&meta_path) else {
            continue;
        };
        let Ok(metadata) = serde_json::from_str::<VodMetadata>(&meta_raw) else {
            continue;
        };

        let clips = load_clips_cache(&dir.join("clips.json")).unwrap_or_default();
        let segments = load_transcript_cache(&dir.join("transcript.json")).unwrap_or_default();

        results.push(CachedVodSummary {
            hash: metadata.hash.clone(),
            clip_count: clips.len(),
            metadata,
            clips,
            segments,
        });
    }

    Ok(results)
}

#[tauri::command]
pub async fn prepare_preview(
    state: State<'_, AppState>,
    vod_path: PathBuf,
    vod_hash: String,
    clip_id: String,
    start_ms: u64,
    end_ms: u64,
    ffmpeg_bin: Option<PathBuf>,
) -> Result<String, String> {
    let bin = ffmpeg_bin.unwrap_or_else(|| PathBuf::from("ffmpeg"));
    let cache_dir = cache_dir_for_hash(&state.data_root, &vod_hash);
    let mp4_path = remux_preview_segment(&bin, &vod_path, start_ms, end_ms, &cache_dir, &clip_id)
        .await
        .map_err(|e| e.to_string())?;

    let key = format!("{vod_hash}_{clip_id}_{start_ms}_{end_ms}.mp4");
    let url = state.preview_server.register_file(key, mp4_path).await;
    Ok(url)
}

#[tauri::command]
pub async fn list_profiles(state: State<'_, AppState>) -> Result<Vec<ChannelProfile>, String> {
    let mut profiles = Vec::new();
    if !state.profiles_root.exists() {
        return Ok(profiles);
    }
    let entries = std::fs::read_dir(&state.profiles_root).map_err(|e| e.to_string())?;
    for entry in entries.flatten() {
        let p = entry.path();
        if p.extension().and_then(|e| e.to_str()) == Some("json") {
            if let Ok(raw) = std::fs::read_to_string(&p) {
                if let Ok(prof) = serde_json::from_str::<ChannelProfile>(&raw) {
                    profiles.push(prof);
                }
            }
        }
    }
    Ok(profiles)
}

#[tauri::command]
pub async fn save_profile(
    state: State<'_, AppState>,
    profile: ChannelProfile,
) -> Result<PathBuf, String> {
    std::fs::create_dir_all(&state.profiles_root).map_err(|e| e.to_string())?;
    let slug: String = profile
        .name
        .chars()
        .map(|c| if c.is_ascii_alphanumeric() { c.to_ascii_lowercase() } else { '_' })
        .collect();
    let filename = if slug.trim_matches('_').is_empty() {
        "obs_profile.json".to_string()
    } else {
        format!("{}.json", slug.trim_matches('_'))
    };
    let path = state.profiles_root.join(filename);
    let json = serde_json::to_string_pretty(&profile).map_err(|e| e.to_string())?;
    std::fs::write(&path, json).map_err(|e| e.to_string())?;
    Ok(path)
}

#[tauri::command]
pub async fn pick_file_dialog(title: String, extensions: Vec<String>) -> Option<PathBuf> {
    tokio::task::spawn_blocking(move || {
        let mut dialog = rfd::FileDialog::new().set_title(&title);
        if !extensions.is_empty() {
            let ext_refs: Vec<&str> = extensions.iter().map(String::as_str).collect();
            dialog = dialog.add_filter("Archivos compatibles", &ext_refs);
        }
        dialog.pick_file()
    })
    .await
    .ok()
    .flatten()
}

#[tauri::command]
pub async fn pick_folder_dialog(title: String) -> Option<PathBuf> {
    tokio::task::spawn_blocking(move || rfd::FileDialog::new().set_title(&title).pick_folder())
        .await
        .ok()
        .flatten()
}

/// Resolves default workspace root directories (`./data`, `./profiles`).
pub fn resolve_app_dirs() -> (PathBuf, PathBuf) {
    let base = std::env::current_dir().unwrap_or_else(|_| Path::new(".").to_path_buf());
    (base.join("data"), base.join("profiles"))
}
