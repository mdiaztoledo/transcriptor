import { useState } from "react";
import { Bookmark, StickyNote } from "lucide-react";
import { formatClock, formatShortClock } from "../../lib/format";
import { useLiveTranscriptStore } from "../../stores/useLiveTranscriptStore";

/** What a quick bookmark is called in the session notes. */
export const QUICK_BOOKMARK = "Marcador rápido";

/**
 * Notes and quick bookmarks while recording. Shown under the transcript in every mode
 * (live text, phrases, hidden), so taking a note never depends on how the text is shown.
 */
export function LiveNotesBar() {
  const active = useLiveTranscriptStore((s) => s.status.active);
  const sessionId = useLiveTranscriptStore((s) => s.status.sessionId);
  const addBookmark = useLiveTranscriptStore((s) => s.addBookmark);
  const [noteText, setNoteText] = useState("");
  const [feedback, setFeedback] = useState<string | null>(null);
  const [notes, setNotes] = useState<{ ms: number; text: string; session: string | null }[]>([]);

  if (!active) return null;
  const mine = notes.filter((n) => n.session === sessionId);

  const flash = (msg: string) => {
    setFeedback(msg);
    setTimeout(() => setFeedback(null), 2200);
  };

  const quickBookmark = async () => {
    const ms = await addBookmark(QUICK_BOOKMARK);
    if (ms !== null) {
      setNotes((n) => [...n, { ms, text: QUICK_BOOKMARK, session: sessionId }]);
      flash(`Marcador en ${formatClock(ms)}`);
    }
  };

  const saveNote = async () => {
    const content = noteText.trim();
    if (!content) {
      await quickBookmark();
      return;
    }
    const ms = await addBookmark(content);
    if (ms !== null) {
      setNotes((n) => [...n, { ms, text: content, session: sessionId }]);
      setNoteText("");
      flash(`Nota añadida en ${formatClock(ms)}`);
    }
  };

  return (
    <div className="shrink-0 border-t border-zinc-200 dark:border-zinc-800">
      {mine.length > 0 && (
        <div className="max-h-24 overflow-y-auto border-b border-zinc-100 px-3 py-1.5 dark:border-zinc-800">
          {mine.map((n, i) => (
            <p key={i} className="flex gap-2 text-xs text-zinc-600 dark:text-zinc-300">
              {n.text === QUICK_BOOKMARK ? (
                <Bookmark className="mt-0.5 h-3 w-3 shrink-0 text-accent-500" />
              ) : (
                <StickyNote className="mt-0.5 h-3 w-3 shrink-0 text-amber-500" />
              )}
              <span className="timestamp text-zinc-400">{formatShortClock(n.ms)}</span>
              <span className="min-w-0 flex-1 break-words">{n.text}</span>
            </p>
          ))}
        </div>
      )}
      <div className="flex items-end gap-2 px-3 py-2">
        <button type="button" onClick={() => void quickBookmark()} className="btn btn-sm shrink-0" title="Marca este momento para encontrarlo después">
          <Bookmark className="h-3.5 w-3.5" /> Marcador
        </button>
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
          placeholder="Escribe una nota (Intro guarda, Mayús+Intro salto de línea)"
          className="input min-h-7 flex-1 resize-none py-1"
          aria-label="Nota"
        />
        {feedback ? (
          <span className="shrink-0 text-xs font-medium text-emerald-700 dark:text-emerald-400">{feedback}</span>
        ) : (
          <button type="button" onClick={() => void saveNote()} className="btn btn-sm shrink-0" disabled={!noteText.trim()}>
            <StickyNote className="h-3.5 w-3.5" /> Añadir nota
          </button>
        )}
      </div>
    </div>
  );
}
