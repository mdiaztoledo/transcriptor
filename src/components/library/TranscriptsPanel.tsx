import { useCallback, useEffect, useState } from "react";
import { ArrowUpCircle, Bot, Eye, FilePlus2, GitCompare, Pencil, Trash2 } from "lucide-react";
import {
  deleteSessionTranscript,
  formatTauriError,
  getSessionTranscript,
  listSessionTranscripts,
  promoteSessionTranscript,
  updateSessionTranscript,
  type SessionTranscriptDetail,
  type SessionTranscriptRecord,
} from "../../lib/tauri";
import { formatDateTime, formatShortClock } from "../../lib/format";
import { useLibraryStore } from "../../stores/useLibraryStore";
import type { SessionSummaryRecord } from "../../types";
import { Banner, EmptyState, Spinner } from "../ui/primitives";
import { AddTranscriptDialog } from "./AddTranscriptDialog";
import { MergeReview } from "./MergeReview";

const SOURCE_LABEL: Record<string, string> = {
  teams: "Teams",
  vtt: "VTT",
  srt: "SRT",
  docx: "Word",
  md: "Markdown",
  txt: "Texto",
  pasted: "Pegado",
  previous: "Versión anterior",
};

/**
 * The other transcripts of a session. The main one is the one shown in
 * «Transcripción»; these support it: searchable, read by the AI (if allowed), and
 * comparable word by word to take the best of each.
 */
export function TranscriptsPanel({
  session,
  hasMain,
  onCountChange,
}: {
  session: SessionSummaryRecord;
  hasMain: boolean;
  onCountChange?: (n: number) => void;
}) {
  const refreshActiveDetail = useLibraryStore((s) => s.refreshActiveDetail);
  const [items, setItems] = useState<SessionTranscriptRecord[] | null>(null);
  const [error, setError] = useState<string | null>(null);
  const [notice, setNotice] = useState<string | null>(null);
  const [adding, setAdding] = useState(false);
  const [viewing, setViewing] = useState<SessionTranscriptDetail | null>(null);
  const [comparing, setComparing] = useState<SessionTranscriptRecord | null>(null);
  const [renaming, setRenaming] = useState<{ id: string; title: string } | null>(null);
  const [confirmDelete, setConfirmDelete] = useState<string | null>(null);

  const load = useCallback(async () => {
    try {
      const list = await listSessionTranscripts(session.id);
      setItems(list);
      onCountChange?.(list.length);
    } catch (e) {
      setError(formatTauriError(e));
    }
  }, [session.id, onCountChange]);

  useEffect(() => {
    setItems(null);
    setViewing(null);
    setComparing(null);
    void load();
  }, [load]);

  const act = async (fn: () => Promise<unknown>, msg?: string) => {
    setError(null);
    try {
      await fn();
      await load();
      await refreshActiveDetail();
      if (msg) setNotice(msg);
    } catch (e) {
      setError(formatTauriError(e));
    }
  };

  if (comparing) {
    return (
      <MergeReview
        transcript={comparing}
        onClose={(applied) => {
          setComparing(null);
          void load();
          if (applied) {
            void refreshActiveDetail();
            setNotice(applied);
          }
        }}
      />
    );
  }

  return (
    <div className="mx-auto max-w-3xl space-y-3 px-4 py-3">
      <div className="flex items-start justify-between gap-3">
        <p className="text-xs leading-relaxed text-zinc-500">
          La transcripción principal es la de la pestaña «Transcripción». Aquí guardas otras de la misma reunión (Teams,
          otro modelo, versiones anteriores): se pueden buscar, la IA las usa como apoyo y puedes{" "}
          <strong>compararlas</strong> con la principal para quedarte con lo mejor de cada una.
        </p>
        <button type="button" className="btn btn-primary btn-sm shrink-0" onClick={() => setAdding(true)}>
          <FilePlus2 className="h-3.5 w-3.5" /> Añadir transcripción
        </button>
      </div>
      {error && <Banner tone="error" onClose={() => setError(null)}>{error}</Banner>}
      {notice && <Banner tone="success" onClose={() => setNotice(null)}>{notice}</Banner>}
      {items === null ? (
        <div className="flex justify-center py-6">
          <Spinner />
        </div>
      ) : items.length === 0 ? (
        <EmptyState icon={GitCompare} title="Sin transcripciones de apoyo">
          Añade la transcripción de Teams (VTT o Word), un SRT, un texto o pégala directamente. Si la principal entendió mal
          algún nombre o término, la comparación te lo enseña y lo corriges con un clic.
        </EmptyState>
      ) : (
        <ul className="space-y-2">
          {items.map((t) => (
            <li key={t.id} className="rounded-md border border-zinc-200 p-2.5 dark:border-zinc-800">
              <div className="flex items-start gap-2">
                <div className="min-w-0 flex-1">
                  {renaming?.id === t.id ? (
                    <input
                      autoFocus
                      className="input h-7 text-sm"
                      value={renaming.title}
                      onChange={(e) => setRenaming({ id: t.id, title: e.target.value })}
                      onBlur={() => {
                        const title = renaming.title;
                        setRenaming(null);
                        if (title.trim() && title !== t.title) void act(() => updateSessionTranscript(t.id, { title }));
                      }}
                      onKeyDown={(e) => {
                        if (e.key === "Enter") (e.target as HTMLInputElement).blur();
                        if (e.key === "Escape") setRenaming(null);
                      }}
                    />
                  ) : (
                    <p className="flex items-center gap-1.5 truncate text-[13px] font-semibold">
                      {t.title}
                      <button type="button" className="icon-btn h-5 w-5" onClick={() => setRenaming({ id: t.id, title: t.title })} title="Cambiar nombre">
                        <Pencil className="h-3 w-3" />
                      </button>
                    </p>
                  )}
                  <p className="mt-0.5 text-[11px] text-zinc-500">
                    {SOURCE_LABEL[t.source] ?? t.source} · {t.wordCount.toLocaleString("es-ES")} palabras · {t.hasTimes ? "con tiempos" : "sin tiempos"}
                    {t.speakers.length > 0 && ` · ${t.speakers.length} hablantes`} · {formatDateTime(t.createdAt)}
                  </p>
                </div>
                <label className="flex shrink-0 items-center gap-1 text-[11px] text-zinc-600 dark:text-zinc-300" title="La IA de la sesión la lee como apoyo">
                  <input
                    type="checkbox"
                    className="checkbox"
                    checked={t.useInAi}
                    onChange={(e) => void act(() => updateSessionTranscript(t.id, { useInAi: e.target.checked }))}
                  />
                  <Bot className="h-3 w-3" /> IA
                </label>
              </div>
              <div className="mt-2 flex flex-wrap gap-1.5">
                {hasMain && (
                  <button type="button" className="btn btn-primary btn-sm" onClick={() => setComparing(t)} title="Ver las diferencias con la principal y fusionar lo mejor">
                    <GitCompare className="h-3.5 w-3.5" /> Comparar y fusionar
                  </button>
                )}
                <button
                  type="button"
                  className="btn btn-sm"
                  onClick={() => void getSessionTranscript(t.id).then(setViewing).catch((e) => setError(formatTauriError(e)))}
                >
                  <Eye className="h-3.5 w-3.5" /> Ver
                </button>
                <button
                  type="button"
                  className="btn btn-sm"
                  onClick={() => void act(() => promoteSessionTranscript(t.id), "Ahora es la transcripción principal. La anterior queda aquí como «Versión anterior».")}
                  title="Usarla como principal; la actual se guarda aquí y puedes volver a ella"
                >
                  <ArrowUpCircle className="h-3.5 w-3.5" /> Hacer principal
                </button>
                {confirmDelete === t.id ? (
                  <button type="button" className="btn btn-danger btn-sm" onClick={() => void act(() => deleteSessionTranscript(t.id), "Transcripción eliminada.")}>
                    Pulsa otra vez para borrarla
                  </button>
                ) : (
                  <button type="button" className="btn btn-ghost btn-sm text-red-700 dark:text-red-300" onClick={() => setConfirmDelete(t.id)}>
                    <Trash2 className="h-3.5 w-3.5" /> Borrar
                  </button>
                )}
              </div>
              {viewing?.id === t.id && (
                <div className="mt-2 max-h-80 space-y-1 overflow-y-auto rounded border border-zinc-100 bg-zinc-50 p-2 text-xs dark:border-zinc-800 dark:bg-zinc-950/40">
                  {viewing.lines.map((l, i) => (
                    <p key={i}>
                      {l.startMs != null && viewing.hasTimes && <span className="timestamp mr-1.5 text-zinc-400">{formatShortClock(l.startMs)}</span>}
                      {l.speaker && <span className="mr-1 font-semibold">{l.speaker}:</span>}
                      {l.text}
                    </p>
                  ))}
                </div>
              )}
            </li>
          ))}
        </ul>
      )}
      {adding && (
        <AddTranscriptDialog
          sessionId={session.id}
          hasMain={hasMain}
          onClose={() => setAdding(false)}
          onAdded={(id) => {
            void load();
            void refreshActiveDetail();
            setNotice(id ? "Transcripción añadida. Pulsa «Comparar y fusionar» para ver en qué se diferencia de la principal." : "Transcripción añadida como principal.");
          }}
        />
      )}
    </div>
  );
}
