import { Camera, Save } from "lucide-react";
import { useState } from "react";
import { ChannelProfile, FacecamRegion } from "../types";

interface ProfileEditorProps {
  region: FacecamRegion;
  profiles: ChannelProfile[];
  onChangeRegion: (region: FacecamRegion) => void;
  onSelectProfile: (profile: ChannelProfile) => void;
  onSaveProfile: (name: string) => void;
}

export function ProfileEditor({
  region,
  profiles,
  onChangeRegion,
  onSelectProfile,
  onSaveProfile,
}: ProfileEditorProps) {
  const [profileName, setProfileName] = useState("OBS Facecam");

  const update = (key: keyof FacecamRegion, val: number) => {
    const next = { ...region, [key]: val };
    next.x = Math.max(0, Math.min(0.95, next.x));
    next.y = Math.max(0, Math.min(0.95, next.y));
    next.width = Math.max(0.05, Math.min(1 - next.x, next.width));
    next.height = Math.max(0.05, Math.min(1 - next.y, next.height));
    onChangeRegion(next);
  };

  return (
    <div className="rounded-xl border border-zinc-800 bg-zinc-900/70 p-4 space-y-3">
      <div className="flex items-center justify-between">
        <div className="flex items-center gap-2 text-xs font-semibold uppercase tracking-wider text-zinc-400">
          <Camera className="h-3.5 w-3.5 text-amber-400" />
          Perfil Facecam OBS (16:9)
        </div>
        {profiles.length > 0 && (
          <select
            onChange={(e) => {
              const found = profiles.find((p) => p.name === e.target.value);
              if (found) onSelectProfile(found);
            }}
            defaultValue=""
            className="rounded-md border border-zinc-700 bg-zinc-950 px-2 py-1 text-xs text-zinc-200"
          >
            <option value="" disabled>
              Cargar perfil...
            </option>
            {profiles.map((p) => (
              <option key={p.name} value={p.name}>
                {p.name}
              </option>
            ))}
          </select>
        )}
      </div>

      {/* Interactive 16:9 canvas representation */}
      <div className="relative aspect-video w-full overflow-hidden rounded-lg border border-zinc-800 bg-gradient-to-br from-zinc-900 via-zinc-950 to-zinc-900">
        <div className="absolute inset-0 grid grid-cols-3 grid-rows-3 opacity-15 pointer-events-none">
          <div className="border-r border-b border-zinc-500" />
          <div className="border-r border-b border-zinc-500" />
          <div className="border-b border-zinc-500" />
          <div className="border-r border-b border-zinc-500" />
          <div className="border-r border-b border-zinc-500" />
          <div className="border-b border-zinc-500" />
        </div>

        <div
          className="absolute flex items-center justify-center rounded border-2 border-amber-400 bg-amber-500/20 text-[10px] font-bold tracking-wide text-amber-200 shadow-inner"
          style={{
            left: `${region.x * 100}%`,
            top: `${region.y * 100}%`,
            width: `${region.width * 100}%`,
            height: `${region.height * 100}%`,
          }}
        >
          FACECAM
        </div>
      </div>

      <div className="grid grid-cols-2 gap-2.5 text-xs">
        <label className="space-y-1">
          <span className="flex justify-between text-zinc-400">
            <span>X</span>
            <span className="font-mono">{Math.round(region.x * 100)}%</span>
          </span>
          <input
            type="range"
            min={0}
            max={0.95}
            step={0.01}
            value={region.x}
            onChange={(e) => update("x", Number(e.target.value))}
            className="w-full accent-amber-500"
          />
        </label>

        <label className="space-y-1">
          <span className="flex justify-between text-zinc-400">
            <span>Y</span>
            <span className="font-mono">{Math.round(region.y * 100)}%</span>
          </span>
          <input
            type="range"
            min={0}
            max={0.95}
            step={0.01}
            value={region.y}
            onChange={(e) => update("y", Number(e.target.value))}
            className="w-full accent-amber-500"
          />
        </label>

        <label className="space-y-1">
          <span className="flex justify-between text-zinc-400">
            <span>Ancho</span>
            <span className="font-mono">{Math.round(region.width * 100)}%</span>
          </span>
          <input
            type="range"
            min={0.05}
            max={1 - region.x}
            step={0.01}
            value={region.width}
            onChange={(e) => update("width", Number(e.target.value))}
            className="w-full accent-amber-500"
          />
        </label>

        <label className="space-y-1">
          <span className="flex justify-between text-zinc-400">
            <span>Alto</span>
            <span className="font-mono">{Math.round(region.height * 100)}%</span>
          </span>
          <input
            type="range"
            min={0.05}
            max={1 - region.y}
            step={0.01}
            value={region.height}
            onChange={(e) => update("height", Number(e.target.value))}
            className="w-full accent-amber-500"
          />
        </label>
      </div>

      <div className="flex gap-2 pt-1">
        <input
          type="text"
          value={profileName}
          onChange={(e) => setProfileName(e.target.value)}
          placeholder="Nombre del perfil OBS"
          className="flex-1 rounded-lg border border-zinc-700 bg-zinc-950 px-2.5 py-1.5 text-xs text-zinc-100 focus:border-amber-500 focus:outline-none"
        />
        <button
          type="button"
          onClick={() => onSaveProfile(profileName)}
          className="inline-flex items-center gap-1.5 rounded-lg border border-zinc-700 bg-zinc-800 px-3 py-1.5 text-xs font-medium text-zinc-200 hover:bg-zinc-700"
        >
          <Save className="h-3.5 w-3.5" />
          Guardar
        </button>
      </div>
    </div>
  );
}
