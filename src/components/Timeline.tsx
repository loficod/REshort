import { AlertTriangle, CheckCircle2, Scissors } from "lucide-react";
import { formatMs, MAX_REEL_MS, MIN_REEL_MS, ResolvedClip } from "../types";

interface TimelineProps {
  clip: ResolvedClip;
  vodDurationMs: number;
  onChangeRange: (startMs: number, endMs: number) => void;
}

export function Timeline({ clip, vodDurationMs, onChangeRange }: TimelineProps) {
  const maxMs = Math.max(vodDurationMs, clip.end_ms + 10_000, MAX_REEL_MS);
  const windowMin = Math.max(0, clip.start_ms - 30_000);
  const windowMax = Math.min(maxMs, Math.max(clip.end_ms + 30_000, clip.start_ms + MAX_REEL_MS));
  const durationMs = Math.max(0, clip.end_ms - clip.start_ms);

  const isTooShort = durationMs < MIN_REEL_MS;
  const isTooLong = durationMs > MAX_REEL_MS;
  const inReelRule = !isTooShort && !isTooLong;

  const nudgeStart = (deltaMs: number) => {
    const nextStart = Math.max(0, Math.min(clip.end_ms - 500, clip.start_ms + deltaMs));
    onChangeRange(nextStart, clip.end_ms);
  };

  const nudgeEnd = (deltaMs: number) => {
    const nextEnd = Math.min(maxMs, Math.max(clip.start_ms + 500, clip.end_ms + deltaMs));
    onChangeRange(clip.start_ms, nextEnd);
  };

  const snapToReelRule = () => {
    if (isTooLong) {
      onChangeRange(clip.start_ms, Math.min(maxMs, clip.start_ms + MAX_REEL_MS));
    } else if (isTooShort) {
      const targetEnd = Math.min(maxMs, clip.start_ms + MIN_REEL_MS);
      const deficit = MIN_REEL_MS - (targetEnd - clip.start_ms);
      const targetStart = Math.max(0, clip.start_ms - deficit);
      onChangeRange(targetStart, targetEnd);
    }
  };

  const rangeSpan = Math.max(1, windowMax - windowMin);
  const leftPct = ((clip.start_ms - windowMin) / rangeSpan) * 100;
  const widthPct = ((clip.end_ms - clip.start_ms) / rangeSpan) * 100;

  return (
    <div className="liquid-glass-soft rounded-2xl p-4">
      <div className="flex flex-wrap items-center justify-between gap-2">
        <div className="flex items-center gap-2 text-xs font-semibold text-white">
          <Scissors className="h-3.5 w-3.5 text-amber-300" />
          Recorte fino · {clip.candidate.id}
        </div>

        <div className="flex flex-wrap items-center gap-2">
          <span
            className={`inline-flex items-center gap-1 rounded-full border px-2.5 py-0.5 font-mono text-[11px] font-semibold ${
              inReelRule
                ? "border-emerald-400/35 bg-emerald-400/12 text-emerald-200"
                : "border-amber-400/45 bg-amber-400/15 text-amber-200"
            }`}
          >
            {inReelRule ? (
              <CheckCircle2 className="h-3 w-3" />
            ) : (
              <AlertTriangle className="h-3 w-3" />
            )}
            {(durationMs / 1000).toFixed(1)}s · Regla 30–90s
          </span>

          {!inReelRule && (
            <button
              type="button"
              onClick={snapToReelRule}
              className="rounded-full border border-amber-400/40 bg-amber-400/20 px-2.5 py-0.5 text-[10px] font-semibold text-amber-100 hover:bg-amber-400 hover:text-zinc-950 transition"
            >
              Ajustar a {isTooShort ? "30s" : "90s"}
            </button>
          )}

          <span className="font-mono text-[11px] text-white/40">
            (#{clip.candidate.start_seg_id} → #{clip.candidate.end_seg_id})
          </span>
        </div>
      </div>

      {/* Liquid glass visual trim bar */}
      <div className="relative mt-3 h-8 w-full overflow-hidden rounded-xl border border-white/10 bg-black/40">
        <div
          className={`absolute top-0 bottom-0 border-x-2 ${
            inReelRule
              ? "bg-gradient-to-r from-emerald-400/25 via-amber-400/20 to-emerald-400/25 border-emerald-300"
              : "bg-gradient-to-r from-amber-400/30 via-orange-400/25 to-rose-400/30 border-amber-300"
          }`}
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
                onClick={() => nudgeStart(-1000)}
                className="rounded-full bg-white/10 px-2 py-0.5 text-[10px] text-white/80 hover:bg-white/20"
              >
                -1s
              </button>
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
              <button
                type="button"
                onClick={() => nudgeEnd(1000)}
                className="rounded-full bg-white/10 px-2 py-0.5 text-[10px] text-white/80 hover:bg-white/20"
              >
                +1s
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
