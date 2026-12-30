import { Activity, Terminal, XCircle } from "lucide-react";
import { ExportBatchProgressEvent, FfmpegProgress, formatEta, JobStatusEvent } from "../types";

interface ProgressBarProps {
  jobStatus: JobStatusEvent | null;
  ffmpegProgress: FfmpegProgress | null;
  batchProgress: ExportBatchProgressEvent | null;
  busy: boolean;
  logCount: number;
  showLogs: boolean;
  onToggleLogs: () => void;
  onCancel: () => void;
}

const STAGE_LABELS: Record<string, string> = {
  ingest: "Ingesta",
  audio: "Audio / RMS",
  transcribe: "Whisper Vulkan",
  rank: "Qwen3 Map-Reduce",
  export: "Editando AMF",
  done: "Listo",
};

export function ProgressBar({
  jobStatus,
  ffmpegProgress,
  batchProgress,
  busy,
  logCount,
  showLogs,
  onToggleLogs,
  onCancel,
}: ProgressBarProps) {
  const isExporting = Boolean(batchProgress && !batchProgress.finished);
  const percent = isExporting
    ? batchProgress!.overall_percent
    : ffmpegProgress && !ffmpegProgress.finished
      ? ffmpegProgress.percent
      : jobStatus?.progress_percent ?? 0;

  const etaText = isExporting ? formatEta(batchProgress!.eta_seconds) : "";
  const stageBadge = jobStatus?.stage ? STAGE_LABELS[jobStatus.stage] ?? jobStatus.stage : null;

  const label = isExporting
    ? `Editando ${batchProgress!.clip_id} (${batchProgress!.clip_index}/${batchProgress!.total_clips}) · ${batchProgress!.overall_percent.toFixed(1)}%${
        batchProgress!.speed ? ` · ${batchProgress!.speed}` : ""
      }${etaText ? ` · ${etaText}` : ""}`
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
          {stageBadge && (
            <span className="shrink-0 rounded bg-zinc-800 px-2 py-0.5 text-[10px] font-semibold uppercase tracking-wide text-amber-300">
              {stageBadge}
            </span>
          )}
          <span className="truncate text-xs text-zinc-300">{label}</span>
        </div>

        <div className="flex items-center gap-3 shrink-0">
          <button
            type="button"
            onClick={onToggleLogs}
            className={`inline-flex items-center gap-1.5 rounded-md border px-2.5 py-1 text-xs font-medium transition-colors ${
              showLogs
                ? "border-amber-500/50 bg-amber-500/15 text-amber-300"
                : "border-zinc-800 bg-zinc-900 text-zinc-400 hover:text-zinc-200"
            }`}
          >
            <Terminal className="h-3.5 w-3.5" />
            Logs ({logCount})
          </button>

          <div className="h-2.5 w-48 overflow-hidden rounded-full bg-zinc-800">
            <div
              className="h-full bg-gradient-to-r from-amber-500 to-orange-400 transition-all duration-200"
              style={{ width: `${Math.max(0, Math.min(100, percent))}%` }}
            />
          </div>
          <span className="w-12 text-right font-mono text-xs text-zinc-300">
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
