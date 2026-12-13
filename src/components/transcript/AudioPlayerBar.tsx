import { useEffect, useMemo, useRef, useState } from "react";
import { convertFileSrc } from "@tauri-apps/api/core";
import { Pause, Play, RotateCcw, RotateCw, Volume2, VolumeX } from "lucide-react";
import { formatShortClock } from "../../lib/format";

interface AudioPlayerBarProps {
  audioPath: string | null;
  fallbackDurationMs: number;
  seekRequestMs: number | null;
  onSeekHandled: () => void;
  onTimeUpdateMs: (ms: number) => void;
}

const SPEEDS = [0.75, 1, 1.25, 1.5, 2];

export function AudioPlayerBar({
  audioPath,
  fallbackDurationMs,
  seekRequestMs,
  onSeekHandled,
  onTimeUpdateMs,
}: AudioPlayerBarProps) {
  const audioRef = useRef<HTMLAudioElement | null>(null);
  const [playing, setPlaying] = useState(false);
  const [currentMs, setCurrentMs] = useState(0);
  const [durationMs, setDurationMs] = useState(fallbackDurationMs);
  const [rate, setRate] = useState(1);
  const [muted, setMuted] = useState(false);
  const [loadError, setLoadError] = useState<string | null>(null);
  const [ready, setReady] = useState(false);

  const src = useMemo(() => (audioPath ? convertFileSrc(audioPath) : null), [audioPath]);

  useEffect(() => {
    setPlaying(false);
    setCurrentMs(0);
    setDurationMs(fallbackDurationMs);
    setLoadError(null);
    setReady(false);
  }, [audioPath, fallbackDurationMs]);

  // Seek requests from the transcript (clicked timestamp, search hit…).
  useEffect(() => {
    const el = audioRef.current;
    if (!el || seekRequestMs === null || !ready) return;
    const ms = Math.max(0, seekRequestMs);
    el.currentTime = ms / 1000;
    setCurrentMs(ms);
    onTimeUpdateMs(ms);
    onSeekHandled();
    if (el.paused) {
      void el.play().catch(() => {});
    }
  }, [seekRequestMs, ready, onSeekHandled, onTimeUpdateMs]);

  useEffect(() => {
    if (audioRef.current) audioRef.current.playbackRate = rate;
  }, [rate]);

  useEffect(() => {
    if (audioRef.current) audioRef.current.muted = muted;
  }, [muted]);

  // Space toggles playback when focus is not in a text field.
  useEffect(() => {
    if (!src) return;
    const onKey = (e: KeyboardEvent) => {
      const target = e.target as HTMLElement | null;
      // Fields, and anything Space already activates (buttons, links, tabs).
      if (
        target &&
        (target.closest("input, textarea, select, [contenteditable], button, a, [role=button], [role=tab], [role=checkbox]") ||
          target.isContentEditable)
      )
        return;
      if (e.code === "Space") {
        e.preventDefault();
        void toggle();
      }
    };
    window.addEventListener("keydown", onKey);
    return () => window.removeEventListener("keydown", onKey);
  });

  if (!src) {
    return (
      <div className="flex h-10 items-center px-4 text-xs text-zinc-500 dark:text-zinc-400">
        Esta sesión no tiene audio guardado.
      </div>
    );
  }

  async function toggle() {
    const el = audioRef.current;
    if (!el) return;
    if (el.paused) {
      try {
        await el.play();
        setLoadError(null);
      } catch {
        setLoadError("No se pudo reproducir el audio.");
      }
    } else {
      el.pause();
    }
  }

  const skip = (deltaSec: number) => {
    const el = audioRef.current;
    if (!el) return;
    const max = durationMs > 0 ? durationMs / 1000 : el.duration || 0;
    el.currentTime = Math.min(max, Math.max(0, el.currentTime + deltaSec));
    const ms = Math.round(el.currentTime * 1000);
    setCurrentMs(ms);
    onTimeUpdateMs(ms);
  };

  const max = Math.max(durationMs, currentMs, 1);
  const pct = (Math.min(currentMs, max) / max) * 100;

  return (
    <div className="flex h-11 items-center gap-2 px-3">
      <audio
        ref={audioRef}
        src={src}
        preload="metadata"
        onLoadedMetadata={(e) => {
          const d = e.currentTarget.duration;
          if (Number.isFinite(d) && d > 0) setDurationMs(Math.round(d * 1000));
          setReady(true);
        }}
        onTimeUpdate={(e) => {
          const ms = Math.round(e.currentTarget.currentTime * 1000);
          setCurrentMs(ms);
          onTimeUpdateMs(ms);
        }}
        onPlay={() => setPlaying(true)}
        onPause={() => setPlaying(false)}
        onEnded={() => setPlaying(false)}
        onError={() => {
          setPlaying(false);
          setLoadError("No se encuentra el archivo de audio (¿se borró por la política de retención?).");
        }}
      />

      <button
        type="button"
        onClick={() => void toggle()}
        disabled={Boolean(loadError)}
        className="inline-flex h-8 w-8 shrink-0 items-center justify-center rounded-full bg-accent-600 text-white transition-colors hover:bg-accent-700 disabled:opacity-40"
        title={playing ? "Pausar (Espacio)" : "Reproducir (Espacio)"}
      >
        {playing ? <Pause className="h-4 w-4" /> : <Play className="h-4 w-4 translate-x-px" />}
      </button>
      <button type="button" className="icon-btn" onClick={() => skip(-5)} title="Retroceder 5 s">
        <RotateCcw className="h-3.5 w-3.5" />
      </button>
      <button type="button" className="icon-btn" onClick={() => skip(5)} title="Avanzar 5 s">
        <RotateCw className="h-3.5 w-3.5" />
      </button>

      {loadError ? (
        <span className="flex-1 truncate text-xs text-red-600 dark:text-red-400">{loadError}</span>
      ) : (
        <>
          <span className="timestamp w-12 shrink-0 text-right text-zinc-600 dark:text-zinc-300">{formatShortClock(currentMs)}</span>
          <input
            type="range"
            min={0}
            max={max}
            value={Math.min(currentMs, max)}
            onChange={(e) => {
              const ms = Number(e.target.value);
              if (audioRef.current) audioRef.current.currentTime = ms / 1000;
              setCurrentMs(ms);
              onTimeUpdateMs(ms);
            }}
            className="h-1 min-w-24 flex-1 cursor-pointer accent-accent-600"
            style={{ backgroundSize: `${pct}% 100%` }}
            aria-label="Posición de reproducción"
          />
          <span className="timestamp w-12 shrink-0 text-zinc-500">{formatShortClock(durationMs)}</span>
        </>
      )}

      <select
        value={rate}
        onChange={(e) => setRate(Number(e.target.value))}
        className="h-7 rounded border border-zinc-200 bg-transparent px-1 text-[11px] font-medium text-zinc-600 outline-none dark:border-zinc-700 dark:text-zinc-300"
        title="Velocidad"
      >
        {SPEEDS.map((s) => (
          <option key={s} value={s}>
            {s}×
          </option>
        ))}
      </select>
      <button type="button" className="icon-btn" onClick={() => setMuted((m) => !m)} title={muted ? "Activar sonido" : "Silenciar"}>
        {muted ? <VolumeX className="h-3.5 w-3.5" /> : <Volume2 className="h-3.5 w-3.5" />}
      </button>
    </div>
  );
}
