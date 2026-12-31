use crate::ai_provider::{
    default_local_provider, default_providers_config_path, delete_provider, find_provider,
    load_ai_providers, load_usage_report, save_usage_report, test_external_provider,
    upsert_provider, LOCAL_PROVIDER_ID,
};
use crate::editor::{export_clip, FfmpegProgress};
use crate::hash::cache_dir_for_hash;
use crate::ingest::{extract_wav_16k_mono, probe_vod};
use crate::jobs::{JobManager, JobState, JobStatusEvent};
use crate::models::{
    AiProviderConfig, AiProviderKind, AiProviderPublic, ExportConfig, ProviderTestResult,
    ResolvedClip, SignalsReport, TokenUsageReport, TranscriptSegment, VideoEncoder, VodMetadata,
};
use crate::preview::{extract_vod_frame, remux_preview_segment, PreviewServer};
use crate::ranker::{
    enhance_subtitles_with_provider, load_clips_cache, plan_long_video_with_provider,
    rank_clips_with_provider_streaming, LlamaServerConfig, MapReduceConfig,
    SubtitleEnhancementResponse,
};
use crate::signals::{build_signals_report, SignalsConfig};
use crate::subtitles::{write_ass_file, SubtitleConfig};
use crate::timeline::{
    compile_long_video_timeline, export_long_video_mp4, generate_cmx3600_edl,
    load_long_video_plan_cache, save_long_video_plan_cache, ChannelProfile, LongVideoPlan,
    LongVideoSettings, ResolvedLongChapter,
};
use crate::transcribe::{
    align_clip_subtitles_dtw, load_transcript_cache, transcribe_with_cache_streaming,
    TranscribeConfig,
};
use serde::{Deserialize, Serialize};
use std::path::{Path, PathBuf};
use tauri::{AppHandle, Emitter, State};
use uuid::Uuid;

pub struct AppState {
    pub jobs: JobManager,
    pub preview_server: PreviewServer,
    pub data_root: PathBuf,
    pub profiles_root: PathBuf,
    pub providers_config_path: PathBuf,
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
    #[serde(default)]
    pub selected_provider_id: Option<String>,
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
    pub usage: TokenUsageReport,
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
    #[serde(default)]
    pub whisper_bin: Option<PathBuf>,
    #[serde(default)]
    pub whisper_model: Option<PathBuf>,
    #[serde(default)]
    pub language: Option<String>,
    #[serde(default)]
    pub selected_provider_id: Option<String>,
    #[serde(default)]
    pub apply_ai_subtitle_polish: bool,
    #[serde(default)]
    pub llama_server_bin: Option<PathBuf>,
    #[serde(default)]
    pub llama_model: Option<PathBuf>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ExportClipsResult {
    pub job_id: String,
    pub exported_files: Vec<PathBuf>,
    pub usage: Option<TokenUsageReport>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct CachedVodSummary {
    pub hash: String,
    pub metadata: VodMetadata,
    pub clip_count: usize,
    pub clips: Vec<ResolvedClip>,
    pub segments: Vec<TranscriptSegment>,
    pub usage: Option<TokenUsageReport>,
    pub long_video_plan: Option<LongVideoPlan>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct PipelineLogEvent {
    pub stage: String,
    pub message: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ExportBatchProgressEvent {
    pub job_id: String,
    pub clip_index: usize,
    pub total_clips: usize,
    pub clip_id: String,
    pub clip_percent: f32,
    pub overall_percent: f32,
    pub speed: Option<String>,
    pub eta_seconds: Option<f64>,
    pub finished: bool,
}

fn emit_job_status(
    app: &AppHandle,
    job_id: Uuid,
    state: JobState,
    stage: &str,
    progress_percent: f32,
    message: impl Into<String>,
) {
    let msg = message.into();
    let payload = JobStatusEvent {
        job_id: job_id.to_string(),
        state,
        stage: stage.to_string(),
        progress_percent,
        message: msg.clone(),
    };
    let _ = app.emit("job-status", payload);
}

fn emit_log(app: &AppHandle, stage: &str, message: impl Into<String>) {
    let _ = app.emit(
        "pipeline-log",
        PipelineLogEvent {
            stage: stage.to_string(),
            message: message.into(),
        },
    );
}

fn validate_required_paths(tools: &ToolPaths, needs_local_llm: bool) -> Result<(), String> {
    let mut checks: Vec<(&str, &PathBuf)> = vec![
        ("Binario whisper-cli", &tools.whisper_bin),
        ("Modelo Whisper GGML", &tools.whisper_model),
    ];
    if needs_local_llm {
        checks.push(("Binario llama-server", &tools.llama_server_bin));
        checks.push(("Modelo LLM GGUF", &tools.llama_model));
    }
    for (label, path) in checks {
        if !path.exists() {
            return Err(format!(
                "No se encontró {label} en `{}`. Verifica la ruta en 'Motores Locales'.",
                path.display()
            ));
        }
    }
    if let Some(vad) = &tools.vad_model {
        if !vad.exists() {
            return Err(format!(
                "No se encontró el modelo Silero VAD en `{}`.",
                vad.display()
            ));
        }
    }
    Ok(())
}

/// Parses FFmpeg speed strings like `"6.42x"` into a numeric multiplier.
fn parse_ffmpeg_speed(speed: Option<&str>) -> Option<f64> {
    let raw = speed?.trim().trim_end_matches('x');
    let v = raw.parse::<f64>().ok()?;
    if v > 0.01 { Some(v) } else { None }
}

#[tauri::command]
pub async fn analyze_vod(
    app: AppHandle,
    state: State<'_, AppState>,
    req: AnalyzeVodRequest,
) -> Result<AnalyzeVodResult, String> {
    let provider_id = req
        .selected_provider_id
        .as_deref()
        .filter(|s| !s.trim().is_empty())
        .unwrap_or(LOCAL_PROVIDER_ID);
    let provider = find_provider(&state.providers_config_path, provider_id)
        .map_err(|e| e.to_string())?;
    validate_required_paths(&req.tools, provider.kind == AiProviderKind::LocalVulkan)?;

    let (job_id, cancel_rx) = state.jobs.create_job().await;
    let _gpu_permit = state.jobs.acquire_gpu_slot().await;
    state.jobs.set_state(job_id, JobState::Running).await;

    emit_log(
        &app,
        "ingest",
        format!(
            "Iniciando análisis de {} · proveedor IA: {} ({})",
            req.vod_path.display(),
            provider.name,
            provider.model
        ),
    );
    emit_job_status(
        &app,
        job_id,
        JobState::Running,
        "ingest",
        4.0,
        "Analizando pistas OBS y calculando huella BLAKE3...",
    );

    let ffprobe_bin = req.tools.ffprobe_bin.clone();
    let vod_path = req.vod_path.clone();
    let metadata = tokio::task::spawn_blocking(move || probe_vod(&ffprobe_bin, &vod_path))
        .await
        .map_err(|e| e.to_string())?
        .map_err(|e| e.to_string())?;

    emit_log(
        &app,
        "ingest",
        format!(
            "VOD {}x{} · {:.0} fps · {:.1} min · {} pista(s) audio · hash {}",
            metadata.width,
            metadata.height,
            metadata.fps,
            metadata.duration_sec / 60.0,
            metadata.audio_tracks.len(),
            &metadata.hash[..12]
        ),
    );

    let cache_dir = cache_dir_for_hash(&state.data_root, &metadata.hash);
    tokio::fs::create_dir_all(&cache_dir)
        .await
        .map_err(|e| e.to_string())?;

    let meta_path = cache_dir.join("metadata.json");
    let meta_json = serde_json::to_string_pretty(&metadata).map_err(|e| e.to_string())?;
    tokio::fs::write(&meta_path, meta_json)
        .await
        .map_err(|e| e.to_string())?;

    if *cancel_rx.borrow() {
        state.jobs.set_state(job_id, JobState::Cancelled).await;
        return Err("Trabajo cancelado por el usuario".to_string());
    }

    // Stage 1b: Extract WAV 16 kHz mono and compute RMS/silences.
    emit_job_status(
        &app,
        job_id,
        JobState::Running,
        "audio",
        12.0,
        "Extrayendo audio WAV 16 kHz mono (FFmpeg)...",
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
        emit_log(&app, "audio", format!("Audio extraído de pista 0:{mic_stream} -> mic_16k.wav"));
    } else {
        emit_log(&app, "audio", "Reutilizando mic_16k.wav en caché local.");
    }

    emit_job_status(
        &app,
        job_id,
        JobState::Running,
        "audio",
        20.0,
        "Calculando picos RMS y silencios en Rust puro...",
    );

    let signals_path = cache_dir.join("signals.json");
    let signals = if !req.force_rerun && signals_path.exists() {
        let raw = tokio::fs::read_to_string(&signals_path)
            .await
            .map_err(|e| e.to_string())?;
        emit_log(&app, "audio", "Señales RMS/silencios cargadas desde caché local.");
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
        emit_log(
            &app,
            "audio",
            format!(
                "Señales listas: {} ventanas RMS, {} silencios largos (>1.5s).",
                report.peaks.len(),
                report.silences.len()
            ),
        );
        report
    };

    if *cancel_rx.borrow() {
        state.jobs.set_state(job_id, JobState::Cancelled).await;
        return Err("Trabajo cancelado por el usuario".to_string());
    }

    // Stage 2: Whisper Vulkan transcription with REAL streaming progress (25% -> 68%).
    emit_job_status(
        &app,
        job_id,
        JobState::Running,
        "transcribe",
        25.0,
        "Iniciando Silero VAD + whisper-cli (Vulkan GPU)...",
    );

    let mut t_cfg = TranscribeConfig::new(req.tools.whisper_bin.clone(), req.tools.whisper_model.clone());
    t_cfg.vad_model_path = req.tools.vad_model.clone();
    t_cfg.language = if req.language.trim().is_empty() {
        "es".to_string()
    } else {
        req.language.clone()
    };

    let app_for_stt = app.clone();
    let segments = transcribe_with_cache_streaming(
        &t_cfg,
        &mic_wav,
        &cache_dir,
        req.force_rerun,
        Some(cancel_rx.clone()),
        move |ev| {
            emit_log(&app_for_stt, "transcribe", &ev.log_line);
            if let Some(w_pct) = ev.percent {
                let mapped = 25.0 + (w_pct / 100.0) * 43.0; // 25%..68%
                emit_job_status(
                    &app_for_stt,
                    job_id,
                    JobState::Running,
                    "transcribe",
                    mapped,
                    format!("Transcribiendo voz con Whisper Vulkan · {w_pct:.0}%"),
                );
            }
        },
    )
    .await
    .map_err(|e| e.to_string())?;

    emit_log(
        &app,
        "transcribe",
        format!("Transcripción completada: {} segmentos numerados (#1..#{}).", segments.len(), segments.len()),
    );

    if *cancel_rx.borrow() {
        state.jobs.set_state(job_id, JobState::Cancelled).await;
        return Err("Trabajo cancelado por el usuario".to_string());
    }

    // Stage 3: Map-Reduce Viral Selection via chosen AI provider (Local Vulkan or external API), 68% -> 99%.
    emit_job_status(
        &app,
        job_id,
        JobState::Running,
        "rank",
        68.0,
        format!("Seleccionando clips (30–90 s) con {}...", provider.name),
    );

    let llama_cfg = LlamaServerConfig::new(req.tools.llama_server_bin, req.tools.llama_model);
    let vod_duration_ms = (metadata.duration_sec.max(0.0) * 1000.0).round() as u64;
    let app_for_rank = app.clone();
    let (clips, usage) = rank_clips_with_provider_streaming(
        &provider,
        &llama_cfg,
        &MapReduceConfig::default(),
        &metadata.hash,
        &segments,
        &signals.peaks,
        &signals.silences,
        vod_duration_ms,
        &cache_dir,
        req.force_rerun,
        Some(cancel_rx.clone()),
        move |ev| {
            emit_log(&app_for_rank, "rank", &ev.message);
            let mapped = 68.0 + (ev.percent / 100.0) * 30.0; // 68%..98%
            emit_job_status(
                &app_for_rank,
                job_id,
                JobState::Running,
                "rank",
                mapped,
                ev.message,
            );
        },
    )
    .await
    .map_err(|e| e.to_string())?;

    let _ = app.emit("token-usage-updated", usage.clone());
    state.jobs.set_state(job_id, JobState::Completed).await;
    emit_log(
        &app,
        "done",
        format!(
            "Pipeline finalizado: {} clips (30–90 s) · {} tokens consumidos ({} in / {} out).",
            clips.len(),
            usage.total.total_tokens,
            usage.total.input_tokens,
            usage.total.output_tokens
        ),
    );
    emit_job_status(
        &app,
        job_id,
        JobState::Completed,
        "done",
        100.0,
        format!(
            "Análisis completado: {} clips (30–90 s) · {} tokens.",
            clips.len(),
            usage.total.total_tokens
        ),
    );

    Ok(AnalyzeVodResult {
        job_id: job_id.to_string(),
        metadata,
        signals,
        segments,
        clips,
        cache_dir,
        usage,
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
    let defaults = ToolPaths::default();
    let whisper_bin = req.whisper_bin.unwrap_or(defaults.whisper_bin);
    let whisper_model = req.whisper_model.unwrap_or(defaults.whisper_model);
    let llama_server_bin = req.llama_server_bin.unwrap_or(defaults.llama_server_bin);
    let llama_model = req.llama_model.unwrap_or(defaults.llama_model);
    let language = req.language.unwrap_or_else(|| "es".to_string());
    let cache_dir = cache_dir_for_hash(&state.data_root, &req.vod_hash);
    let subs_dir = cache_dir.join("subtitles");
    let mut usage_opt = load_usage_report(&cache_dir);
    let chosen_provider = if req.apply_ai_subtitle_polish && req.config.burn_subtitles {
        let pid = req
            .selected_provider_id
            .as_deref()
            .filter(|s| !s.trim().is_empty())
            .unwrap_or(LOCAL_PROVIDER_ID);
        Some(find_provider(&state.providers_config_path, pid).map_err(|e| e.to_string())?)
    } else {
        None
    };
    let mut exported_files = Vec::new();
    let total = req.clips.len().max(1);

    let total_batch_ms: u64 = req
        .clips
        .iter()
        .map(|c| c.end_ms.saturating_sub(c.start_ms))
        .sum::<u64>()
        .max(1);
    let mut completed_ms: u64 = 0;

    emit_log(
        &app,
        "export",
        format!(
            "Iniciando exportación por lotes de {} clip(s) con {}...",
            req.clips.len(),
            req.config.encoder.ffmpeg_name()
        ),
    );

    for (idx, clip) in req.clips.iter().enumerate() {
        if *cancel_rx.borrow() {
            state.jobs.set_state(job_id, JobState::Cancelled).await;
            emit_job_status(&app, job_id, JobState::Cancelled, "export", 0.0, "Exportación cancelada.");
            return Err("Exportación cancelada por el usuario".to_string());
        }

        let clip_dur_ms = clip.end_ms.saturating_sub(clip.start_ms);
        let base_overall_pct = (completed_ms as f64 / total_batch_ms as f64 * 100.0) as f32;
        emit_job_status(
            &app,
            job_id,
            JobState::Running,
            "export",
            base_overall_pct,
            format!("Editando y exportando {} ({}/{})...", clip.candidate.id, idx + 1, total),
        );

        let ass_path = if req.config.burn_subtitles {
            let p = subs_dir.join(format!("{}.ass", clip.candidate.id));
            let sub_cfg = SubtitleConfig::from_preset(req.config.subtitle_preset)
                .with_emphasis_words(req.config.emphasis_words.clone());

            // Frame-accurate clip-local DTW alignment (eliminates multi-hour VAD drift
            // so every spoken word lights up in sync with the streamer's voice).
            let dtw_aligned = if whisper_bin.exists() && whisper_model.exists() {
                emit_log(
                    &app,
                    "subtitles",
                    format!(
                        "Sincronizando voz palabra a palabra (Whisper DTW Vulkan) para {}...",
                        clip.candidate.id
                    ),
                );
                match align_clip_subtitles_dtw(
                    &ffmpeg_bin,
                    &whisper_bin,
                    &whisper_model,
                    &req.vod_path,
                    req.audio_stream_index,
                    clip.start_ms,
                    clip.end_ms,
                    &language,
                    &subs_dir,
                    &clip.candidate.id,
                )
                .await
                {
                    Ok(segs) if !segs.is_empty() => {
                        let word_count: usize = segs.iter().map(|s| s.words.len()).sum();
                        emit_log(
                            &app,
                            "subtitles",
                            format!(
                                "DTW listo para {}: {} palabras sincronizadas al milisegundo.",
                                clip.candidate.id, word_count
                            ),
                        );
                        Some(segs)
                    }
                    Ok(_) => None,
                    Err(err) => {
                        emit_log(
                            &app,
                            "subtitles",
                            format!("Aviso DTW ({err}); usando transcripción en caché."),
                        );
                        None
                    }
                }
            } else {
                None
            };

            if let Some(aligned_segs) = dtw_aligned {
                let mut final_segs = aligned_segs;
                let mut final_cfg = sub_cfg.clone();

                // Optional AI subtitle polish pass using the user's selected provider (Local or External API).
                if let Some(ref ai_prov) = chosen_provider {
                    emit_log(
                        &app,
                        "subtitles-ai",
                        format!(
                            "Puliendo subtítulos de {} con {} ({})...",
                            clip.candidate.id, ai_prov.name, ai_prov.model
                        ),
                    );
                    let llama_cfg =
                        LlamaServerConfig::new(llama_server_bin.clone(), llama_model.clone());
                    match enhance_subtitles_with_provider(ai_prov, &llama_cfg, &final_segs).await {
                        Ok((enhanced, step_usage)) => {
                            let report = usage_opt.get_or_insert_with(|| {
                                TokenUsageReport::new(req.vod_hash.clone(), ai_prov)
                            });
                            report.record_stage("subtitles_ai", step_usage, ai_prov, true);
                            let _ = save_usage_report(&cache_dir, report);
                            let _ = app.emit("token-usage-updated", report.clone());

                            if !enhanced.emphasis_words.is_empty() {
                                let mut merged = final_cfg.emphasis_words.clone();
                                for w in enhanced.emphasis_words {
                                    if !merged.iter().any(|m| m.eq_ignore_ascii_case(&w)) {
                                        merged.push(w);
                                    }
                                }
                                final_cfg = final_cfg.with_emphasis_words(merged);
                            }
                            if !enhanced.corrected_segments.is_empty() {
                                let patch_map: std::collections::HashMap<u32, String> = enhanced
                                    .corrected_segments
                                    .into_iter()
                                    .map(|patch| (patch.id, patch.text))
                                    .collect();
                                for seg in &mut final_segs {
                                    if let Some(new_text) = patch_map.get(&seg.id) {
                                        seg.text = new_text.clone();
                                        seg.words.clear();
                                    }
                                }
                            }
                        }
                        Err(err) => {
                            emit_log(
                                &app,
                                "subtitles-ai",
                                format!("Aviso pulido IA ({err}); usando texto DTW original."),
                            );
                        }
                    }
                }

                write_ass_file(&p, &final_segs, 0, clip_dur_ms, &final_cfg, None)
                    .map_err(|e| e.to_string())?;
            } else {
                write_ass_file(
                    &p,
                    &req.segments,
                    clip.start_ms,
                    clip.end_ms,
                    &sub_cfg,
                    None,
                )
                .map_err(|e| e.to_string())?;
            }
            Some(p)
        } else {
            None
        };

        let app_clone = app.clone();
        let job_id_str = job_id.to_string();
        let done_before = completed_ms;
        let out_file = export_clip(
            &ffmpeg_bin,
            &req.vod_path,
            clip,
            &req.config,
            ass_path.as_deref(),
            req.audio_stream_index,
            Some(cancel_rx.clone()),
            move |progress: FfmpegProgress| {
                let processed_total_ms = done_before.saturating_add(progress.out_time_ms.min(clip_dur_ms));
                let overall_percent =
                    ((processed_total_ms as f64 / total_batch_ms as f64) * 100.0).clamp(0.0, 100.0) as f32;
                let remaining_video_sec = total_batch_ms.saturating_sub(processed_total_ms) as f64 / 1000.0;
                let eta_seconds = parse_ffmpeg_speed(progress.speed.as_deref())
                    .map(|spd| remaining_video_sec / spd);

                let _ = app_clone.emit("ffmpeg-progress", progress.clone());
                let _ = app_clone.emit(
                    "export-batch-progress",
                    ExportBatchProgressEvent {
                        job_id: job_id_str.clone(),
                        clip_index: idx + 1,
                        total_clips: total,
                        clip_id: progress.clip_id,
                        clip_percent: progress.percent,
                        overall_percent,
                        speed: progress.speed,
                        eta_seconds,
                        finished: false,
                    },
                );
            },
        )
        .await
        .map_err(|e| e.to_string())?;

        completed_ms = completed_ms.saturating_add(clip_dur_ms);
        emit_log(&app, "export", format!("Exportado: {}", out_file.display()));
        exported_files.push(out_file);
    }

    let _ = app.emit(
        "export-batch-progress",
        ExportBatchProgressEvent {
            job_id: job_id.to_string(),
            clip_index: total,
            total_clips: total,
            clip_id: "completado".to_string(),
            clip_percent: 100.0,
            overall_percent: 100.0,
            speed: None,
            eta_seconds: Some(0.0),
            finished: true,
        },
    );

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
        usage: usage_opt,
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
        let usage = load_usage_report(&dir);
        let long_video_plan = load_long_video_plan_cache(&dir);

        results.push(CachedVodSummary {
            hash: metadata.hash.clone(),
            clip_count: clips.len(),
            metadata,
            clips,
            segments,
            usage,
            long_video_plan,
        });
    }

    Ok(results)
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct InspectVodResult {
    pub metadata: VodMetadata,
    pub frame_url: String,
    pub frame_time_sec: f64,
}

/// Quickly probes a VOD and extracts an initial JPEG frame BEFORE full AI analysis
/// so the user can visually position their facecam crop and 9:16 layout immediately.
#[tauri::command]
pub async fn inspect_vod(
    state: State<'_, AppState>,
    vod_path: PathBuf,
    time_sec: Option<f64>,
    ffprobe_bin: Option<PathBuf>,
    ffmpeg_bin: Option<PathBuf>,
) -> Result<InspectVodResult, String> {
    let probe_bin = ffprobe_bin.unwrap_or_else(|| PathBuf::from("ffprobe"));
    let ff_bin = ffmpeg_bin.unwrap_or_else(|| PathBuf::from("ffmpeg"));
    let vod_clone = vod_path.clone();

    let metadata = tokio::task::spawn_blocking(move || probe_vod(&probe_bin, &vod_clone))
        .await
        .map_err(|e| e.to_string())?
        .map_err(|e| e.to_string())?;

    let target_sec = time_sec.unwrap_or_else(|| {
        if metadata.duration_sec > 30.0 {
            (metadata.duration_sec * 0.10).min(120.0)
        } else {
            metadata.duration_sec * 0.25
        }
    });

    let cache_dir = cache_dir_for_hash(&state.data_root, &metadata.hash);
    let jpg_path = extract_vod_frame(&ff_bin, &vod_path, target_sec, &cache_dir)
        .await
        .map_err(|e| e.to_string())?;

    let sec_key = (target_sec.max(0.0) * 10.0).round() as u64;
    let key = format!("{}_frame_{sec_key}.jpg", metadata.hash);
    let frame_url = state.preview_server.register_file(key, jpg_path).await;

    Ok(InspectVodResult {
        metadata,
        frame_url,
        frame_time_sec: target_sec,
    })
}

/// Extracts a JPEG frame at any scrubbed second so the user can locate a frame with clear facecam.
#[tauri::command]
pub async fn extract_preview_frame(
    state: State<'_, AppState>,
    vod_path: PathBuf,
    vod_hash: String,
    time_sec: f64,
    ffmpeg_bin: Option<PathBuf>,
) -> Result<String, String> {
    let ff_bin = ffmpeg_bin.unwrap_or_else(|| PathBuf::from("ffmpeg"));
    let cache_dir = cache_dir_for_hash(&state.data_root, &vod_hash);
    let jpg_path = extract_vod_frame(&ff_bin, &vod_path, time_sec, &cache_dir)
        .await
        .map_err(|e| e.to_string())?;

    let sec_key = (time_sec.max(0.0) * 10.0).round() as u64;
    let key = format!("{vod_hash}_frame_{sec_key}.jpg");
    let frame_url = state.preview_server.register_file(key, jpg_path).await;
    Ok(frame_url)
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct EnhanceSubtitlesRequest {
    pub segments: Vec<TranscriptSegment>,
    pub clip_start_ms: u64,
    pub clip_end_ms: u64,
    #[serde(default)]
    pub vod_hash: Option<String>,
    #[serde(default)]
    pub selected_provider_id: Option<String>,
    pub tools: ToolPaths,
}

/// Uses either local Qwen3-14B (Vulkan0) or any configured external API to polish clip captions,
/// pick viral emphasis words, recommend the best subtitle style preset, and record token usage.
#[tauri::command]
pub async fn enhance_clip_subtitles(
    app: AppHandle,
    state: State<'_, AppState>,
    req: EnhanceSubtitlesRequest,
) -> Result<SubtitleEnhancementResponse, String> {
    let provider_id = req
        .selected_provider_id
        .as_deref()
        .filter(|s| !s.trim().is_empty())
        .unwrap_or(LOCAL_PROVIDER_ID);
    let provider = find_provider(&state.providers_config_path, provider_id)
        .map_err(|e| e.to_string())?;

    let _gpu_permit = state.jobs.acquire_gpu_slot().await;
    let clip_segs: Vec<TranscriptSegment> = req
        .segments
        .into_iter()
        .filter(|s| s.end_ms > req.clip_start_ms && s.start_ms < req.clip_end_ms)
        .collect();

    emit_log(
        &app,
        "subtitles-ai",
        format!(
            "Puliendo {} segmentos con {} ({})...",
            clip_segs.len(),
            provider.name,
            provider.model
        ),
    );

    let llama_cfg = LlamaServerConfig::new(req.tools.llama_server_bin, req.tools.llama_model);
    let (enhanced, step_usage) =
        enhance_subtitles_with_provider(&provider, &llama_cfg, &clip_segs)
            .await
            .map_err(|e| e.to_string())?;

    if let Some(hash) = req.vod_hash.as_deref().filter(|h| !h.trim().is_empty()) {
        let cache_dir = cache_dir_for_hash(&state.data_root, hash);
        let mut report = load_usage_report(&cache_dir)
            .unwrap_or_else(|| TokenUsageReport::new(hash.to_string(), &provider));
        report.record_stage("subtitles_ai", step_usage, &provider, true);
        let _ = save_usage_report(&cache_dir, &report);
        let _ = app.emit("token-usage-updated", report);
    }

    emit_log(
        &app,
        "subtitles-ai",
        format!(
            "IA Subtítulos lista [{}]: {} palabras destacadas · {} tokens.",
            provider.name,
            enhanced.emphasis_words.len(),
            step_usage.total_tokens
        ),
    );

    Ok(enhanced)
}

#[tauri::command]
pub async fn list_ai_providers(
    state: State<'_, AppState>,
) -> Result<Vec<AiProviderPublic>, String> {
    let list = load_ai_providers(&state.providers_config_path).map_err(|e| e.to_string())?;
    Ok(list.iter().map(AiProviderPublic::from).collect())
}

#[tauri::command]
pub async fn save_ai_provider(
    state: State<'_, AppState>,
    provider: AiProviderConfig,
) -> Result<AiProviderPublic, String> {
    let saved = upsert_provider(&state.providers_config_path, provider).map_err(|e| e.to_string())?;
    Ok(AiProviderPublic::from(&saved))
}

#[tauri::command]
pub async fn delete_ai_provider(
    state: State<'_, AppState>,
    id: String,
) -> Result<bool, String> {
    delete_provider(&state.providers_config_path, &id).map_err(|e| e.to_string())
}

#[tauri::command]
pub async fn test_ai_provider(
    state: State<'_, AppState>,
    id: String,
) -> Result<ProviderTestResult, String> {
    let provider = find_provider(&state.providers_config_path, &id).map_err(|e| e.to_string())?;
    if provider.kind == AiProviderKind::LocalVulkan {
        let local_default = default_local_provider();
        let llama_bin = ToolPaths::default().llama_server_bin;
        if llama_bin.exists() {
            return Ok(ProviderTestResult {
                ok: true,
                latency_ms: 0,
                message: format!(
                    "Motor local listo: {} ({})",
                    local_default.name, local_default.model
                ),
                usage: None,
            });
        }
        return Ok(ProviderTestResult {
            ok: false,
            latency_ms: 0,
            message: format!("No se encontró llama-server en `{}`.", llama_bin.display()),
            usage: None,
        });
    }
    Ok(test_external_provider(&provider).await)
}

#[tauri::command]
pub async fn get_vod_usage(
    state: State<'_, AppState>,
    vod_hash: String,
) -> Result<Option<TokenUsageReport>, String> {
    let cache_dir = cache_dir_for_hash(&state.data_root, &vod_hash);
    Ok(load_usage_report(&cache_dir))
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct PlanLongVideoRequest {
    pub vod_path: PathBuf,
    pub vod_hash: String,
    pub vod_duration_sec: f64,
    pub segments: Vec<TranscriptSegment>,
    pub settings: LongVideoSettings,
    #[serde(default)]
    pub selected_provider_id: Option<String>,
    pub tools: ToolPaths,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct PlanLongVideoResult {
    pub plan: LongVideoPlan,
    pub usage: Option<TokenUsageReport>,
}

/// Uses the chosen AI provider (Local Vulkan or External API) to build a 10–20 min
/// edited YouTube narrative plan with optional silence jump-cuts and token tracking.
#[tauri::command]
pub async fn plan_long_video(
    app: AppHandle,
    state: State<'_, AppState>,
    req: PlanLongVideoRequest,
) -> Result<PlanLongVideoResult, String> {
    let provider_id = req
        .selected_provider_id
        .as_deref()
        .filter(|s| !s.trim().is_empty())
        .unwrap_or(LOCAL_PROVIDER_ID);
    let provider = find_provider(&state.providers_config_path, provider_id)
        .map_err(|e| e.to_string())?;
    let _gpu_permit = state.jobs.acquire_gpu_slot().await;

    let cache_dir = cache_dir_for_hash(&state.data_root, &req.vod_hash);
    let signals: SignalsReport = tokio::fs::read_to_string(cache_dir.join("signals.json"))
        .await
        .ok()
        .and_then(|raw| serde_json::from_str(&raw).ok())
        .unwrap_or(SignalsReport {
            rms_window_ms: 250,
            silence_threshold_db: -38.0,
            min_silence_ms: 1500,
            peaks: Vec::new(),
            silences: Vec::new(),
            markers: Vec::new(),
        });

    emit_log(
        &app,
        "long-video",
        format!(
            "Planificando vídeo largo (10–20 min) con {} ({})...",
            provider.name, provider.model
        ),
    );

    let llama_cfg = LlamaServerConfig::new(req.tools.llama_server_bin, req.tools.llama_model);
    let vod_duration_ms = (req.vod_duration_sec.max(0.0) * 1000.0).round() as u64;
    let (plan, step_usage) = plan_long_video_with_provider(
        &provider,
        &llama_cfg,
        &req.vod_path,
        &req.segments,
        &signals.peaks,
        &signals.silences,
        vod_duration_ms,
        &req.settings,
    )
    .await
    .map_err(|e| e.to_string())?;

    let _ = save_long_video_plan_cache(&cache_dir, &plan);

    let mut report = load_usage_report(&cache_dir)
        .unwrap_or_else(|| TokenUsageReport::new(req.vod_hash.clone(), &provider));
    report.record_stage("long_video_plan", step_usage, &provider, false);
    let _ = save_usage_report(&cache_dir, &report);
    let _ = app.emit("token-usage-updated", report.clone());

    emit_log(
        &app,
        "long-video",
        format!(
            "Plan listo: {} capítulos · {:.1} min editados (ahorrados {:.1} s de silencio) · {} tokens.",
            plan.chapters.len(),
            plan.edited_duration_ms as f64 / 60_000.0,
            plan.silences_removed_ms as f64 / 1000.0,
            step_usage.total_tokens
        ),
    );

    Ok(PlanLongVideoResult {
        plan,
        usage: Some(report),
    })
}

/// Deterministically recompiles an edited chapter list (toggle/reorder) with current
/// silence-trimming settings without calling any LLM (0 tokens).
#[tauri::command]
pub async fn recompile_long_video_plan(
    state: State<'_, AppState>,
    vod_path: PathBuf,
    vod_hash: String,
    video_title: String,
    video_description: String,
    chapters: Vec<ResolvedLongChapter>,
    settings: LongVideoSettings,
) -> Result<LongVideoPlan, String> {
    let cache_dir = cache_dir_for_hash(&state.data_root, &vod_hash);
    let silences = tokio::fs::read_to_string(cache_dir.join("signals.json"))
        .await
        .ok()
        .and_then(|raw| serde_json::from_str::<SignalsReport>(&raw).ok())
        .map(|s| s.silences)
        .unwrap_or_default();

    let plan = compile_long_video_timeline(
        &vod_path,
        video_title,
        video_description,
        chapters,
        &silences,
        &settings,
    );
    let _ = save_long_video_plan_cache(&cache_dir, &plan);
    Ok(plan)
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ExportLongVideoRequest {
    pub vod_path: PathBuf,
    pub vod_hash: String,
    pub plan: LongVideoPlan,
    pub output_dir: PathBuf,
    pub encoder: VideoEncoder,
    pub normalize_lufs: bool,
    pub audio_stream_index: Option<usize>,
    pub ffmpeg_bin: Option<PathBuf>,
}

/// Renders the compiled 10–20 minute `LongVideoPlan` into a single 16:9 MP4 using AMD AMF.
#[tauri::command]
pub async fn export_long_video(
    app: AppHandle,
    state: State<'_, AppState>,
    req: ExportLongVideoRequest,
) -> Result<PathBuf, String> {
    let (job_id, cancel_rx) = state.jobs.create_job().await;
    let _gpu_permit = state.jobs.acquire_gpu_slot().await;
    state.jobs.set_state(job_id, JobState::Running).await;

    let ffmpeg_bin = req.ffmpeg_bin.unwrap_or_else(|| PathBuf::from("ffmpeg"));
    let safe_name: String = req
        .plan
        .video_title
        .chars()
        .map(|c| if c.is_ascii_alphanumeric() || c == '-' { c } else { '_' })
        .collect::<String>()
        .trim_matches('_')
        .chars()
        .take(56)
        .collect();
    let filename = if safe_name.is_empty() {
        "REshort_Long_Video.mp4".to_string()
    } else {
        format!("{safe_name}.mp4")
    };
    let output_mp4 = req.output_dir.join(filename);

    emit_job_status(
        &app,
        job_id,
        JobState::Running,
        "export",
        0.0,
        format!(
            "Renderizando vídeo largo ({} cortes) con {}...",
            req.plan.cuts_count,
            req.encoder.ffmpeg_name()
        ),
    );
    emit_log(
        &app,
        "long-video",
        format!("Exportando vídeo largo a {}", output_mp4.display()),
    );

    let app_clone = app.clone();
    let result_path = export_long_video_mp4(
        &ffmpeg_bin,
        &req.vod_path,
        &req.plan,
        req.audio_stream_index,
        req.encoder,
        req.normalize_lufs,
        &output_mp4,
        Some(cancel_rx),
        move |progress: FfmpegProgress| {
            let _ = app_clone.emit("ffmpeg-progress", progress);
        },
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
        format!("Vídeo largo exportado: {}", result_path.display()),
    );
    emit_log(
        &app,
        "long-video",
        format!("Render finalizado: {}", result_path.display()),
    );

    Ok(result_path)
}

/// Exports a CMX3600 `.edl` rough-cut file for DaVinci Resolve / Premiere / CapCut workflows.
#[tauri::command]
pub async fn export_long_video_edl(
    vod_path: PathBuf,
    plan: LongVideoPlan,
    output_dir: PathBuf,
    fps: f64,
) -> Result<PathBuf, String> {
    std::fs::create_dir_all(&output_dir).map_err(|e| e.to_string())?;
    let safe_name: String = plan
        .video_title
        .chars()
        .map(|c| if c.is_ascii_alphanumeric() || c == '-' { c } else { '_' })
        .collect::<String>()
        .trim_matches('_')
        .chars()
        .take(56)
        .collect();
    let filename = if safe_name.is_empty() {
        "REshort_Long_Video.edl".to_string()
    } else {
        format!("{safe_name}.edl")
    };
    let edl_path = output_dir.join(filename);
    let content = generate_cmx3600_edl(&plan, &vod_path, fps);
    std::fs::write(&edl_path, content).map_err(|e| e.to_string())?;
    Ok(edl_path)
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

/// Resolves default workspace root directories (`./data`, `./profiles`, `%APPDATA%/REshort/providers.json`).
pub fn resolve_app_dirs() -> (PathBuf, PathBuf, PathBuf) {
    let base = std::env::current_dir().unwrap_or_else(|_| Path::new(".").to_path_buf());
    (
        base.join("data"),
        base.join("profiles"),
        default_providers_config_path(),
    )
}
