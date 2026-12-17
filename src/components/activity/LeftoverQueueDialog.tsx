import { useState } from "react";
import { ListChecks, Pause, Play, X } from "lucide-react";
import { useActivityStore } from "../../stores/useActivityStore";
import { cancelActivity, formatTauriError } from "../../lib/tauri";
import { Modal } from "../ui/primitives";

/**
 * Shown on start when the last run closed with tasks still in the queue. Nothing runs
 * until the user chooses: continue, keep it paused, or cancel the work.
 */
export function LeftoverQueueDialog({ onDone }: { onDone: () => void }) {
  const { open, refresh, pause } = useActivityStore();
  const [busy, setBusy] = useState(false);
  const [error, setError] = useState<string | null>(null);
  const n = open.length;

  // The dialog closes only when the choice really took effect.
  const run = async (fn: () => Promise<void>) => {
    setBusy(true);
    setError(null);
    try {
      await fn();
      await refresh();
      onDone();
    } catch (err) {
      setError(err instanceof Error ? err.message : formatTauriError(err));
      setBusy(false);
    }
  };

  return (
    <Modal label="Hay actividad pendiente" busy={busy} onClose={onDone} className="max-w-md">
      <div className="flex items-center justify-between border-b border-zinc-200 px-4 py-3 dark:border-zinc-800">
        <h2 className="flex items-center gap-2 text-sm font-semibold">
          <ListChecks className="h-4 w-4 text-accent-600" /> Quedaban transcripciones pendientes
        </h2>
        <button type="button" className="icon-btn" onClick={onDone} disabled={busy} title="Cerrar">
          <X className="h-4 w-4" />
        </button>
      </div>
      <div className="space-y-3 p-4 text-xs">
        <p className="text-zinc-600 dark:text-zinc-300">
          Al cerrar la aplicación quedaban {n} {n === 1 ? "tarea" : "tareas"} en la cola. Nada se ha empezado todavía. Elige:
        </p>
        <div className="grid gap-2">
          <button type="button" className="btn btn-primary justify-start" disabled={busy} onClick={() => run(() => pause(false))}>
            <Play className="h-3.5 w-3.5" /> Continuar la cola
          </button>
          <button type="button" className="btn justify-start" disabled={busy} onClick={() => run(async () => { await pause(true); })}>
            <Pause className="h-3.5 w-3.5" /> Dejarla pausada (la reanudo desde Actividad)
          </button>
          <button
            type="button"
            className="btn justify-start text-red-700 dark:text-red-300"
            disabled={busy}
            onClick={() =>
              run(async () => {
                for (const t of open) await cancelActivity(t.id);
                await pause(false);
              })
            }
          >
            Cancelar los trabajos pendientes
          </button>
        </div>
        {error && <p className="text-red-600">{error}</p>}
      </div>
    </Modal>
  );
}
