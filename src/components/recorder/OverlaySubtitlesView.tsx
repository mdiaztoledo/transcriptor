import { emit, listen } from "@tauri-apps/api/event";
import { useEffect, useMemo, useState } from "react";
import { Bookmark, Check, EyeOff, FileText, Maximize2, Mic, MicOff, Pause, Play, Square, StickyNote, Undo2, X } from "lucide-react";
import {
  addLiveQuickBookmark,
  enterMainMode,
  formatTauriError,
  hideOverlayWindow,
  onAppShortcut,
  onOverlayNotice,
  onTextMode,
  onTranscriptFinal,
  onTranscriptPartial,
  sendLiveCommand,
  setOverlayCompact,
} from "../../lib/tauri";
import { subscribeAll } from "../../lib/eventBridge";
import { formatShortClock } from "../../lib/format";
import { useLiveTranscriptStore } from "../../stores/useLiveTranscriptStore";
import { effectiveTextMode, usePerformanceStore, type TextMode, type ViewBeforeCompact } from "../../stores/usePerformanceStore";
import { TextModeSwitch } from "./TextModeSwitch";
import { QUICK_BOOKMARK } from "./LiveNotesBar";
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
  const textMode = usePerformanceStore(effectiveTextMode);
  /** The compact mode is on: a button puts back the view that was set before. */
  const compactOn = usePerformanceStore((s) => s.beforeCompact !== null);
  const showText = textMode !== "off";

  // Preferences changed in the main window: it says so with an event (and also writes
  // localStorage, read on start).
  useEffect(() => {
    const onStorage = (e: StorageEvent) => {
      if (e.key === "transcriptor.performance") void usePerformanceStore.persist.rehydrate();
    };
    window.addEventListener("storage", onStorage);
    const unlisten = subscribeAll([
      listen<{ textMode: TextMode; beforeCompact: ViewBeforeCompact | null }>("prefs:performance", (ev) => usePerformanceStore.setState(ev.payload)),
    ]);
    return () => {
      window.removeEventListener("storage", onStorage);
      unlisten();
    };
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
      onTextMode((mode) => {
        usePerformanceStore.setState({ textMode: mode });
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

  /**
   * Changes how the text is shown. This window does not keep preferences: it tells the
   * main window, which stores the mode and switches the model's drafts on or off.
   */
  const changeMode = (mode: TextMode) => {
    usePerformanceStore.setState((s) => ({ textMode: mode, lastVisibleMode: mode === "off" ? s.lastVisibleMode : mode }));
    void emit("live:text-mode", mode);
  };
  const showTextAgain = () => changeMode(usePerformanceStore.getState().lastVisibleMode);

  const bookmark = async () => {
    try {
      const ms = await addLiveQuickBookmark(QUICK_BOOKMARK);
      flash(`Marcador en ${formatShortClock(ms)}`);
    } catch (err) {
      flash(formatTauriError(err));
    }
  };

  /** A note typed in the floating window, saved at the current moment of the recording. */
  const [noteOpen, setNoteOpen] = useState(false);
  const [noteText, setNoteText] = useState("");
  const saveNote = async () => {
    const content = noteText.trim();
    if (!content) {
      setNoteOpen(false);
      return;
    }
    try {
      const ms = await addLiveQuickBookmark(content);
      flash(`Nota en ${formatShortClock(ms)}`);
      setNoteText("");
      setNoteOpen(false);
    } catch (err) {
      flash(formatTauriError(err));
    }
  };

  /** Leaves the compact mode: the main window puts the earlier view back and shows itself. */
  const restoreView = () => void emit("view:restore", null);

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

  // Without live text the window shrinks to a bar of controls; with it, it grows back.
  const compact = !showText;
  useEffect(() => {
    void setOverlayCompact(compact).catch(() => {});
  }, [compact]);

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

  if (compact) {
    return (
      <CompactBar
        status={status}
        elapsed={elapsed}
        notice={notice}
        pending={pending}
        recordOnly={recordOnly}
        compactOn={compactOn}
        onRestore={restoreView}
        noteOpen={noteOpen}
        noteText={noteText}
        onNoteOpen={() => setNoteOpen(true)}
        onNoteText={setNoteText}
        onNoteSave={() => void saveNote()}
        onNoteCancel={() => {
          setNoteOpen(false);
          setNoteText("");
        }}
        onRecord={toggleRecording}
        onTranscription={toggleTranscription}
        onPause={() => void togglePause()}
        onMute={() => void toggleMicMute()}
        onBookmark={() => void bookmark()}
        onShowText={showTextAgain}
      />
    );
  }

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
              <button type="button" className={iconBtn} onClick={() => void bookmark()} title="Marcador rápido en este momento" aria-label="Marcador rápido">
                <Bookmark className="h-3.5 w-3.5" />
              </button>
              <button type="button" className={iconBtn} onClick={() => setNoteOpen(true)} title="Añadir una nota en este momento" aria-label="Añadir una nota">
                <StickyNote className="h-3.5 w-3.5" />
              </button>
            </>
          )}
          {!(status.active && recordOnly) && (
            <span className="mx-0.5">
              <TextModeSwitch value={textMode} onChange={changeMode} iconsOnly dark />
            </span>
          )}
          <button
            type="button"
            className={iconBtn}
            onClick={() => (compactOn ? restoreView() : void enterMainMode())}
            title="Volver a la ventana principal (cierra esta ventana flotante)"
          >
            <Maximize2 className="h-3.5 w-3.5" />
          </button>
          <button type="button" className={iconBtn} onClick={() => void hideOverlayWindow()} title="Cerrar la ventana flotante">
            <X className="h-3.5 w-3.5" />
          </button>
        </div>
      </div>

      {noteOpen && (
        <div className="flex shrink-0 items-center gap-1.5 px-2 pb-1.5">
          <input
            autoFocus
            value={noteText}
            onChange={(e) => setNoteText(e.target.value)}
            onKeyDown={(e) => {
              if (e.key === "Enter") void saveNote();
              if (e.key === "Escape") {
                setNoteOpen(false);
                setNoteText("");
              }
            }}
            placeholder="Nota (Intro guarda, Esc cancela)"
            aria-label="Nota"
            className="h-7 min-w-0 flex-1 rounded-md border border-white/10 bg-white/5 px-2 text-[12px] text-zinc-100 outline-none focus:border-accent-400"
          />
          <button type="button" className={iconBtn} onClick={() => void saveNote()} title="Guardar la nota" aria-label="Guardar la nota">
            <Check className="h-3.5 w-3.5" />
          </button>
        </div>
      )}

      <div ref={ref} className="min-h-0 flex-1 space-y-1 overflow-y-auto px-3 pb-2.5 text-[15px] leading-snug">
        {!showText ? (
          <p className="pt-2 text-center text-xs text-zinc-500">
            Texto oculto: se transcribe igual y queda en la Biblioteca.
          </p>
        ) : recent.length === 0 && partialList.length === 0 ? (
          <p className="pt-2 text-center text-xs text-zinc-500">
            {status.active
              ? recordOnly || status.transcriptionPaused
                ? "Grabando el audio, sin transcribir."
                : textMode === "phrases"
                  ? "Escuchando… cada frase aparecerá al terminarla."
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

/**
 * Compact floating window: only the controls of the recording, with bigger buttons.
 * Used while the live text is hidden (and in performance mode).
 */
function CompactBar({
  status,
  elapsed,
  notice,
  pending,
  recordOnly,
  compactOn,
  onRestore,
  noteOpen,
  noteText,
  onNoteOpen,
  onNoteText,
  onNoteSave,
  onNoteCancel,
  onRecord,
  onTranscription,
  onPause,
  onMute,
  onBookmark,
  onShowText,
}: {
  status: ReturnType<typeof useLiveTranscriptStore.getState>["status"];
  elapsed: number;
  notice: string | null;
  pending: "rec" | "stt" | null;
  recordOnly: boolean;
  /** The compact mode is on: offer to restore the earlier view. */
  compactOn: boolean;
  onRestore: () => void;
  noteOpen: boolean;
  noteText: string;
  onNoteOpen: () => void;
  onNoteText: (t: string) => void;
  onNoteSave: () => void;
  onNoteCancel: () => void;
  onRecord: () => void;
  onTranscription: () => void;
  onPause: () => void;
  onMute: () => void;
  onBookmark: () => void;
  onShowText: () => void;
}) {
  const btn =
    "inline-flex h-9 w-9 shrink-0 items-center justify-center rounded-lg text-zinc-300 transition-colors hover:bg-white/10 hover:text-white disabled:opacity-40";
  const active = status.active;
  if (noteOpen) {
    // The bar turns into a one-line note field; Enter saves, Escape cancels.
    return (
      <div className="flex h-screen w-screen items-center gap-1.5 overflow-hidden bg-zinc-950 px-2 text-zinc-100">
        <StickyNote className="h-4 w-4 shrink-0 text-amber-400" />
        <input
          autoFocus
          value={noteText}
          onChange={(e) => onNoteText(e.target.value)}
          onKeyDown={(e) => {
            if (e.key === "Enter") onNoteSave();
            if (e.key === "Escape") onNoteCancel();
          }}
          placeholder="Nota (Intro guarda, Esc cancela)"
          aria-label="Nota"
          className="h-8 min-w-0 flex-1 rounded-md border border-white/10 bg-white/5 px-2 text-[13px] text-zinc-100 outline-none focus:border-accent-400"
        />
        <button type="button" className={btn} onClick={onNoteSave} title="Guardar la nota" aria-label="Guardar la nota">
          <Check className="h-4 w-4" />
        </button>
        <button type="button" className={btn} onClick={onNoteCancel} title="Cancelar" aria-label="Cancelar">
          <X className="h-4 w-4" />
        </button>
      </div>
    );
  }
  return (
    <div data-tauri-drag-region className="flex h-screen w-screen cursor-move items-center gap-1 overflow-hidden bg-zinc-950 px-1.5 text-zinc-100">
      <button
        type="button"
        onClick={onRecord}
        disabled={pending === "rec"}
        className={`inline-flex h-9 w-9 shrink-0 items-center justify-center rounded-lg disabled:opacity-50 ${
          active ? "bg-red-600 text-white hover:bg-red-500" : "bg-white/10 hover:bg-white/20"
        }`}
        title={active ? "Detener la grabación (se guarda en la Biblioteca)" : "Empezar a grabar con lo elegido en la ventana principal"}
        aria-label={active ? "Detener" : "Grabar"}
      >
        {active ? <Square className="h-4 w-4 fill-current" /> : <span className="h-3.5 w-3.5 rounded-full bg-red-500" />}
      </button>
      <div data-tauri-drag-region className="flex min-w-0 flex-1 flex-col justify-center px-1 leading-tight">
        <span data-tauri-drag-region className="timestamp text-[15px] font-semibold tabular-nums">
          {active ? formatShortClock(elapsed) : "--:--"}
        </span>
        <span data-tauri-drag-region className="truncate text-[10px] text-zinc-400">
          {notice ??
            (!active
              ? "Sin grabación"
              : status.paused
                ? "En pausa"
                : recordOnly
                  ? "Grabando"
                  : status.transcriptionPaused
                    ? "Sin transcribir"
                    : "Transcribiendo")}
        </span>
      </div>
      {active && (
        <>
          <button type="button" className={btn} onClick={onPause} title={status.paused ? "Reanudar" : "Pausar (ni graba ni transcribe)"} aria-label={status.paused ? "Reanudar" : "Pausar"}>
            {status.paused ? <Play className="h-4 w-4" /> : <Pause className="h-4 w-4" />}
          </button>
          {!recordOnly && (
            <button
              type="button"
              className={`${btn} ${status.transcriptionPaused ? "bg-amber-500/20 text-amber-200" : ""}`}
              onClick={onTranscription}
              disabled={pending === "stt"}
              title={status.transcriptionPaused ? "Reanudar la transcripción" : "Parar la transcripción (el audio se sigue grabando)"}
              aria-label={status.transcriptionPaused ? "Reanudar transcripción" : "Parar transcripción"}
            >
              <FileText className="h-4 w-4" />
            </button>
          )}
          <button
            type="button"
            className={`${btn} ${status.micMuted ? "text-red-400" : ""}`}
            onClick={onMute}
            title={status.micMuted ? "Reactivar micrófono" : "Silenciar micrófono"}
            aria-label={status.micMuted ? "Reactivar micrófono" : "Silenciar micrófono"}
          >
            {status.micMuted ? <MicOff className="h-4 w-4" /> : <Mic className="h-4 w-4" />}
          </button>
          <button type="button" className={btn} onClick={onBookmark} title="Marcador rápido en este momento" aria-label="Marcador rápido">
            <Bookmark className="h-4 w-4" />
          </button>
          <button type="button" className={btn} onClick={onNoteOpen} title="Añadir una nota en este momento" aria-label="Añadir una nota">
            <StickyNote className="h-4 w-4" />
          </button>
        </>
      )}
      {compactOn ? (
        <button type="button" className={btn} onClick={onRestore} title="Salir del modo compacto: vuelve la vista que tenías" aria-label="Restablecer la vista">
          <Undo2 className="h-4 w-4" />
        </button>
      ) : (
        !(active && recordOnly) && (
          <button type="button" className={btn} onClick={onShowText} title="Mostrar el texto (la ventana se amplía)" aria-label="Mostrar el texto">
            <EyeOff className="h-4 w-4" />
          </button>
        )
      )}
      <div className="flex shrink-0 flex-col">
        <button
          type="button"
          className="inline-flex h-4.5 w-6 items-center justify-center rounded text-zinc-500 hover:bg-white/10 hover:text-white"
          onClick={() => (compactOn ? onRestore() : void enterMainMode())}
          title="Volver a la ventana principal"
          aria-label="Volver a la ventana principal"
        >
          <Maximize2 className="h-3 w-3" />
        </button>
        <button
          type="button"
          className="inline-flex h-4.5 w-6 items-center justify-center rounded text-zinc-500 hover:bg-white/10 hover:text-white"
          onClick={() => void hideOverlayWindow()}
          title="Cerrar la ventana flotante"
          aria-label="Cerrar la ventana flotante"
        >
          <X className="h-3 w-3" />
        </button>
      </div>
    </div>
  );
}
