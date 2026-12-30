import { Camera, Move, Save, SlidersHorizontal } from "lucide-react";
import React, { useRef, useState } from "react";
import { ChannelProfile, FacecamRegion, formatSecClock } from "../types";

interface ProfileEditorProps {
  frameUrl: string | null;
  vodDurationSec: number;
  frameTimeSec: number;
  loadingFrame: boolean;
  region: FacecamRegion;
  profiles: ChannelProfile[];
  onScrubFrame: (timeSec: number) => void;
  onChangeRegion: (region: FacecamRegion) => void;
  onSelectProfile: (profile: ChannelProfile) => void;
  onSaveProfile: (name: string) => void;
}

type DragMode = "move" | "resize-se" | null;

const QUICK_PRESETS: Array<{ label: string; region: FacecamRegion }> = [
  { label: "Arriba Der.", region: { x: 0.72, y: 0.04, width: 0.26, height: 0.3 } },
  { label: "Arriba Izq.", region: { x: 0.02, y: 0.04, width: 0.26, height: 0.3 } },
  { label: "Abajo Der.", region: { x: 0.72, y: 0.66, width: 0.26, height: 0.3 } },
  { label: "Abajo Izq.", region: { x: 0.02, y: 0.66, width: 0.26, height: 0.3 } },
];

export function ProfileEditor({
  frameUrl,
  vodDurationSec,
  frameTimeSec,
  loadingFrame,
  region,
  profiles,
  onScrubFrame,
  onChangeRegion,
  onSelectProfile,
  onSaveProfile,
}: ProfileEditorProps) {
  const [profileName, setProfileName] = useState("Mi Cámara OBS");
  const [showSliders, setShowSliders] = useState(false);
  const [scrubValue, setScrubValue] = useState<number | null>(null);
  const canvasRef = useRef<HTMLDivElement | null>(null);

  const dragState = useRef<{
    mode: DragMode;
    startX: number;
    startY: number;
    initial: FacecamRegion;
  } | null>(null);

  const clampRegion = (r: FacecamRegion): FacecamRegion => {
    const width = Math.max(0.08, Math.min(0.95, r.width));
    const height = Math.max(0.08, Math.min(0.95, r.height));
    const x = Math.max(0, Math.min(1 - width, r.x));
    const y = Math.max(0, Math.min(1 - height, r.y));
    return {
      x: Math.round(x * 1000) / 1000,
      y: Math.round(y * 1000) / 1000,
      width: Math.round(width * 1000) / 1000,
      height: Math.round(height * 1000) / 1000,
    };
  };

  const startDrag = (mode: DragMode, e: React.PointerEvent) => {
    e.stopPropagation();
    (e.currentTarget as HTMLElement).setPointerCapture(e.pointerId);
    dragState.current = {
      mode,
      startX: e.clientX,
      startY: e.clientY,
      initial: { ...region },
    };
  };

  const onPointerMove = (e: React.PointerEvent) => {
    const st = dragState.current;
    const box = canvasRef.current;
    if (!st || !box) return;
    const rect = box.getBoundingClientRect();
    if (rect.width <= 0 || rect.height <= 0) return;

    const dx = (e.clientX - st.startX) / rect.width;
    const dy = (e.clientY - st.startY) / rect.height;

    if (st.mode === "move") {
      onChangeRegion(
        clampRegion({
          ...st.initial,
          x: st.initial.x + dx,
          y: st.initial.y + dy,
        })
      );
    } else if (st.mode === "resize-se") {
      const nextW = Math.max(0.08, Math.min(1 - st.initial.x, st.initial.width + dx));
      const nextH = Math.max(0.08, Math.min(1 - st.initial.y, st.initial.height + dy));
      onChangeRegion(
        clampRegion({
          ...st.initial,
          width: nextW,
          height: nextH,
        })
      );
    }
  };

  const endDrag = () => {
    dragState.current = null;
  };

  const updateField = (key: keyof FacecamRegion, val: number) => {
    onChangeRegion(clampRegion({ ...region, [key]: val }));
  };

  const displayedSec = scrubValue ?? frameTimeSec;

  return (
    <div className="liquid-glass-soft rounded-2xl p-4 space-y-3.5">
      <div className="flex flex-wrap items-center justify-between gap-2">
        <div className="flex items-center gap-2.5">
          <div className="flex h-8 w-8 items-center justify-center rounded-xl bg-amber-400/15 border border-amber-400/30">
            <Camera className="h-4 w-4 text-amber-300" />
          </div>
          <div>
            <h3 className="text-sm font-semibold text-white">
              Recorte de tu Cámara Superior
            </h3>
            <p className="text-[11px] text-white/50">
              Arrastra el recuadro sobre tu VOD para enfocar solo tu cámara · se actualiza en 9:16 al instante
            </p>
          </div>
        </div>

        <div className="flex items-center gap-1.5">
          {profiles.length > 0 && (
            <select
              onChange={(e) => {
                const found = profiles.find((p) => p.name === e.target.value);
                if (found) onSelectProfile(found);
              }}
              defaultValue=""
              className="rounded-full border border-white/15 bg-black/40 px-3 py-1 text-[11px] text-white/85 focus:outline-none"
            >
              <option value="" disabled>
                Perfiles OBS...
              </option>
              {profiles.map((p) => (
                <option key={p.name} value={p.name}>
                  {p.name}
                </option>
              ))}
            </select>
          )}
          <button
            type="button"
            onClick={() => setShowSliders((v) => !v)}
            className={`inline-flex items-center gap-1 rounded-full border px-2.5 py-1 text-[11px] font-medium transition ${
              showSliders
                ? "border-amber-400/50 bg-amber-400/15 text-amber-200"
                : "border-white/12 bg-white/5 text-white/65 hover:text-white"
            }`}
          >
            <SlidersHorizontal className="h-3 w-3" />
            Ajuste fino
          </button>
        </div>
      </div>

      {/* Interactive 16:9 REAL VOD Frame Canvas */}
      <div
        ref={canvasRef}
        onPointerMove={onPointerMove}
        onPointerUp={endDrag}
        onPointerCancel={endDrag}
        className="relative aspect-video w-full select-none overflow-hidden rounded-2xl border border-white/15 bg-black/70 shadow-inner"
      >
        {frameUrl ? (
          <img
            src={frameUrl}
            alt="Fotograma real del VOD"
            draggable={false}
            className="h-full w-full object-contain pointer-events-none"
          />
        ) : (
          <div className="flex h-full w-full flex-col items-center justify-center bg-gradient-to-br from-white/[0.03] to-transparent text-center p-4">
            <Camera className="h-8 w-8 text-white/25" />
            <p className="mt-2 text-xs text-white/55">
              Selecciona tu VOD arriba para cargar un fotograma real y recortar tu cámara
            </p>
          </div>
        )}

        {/* Dimmed outside mask hint */}
        {frameUrl && (
          <div className="pointer-events-none absolute inset-0 bg-black/25" />
        )}

        {/* Draggable Facecam Selection Box */}
        <div
          onPointerDown={(e) => startDrag("move", e)}
          className="absolute cursor-move rounded-xl border-2 border-amber-300 bg-amber-400/15 shadow-[0_0_0_9999px_rgba(0,0,0,0.32)] transition-shadow hover:border-white"
          style={{
            left: `${region.x * 100}%`,
            top: `${region.y * 100}%`,
            width: `${region.width * 100}%`,
            height: `${region.height * 100}%`,
          }}
        >
          <div className="pointer-events-none flex h-full w-full flex-col items-center justify-center">
            <span className="inline-flex items-center gap-1 rounded-full bg-black/70 px-2.5 py-0.5 text-[10px] font-semibold tracking-wide text-amber-200 backdrop-blur-md">
              <Move className="h-2.5 w-2.5" />
              TU CÁMARA
            </span>
          </div>

          {/* Bottom-Right Resize Handle */}
          <div
            onPointerDown={(e) => startDrag("resize-se", e)}
            title="Arrastra para cambiar el tamaño del recorte"
            className="absolute -right-2 -bottom-2 h-5 w-5 cursor-nwse-resize rounded-full border-2 border-black bg-amber-300 shadow-lg hover:scale-110 transition-transform"
          />
        </div>

        {loadingFrame && (
          <div className="absolute top-2.5 right-2.5 rounded-full bg-black/70 px-2.5 py-1 text-[10px] text-amber-200 backdrop-blur-md">
            Cargando fotograma...
          </div>
        )}
      </div>

      {/* Scrub VOD Frame Before Analysis */}
      {vodDurationSec > 0 && (
        <div className="flex items-center gap-3 rounded-xl border border-white/10 bg-black/25 px-3 py-2 text-[11px]">
          <span className="shrink-0 text-white/60">Fotograma:</span>
          <input
            type="range"
            min={0}
            max={Math.max(1, Math.floor(vodDurationSec))}
            step={1}
            value={Math.floor(displayedSec)}
            onChange={(e) => setScrubValue(Number(e.target.value))}
            onMouseUp={() => {
              if (scrubValue !== null) {
                onScrubFrame(scrubValue);
                setScrubValue(null);
              }
            }}
            onTouchEnd={() => {
              if (scrubValue !== null) {
                onScrubFrame(scrubValue);
                setScrubValue(null);
              }
            }}
            className="liquid-slider flex-1"
          />
          <span className="shrink-0 font-mono text-amber-200">
            {formatSecClock(displayedSec)} / {formatSecClock(vodDurationSec)}
          </span>
        </div>
      )}

      {/* Quick Corner Presets + Save Profile */}
      <div className="flex flex-wrap items-center justify-between gap-2">
        <div className="flex flex-wrap gap-1.5">
          {QUICK_PRESETS.map((p) => (
            <button
              key={p.label}
              type="button"
              onClick={() => onChangeRegion(p.region)}
              className="rounded-full border border-white/10 bg-white/[0.05] px-2.5 py-1 text-[11px] text-white/75 hover:border-amber-400/50 hover:text-white transition"
            >
              {p.label}
            </button>
          ))}
        </div>

        <div className="flex items-center gap-1.5">
          <input
            type="text"
            value={profileName}
            onChange={(e) => setProfileName(e.target.value)}
            placeholder="Guardar perfil..."
            className="w-32 rounded-full border border-white/12 bg-black/35 px-3 py-1 text-[11px] text-white placeholder:text-white/35 focus:border-amber-400/60 focus:outline-none"
          />
          <button
            type="button"
            onClick={() => onSaveProfile(profileName)}
            className="inline-flex items-center gap-1 rounded-full border border-white/15 bg-white/10 px-3 py-1 text-[11px] font-medium text-white hover:bg-white/20 transition"
          >
            <Save className="h-3 w-3" />
            Guardar
          </button>
        </div>
      </div>

      {/* Optional Precision Sliders */}
      {showSliders && (
        <div className="grid grid-cols-2 gap-3 rounded-xl border border-white/10 bg-black/25 p-3 text-[11px]">
          <label className="space-y-1">
            <span className="flex justify-between text-white/60">
              <span>Posición X</span>
              <span className="font-mono text-white">{Math.round(region.x * 100)}%</span>
            </span>
            <input
              type="range"
              min={0}
              max={0.92}
              step={0.005}
              value={region.x}
              onChange={(e) => updateField("x", Number(e.target.value))}
              className="liquid-slider w-full"
            />
          </label>
          <label className="space-y-1">
            <span className="flex justify-between text-white/60">
              <span>Posición Y</span>
              <span className="font-mono text-white">{Math.round(region.y * 100)}%</span>
            </span>
            <input
              type="range"
              min={0}
              max={0.92}
              step={0.005}
              value={region.y}
              onChange={(e) => updateField("y", Number(e.target.value))}
              className="liquid-slider w-full"
            />
          </label>
          <label className="space-y-1">
            <span className="flex justify-between text-white/60">
              <span>Ancho</span>
              <span className="font-mono text-white">{Math.round(region.width * 100)}%</span>
            </span>
            <input
              type="range"
              min={0.08}
              max={0.95}
              step={0.005}
              value={region.width}
              onChange={(e) => updateField("width", Number(e.target.value))}
              className="liquid-slider w-full"
            />
          </label>
          <label className="space-y-1">
            <span className="flex justify-between text-white/60">
              <span>Alto</span>
              <span className="font-mono text-white">{Math.round(region.height * 100)}%</span>
            </span>
            <input
              type="range"
              min={0.08}
              max={0.95}
              step={0.005}
              value={region.height}
              onChange={(e) => updateField("height", Number(e.target.value))}
              className="liquid-slider w-full"
            />
          </label>
        </div>
      )}
    </div>
  );
}
