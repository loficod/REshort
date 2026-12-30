import { Scissors } from "lucide-react";
import { formatMs, ResolvedClip } from "../types";

interface TimelineProps {
  clip: ResolvedClip;
  vodDurationMs: number;
  onChangeRange: (startMs: number, endMs: number) => void;
}

export function Timeline({ clip, vodDurationMs, onChangeRange }: TimelineProps) {
  const maxMs = Math.max(vodDurationMs, clip.end_ms + 10_000, 60_000);
  const windowMin = Math.max(0, clip.start_ms - 30_000);
  const windowMax = Math.min(maxMs, clip.end_ms + 30_000);
  const durationMs = Math.max(0, clip.end_ms - clip.start_ms);

  const nudgeStart = (deltaMs: number) => {
    const nextStart = Math.max(0, Math.min(clip.end_ms - 500, clip.start_ms + deltaMs));
    onChangeRange(nextStart, clip.end_ms);
  };

  const nudgeEnd = (deltaMs: number) => {
    const nextEnd = Math.min(maxMs, Math.max(clip.start_ms + 500, clip.end_ms + deltaMs));
    onChangeRange(clip.start_ms, nextEnd);
  };

  const rangeSpan = Math.max(1, windowMax - windowMin);
  const leftPct = ((clip.start_ms - windowMin) / rangeSpan) * 100;
  const widthPct = ((clip.end_ms - clip.start_ms) / rangeSpan) * 100;

  return (
    <div className="liquid-glass-soft rounded-2xl p-4">
      <div className="flex items-center justify-between">
        <div className="flex items-center gap-2 text-xs font-semibold text-white">
          <Scissors className="h-3.5 w-3.5 text-amber-300" />
          Recorte fino · {clip.candidate.id}
        </div>
        <div className="font-mono text-xs text-white/75">
          Duración: <span className="text-amber-300">{(durationMs / 1000).toFixed(2)}s</span>
          <span className="ml-2 text-white/40">
            (#{clip.candidate.start_seg_id} → #{clip.candidate.end_seg_id})
          </span>
        </div>
      </div>

      {/* Liquid glass visual trim bar */}
      <div className="relative mt-3 h-8 w-full overflow-hidden rounded-xl border border-white/10 bg-black/40">
        <div
          className="absolute top-0 bottom-0 bg-gradient-to-r from-amber-400/30 via-orange-400/25 to-rose-400/30 border-x-2 border-amber-300"
          style={{
            left: `${Math.max(0, Math.min(100, leftPct))}%`,
            width: `${Math.max(2, Math.min(100 - leftPct, widthPct))}%`,
          }}
        />
        <div className="relative flex h-full items-center justify-between px-3 font-mono text-[10px] text-white/45">
          <span>{formatMs(windowMin)}</span>
          <span className="text-amber-200 font-semibold">
            {formatMs(clip.start_ms)} — {formatMs(clip.end_ms)}
          </span>
          <span>{formatMs(windowMax)}</span>
        </div>
      </div>

      <div className="mt-3 grid grid-cols-1 gap-3 sm:grid-cols-2">
        <div className="space-y-1.5">
          <div className="flex items-center justify-between text-[11px]">
            <span className="text-white/60">Inicio: {formatMs(clip.start_ms)}</span>
            <div className="flex gap-1">
              <button
                type="button"
                onClick={() => nudgeStart(-500)}
                className="rounded-full bg-white/10 px-2 py-0.5 text-[10px] text-white/80 hover:bg-white/20"
              >
                -0.5s
              </button>
              <button
                type="button"
                onClick={() => nudgeStart(500)}
                className="rounded-full bg-white/10 px-2 py-0.5 text-[10px] text-white/80 hover:bg-white/20"
              >
                +0.5s
              </button>
            </div>
          </div>
          <input
            type="range"
            min={windowMin}
            max={Math.max(windowMin + 500, clip.end_ms - 500)}
            step={100}
            value={clip.start_ms}
            onChange={(e) => onChangeRange(Number(e.target.value), clip.end_ms)}
            className="liquid-slider w-full"
          />
        </div>

        <div className="space-y-1.5">
          <div className="flex items-center justify-between text-[11px]">
            <span className="text-white/60">Fin: {formatMs(clip.end_ms)}</span>
            <div className="flex gap-1">
              <button
                type="button"
                onClick={() => nudgeEnd(-500)}
                className="rounded-full bg-white/10 px-2 py-0.5 text-[10px] text-white/80 hover:bg-white/20"
              >
                -0.5s
              </button>
              <button
                type="button"
                onClick={() => nudgeEnd(500)}
                className="rounded-full bg-white/10 px-2 py-0.5 text-[10px] text-white/80 hover:bg-white/20"
              >
                +0.5s
              </button>
            </div>
          </div>
          <input
            type="range"
            min={Math.min(windowMax - 500, clip.start_ms + 500)}
            max={windowMax}
            step={100}
            value={clip.end_ms}
            onChange={(e) => onChangeRange(clip.start_ms, Number(e.target.value))}
            className="liquid-slider w-full"
          />
        </div>
      </div>
    </div>
  );
}
