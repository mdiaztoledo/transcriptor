import { useCallback, useEffect, useState } from "react";
import { Cpu, Download, Pause, X } from "lucide-react";
import {
  cancelActivity,
  checkUnloadTranscription,
  formatTauriError,
  loadedModels,
  setQueuePaused,
  unloadLocalAiModel,
  unloadTranscriptionModel,
  type LoadedModel,
  type MemoryReport,
} from "../../lib/tauri";
import { formatBytes } from "../../lib/format";
import { useActivityStore } from "../../stores/useActivityStore";
import { Banner, Modal, Spinner } from "../ui/primitives";

/**
 * The models loaded in memory, what each uses (RAM and video memory), and a way to
 * unload them on purpose. A model a task is using asks first: pause the task and unload,
 * cancel the task and unload, or do nothing.
 */
export function LoadedModelsPanel() {
  const [report, setReport] = useState<MemoryReport | null>(null);
  const [error, setError] = useState<string | null>(null);
  const [asking, setAsking] = useState<{ model: LoadedModel; task: string } | null>(null);
  const [busy, setBusy] = useState(false);

  const refresh = useCallback(async () => {
    try {
      setReport(await loadedModels());
      setError(null);
    } catch (err) {
      setError(formatTauriError(err));
    }
  }, []);

  useEffect(() => {
    void refresh();
    const t = setInterval(() => {
      if (!document.hidden) void refresh();
    }, 3000);
    return () => clearInterval(t);
  }, [refresh]);

  const unload = async (model: LoadedModel) => {
    setError(null);
    if (model.kind === "local-ai") {
      if (model.inUse) {
        setError("La IA está respondiendo ahora. Espera a que termine o cancela la respuesta.");
        return;
      }
      await run(() => unloadLocalAiModel());
      return;
    }
    // Transcription model: a task may be using it.
    const check = await checkUnloadTranscription();
    if (check.inUse) {
      setAsking({ model, task: check.task ?? "una transcripción" });
      return;
    }
    await run(() => unloadTranscriptionModel());
  };

  const run = async (fn: () => Promise<unknown>) => {
    setBusy(true);
    try {
      await fn();
      await refresh();
    } catch (err) {
      setError(formatTauriError(err));
    } finally {
      setBusy(false);
    }
  };

  const choose = async (c: "pause" | "cancel" | "nothing") => {
    if (!asking) return;
    if (c === "nothing") {
      setAsking(null);
      return;
    }
    const model = asking.model;
    setAsking(null);
    await run(async () => {
      if (c === "pause") {
        // Paused: the task stops between fragments and the queue releases the model.
        await setQueuePaused(true);
        await useActivityStore.getState().refresh();
      } else {
        // Cancel the running task; the model is then free.
        const running = useActivityStore.getState().runningId;
        if (running) await cancelActivity(running);
        await useActivityStore.getState().refresh();
      }
      if (model.kind === "transcription") await unloadTranscriptionModel();
    });
  };

  const total = report?.total ?? null;
  const size = (m: { ramBytes: number; vramBytes: number }) =>
    [m.ramBytes > 0 && `RAM ${formatBytes(m.ramBytes)}`, m.vramBytes > 0 && `VRAM ${formatBytes(m.vramBytes)}`].filter(Boolean).join(" · ");

  return (
    <section className="space-y-2">
      <div className="flex items-center gap-2">
        <h2 className="text-xs font-semibold text-zinc-500">Modelos en memoria</h2>
        {report && (
          <span className="text-[11px] text-zinc-500">
            {report.models.length === 0 ? "Ninguno" : `${report.models.length} cargado${report.models.length === 1 ? "" : "s"}`}
            {total && size(total) ? ` · ≈ ${size(total)}` : ""}
          </span>
        )}
        {busy && <Spinner />}
      </div>

      {error && <Banner tone="error" onClose={() => setError(null)}>{error}</Banner>}

      {!report ? (
        <div className="flex justify-center py-4"><Spinner /></div>
      ) : report.models.length === 0 ? (
        <p className="rounded-md border border-dashed border-zinc-200 px-3 py-3 text-xs text-zinc-500 dark:border-zinc-800">
          No hay ningún modelo de IA cargado en memoria. Se cargan al transcribir o al preguntar, y se liberan solos cuando llevan un rato sin usarse.
        </p>
      ) : (
        <ul className="space-y-1.5">
          {report.models.map((m) => (
            <li key={`${m.kind}-${m.name}`} className="flex items-center gap-3 rounded-md border border-zinc-200 px-3 py-2 dark:border-zinc-800">
              <Cpu className="h-4 w-4 shrink-0 text-accent-600 dark:text-accent-400" />
              <div className="min-w-0 flex-1">
                <p className="truncate text-[13px] font-medium">{m.name}</p>
                <p className="text-[11px] text-zinc-500">
                  {m.kind === "local-ai" ? "IA local" : "Transcripción"} · {m.gpu ? "gráfica" : "procesador"} ·{" "}
                  {m.inUse ? `en uso por: ${m.inUseBy}` : m.autoReleaseSecs > 0 ? `libre; se libera sola tras ${Math.round(m.autoReleaseSecs / 60)} min sin usar` : "libre"}
                </p>
              </div>
              {m.memory && size(m.memory) && (
                <div className="shrink-0 text-right text-[11px] tabular-nums text-zinc-500" title="Medido al cargar el modelo (aproximado)">
                  {m.memory.ramBytes > 0 && <div>≈ RAM {formatBytes(m.memory.ramBytes)}</div>}
                  {m.memory.vramBytes > 0 && <div>≈ VRAM {formatBytes(m.memory.vramBytes)}</div>}
                </div>
              )}
              {m.inUseBy !== "Grabación en curso" && (
                <button type="button" className="btn btn-sm shrink-0" onClick={() => void unload(m)} disabled={busy}>
                  <Download className="h-3.5 w-3.5 rotate-180" /> Descargar de memoria
                </button>
              )}
            </li>
          ))}
        </ul>
      )}

      {asking && (
        <Modal label="El modelo está en uso" busy={busy} onClose={() => setAsking(null)} className="max-w-md">
          <div className="flex items-center justify-between border-b border-zinc-200 px-4 py-3 dark:border-zinc-800">
            <h2 className="text-sm font-semibold">{asking.model.name} está en uso</h2>
            <button type="button" className="icon-btn" onClick={() => setAsking(null)} title="Cerrar">
              <X className="h-4 w-4" />
            </button>
          </div>
          <div className="space-y-2 p-4 text-xs">
            <p className="text-zinc-600 dark:text-zinc-300">
              Lo está usando <strong>{asking.task}</strong>. Si lo descargas de memoria, esa tarea no puede seguir con él. Elige:
            </p>
            <div className="grid gap-2">
              <button type="button" className="btn justify-start" onClick={() => void choose("pause")} disabled={busy}>
                <Pause className="h-3.5 w-3.5" /> Pausar la tarea y descargar el modelo
              </button>
              <button type="button" className="btn justify-start text-red-700 dark:text-red-300" onClick={() => void choose("cancel")} disabled={busy}>
                <X className="h-3.5 w-3.5" /> Cancelar la tarea y descargar el modelo
              </button>
              <button type="button" className="btn btn-ghost justify-start" onClick={() => void choose("nothing")} disabled={busy}>
                No hacer nada (dejarlo cargado)
              </button>
            </div>
          </div>
        </Modal>
      )}
    </section>
  );
}
