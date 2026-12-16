import { useEffect, useMemo, useState } from "react";
import { FileAudio, X } from "lucide-react";
import { forecastImports, getAppSettings, type ImportForecast } from "../../lib/tauri";
import { formatBytes, formatDuration } from "../../lib/format";
import { useJobsStore } from "../../stores/useJobsStore";
import { useLiveTranscriptStore } from "../../stores/useLiveTranscriptStore";
import { useModelsStore } from "../../stores/useModelsStore";
import { LANGUAGE_OPTIONS } from "../../lib/format";
import { Banner, Field, Modal, Spinner } from "../ui/primitives";
import { JobProgressBar } from "../ui/JobProgressBar";
import { TagChoice } from "../ui/TagChoice";
import { FolderChoice } from "../ui/FolderChoice";

type Keep = "optimised" | "original" | "none";

export const MEDIA_EXTENSIONS = ["mp3", "wav", "m4a", "m4b", "aac", "ogg", "oga", "opus", "flac", "aif", "aiff", "caf", "mp4", "mov", "mkv", "webm", "3gp", "wma"];

function stem(path: string): string {
  const name = path.split(/[\\/]/).pop() ?? path;
  const dot = name.lastIndexOf(".");
  return dot > 0 ? name.slice(0, dot) : name;
}

/**
 * Asks, before importing, how each file will be stored: name, folder, tags and what to
 * do with the audio, and shows how long the transcription should take. While it runs
 * it shows the real progress and lets the user cancel.
 */
export function ImportDialog({
  files,
  transcribe,
  vadInstalled,
  diarizationReady,
  targetSession,
  onClose,
}: {
  files: string[];
  transcribe: boolean;
  vadInstalled: boolean;
  diarizationReady: boolean;
  /** Add the audio to this existing session instead of creating one. */
  targetSession?: { id: string; title: string; hasText: boolean };
  /** Called with the ids of the sessions created (possibly none). */
  onClose: (created: string[]) => void;
}) {
  const live = useLiveTranscriptStore();
  const jobs = useJobsStore((s) => s.jobs);
  const [titles, setTitles] = useState<string[]>(() => files.map(stem));
  const [folderId, setFolderId] = useState<string | null>(null);
  const [tagIds, setTagIds] = useState<string[]>([]);
  const [keep, setKeep] = useState<Keep>("optimised");
  const [forecast, setForecast] = useState<ImportForecast[] | null>(null);
  const [forecastFailed, setForecastFailed] = useState(false);
  const [formatLabel, setFormatLabel] = useState("");
  const running = live.importingMedia;
  const models = useModelsStore((s) => s.models);
  const sttModels = useMemo(
    () => models.filter((m) => m.installed && (m.engine === "whisperCpp" || m.engine === "sherpaOnnx") && !m.id.startsWith("diarization-")),
    [models]
  );
  useEffect(() => {
    if (models.length === 0) void useModelsStore.getState().loadCatalog();
  }, [models.length]);
  // A model that is not installed (or none chosen yet) falls back to the first one.
  useEffect(() => {
    if (transcribe && sttModels.length > 0 && !sttModels.some((m) => m.id === live.selectedModelId)) {
      live.setSelectedModelId(sttModels[0].id);
    }
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [transcribe, sttModels]);

  useEffect(() => {
    void getAppSettings()
      .then((s) => {
        const f = String((s as { audioFormat?: string }).audioFormat ?? "");
        setFormatLabel(f ? f.toUpperCase() : "");
      })
      .catch(() => {});
  }, []);

  useEffect(() => {
    if (!transcribe || !live.selectedModelId) return;
    let alive = true;
    forecastImports(files, live.selectedModelId)
      .then((f) => alive && setForecast(f))
      .catch(() => alive && setForecastFailed(true));
    return () => {
      alive = false;
    };
  }, [files, transcribe, live.selectedModelId]);

  const totals = useMemo(() => {
    if (!forecast) return null;
    const audio = forecast.reduce((n, f) => n + (f.audioMs ?? 0), 0);
    const time = forecast.reduce((n, f) => n + (f.estimateMs ?? 0), 0);
    const known = forecast.every((f) => f.audioMs != null);
    return { audio, time, known, learned: forecast.every((f) => f.estimateIsLearned) };
  }, [forecast]);

  const queue = live.importQueue;
  const currentJob = queue?.jobId ? jobs[queue.jobId] : undefined;
  // Whole batch: finished files plus the share of the current one.
  const overall = queue ? (queue.done + (currentJob?.fraction ?? 0)) / queue.total : 0;

  const start = async () => {
    const created = await live.runBatchImport({
      items: files.map((filePath, i) => ({ filePath, title: titles[i] ?? "" })),
      transcribe,
      modelId: live.selectedModelId,
      language: live.language,
      initialPrompt: live.initialPrompt.trim() || null,
      useVad: vadInstalled,
      enableDiarization: live.enableDiarization && diarizationReady,
      folderId,
      tagIds,
      keepAudio: transcribe ? keep : keep === "original" ? "original" : "optimised",
      targetSessionId: targetSession?.id ?? null,
    });
    onClose(created);
  };

  return (
    <Modal label={transcribe ? "Importar y transcribir" : "Importar audio"} busy={running} onClose={() => onClose([])} className="max-w-2xl">
      <div className="flex items-center justify-between border-b border-zinc-200 px-4 py-3 dark:border-zinc-800">
        <h2 className="flex items-center gap-2 text-sm font-semibold">
          <FileAudio className="h-4 w-4" />
          {targetSession ? `Añadir audio a «${targetSession.title}»` : transcribe ? "Importar y transcribir" : "Importar solo el audio"}
          <span className="font-normal text-zinc-500">
            · {files.length} {files.length === 1 ? "archivo" : "archivos"}
          </span>
        </h2>
        <button type="button" className="icon-btn" onClick={() => onClose([])} disabled={running} title="Cerrar">
          <X className="h-4 w-4" />
        </button>
      </div>

      <div className="min-h-0 flex-1 space-y-4 overflow-y-auto p-4">
        {targetSession && (
          <Banner tone="info">
            El audio se guarda en esta sesión y se transcribe.
            {targetSession.hasText && " El texto que ya tiene (por ejemplo, el de Teams) se conserva en «Transcripciones» y podrás compararlo con el nuevo."}
          </Banner>
        )}
        <section className={`space-y-1.5 ${targetSession ? "hidden" : ""}`}>
          <p className="text-xs font-medium text-zinc-600 dark:text-zinc-300">Nombre de cada sesión</p>
          <ul className="space-y-1.5">
            {files.map((f, i) => {
              const info = forecast?.find((x) => x.filePath === f.trim()) ?? forecast?.[i];
              return (
                <li key={f} className="grid grid-cols-[1fr_auto] items-center gap-2">
                  <div className="min-w-0">
                    <input
                      className="input h-8 w-full"
                      value={titles[i] ?? ""}
                      disabled={running}
                      aria-label={`Nombre de la sesión para ${f.split(/[\\/]/).pop()}`}
                      onChange={(e) => setTitles((t) => t.map((x, j) => (j === i ? e.target.value : x)))}
                    />
                    <p className="mt-0.5 truncate text-[11px] text-zinc-500" title={f}>
                      {f.split(/[\\/]/).pop()}
                    </p>
                  </div>
                  <div className="text-right text-[11px] tabular-nums text-zinc-500">
                    {info ? (
                      <>
                        <div>{info.audioMs != null ? formatDuration(info.audioMs) : "duración ?"}</div>
                        {transcribe && info.estimateMs != null && <div>≈ {formatDuration(info.estimateMs)}</div>}
                      </>
                    ) : null}
                  </div>
                </li>
              );
            })}
          </ul>
        </section>

        <div className={`grid gap-3 sm:grid-cols-2 ${targetSession ? "hidden" : ""}`}>
          <Field label="Guardar en">
            <FolderChoice value={folderId} onChange={setFolderId} disabled={running} />
          </Field>
          <Field label="Etiquetas">
            <TagChoice value={tagIds} onChange={setTagIds} disabled={running} />
          </Field>
        </div>

        {transcribe && (
          <div className="grid gap-3 sm:grid-cols-[1fr_10rem]">
            <Field label="Modelo de transcripción">
              <select className="input" value={live.selectedModelId} disabled={running} onChange={(e) => live.setSelectedModelId(e.target.value)}>
                {sttModels.length === 0 && <option value="">Ningún modelo instalado</option>}
                {sttModels.map((m) => (
                  <option key={m.id} value={m.id}>
                    {m.name}
                  </option>
                ))}
              </select>
            </Field>
            <Field label="Idioma">
              <select className="input" value={live.language} disabled={running} onChange={(e) => live.setLanguage(e.target.value)}>
                {LANGUAGE_OPTIONS.map((l) => (
                  <option key={l.code} value={l.code}>
                    {l.label}
                  </option>
                ))}
              </select>
            </Field>
          </div>
        )}

        <fieldset className="space-y-1.5" disabled={running}>
          <legend className="mb-1 text-xs font-medium text-zinc-600 dark:text-zinc-300">Qué hacer con el audio</legend>
          {(
            [
              ["optimised", `Optimizarlo${formatLabel ? ` (${formatLabel}, el formato de Ajustes)` : ""}`, "Ocupa mucho menos y suena igual para voz."],
              ["original", "Conservar el original tal cual", "Una copia exacta del archivo, sin perder nada."],
              ...(transcribe ? [["none", "No guardar el audio", "Solo queda el texto; no podrás escucharlo ni volver a transcribirlo."]] : []),
            ] as [Keep, string, string][]
          ).map(([value, label, hint]) => (
            <label key={value} className="flex items-start gap-2 text-xs">
              <input type="radio" name="keep-audio" className="mt-0.5" checked={keep === value} onChange={() => setKeep(value)} />
              <span>
                <span className="font-medium">{label}</span>
                <span className="block text-[11px] text-zinc-500">{hint}</span>
              </span>
            </label>
          ))}
          {forecast && keep === "optimised" && forecast.every((f) => f.optimisedBytes != null) && (
            <p className="text-[11px] text-zinc-500">
              Ocupará unos {formatBytes(forecast.reduce((n, f) => n + (f.optimisedBytes ?? 0), 0))} frente a{" "}
              {formatBytes(forecast.reduce((n, f) => n + f.sizeBytes, 0))} del original.
            </p>
          )}
        </fieldset>

        {transcribe && !running && (
          <div className="rounded-md bg-zinc-50 px-3 py-2 text-xs text-zinc-600 dark:bg-zinc-950/40 dark:text-zinc-300">
            {totals ? (
              totals.known ? (
                <>
                  Audio total {formatDuration(totals.audio)} · tiempo estimado <strong>≈ {formatDuration(totals.time)}</strong>.{" "}
                  <span className="text-zinc-500">
                    {totals.learned ? "Calculado con la velocidad real de este PC con este modelo." : "Primera vez con este modelo: es una estimación; la próxima será más exacta."}
                  </span>
                </>
              ) : (
                "No se pudo leer la duración de algún archivo; el tiempo se irá afinando mientras se transcribe."
              )
            ) : forecastFailed ? (
              "No se pudo calcular la previsión; verás el avance real al empezar."
            ) : (
              <span className="inline-flex items-center gap-2">
                <Spinner /> Calculando previsión…
              </span>
            )}
          </div>
        )}

        {running && queue && (
          <div className="space-y-2 rounded-md border border-zinc-200 p-3 dark:border-zinc-800">
            <p className="text-xs font-medium">
              Archivo {Math.min(queue.done + 1, queue.total)} de {queue.total}
              <span className="ml-2 font-normal text-zinc-500">{queue.current}</span>
            </p>
            {transcribe ? (
              <JobProgressBar job={currentJob} extraFraction={queue.total > 1 ? overall : undefined} />
            ) : (
              <p className="flex items-center gap-2 text-xs text-zinc-500">
                <Spinner /> Guardando el audio…
              </p>
            )}
          </div>
        )}

        {!transcribe && !running && (
          <Banner tone="info">El audio se guarda ya; podrás transcribirlo después desde la Biblioteca.</Banner>
        )}
      </div>

      <div className="flex items-center justify-end gap-2 border-t border-zinc-200 px-4 py-3 dark:border-zinc-800">
        {running ? (
          <button type="button" className="btn" onClick={() => void live.cancelImport()}>
            Cancelar
          </button>
        ) : (
          <>
            <button type="button" className="btn btn-ghost" onClick={() => onClose([])}>
              Cerrar
            </button>
            <button type="button" className="btn btn-primary" onClick={() => void start()} disabled={transcribe && !live.selectedModelId}>
              {transcribe ? "Importar y transcribir" : "Importar"}
            </button>
          </>
        )}
      </div>
    </Modal>
  );
}
