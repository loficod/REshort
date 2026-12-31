import { invoke } from "@tauri-apps/api/core";
import { listen } from "@tauri-apps/api/event";
import {
  Camera,
  CheckCircle2,
  Circle,
  Cloud,
  Cpu,
  Download,
  Film,
  FolderOpen,
  History,
  LayoutPanelTop,
  Plus,
  Settings2,
  Sparkles,
  Subtitles,
  Trash2,
  X,
} from "lucide-react";
import { useEffect, useMemo, useState } from "react";
import { ClipCard } from "./components/ClipCard";
import { LongVideoStudio } from "./components/LongVideoStudio";
import { ProfileEditor } from "./components/ProfileEditor";
import { ProgressBar } from "./components/ProgressBar";
import { PickerMode, ProviderPickerModal } from "./components/ProviderPickerModal";
import { ShortPreviewStage } from "./components/ShortPreviewStage";
import { SubtitleStudio } from "./components/SubtitleStudio";
import { Timeline } from "./components/Timeline";
import { TokenUsageCard } from "./components/TokenUsageCard";
import {
  AiProviderKind,
  AiProviderPublic,
  AiProviderSavePayload,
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
  LongVideoPlan,
  LongVideoSettings,
  PipelineLogEvent,
  ProviderTestResult,
  ResolvedClip,
  ResolvedLongChapter,
  SubtitleEnhancementResponse,
  SubtitleStylePreset,
  TokenUsageReport,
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

type WorkspaceTab = "framing" | "clips" | "export" | "long";

const DEFAULT_LONG_SETTINGS: LongVideoSettings = {
  min_duration_ms: 10 * 60 * 1000,
  max_duration_ms: 20 * 60 * 1000,
  trim_silences: true,
  min_silence_ms: 1500,
  silence_padding_ms: 180,
  normalize_lufs: true,
  target_lufs: -14.0,
};

const PREFS_KEY = "reshort_ui_prefs_v1";

function loadSavedPrefs() {
  try {
    const raw = localStorage.getItem(PREFS_KEY);
    return raw ? JSON.parse(raw) : {};
  } catch {
    return {};
  }
}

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

const LOCAL_PROVIDER_FALLBACK: AiProviderPublic = {
  id: "local",
  name: "IA Local (RX 9060 XT · Vulkan)",
  kind: "local_vulkan",
  base_url: "http://127.0.0.1:8088",
  model: "Qwen3-14B-Q4_K_M",
  has_api_key: false,
  api_key_preview: null,
  input_cost_per_million: 0,
  output_cost_per_million: 0,
};

const PROVIDER_PRESETS: Array<{
  label: string;
  kind: AiProviderKind;
  name: string;
  base_url: string;
  model: string;
  inCost: string;
  outCost: string;
}> = [
  {
    label: "Gemini",
    kind: "gemini",
    name: "Google Gemini",
    base_url: "https://generativelanguage.googleapis.com",
    model: "gemini-3.8-flash",
    inCost: "",
    outCost: "",
  },
  {
    label: "OpenRouter",
    kind: "open_ai_compatible",
    name: "OpenRouter",
    base_url: "https://openrouter.ai/api/v1",
    model: "google/gemini-2.5-flash",
    inCost: "",
    outCost: "",
  },
  {
    label: "Groq",
    kind: "open_ai_compatible",
    name: "Groq",
    base_url: "https://api.groq.com/openai/v1",
    model: "llama-3.3-70b-versatile",
    inCost: "",
    outCost: "",
  },
  {
    label: "OpenAI",
    kind: "open_ai_compatible",
    name: "OpenAI",
    base_url: "https://api.openai.com/v1",
    model: "gpt-4.1-mini",
    inCost: "",
    outCost: "",
  },
  {
    label: "Custom URL",
    kind: "open_ai_compatible",
    name: "Servidor Propio",
    base_url: "http://127.0.0.1:11434/v1",
    model: "qwen2.5:14b",
    inCost: "0",
    outCost: "0",
  },
];

export default function App() {
  const savedPrefs = useMemo(() => loadSavedPrefs(), []);
  const [activeTab, setActiveTab] = useState<WorkspaceTab>("framing");
  const [settingsTab, setSettingsTab] = useState<"providers" | "local">("providers");
  const [vodPath, setVodPath] = useState("");
  const [chatPath, setChatPath] = useState("");
  const [language, setLanguage] = useState<string>(savedPrefs.language ?? "es");
  const [outputDir, setOutputDir] = useState<string>(savedPrefs.outputDir ?? "exports");
  const [micStreamOverride, setMicStreamOverride] = useState<number | null>(null);
  const [tools, setTools] = useState<ToolPaths>(DEFAULT_TOOLS);
  const [showSettings, setShowSettings] = useState(false);

  const [longPlan, setLongPlan] = useState<LongVideoPlan | null>(null);
  const [longSettings, setLongSettings] = useState<LongVideoSettings>(DEFAULT_LONG_SETTINGS);

  const [providers, setProviders] = useState<AiProviderPublic[]>([LOCAL_PROVIDER_FALLBACK]);
  const [rememberedProviderId, setRememberedProviderId] = useState<string | null>(null);
  const [rememberedExportPolish, setRememberedExportPolish] = useState<boolean>(true);
  const [pickerState, setPickerState] = useState<{
    mode: PickerMode;
    clipList?: ResolvedClip[];
    clipLabel?: string;
  } | null>(null);

  const [usageReport, setUsageReport] = useState<TokenUsageReport | null>(null);
  const [providerDraft, setProviderDraft] = useState<{
    id: string;
    name: string;
    kind: AiProviderKind;
    base_url: string;
    model: string;
    api_key: string;
    inCost: string;
    outCost: string;
  }>({
    id: "",
    name: "Google Gemini",
    kind: "gemini",
    base_url: "https://generativelanguage.googleapis.com",
    model: "gemini-3.8-flash",
    api_key: "",
    inCost: "",
    outCost: "",
  });
  const [testResults, setTestResults] = useState<Record<string, ProviderTestResult>>({});
  const [testingId, setTestingId] = useState<string | null>(null);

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

  const [template, setTemplate] = useState<ExportTemplate>(
    savedPrefs.template ?? "capcut_floating_cam"
  );
  const [floatingLayout, setFloatingLayout] = useState<FloatingCamLayout>(
    savedPrefs.floatingLayout ?? DEFAULT_FLOATING_LAYOUT
  );
  const [encoder, setEncoder] = useState<VideoEncoder>(savedPrefs.encoder ?? "h264_amf");
  const [burnSubtitles, setBurnSubtitles] = useState<boolean>(
    savedPrefs.burnSubtitles ?? true
  );
  const [subtitlePreset, setSubtitlePreset] = useState<SubtitleStylePreset>(
    savedPrefs.subtitlePreset ?? "hormozi_pop"
  );
  const [emphasisWords, setEmphasisWords] = useState<string[]>([
    "NO",
    "CLUTCH",
    "LOCURA",
    "CUIDADO",
  ]);
  const [aiSubReason, setAiSubReason] = useState<string | null>(null);
  const [aiSubBusy, setAiSubBusy] = useState(false);
  const [facecam, setFacecam] = useState<FacecamRegion>(
    savedPrefs.facecam ?? DEFAULT_FACECAM
  );

  // Persist user preferences automatically
  useEffect(() => {
    try {
      localStorage.setItem(
        PREFS_KEY,
        JSON.stringify({
          language,
          outputDir,
          template,
          floatingLayout,
          encoder,
          burnSubtitles,
          subtitlePreset,
          facecam,
        })
      );
    } catch {
      // ignore storage quota errors
    }
  }, [language, outputDir, template, floatingLayout, encoder, burnSubtitles, subtitlePreset, facecam]);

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
    let unlistenUsage: (() => void) | undefined;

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
      unlistenUsage = await listen<TokenUsageReport>("token-usage-updated", (e) => {
        setUsageReport(e.payload);
      });

      try {
        const [cache, profs, provList] = await Promise.all([
          invoke<CachedVodSummary[]>("get_cache"),
          invoke<ChannelProfile[]>("list_profiles"),
          invoke<AiProviderPublic[]>("list_ai_providers"),
        ]);
        setCachedVods(cache);
        setProfiles(profs);
        if (provList.length > 0) setProviders(provList);
      } catch {
        // First launch before ./data or ./profiles exist.
      }
    })();

    return () => {
      unlistenJob?.();
      unlistenFfmpeg?.();
      unlistenBatch?.();
      unlistenLog?.();
      unlistenUsage?.();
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
    setUsageReport(summary.usage ?? null);
    setLongPlan(summary.long_video_plan ?? null);
    setMicStreamOverride(summary.metadata.mic_stream_index);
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

  const refreshProviders = async () => {
    if (!isTauriEnv()) return;
    const list = await invoke<AiProviderPublic[]>("list_ai_providers");
    if (list.length > 0) setProviders(list);
  };

  const handleSaveProvider = async () => {
    if (!providerDraft.name.trim() || !providerDraft.model.trim()) {
      setErrorMsg("Completa nombre y modelo del proveedor de IA.");
      return;
    }
    const payload: AiProviderSavePayload = {
      id: providerDraft.id,
      name: providerDraft.name,
      kind: providerDraft.kind,
      base_url: providerDraft.base_url,
      model: providerDraft.model,
      api_key: providerDraft.api_key.trim() ? providerDraft.api_key.trim() : null,
      input_cost_per_million: providerDraft.inCost.trim() ? Number(providerDraft.inCost) : null,
      output_cost_per_million: providerDraft.outCost.trim() ? Number(providerDraft.outCost) : null,
    };
    if (isTauriEnv()) {
      await invoke("save_ai_provider", { provider: payload });
      await refreshProviders();
    }
    setProviderDraft({ ...providerDraft, id: "", api_key: "" });
  };

  const handleDeleteProvider = async (id: string) => {
    if (!isTauriEnv()) return;
    await invoke("delete_ai_provider", { id });
    if (rememberedProviderId === id) setRememberedProviderId(null);
    await refreshProviders();
  };

  const handleTestProvider = async (id: string) => {
    if (!isTauriEnv()) return;
    setTestingId(id);
    try {
      const res = await invoke<ProviderTestResult>("test_ai_provider", { id });
      setTestResults((prev) => ({ ...prev, [id]: res }));
    } catch (err) {
      setTestResults((prev) => ({
        ...prev,
        [id]: { ok: false, latency_ms: 0, message: String(err), usage: null },
      }));
    } finally {
      setTestingId(null);
    }
  };

  const runAnalysis = async (providerId: string, forceRerun = false) => {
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
          mic_stream_override: micStreamOverride,
          language,
          force_rerun: forceRerun,
          selected_provider_id: providerId,
          tools,
        },
      });
      setMetadata(res.metadata);
      setSegments(res.segments);
      setClips(res.clips);
      setUsageReport(res.usage);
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

  const requestAnalysis = () => {
    if (!vodPath.trim()) {
      setErrorMsg("Selecciona primero tu archivo VOD (.mkv / .mp4).");
      return;
    }
    if (rememberedProviderId) {
      void runAnalysis(rememberedProviderId, false);
    } else {
      setPickerState({ mode: "analyze" });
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

  const runEnhanceSubtitlesAi = async (providerId: string) => {
    if (!isTauriEnv() || !activeClip || segments.length === 0) return;
    setAiSubBusy(true);
    setErrorMsg(null);
    try {
      const res = await invoke<SubtitleEnhancementResponse>("enhance_clip_subtitles", {
        req: {
          segments,
          clip_start_ms: activeClip.start_ms,
          clip_end_ms: activeClip.end_ms,
          vod_hash: metadata?.hash ?? null,
          selected_provider_id: providerId,
          tools,
        },
      });

      if (res.corrected_segments.length > 0) {
        const patchMap = new Map(res.corrected_segments.map((p) => [p.id, p.text]));
        setSegments((prev) =>
          prev.map((seg) => {
            const patched = patchMap.get(seg.id);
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

  const handleEnhanceSubtitlesAi = () => {
    if (!isTauriEnv() || !activeClip || segments.length === 0) return;
    if (rememberedProviderId) {
      void runEnhanceSubtitlesAi(rememberedProviderId);
    } else {
      setPickerState({ mode: "subtitles", clipLabel: activeClip.candidate.id });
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

  const runExport = async (
    toExport: ResolvedClip[],
    providerId: string,
    applyAiSubtitlePolish: boolean
  ) => {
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
      const res = await invoke<{ usage?: TokenUsageReport | null }>("export_clips", {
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
          llama_server_bin: tools.llama_server_bin,
          llama_model: tools.llama_model,
          language,
          selected_provider_id: providerId,
          apply_ai_subtitle_polish: applyAiSubtitlePolish,
        },
      });
      if (res?.usage) setUsageReport(res.usage);
    } catch (err) {
      setErrorMsg(String(err));
    } finally {
      setBusy(false);
      setExporting(false);
    }
  };

  const runPlanLongVideo = async (providerId: string) => {
    if (!isTauriEnv() || !metadata || segments.length === 0) return;
    setBusy(true);
    setErrorMsg(null);
    setShowLogs(true);
    try {
      const res = await invoke<{ plan: LongVideoPlan; usage?: TokenUsageReport | null }>(
        "plan_long_video",
        {
          req: {
            vod_path: metadata.source_path,
            vod_hash: metadata.hash,
            vod_duration_sec: metadata.duration_sec,
            segments,
            settings: longSettings,
            selected_provider_id: providerId,
            tools,
          },
        }
      );
      setLongPlan(res.plan);
      if (res.usage) setUsageReport(res.usage);
      setActiveTab("long");
    } catch (err) {
      setErrorMsg(`Error planificando vídeo largo: ${String(err)}`);
    } finally {
      setBusy(false);
    }
  };

  const handlePlanLongVideo = () => {
    if (!isTauriEnv() || !metadata || segments.length === 0) return;
    if (rememberedProviderId) {
      void runPlanLongVideo(rememberedProviderId);
    } else {
      setPickerState({ mode: "long_video" });
    }
  };

  const handleUpdateLongChapters = async (chapters: ResolvedLongChapter[]) => {
    if (!isTauriEnv() || !metadata || !longPlan) return;
    try {
      const updated = await invoke<LongVideoPlan>("recompile_long_video_plan", {
        vodPath: metadata.source_path,
        vodHash: metadata.hash,
        videoTitle: longPlan.video_title,
        videoDescription: longPlan.video_description,
        chapters,
        settings: longSettings,
      });
      setLongPlan(updated);
    } catch (err) {
      setErrorMsg(String(err));
    }
  };

  const handleChangeLongSettings = async (next: LongVideoSettings) => {
    setLongSettings(next);
    if (!isTauriEnv() || !metadata || !longPlan) return;
    try {
      const updated = await invoke<LongVideoPlan>("recompile_long_video_plan", {
        vodPath: metadata.source_path,
        vodHash: metadata.hash,
        videoTitle: longPlan.video_title,
        videoDescription: longPlan.video_description,
        chapters: longPlan.chapters,
        settings: next,
      });
      setLongPlan(updated);
    } catch {
      // keep local settings update
    }
  };

  const handleExportLongMp4 = async () => {
    if (!isTauriEnv() || !metadata || !longPlan) return;
    setBusy(true);
    setErrorMsg(null);
    setShowLogs(true);
    try {
      await invoke("export_long_video", {
        req: {
          vod_path: metadata.source_path,
          vod_hash: metadata.hash,
          plan: longPlan,
          output_dir: outputDir,
          encoder,
          normalize_lufs: longSettings.normalize_lufs,
          audio_stream_index: metadata.game_stream_index ?? metadata.mic_stream_index,
          ffmpeg_bin: tools.ffmpeg_bin,
        },
      });
    } catch (err) {
      setErrorMsg(`Error renderizando vídeo largo: ${String(err)}`);
    } finally {
      setBusy(false);
    }
  };

  const handleExportLongEdl = async () => {
    if (!isTauriEnv() || !metadata || !longPlan) return;
    try {
      const path = await invoke<string>("export_long_video_edl", {
        vodPath: metadata.source_path,
        plan: longPlan,
        outputDir,
        fps: metadata.fps || 60,
      });
      setLogs((prev) => [
        ...prev.slice(-149),
        {
          time: new Date().toLocaleTimeString("es-ES", { hour12: false }),
          stage: "edl",
          message: `Timeline .EDL exportado: ${path}`,
        },
      ]);
      setShowLogs(true);
    } catch (err) {
      setErrorMsg(`Error exportando .EDL: ${String(err)}`);
    }
  };

  const handleExportSelected = () => {
    const toExport = clips.filter((c) => selectedIds[c.candidate.id]);
    if (toExport.length === 0) {
      setErrorMsg("Selecciona al menos un clip específico para exportar.");
      return;
    }
    if (rememberedProviderId) {
      void runExport(toExport, rememberedProviderId, rememberedExportPolish);
    } else {
      setPickerState({
        mode: "export",
        clipList: toExport,
        clipLabel:
          toExport.length === 1
            ? toExport[0].candidate.id
            : `${toExport.length} clips`,
      });
    }
  };

  const handleExportSingleClip = (clip: ResolvedClip) => {
    setActiveClipId(clip.candidate.id);
    if (rememberedProviderId) {
      void runExport([clip], rememberedProviderId, rememberedExportPolish);
    } else {
      setPickerState({
        mode: "export",
        clipList: [clip],
        clipLabel: clip.candidate.id,
      });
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
          <button
            type="button"
            onClick={() => setActiveTab("long")}
            className={`inline-flex items-center gap-1.5 rounded-full px-3.5 py-1.5 text-xs font-medium transition-all ${
              activeTab === "long"
                ? "bg-white text-zinc-950 shadow-sm"
                : "text-white/65 hover:text-white"
            }`}
          >
            <Film className="h-3.5 w-3.5" />
            4. Largo (10–20m)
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

              <div className="flex flex-wrap items-center gap-2">
                {metadata && metadata.audio_tracks.length > 1 && (
                  <select
                    value={micStreamOverride ?? metadata.mic_stream_index ?? ""}
                    onChange={(e) => setMicStreamOverride(Number(e.target.value))}
                    title="Pista de micrófono para Whisper"
                    className="rounded-full border border-white/12 bg-black/35 px-3 py-2 text-xs text-white/85 focus:outline-none"
                  >
                    {metadata.audio_tracks.map((t) => (
                      <option key={t.stream_index} value={t.stream_index} className="bg-zinc-900">
                        Pista {t.audio_index + 1}: {t.title || `Stream 0:${t.stream_index}`}
                      </option>
                    ))}
                  </select>
                )}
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
                  onClick={requestAnalysis}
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
              {usageReport && <TokenUsageCard usage={usageReport} />}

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
              {usageReport && <TokenUsageCard usage={usageReport} />}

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
          {/* TAB 4: Long Video Mode (10–20 min YouTube Rough Cut + Silence Jump-Cuts + EDL) */}
          {activeTab === "long" && (
            <div className="space-y-3.5">
              {usageReport && <TokenUsageCard usage={usageReport} />}
              <LongVideoStudio
                plan={longPlan}
                settings={longSettings}
                encoder={encoder}
                busy={busy}
                canPlan={Boolean(metadata && segments.length > 0)}
                outputDir={outputDir}
                onChangeSettings={handleChangeLongSettings}
                onChangeEncoder={setEncoder}
                onChangeOutputDir={setOutputDir}
                onPickOutputFolder={pickOutputFolder}
                onPlanWithAi={handlePlanLongVideo}
                onUpdateChapters={handleUpdateLongChapters}
                onExportMp4={handleExportLongMp4}
                onExportEdl={handleExportLongEdl}
              />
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

      {/* Provider Picker Modal (Local Vulkan vs Gemini / External API) */}
      {pickerState && (
        <ProviderPickerModal
          mode={pickerState.mode}
          providers={providers}
          defaultProviderId={rememberedProviderId ?? "local"}
          clipLabel={pickerState.clipLabel}
          onClose={() => setPickerState(null)}
          onOpenSettings={() => {
            setSettingsTab("providers");
            setShowSettings(true);
          }}
          onConfirm={({ providerId, applyAiSubtitlePolish, rememberForSession }) => {
            const current = pickerState;
            setPickerState(null);
            if (rememberForSession) {
              setRememberedProviderId(providerId);
              if (current.mode === "export") {
                setRememberedExportPolish(applyAiSubtitlePolish);
              }
            }
            if (current.mode === "analyze") {
              void runAnalysis(providerId, false);
            } else if (current.mode === "subtitles") {
              void runEnhanceSubtitlesAi(providerId);
            } else if (current.mode === "long_video") {
              void runPlanLongVideo(providerId);
            } else {
              void runExport(
                current.clipList ?? clips.filter((c) => selectedIds[c.candidate.id]),
                providerId,
                applyAiSubtitlePolish
              );
            }
          }}
        />
      )}

      {/* Settings Liquid Glass Modal (External AI APIs + Local Engines) */}
      {showSettings && (
        <div
          onClick={() => setShowSettings(false)}
          className="fixed inset-0 z-50 flex items-center justify-center bg-black/65 backdrop-blur-md p-4"
        >
          <div
            onClick={(e) => e.stopPropagation()}
            className="liquid-glass w-full max-w-3xl max-h-[88vh] overflow-y-auto rounded-3xl p-5 space-y-4"
          >
            <div className="flex flex-wrap items-center justify-between gap-3">
              <div>
                <h2 className="text-sm font-bold text-white">
                  Ajustes de IA y Motores Locales
                </h2>
                <p className="text-[11px] text-white/50">
                  Las API Keys se guardan solo en tu equipo (%APPDATA%\REshort\providers.json)
                </p>
              </div>
              <div className="flex items-center gap-2">
                <div className="flex rounded-full border border-white/12 bg-black/35 p-0.5 text-[11px]">
                  <button
                    type="button"
                    onClick={() => setSettingsTab("providers")}
                    className={`rounded-full px-3 py-1 font-medium transition ${
                      settingsTab === "providers"
                        ? "bg-white text-zinc-950"
                        : "text-white/60 hover:text-white"
                    }`}
                  >
                    APIs Externas / IA
                  </button>
                  <button
                    type="button"
                    onClick={() => setSettingsTab("local")}
                    className={`rounded-full px-3 py-1 font-medium transition ${
                      settingsTab === "local"
                        ? "bg-white text-zinc-950"
                        : "text-white/60 hover:text-white"
                    }`}
                  >
                    Motores Locales
                  </button>
                </div>
                <button
                  type="button"
                  onClick={() => setShowSettings(false)}
                  className="flex h-8 w-8 items-center justify-center rounded-full bg-white/10 text-white/75 hover:bg-white/20"
                >
                  <X className="h-4 w-4" />
                </button>
              </div>
            </div>

            {settingsTab === "providers" ? (
              <div className="space-y-4">
                {rememberedProviderId && (
                  <div className="flex items-center justify-between rounded-xl border border-amber-400/30 bg-amber-400/10 px-3 py-2 text-[11px] text-amber-200">
                    <span>
                      Recordando proveedor para esta sesión:{" "}
                      <strong>
                        {providers.find((p) => p.id === rememberedProviderId)?.name ??
                          rememberedProviderId}
                      </strong>
                    </span>
                    <button
                      type="button"
                      onClick={() => setRememberedProviderId(null)}
                      className="underline hover:text-white"
                    >
                      Volver a preguntar siempre
                    </button>
                  </div>
                )}

                {/* Existing Providers */}
                <div className="space-y-2">
                  {providers.map((p) => {
                    const isLocal = p.kind === "local_vulkan";
                    const tr = testResults[p.id];
                    return (
                      <div
                        key={p.id}
                        className="rounded-2xl border border-white/10 bg-black/30 p-3 space-y-2"
                      >
                        <div className="flex flex-wrap items-center justify-between gap-2">
                          <div className="flex items-center gap-2.5 min-w-0">
                            {isLocal ? (
                              <Cpu className="h-4 w-4 shrink-0 text-emerald-300" />
                            ) : (
                              <Cloud className="h-4 w-4 shrink-0 text-sky-300" />
                            )}
                            <div className="min-w-0">
                              <p className="truncate text-xs font-semibold text-white">
                                {p.name}
                              </p>
                              <p className="truncate font-mono text-[10px] text-white/50">
                                {p.model}
                                {p.api_key_preview ? ` · Key ${p.api_key_preview}` : ""}
                              </p>
                            </div>
                          </div>

                          <div className="flex items-center gap-1.5">
                            <button
                              type="button"
                              disabled={testingId === p.id}
                              onClick={() => handleTestProvider(p.id)}
                              className="rounded-full border border-white/15 bg-white/10 px-3 py-1 text-[10px] font-medium text-white hover:bg-white/20 disabled:opacity-40"
                            >
                              {testingId === p.id ? "Probando..." : "Probar"}
                            </button>
                            {!isLocal && (
                              <>
                                <button
                                  type="button"
                                  onClick={() =>
                                    setProviderDraft({
                                      id: p.id,
                                      name: p.name,
                                      kind: p.kind,
                                      base_url: p.base_url,
                                      model: p.model,
                                      api_key: "",
                                      inCost: p.input_cost_per_million?.toString() ?? "",
                                      outCost: p.output_cost_per_million?.toString() ?? "",
                                    })
                                  }
                                  className="rounded-full border border-white/12 bg-white/5 px-2.5 py-1 text-[10px] text-white/75 hover:text-white"
                                >
                                  Editar
                                </button>
                                <button
                                  type="button"
                                  onClick={() => handleDeleteProvider(p.id)}
                                  className="flex h-6 w-6 items-center justify-center rounded-full border border-rose-400/30 bg-rose-500/10 text-rose-300 hover:bg-rose-500/25"
                                  title="Eliminar proveedor"
                                >
                                  <Trash2 className="h-3 w-3" />
                                </button>
                              </>
                            )}
                          </div>
                        </div>

                        {tr && (
                          <p
                            className={`text-[10px] font-mono ${
                              tr.ok ? "text-emerald-300" : "text-rose-300"
                            }`}
                          >
                            {tr.ok ? "OK" : "ERROR"} ({tr.latency_ms} ms): {tr.message}
                          </p>
                        )}
                      </div>
                    );
                  })}
                </div>

                {/* Add / Edit External API Form */}
                <div className="rounded-2xl border border-white/12 bg-white/[0.03] p-4 space-y-3">
                  <div className="flex flex-wrap items-center justify-between gap-2">
                    <span className="text-xs font-semibold text-white">
                      {providerDraft.id ? "Editar proveedor externo" : "Añadir API externa"}
                    </span>
                    <div className="flex flex-wrap gap-1.5">
                      {PROVIDER_PRESETS.map((pr) => (
                        <button
                          key={pr.label}
                          type="button"
                          onClick={() =>
                            setProviderDraft({
                              id: "",
                              name: pr.name,
                              kind: pr.kind,
                              base_url: pr.base_url,
                              model: pr.model,
                              api_key: "",
                              inCost: pr.inCost,
                              outCost: pr.outCost,
                            })
                          }
                          className="rounded-full border border-white/12 bg-white/5 px-2.5 py-0.5 text-[10px] text-white/75 hover:border-amber-400/50 hover:text-white"
                        >
                          {pr.label}
                        </button>
                      ))}
                    </div>
                  </div>

                  <div className="grid grid-cols-1 gap-2.5 text-xs sm:grid-cols-2">
                    <label className="space-y-1">
                      <span className="text-white/55">Nombre</span>
                      <input
                        type="text"
                        value={providerDraft.name}
                        onChange={(e) =>
                          setProviderDraft({ ...providerDraft, name: e.target.value })
                        }
                        className="w-full rounded-xl border border-white/12 bg-black/40 px-3 py-2 text-white"
                      />
                    </label>
                    <label className="space-y-1">
                      <span className="text-white/55">Tipo de API</span>
                      <select
                        value={providerDraft.kind}
                        onChange={(e) =>
                          setProviderDraft({
                            ...providerDraft,
                            kind: e.target.value as AiProviderKind,
                          })
                        }
                        className="w-full rounded-xl border border-white/12 bg-black/40 px-3 py-2 text-white"
                      >
                        <option value="gemini" className="bg-zinc-900">
                          Google Gemini (Interactions API)
                        </option>
                        <option value="open_ai_compatible" className="bg-zinc-900">
                          OpenAI-compatible (OpenRouter / Groq / Custom)
                        </option>
                      </select>
                    </label>
                    <label className="space-y-1">
                      <span className="text-white/55">URL Base</span>
                      <input
                        type="text"
                        value={providerDraft.base_url}
                        onChange={(e) =>
                          setProviderDraft({ ...providerDraft, base_url: e.target.value })
                        }
                        className="w-full rounded-xl border border-white/12 bg-black/40 px-3 py-2 text-white font-mono text-[11px]"
                      />
                    </label>
                    <label className="space-y-1">
                      <span className="text-white/55">Modelo</span>
                      <input
                        type="text"
                        value={providerDraft.model}
                        onChange={(e) =>
                          setProviderDraft({ ...providerDraft, model: e.target.value })
                        }
                        className="w-full rounded-xl border border-white/12 bg-black/40 px-3 py-2 text-white font-mono text-[11px]"
                      />
                    </label>
                    <label className="space-y-1 sm:col-span-2">
                      <span className="text-white/55">
                        API Key {providerDraft.id ? "(déjalo vacío para mantener la guardada)" : ""}
                      </span>
                      <input
                        type="password"
                        value={providerDraft.api_key}
                        onChange={(e) =>
                          setProviderDraft({ ...providerDraft, api_key: e.target.value })
                        }
                        placeholder="AIza... / sk-..."
                        className="w-full rounded-xl border border-white/12 bg-black/40 px-3 py-2 text-white font-mono text-[11px]"
                      />
                    </label>
                    <label className="space-y-1">
                      <span className="text-white/55">Coste Input USD / 1M tok (opcional)</span>
                      <input
                        type="number"
                        step="0.01"
                        value={providerDraft.inCost}
                        onChange={(e) =>
                          setProviderDraft({ ...providerDraft, inCost: e.target.value })
                        }
                        placeholder="0.50"
                        className="w-full rounded-xl border border-white/12 bg-black/40 px-3 py-2 text-white"
                      />
                    </label>
                    <label className="space-y-1">
                      <span className="text-white/55">Coste Output USD / 1M tok (opcional)</span>
                      <input
                        type="number"
                        step="0.01"
                        value={providerDraft.outCost}
                        onChange={(e) =>
                          setProviderDraft({ ...providerDraft, outCost: e.target.value })
                        }
                        placeholder="3.00"
                        className="w-full rounded-xl border border-white/12 bg-black/40 px-3 py-2 text-white"
                      />
                    </label>
                  </div>

                  <div className="flex justify-end gap-2">
                    {providerDraft.id && (
                      <button
                        type="button"
                        onClick={() => setProviderDraft({ ...providerDraft, id: "", api_key: "" })}
                        className="rounded-full border border-white/12 bg-white/5 px-3 py-1.5 text-xs text-white/75"
                      >
                        Cancelar edición
                      </button>
                    )}
                    <button
                      type="button"
                      onClick={handleSaveProvider}
                      className="liquid-btn-primary inline-flex items-center gap-1.5 rounded-full px-4 py-1.5 text-xs font-bold"
                    >
                      <Plus className="h-3.5 w-3.5" />
                      {providerDraft.id ? "Actualizar proveedor" : "Guardar proveedor"}
                    </button>
                  </div>
                </div>
              </div>
            ) : (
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
            )}
          </div>
        </div>
      )}
    </div>
  );
}
