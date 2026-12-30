import { Plus, Sparkles, Subtitles, Wand2, X } from "lucide-react";
import { useState } from "react";
import { SubtitleStylePreset } from "../types";

interface SubtitleStudioProps {
  enabled: boolean;
  preset: SubtitleStylePreset;
  emphasisWords: string[];
  aiReason: string | null;
  aiBusy: boolean;
  canRunAi: boolean;
  onToggleEnabled: (val: boolean) => void;
  onChangePreset: (preset: SubtitleStylePreset) => void;
  onChangeEmphasisWords: (words: string[]) => void;
  onEnhanceWithAi: () => void;
}

const PRESETS: Array<{
  id: SubtitleStylePreset;
  name: string;
  desc: string;
  sampleClass: string;
  accentClass: string;
}> = [
  {
    id: "hormozi_pop",
    name: "Hormozi Pop",
    desc: "Alto contraste · pop amarillo",
    sampleClass: "font-black uppercase text-white",
    accentClass: "text-amber-300",
  },
  {
    id: "apple_glass",
    name: "Apple Glow",
    desc: "Elegante · brillo azul cristal",
    sampleClass: "font-semibold text-white/95",
    accentClass: "text-sky-300",
  },
  {
    id: "neon_gamer",
    name: "Neon Cyber",
    desc: "Gaming · aura magenta/cian",
    sampleClass: "font-black uppercase text-white",
    accentClass: "text-fuchsia-400",
  },
  {
    id: "fire_hype",
    name: "Fire Hype",
    desc: "Clutches y sustos · fuego",
    sampleClass: "font-black uppercase text-white",
    accentClass: "text-orange-400",
  },
  {
    id: "minimal_pro",
    name: "Minimal Pro",
    desc: "Caja translúcida limpia",
    sampleClass: "font-medium text-white/75",
    accentClass: "text-white",
  },
];

export function SubtitleStudio({
  enabled,
  preset,
  emphasisWords,
  aiReason,
  aiBusy,
  canRunAi,
  onToggleEnabled,
  onChangePreset,
  onChangeEmphasisWords,
  onEnhanceWithAi,
}: SubtitleStudioProps) {
  const [newWord, setNewWord] = useState("");

  const addWord = () => {
    const trimmed = newWord.trim();
    if (!trimmed) return;
    if (!emphasisWords.some((w) => w.toLowerCase() === trimmed.toLowerCase())) {
      onChangeEmphasisWords([...emphasisWords, trimmed]);
    }
    setNewWord("");
  };

  return (
    <div className="liquid-glass-soft rounded-2xl p-4 space-y-4">
      <div className="flex flex-wrap items-center justify-between gap-2">
        <div className="flex items-center gap-2.5">
          <div className="flex h-8 w-8 items-center justify-center rounded-xl bg-amber-400/15 border border-amber-400/30">
            <Subtitles className="h-4 w-4 text-amber-300" />
          </div>
          <div>
            <h3 className="text-sm font-semibold text-white">
              Subtítulos Automáticos Vistosos con IA
            </h3>
            <p className="text-[11px] text-white/50">
              Animación palabra por palabra + resaltado inteligente con Qwen3-14B
            </p>
          </div>
        </div>

        <button
          type="button"
          onClick={() => onToggleEnabled(!enabled)}
          className={`relative inline-flex h-6 w-11 items-center rounded-full transition-colors ${
            enabled ? "bg-amber-400" : "bg-white/15"
          }`}
          aria-label="Activar subtítulos dinámicos"
        >
          <span
            className={`inline-block h-4.5 w-4.5 transform rounded-full bg-white shadow transition-transform ${
              enabled ? "translate-x-5.5" : "translate-x-1"
            }`}
          />
        </button>
      </div>

      {enabled && (
        <>
          {/* 5 Visual Subtitle Preset Cards */}
          <div className="grid grid-cols-2 gap-2 sm:grid-cols-5">
            {PRESETS.map((item) => {
              const selected = preset === item.id;
              return (
                <button
                  key={item.id}
                  type="button"
                  onClick={() => onChangePreset(item.id)}
                  className={`flex flex-col items-start rounded-xl border p-2.5 text-left transition-all ${
                    selected
                      ? "border-amber-400/70 bg-amber-400/12 shadow-[0_0_24px_-8px_rgba(251,191,36,0.5)]"
                      : "border-white/10 bg-white/[0.03] hover:border-white/20 hover:bg-white/[0.06]"
                  }`}
                >
                  <div className={`text-xs leading-tight ${item.sampleClass}`}>
                    ¡QUÉ <span className={item.accentClass}>LOCURA</span>!
                  </div>
                  <span className="mt-2 text-[11px] font-semibold text-white">
                    {item.name}
                  </span>
                  <span className="text-[10px] text-white/45 leading-tight">
                    {item.desc}
                  </span>
                </button>
              );
            })}
          </div>

          {/* Local AI Subtitle Enhancer */}
          <div className="rounded-xl border border-white/10 bg-black/25 p-3 space-y-2.5">
            <div className="flex flex-wrap items-center justify-between gap-2">
              <div className="flex items-center gap-2 text-xs font-medium text-white/85">
                <Sparkles className="h-3.5 w-3.5 text-amber-300" />
                Palabras con efecto Pop / Énfasis IA
              </div>

              <button
                type="button"
                disabled={aiBusy || !canRunAi}
                onClick={onEnhanceWithAi}
                className="inline-flex items-center gap-1.5 rounded-full border border-amber-400/40 bg-amber-400/15 px-3 py-1 text-[11px] font-semibold text-amber-200 hover:bg-amber-400/25 disabled:opacity-40 transition"
              >
                <Wand2 className={`h-3.5 w-3.5 ${aiBusy ? "animate-spin" : ""}`} />
                {aiBusy ? "Mejorando con Qwen3..." : "Mejorar subtítulos con IA"}
              </button>
            </div>

            {aiReason && (
              <p className="text-[11px] text-emerald-300/90">
                IA: {aiReason}
              </p>
            )}

            <div className="flex flex-wrap items-center gap-1.5">
              {emphasisWords.map((word) => (
                <span
                  key={word}
                  className="inline-flex items-center gap-1 rounded-full border border-white/15 bg-white/10 px-2.5 py-0.5 text-[11px] font-medium text-amber-200"
                >
                  {word}
                  <button
                    type="button"
                    onClick={() =>
                      onChangeEmphasisWords(emphasisWords.filter((w) => w !== word))
                    }
                    className="text-white/50 hover:text-white"
                  >
                    <X className="h-3 w-3" />
                  </button>
                </span>
              ))}

              <div className="inline-flex items-center gap-1">
                <input
                  type="text"
                  value={newWord}
                  onChange={(e) => setNewWord(e.target.value)}
                  onKeyDown={(e) => {
                    if (e.key === "Enter") {
                      e.preventDefault();
                      addWord();
                    }
                  }}
                  placeholder="Añadir palabra..."
                  className="w-28 rounded-full border border-white/12 bg-black/40 px-2.5 py-0.5 text-[11px] text-white placeholder:text-white/35 focus:border-amber-400/60 focus:outline-none"
                />
                <button
                  type="button"
                  onClick={addWord}
                  className="flex h-5 w-5 items-center justify-center rounded-full bg-white/10 text-white/75 hover:bg-white/20"
                  title="Añadir palabra destacada"
                >
                  <Plus className="h-3 w-3" />
                </button>
              </div>
            </div>
          </div>
        </>
      )}
    </div>
  );
}
