import { Scissors } from "lucide-react";
import { formatMs, ResolvedClip } from "../types";

interface TimelineProps {
  clip: ResolvedClip;
  vodDurationMs: number;
  onChangeRange: (startMs: number, endMs: number) => void;
}

export function Timeline({ clip, vodDurationMs, onChangeRange }: TimelineProps) {
  const maxMs = Math.max(vodDurationMs, clip.end_ms + 10_000, 60_000);
  // Window around the clip for comfortable fine trimming (+/- 30s).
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
    <div className="rounded-xl border border-zinc-800 bg-zinc-900/70 p-4">
      <div className="flex items-center justify-between">
        <div className="flex items-center gap-2 text-xs font-semibold uppercase tracking-wider text-zinc-400">
          <Scissors className="h-3.5 w-3.5 text-amber-400" />
          Ajuste fino de corte
        </div>
        <div className="font-mono text-xs text-zinc-300">
          Duración: <span className="text-amber-400">{(durationMs / 1000).toFixed(2)}s</span>
          <span className="ml-2 text-zinc-500">
            (#{clip.candidate.start_seg_id} → #{clip.candidate.end_seg_id})
          </span>
        </div>
      </div>

      {/* Visual trim bar */}
      <div className="relative mt-3 h-7 w-full overflow-hidden rounded-lg bg-zinc-950 border border-zinc-800">
        <div
          className="absolute top-0 bottom-0 bg-amber-500/25 border-x-2 border-amber-400"
          style={{
            left: `${Math.max(0, Math.min(100, leftPct))}%`,
            width: `${Math.max(2, Math.min(100 - leftPct, widthPct))}%`,
          }}
        />
        <div className="relative flex h-full items-center justify-between px-2 font-mono text-[10px] text-zinc-500">
          <span>{formatMs(windowMin)}</span>
          <span className="text-amber-200 font-semibold">
            {formatMs(clip.start_ms)} — {formatMs(clip.end_ms)}
          </span>
          <span>{formatMs(windowMax)}</span>
        </div>
      </div>

      <div className="mt-3 grid grid-cols-1 gap-3 sm:grid-cols-2">
        <div className="space-y-1.5">
          <div className="flex items-center justify-between text-xs">
            <span className="text-zinc-400">Inicio: {formatMs(clip.start_ms)}</span>
            <div className="flex gap-1">
              <button
                type="button"
                onClick={() => nudgeStart(-500)}
                className="rounded bg-zinc-800 px-1.5 py-0.5 text-[11px] hover:bg-zinc-700"
              >
                -0.5s
              </button>
              <button
                type="button"
                onClick={() => nudgeStart(500)}
                className="rounded bg-zinc-800 px-1.5 py-0.5 text-[11px] hover:bg-zinc-700"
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
            className="w-full accent-amber-500"
          />
        </div>

        <div className="space-y-1.5">
          <div className="flex items-center justify-between text-xs">
            <span className="text-zinc-400">Fin: {formatMs(clip.end_ms)}</span>
            <div className="flex gap-1">
              <button
                type="button"
                onClick={() => nudgeEnd(-500)}
                className="rounded bg-zinc-800 px-1.5 py-0.5 text-[11px] hover:bg-zinc-700"
              >
                -0.5s
              </button>
              <button
                type="button"
                onClick={() => nudgeEnd(500)}
                className="rounded bg-zinc-800 px-1.5 py-0.5 text-[11px] hover:bg-zinc-700"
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
            className="w-full accent-amber-500"
          />
        </div>
      </div>
    </div>
  );
}
