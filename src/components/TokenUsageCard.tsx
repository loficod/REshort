import { Coins, Cpu, Cloud, Layers } from "lucide-react";
import { formatTokenCount, TokenUsageReport } from "../types";

interface TokenUsageCardProps {
  usage: TokenUsageReport;
}

const STAGE_NAME: Record<string, string> = {
  map: "Análisis (Map)",
  reduce: "Ranking (Reduce)",
  subtitles_ai: "Subtítulos IA",
};

export function TokenUsageCard({ usage }: TokenUsageCardProps) {
  const isLocal = usage.provider_kind === "local_vulkan";
  const costText = isLocal
    ? "Gratis · Local"
    : usage.estimated_cost_usd !== null
      ? `~$${usage.estimated_cost_usd.toFixed(4)} USD`
      : "Coste no configurado";

  return (
    <div className="liquid-glass-soft rounded-2xl p-3.5 space-y-2.5">
      <div className="flex flex-wrap items-center justify-between gap-2">
        <div className="flex items-center gap-2 min-w-0">
          <div
            className={`flex h-7 w-7 shrink-0 items-center justify-center rounded-xl border ${
              isLocal
                ? "border-emerald-400/35 bg-emerald-400/15 text-emerald-300"
                : "border-sky-400/35 bg-sky-400/15 text-sky-300"
            }`}
          >
            {isLocal ? <Cpu className="h-3.5 w-3.5" /> : <Cloud className="h-3.5 w-3.5" />}
          </div>
          <div className="min-w-0">
            <p className="truncate text-xs font-semibold text-white">
              Tokens consumidos · {usage.provider_name}
            </p>
            <p className="truncate font-mono text-[10px] text-white/45">
              {usage.model} · {usage.analyze_calls + usage.subtitle_ai_calls} llamada(s)
            </p>
          </div>
        </div>

        <div className="flex items-center gap-2">
          <span className="inline-flex items-center gap-1 rounded-full border border-amber-400/35 bg-amber-400/12 px-2.5 py-0.5 font-mono text-[11px] font-bold text-amber-200">
            <Coins className="h-3 w-3" />
            {formatTokenCount(usage.total.total_tokens)} tok
          </span>
          <span
            className={`rounded-full border px-2.5 py-0.5 text-[10px] font-semibold ${
              isLocal
                ? "border-emerald-400/35 bg-emerald-400/12 text-emerald-200"
                : "border-white/15 bg-white/8 text-white/80"
            }`}
          >
            {costText}
          </span>
        </div>
      </div>

      {/* Breakdown metrics */}
      <div className="grid grid-cols-2 gap-2 text-[11px] sm:grid-cols-4">
        <div className="rounded-xl border border-white/8 bg-black/25 px-2.5 py-1.5">
          <p className="text-[10px] text-white/45">Entrada</p>
          <p className="font-mono font-semibold text-white">
            {formatTokenCount(usage.total.input_tokens)}
          </p>
        </div>
        <div className="rounded-xl border border-white/8 bg-black/25 px-2.5 py-1.5">
          <p className="text-[10px] text-white/45">Salida</p>
          <p className="font-mono font-semibold text-white">
            {formatTokenCount(usage.total.output_tokens)}
          </p>
        </div>
        <div className="rounded-xl border border-white/8 bg-black/25 px-2.5 py-1.5">
          <p className="text-[10px] text-white/45">Pensamiento</p>
          <p className="font-mono font-semibold text-sky-200">
            {formatTokenCount(usage.total.thought_tokens)}
          </p>
        </div>
        <div className="rounded-xl border border-white/8 bg-black/25 px-2.5 py-1.5">
          <p className="text-[10px] text-white/45">Caché</p>
          <p className="font-mono font-semibold text-emerald-200">
            {formatTokenCount(usage.total.cached_tokens)}
          </p>
        </div>
      </div>

      {usage.by_stage.length > 0 && (
        <div className="flex flex-wrap items-center gap-1.5 pt-0.5">
          <Layers className="h-3 w-3 text-white/40" />
          {usage.by_stage.map((s) => (
            <span
              key={s.stage}
              className="rounded-full border border-white/10 bg-white/[0.04] px-2 py-0.5 font-mono text-[10px] text-white/65"
            >
              {STAGE_NAME[s.stage] ?? s.stage}: {formatTokenCount(s.usage.total_tokens)} ({s.calls}×)
            </span>
          ))}
        </div>
      )}
    </div>
  );
}
