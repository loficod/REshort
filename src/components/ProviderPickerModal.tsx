import { Cloud, Cpu, Settings2, Sparkles, X, Zap } from "lucide-react";
import { useState } from "react";
import { AiProviderPublic } from "../types";

export type PickerMode = "analyze" | "export" | "subtitles" | "long_video";

interface ProviderPickerModalProps {
  mode: PickerMode;
  providers: AiProviderPublic[];
  defaultProviderId: string;
  clipLabel?: string;
  onClose: () => void;
  onOpenSettings: () => void;
  onConfirm: (opts: {
    providerId: string;
    applyAiSubtitlePolish: boolean;
    rememberForSession: boolean;
  }) => void;
}

export function ProviderPickerModal({
  mode,
  providers,
  defaultProviderId,
  clipLabel,
  onClose,
  onOpenSettings,
  onConfirm,
}: ProviderPickerModalProps) {
  const [selectedId, setSelectedId] = useState<string>(
    providers.some((p) => p.id === defaultProviderId)
      ? defaultProviderId
      : providers[0]?.id ?? "local"
  );
  const [skipAiOnExport, setSkipAiOnExport] = useState(false);
  const [remember, setRemember] = useState(false);

  const title =
    mode === "analyze"
      ? "¿Con qué IA analizamos el VOD?"
      : mode === "subtitles"
        ? "¿Con qué IA pulimos los subtítulos?"
        : mode === "long_video"
          ? "¿Con qué IA planificamos el vídeo de 10–20 min?"
          : `¿Con qué IA preparamos ${clipLabel ?? "el render"}?`;

  const subtitle =
    mode === "analyze"
      ? "Selecciona si usar tu GPU local (gratis, 100% privado) o una API externa como Gemini. Al finalizar verás los tokens consumidos."
      : mode === "subtitles"
        ? "Corrige puntuación, jerga gamer y elige palabras con efecto Pop."
        : mode === "long_video"
          ? "Construirá el arco narrativo completo (Intro Hook, capítulos y cierre) anclado a IDs reales."
          : "El render de vídeo MP4 siempre usa tu AMD AMF local. Elige si quieres pulir los subtítulos con IA local, una API externa o renderizar directo.";

  return (
    <div
      onClick={onClose}
      className="fixed inset-0 z-50 flex items-center justify-center bg-black/70 backdrop-blur-md p-4"
    >
      <div
        onClick={(e) => e.stopPropagation()}
        className="liquid-glass w-full max-w-lg rounded-3xl p-5 space-y-4"
      >
        <div className="flex items-start justify-between gap-3">
          <div className="flex items-center gap-3">
            <div className="flex h-10 w-10 items-center justify-center rounded-2xl bg-gradient-to-br from-amber-400 to-orange-500 text-zinc-950 shadow-lg shadow-orange-500/25">
              <Sparkles className="h-5 w-5" />
            </div>
            <div>
              <h2 className="text-sm font-bold text-white">{title}</h2>
              <p className="text-[11px] text-white/55 leading-relaxed">
                {subtitle}
              </p>
            </div>
          </div>

          <button
            type="button"
            onClick={onClose}
            className="flex h-8 w-8 shrink-0 items-center justify-center rounded-full bg-white/10 text-white/75 hover:bg-white/20"
          >
            <X className="h-4 w-4" />
          </button>
        </div>

        {/* Provider Options */}
        <div className="space-y-2 max-h-64 overflow-y-auto pr-1">
          {providers.map((p) => {
            const isSelected = !skipAiOnExport && selectedId === p.id;
            const isLocal = p.kind === "local_vulkan";
            return (
              <button
                key={p.id}
                type="button"
                onClick={() => {
                  setSkipAiOnExport(false);
                  setSelectedId(p.id);
                }}
                className={`flex w-full items-center justify-between gap-3 rounded-2xl border p-3.5 text-left transition-all ${
                  isSelected
                    ? "border-amber-400/75 bg-amber-400/12 shadow-[0_8px_24px_-12px_rgba(251,191,36,0.5)]"
                    : "border-white/10 bg-white/[0.035] hover:border-white/25 hover:bg-white/[0.06]"
                }`}
              >
                <div className="flex items-center gap-3 min-w-0">
                  <div
                    className={`flex h-9 w-9 shrink-0 items-center justify-center rounded-xl border ${
                      isLocal
                        ? "border-emerald-400/35 bg-emerald-400/15 text-emerald-300"
                        : "border-sky-400/35 bg-sky-400/15 text-sky-300"
                    }`}
                  >
                    {isLocal ? (
                      <Cpu className="h-4 w-4" />
                    ) : (
                      <Cloud className="h-4 w-4" />
                    )}
                  </div>
                  <div className="min-w-0">
                    <p className="truncate text-xs font-semibold text-white">
                      {p.name}
                    </p>
                    <p className="truncate font-mono text-[10px] text-white/50">
                      {p.model}
                    </p>
                  </div>
                </div>

                <span
                  className={`shrink-0 rounded-full border px-2.5 py-0.5 text-[10px] font-semibold ${
                    isLocal
                      ? "border-emerald-400/35 bg-emerald-400/12 text-emerald-200"
                      : "border-sky-400/35 bg-sky-400/12 text-sky-200"
                  }`}
                >
                  {isLocal
                    ? "Gratis · Local"
                    : p.kind === "gemini"
                      ? "Gemini API"
                      : "API Externa"}
                </span>
              </button>
            );
          })}

          {mode === "export" && (
            <button
              type="button"
              onClick={() => setSkipAiOnExport(true)}
              className={`flex w-full items-center justify-between gap-3 rounded-2xl border p-3 text-left transition-all ${
                skipAiOnExport
                  ? "border-white/50 bg-white/12"
                  : "border-white/10 bg-white/[0.02] hover:border-white/20"
              }`}
            >
              <div className="flex items-center gap-3">
                <div className="flex h-8 w-8 items-center justify-center rounded-xl border border-white/15 bg-white/10 text-white/75">
                  <Zap className="h-4 w-4" />
                </div>
                <div>
                  <p className="text-xs font-semibold text-white">
                    Solo renderizar rápido (AMD AMF + Whisper DTW)
                  </p>
                  <p className="text-[10px] text-white/45">
                    0 tokens extra · mantiene tus subtítulos sincronizados tal cual
                  </p>
                </div>
              </div>
            </button>
          )}
        </div>

        <div className="flex flex-wrap items-center justify-between gap-2 border-t border-white/10 pt-3">
          <button
            type="button"
            onClick={() => {
              onClose();
              onOpenSettings();
            }}
            className="inline-flex items-center gap-1.5 text-[11px] font-medium text-white/60 hover:text-white transition"
          >
            <Settings2 className="h-3.5 w-3.5" />
            Gestionar APIs (Gemini / Otros)
          </button>

          <label className="inline-flex items-center gap-1.5 text-[11px] text-white/65 cursor-pointer">
            <input
              type="checkbox"
              checked={remember}
              onChange={(e) => setRemember(e.target.checked)}
              className="h-3.5 w-3.5 accent-amber-400"
            />
            Recordar en esta sesión
          </label>
        </div>

        <div className="flex justify-end gap-2">
          <button
            type="button"
            onClick={onClose}
            className="rounded-full border border-white/15 bg-white/5 px-4 py-2 text-xs font-medium text-white/80 hover:bg-white/12"
          >
            Cancelar
          </button>
          <button
            type="button"
            onClick={() =>
              onConfirm({
                providerId: selectedId,
                applyAiSubtitlePolish: mode === "export" ? !skipAiOnExport : true,
                rememberForSession: remember,
              })
            }
            className="liquid-btn-primary inline-flex items-center gap-1.5 rounded-full px-5 py-2 text-xs font-bold"
          >
            <Sparkles className="h-3.5 w-3.5" />
            {mode === "analyze"
              ? "Iniciar análisis"
              : mode === "subtitles"
                ? "Pulir subtítulos"
                : mode === "long_video"
                  ? "Planificar capítulos"
                  : skipAiOnExport
                    ? "Renderizar ahora"
                    : "Pulir IA y renderizar"}
          </button>
        </div>
      </div>
    </div>
  );
}
