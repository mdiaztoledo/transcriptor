import { memo, useEffect, useState } from "react";
import { onAudioLevels, setAudioLevelsEnabled } from "../../lib/tauri";
import type { AudioLevelsEvent } from "../../types";

const ZERO: AudioLevelsEvent = { micRms: 0, micPeak: 0, loopbackRms: 0, loopbackPeak: 0, crossEchoDetected: false };

function levelPct(v: number): number {
  if (v <= 0.0001) return 0;
  return Math.min(Math.max(((20 * Math.log10(v) + 60) / 60) * 100, 0), 100);
}

function Meter({ label, hint, rms, peak, tone }: { label: string; hint: string; rms: number; peak: number; tone: string }) {
  const pct = levelPct(rms);
  const peakPct = levelPct(peak);
  const silent = peak < 0.002;
  return (
    <div className="flex min-w-0 flex-1 items-center gap-2" title={hint}>
      <span className="w-20 shrink-0 truncate text-[11px] font-medium text-zinc-500 dark:text-zinc-400">{label}</span>
      <div className="relative h-1.5 flex-1 overflow-hidden rounded-full bg-zinc-200 dark:bg-zinc-800">
        {/* transform instead of width: the browser only recomposes, no layout per update */}
        <div className={`absolute inset-y-0 left-0 w-full origin-left rounded-full transition-transform duration-100 ${tone}`} style={{ transform: `scaleX(${pct / 100})` }} />
        {peakPct > 1 && <div className="absolute top-0 bottom-0 w-px bg-zinc-700 dark:bg-zinc-200" style={{ left: `${peakPct}%` }} />}
      </div>
      <span className={`w-14 shrink-0 text-right text-[10px] ${silent ? "text-zinc-400" : "text-emerald-600 dark:text-emerald-400"}`}>
        {silent ? "sin señal" : "con audio"}
      </span>
    </div>
  );
}

/**
 * Live level of each channel. Mounted only while the user wants to see it: on mount it
 * asks the backend to start measuring and listens; on unmount both stop, so a hidden
 * panel costs nothing (no measurement, no event, no render).
 */
export const AudioMeters = memo(function AudioMeters({
  showMic,
  showOther,
  otherLabel,
}: {
  showMic: boolean;
  showOther: boolean;
  otherLabel: string;
}) {
  const [levels, setLevels] = useState<AudioLevelsEvent>(ZERO);

  useEffect(() => {
    let disposed = false;
    let unlisten: (() => void) | null = null;
    // A hidden window (floating mode, tray, minimised) shows nothing: measure nothing.
    const sync = () => void setAudioLevelsEnabled(!document.hidden).catch(() => {});
    sync();
    document.addEventListener("visibilitychange", sync);
    void onAudioLevels((ev) => {
      if (!disposed) setLevels(ev);
    }).then((fn) => {
      if (disposed) fn();
      else unlisten = fn;
    });
    return () => {
      disposed = true;
      document.removeEventListener("visibilitychange", sync);
      unlisten?.();
      void setAudioLevelsEnabled(false).catch(() => {});
    };
  }, []);

  return (
    <div className="flex min-w-[220px] flex-1 flex-col gap-1">
      {showMic && (
        <Meter label="Tú (micro)" hint="Volumen de tu micrófono: debe moverse cuando hablas." rms={levels.micRms} peak={levels.micPeak} tone="bg-accent-500" />
      )}
      {showOther && (
        <Meter
          label={otherLabel}
          hint="Volumen de lo que suena en el equipo (la reunión, la aplicación): debe moverse cuando hablan los demás."
          rms={levels.loopbackRms}
          peak={levels.loopbackPeak}
          tone="bg-peer-500"
        />
      )}
    </div>
  );
});
