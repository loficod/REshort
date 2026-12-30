import { CheckCircle2, Circle, Download, Flame, Play } from "lucide-react";
import { formatMs, ResolvedClip } from "../types";

interface ClipCardProps {
  clip: ResolvedClip;
  active: boolean;
  checked: boolean;
  busy: boolean;
  onSelect: () => void;
  onToggleCheck: () => void;
  onPreview: () => void;
  onExportSingle: () => void;
}

export function ClipCard({
  clip,
  active,
  checked,
  busy,
  onSelect,
  onToggleCheck,
  onPreview,
  onExportSingle,
}: ClipCardProps) {
  const durationSec = Math.max(0, (clip.end_ms - clip.start_ms) / 1000).toFixed(1);
  const score = clip.candidate.viral_score;

  const scoreTone =
    score >= 85
      ? "bg-amber-400/18 text-amber-200 border-amber-400/40"
      : score >= 70
        ? "bg-emerald-400/15 text-emerald-200 border-emerald-400/35"
        : "bg-white/10 text-white/75 border-white/15";

  return (
    <div
      onClick={onSelect}
      className={`group cursor-pointer rounded-2xl border p-3.5 transition-all duration-200 ${
        active
          ? "border-amber-400/65 bg-white/[0.09] shadow-[0_12px_32px_-12px_rgba(255,155,70,0.35)]"
          : checked
            ? "border-emerald-400/35 bg-white/[0.05] hover:border-emerald-400/55"
            : "border-white/10 bg-white/[0.03] opacity-80 hover:opacity-100 hover:border-white/20"
      }`}
    >
      <div className="flex items-start justify-between gap-2">
        <div className="flex items-center gap-2">
          <button
            type="button"
            onClick={(e) => {
              e.stopPropagation();
              onToggleCheck();
            }}
            className={`inline-flex items-center gap-1.5 rounded-full border px-2.5 py-0.5 text-[11px] font-medium transition-colors ${
              checked
                ? "border-emerald-400/45 bg-emerald-400/15 text-emerald-200"
                : "border-white/15 bg-white/5 text-white/55 hover:border-white/30 hover:text-white"
            }`}
            title="Marcar o desmarcar para exportación por lotes"
          >
            {checked ? (
              <CheckCircle2 className="h-3.5 w-3.5 text-emerald-300" />
            ) : (
              <Circle className="h-3.5 w-3.5" />
            )}
            {checked ? "Seleccionado" : "Incluir"}
          </button>
          <span className="font-mono text-[11px] text-white/45">{clip.candidate.id}</span>
        </div>

        <span
          className={`inline-flex items-center gap-1 rounded-full border px-2.5 py-0.5 text-[11px] font-semibold ${scoreTone}`}
        >
          <Flame className="h-3 w-3" />
          {score}
        </span>
      </div>

      <h3 className="mt-2 text-sm font-semibold text-white leading-snug">
        {clip.candidate.title}
      </h3>
      <p className="mt-1 text-xs text-amber-200/90 italic">
        “{clip.candidate.hook}”
      </p>
      <p className="mt-1.5 line-clamp-2 text-[11px] text-white/55">
        {clip.candidate.reason}
      </p>

      <div className="mt-3 flex flex-wrap items-center justify-between gap-2 border-t border-white/10 pt-2.5 text-xs">
        <div className="font-mono text-[11px] text-white/60">
          {formatMs(clip.start_ms)} – {formatMs(clip.end_ms)}{" "}
          <span className="text-white/35">({durationSec}s)</span>
        </div>

        <div className="flex items-center gap-1.5">
          <button
            type="button"
            onClick={(e) => {
              e.stopPropagation();
              onPreview();
            }}
            className="inline-flex items-center gap-1 rounded-full bg-white/10 px-2.5 py-1 text-[11px] font-semibold text-white hover:bg-white/20 transition-colors"
          >
            <Play className="h-3 w-3 fill-current" />
            Ver
          </button>
          <button
            type="button"
            disabled={busy}
            onClick={(e) => {
              e.stopPropagation();
              onExportSingle();
            }}
            className="inline-flex items-center gap-1 rounded-full bg-amber-400/20 border border-amber-400/40 px-2.5 py-1 text-[11px] font-semibold text-amber-200 hover:bg-amber-400 hover:text-zinc-950 disabled:opacity-40 transition-colors"
            title="Exportar únicamente este clip ahora"
          >
            <Download className="h-3 w-3" />
            Exportar
          </button>
        </div>
      </div>
    </div>
  );
}
