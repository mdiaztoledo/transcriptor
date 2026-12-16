import { useState } from "react";
import { FilePlus2, X } from "lucide-react";
import { addSessionTranscript, formatTauriError, type TranscriptInput } from "../../lib/tauri";
import { Banner, Field, Modal, Spinner } from "../ui/primitives";
import { TranscriptSourcePicker } from "./TranscriptSourcePicker";

/** Adds a transcript from another tool to a session (as support, or as the main one). */
export function AddTranscriptDialog({
  sessionId,
  hasMain,
  onClose,
  onAdded,
}: {
  sessionId: string;
  /** The session already has a main transcript. */
  hasMain: boolean;
  onClose: () => void;
  /** `supportId` is the new supporting transcript, or null when it became the main one. */
  onAdded: (supportId: string | null) => void;
}) {
  const [input, setInput] = useState<TranscriptInput | null>(null);
  const [title, setTitle] = useState("");
  const [asMain, setAsMain] = useState(false);
  const [busy, setBusy] = useState(false);
  const [error, setError] = useState<string | null>(null);

  const add = async () => {
    if (!input) return;
    setBusy(true);
    setError(null);
    try {
      const rec = await addSessionTranscript(sessionId, { ...input, title: title.trim() || null }, asMain);
      onAdded(rec?.id ?? null);
      onClose();
    } catch (e) {
      setError(formatTauriError(e));
      setBusy(false);
    }
  };

  return (
    <Modal label="Añadir transcripción" busy={busy} onClose={onClose} className="max-w-xl">
      <div className="flex items-center justify-between border-b border-zinc-200 px-4 py-3 dark:border-zinc-800">
        <h2 className="flex items-center gap-2 text-sm font-semibold">
          <FilePlus2 className="h-4 w-4" /> Añadir transcripción
        </h2>
        <button type="button" className="icon-btn" onClick={onClose} disabled={busy} title="Cerrar">
          <X className="h-4 w-4" />
        </button>
      </div>
      <div className="min-h-0 flex-1 space-y-3 overflow-y-auto p-4">
        <TranscriptSourcePicker onChange={(i, p) => {
          setInput(i);
          if (p && !title) setTitle(p.source === "teams" ? "Transcripción de Teams" : "");
        }} disabled={busy} />
        <Field label="Nombre" hint="Para distinguirla de las demás.">
          <input className="input" value={title} onChange={(e) => setTitle(e.target.value)} placeholder="Ej. Transcripción de Teams" disabled={busy} />
        </Field>
        {hasMain ? (
          <fieldset className="space-y-1.5 text-xs" disabled={busy}>
            <label className="flex items-start gap-2">
              <input type="radio" name="as-main" className="mt-0.5" checked={!asMain} onChange={() => setAsMain(false)} />
              <span>
                <span className="font-medium">Como transcripción de apoyo</span> (recomendado)
                <span className="block text-[11px] text-zinc-500">
                  Se guarda junto a la principal: se puede buscar, la IA la usa para nombres y términos, y puedes compararlas y
                  fusionar lo mejor de cada una.
                </span>
              </span>
            </label>
            <label className="flex items-start gap-2">
              <input type="radio" name="as-main" className="mt-0.5" checked={asMain} onChange={() => setAsMain(true)} />
              <span>
                <span className="font-medium">Como transcripción principal</span>
                <span className="block text-[11px] text-zinc-500">La actual se conserva como «Versión anterior» y puedes volver a ella.</span>
              </span>
            </label>
          </fieldset>
        ) : (
          <p className="text-[11px] text-zinc-500">La sesión aún no tiene texto: esta será su transcripción principal.</p>
        )}
        {error && <Banner tone="error">{error}</Banner>}
      </div>
      <div className="flex justify-end gap-2 border-t border-zinc-200 px-4 py-3 dark:border-zinc-800">
        <button type="button" className="btn btn-ghost" onClick={onClose} disabled={busy}>
          Cancelar
        </button>
        <button type="button" className="btn btn-primary" onClick={() => void add()} disabled={busy || !input}>
          {busy && <Spinner />}
          Añadir
        </button>
      </div>
    </Modal>
  );
}
