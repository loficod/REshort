import { CheckCircle2, Circle, Flame, Play } from "lucide-react";
import { formatMs, ResolvedClip } from "../types";

interface ClipCardProps {
  clip: ResolvedClip;
  active: boolean;
  checked: boolean;
  onSelect: () => void;
  onToggleCheck: () => void;
  onPreview: () => void;
}

export function ClipCard({
  clip,
  active,
  checked,
  onSelect,
  onToggleCheck,
  onPreview,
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
          ? "border-amber-400/60 bg-white/[0.09] shadow-[0_12px_32px_-12px_rgba(255,155,70,0.35)]"
          : "border-white/10 bg-white/[0.035] hover:border-white/20 hover:bg-white/[0.06]"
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
            className="text-white/45 hover:text-amber-300 transition-colors"
            title="Incluir en exportación por lotes"
          >
            {checked ? (
              <CheckCircle2 className="h-4.5 w-4.5 text-amber-300" />
            ) : (
              <Circle className="h-4.5 w-4.5" />
            )}
          </button>
          <span className="font-mono text-[11px] text-white/45">{clip.candidate.id}</span>
          <span className="rounded-full bg-white/10 px-2 py-0.5 text-[10px] font-medium text-white/75">
            {clip.candidate.aspect_ratio}
          </span>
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

      <div className="mt-3 flex items-center justify-between border-t border-white/10 pt-2.5 text-xs">
        <div className="font-mono text-[11px] text-white/60">
          {formatMs(clip.start_ms)} – {formatMs(clip.end_ms)}{" "}
          <span className="text-white/35">({durationSec}s)</span>
        </div>

        <button
          type="button"
          onClick={(e) => {
            e.stopPropagation();
            onPreview();
          }}
          className="inline-flex items-center gap-1.5 rounded-full bg-white/10 px-3 py-1 text-[11px] font-semibold text-white hover:bg-amber-400 hover:text-zinc-950 transition-colors"
        >
          <Play className="h-3 w-3 fill-current" />
          Ver Clip
        </button>
      </div>
    </div>
  );
}
