import { Download, Eye, Film, Smartphone, Sparkles } from "lucide-react";
import { useEffect, useState } from "react";
import {
  ExportTemplate,
  FacecamRegion,
  FloatingCamLayout,
  ResolvedClip,
  SubtitleStylePreset,
} from "../types";

interface ShortPreviewStageProps {
  frameUrl: string | null;
  previewVideoUrl: string | null;
  template: ExportTemplate;
  facecam: FacecamRegion;
  floatingLayout: FloatingCamLayout;
  burnSubtitles: boolean;
  subtitlePreset: SubtitleStylePreset;
  emphasisWords: string[];
  activeClip: ResolvedClip | null;
  busy: boolean;
  onClearVideo: () => void;
  onExportActiveClip: () => void;
}

const SAMPLE_WORDS = ["¡NO", "PUEDE", "SER", "ESTE", "CLUTCH!"];

export function ShortPreviewStage({
  frameUrl,
  previewVideoUrl,
  template,
  facecam,
  floatingLayout,
  burnSubtitles,
  subtitlePreset,
  emphasisWords,
  activeClip,
  busy,
  onClearVideo,
  onExportActiveClip,
}: ShortPreviewStageProps) {
  const [showSafeZone, setShowSafeZone] = useState(true);
  const [activeWordIdx, setActiveWordIdx] = useState(0);

  const previewWords = activeClip?.candidate.hook
    ? activeClip.candidate.hook
        .split(/\s+/)
        .filter(Boolean)
        .slice(0, 4)
    : SAMPLE_WORDS.slice(0, 4);

  // Gentle live word-pop cycle so the user previews how their AI captions animate
  useEffect(() => {
    if (!burnSubtitles) return;
    const timer = window.setInterval(() => {
      setActiveWordIdx((i) => (i + 1) % Math.max(1, previewWords.length));
    }, 550);
    return () => window.clearInterval(timer);
  }, [burnSubtitles, previewWords.length]);

  const isVertical = template !== "full16x9";

  // Exact CSS background math to show the cropped facecam region inside the top 1080x640 slot
  const camBgSizeX = 100 / Math.max(0.05, facecam.width);
  const camBgSizeY = 100 / Math.max(0.05, facecam.height);
  const camPosX =
    facecam.width >= 0.999
      ? 50
      : (facecam.x / Math.max(0.0001, 1 - facecam.width)) * 100;
  const camPosY =
    facecam.height >= 0.999
      ? 50
      : (facecam.y / Math.max(0.0001, 1 - facecam.height)) * 100;

  const normalizedEmphasis = new Set(
    emphasisWords.map((w) => w.toLowerCase().replace(/[^a-z0-9áéíóúñü]/gi, ""))
  );

  const renderSubtitleOverlay = () => {
    if (!burnSubtitles) return null;

    const presetWrap: Record<SubtitleStylePreset, string> = {
      hormozi_pop: "font-black tracking-tight uppercase drop-shadow-[0_4px_10px_rgba(0,0,0,0.95)]",
      apple_glass: "font-semibold tracking-normal drop-shadow-[0_3px_12px_rgba(0,0,0,0.85)]",
      neon_gamer: "font-black tracking-wide uppercase drop-shadow-[0_0_14px_rgba(232,121,249,0.75)]",
      fire_hype: "font-black tracking-tight uppercase drop-shadow-[0_4px_14px_rgba(251,146,60,0.7)]",
      minimal_pro:
        "font-medium bg-black/65 backdrop-blur-md px-3 py-1 rounded-xl border border-white/10",
    };

    const activeColor: Record<SubtitleStylePreset, string> = {
      hormozi_pop: "text-amber-300 scale-110",
      apple_glass: "text-sky-300 scale-105",
      neon_gamer: "text-fuchsia-400 scale-110",
      fire_hype: "text-orange-400 scale-110",
      minimal_pro: "text-white",
    };

    const emphasisColor: Record<SubtitleStylePreset, string> = {
      hormozi_pop: "text-rose-400",
      apple_glass: "text-amber-200",
      neon_gamer: "text-cyan-300",
      fire_hype: "text-yellow-300",
      minimal_pro: "text-amber-300",
    };

    return (
      <div className="pointer-events-none absolute inset-x-3 bottom-[16%] z-20 flex justify-center">
        <div
          className={`flex flex-wrap items-center justify-center gap-x-1.5 gap-y-0.5 text-center text-[17px] leading-tight ${presetWrap[subtitlePreset]}`}
          style={{
            WebkitTextStroke:
              subtitlePreset === "minimal_pro" || subtitlePreset === "apple_glass"
                ? "0px"
                : "1.2px rgba(0,0,0,0.85)",
          }}
        >
          {previewWords.map((word, idx) => {
            const clean = word.toLowerCase().replace(/[^a-z0-9áéíóúñü]/gi, "");
            const isEmphasis = normalizedEmphasis.has(clean);
            const isActive = idx === activeWordIdx;
            const cls = isActive
              ? isEmphasis
                ? `${emphasisColor[subtitlePreset]} scale-115`
                : activeColor[subtitlePreset]
              : isEmphasis
                ? emphasisColor[subtitlePreset]
                : subtitlePreset === "minimal_pro"
                  ? "text-white/65"
                  : "text-white";

            return (
              <span
                key={`${word}-${idx}`}
                className={`inline-block transition-all duration-150 ${cls}`}
              >
                {subtitlePreset === "apple_glass" || subtitlePreset === "minimal_pro"
                  ? word
                  : word.toUpperCase()}
              </span>
            );
          })}
        </div>
      </div>
    );
  };

  return (
    <div className="flex h-full flex-col items-center justify-between gap-3">
      {/* Stage Top Bar */}
      <div className="flex w-full items-center justify-between">
        <div className="flex items-center gap-2">
          <div className="flex h-7 w-7 items-center justify-center rounded-full bg-white/10 border border-white/15">
            <Smartphone className="h-3.5 w-3.5 text-amber-300" />
          </div>
          <div>
            <p className="text-xs font-semibold text-white">
              Vista Previa {isVertical ? "9:16 Shorts" : "16:9 Horizontal"}
            </p>
            <p className="text-[10px] text-white/50">
              {previewVideoUrl
                ? `Reproduciendo ${activeClip?.candidate.id ?? "clip"}`
                : frameUrl
                  ? "Encuadre en vivo sobre tu VOD"
                  : "Carga un VOD para ver el encuadre"}
            </p>
          </div>
        </div>

        <div className="flex items-center gap-1.5">
          {previewVideoUrl && (
            <button
              type="button"
              onClick={onClearVideo}
              className="liquid-pill rounded-full px-2.5 py-1 text-[11px] font-medium text-white/80 hover:text-white transition"
            >
              Ver encuadre
            </button>
          )}
          {isVertical && (
            <button
              type="button"
              onClick={() => setShowSafeZone((v) => !v)}
              className={`inline-flex items-center gap-1 rounded-full border px-2.5 py-1 text-[11px] font-medium transition ${
                showSafeZone
                  ? "border-amber-400/40 bg-amber-400/15 text-amber-200"
                  : "border-white/10 bg-white/5 text-white/50 hover:text-white/80"
              }`}
              title="Mostrar guía de botones de TikTok/Shorts/Reels"
            >
              <Eye className="h-3 w-3" />
              Guía
            </button>
          )}
        </div>
      </div>

      {/* Center Phone / Vertical Monitor Bezel */}
      <div className="flex flex-1 w-full items-center justify-center min-h-0">
        <div
          className={`relative overflow-hidden rounded-[30px] border-[3px] border-white/20 bg-black shadow-[0_24px_70px_-15px_rgba(0,0,0,0.85)] ring-1 ring-white/10 transition-all duration-300 ${
            isVertical
              ? "aspect-[9/16] h-full max-h-[560px] w-auto"
              : "aspect-video w-full max-w-[440px]"
          }`}
        >
          {/* Subtle iOS-style top notch pill */}
          {isVertical && (
            <div className="pointer-events-none absolute top-2 left-1/2 z-30 h-3.5 w-16 -translate-x-1/2 rounded-full bg-black/80 border border-white/10" />
          )}

          {previewVideoUrl ? (
            <video
              key={previewVideoUrl}
              src={previewVideoUrl}
              controls
              autoPlay
              className="h-full w-full object-contain bg-black"
            />
          ) : frameUrl ? (
            <>
              {/* Signature CapCut Floating Cam: Full blurred top + wider bottom gameplay + centered floating facecam with drop shadow */}
              {template === "capcut_floating_cam" && (() => {
                const gameHeightPct = Math.max(45, Math.min(78, floatingLayout.gameplay_height_ratio * 100));
                const camWidthPct = Math.max(40, Math.min(80, floatingLayout.cam_width_ratio * 100));
                const camHeightPct = camWidthPct * 0.74 * (9 / 16);
                const camTopPct = Math.max(8, Math.min(40, floatingLayout.cam_y_ratio * 100));
                const camLeftPct = (100 - camWidthPct) / 2;

                return (
                  <div className="relative h-full w-full overflow-hidden bg-black">
                    {/* Layer 1: Blurred duplicate filling top & background */}
                    <img
                      src={frameUrl}
                      alt=""
                      aria-hidden
                      className="absolute inset-0 h-full w-full scale-115 object-cover blur-2xl brightness-90 saturate-115"
                    />

                    {/* Layer 2: Wider crisp gameplay anchored to bottom */}
                    <div
                      className="absolute inset-x-0 bottom-0 overflow-hidden"
                      style={{ height: `${gameHeightPct}%` }}
                    >
                      <img
                        src={frameUrl}
                        alt="Gameplay amplio"
                        className="h-full w-full object-cover object-center"
                      />
                    </div>

                    {/* Layer 3: Centered floating facecam with CapCut offset shadow */}
                    <div
                      className="absolute z-10 overflow-hidden shadow-[-6px_7px_0px_rgba(0,0,0,0.45)]"
                      style={{
                        left: `${camLeftPct}%`,
                        top: `${camTopPct}%`,
                        width: `${camWidthPct}%`,
                        height: `${camHeightPct}%`,
                        backgroundImage: `url("${frameUrl}")`,
                        backgroundSize: `${camBgSizeX}% ${camBgSizeY}%`,
                        backgroundPosition: `${camPosX}% ${camPosY}%`,
                        backgroundRepeat: "no-repeat",
                      }}
                    />
                  </div>
                );
              })()}

              {/* Split Facecam: Top 33.3% real cropped facecam + Bottom 66.7% zoomed gameplay */}
              {template === "split_facecam" && (
                <div className="flex h-full w-full flex-col">
                  <div
                    className="relative h-1/3 w-full overflow-hidden border-b border-white/15"
                    style={{
                      backgroundImage: `url("${frameUrl}")`,
                      backgroundSize: `${camBgSizeX}% ${camBgSizeY}%`,
                      backgroundPosition: `${camPosX}% ${camPosY}%`,
                      backgroundRepeat: "no-repeat",
                    }}
                  >
                    <span className="absolute top-6 left-2 rounded-full bg-black/55 px-2 py-0.5 text-[9px] font-semibold uppercase tracking-wider text-amber-300 backdrop-blur-md">
                      Tu Cámara
                    </span>
                  </div>
                  <div className="relative h-2/3 w-full overflow-hidden">
                    <img
                      src={frameUrl}
                      alt="Gameplay centrado"
                      className="h-full w-full object-cover object-center"
                    />
                  </div>
                </div>
              )}

              {/* Split Facecam + Blurred Bottom: Top 33.3% facecam + Bottom 66.7% full 16:9 clip over blur */}
              {template === "split_facecam_blurred" && (
                <div className="flex h-full w-full flex-col">
                  <div
                    className="relative h-1/3 w-full overflow-hidden border-b border-white/15"
                    style={{
                      backgroundImage: `url("${frameUrl}")`,
                      backgroundSize: `${camBgSizeX}% ${camBgSizeY}%`,
                      backgroundPosition: `${camPosX}% ${camPosY}%`,
                      backgroundRepeat: "no-repeat",
                    }}
                  >
                    <span className="absolute top-6 left-2 rounded-full bg-black/55 px-2 py-0.5 text-[9px] font-semibold uppercase tracking-wider text-amber-300 backdrop-blur-md">
                      Tu Cámara
                    </span>
                  </div>
                  <div className="relative flex h-2/3 w-full items-center justify-center overflow-hidden bg-black">
                    <img
                      src={frameUrl}
                      alt=""
                      aria-hidden
                      className="absolute inset-0 h-full w-full scale-115 object-cover blur-xl brightness-75 saturate-125"
                    />
                    <img
                      src={frameUrl}
                      alt="Gameplay completo centrado"
                      className="relative z-10 w-full aspect-video object-contain shadow-2xl"
                    />
                  </div>
                </div>
              )}

              {/* Blurred Background: Full 16:9 centered in the middle with blurred top/bottom fill */}
              {template === "blurred_background" && (
                <div className="relative flex h-full w-full items-center justify-center overflow-hidden bg-black">
                  <img
                    src={frameUrl}
                    alt=""
                    aria-hidden
                    className="absolute inset-0 h-full w-full scale-115 object-cover blur-2xl brightness-70 saturate-130"
                  />
                  <img
                    src={frameUrl}
                    alt="Clip completo centrado"
                    className="relative z-10 w-full aspect-video object-contain shadow-[0_12px_40px_rgba(0,0,0,0.8)]"
                  />
                </div>
              )}

              {/* Horizontal 16:9 */}
              {template === "full16x9" && (
                <img
                  src={frameUrl}
                  alt="Vista previa 16:9"
                  className="h-full w-full object-contain bg-black"
                />
              )}

              {renderSubtitleOverlay()}

              {/* Shorts / TikTok / Reels Safe Zone Overlay */}
              {isVertical && showSafeZone && (
                <div className="pointer-events-none absolute inset-0 z-20">
                  <div className="absolute right-2.5 bottom-20 flex flex-col items-center gap-3 opacity-55">
                    <div className="h-7 w-7 rounded-full bg-white/25 backdrop-blur-sm" />
                    <div className="h-7 w-7 rounded-full bg-white/25 backdrop-blur-sm" />
                    <div className="h-7 w-7 rounded-full bg-white/25 backdrop-blur-sm" />
                  </div>
                  <div className="absolute bottom-3 left-3 right-12 space-y-1 opacity-50">
                    <div className="h-2 w-24 rounded-full bg-white/40" />
                    <div className="h-1.5 w-36 rounded-full bg-white/25" />
                  </div>
                </div>
              )}
            </>
          ) : (
            <div className="flex h-full w-full flex-col items-center justify-center bg-gradient-to-b from-white/[0.04] to-transparent p-6 text-center">
              <div className="flex h-14 w-14 items-center justify-center rounded-2xl bg-white/[0.06] border border-white/10">
                <Film className="h-7 w-7 text-white/35" />
              </div>
              <p className="mt-4 text-xs font-semibold text-white/80">
                Tu Short 9:16 aparecerá aquí
              </p>
              <p className="mt-1.5 text-[11px] leading-relaxed text-white/45">
                Elige un VOD a la izquierda para recortar tu cámara y ver el encuadre real al instante, antes de analizar.
              </p>
            </div>
          )}
        </div>
      </div>

      {/* Caption style badge + Quick Single-Clip Export */}
      <div className="flex w-full items-center justify-between gap-2 text-[11px] text-white/55">
        <div className="flex items-center gap-1.5 min-w-0">
          <Sparkles className="h-3.5 w-3.5 shrink-0 text-amber-300" />
          <span className="truncate">
            {burnSubtitles
              ? "Subtítulos dinámicos activos"
              : "Subtítulos desactivados"}
          </span>
        </div>

        {activeClip && (
          <button
            type="button"
            disabled={busy}
            onClick={onExportActiveClip}
            className="liquid-btn-primary inline-flex shrink-0 items-center gap-1.5 rounded-full px-3 py-1 text-[11px] font-bold disabled:opacity-40 transition"
            title={`Exportar únicamente ${activeClip.candidate.id}`}
          >
            <Download className="h-3 w-3" />
            Exportar solo {activeClip.candidate.id}
          </button>
        )}
      </div>
    </div>
  );
}
