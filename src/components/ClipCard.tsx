import { CheckSquare, Flame, Play, Square } from "lucide-react";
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
      ? "bg-amber-500/15 text-amber-300 border-amber-500/40"
      : score >= 70
        ? "bg-emerald-500/15 text-emerald-300 border-emerald-500/40"
        : "bg-zinc-800 text-zinc-300 border-zinc-700";

  return (
    <div
      onClick={onSelect}
      className={`group cursor-pointer rounded-xl border p-3.5 transition-all ${
        active
          ? "border-amber-500/70 bg-zinc-900 shadow-lg shadow-amber-500/5"
          : "border-zinc-800 bg-zinc-900/50 hover:border-zinc-700 hover:bg-zinc-900"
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
            className="text-zinc-400 hover:text-amber-400 transition-colors"
            title="Incluir en exportación por lotes"
          >
            {checked ? (
              <CheckSquare className="h-4 w-4 text-amber-400" />
            ) : (
              <Square className="h-4 w-4" />
            )}
          </button>
          <span className="font-mono text-xs text-zinc-500">{clip.candidate.id}</span>
          <span className="rounded bg-zinc-800 px-1.5 py-0.5 text-[10px] font-medium text-zinc-300">
            {clip.candidate.aspect_ratio}
          </span>
        </div>

        <span
          className={`inline-flex items-center gap-1 rounded-full border px-2 py-0.5 text-xs font-semibold ${scoreTone}`}
        >
          <Flame className="h-3 w-3" />
          {score}
        </span>
      </div>

      <h3 className="mt-2 text-sm font-semibold text-zinc-100 leading-snug">
        {clip.candidate.title}
      </h3>
      <p className="mt-1 text-xs text-amber-200/90 italic">
        “{clip.candidate.hook}”
      </p>
      <p className="mt-1.5 line-clamp-2 text-xs text-zinc-400">
        {clip.candidate.reason}
      </p>

      <div className="mt-3 flex items-center justify-between border-t border-zinc-800/80 pt-2.5 text-xs">
        <div className="font-mono text-zinc-400">
          {formatMs(clip.start_ms)} – {formatMs(clip.end_ms)}{" "}
          <span className="text-zinc-500">({durationSec}s)</span>
        </div>

        <button
          type="button"
          onClick={(e) => {
            e.stopPropagation();
            onPreview();
          }}
          className="inline-flex items-center gap-1 rounded-md bg-zinc-800 px-2.5 py-1 text-xs font-medium text-zinc-200 hover:bg-amber-500 hover:text-zinc-950 transition-colors"
        >
          <Play className="h-3 w-3 fill-current" />
          Preview
        </button>
      </div>
    </div>
  );
}
