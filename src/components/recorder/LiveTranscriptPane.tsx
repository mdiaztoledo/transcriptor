import { memo, useEffect, useMemo, useState } from "react";
import {
  ArrowDown,
  BookmarkPlus,
  Check,
  Copy,
  Eraser,
  Eye,
  MessageSquareText,
  StickyNote,
} from "lucide-react";
import { formatClock, formatShortClock } from "../../lib/format";
import { useLiveTranscriptStore } from "../../stores/useLiveTranscriptStore";
import { usePerformanceStore } from "../../stores/usePerformanceStore";
import type { LiveFinalEvent, LivePartialEvent } from "../../types";
import { EmptyState, useStickToBottom } from "../ui/primitives";

export function speakerTone(channel: string): string {
  return channel === "mic"
    ? "text-accent-700 dark:text-accent-300"
    : "text-peer-700 dark:text-peer-300";
}

/** A finished line. Memoized: it never changes, so new text does not redraw it. */
const SegmentLine = memo(function SegmentLine({ seg }: { seg: LiveFinalEvent }) {
  return (
    <div className="grid grid-cols-[3.5rem_1fr] gap-x-3">
      <span className="timestamp pt-0.5 text-right text-zinc-400 dark:text-zinc-500">{formatShortClock(seg.startMs)}</span>
      <div
        className={`min-w-0 ${
          seg.channel === "loopback" && !seg.speakerLabel ? "border-l-2 border-peer-300 pl-2.5 dark:border-peer-700" : ""
        }`}
      >
        {seg.speakerLabel && <p className={`text-xs font-semibold ${speakerTone(seg.channel)}`}>{seg.speakerLabel}</p>}
        <p className="text-[14px] leading-relaxed text-zinc-800 dark:text-zinc-100">{seg.text}</p>
      </div>
    </div>
  );
});

export function LiveTranscriptPane() {
  const status = useLiveTranscriptStore((s) => s.status);
  const partials = useLiveTranscriptStore((s) => s.partials);
  const segments = useLiveTranscriptStore((s) => s.segments);
  const gaps = useLiveTranscriptStore((s) => s.gaps);
  const clearTranscript = useLiveTranscriptStore((s) => s.clearTranscript);
  const addBookmark = useLiveTranscriptStore((s) => s.addBookmark);

  const [copied, setCopied] = useState(false);
  const [noteText, setNoteText] = useState("");
  const [noteFeedback, setNoteFeedback] = useState<string | null>(null);
  const [liveNotes, setLiveNotes] = useState<{ ms: number; text: string }[]>([]);

  useEffect(() => {
    if (status.active) setLiveNotes([]);
  }, [status.sessionId, status.active]);

  const partialList = useMemo(
    () =>
      Object.values(partials).filter(
        (p): p is LivePartialEvent => Boolean(p && p.text.trim().length > 0)
      ),
    [partials]
  );

  // Segments and untranscribed stretches in timeline order, as they will read once saved.
  const rows = useMemo(() => {
    type Row =
      | { kind: "seg"; seg: (typeof segments)[number]; at: number }
      | { kind: "gap"; key: string; fromMs: number; toMs: number | null; at: number };
    const all: Row[] = [
      ...segments.map((seg) => ({ kind: "seg" as const, seg, at: seg.startMs })),
      ...gaps.map((g, i) => ({ kind: "gap" as const, key: `gap-${i}`, fromMs: g.fromMs, toMs: g.toMs, at: g.fromMs })),
    ];
    return all.sort((a, b) => a.at - b.at);
  }, [segments, gaps]);

  const scrollDep = `${segments.length}:${partialList.map((p) => p.text.length).join(",")}`;
  const { ref, following, jumpToBottom } = useStickToBottom<HTMLDivElement>(scrollDep);

  const copyAll = async () => {
    const text = segments
      .map((s) => `[${formatClock(s.startMs)}] ${s.speakerLabel ? `${s.speakerLabel}: ` : ""}${s.text}`)
      .join("\n");
    if (!text) return;
    await navigator.clipboard.writeText(text);
    setCopied(true);
    setTimeout(() => setCopied(false), 1500);
  };

  const saveNote = async () => {
    const content = noteText.trim();
    const ms = await addBookmark(content || null);
    if (ms !== null) {
      setLiveNotes((n) => [...n, { ms, text: content || "Marcador" }]);
      setNoteText("");
      setNoteFeedback(`Nota añadida en ${formatClock(ms)}`);
      setTimeout(() => setNoteFeedback(null), 2200);
    }
  };

  const isEmpty = segments.length === 0 && gaps.length === 0 && partialList.length === 0;

  return (
    <section className="panel flex min-h-0 flex-1 flex-col overflow-hidden">
      <div className="panel-header">
        <div className="panel-title">
          <MessageSquareText className="h-4 w-4 text-zinc-400" />
          Transcripción

          {segments.length > 0 && (
            <span className="text-xs font-normal text-zinc-500">
              {segments.length} fragmentos
              {status.avgLatencyMs > 0 && ` · latencia media ${(status.avgLatencyMs / 1000).toFixed(1)} s`}
            </span>
          )}
        </div>
        <div className="flex items-center gap-1">
          <button
            type="button"
            onClick={() => usePerformanceStore.getState().setLiveText(false)}
            className="icon-btn"
            title="Ocultar la transcripción en tiempo real (se sigue transcribiendo; el equipo trabaja menos). También en la ventana flotante."
            aria-label="Ocultar la transcripción en tiempo real"
          >
            <Eye className="h-4 w-4" />
          </button>
          <button
            type="button"
            onClick={() => void copyAll()}
            disabled={segments.length === 0}
            className="btn btn-ghost btn-sm"
          >
            {copied ? <Check className="h-3.5 w-3.5 text-emerald-600" /> : <Copy className="h-3.5 w-3.5" />}
            {copied ? "Copiado" : "Copiar"}
          </button>
          {!status.active && (
            <button
              type="button"
              onClick={clearTranscript}
              disabled={isEmpty}
              className="btn btn-ghost btn-sm"
              title="Vaciar la vista (la sesión guardada no se borra)"
            >
              <Eraser className="h-3.5 w-3.5" />
              Vaciar
            </button>
          )}
        </div>
      </div>

      <div className="relative min-h-0 flex-1">
        <div ref={ref} className="absolute inset-0 overflow-y-auto px-4 py-3">
          {isEmpty ? (
            <EmptyState
              icon={MessageSquareText}
              title={status.active ? "Escuchando…" : "Aún no hay transcripción"}
              className="h-full"
            >
              {status.active
                ? "El texto aparecerá aquí en cuanto se detecte voz."
                : "Elige la fuente de audio y pulsa «Empezar». Lo que digas tú aparece en verde azulado; lo que dicen los demás, en violeta."}
            </EmptyState>
          ) : (
            <div className="mx-auto max-w-3xl space-y-1.5">
              {/* One row per segment, exactly as it is stored and shown in the Library. */}
              {rows.map((row) =>
                row.kind === "gap" ? (
                  <div key={row.key} className="grid grid-cols-[3.5rem_1fr] gap-x-3">
                    <span className="timestamp pt-0.5 text-right text-amber-600 dark:text-amber-400">
                      {formatShortClock(row.fromMs)}
                    </span>
                    <p className="rounded-md border border-dashed border-amber-300 bg-amber-50 px-2.5 py-1 text-xs text-amber-800 dark:border-amber-800 dark:bg-amber-950/30 dark:text-amber-200">
                      {row.toMs === null
                        ? "Transcripción parada: el audio se sigue grabando."
                        : `Tramo sin transcribir (hasta ${formatShortClock(row.toMs)}): el audio está grabado.`}
                    </p>
                  </div>
                ) : (
                <SegmentLine key={row.seg.id} seg={row.seg} />
                )
              )}

              {partialList.map((p) => (
                <div key={`partial-${p.channel}`} className="grid grid-cols-[3.5rem_1fr] gap-x-3">
                  <span className="timestamp pt-0.5 text-right text-zinc-300 dark:text-zinc-600">
                    {formatShortClock(p.startMs)}
                  </span>
                  <div className="min-w-0">
                    {p.speakerLabel && (
                      <p className={`text-xs font-semibold opacity-70 ${speakerTone(p.channel)}`}>{p.speakerLabel}</p>
                    )}
                    <p className="live-caret mt-0.5 text-[14px] leading-relaxed text-zinc-500 italic dark:text-zinc-400">
                      {p.text}
                    </p>
                  </div>
                </div>
              ))}
            </div>
          )}
        </div>

        {!following && !isEmpty && (
          <button
            type="button"
            onClick={jumpToBottom}
            className="btn btn-sm absolute bottom-3 left-1/2 -translate-x-1/2 shadow-md"
          >
            <ArrowDown className="h-3.5 w-3.5" />
            {status.active ? "Volver al directo" : "Ir al final"}
          </button>
        )}
      </div>

      {status.active && (
        <div className="shrink-0 border-t border-zinc-200 dark:border-zinc-800">
          {liveNotes.length > 0 && (
            <div className="max-h-24 overflow-y-auto border-b border-zinc-100 px-3 py-1.5 dark:border-zinc-800">
              {liveNotes.map((n, i) => (
                <p key={i} className="flex gap-2 text-xs text-zinc-600 dark:text-zinc-300">
                  <StickyNote className="mt-0.5 h-3 w-3 shrink-0 text-amber-500" />
                  <span className="timestamp text-zinc-400">{formatShortClock(n.ms)}</span>
                  <span className="min-w-0 flex-1 break-words">{n.text}</span>
                </p>
              ))}
            </div>
          )}
        <div className="flex items-end gap-2 px-3 py-2">
          <BookmarkPlus className="mb-1.5 h-4 w-4 shrink-0 text-zinc-400" />
          <textarea
            rows={Math.min(4, Math.max(1, noteText.split("\n").length))}
            value={noteText}
            onChange={(e) => setNoteText(e.target.value)}
            onKeyDown={(e) => {
              if (e.key === "Enter" && !e.shiftKey) {
                e.preventDefault();
                void saveNote();
              }
            }}
            placeholder="Toma notas mientras grabas (Intro guarda, Mayús+Intro salto de línea; vacío = marcador)"
            className="input min-h-7 flex-1 resize-none py-1"
          />
          {noteFeedback ? (
            <span className="text-xs font-medium text-emerald-700 dark:text-emerald-400">{noteFeedback}</span>
          ) : (
            <button type="button" onClick={() => void saveNote()} className="btn btn-sm">
              {noteText.trim() ? "Añadir nota" : "Marcador"}
            </button>
          )}
        </div>
        </div>
      )}
    </section>
  );
}
