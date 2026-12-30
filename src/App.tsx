import { invoke } from "@tauri-apps/api/core";
import { listen } from "@tauri-apps/api/event";
import {
  Camera,
  CheckCircle2,
  Circle,
  Cpu,
  Download,
  Film,
  FolderOpen,
  History,
  LayoutPanelTop,
  Settings2,
  Sparkles,
  Subtitles,
  X,
} from "lucide-react";
import { useEffect, useMemo, useState } from "react";
import { ClipCard } from "./components/ClipCard";
import { ProfileEditor } from "./components/ProfileEditor";
import { ProgressBar } from "./components/ProgressBar";
import { ShortPreviewStage } from "./components/ShortPreviewStage";
import { SubtitleStudio } from "./components/SubtitleStudio";
import { Timeline } from "./components/Timeline";
import {
  AnalyzeVodResult,
  CachedVodSummary,
  ChannelProfile,
  ExportBatchProgressEvent,
  ExportConfig,
  ExportTemplate,
  FacecamRegion,
  FfmpegProgress,
  FloatingCamLayout,
  formatEta,
  formatSecClock,
  InspectVodResult,
  JobStatusEvent,
  PipelineLogEvent,
  ResolvedClip,
  SubtitleEnhancementResponse,
  SubtitleStylePreset,
  ToolPaths,
  TranscriptSegment,
  VideoEncoder,
  VodMetadata,
} from "./types";

const isTauriEnv = () =>
  typeof window !== "undefined" && "__TAURI_INTERNALS__" in window;

const DEFAULT_FACECAM: FacecamRegion = {
  x: 0.72,
  y: 0.04,
  width: 0.26,
  height: 0.3,
};

const DEFAULT_TOOLS: ToolPaths = {
  ffmpeg_bin: "ffmpeg",
  ffprobe_bin: "ffprobe",
  whisper_bin: "src-tauri/binaries/whisper/whisper-cli.exe",
  whisper_model: "models/ggml-large-v3-turbo-q5_0.bin",
  vad_model: "models/ggml-silero-v5.1.2.bin",
  llama_server_bin: "src-tauri/binaries/llama/llama-server.exe",
  llama_model: "models/Qwen3-14B-Q4_K_M.gguf",
};

type WorkspaceTab = "framing" | "clips" | "export";

const DEFAULT_FLOATING_LAYOUT: FloatingCamLayout = {
  gameplay_height_ratio: 0.65,
  cam_width_ratio: 0.58,
  cam_y_ratio: 0.195,
};

const LAYOUT_OPTIONS: Array<{
  id: ExportTemplate;
  title: string;
  desc: string;
  badge: string;
}> = [
  {
    id: "capcut_floating_cam",
    title: "Tu Estilo CapCut (Cámara Flotante)",
    desc: "Cámara centrada flotando con sombra, juego más amplio abajo y duplicado difuminado arriba",
    badge: "9:16 PRO",
  },
  {
    id: "split_facecam_blurred",
    title: "Cámara Arriba + Juego Difuminado",
    desc: "Tu cámara fija en el tercio superior y juego 16:9 completo abajo con bordes difuminados",
    badge: "9:16",
  },
  {
    id: "split_facecam",
    title: "Cámara Arriba + Juego Zoom",
    desc: "Tu cámara arriba y el gameplay llenando todo el espacio inferior",
    badge: "9:16",
  },
  {
    id: "blurred_background",
    title: "Clip en Medio + Difuminado",
    desc: "Sin recorte de cámara: clip completo al centro con fondo difuminado",
    badge: "9:16",
  },
  {
    id: "full16x9",
    title: "Horizontal Clásico",
    desc: "Formato 16:9 completo para YouTube o CapCut",
    badge: "16:9",
  },
];

export default function App() {
  const [activeTab, setActiveTab] = useState<WorkspaceTab>("framing");
  const [vodPath, setVodPath] = useState("");
  const [chatPath, setChatPath] = useState("");
  const [language, setLanguage] = useState("es");
  const [outputDir, setOutputDir] = useState("exports");
  const [tools, setTools] = useState<ToolPaths>(DEFAULT_TOOLS);
  const [showSettings, setShowSettings] = useState(false);

  const [metadata, setMetadata] = useState<VodMetadata | null>(null);
  const [frameUrl, setFrameUrl] = useState<string | null>(null);
  const [frameTimeSec, setFrameTimeSec] = useState<number>(0);
  const [loadingFrame, setLoadingFrame] = useState(false);

  const [segments, setSegments] = useState<TranscriptSegment[]>([]);
  const [clips, setClips] = useState<ResolvedClip[]>([]);
  const [cachedVods, setCachedVods] = useState<CachedVodSummary[]>([]);
  const [profiles, setProfiles] = useState<ChannelProfile[]>([]);

  const [activeClipId, setActiveClipId] = useState<string | null>(null);
  const [selectedIds, setSelectedIds] = useState<Record<string, boolean>>({});
  const [previewVideoUrl, setPreviewVideoUrl] = useState<string | null>(null);

  const [template, setTemplate] = useState<ExportTemplate>("capcut_floating_cam");
  const [floatingLayout, setFloatingLayout] = useState<FloatingCamLayout>(
    DEFAULT_FLOATING_LAYOUT
  );
  const [encoder, setEncoder] = useState<VideoEncoder>("h264_amf");
  const [burnSubtitles, setBurnSubtitles] = useState(true);
  const [subtitlePreset, setSubtitlePreset] = useState<SubtitleStylePreset>("hormozi_pop");
  const [emphasisWords, setEmphasisWords] = useState<string[]>([
    "NO",
    "CLUTCH",
    "LOCURA",
    "CUIDADO",
  ]);
  const [aiSubReason, setAiSubReason] = useState<string | null>(null);
  const [aiSubBusy, setAiSubBusy] = useState(false);
  const [facecam, setFacecam] = useState<FacecamRegion>(DEFAULT_FACECAM);

  const [busy, setBusy] = useState(false);
  const [exporting, setExporting] = useState(false);
  const [errorMsg, setErrorMsg] = useState<string | null>(null);
  const [jobStatus, setJobStatus] = useState<JobStatusEvent | null>(null);
  const [ffmpegProgress, setFfmpegProgress] = useState<FfmpegProgress | null>(null);
  const [batchProgress, setBatchProgress] = useState<ExportBatchProgressEvent | null>(null);
  const [logs, setLogs] = useState<Array<{ time: string; stage: string; message: string }>>([]);
  const [showLogs, setShowLogs] = useState(false);

  useEffect(() => {
    if (!isTauriEnv()) return;

    let unlistenJob: (() => void) | undefined;
    let unlistenFfmpeg: (() => void) | undefined;
    let unlistenBatch: (() => void) | undefined;
    let unlistenLog: (() => void) | undefined;

    (async () => {
      unlistenJob = await listen<JobStatusEvent>("job-status", (e) => {
        setJobStatus(e.payload);
      });
      unlistenFfmpeg = await listen<FfmpegProgress>("ffmpeg-progress", (e) => {
        setFfmpegProgress(e.payload);
      });
      unlistenBatch = await listen<ExportBatchProgressEvent>(
        "export-batch-progress",
        (e) => {
          setBatchProgress(e.payload);
        }
      );
      unlistenLog = await listen<PipelineLogEvent>("pipeline-log", (e) => {
        const now = new Date().toLocaleTimeString("es-ES", { hour12: false });
        setLogs((prev) => [
          ...prev.slice(-149),
          { time: now, stage: e.payload.stage, message: e.payload.message },
        ]);
      });

      try {
        const [cache, profs] = await Promise.all([
          invoke<CachedVodSummary[]>("get_cache"),
          invoke<ChannelProfile[]>("list_profiles"),
        ]);
        setCachedVods(cache);
        setProfiles(profs);
      } catch {
        // First launch before ./data or ./profiles exist.
      }
    })();

    return () => {
      unlistenJob?.();
      unlistenFfmpeg?.();
      unlistenBatch?.();
      unlistenLog?.();
    };
  }, []);

  const activeClip = useMemo(
    () => clips.find((c) => c.candidate.id === activeClipId) ?? clips[0] ?? null,
    [clips, activeClipId]
  );

  const checkedCount = useMemo(
    () => clips.filter((c) => selectedIds[c.candidate.id]).length,
    [clips, selectedIds]
  );

  const inspectSelectedVod = async (path: string) => {
    if (!isTauriEnv() || !path.trim()) return;
    setLoadingFrame(true);
    setErrorMsg(null);
    setPreviewVideoUrl(null);
    try {
      const inspected = await invoke<InspectVodResult>("inspect_vod", {
        vodPath: path,
        timeSec: null,
        ffprobeBin: tools.ffprobe_bin,
        ffmpegBin: tools.ffmpeg_bin,
      });
      setMetadata(inspected.metadata);
      setFrameUrl(inspected.frame_url);
      setFrameTimeSec(inspected.frame_time_sec);
      setActiveTab("framing");
    } catch (err) {
      setErrorMsg(`No se pudo cargar vista previa del VOD: ${String(err)}`);
    } finally {
      setLoadingFrame(false);
    }
  };

  const pickVod = async () => {
    if (!isTauriEnv()) return;
    const picked = await invoke<string | null>("pick_file_dialog", {
      title: "Seleccionar VOD de OBS (MP4/MKV)",
      extensions: ["mkv", "mp4", "mov"],
    });
    if (picked) {
      setVodPath(picked);
      await inspectSelectedVod(picked);
    }
  };

  const handleScrubFrame = async (sec: number) => {
    if (!isTauriEnv() || !metadata) return;
    setLoadingFrame(true);
    try {
      const url = await invoke<string>("extract_preview_frame", {
        vodPath: metadata.source_path,
        vodHash: metadata.hash,
        timeSec: sec,
        ffmpegBin: tools.ffmpeg_bin,
      });
      setFrameUrl(url);
      setFrameTimeSec(sec);
      setPreviewVideoUrl(null);
    } catch (err) {
      setErrorMsg(`Error cargando fotograma: ${String(err)}`);
    } finally {
      setLoadingFrame(false);
    }
  };

  const pickOutputFolder = async () => {
    if (!isTauriEnv()) return;
    const picked = await invoke<string | null>("pick_folder_dialog", {
      title: "Carpeta de salida para clips MP4",
    });
    if (picked) setOutputDir(picked);
  };

  const loadFromCache = async (summary: CachedVodSummary) => {
    setVodPath(summary.metadata.source_path);
    setMetadata(summary.metadata);
    setSegments(summary.segments);
    setClips(summary.clips);
    setActiveClipId(summary.clips[0]?.candidate.id ?? null);
    const nextSel: Record<string, boolean> = {};
    for (const c of summary.clips) nextSel[c.candidate.id] = true;
    setSelectedIds(nextSel);
    setPreviewVideoUrl(null);
    setErrorMsg(null);
    setActiveTab(summary.clips.length > 0 ? "clips" : "framing");

    // Also grab a real frame so the 9:16 framing preview is live immediately
    if (isTauriEnv()) {
      const target =
        summary.clips[0] != null
          ? summary.clips[0].start_ms / 1000
          : Math.min(120, summary.metadata.duration_sec * 0.1);
      try {
        const url = await invoke<string>("extract_preview_frame", {
          vodPath: summary.metadata.source_path,
          vodHash: summary.metadata.hash,
          timeSec: target,
          ffmpegBin: tools.ffmpeg_bin,
        });
        setFrameUrl(url);
        setFrameTimeSec(target);
      } catch {
        // Non-fatal if source VOD was moved.
      }
    }
  };

  const runAnalysis = async (forceRerun = false) => {
    if (!vodPath.trim()) {
      setErrorMsg("Selecciona primero tu archivo VOD (.mkv / .mp4).");
      return;
    }
    if (!isTauriEnv()) {
      setErrorMsg("El análisis local requiere ejecutar la app de escritorio Tauri.");
      return;
    }

    setBusy(true);
    setErrorMsg(null);
    setFfmpegProgress(null);
    setBatchProgress(null);
    setShowLogs(true);

    try {
      const res = await invoke<AnalyzeVodResult>("analyze_vod", {
        req: {
          vod_path: vodPath,
          chat_or_markers_path: chatPath.trim() ? chatPath : null,
          mic_stream_override: null,
          language,
          force_rerun: forceRerun,
          tools,
        },
      });
      setMetadata(res.metadata);
      setSegments(res.segments);
      setClips(res.clips);
      setActiveClipId(res.clips[0]?.candidate.id ?? null);
      const nextSel: Record<string, boolean> = {};
      for (const c of res.clips) nextSel[c.candidate.id] = true;
      setSelectedIds(nextSel);
      setActiveTab("clips");

      const cache = await invoke<CachedVodSummary[]>("get_cache");
      setCachedVods(cache);
    } catch (err) {
      setErrorMsg(String(err));
    } finally {
      setBusy(false);
    }
  };

  const handlePreview = async (clip: ResolvedClip) => {
    setActiveClipId(clip.candidate.id);
    if (!isTauriEnv() || !metadata) return;
    setErrorMsg(null);
    try {
      const url = await invoke<string>("prepare_preview", {
        vodPath: metadata.source_path,
        vodHash: metadata.hash,
        clipId: clip.candidate.id,
        startMs: clip.start_ms,
        endMs: clip.end_ms,
        ffmpegBin: tools.ffmpeg_bin,
      });
      setPreviewVideoUrl(url);
    } catch (err) {
      setErrorMsg(`Error generando vista previa (-c copy): ${String(err)}`);
    }
  };

  const handleEnhanceSubtitlesAi = async () => {
    if (!isTauriEnv() || !activeClip || segments.length === 0) return;
    setAiSubBusy(true);
    setErrorMsg(null);
    try {
      const res = await invoke<SubtitleEnhancementResponse>("enhance_clip_subtitles", {
        req: {
          segments,
          clip_start_ms: activeClip.start_ms,
          clip_end_ms: activeClip.end_ms,
          tools,
        },
      });

      if (res.corrected_segments.length > 0) {
        const patchMap = new Map(res.corrected_segments.map((p) => [p.id, p.text]));
        setSegments((prev) =>
          prev.map((seg) => {
            const patched = patchMap.get(seg.id);
            // Clear stale raw word tokens so the AI-polished wording & punctuation render in .ass
            return patched ? { ...seg, text: patched, words: [] } : seg;
          })
        );
      }
      if (res.emphasis_words.length > 0) {
        setEmphasisWords(res.emphasis_words);
      }
      setSubtitlePreset(res.recommended_preset);
      setAiSubReason(res.style_reason);
    } catch (err) {
      setErrorMsg(`Error mejorando subtítulos con IA: ${String(err)}`);
    } finally {
      setAiSubBusy(false);
    }
  };

  const selectAllClips = () => {
    const next: Record<string, boolean> = {};
    for (const c of clips) next[c.candidate.id] = true;
    setSelectedIds(next);
  };

  const clearSelectedClips = () => {
    setSelectedIds({});
  };

  const selectOnlyActiveClip = () => {
    if (!activeClip) return;
    setSelectedIds({ [activeClip.candidate.id]: true });
  };

  const runExport = async (toExport: ResolvedClip[]) => {
    if (!metadata || !isTauriEnv()) return;
    if (toExport.length === 0) {
      setErrorMsg("Selecciona al menos un clip específico para exportar.");
      return;
    }

    setBusy(true);
    setExporting(true);
    setErrorMsg(null);
    setFfmpegProgress(null);
    setActiveTab("export");
    setBatchProgress({
      job_id: "",
      clip_index: 1,
      total_clips: toExport.length,
      clip_id: toExport[0].candidate.id,
      clip_percent: 0,
      overall_percent: 0,
      speed: null,
      eta_seconds: null,
      finished: false,
    });

    const exportConfig: ExportConfig = {
      encoder,
      template,
      aspect_ratio: template === "full16x9" ? "16:9" : "9:16",
      burn_subtitles: burnSubtitles,
      subtitle_preset: subtitlePreset,
      emphasis_words: emphasisWords,
      facecam_region:
        template === "capcut_floating_cam" ||
        template === "split_facecam" ||
        template === "split_facecam_blurred"
          ? facecam
          : null,
      floating_cam_layout:
        template === "capcut_floating_cam" ? floatingLayout : null,
      output_dir: outputDir,
      padding_start_ms: 300,
      padding_end_ms: 300,
    };

    try {
      await invoke("export_clips", {
        req: {
          vod_path: metadata.source_path,
          vod_hash: metadata.hash,
          clips: toExport,
          segments,
          config: exportConfig,
          audio_stream_index: metadata.game_stream_index ?? metadata.mic_stream_index,
          ffmpeg_bin: tools.ffmpeg_bin,
          whisper_bin: tools.whisper_bin,
          whisper_model: tools.whisper_model,
          language,
        },
      });
    } catch (err) {
      setErrorMsg(String(err));
    } finally {
      setBusy(false);
      setExporting(false);
    }
  };

  const handleExportSelected = async () => {
    const toExport = clips.filter((c) => selectedIds[c.candidate.id]);
    await runExport(toExport);
  };

  const handleExportSingleClip = async (clip: ResolvedClip) => {
    setActiveClipId(clip.candidate.id);
    await runExport([clip]);
  };

  const handleCancel = async () => {
    if (!jobStatus?.job_id || !isTauriEnv()) return;
    await invoke("cancel_job", { jobId: jobStatus.job_id });
  };

  const handleRangeChange = (startMs: number, endMs: number) => {
    if (!activeClip) return;
    setClips((prev) =>
      prev.map((c) =>
        c.candidate.id === activeClip.candidate.id
          ? { ...c, start_ms: startMs, end_ms: endMs }
          : c
      )
    );
  };

  const handleSaveProfile = async (name: string) => {
    const profile: ChannelProfile = {
      name: name.trim() || "Mi Cámara OBS",
      template,
      facecam_region: facecam,
      burn_subtitles: burnSubtitles,
      padding_start_ms: 300,
      padding_end_ms: 300,
    };
    if (isTauriEnv()) {
      await invoke("save_profile", { profile });
      const updated = await invoke<ChannelProfile[]>("list_profiles");
      setProfiles(updated);
    } else {
      setProfiles((prev) => [...prev.filter((p) => p.name !== profile.name), profile]);
    }
  };

  const fileName = vodPath ? vodPath.split(/[\\/]/).pop() : null;

  return (
    <div className="liquid-backdrop flex h-screen flex-col text-white selection:bg-amber-400/30">
      {/* Floating Apple Liquid Glass Header */}
      <header className="liquid-glass mx-4 mt-3 flex flex-wrap items-center justify-between gap-3 rounded-2xl px-4 py-2.5">
        <div className="flex items-center gap-3">
          <div className="flex h-9 w-9 items-center justify-center rounded-xl bg-gradient-to-br from-amber-400 via-orange-500 to-rose-500 text-zinc-950 shadow-lg shadow-orange-500/30">
            <Film className="h-5 w-5" />
          </div>
          <div>
            <h1 className="text-sm font-bold tracking-tight text-white">
              REshort{" "}
              <span className="font-normal text-white/45">Studio</span>
            </h1>
            <p className="text-[11px] text-white/50">
              Clips 9:16 locales · Vulkan IA + AMD AMF
            </p>
          </div>
        </div>

        {/* Clean Segmented Navigation Pill */}
        <nav className="flex items-center gap-1 rounded-full border border-white/12 bg-black/35 p-1">
          <button
            type="button"
            onClick={() => setActiveTab("framing")}
            className={`inline-flex items-center gap-1.5 rounded-full px-3.5 py-1.5 text-xs font-medium transition-all ${
              activeTab === "framing"
                ? "bg-white text-zinc-950 shadow-sm"
                : "text-white/65 hover:text-white"
            }`}
          >
            <Camera className="h-3.5 w-3.5" />
            1. Encuadre y Cámara
          </button>
          <button
            type="button"
            onClick={() => setActiveTab("clips")}
            className={`inline-flex items-center gap-1.5 rounded-full px-3.5 py-1.5 text-xs font-medium transition-all ${
              activeTab === "clips"
                ? "bg-white text-zinc-950 shadow-sm"
                : "text-white/65 hover:text-white"
            }`}
          >
            <Sparkles className="h-3.5 w-3.5" />
            2. Clips ({clips.length})
          </button>
          <button
            type="button"
            onClick={() => setActiveTab("export")}
            className={`inline-flex items-center gap-1.5 rounded-full px-3.5 py-1.5 text-xs font-medium transition-all ${
              activeTab === "export"
                ? "bg-white text-zinc-950 shadow-sm"
                : "text-white/65 hover:text-white"
            }`}
          >
            <Subtitles className="h-3.5 w-3.5" />
            3. Subtítulos y Exportar
          </button>
        </nav>

        <div className="flex items-center gap-2">
          {cachedVods.length > 0 && (
            <div className="liquid-pill inline-flex items-center gap-1.5 rounded-full px-2.5 py-1">
              <History className="h-3.5 w-3.5 text-amber-300" />
              <select
                defaultValue=""
                onChange={(e) => {
                  const found = cachedVods.find((c) => c.hash === e.target.value);
                  if (found) loadFromCache(found);
                }}
                className="max-w-[165px] bg-transparent text-[11px] text-white/85 focus:outline-none"
              >
                <option value="" disabled className="bg-zinc-900">
                  Recientes ({cachedVods.length})
                </option>
                {cachedVods.map((c) => (
                  <option key={c.hash} value={c.hash} className="bg-zinc-900">
                    {c.metadata.source_path.split(/[\\/]/).pop()} ({c.clip_count})
                  </option>
                ))}
              </select>
            </div>
          )}

          <span className="hidden xl:inline-flex items-center gap-1.5 rounded-full border border-white/10 bg-white/[0.05] px-3 py-1 text-[11px] text-white/70">
            <Cpu className="h-3.5 w-3.5 text-amber-300" />
            RX 9060 XT
          </span>

          <button
            type="button"
            onClick={() => setShowSettings(true)}
            className="liquid-pill flex h-8 w-8 items-center justify-center rounded-full text-white/75 hover:text-white transition"
            title="Configurar sidecars y modelos locales"
          >
            <Settings2 className="h-4 w-4" />
          </button>
        </div>
      </header>

      {/* Main 2-Column Glass Workspace */}
      <main className="grid flex-1 grid-cols-1 gap-4 overflow-hidden px-4 py-3.5 lg:grid-cols-12">
        {/* Left/Center Interactive Column */}
        <section className="flex flex-col gap-3.5 overflow-y-auto pr-1 lg:col-span-7 xl:col-span-8">
          {/* Friendly VOD Loader & Primary Analyze Bar */}
          <div className="liquid-glass rounded-2xl p-3.5">
            <div className="flex flex-wrap items-center justify-between gap-3">
              <div className="flex items-center gap-3 min-w-0 flex-1">
                <button
                  type="button"
                  onClick={pickVod}
                  className="inline-flex shrink-0 items-center gap-2 rounded-full border border-white/15 bg-white/10 px-4 py-2 text-xs font-semibold text-white hover:bg-white/18 transition"
                >
                  <FolderOpen className="h-4 w-4 text-amber-300" />
                  {fileName ? "Cambiar VOD" : "Elegir vídeo VOD"}
                </button>

                <div className="min-w-0">
                  <p className="truncate text-xs font-semibold text-white">
                    {fileName ?? "Ningún vídeo seleccionado"}
                  </p>
                  <p className="text-[11px] text-white/50">
                    {metadata
                      ? `${metadata.width}×${metadata.height} · ${metadata.fps.toFixed(0)} fps · ${formatSecClock(metadata.duration_sec)} · ${metadata.audio_tracks.length} pista(s)`
                      : "Al elegir un MP4/MKV verás su fotograma en 9:16 antes de analizar"}
                  </p>
                </div>
              </div>

              <div className="flex items-center gap-2">
                <select
                  value={language}
                  onChange={(e) => setLanguage(e.target.value)}
                  className="rounded-full border border-white/12 bg-black/35 px-3 py-2 text-xs text-white/85 focus:outline-none"
                >
                  <option value="es" className="bg-zinc-900">Español</option>
                  <option value="en" className="bg-zinc-900">Inglés</option>
                  <option value="auto" className="bg-zinc-900">Auto</option>
                </select>

                <button
                  type="button"
                  disabled={busy || !vodPath}
                  onClick={() => runAnalysis(false)}
                  className="liquid-btn-primary inline-flex items-center gap-2 rounded-full px-5 py-2 text-xs font-bold transition-all disabled:opacity-40"
                >
                  <Sparkles className="h-3.5 w-3.5" />
                  {busy && !exporting ? "Analizando..." : "Analizar VOD con IA"}
                </button>
              </div>
            </div>

            {errorMsg && (
              <div className="mt-3 flex items-center justify-between gap-2 rounded-xl border border-rose-400/35 bg-rose-500/15 px-3.5 py-2 text-xs text-rose-100">
                <span>{errorMsg}</span>
                <button
                  type="button"
                  onClick={() => setErrorMsg(null)}
                  className="text-rose-200 hover:text-white"
                >
                  <X className="h-3.5 w-3.5" />
                </button>
              </div>
            )}
          </div>

          {/* TAB 1: Pre-analysis Framing & Visual Facecam Cropper */}
          {activeTab === "framing" && (
            <div className="space-y-3.5">
              {/* Layout Selector Cards */}
              <div className="liquid-glass-soft rounded-2xl p-4 space-y-3">
                <div className="flex items-center gap-2 text-xs font-semibold text-white">
                  <LayoutPanelTop className="h-4 w-4 text-amber-300" />
                  Estilo del Short (cómo queda el clip y el fondo)
                </div>

                <div className="grid grid-cols-1 gap-2.5 sm:grid-cols-2">
                  {LAYOUT_OPTIONS.map((opt) => {
                    const selected = template === opt.id;
                    return (
                      <button
                        key={opt.id}
                        type="button"
                        onClick={() => setTemplate(opt.id)}
                        className={`flex flex-col items-start rounded-2xl border p-3 text-left transition-all ${
                          selected
                            ? "border-amber-400/70 bg-amber-400/12 shadow-[0_8px_24px_-10px_rgba(251,191,36,0.45)]"
                            : "border-white/10 bg-white/[0.03] hover:border-white/20 hover:bg-white/[0.06]"
                        }`}
                      >
                        <div className="flex w-full items-center justify-between">
                          <span className="text-xs font-semibold text-white">
                            {opt.title}
                          </span>
                          <span className="rounded-full bg-white/10 px-2 py-0.5 font-mono text-[10px] text-amber-200">
                            {opt.badge}
                          </span>
                        </div>
                        <p className="mt-1 text-[11px] leading-relaxed text-white/55">
                          {opt.desc}
                        </p>
                      </button>
                    );
                  })}
                </div>
              </div>

              {/* Fine proportions for CapCut Floating Cam mode */}
              {template === "capcut_floating_cam" && (
                <div className="liquid-glass-soft rounded-2xl p-4 space-y-3">
                  <div className="flex items-center justify-between">
                    <span className="text-xs font-semibold text-white">
                      Proporciones del Estilo CapCut (cámara flotante y amplitud del juego)
                    </span>
                    <button
                      type="button"
                      onClick={() => setFloatingLayout(DEFAULT_FLOATING_LAYOUT)}
                      className="rounded-full border border-white/12 bg-white/5 px-2.5 py-0.5 text-[10px] text-white/70 hover:text-white"
                    >
                      Restablecer
                    </button>
                  </div>

                  <div className="grid grid-cols-1 gap-3 text-[11px] sm:grid-cols-3">
                    <label className="space-y-1">
                      <span className="flex justify-between text-white/65">
                        <span>Amplitud del juego</span>
                        <span className="font-mono text-amber-200">
                          {Math.round(floatingLayout.gameplay_height_ratio * 100)}%
                        </span>
                      </span>
                      <input
                        type="range"
                        min={0.48}
                        max={0.76}
                        step={0.01}
                        value={floatingLayout.gameplay_height_ratio}
                        onChange={(e) =>
                          setFloatingLayout({
                            ...floatingLayout,
                            gameplay_height_ratio: Number(e.target.value),
                          })
                        }
                        className="liquid-slider w-full"
                      />
                    </label>

                    <label className="space-y-1">
                      <span className="flex justify-between text-white/65">
                        <span>Tamaño de tu cámara</span>
                        <span className="font-mono text-amber-200">
                          {Math.round(floatingLayout.cam_width_ratio * 100)}%
                        </span>
                      </span>
                      <input
                        type="range"
                        min={0.42}
                        max={0.78}
                        step={0.01}
                        value={floatingLayout.cam_width_ratio}
                        onChange={(e) =>
                          setFloatingLayout({
                            ...floatingLayout,
                            cam_width_ratio: Number(e.target.value),
                          })
                        }
                        className="liquid-slider w-full"
                      />
                    </label>

                    <label className="space-y-1">
                      <span className="flex justify-between text-white/65">
                        <span>Altura de tu cámara</span>
                        <span className="font-mono text-amber-200">
                          {Math.round(floatingLayout.cam_y_ratio * 100)}%
                        </span>
                      </span>
                      <input
                        type="range"
                        min={0.08}
                        max={0.36}
                        step={0.005}
                        value={floatingLayout.cam_y_ratio}
                        onChange={(e) =>
                          setFloatingLayout({
                            ...floatingLayout,
                            cam_y_ratio: Number(e.target.value),
                          })
                        }
                        className="liquid-slider w-full"
                      />
                    </label>
                  </div>
                </div>
              )}

              {/* Interactive Draggable Facecam Cropper over REAL VOD Frame */}
              {(template === "capcut_floating_cam" ||
                template === "split_facecam" ||
                template === "split_facecam_blurred") && (
                <ProfileEditor
                  frameUrl={frameUrl}
                  vodDurationSec={metadata?.duration_sec ?? 0}
                  frameTimeSec={frameTimeSec}
                  loadingFrame={loadingFrame}
                  region={facecam}
                  profiles={profiles}
                  onScrubFrame={handleScrubFrame}
                  onChangeRegion={setFacecam}
                  onSelectProfile={(p) => {
                    setFacecam(p.facecam_region);
                    setTemplate(p.template);
                    setBurnSubtitles(p.burn_subtitles);
                  }}
                  onSaveProfile={handleSaveProfile}
                />
              )}
            </div>
          )}

          {/* TAB 2: Viral Clips Queue + Fine Timeline Trimmer */}
          {activeTab === "clips" && (
            <div className="space-y-3.5">
              {activeClip && (
                <Timeline
                  clip={activeClip}
                  vodDurationMs={Math.round((metadata?.duration_sec ?? 0) * 1000)}
                  onChangeRange={handleRangeChange}
                />
              )}

              {clips.length > 0 && (
                <div className="liquid-glass-soft flex flex-wrap items-center justify-between gap-2 rounded-2xl px-4 py-2.5">
                  <div className="text-xs text-white/80">
                    <span className="font-semibold text-emerald-300">{checkedCount}</span> de{" "}
                    <span className="font-semibold text-white">{clips.length}</span> clips
                    seleccionados para exportar
                  </div>

                  <div className="flex flex-wrap items-center gap-1.5">
                    <button
                      type="button"
                      onClick={selectAllClips}
                      className="rounded-full border border-white/12 bg-white/5 px-3 py-1 text-[11px] font-medium text-white/80 hover:bg-white/15 transition"
                    >
                      Todos
                    </button>
                    <button
                      type="button"
                      onClick={clearSelectedClips}
                      className="rounded-full border border-white/12 bg-white/5 px-3 py-1 text-[11px] font-medium text-white/80 hover:bg-white/15 transition"
                    >
                      Ninguno
                    </button>
                    {activeClip && (
                      <button
                        type="button"
                        onClick={selectOnlyActiveClip}
                        className="rounded-full border border-amber-400/35 bg-amber-400/12 px-3 py-1 text-[11px] font-medium text-amber-200 hover:bg-amber-400/20 transition"
                      >
                        Solo {activeClip.candidate.id}
                      </button>
                    )}
                    <button
                      type="button"
                      disabled={checkedCount === 0}
                      onClick={() => setActiveTab("export")}
                      className="liquid-btn-primary inline-flex items-center gap-1 rounded-full px-3.5 py-1 text-[11px] font-bold disabled:opacity-40"
                    >
                      <Download className="h-3 w-3" />
                      Ir a Exportar ({checkedCount})
                    </button>
                  </div>
                </div>
              )}

              {clips.length === 0 ? (
                <div className="liquid-glass-soft flex flex-col items-center justify-center rounded-2xl p-10 text-center">
                  <Sparkles className="h-9 w-9 text-amber-300/60" />
                  <p className="mt-3 text-sm font-semibold text-white">
                    Todavía no hay clips detectados
                  </p>
                  <p className="mt-1 max-w-sm text-xs text-white/55">
                    Primero ajusta tu cámara en <span className="text-amber-200">Encuadre</span> y luego pulsa{" "}
                    <span className="text-amber-200 font-semibold">Analizar VOD con IA</span>. Whisper Vulkan y Qwen3-14B seleccionarán los mejores momentos automáticamente.
                  </p>
                </div>
              ) : (
                <div className="grid grid-cols-1 gap-3 md:grid-cols-2">
                  {clips.map((clip) => (
                    <ClipCard
                      key={clip.candidate.id}
                      clip={clip}
                      active={activeClip?.candidate.id === clip.candidate.id}
                      checked={!!selectedIds[clip.candidate.id]}
                      busy={busy}
                      onSelect={() => setActiveClipId(clip.candidate.id)}
                      onToggleCheck={() =>
                        setSelectedIds((prev) => ({
                          ...prev,
                          [clip.candidate.id]: !prev[clip.candidate.id],
                        }))
                      }
                      onPreview={() => handlePreview(clip)}
                      onExportSingle={() => handleExportSingleClip(clip)}
                    />
                  ))}
                </div>
              )}
            </div>
          )}

          {/* TAB 3: AI Subtitles Studio + AMD AMF Export + Approximate Edit Progress Bar */}
          {activeTab === "export" && (
            <div className="space-y-3.5">
              <SubtitleStudio
                enabled={burnSubtitles}
                preset={subtitlePreset}
                emphasisWords={emphasisWords}
                aiReason={aiSubReason}
                aiBusy={aiSubBusy}
                canRunAi={Boolean(activeClip && segments.length > 0 && !busy)}
                onToggleEnabled={setBurnSubtitles}
                onChangePreset={setSubtitlePreset}
                onChangeEmphasisWords={setEmphasisWords}
                onEnhanceWithAi={handleEnhanceSubtitlesAi}
              />

              <div className="liquid-glass-soft rounded-2xl p-4 space-y-4">
                <div className="flex flex-wrap items-center justify-between gap-2">
                  <div>
                    <h3 className="text-sm font-semibold text-white">
                      Renderizado GPU AMD AMF (MP4 listo para publicar)
                    </h3>
                    <p className="text-[11px] text-white/50">
                      {checkedCount} clip{checkedCount === 1 ? "" : "s"} marcado
                      {checkedCount === 1 ? "" : "s"} para exportar en{" "}
                      {template === "full16x9" ? "16:9" : "9:16"}
                    </p>
                  </div>

                  {/* Encoder Pills */}
                  <div className="flex items-center gap-1 rounded-full border border-white/12 bg-black/35 p-1 text-[11px]">
                    {(
                      [
                        { id: "h264_amf", label: "H.264" },
                        { id: "hevc_amf", label: "HEVC" },
                        { id: "av1_amf", label: "AV1" },
                      ] as const
                    ).map((enc) => (
                      <button
                        key={enc.id}
                        type="button"
                        onClick={() => setEncoder(enc.id)}
                        className={`rounded-full px-3 py-1 font-semibold transition ${
                          encoder === enc.id
                            ? "bg-white text-zinc-950"
                            : "text-white/60 hover:text-white"
                        }`}
                      >
                        {enc.label}
                      </button>
                    ))}
                  </div>
                </div>

                {/* Specific Clip Selector directly in the Export panel */}
                {clips.length > 0 && (
                  <div className="rounded-2xl border border-white/10 bg-black/30 p-3 space-y-2.5">
                    <div className="flex flex-wrap items-center justify-between gap-2">
                      <span className="text-xs font-medium text-white/85">
                        Elige qué clips específicos exportar ({checkedCount}/{clips.length})
                      </span>
                      <div className="flex items-center gap-1.5">
                        <button
                          type="button"
                          onClick={selectAllClips}
                          className="rounded-full border border-white/12 bg-white/5 px-2.5 py-0.5 text-[10px] font-medium text-white/75 hover:bg-white/15"
                        >
                          Todos
                        </button>
                        <button
                          type="button"
                          onClick={clearSelectedClips}
                          className="rounded-full border border-white/12 bg-white/5 px-2.5 py-0.5 text-[10px] font-medium text-white/75 hover:bg-white/15"
                        >
                          Ninguno
                        </button>
                        {activeClip && (
                          <button
                            type="button"
                            onClick={selectOnlyActiveClip}
                            className="rounded-full border border-amber-400/35 bg-amber-400/12 px-2.5 py-0.5 text-[10px] font-medium text-amber-200 hover:bg-amber-400/20"
                          >
                            Solo {activeClip.candidate.id}
                          </button>
                        )}
                      </div>
                    </div>

                    <div className="max-h-40 overflow-y-auto grid grid-cols-1 gap-1.5 sm:grid-cols-2 pr-1">
                      {clips.map((c) => {
                        const isChecked = !!selectedIds[c.candidate.id];
                        const dur = ((c.end_ms - c.start_ms) / 1000).toFixed(0);
                        return (
                          <button
                            key={c.candidate.id}
                            type="button"
                            onClick={() =>
                              setSelectedIds((prev) => ({
                                ...prev,
                                [c.candidate.id]: !prev[c.candidate.id],
                              }))
                            }
                            className={`flex items-center gap-2 rounded-xl border px-2.5 py-1.5 text-left transition ${
                              isChecked
                                ? "border-emerald-400/45 bg-emerald-400/12 text-white"
                                : "border-white/8 bg-white/[0.03] text-white/50 hover:text-white/80"
                            }`}
                          >
                            {isChecked ? (
                              <CheckCircle2 className="h-3.5 w-3.5 shrink-0 text-emerald-300" />
                            ) : (
                              <Circle className="h-3.5 w-3.5 shrink-0" />
                            )}
                            <span className="font-mono text-[10px] text-amber-200/80 shrink-0">
                              {c.candidate.id}
                            </span>
                            <span className="truncate text-[11px] flex-1">
                              {c.candidate.title}
                            </span>
                            <span className="font-mono text-[10px] text-white/40 shrink-0">
                              {dur}s
                            </span>
                          </button>
                        );
                      })}
                    </div>
                  </div>
                )}

                <div className="flex gap-2">
                  <input
                    type="text"
                    value={outputDir}
                    onChange={(e) => setOutputDir(e.target.value)}
                    placeholder="Carpeta de salida"
                    className="flex-1 rounded-xl border border-white/12 bg-black/35 px-3 py-2 text-xs text-white focus:border-amber-400/60 focus:outline-none"
                  />
                  <button
                    type="button"
                    onClick={pickOutputFolder}
                    className="rounded-xl border border-white/15 bg-white/10 px-4 py-2 text-xs font-medium text-white hover:bg-white/18 transition"
                  >
                    Carpeta...
                  </button>
                </div>

                <div className="flex flex-col gap-2 sm:flex-row">
                  <button
                    type="button"
                    disabled={busy || checkedCount === 0}
                    onClick={handleExportSelected}
                    className="liquid-btn-primary flex flex-1 items-center justify-center gap-2 rounded-2xl px-5 py-3 text-xs font-bold transition-all disabled:opacity-40"
                  >
                    <Download className="h-4 w-4" />
                    {exporting
                      ? "Editando y renderizando con AMD AMF..."
                      : `Exportar ${checkedCount} clip${checkedCount === 1 ? "" : "s"} seleccionado${checkedCount === 1 ? "" : "s"}`}
                  </button>

                  {activeClip && (
                    <button
                      type="button"
                      disabled={busy}
                      onClick={() => handleExportSingleClip(activeClip)}
                      className="inline-flex items-center justify-center gap-2 rounded-2xl border border-white/15 bg-white/10 px-4 py-3 text-xs font-semibold text-white hover:bg-white/18 disabled:opacity-40 transition"
                    >
                      <Download className="h-4 w-4 text-amber-300" />
                      Solo {activeClip.candidate.id}
                    </button>
                  )}
                </div>

                {(exporting || batchProgress) && (
                  <div className="rounded-2xl border border-white/12 bg-black/40 p-3.5 space-y-2">
                    <div className="flex items-center justify-between text-xs">
                      <span className="font-medium text-white">
                        {batchProgress?.finished
                          ? "Edición completada con éxito"
                          : `Editando ${batchProgress?.clip_id ?? ""} (${batchProgress?.clip_index ?? 1}/${batchProgress?.total_clips ?? checkedCount})`}
                      </span>
                      <span className="font-mono font-semibold text-amber-300">
                        ~{(batchProgress?.overall_percent ?? 0).toFixed(0)}%
                      </span>
                    </div>
                    <div className="h-2.5 w-full overflow-hidden rounded-full bg-white/10">
                      <div
                        className="h-full rounded-full bg-gradient-to-r from-amber-400 via-orange-400 to-emerald-400 transition-all duration-200"
                        style={{
                          width: `${Math.max(
                            0,
                            Math.min(100, batchProgress?.overall_percent ?? 0)
                          )}%`,
                        }}
                      />
                    </div>
                    <div className="flex items-center justify-between font-mono text-[11px] text-white/55">
                      <span>
                        Clip actual: {(batchProgress?.clip_percent ?? 0).toFixed(0)}%
                        {batchProgress?.speed ? ` · ${batchProgress.speed}` : ""}
                      </span>
                      <span>
                        {batchProgress?.finished
                          ? "Guardado en tu carpeta de salida"
                          : formatEta(batchProgress?.eta_seconds ?? null) || "Calculando ETA..."}
                      </span>
                    </div>
                  </div>
                )}
              </div>
            </div>
          )}
        </section>

        {/* Right Sticky 9:16 Vertical Short Stage */}
        <aside className="liquid-glass flex flex-col rounded-3xl p-4 overflow-hidden lg:col-span-5 xl:col-span-4">
          <ShortPreviewStage
            frameUrl={frameUrl}
            previewVideoUrl={previewVideoUrl}
            template={template}
            facecam={facecam}
            floatingLayout={floatingLayout}
            burnSubtitles={burnSubtitles}
            subtitlePreset={subtitlePreset}
            emphasisWords={emphasisWords}
            activeClip={activeClip}
            busy={busy}
            onClearVideo={() => setPreviewVideoUrl(null)}
            onExportActiveClip={() => {
              if (activeClip) handleExportSingleClip(activeClip);
            }}
          />
        </aside>
      </main>

      {/* Live Collapsible Backend Log Drawer */}
      {showLogs && (
        <section className="liquid-glass-soft mx-4 mb-2 max-h-36 overflow-y-auto rounded-2xl px-4 py-2.5 font-mono text-[11px]">
          <div className="mb-1 flex items-center justify-between text-white/45">
            <span>Registro real del motor (FFmpeg / Whisper Vulkan / Qwen3-14B)</span>
            <button
              type="button"
              onClick={() => setLogs([])}
              className="text-white/60 hover:text-white"
            >
              Limpiar
            </button>
          </div>
          {logs.length === 0 ? (
            <div className="text-white/35">Sin eventos todavía...</div>
          ) : (
            <div className="space-y-0.5">
              {logs.map((entry, i) => (
                <div key={i} className="text-white/80">
                  <span className="text-white/35">[{entry.time}]</span>{" "}
                  <span className="text-amber-300">[{entry.stage}]</span> {entry.message}
                </div>
              ))}
            </div>
          )}
        </section>
      )}

      <ProgressBar
        jobStatus={jobStatus}
        ffmpegProgress={ffmpegProgress}
        batchProgress={batchProgress}
        busy={busy}
        logCount={logs.length}
        showLogs={showLogs}
        onToggleLogs={() => setShowLogs((v) => !v)}
        onCancel={handleCancel}
      />

      {/* Settings Liquid Glass Modal */}
      {showSettings && (
        <div
          onClick={() => setShowSettings(false)}
          className="fixed inset-0 z-50 flex items-center justify-center bg-black/65 backdrop-blur-md p-4"
        >
          <div
            onClick={(e) => e.stopPropagation()}
            className="liquid-glass w-full max-w-2xl rounded-3xl p-5 space-y-4"
          >
            <div className="flex items-center justify-between">
              <div>
                <h2 className="text-sm font-bold text-white">
                  Motores Locales y Rutas (Vulkan / AMF)
                </h2>
                <p className="text-[11px] text-white/50">
                  Preconfigurado para tu RX 9060 XT · edítalo solo si cambias de modelo
                </p>
              </div>
              <button
                type="button"
                onClick={() => setShowSettings(false)}
                className="flex h-8 w-8 items-center justify-center rounded-full bg-white/10 text-white/75 hover:bg-white/20"
              >
                <X className="h-4 w-4" />
              </button>
            </div>

            <div className="grid grid-cols-1 gap-3 text-xs sm:grid-cols-2">
              <label className="space-y-1">
                <span className="text-white/60">Binario whisper-cli (Vulkan)</span>
                <input
                  type="text"
                  value={tools.whisper_bin}
                  onChange={(e) => setTools({ ...tools, whisper_bin: e.target.value })}
                  className="w-full rounded-xl border border-white/12 bg-black/40 px-3 py-2 text-white"
                />
              </label>
              <label className="space-y-1">
                <span className="text-white/60">Modelo Whisper GGML</span>
                <input
                  type="text"
                  value={tools.whisper_model}
                  onChange={(e) => setTools({ ...tools, whisper_model: e.target.value })}
                  className="w-full rounded-xl border border-white/12 bg-black/40 px-3 py-2 text-white"
                />
              </label>
              <label className="space-y-1">
                <span className="text-white/60">Modelo Silero VAD</span>
                <input
                  type="text"
                  value={tools.vad_model ?? ""}
                  onChange={(e) =>
                    setTools({ ...tools, vad_model: e.target.value.trim() || null })
                  }
                  className="w-full rounded-xl border border-white/12 bg-black/40 px-3 py-2 text-white"
                />
              </label>
              <label className="space-y-1">
                <span className="text-white/60">Binario llama-server (Vulkan)</span>
                <input
                  type="text"
                  value={tools.llama_server_bin}
                  onChange={(e) => setTools({ ...tools, llama_server_bin: e.target.value })}
                  className="w-full rounded-xl border border-white/12 bg-black/40 px-3 py-2 text-white"
                />
              </label>
              <label className="space-y-1">
                <span className="text-white/60">Modelo LLM GGUF (Qwen3-14B)</span>
                <input
                  type="text"
                  value={tools.llama_model}
                  onChange={(e) => setTools({ ...tools, llama_model: e.target.value })}
                  className="w-full rounded-xl border border-white/12 bg-black/40 px-3 py-2 text-white"
                />
              </label>
              <label className="space-y-1">
                <span className="text-white/60">Chat / Marcadores JSON (opcional)</span>
                <input
                  type="text"
                  value={chatPath}
                  onChange={(e) => setChatPath(e.target.value)}
                  placeholder="Ruta opcional de chat Twitch..."
                  className="w-full rounded-xl border border-white/12 bg-black/40 px-3 py-2 text-white"
                />
              </label>
            </div>
          </div>
        </div>
      )}
    </div>
  );
}
