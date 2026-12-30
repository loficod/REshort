import { invoke } from "@tauri-apps/api/core";
import { listen } from "@tauri-apps/api/event";
import {
  Cpu,
  Download,
  Film,
  FolderOpen,
  History,
  Settings2,
  Sparkles,
  Subtitles,
} from "lucide-react";
import { useEffect, useMemo, useState } from "react";
import { ClipCard } from "./components/ClipCard";
import { ProfileEditor } from "./components/ProfileEditor";
import { ProgressBar } from "./components/ProgressBar";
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
  formatEta,
  JobStatusEvent,
  PipelineLogEvent,
  ResolvedClip,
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

export default function App() {
  const [vodPath, setVodPath] = useState("");
  const [chatPath, setChatPath] = useState("");
  const [language, setLanguage] = useState("es");
  const [outputDir, setOutputDir] = useState("exports");
  const [tools, setTools] = useState<ToolPaths>(DEFAULT_TOOLS);
  const [showSettings, setShowSettings] = useState(false);

  const [metadata, setMetadata] = useState<VodMetadata | null>(null);
  const [segments, setSegments] = useState<TranscriptSegment[]>([]);
  const [clips, setClips] = useState<ResolvedClip[]>([]);
  const [cachedVods, setCachedVods] = useState<CachedVodSummary[]>([]);
  const [profiles, setProfiles] = useState<ChannelProfile[]>([]);

  const [activeClipId, setActiveClipId] = useState<string | null>(null);
  const [selectedIds, setSelectedIds] = useState<Record<string, boolean>>({});
  const [previewUrl, setPreviewUrl] = useState<string | null>(null);

  const [template, setTemplate] = useState<ExportTemplate>("split_facecam");
  const [encoder, setEncoder] = useState<VideoEncoder>("h264_amf");
  const [burnSubtitles, setBurnSubtitles] = useState(true);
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
        // Non-fatal on first launch before ./data or ./profiles exist.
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

  const pickVod = async () => {
    if (!isTauriEnv()) return;
    const picked = await invoke<string | null>("pick_file_dialog", {
      title: "Seleccionar VOD de OBS (MP4/MKV)",
      extensions: ["mkv", "mp4", "mov"],
    });
    if (picked) setVodPath(picked);
  };

  const pickOutputFolder = async () => {
    if (!isTauriEnv()) return;
    const picked = await invoke<string | null>("pick_folder_dialog", {
      title: "Carpeta de salida para clips MP4",
    });
    if (picked) setOutputDir(picked);
  };

  const loadFromCache = (summary: CachedVodSummary) => {
    setVodPath(summary.metadata.source_path);
    setMetadata(summary.metadata);
    setSegments(summary.segments);
    setClips(summary.clips);
    setActiveClipId(summary.clips[0]?.candidate.id ?? null);
    const nextSel: Record<string, boolean> = {};
    for (const c of summary.clips) nextSel[c.candidate.id] = true;
    setSelectedIds(nextSel);
    setPreviewUrl(null);
    setErrorMsg(null);
  };

  const runAnalysis = async (forceRerun = false) => {
    if (!vodPath.trim()) {
      setErrorMsg("Selecciona primero un archivo VOD (.mkv / .mp4).");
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
      setPreviewUrl(url);
    } catch (err) {
      setErrorMsg(`Error generando preview rápido (-c copy): ${String(err)}`);
    }
  };

  const handleExportSelected = async () => {
    if (!metadata || !isTauriEnv()) return;
    const toExport = clips.filter((c) => selectedIds[c.candidate.id]);
    if (toExport.length === 0) {
      setErrorMsg("Marca al menos un clip en la cola para exportar.");
      return;
    }

    setBusy(true);
    setExporting(true);
    setErrorMsg(null);
    setFfmpegProgress(null);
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
      facecam_region: template === "split_facecam" ? facecam : null,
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
        },
      });
    } catch (err) {
      setErrorMsg(String(err));
    } finally {
      setBusy(false);
      setExporting(false);
    }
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
      name: name.trim() || "OBS Facecam",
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

  return (
    <div className="flex h-screen flex-col bg-zinc-950 text-zinc-100">
      {/* Top Studio Header */}
      <header className="flex flex-wrap items-center justify-between gap-3 border-b border-zinc-800 bg-zinc-950 px-5 py-3">
        <div className="flex items-center gap-3">
          <div className="flex h-9 w-9 items-center justify-center rounded-lg bg-gradient-to-br from-amber-500 to-orange-600 text-zinc-950 shadow-md shadow-amber-500/20">
            <Film className="h-5 w-5" />
          </div>
          <div>
            <h1 className="text-base font-bold tracking-tight">
              REshort <span className="font-normal text-zinc-500">· ClipForge-RS</span>
            </h1>
            <p className="text-[11px] text-zinc-400">
              100% Local · Rust + Tauri v2 · Vulkan STT/LLM + AMD AMF
            </p>
          </div>
        </div>

        <div className="flex items-center gap-2.5">
          <span className="hidden sm:inline-flex items-center gap-1.5 rounded-full border border-zinc-800 bg-zinc-900 px-3 py-1 text-xs text-zinc-300">
            <Cpu className="h-3.5 w-3.5 text-amber-400" />
            AMD AMF · Vulkan
          </span>

          <button
            type="button"
            onClick={() => setShowSettings((v) => !v)}
            className={`inline-flex items-center gap-1.5 rounded-lg border px-3 py-1.5 text-xs font-medium transition-colors ${
              showSettings
                ? "border-amber-500/60 bg-amber-500/15 text-amber-300"
                : "border-zinc-800 bg-zinc-900 text-zinc-300 hover:bg-zinc-800"
            }`}
          >
            <Settings2 className="h-3.5 w-3.5" />
            Sidecars y Modelos
          </button>
        </div>
      </header>

      {/* VOD Input & Pipeline Controls */}
      <section className="border-b border-zinc-800 bg-zinc-900/40 px-5 py-3">
        <div className="flex flex-wrap items-center gap-2.5">
          <div className="flex flex-1 min-w-[260px] items-center gap-2">
            <input
              type="text"
              value={vodPath}
              onChange={(e) => setVodPath(e.target.value)}
              placeholder="Ruta del VOD de OBS (.mkv / .mp4)..."
              className="flex-1 rounded-lg border border-zinc-800 bg-zinc-950 px-3 py-2 text-xs text-zinc-100 placeholder:text-zinc-500 focus:border-amber-500 focus:outline-none"
            />
            <button
              type="button"
              onClick={pickVod}
              className="inline-flex items-center gap-1.5 rounded-lg border border-zinc-700 bg-zinc-800 px-3 py-2 text-xs font-medium hover:bg-zinc-700"
            >
              <FolderOpen className="h-3.5 w-3.5" />
              Abrir VOD
            </button>
          </div>

          <input
            type="text"
            value={chatPath}
            onChange={(e) => setChatPath(e.target.value)}
            placeholder="Chat / marcadores JSON (opcional)"
            className="w-56 rounded-lg border border-zinc-800 bg-zinc-950 px-3 py-2 text-xs text-zinc-100 placeholder:text-zinc-500 focus:border-amber-500 focus:outline-none"
          />

          <select
            value={language}
            onChange={(e) => setLanguage(e.target.value)}
            className="rounded-lg border border-zinc-800 bg-zinc-950 px-2.5 py-2 text-xs text-zinc-200"
          >
            <option value="es">Español (es)</option>
            <option value="en">Inglés (en)</option>
            <option value="auto">Auto</option>
          </select>

          <button
            type="button"
            disabled={busy}
            onClick={() => runAnalysis(false)}
            className="inline-flex items-center gap-1.5 rounded-lg bg-amber-500 px-4 py-2 text-xs font-semibold text-zinc-950 hover:bg-amber-400 disabled:opacity-50 transition-colors"
          >
            <Sparkles className="h-3.5 w-3.5" />
            Analizar VOD
          </button>

          {cachedVods.length > 0 && (
            <div className="flex items-center gap-1.5">
              <History className="h-3.5 w-3.5 text-zinc-500" />
              <select
                defaultValue=""
                onChange={(e) => {
                  const found = cachedVods.find((c) => c.hash === e.target.value);
                  if (found) loadFromCache(found);
                }}
                className="max-w-[200px] rounded-lg border border-zinc-800 bg-zinc-950 px-2.5 py-2 text-xs text-zinc-300"
              >
                <option value="" disabled>
                  Caché local ({cachedVods.length})
                </option>
                {cachedVods.map((c) => (
                  <option key={c.hash} value={c.hash}>
                    {c.metadata.source_path.split(/[\\/]/).pop()} ({c.clip_count} clips)
                  </option>
                ))}
              </select>
            </div>
          )}
        </div>

        {showSettings && (
          <div className="mt-3 grid grid-cols-1 gap-2.5 rounded-xl border border-zinc-800 bg-zinc-950 p-3.5 text-xs md:grid-cols-3">
            <label className="space-y-1">
              <span className="text-zinc-400">Binario whisper-cli (Vulkan)</span>
              <input
                type="text"
                value={tools.whisper_bin}
                onChange={(e) => setTools({ ...tools, whisper_bin: e.target.value })}
                className="w-full rounded border border-zinc-800 bg-zinc-900 px-2.5 py-1.5"
              />
            </label>
            <label className="space-y-1">
              <span className="text-zinc-400">Modelo Whisper GGML</span>
              <input
                type="text"
                value={tools.whisper_model}
                onChange={(e) => setTools({ ...tools, whisper_model: e.target.value })}
                className="w-full rounded border border-zinc-800 bg-zinc-900 px-2.5 py-1.5"
              />
            </label>
            <label className="space-y-1">
              <span className="text-zinc-400">Modelo Silero VAD (opcional)</span>
              <input
                type="text"
                value={tools.vad_model ?? ""}
                onChange={(e) =>
                  setTools({ ...tools, vad_model: e.target.value.trim() || null })
                }
                placeholder="models/ggml-silero-v5.1.2.bin"
                className="w-full rounded border border-zinc-800 bg-zinc-900 px-2.5 py-1.5"
              />
            </label>
            <label className="space-y-1">
              <span className="text-zinc-400">Binario llama-server (Vulkan)</span>
              <input
                type="text"
                value={tools.llama_server_bin}
                onChange={(e) => setTools({ ...tools, llama_server_bin: e.target.value })}
                className="w-full rounded border border-zinc-800 bg-zinc-900 px-2.5 py-1.5"
              />
            </label>
            <label className="space-y-1">
              <span className="text-zinc-400">Modelo LLM GGUF (Qwen 14B / 8B)</span>
              <input
                type="text"
                value={tools.llama_model}
                onChange={(e) => setTools({ ...tools, llama_model: e.target.value })}
                className="w-full rounded border border-zinc-800 bg-zinc-900 px-2.5 py-1.5"
              />
            </label>
            <label className="space-y-1">
              <span className="text-zinc-400">Binario FFmpeg (AMD AMF)</span>
              <input
                type="text"
                value={tools.ffmpeg_bin}
                onChange={(e) => setTools({ ...tools, ffmpeg_bin: e.target.value })}
                className="w-full rounded border border-zinc-800 bg-zinc-900 px-2.5 py-1.5"
              />
            </label>
          </div>
        )}

        {errorMsg && (
          <div className="mt-2.5 rounded-lg border border-red-500/40 bg-red-500/10 px-3 py-2 text-xs text-red-200">
            {errorMsg}
          </div>
        )}
      </section>

      {/* Main 2-Column Workspace */}
      <main className="grid flex-1 grid-cols-1 overflow-hidden lg:grid-cols-12">
        {/* Left: Clip Queue */}
        <aside className="flex flex-col border-r border-zinc-800 overflow-y-auto p-4 lg:col-span-5 xl:col-span-4">
          <div className="mb-3 flex items-center justify-between">
            <h2 className="text-xs font-semibold uppercase tracking-wider text-zinc-400">
              Cola de Clips Virales ({clips.length})
            </h2>
            {metadata && (
              <span className="font-mono text-[11px] text-zinc-500">
                {metadata.width}x{metadata.height} · {metadata.fps.toFixed(0)}fps ·{" "}
                {metadata.audio_tracks.length} pistas audio
              </span>
            )}
          </div>

          {clips.length === 0 ? (
            <div className="flex flex-1 flex-col items-center justify-center rounded-xl border border-dashed border-zinc-800 p-8 text-center">
              <Sparkles className="h-8 w-8 text-zinc-700" />
              <p className="mt-3 text-sm font-medium text-zinc-300">
                Sin clips cargados todavía
              </p>
              <p className="mt-1 max-w-xs text-xs text-zinc-500">
                Selecciona una grabación de OBS (.mkv/.mp4) y pulsa{" "}
                <span className="text-amber-400">Analizar VOD</span> para ejecutar ingesta
                BLAKE3, Silero VAD + Whisper Vulkan y selección Map-Reduce.
              </p>
            </div>
          ) : (
            <div className="space-y-3">
              {clips.map((clip) => (
                <ClipCard
                  key={clip.candidate.id}
                  clip={clip}
                  active={activeClip?.candidate.id === clip.candidate.id}
                  checked={!!selectedIds[clip.candidate.id]}
                  onSelect={() => setActiveClipId(clip.candidate.id)}
                  onToggleCheck={() =>
                    setSelectedIds((prev) => ({
                      ...prev,
                      [clip.candidate.id]: !prev[clip.candidate.id],
                    }))
                  }
                  onPreview={() => handlePreview(clip)}
                />
              ))}
            </div>
          )}
        </aside>

        {/* Right: Preview + Timeline + Facecam Profile + Batch Export */}
        <section className="flex flex-col gap-4 overflow-y-auto p-5 lg:col-span-7 xl:col-span-8">
          {/* Video Preview Player */}
          <div className="overflow-hidden rounded-xl border border-zinc-800 bg-black">
            {previewUrl ? (
              <video
                key={previewUrl}
                src={previewUrl}
                controls
                autoPlay
                className="aspect-video w-full bg-black"
              />
            ) : (
              <div className="flex aspect-video w-full flex-col items-center justify-center bg-zinc-950 text-zinc-500">
                <Film className="h-10 w-10 text-zinc-800" />
                <p className="mt-2 text-xs">
                  Pulsa <span className="text-zinc-300 font-medium">Preview</span> en un clip
                  para remuxear al instante (`-c copy`) vía servidor local HTTP Range.
                </p>
              </div>
            )}
          </div>

          {activeClip && (
            <Timeline
              clip={activeClip}
              vodDurationMs={Math.round((metadata?.duration_sec ?? 0) * 1000)}
              onChangeRange={handleRangeChange}
            />
          )}

          <div className="grid grid-cols-1 gap-4 xl:grid-cols-2">
            {/* Export Settings */}
            <div className="rounded-xl border border-zinc-800 bg-zinc-900/70 p-4 space-y-3">
              <h3 className="text-xs font-semibold uppercase tracking-wider text-zinc-400">
                Exportación AMD AMF (MP4)
              </h3>

              <div className="grid grid-cols-2 gap-2.5 text-xs">
                <label className="space-y-1">
                  <span className="text-zinc-400">Plantilla</span>
                  <select
                    value={template}
                    onChange={(e) => setTemplate(e.target.value as ExportTemplate)}
                    className="w-full rounded-lg border border-zinc-700 bg-zinc-950 px-2.5 py-2 text-zinc-100"
                  >
                    <option value="split_facecam">9:16 Split Facecam</option>
                    <option value="blurred_background">9:16 Fondo Difuminado</option>
                    <option value="full16x9">16:9 Horizontal</option>
                  </select>
                </label>

                <label className="space-y-1">
                  <span className="text-zinc-400">Codificador GPU</span>
                  <select
                    value={encoder}
                    onChange={(e) => setEncoder(e.target.value as VideoEncoder)}
                    className="w-full rounded-lg border border-zinc-700 bg-zinc-950 px-2.5 py-2 text-zinc-100"
                  >
                    <option value="h264_amf">H.264 AMF (CapCut/Redes)</option>
                    <option value="hevc_amf">HEVC H.265 AMF</option>
                    <option value="av1_amf">AV1 AMF (RDNA 4)</option>
                  </select>
                </label>
              </div>

              <label className="flex items-center justify-between rounded-lg border border-zinc-800 bg-zinc-950 px-3 py-2 text-xs">
                <span className="inline-flex items-center gap-2 text-zinc-300">
                  <Subtitles className="h-4 w-4 text-amber-400" />
                  Quemar subtítulos dinámicos (.ass)
                </span>
                <input
                  type="checkbox"
                  checked={burnSubtitles}
                  onChange={(e) => setBurnSubtitles(e.target.checked)}
                  className="h-4 w-4 accent-amber-500"
                />
              </label>

              <div className="flex gap-2">
                <input
                  type="text"
                  value={outputDir}
                  onChange={(e) => setOutputDir(e.target.value)}
                  placeholder="Carpeta de salida"
                  className="flex-1 rounded-lg border border-zinc-800 bg-zinc-950 px-2.5 py-1.5 text-xs"
                />
                <button
                  type="button"
                  onClick={pickOutputFolder}
                  className="rounded-lg border border-zinc-700 bg-zinc-800 px-3 py-1.5 text-xs hover:bg-zinc-700"
                >
                  Elegir
                </button>
              </div>

              <button
                type="button"
                disabled={busy || checkedCount === 0}
                onClick={handleExportSelected}
                className="flex w-full items-center justify-center gap-2 rounded-lg bg-gradient-to-r from-amber-500 to-orange-500 px-4 py-2.5 text-xs font-bold text-zinc-950 hover:from-amber-400 hover:to-orange-400 disabled:opacity-40 transition-all"
              >
                <Download className="h-4 w-4" />
                {exporting
                  ? "Editando y renderizando con AMD AMF..."
                  : `Exportar ${checkedCount} clip${checkedCount === 1 ? "" : "s"} seleccionado${checkedCount === 1 ? "" : "s"}`}
              </button>

              {(exporting || batchProgress) && (
                <div className="rounded-lg border border-zinc-800 bg-zinc-950 p-3 space-y-2">
                  <div className="flex items-center justify-between text-[11px]">
                    <span className="font-medium text-zinc-200">
                      {batchProgress?.finished
                        ? "Edición y exportación completadas"
                        : `Editando ${batchProgress?.clip_id ?? ""} (${batchProgress?.clip_index ?? 1}/${batchProgress?.total_clips ?? checkedCount})`}
                    </span>
                    <span className="font-mono text-amber-400">
                      ~{(batchProgress?.overall_percent ?? 0).toFixed(0)}%
                    </span>
                  </div>
                  <div className="h-2.5 w-full overflow-hidden rounded-full bg-zinc-800">
                    <div
                      className="h-full bg-gradient-to-r from-amber-500 to-emerald-400 transition-all duration-200"
                      style={{
                        width: `${Math.max(
                          0,
                          Math.min(100, batchProgress?.overall_percent ?? 0)
                        )}%`,
                      }}
                    />
                  </div>
                  <div className="flex items-center justify-between text-[11px] text-zinc-400 font-mono">
                    <span>
                      Clip actual: {(batchProgress?.clip_percent ?? 0).toFixed(0)}%
                      {batchProgress?.speed ? ` · ${batchProgress.speed}` : ""}
                    </span>
                    <span>
                      {batchProgress?.finished
                        ? "Listo en carpeta de salida"
                        : formatEta(batchProgress?.eta_seconds ?? null) || "Calculando ETA..."}
                    </span>
                  </div>
                </div>
              )}
            </div>

            {/* OBS Facecam Profile Editor */}
            <ProfileEditor
              region={facecam}
              profiles={profiles}
              onChangeRegion={setFacecam}
              onSelectProfile={(p) => {
                setFacecam(p.facecam_region);
                setTemplate(p.template);
                setBurnSubtitles(p.burn_subtitles);
              }}
              onSaveProfile={handleSaveProfile}
            />
          </div>
        </section>
      </main>

      {showLogs && (
        <section className="max-h-44 overflow-y-auto border-t border-zinc-800 bg-zinc-950 px-5 py-2.5 font-mono text-[11px]">
          <div className="mb-1 flex items-center justify-between text-zinc-500">
            <span>Registro real del proceso (FFmpeg / Whisper Vulkan / llama-server)</span>
            <button
              type="button"
              onClick={() => setLogs([])}
              className="text-zinc-400 hover:text-zinc-200"
            >
              Limpiar
            </button>
          </div>
          {logs.length === 0 ? (
            <div className="text-zinc-600">Sin eventos todavía...</div>
          ) : (
            <div className="space-y-0.5">
              {logs.map((entry, i) => (
                <div key={i} className="text-zinc-300">
                  <span className="text-zinc-600">[{entry.time}]</span>{" "}
                  <span className="text-amber-400">[{entry.stage}]</span> {entry.message}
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
    </div>
  );
}
