import { useEffect, useMemo, useState } from "react";
import { BookmarkPlus, Maximize2, Mic, MicOff, Pause, Play, X } from "lucide-react";
import {
  addLiveQuickBookmark,
  formatTauriError,
  hideOverlayWindow,
  onAppShortcut,
  onTranscriptFinal,
  onTranscriptPartial,
  showMainWindow,
} from "../../lib/tauri";
import { subscribeAll } from "../../lib/eventBridge";
import { formatShortClock } from "../../lib/format";
import { useLiveTranscriptStore } from "../../stores/useLiveTranscriptStore";
import type { LivePartialEvent } from "../../types";
import { useStickToBottom } from "../ui/primitives";

/**
 * Always-on-top subtitles window (separate webview, separate JS context).
 * Shows the last few lines and the provisional text, nothing else.
 */
export function OverlaySubtitlesView() {
  const status = useLiveTranscriptStore((s) => s.status);
  const partials = useLiveTranscriptStore((s) => s.partials);
  const segments = useLiveTranscriptStore((s) => s.segments);
  const { syncLiveState, refreshStatus, applyPartial, applyFinal, togglePause, toggleMicMute } =
    useLiveTranscriptStore.getState();
  const [notice, setNotice] = useState<string | null>(null);

  useEffect(() => {
    // Opaque dark page: Windows 11 already rounds and shadows undecorated windows.
    document.documentElement.classList.add("dark");
    document.body.style.background = "#09090b";
    void syncLiveState();
    const timer = setInterval(() => void refreshStatus(), 2000);
    const unsubscribe = subscribeAll([
      onTranscriptPartial(applyPartial),
      onTranscriptFinal(applyFinal),
      onAppShortcut(() => void refreshStatus()),
    ]);
    return () => {
      clearInterval(timer);
      unsubscribe();
    };
  }, [syncLiveState, refreshStatus, applyPartial, applyFinal]);

  // When a new session starts, the old lines from the previous one must go.
  useEffect(() => {
    if (status.active && status.sessionId) {
      void syncLiveState();
    }
  }, [status.active, status.sessionId, syncLiveState]);

  const recent = segments.slice(-4);
  const partialList = useMemo(
    () =>
      Object.values(partials).filter((p): p is LivePartialEvent => Boolean(p && p.text.trim())),
    [partials]
  );
  const { ref } = useStickToBottom<HTMLDivElement>(
    `${segments.length}:${partialList.map((p) => p.text.length).join(",")}`
  );

  const bookmark = async () => {
    try {
      const ms = await addLiveQuickBookmark("Marcador (subtítulos)");
      setNotice(`Marcador en ${formatShortClock(ms)}`);
    } catch (err) {
      setNotice(formatTauriError(err));
    }
    setTimeout(() => setNotice(null), 2000);
  };

  const iconBtn =
    "inline-flex h-6 w-6 items-center justify-center rounded text-zinc-400 transition-colors hover:bg-white/10 hover:text-white";

  return (
    <div className="flex h-screen w-screen flex-col overflow-hidden bg-zinc-950 text-zinc-100">
      <div data-tauri-drag-region className="flex h-8 shrink-0 cursor-move items-center gap-2 px-2.5">
        <span
          data-tauri-drag-region
          className={`h-2 w-2 shrink-0 rounded-full ${
            status.active ? (status.paused ? "bg-amber-400" : "animate-pulse bg-red-500") : "bg-zinc-600"
          }`}
        />
        <span data-tauri-drag-region className="truncate text-[11px] font-medium text-zinc-400">
          {notice ??
            (status.active ? (status.paused ? "En pausa" : "Transcribiendo") : "Sin grabación activa")}
        </span>
        <div className="ml-auto flex items-center gap-0.5">
          {status.active && (
            <>
              <button type="button" className={iconBtn} onClick={() => void togglePause()} title={status.paused ? "Reanudar" : "Pausar"}>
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
          <button type="button" className={iconBtn} onClick={() => void showMainWindow()} title="Abrir Transcriptor">
            <Maximize2 className="h-3.5 w-3.5" />
          </button>
          <button type="button" className={iconBtn} onClick={() => void hideOverlayWindow()} title="Cerrar subtítulos">
            <X className="h-3.5 w-3.5" />
          </button>
        </div>
      </div>

      <div ref={ref} className="min-h-0 flex-1 space-y-1 overflow-y-auto px-3 pb-2.5 text-[15px] leading-snug">
        {recent.length === 0 && partialList.length === 0 ? (
          <p className="pt-2 text-center text-xs text-zinc-500">
            {status.active ? "Escuchando…" : "Los subtítulos aparecerán aquí cuando empieces a grabar."}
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
