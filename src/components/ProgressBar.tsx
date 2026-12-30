import { Activity, XCircle } from "lucide-react";
import { FfmpegProgress, JobStatusEvent } from "../types";

interface ProgressBarProps {
  jobStatus: JobStatusEvent | null;
  ffmpegProgress: FfmpegProgress | null;
  busy: boolean;
  onCancel: () => void;
}

export function ProgressBar({
  jobStatus,
  ffmpegProgress,
  busy,
  onCancel,
}: ProgressBarProps) {
  const percent =
    ffmpegProgress && !ffmpegProgress.finished
      ? ffmpegProgress.percent
      : jobStatus?.progress_percent ?? 0;

  const label =
    ffmpegProgress && !ffmpegProgress.finished
      ? `FFmpeg AMF (${ffmpegProgress.clip_id}) · ${ffmpegProgress.percent.toFixed(1)}%${
          ffmpegProgress.speed ? ` · ${ffmpegProgress.speed}` : ""
        }`
      : jobStatus?.message ?? "Listo para analizar un VOD en local (Vulkan + AMD AMF)";

  return (
    <footer className="border-t border-zinc-800 bg-zinc-950/95 px-5 py-3">
      <div className="flex items-center justify-between gap-4">
        <div className="flex items-center gap-2.5 min-w-0">
          <Activity
            className={`h-4 w-4 shrink-0 ${
              busy ? "animate-pulse text-amber-400" : "text-emerald-400"
            }`}
          />
          <span className="truncate text-xs text-zinc-300">{label}</span>
        </div>

        <div className="flex items-center gap-3 shrink-0">
          <div className="h-2 w-48 overflow-hidden rounded-full bg-zinc-800">
            <div
              className="h-full bg-gradient-to-r from-amber-500 to-orange-400 transition-all duration-200"
              style={{ width: `${Math.max(0, Math.min(100, percent))}%` }}
            />
          </div>
          <span className="w-11 text-right font-mono text-xs text-zinc-400">
            {percent.toFixed(0)}%
          </span>
          {busy && jobStatus?.job_id && (
            <button
              type="button"
              onClick={onCancel}
              className="inline-flex items-center gap-1 rounded-md border border-red-500/40 bg-red-500/10 px-2.5 py-1 text-xs font-medium text-red-300 hover:bg-red-500/20"
            >
              <XCircle className="h-3.5 w-3.5" />
              Cancelar
            </button>
          )}
        </div>
      </div>
    </footer>
  );
}
