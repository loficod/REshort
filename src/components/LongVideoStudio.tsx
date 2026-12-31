import {
  ArrowDown,
  ArrowUp,
  CheckCircle2,
  Circle,
  Download,
  FileCode2,
  Film,
  Scissors,
  Sparkles,
  Volume2,
} from "lucide-react";
import {
  ChapterRole,
  formatMs,
  LongVideoPlan,
  LongVideoSettings,
  ResolvedLongChapter,
  VideoEncoder,
} from "../types";

interface LongVideoStudioProps {
  plan: LongVideoPlan | null;
  settings: LongVideoSettings;
  encoder: VideoEncoder;
  busy: boolean;
  canPlan: boolean;
  outputDir: string;
  onChangeSettings: (settings: LongVideoSettings) => void;
  onChangeEncoder: (enc: VideoEncoder) => void;
  onChangeOutputDir: (dir: string) => void;
  onPickOutputFolder: () => void;
  onPlanWithAi: () => void;
  onUpdateChapters: (chapters: ResolvedLongChapter[]) => void;
  onExportMp4: () => void;
  onExportEdl: () => void;
}

const ROLE_META: Record<ChapterRole, { label: string; cls: string }> = {
  intro_hook: {
    label: "Intro Hook",
    cls: "border-amber-400/40 bg-amber-400/15 text-amber-200",
  },
  main_act: {
    label: "Capítulo",
    cls: "border-sky-400/35 bg-sky-400/15 text-sky-200",
  },
  highlight: {
    label: "Highlight",
    cls: "border-rose-400/40 bg-rose-400/15 text-rose-200",
  },
  outro: {
    label: "Cierre",
    cls: "border-emerald-400/35 bg-emerald-400/15 text-emerald-200",
  },
};

export function LongVideoStudio({
  plan,
  settings,
  encoder,
  busy,
  canPlan,
  outputDir,
  onChangeSettings,
  onChangeEncoder,
  onChangeOutputDir,
  onPickOutputFolder,
  onPlanWithAi,
  onUpdateChapters,
  onExportMp4,
  onExportEdl,
}: LongVideoStudioProps) {
  const editedMin = plan ? plan.edited_duration_ms / 60_000 : 0;
  const savedSec = plan ? plan.silences_removed_ms / 1000 : 0;
  const inTarget =
    plan !== null &&
    plan.edited_duration_ms >= settings.min_duration_ms &&
    plan.edited_duration_ms <= settings.max_duration_ms;

  const toggleChapter = (id: string) => {
    if (!plan) return;
    onUpdateChapters(
      plan.chapters.map((c) => (c.id === id ? { ...c, enabled: !c.enabled } : c))
    );
  };

  const moveChapter = (idx: number, dir: -1 | 1) => {
    if (!plan) return;
    const target = idx + dir;
    if (target < 0 || target >= plan.chapters.length) return;
    const next = [...plan.chapters];
    [next[idx], next[target]] = [next[target], next[idx]];
    onUpdateChapters(next);
  };

  return (
    <div className="space-y-3.5">
      {/* Planner Config Card */}
      <div className="liquid-glass-soft rounded-2xl p-4 space-y-3.5">
        <div className="flex flex-wrap items-center justify-between gap-3">
          <div className="flex items-center gap-2.5">
            <div className="flex h-8 w-8 items-center justify-center rounded-xl border border-sky-400/30 bg-sky-400/15">
              <Film className="h-4 w-4 text-sky-300" />
            </div>
            <div>
              <h3 className="text-sm font-semibold text-white">
                Modo Vídeo Largo (YouTube 10–20 min)
              </h3>
              <p className="text-[11px] text-white/50">
                Arco narrativo automático, recorte de silencios y normalización -14 LUFS
              </p>
            </div>
          </div>

          <button
            type="button"
            disabled={busy || !canPlan}
            onClick={onPlanWithAi}
            className="liquid-btn-primary inline-flex items-center gap-2 rounded-full px-4 py-2 text-xs font-bold disabled:opacity-40 transition"
          >
            <Sparkles className="h-3.5 w-3.5" />
            {plan ? "Re-planificar con IA" : "Planificar 10–20 min con IA"}
          </button>
        </div>

        <div className="grid grid-cols-1 gap-2.5 sm:grid-cols-2 text-xs">
          <label className="flex items-center justify-between rounded-xl border border-white/10 bg-black/30 px-3 py-2">
            <span className="inline-flex items-center gap-2 text-white/80">
              <Scissors className="h-3.5 w-3.5 text-amber-300" />
              Recortar silencios muertos (&gt;{(settings.min_silence_ms / 1000).toFixed(1)}s)
            </span>
            <input
              type="checkbox"
              checked={settings.trim_silences}
              onChange={(e) =>
                onChangeSettings({ ...settings, trim_silences: e.target.checked })
              }
              className="h-4 w-4 accent-amber-400"
            />
          </label>

          <label className="flex items-center justify-between rounded-xl border border-white/10 bg-black/30 px-3 py-2">
            <span className="inline-flex items-center gap-2 text-white/80">
              <Volume2 className="h-3.5 w-3.5 text-emerald-300" />
              Normalizar audio (-14 LUFS)
            </span>
            <input
              type="checkbox"
              checked={settings.normalize_lufs}
              onChange={(e) =>
                onChangeSettings({ ...settings, normalize_lufs: e.target.checked })
              }
              className="h-4 w-4 accent-emerald-400"
            />
          </label>
        </div>

        <div className="grid grid-cols-2 gap-3 text-[11px]">
          <label className="space-y-1">
            <span className="flex justify-between text-white/60">
              <span>Objetivo mínimo</span>
              <span className="font-mono text-white">
                {Math.round(settings.min_duration_ms / 60_000)} min
              </span>
            </span>
            <input
              type="range"
              min={5}
              max={15}
              step={1}
              value={Math.round(settings.min_duration_ms / 60_000)}
              onChange={(e) =>
                onChangeSettings({
                  ...settings,
                  min_duration_ms: Number(e.target.value) * 60_000,
                })
              }
              className="liquid-slider w-full"
            />
          </label>
          <label className="space-y-1">
            <span className="flex justify-between text-white/60">
              <span>Objetivo máximo</span>
              <span className="font-mono text-white">
                {Math.round(settings.max_duration_ms / 60_000)} min
              </span>
            </span>
            <input
              type="range"
              min={10}
              max={30}
              step={1}
              value={Math.round(settings.max_duration_ms / 60_000)}
              onChange={(e) =>
                onChangeSettings({
                  ...settings,
                  max_duration_ms: Number(e.target.value) * 60_000,
                })
              }
              className="liquid-slider w-full"
            />
          </label>
        </div>
      </div>

      {/* Empty State or Planned Chapters */}
      {!plan ? (
        <div className="liquid-glass-soft flex flex-col items-center justify-center rounded-2xl p-10 text-center">
          <Film className="h-9 w-9 text-sky-300/60" />
          <p className="mt-3 text-sm font-semibold text-white">
            Sin borrador de vídeo largo todavía
          </p>
          <p className="mt-1 max-w-md text-xs text-white/55">
            {canPlan
              ? "Pulsa 'Planificar 10–20 min con IA' para que Qwen3 o tu API externa (Gemini/etc.) estructuren Intro Hook, capítulos y cierre automáticamente."
              : "Primero analiza un VOD (o elige uno de 'Recientes') para cargar su transcripción numerada."}
          </p>
        </div>
      ) : (
        <>
          {/* Summary Metrics */}
          <div className="liquid-glass-soft rounded-2xl p-4 space-y-3">
            <div className="flex flex-wrap items-start justify-between gap-2">
              <div className="min-w-0">
                <h4 className="truncate text-sm font-bold text-white">
                  {plan.video_title}
                </h4>
                <p className="mt-0.5 text-[11px] text-white/55">
                  {plan.video_description}
                </p>
              </div>
              <span
                className={`shrink-0 rounded-full border px-2.5 py-0.5 font-mono text-[11px] font-semibold ${
                  inTarget
                    ? "border-emerald-400/40 bg-emerald-400/15 text-emerald-200"
                    : "border-amber-400/40 bg-amber-400/15 text-amber-200"
                }`}
              >
                {editedMin.toFixed(1)} min · {plan.cuts_count} cortes
              </span>
            </div>

            <div className="grid grid-cols-3 gap-2 text-[11px]">
              <div className="rounded-xl border border-white/8 bg-black/25 px-3 py-1.5">
                <span className="text-white/45">Duración bruta</span>
                <p className="font-mono font-semibold text-white">
                  {(plan.raw_duration_ms / 60_000).toFixed(1)} min
                </p>
              </div>
              <div className="rounded-xl border border-white/8 bg-black/25 px-3 py-1.5">
                <span className="text-white/45">Silencio recortado</span>
                <p className="font-mono font-semibold text-emerald-300">
                  -{savedSec.toFixed(0)} s
                </p>
              </div>
              <div className="rounded-xl border border-white/8 bg-black/25 px-3 py-1.5">
                <span className="text-white/45">Capítulos activos</span>
                <p className="font-mono font-semibold text-amber-200">
                  {plan.chapters.filter((c) => c.enabled).length} / {plan.chapters.length}
                </p>
              </div>
            </div>

            {/* Editable Chapter List */}
            <div className="max-h-72 space-y-2 overflow-y-auto pr-1">
              {plan.chapters.map((ch, idx) => {
                const role = ROLE_META[ch.role] ?? ROLE_META.main_act;
                const durSec = ((ch.end_ms - ch.start_ms) / 1000).toFixed(0);
                return (
                  <div
                    key={ch.id}
                    className={`flex items-center justify-between gap-3 rounded-xl border p-3 transition ${
                      ch.enabled
                        ? "border-white/12 bg-white/[0.04]"
                        : "border-white/6 bg-black/20 opacity-50"
                    }`}
                  >
                    <div className="flex items-start gap-2.5 min-w-0 flex-1">
                      <button
                        type="button"
                        onClick={() => toggleChapter(ch.id)}
                        className="mt-0.5 text-white/50 hover:text-emerald-300"
                      >
                        {ch.enabled ? (
                          <CheckCircle2 className="h-4 w-4 text-emerald-300" />
                        ) : (
                          <Circle className="h-4 w-4" />
                        )}
                      </button>
                      <div className="min-w-0">
                        <div className="flex flex-wrap items-center gap-1.5">
                          <span
                            className={`rounded-full border px-2 py-0.5 text-[10px] font-semibold ${role.cls}`}
                          >
                            {role.label}
                          </span>
                          <span className="truncate text-xs font-semibold text-white">
                            {ch.title}
                          </span>
                        </div>
                        <p className="mt-0.5 text-[11px] text-white/55 line-clamp-1">
                          {ch.summary}
                        </p>
                        <p className="mt-0.5 font-mono text-[10px] text-white/40">
                          {formatMs(ch.start_ms)} – {formatMs(ch.end_ms)} ({durSec}s) · #{ch.start_seg_id}→#{ch.end_seg_id}
                        </p>
                      </div>
                    </div>

                    <div className="flex flex-col gap-1 shrink-0">
                      <button
                        type="button"
                        disabled={idx === 0}
                        onClick={() => moveChapter(idx, -1)}
                        className="rounded-lg bg-white/8 p-1 text-white/70 hover:bg-white/18 disabled:opacity-25"
                        title="Subir capítulo"
                      >
                        <ArrowUp className="h-3 w-3" />
                      </button>
                      <button
                        type="button"
                        disabled={idx === plan.chapters.length - 1}
                        onClick={() => moveChapter(idx, 1)}
                        className="rounded-lg bg-white/8 p-1 text-white/70 hover:bg-white/18 disabled:opacity-25"
                        title="Bajar capítulo"
                      >
                        <ArrowDown className="h-3 w-3" />
                      </button>
                    </div>
                  </div>
                );
              })}
            </div>
          </div>

          {/* Export Long Video Bar */}
          <div className="liquid-glass-soft rounded-2xl p-4 space-y-3">
            <div className="flex flex-wrap items-center justify-between gap-2">
              <span className="text-xs font-semibold text-white">
                Exportar Vídeo Largo 16:9 (AMD AMF) o Timeline .EDL
              </span>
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
                    onClick={() => onChangeEncoder(enc.id)}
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

            <div className="flex gap-2">
              <input
                type="text"
                value={outputDir}
                onChange={(e) => onChangeOutputDir(e.target.value)}
                className="flex-1 rounded-xl border border-white/12 bg-black/35 px-3 py-2 text-xs text-white focus:border-amber-400/60 focus:outline-none"
              />
              <button
                type="button"
                onClick={onPickOutputFolder}
                className="rounded-xl border border-white/15 bg-white/10 px-4 py-2 text-xs font-medium text-white hover:bg-white/18"
              >
                Carpeta...
              </button>
            </div>

            <div className="flex flex-col gap-2 sm:flex-row">
              <button
                type="button"
                disabled={busy || plan.cuts_count === 0}
                onClick={onExportMp4}
                className="liquid-btn-primary flex flex-1 items-center justify-center gap-2 rounded-2xl px-4 py-2.5 text-xs font-bold disabled:opacity-40"
              >
                <Download className="h-4 w-4" />
                Renderizar MP4 16:9 ({editedMin.toFixed(1)} min)
              </button>
              <button
                type="button"
                disabled={busy || plan.cuts_count === 0}
                onClick={onExportEdl}
                className="inline-flex items-center justify-center gap-2 rounded-2xl border border-white/15 bg-white/10 px-4 py-2.5 text-xs font-semibold text-white hover:bg-white/18 disabled:opacity-40"
              >
                <FileCode2 className="h-4 w-4 text-sky-300" />
                Exportar .EDL (DaVinci/CapCut)
              </button>
            </div>
          </div>
        </>
      )}
    </div>
  );
}
