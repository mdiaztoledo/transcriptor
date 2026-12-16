import { emit } from "@tauri-apps/api/event";
import { useEffect, useMemo, useState } from "react";
import { BookmarkPlus, Captions, CaptionsOff, FileText, Maximize2, Mic, MicOff, Pause, Play, Square, X } from "lucide-react";
import {
  addLiveQuickBookmark,
  enterMainMode,
  formatTauriError,
  hideOverlayWindow,
  onAppShortcut,
  onLivePreview,
  onOverlayNotice,
  setLivePreview,
  onTranscriptFinal,
  onTranscriptPartial,
  sendLiveCommand,
} from "../../lib/tauri";
import { subscribeAll } from "../../lib/eventBridge";
import { formatShortClock } from "../../lib/format";
import { useLiveTranscriptStore } from "../../stores/useLiveTranscriptStore";
import { usePerformanceStore, wantsLiveText } from "../../stores/usePerformanceStore";
import type { LivePartialEvent } from "../../types";
import { useStickToBottom } from "../ui/primitives";

/**
 * Always-on-top subtitles window (separate webview, separate JS context).
 * Shows the last lines and the provisional text, plus the controls of the recording:
 * start/stop recording and transcription are asked to the main window, which has the
 * devices, model and folder chosen.
 */
export function OverlaySubtitlesView() {
  const status = useLiveTranscriptStore((s) => s.status);
  const partials = useLiveTranscriptStore((s) => s.partials);
  const segments = useLiveTranscriptStore((s) => s.segments);
  const { syncLiveState, refreshStatus, applyPartial, applyFinal, togglePause, toggleMicMute } =
    useLiveTranscriptStore.getState();
  const [notice, setNotice] = useState<string | null>(null);
  /** An action sent to the main window and not yet reflected in the status. */
  const [pending, setPending] = useState<"rec" | "stt" | null>(null);
  const [elapsed, setElapsed] = useState(0);
  // This window cannot write preferences (only the main one does), so it reads them
  // and follows what either window decides.
  const performanceMode = usePerformanceStore((s) => s.performanceMode);
  const showText = usePerformanceStore(wantsLiveText);

  // Preferences changed in the main window (it writes localStorage).
  useEffect(() => {
    const onStorage = (e: StorageEvent) => {
      if (e.key === "transcriptor.performance") void usePerformanceStore.persist.rehydrate();
    };
    window.addEventListener("storage", onStorage);
    return () => window.removeEventListener("storage", onStorage);
  }, []);

  // Text events are only listened to while the text is shown: hidden, nothing is
  // received, stored or drawn.
  useEffect(() => {
    if (!showText) {
      useLiveTranscriptStore.setState({ partials: {} });
      return;
    }
    void syncLiveState();
    return subscribeAll([onTranscriptPartial(applyPartial), onTranscriptFinal(applyFinal)]);
  }, [showText, syncLiveState, applyPartial, applyFinal]);

  const flash = (msg: string, ms = 2500) => {
    setNotice(msg);
    setTimeout(() => setNotice(null), ms);
  };

  useEffect(() => {
    // Opaque dark page: Windows 11 already rounds and shadows undecorated windows.
    document.documentElement.classList.add("dark");
    document.body.style.background = "#09090b";
    void syncLiveState();
    const timer = setInterval(() => {
      if (!document.hidden) void refreshStatus();
    }, 1000);
    const unsubscribe = subscribeAll([
      onAppShortcut(() => setTimeout(() => void refreshStatus(), 300)),
      onLivePreview((on) => {
        const p = usePerformanceStore.getState();
        if (!p.performanceMode) usePerformanceStore.setState({ liveText: on });
      }),
      onOverlayNotice((msg) => {
        setPending(null);
        flash(msg, 6000);
      }),
    ]);
    return () => {
      clearInterval(timer);
      unsubscribe();
    };
  }, [syncLiveState, refreshStatus]);

  // When a new session starts, the old lines from the previous one must go.
  useEffect(() => {
    if (status.active && status.sessionId) void syncLiveState();
  }, [status.active, status.sessionId, syncLiveState]);

  // The status changed: whatever was pending has happened.
  useEffect(() => {
    setPending(null);
  }, [status.active, status.transcriptionPaused]);

  // Smooth clock between status refreshes.
  useEffect(() => {
    setElapsed(status.elapsedMs);
    if (!status.active || status.paused) return;
    const base = Date.now() - status.elapsedMs;
    const t = setInterval(() => setElapsed(Date.now() - base), 500);
    return () => clearInterval(t);
  }, [status.active, status.paused, status.elapsedMs]);

  const recent = segments.slice(-4);
  const partialList = useMemo(
    () => Object.values(partials).filter((p): p is LivePartialEvent => Boolean(p && p.text.trim())),
    [partials]
  );
  const { ref } = useStickToBottom<HTMLDivElement>(`${segments.length}:${partialList.map((p) => p.text.length).join(",")}`);

  /** Live text on/off from here: the main window and the model follow it. */
  const toggleText = async () => {
    const next = !showText;
    usePerformanceStore.setState({ liveText: next });
    if (status.active) {
      try {
        await setLivePreview(next);
      } catch (err) {
        flash(formatTauriError(err));
      }
    } else {
      // Not recording: tell the main window, which keeps the preference.
      void emit("live:preview", next);
    }
  };

  const bookmark = async () => {
    try {
      const ms = await addLiveQuickBookmark("Marcador (subtítulos)");
      flash(`Marcador en ${formatShortClock(ms)}`);
    } catch (err) {
      flash(formatTauriError(err));
    }
  };

  const toggleRecording = () => {
    setPending("rec");
    flash(status.active ? "Deteniendo…" : "Empezando…", 8000);
    void sendLiveCommand("toggleRecording");
    // If nothing changes the button must not stay stuck.
    setTimeout(() => setPending((p) => (p === "rec" ? null : p)), 15000);
  };
  const toggleTranscription = () => {
    setPending("stt");
    void sendLiveCommand("toggleTranscription");
    setTimeout(() => setPending((p) => (p === "stt" ? null : p)), 15000);
  };

  const recordOnly = status.engineId === "solo-audio";
  const iconBtn =
    "inline-flex h-6 w-6 items-center justify-center rounded text-zinc-400 transition-colors hover:bg-white/10 hover:text-white disabled:opacity-40";
  const stateLabel = !status.active
    ? "Sin grabación"
    : status.paused
      ? "En pausa"
      : recordOnly
        ? "Grabando"
        : status.transcriptionPaused
          ? "Grabando · sin transcribir"
          : "Transcribiendo";

  return (
    <div className="flex h-screen w-screen flex-col overflow-hidden bg-zinc-950 text-zinc-100">
      <div data-tauri-drag-region className="flex h-8 shrink-0 cursor-move items-center gap-1.5 px-2">
        <button
          type="button"
          onClick={toggleRecording}
          disabled={pending === "rec"}
          className={`inline-flex h-6 items-center gap-1 rounded px-2 text-[11px] font-semibold disabled:opacity-50 ${
            status.active ? "bg-red-600/90 text-white hover:bg-red-600" : "bg-white/10 text-zinc-100 hover:bg-white/20"
          }`}
          title={status.active ? "Detener la grabación (se guarda en la Biblioteca)" : "Empezar a grabar con lo elegido en la ventana principal"}
        >
          {status.active ? <Square className="h-3 w-3 fill-current" /> : <span className="h-2 w-2 rounded-full bg-red-500" />}
          {status.active ? "Detener" : "Grabar"}
        </button>
        {status.active && !recordOnly && (
          <button
            type="button"
            onClick={toggleTranscription}
            disabled={pending === "stt"}
            className={`inline-flex h-6 items-center gap-1 rounded px-2 text-[11px] disabled:opacity-50 ${
              status.transcriptionPaused ? "bg-amber-500/20 text-amber-200 hover:bg-amber-500/30" : "text-zinc-300 hover:bg-white/10"
            }`}
            title={
              status.transcriptionPaused
                ? "Volver a transcribir en directo"
                : "Dejar de transcribir pero seguir grabando el audio (lo que falte se transcribe después)"
            }
          >
            <FileText className="h-3 w-3" />
            {status.transcriptionPaused ? "Reanudar transcripción" : "Parar transcripción"}
          </button>
        )}
        <span data-tauri-drag-region className="ml-1 flex min-w-0 items-center gap-1.5 truncate text-[11px] font-medium text-zinc-400">
          {status.active && (
            <span
              data-tauri-drag-region
              className={`h-1.5 w-1.5 shrink-0 rounded-full ${status.paused ? "bg-amber-400" : "animate-pulse bg-red-500"}`}
            />
          )}
          {notice ?? (
            <>
              {stateLabel}
              {status.active && <span className="timestamp text-zinc-500">{formatShortClock(elapsed)}</span>}
            </>
          )}
        </span>
        <div className="ml-auto flex shrink-0 items-center gap-0.5">
          {status.active && (
            <>
              <button type="button" className={iconBtn} onClick={() => void togglePause()} title={status.paused ? "Reanudar" : "Pausar (ni graba ni transcribe)"}>
                {status.paused ? <Play className="h-3.5 w-3.5" /> : <Pause className="h-3.5 w-3.5" />}
              </button>
              <button
                type="button"
                className={`${iconBtn} ${status.micMuted ? "text-red-400" : ""}`}
                onClick={() => void toggleMicMute()}
                title={status.micMuted ? "Reactivar micrófono" : "Silenciar micrófono"}
              >
                {status.micMuted ? <MicOff className="h-3.5 w-3.5" /> : <Mic className="h-3.5 w-3.5" />}
              </button>
              <button type="button" className={iconBtn} onClick={() => void bookmark()} title="Añadir marcador">
                <BookmarkPlus className="h-3.5 w-3.5" />
              </button>
            </>
          )}
          {!performanceMode && !(status.active && recordOnly) && (
            <button
              type="button"
              className={`${iconBtn} ${showText ? "" : "text-amber-300"}`}
              onClick={() => void toggleText()}
              aria-pressed={showText}
              title={showText ? "Ocultar el texto en vivo (el equipo trabaja menos; se sigue transcribiendo)" : "Mostrar el texto en vivo"}
            >
              {showText ? <Captions className="h-3.5 w-3.5" /> : <CaptionsOff className="h-3.5 w-3.5" />}
            </button>
          )}
          <button
            type="button"
            className={iconBtn}
            onClick={() => void enterMainMode()}
            title="Volver a la ventana principal (cierra esta ventana flotante)"
          >
            <Maximize2 className="h-3.5 w-3.5" />
          </button>
          <button type="button" className={iconBtn} onClick={() => void hideOverlayWindow()} title="Cerrar la ventana flotante">
            <X className="h-3.5 w-3.5" />
          </button>
        </div>
      </div>

      <div ref={ref} className="min-h-0 flex-1 space-y-1 overflow-y-auto px-3 pb-2.5 text-[15px] leading-snug">
        {!showText ? (
          <p className="pt-2 text-center text-xs text-zinc-500">
            {performanceMode
              ? "Modo rendimiento: el texto no se muestra; se transcribe igual y queda en la Biblioteca."
              : "Texto en vivo oculto: se transcribe igual y queda en la Biblioteca."}
          </p>
        ) : recent.length === 0 && partialList.length === 0 ? (
          <p className="pt-2 text-center text-xs text-zinc-500">
            {status.active
              ? recordOnly || status.transcriptionPaused
                ? "Grabando el audio, sin transcribir."
                : "Escuchando…"
              : "Pulsa «Grabar» para empezar con lo elegido en la ventana principal."}
          </p>
        ) : (
          <>
            {recent.map((seg) => (
              <p key={seg.id} className={seg.channel === "mic" ? "" : "border-l-2 border-peer-400/60 pl-2"}>
                {seg.speakerLabel && (
                  <span className={`mr-1.5 text-xs font-semibold ${seg.channel === "mic" ? "text-accent-300" : "text-peer-300"}`}>
                    {seg.speakerLabel}
                  </span>
                )}
                {seg.text}
              </p>
            ))}
            {partialList.map((p) => (
              <p key={`p-${p.channel}`} className="live-caret text-zinc-400">
                {p.speakerLabel && <span className="mr-1.5 text-xs font-semibold opacity-70">{p.speakerLabel}</span>}
                {p.text}
              </p>
            ))}
          </>
        )}
      </div>
    </div>
  );
}
