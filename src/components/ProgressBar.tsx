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
    ? `Editando ${batchProgress!.clip_id} (${batchProgress!.clip_index}/${batchProgress!.total_clips}) · ~${batchProgress!.overall_percent.toFixed(0)}%${
        batchProgress!.speed ? ` · ${batchProgress!.speed}` : ""
      }${etaText ? ` · ${etaText}` : ""}`
    : jobStatus?.message ?? "Listo · 100% local en tu RX 9060 XT (Vulkan + AMD AMF)";

  return (
    <footer className="liquid-glass mx-4 mb-3 rounded-2xl px-4 py-2.5">
      <div className="flex items-center justify-between gap-4">
        <div className="flex items-center gap-2.5 min-w-0">
          <Activity
            className={`h-4 w-4 shrink-0 ${
              busy ? "animate-pulse text-amber-300" : "text-emerald-400"
            }`}
          />
          {stageBadge && (
            <span className="shrink-0 rounded-full border border-amber-400/35 bg-amber-400/15 px-2.5 py-0.5 text-[10px] font-semibold uppercase tracking-wide text-amber-200">
              {stageBadge}
            </span>
          )}
          <span className="truncate text-xs text-white/80">{label}</span>
        </div>

        <div className="flex items-center gap-3 shrink-0">
          <button
            type="button"
            onClick={onToggleLogs}
            className={`inline-flex items-center gap-1.5 rounded-full border px-3 py-1 text-[11px] font-medium transition-colors ${
              showLogs
                ? "border-amber-400/50 bg-amber-400/15 text-amber-200"
                : "border-white/12 bg-white/5 text-white/60 hover:text-white"
            }`}
          >
            <Terminal className="h-3 w-3" />
            Logs ({logCount})
          </button>

          <div className="h-2 w-44 overflow-hidden rounded-full bg-white/10">
            <div
              className="h-full rounded-full bg-gradient-to-r from-amber-400 via-orange-400 to-rose-400 transition-all duration-200"
              style={{ width: `${Math.max(0, Math.min(100, percent))}%` }}
            />
          </div>
          <span className="w-10 text-right font-mono text-xs text-white/80">
            {percent.toFixed(0)}%
          </span>
          {busy && jobStatus?.job_id && (
            <button
              type="button"
              onClick={onCancel}
              className="inline-flex items-center gap-1 rounded-full border border-rose-400/40 bg-rose-500/15 px-3 py-1 text-[11px] font-semibold text-rose-200 hover:bg-rose-500/25"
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
