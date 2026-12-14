import { formatDuration } from "../../lib/format";
import type { JobProgress } from "../../lib/tauri";

const PHASE_LABEL: Record<JobProgress["phase"], string> = {
  preparing: "Preparando",
  readingAudio: "Leyendo el audio",
  analysing: "Buscando las partes con voz",
  transcribing: "Transcribiendo",
  saving: "Guardando",
  done: "Terminado",
  failed: "Con error",
  cancelled: "Cancelado",
};

/**
 * Progress of an import or retranscription: bar, percentage, phase, time left and
 * how fast it goes. The time left is only shown once it is reasonably known.
 */
export function JobProgressBar({
  job,
  extraFraction,
  compact = false,
}: {
  job: JobProgress | undefined;
  /** Overrides the bar (e.g. several files: finished files plus this one). */
  extraFraction?: number;
  compact?: boolean;
}) {
  const fraction = Math.min(1, Math.max(0, extraFraction ?? job?.fraction ?? 0));
  const pct = Math.round(fraction * 100);
  const phase = job ? PHASE_LABEL[job.phase] : "Preparando";
  const remaining =
    job && job.remainingMs != null && job.phase !== "done" && job.phase !== "failed" && job.phase !== "cancelled"
      ? job.remainingMs
      : null;
  return (
    <div className="space-y-1" role="progressbar" aria-valuemin={0} aria-valuemax={100} aria-valuenow={pct} aria-label={phase}>
      <div className="h-1.5 overflow-hidden rounded-full bg-zinc-200 dark:bg-zinc-800">
        <div className="h-full rounded-full bg-accent-500 transition-[width] duration-300" style={{ width: `${pct}%` }} />
      </div>
      <div className="flex items-center justify-between gap-2 text-[11px] text-zinc-500 dark:text-zinc-400">
        <span className="truncate">
          {phase} · {pct} %
        </span>
        <span className="shrink-0 tabular-nums">
          {remaining != null ? `quedan ≈ ${remaining < 5000 ? "unos segundos" : formatDuration(remaining)}` : ""}
          {!compact && job?.speedX ? `${remaining != null ? " · " : ""}${job.speedX.toFixed(1)}× tiempo real` : ""}
        </span>
      </div>
    </div>
  );
}
