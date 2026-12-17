import { useState } from "react";
import { AlertTriangle, X } from "lucide-react";
import { Modal, Spinner } from "../ui/primitives";

export type RecordChoice = "start-anyway" | "audio-queue" | "audio-only" | "pause-and-record";

/**
 * Asked before a recording starts while transcriptions are running or waiting. The four
 * choices are the ones the user asked for; the recommended one pauses the queue,
 * records and transcribes, and resumes the queue when the recording stops.
 */
export function RecordingConflictDialog({
  queued,
  running,
  onChoose,
  onCancel,
}: {
  queued: number;
  running: boolean;
  onChoose: (choice: RecordChoice) => Promise<void> | void;
  onCancel: () => void;
}) {
  const [busy, setBusy] = useState(false);
  const pick = async (c: RecordChoice) => {
    setBusy(true);
    try {
      await onChoose(c);
    } finally {
      setBusy(false);
    }
  };
  const what = running ? "hay una transcripción en marcha" : "hay transcripciones en cola";
  return (
    <Modal label="Hay actividad en curso" busy={busy} onClose={onCancel} className="max-w-lg">
      <div className="flex items-center justify-between border-b border-zinc-200 px-4 py-3 dark:border-zinc-800">
        <h2 className="flex items-center gap-2 text-sm font-semibold">
          <AlertTriangle className="h-4 w-4 text-amber-600" /> Hay actividad en curso
        </h2>
        <button type="button" className="icon-btn" onClick={onCancel} disabled={busy} title="Cancelar">
          <X className="h-4 w-4" />
        </button>
      </div>
      <div className="space-y-3 p-4 text-xs">
        <p className="text-zinc-600 dark:text-zinc-300">
          Ahora mismo {what} ({queued} {queued === 1 ? "tarea" : "tareas"} en Actividad). Si grabas a la vez, las dos cosas van más lentas y, con la gráfica, puede faltar memoria. Elige cómo seguir:
        </p>
        <div className="space-y-2">
          <OptionButton
            title="Pausar la cola, grabar y transcribir, y reanudarla al terminar"
            hint="Recomendado. Las tareas se detienen entre fragmentos, la grabación tiene el equipo para ella, y al detener la grabación la cola sigue donde estaba."
            recommended
            onClick={() => pick("pause-and-record")}
            disabled={busy}
          />
          <OptionButton
            title="Solo grabar el audio y transcribirlo después"
            hint="No se transcribe mientras se graba. Al terminar la grabación, su transcripción entra en la cola y se hace cuando acaben las tareas que ya hay."
            onClick={() => pick("audio-queue")}
            disabled={busy}
          />
          <OptionButton
            title="Solo grabar el audio, sin transcribirlo"
            hint="Se guarda el audio y tú decides después cuándo transcribirlo, desde la Biblioteca."
            onClick={() => pick("audio-only")}
            disabled={busy}
          />
          <OptionButton
            title="Iniciar de todos modos"
            hint="Grabar y transcribir a la vez, sin tocar la cola. Puede ir más lento y, con la gráfica, quedarse sin memoria."
            danger
            onClick={() => pick("start-anyway")}
            disabled={busy}
          />
        </div>
        <div className="flex justify-end pt-1">
          <button type="button" className="btn btn-ghost btn-sm" onClick={onCancel} disabled={busy}>
            {busy && <Spinner />} Cancelar la grabación
          </button>
        </div>
      </div>
    </Modal>
  );
}

function OptionButton({
  title,
  hint,
  onClick,
  disabled,
  recommended = false,
  danger = false,
}: {
  title: string;
  hint: string;
  onClick: () => void;
  disabled?: boolean;
  recommended?: boolean;
  danger?: boolean;
}) {
  return (
    <button
      type="button"
      onClick={onClick}
      disabled={disabled}
      className={`block w-full rounded-md border p-3 text-left transition-colors hover:bg-zinc-50 disabled:opacity-60 dark:hover:bg-zinc-800/60 ${
        recommended ? "border-accent-400 bg-accent-50/60 dark:border-accent-700 dark:bg-accent-500/10" : "border-zinc-200 dark:border-zinc-700"
      }`}
    >
      <span className={`block text-[13px] font-medium ${danger ? "text-red-700 dark:text-red-300" : ""}`}>
        {title}
        {recommended && <span className="ml-2 rounded bg-accent-600 px-1.5 py-0.5 text-[10px] font-semibold text-white">Recomendada</span>}
      </span>
      <span className="mt-0.5 block text-[11px] leading-snug text-zinc-500">{hint}</span>
    </button>
  );
}
