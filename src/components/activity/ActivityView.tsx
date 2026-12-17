import { useEffect } from "react";
import { ArrowDown, ArrowUp, CheckCircle2, CircleAlert, Clock, FileAudio, FileText, Hourglass, ListOrdered, Pause, Play, RefreshCw, Trash2, X } from "lucide-react";
import { useLibraryStore } from "../../stores/useLibraryStore";
import { useAppStore } from "../../stores/useAppStore";
import { useActivityStore } from "../../stores/useActivityStore";
import type { ActivityTask } from "../../lib/tauri";
import { Banner, EmptyState, Spinner } from "../ui/primitives";
import { LoadedModelsPanel } from "./LoadedModelsPanel";
import { JobProgressBar } from "../ui/JobProgressBar";
import { useJobsStore } from "../../stores/useJobsStore";

const KIND: Record<string, { label: string; icon: typeof FileAudio }> = {
  import: { label: "Importar", icon: FileAudio },
  retranscribe: { label: "Volver a transcribir", icon: RefreshCw },
  gaps: { label: "Transcribir tramos pendientes", icon: FileText },
};

const STATUS_LABEL: Record<string, string> = {
  running: "En marcha",
  queued: "En cola",
  done: "Terminada",
  failed: "Con error",
  cancelled: "Cancelada",
};

function when(iso: string | null): string {
  if (!iso) return "";
  return new Date(iso).toLocaleTimeString("es-ES", { hour: "2-digit", minute: "2-digit" });
}

/**
 * The activity screen: everything being transcribed, what waits, and what finished.
 * The queue runs one task at a time; a pause here frees the model for other work.
 */
export function ActivityView() {
  const { open, history, paused, runningId, error, loaded, refresh, pause, move, cancel, clearHistory, clearError } = useActivityStore();
  const setActiveSection = useAppStore((s) => s.setActiveSection);

  useEffect(() => {
    void refresh();
  }, [refresh]);

  const queued = open.filter((t) => t.status === "queued");
  const running = open.find((t) => t.id === runningId || t.status === "running") ?? null;

  return (
    <div className="flex h-full min-h-0 flex-col">
      <div className="flex h-12 shrink-0 items-center gap-3 border-b border-zinc-200 px-4 dark:border-zinc-800">
        <h1 className="text-base font-semibold tracking-tight">Actividad</h1>
        <span className="text-xs text-zinc-500">
          {open.length === 0 ? "Nada en curso" : `${open.length} ${open.length === 1 ? "tarea" : "tareas"}${paused ? " · cola en pausa" : ""}`}
        </span>
        <div className="ml-auto flex items-center gap-2">
          {(open.length > 0 || paused) && (
            <button
              type="button"
              className={`btn btn-sm ${paused ? "btn-primary" : ""}`}
              onClick={() => void pause(!paused)}
              title={paused ? "Reanudar la cola: sigue con la siguiente tarea" : "Pausar la cola: la tarea actual se detiene entre fragmentos y el modelo sale de memoria, para que el equipo quede libre"}
            >
              {paused ? <Play className="h-3.5 w-3.5" /> : <Pause className="h-3.5 w-3.5" />}
              {paused ? "Reanudar cola" : "Pausar cola"}
            </button>
          )}
          <button type="button" className="btn btn-ghost btn-sm" onClick={() => void refresh()} title="Actualizar">
            <RefreshCw className="h-3.5 w-3.5" />
          </button>
        </div>
      </div>

      <div className="min-h-0 flex-1 overflow-y-auto p-4">
        <div className="mx-auto max-w-3xl space-y-4">
          {error && <Banner tone="error" onClose={clearError}>{error}</Banner>}
          {paused && open.length > 0 && (
            <Banner tone="info">La cola está en pausa. Nada nuevo empieza hasta que la reanudes; el modelo ya no ocupa memoria.</Banner>
          )}

          <LoadedModelsPanel />

          {!loaded ? (
            <div className="flex justify-center py-10"><Spinner /></div>
          ) : open.length === 0 && history.length === 0 ? (
            <EmptyState icon={ListOrdered} title="Nada en curso">
              Aquí aparecen las transcripciones que se están haciendo, las que esperan su turno y las terminadas. Puedes importar un archivo o volver a transcribir una sesión y seguirlo desde aquí.
            </EmptyState>
          ) : (
            <>
              {open.length > 0 && (
                <section className="space-y-2">
                  <h2 className="text-xs font-semibold text-zinc-500">En curso y en cola</h2>
                  {running && <TaskRow task={running} index={0} total={open.length} onCancel={cancel} />}
                  {queued.map((t, i) => (
                    <TaskRow
                      key={t.id}
                      task={t}
                      index={i}
                      total={queued.length}
                      // The running task is counted too, so «n de N» matches the sidebar total.
                      ofTotal={open.length}
                      place={running ? i + 2 : i + 1}
                      onCancel={cancel}
                      onMove={(to) => void move(t.id, to)}
                      waiting
                    />
                  ))}
                </section>
              )}

              {history.length > 0 && (
                <section className="space-y-2">
                  <div className="flex items-center">
                    <h2 className="text-xs font-semibold text-zinc-500">Terminadas</h2>
                    <button type="button" className="btn btn-ghost btn-sm ml-auto" onClick={() => void clearHistory()}>
                      <Trash2 className="h-3.5 w-3.5" /> Limpiar terminadas
                    </button>
                  </div>
                  {history.map((t) => (
                    <HistoryRow
                      key={t.id}
                      task={t}
                      onOpen={(sid) => {
                        void useLibraryStore.getState().selectSession(sid);
                        setActiveSection("library");
                      }}
                    />
                  ))}
                </section>
              )}
            </>
          )}
        </div>
      </div>
    </div>
  );
}

function TaskRow({
  task,
  index,
  total,
  onCancel,
  onMove,
  waiting = false,
  place,
  ofTotal,
}: {
  task: ActivityTask;
  index: number;
  total: number;
  onCancel: (id: string) => void;
  onMove?: (to: number) => void;
  waiting?: boolean;
  /** Position counting the running task, and the total of open tasks. */
  place?: number;
  ofTotal?: number;
}) {
  const K = KIND[task.kind] ?? { label: task.kind, icon: FileText };
  const Icon = K.icon;
  const isRunning = task.status === "running";
  // The task id is the job id, so its live progress (phase, percent, time left) comes from here.
  const job = useJobsStore((s) => s.jobs[task.id]);
  return (
    <div className="rounded-md border border-zinc-200 p-3 dark:border-zinc-800">
      <div className="flex items-center gap-2">
        <Icon className="h-4 w-4 shrink-0 text-accent-600 dark:text-accent-400" />
        <span className="text-[13px] font-medium">{K.label}</span>
        <span className="min-w-0 flex-1 truncate text-[13px] text-zinc-500" title={task.label}>· {task.label}</span>
        <span className={`shrink-0 rounded-full px-2 py-0.5 text-[11px] ${isRunning ? "bg-accent-100 text-accent-800 dark:bg-accent-500/15 dark:text-accent-200" : "bg-zinc-100 text-zinc-600 dark:bg-zinc-800 dark:text-zinc-300"}`}>
          {isRunning ? "En marcha" : `En cola · ${place ?? index + 1} de ${ofTotal ?? total}`}
        </span>
      </div>
      {isRunning && (
        <div className="mt-2">
          <JobProgressBar job={job} />
        </div>
      )}
      <div className="mt-2 flex items-center gap-2 text-[11px] text-zinc-500">
        <span>{isRunning ? "" : "Espera su turno"}</span>
        <span className="ml-auto flex items-center gap-1">
          {waiting && onMove && (
            <>
              <button type="button" className="icon-btn h-6 w-6" disabled={index === 0} onClick={() => onMove(index - 1)} title="Subir en la cola" aria-label="Subir en la cola">
                <ArrowUp className="h-3.5 w-3.5" />
              </button>
              <button type="button" className="icon-btn h-6 w-6" disabled={index >= total - 1} onClick={() => onMove(index + 1)} title="Bajar en la cola" aria-label="Bajar en la cola">
                <ArrowDown className="h-3.5 w-3.5" />
              </button>
              <button type="button" className="btn btn-ghost btn-sm h-6" onClick={() => onMove(0)} title="Pasarla la primera de la cola (no interrumpe la que está en marcha)">
                <Hourglass className="h-3 w-3" /> Primera
              </button>
            </>
          )}
          <button type="button" className="btn btn-sm h-6" onClick={() => onCancel(task.id)}>
            <X className="h-3 w-3" /> Cancelar
          </button>
        </span>
      </div>
    </div>
  );
}

function HistoryRow({ task, onOpen }: { task: ActivityTask; onOpen: (sessionId: string) => void }) {
  const K = KIND[task.kind] ?? { label: task.kind, icon: FileText };
  const failed = task.status === "failed";
  const StatusIcon = task.status === "done" ? CheckCircle2 : failed ? CircleAlert : Clock;
  const sid = task.resultSessionId ?? task.sessionId;
  return (
    <div className="flex items-center gap-2 rounded-md border border-zinc-200 px-3 py-2 text-[13px] dark:border-zinc-800">
      <StatusIcon className={`h-4 w-4 shrink-0 ${failed ? "text-red-600" : task.status === "done" ? "text-emerald-600" : "text-zinc-400"}`} />
      <span className="font-medium">{K.label}</span>
      <span className="min-w-0 flex-1 truncate text-zinc-500" title={task.message}>· {task.label}</span>
      <span className={`hidden truncate text-[12px] sm:inline ${failed ? "text-red-600" : "text-zinc-500"}`} title={task.message}>
        {task.message}
      </span>
      <span className="shrink-0 text-[11px] text-zinc-400">{STATUS_LABEL[task.status] ?? task.status} · {when(task.finishedAt)}</span>
      {sid && task.status === "done" && (
        <button type="button" className="btn btn-ghost btn-sm h-6 shrink-0" onClick={() => onOpen(sid)}>
          Abrir sesión
        </button>
      )}
    </div>
  );
}

