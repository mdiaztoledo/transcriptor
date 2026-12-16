import { useState } from "react";
import { CalendarPlus, X } from "lucide-react";
import { createManualSession, formatTauriError, type TranscriptInput } from "../../lib/tauri";
import { LANGUAGE_OPTIONS } from "../../lib/format";
import { useLibraryStore } from "../../stores/useLibraryStore";
import { Banner, Field, Modal, Spinner } from "../ui/primitives";
import { FolderChoice } from "../ui/FolderChoice";
import { TagChoice } from "../ui/TagChoice";
import { TranscriptSourcePicker } from "./TranscriptSourcePicker";

function localNow(): string {
  const d = new Date();
  d.setSeconds(0, 0);
  const off = d.getTimezoneOffset();
  return new Date(d.getTime() - off * 60_000).toISOString().slice(0, 16);
}

/**
 * A session for a meeting that was not recorded here. It can start with the
 * transcript of another tool (Teams…), or empty; audio can be added later from the
 * session itself («Añadir audio»).
 */
export function NewSessionDialog({
  onClose,
  fromTranscript = false,
}: {
  onClose: () => void;
  /** Opened from «Importar desde archivo → Transcripción»: the transcript is the point. */
  fromTranscript?: boolean;
}) {
  const { collection, refreshList, selectSession } = useLibraryStore();
  const [title, setTitle] = useState("");
  const [when, setWhen] = useState(localNow());
  const [durationMin, setDurationMin] = useState("");
  const [folderId, setFolderId] = useState<string | null>(collection.kind === "folder" ? collection.folderId : null);
  const [tagIds, setTagIds] = useState<string[]>([]);
  const [language, setLanguage] = useState("es");
  const [withTranscript, setWithTranscript] = useState(true);
  const [input, setInput] = useState<TranscriptInput | null>(null);
  const [busy, setBusy] = useState(false);
  const [error, setError] = useState<string | null>(null);

  const create = async () => {
    setBusy(true);
    setError(null);
    try {
      const minutes = Number(durationMin);
      const s = await createManualSession({
        title: title.trim(),
        startedAt: when ? new Date(when).toISOString() : null,
        durationMs: Number.isFinite(minutes) && minutes > 0 ? Math.round(minutes * 60_000) : null,
        folderId,
        tagIds,
        language,
        transcript: withTranscript ? input : null,
      });
      await refreshList();
      await selectSession(s.id);
      onClose();
    } catch (e) {
      setError(formatTauriError(e));
      setBusy(false);
    }
  };

  return (
    <Modal label={fromTranscript ? "Importar transcripción" : "Nueva sesión"} busy={busy} onClose={onClose} className="max-w-xl">
      <div className="flex items-center justify-between border-b border-zinc-200 px-4 py-3 dark:border-zinc-800">
        <h2 className="flex items-center gap-2 text-sm font-semibold">
          <CalendarPlus className="h-4 w-4" /> {fromTranscript ? "Importar transcripción" : "Nueva sesión"}
          <span className="font-normal text-zinc-500">· {fromTranscript ? "crea una sesión con su texto" : "una reunión que no se grabó aquí"}</span>
        </h2>
        <button type="button" className="icon-btn" onClick={onClose} disabled={busy} title="Cerrar">
          <X className="h-4 w-4" />
        </button>
      </div>
      <div className="min-h-0 flex-1 space-y-3 overflow-y-auto p-4">
        <Field label="Nombre">
          <input autoFocus className="input" value={title} onChange={(e) => setTitle(e.target.value)} placeholder="Ej. Comité de dirección" disabled={busy} />
        </Field>
        <div className="grid gap-3 sm:grid-cols-[1fr_7rem_8rem]">
          <Field label="Cuándo fue">
            <input type="datetime-local" className="input" value={when} onChange={(e) => setWhen(e.target.value)} disabled={busy} />
          </Field>
          <Field label="Duración (min)">
            <input type="number" min={0} className="input" value={durationMin} onChange={(e) => setDurationMin(e.target.value)} placeholder="opcional" disabled={busy} />
          </Field>
          <Field label="Idioma">
            <select className="input" value={language} onChange={(e) => setLanguage(e.target.value)} disabled={busy}>
              {LANGUAGE_OPTIONS.filter((l) => l.code !== "auto").map((l) => (
                <option key={l.code} value={l.code}>
                  {l.label}
                </option>
              ))}
            </select>
          </Field>
        </div>
        <div className="grid gap-3 sm:grid-cols-2">
          <Field label="Carpeta" group>
            <FolderChoice value={folderId} onChange={setFolderId} disabled={busy} />
          </Field>
          <Field label="Etiquetas" group>
            <TagChoice value={tagIds} onChange={setTagIds} disabled={busy} />
          </Field>
        </div>
        {!fromTranscript && (
          <label className="flex items-center gap-2 text-xs">
            <input type="checkbox" className="checkbox" checked={withTranscript} onChange={(e) => setWithTranscript(e.target.checked)} disabled={busy} />
            Añadir ya la transcripción (de Teams u otra herramienta)
          </label>
        )}
        {withTranscript && (
          <TranscriptSourcePicker
            onChange={(i, p) => {
              setInput(i);
              // Name and length from the transcript, when the user has not set them.
              if (p?.fileName && !title.trim()) setTitle(p.fileName.replace(/\.[^.]+$/, ""));
              if (p?.durationMs && !durationMin) setDurationMin(String(Math.round(p.durationMs / 60_000)));
            }}
            disabled={busy}
          />
        )}
        <p className="text-[11px] text-zinc-500">
          Después podrás añadirle el audio (y transcribirlo) u otras transcripciones desde la propia sesión.
        </p>
        {error && <Banner tone="error">{error}</Banner>}
      </div>
      <div className="flex justify-end gap-2 border-t border-zinc-200 px-4 py-3 dark:border-zinc-800">
        <button type="button" className="btn btn-ghost" onClick={onClose} disabled={busy}>
          Cancelar
        </button>
        <button type="button" className="btn btn-primary" onClick={() => void create()} disabled={busy || (withTranscript && !input)}>
          {busy && <Spinner />}
          {fromTranscript ? "Importar" : "Crear sesión"}
        </button>
      </div>
    </Modal>
  );
}
