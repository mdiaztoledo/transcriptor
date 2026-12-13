import { useCallback, useEffect, useMemo, useState } from "react";
import { FileQuestion, Gauge, HardDrive, RefreshCw, Search, Trash2, Wand2, X } from "lucide-react";
import {
  adoptOrphanAudio,
  compressSessionsAudio,
  deleteOrphanAudio,
  formatTauriError,
  getAppSettings,
  removeSessionsAudioToTrash,
  scanAudioFolder,
} from "../../lib/tauri";
import type { AudioFolderEntry, AudioFolderReport } from "../../lib/tauri";
import { formatBytes, formatDateTime } from "../../lib/format";
import { useLibraryStore } from "../../stores/useLibraryStore";
import { Banner, Spinner } from "../ui/primitives";

type Tab = "unoptimised" | "orphans" | "filter";

function FileRow({
  f,
  checked,
  onToggle,
}: {
  f: AudioFolderEntry;
  checked: boolean;
  onToggle: () => void;
}) {
  return (
    <label className="flex cursor-pointer items-center gap-3 border-b border-zinc-100 px-3 py-1.5 text-xs last:border-b-0 hover:bg-zinc-50 dark:border-zinc-800 dark:hover:bg-zinc-800/50">
      <input type="checkbox" className="checkbox" checked={checked} onChange={onToggle} />
      <span className="min-w-0 flex-1">
        <span className="block truncate font-medium text-zinc-800 dark:text-zinc-100" title={f.sessionTitle ?? f.fileName}>
          {f.sessionTitle ?? f.fileName}
        </span>
        <span className="block truncate text-[11px] text-zinc-500" title={f.path}>
          {f.fileName}
          {f.modifiedAt && ` · ${formatDateTime(f.modifiedAt)}`}
        </span>
      </span>
      <span className="chip shrink-0 bg-zinc-100 uppercase text-zinc-600 dark:bg-zinc-800 dark:text-zinc-300">{f.format}</span>
      <span className="w-20 shrink-0 text-right tabular-nums text-zinc-600 dark:text-zinc-300">{formatBytes(f.sizeBytes)}</span>
    </label>
  );
}

/** Reviews the audio folder: unoptimised files, orphans, and big or old recordings. */
export function AudioMaintenanceDialog({ onClose }: { onClose: () => void }) {
  const [report, setReport] = useState<AudioFolderReport | null>(null);
  const [scanning, setScanning] = useState(true);
  const [tab, setTab] = useState<Tab>("unoptimised");
  const [checked, setChecked] = useState<Set<string>>(new Set());
  const [busy, setBusy] = useState(false);
  const [confirm, setConfirm] = useState<string | null>(null);
  const [message, setMessage] = useState<{ tone: "success" | "error" | "info"; text: string } | null>(null);
  const [minMb, setMinMb] = useState(50);
  const [olderDays, setOlderDays] = useState(0);
  const [formatLabel, setFormatLabel] = useState("Opus 24 kbps");

  const scan = useCallback(async () => {
    setScanning(true);
    try {
      setReport(await scanAudioFolder());
    } catch (err) {
      setMessage({ tone: "error", text: formatTauriError(err) });
    } finally {
      setScanning(false);
    }
  }, []);

  useEffect(() => {
    void scan();
    void getAppSettings()
      .then((s) => setFormatLabel(`${s.audioFormat.toUpperCase()}${["opus", "mp3"].includes(s.audioFormat) ? ` ${s.audioBitrateKbps} kbps` : ""}`))
      .catch(() => {});
  }, [scan]);

  const filtered = useMemo(() => {
    if (!report) return [];
    const minBytes = minMb * 1_000_000;
    const cutoff = olderDays > 0 ? Date.now() - olderDays * 86_400_000 : null;
    return report.all.filter(
      (f) =>
        f.sessionId &&
        f.sizeBytes >= minBytes &&
        (cutoff === null || (f.modifiedAt !== null && new Date(f.modifiedAt).getTime() < cutoff))
    );
  }, [report, minMb, olderDays]);

  const list = tab === "unoptimised" ? report?.unoptimised ?? [] : tab === "orphans" ? report?.orphans ?? [] : filtered;
  const selected = list.filter((f) => checked.has(f.path));
  const selectedBytes = selected.reduce((t, f) => t + f.sizeBytes, 0);
  const allChecked = list.length > 0 && selected.length === list.length;

  useEffect(() => {
    // A fresh selection per tab avoids acting on files the user can't see.
    setChecked(new Set());
    setConfirm(null);
  }, [tab, report]);

  const toggle = (path: string) =>
    setChecked((prev) => {
      const next = new Set(prev);
      if (next.has(path)) next.delete(path);
      else next.add(path);
      return next;
    });

  const run = async (action: () => Promise<string>) => {
    setBusy(true);
    setConfirm(null);
    setMessage(null);
    try {
      const text = await action();
      setMessage({ tone: "success", text });
      await scan();
      void useLibraryStore.getState().refreshList();
      void useLibraryStore.getState().refreshActiveDetail();
    } catch (err) {
      setMessage({ tone: "error", text: formatTauriError(err) });
    } finally {
      setBusy(false);
    }
  };

  const sessionIds = selected.map((f) => f.sessionId).filter((id): id is string => Boolean(id));

  const optimise = () =>
    run(async () => {
      const r = await compressSessionsAudio({ sessionIds });
      return r.converted
        ? `${r.converted} audios convertidos: de ${formatBytes(r.bytesBefore)} a ${formatBytes(r.bytesAfter)}.${r.failed ? ` ${r.failed} no se pudieron convertir y se dejaron igual.` : ""}`
        : "No había nada que convertir.";
    });

  const adopt = () =>
    run(async () => {
      const r = await adoptOrphanAudio(selected.map((f) => f.path));
      return `${r.done} sesiones creadas en la Biblioteca (sin transcribir).${r.failed ? ` ${r.failed} archivos no se pudieron leer.` : ""}`;
    });

  const removeOrphans = () =>
    run(async () => {
      const r = await deleteOrphanAudio(selected.map((f) => f.path));
      return `${r.done} archivos enviados a la Papelera de Windows (${formatBytes(r.bytes)}).${r.failed ? ` ${r.failed} no se borraron.` : ""}`;
    });

  const removeSessionAudio = () =>
    run(async () => {
      const r = await removeSessionsAudioToTrash(sessionIds);
      return `Audio quitado de ${r.done} sesiones (${formatBytes(r.bytes)}) y enviado a la Papelera de Windows. La transcripción, las notas y los documentos se conservan.`;
    });

  const askThenRun = (key: string, fn: () => void) => {
    if (confirm === key) fn();
    else setConfirm(key);
  };

  const tabs: { id: Tab; label: string; icon: typeof Gauge; count?: number; bytes?: number }[] = [
    { id: "unoptimised", label: "Sin optimizar", icon: Gauge, count: report?.unoptimised.length, bytes: report?.unoptimisedBytes },
    { id: "orphans", label: "Huérfanos", icon: FileQuestion, count: report?.orphans.length, bytes: report?.orphanBytes },
    { id: "filter", label: "Grandes o antiguos", icon: Search },
  ];

  return (
    <div className="fixed inset-0 z-50 flex items-center justify-center bg-black/40 p-4" onMouseDown={(e) => e.target === e.currentTarget && !busy && onClose()}>
      <div className="flex max-h-[85vh] w-full max-w-3xl flex-col overflow-hidden rounded-lg border border-zinc-200 bg-white shadow-xl dark:border-zinc-700 dark:bg-zinc-900">
        <div className="flex items-center justify-between border-b border-zinc-200 px-4 py-3 dark:border-zinc-800">
          <div>
            <p className="flex items-center gap-2 text-sm font-semibold">
              <HardDrive className="h-4 w-4 text-zinc-400" />
              Mantenimiento de audio
            </p>
            {report && (
              <p className="mt-0.5 text-xs text-zinc-500">
                {report.totalFiles} archivos · {formatBytes(report.totalBytes)} en {report.audioDir}
                {report.missingFiles > 0 && ` · ${report.missingFiles} sesiones apuntan a un audio que ya no existe`}
              </p>
            )}
          </div>
          <div className="flex items-center gap-1">
            <button type="button" className="btn btn-ghost btn-sm" disabled={scanning || busy} onClick={() => void scan()}>
              {scanning ? <Spinner /> : <RefreshCw className="h-3.5 w-3.5" />}
              Revisar otra vez
            </button>
            <button type="button" className="icon-btn" disabled={busy} onClick={onClose} title="Cerrar">
              <X className="h-4 w-4" />
            </button>
          </div>
        </div>

        <div className="flex gap-1 border-b border-zinc-200 px-3 pt-2 dark:border-zinc-800">
          {tabs.map((t) => (
            <button
              key={t.id}
              type="button"
              onClick={() => setTab(t.id)}
              className={`flex items-center gap-1.5 rounded-t-md border-b-2 px-3 py-1.5 text-xs font-medium ${
                tab === t.id ? "border-accent-500 text-zinc-900 dark:text-zinc-50" : "border-transparent text-zinc-500 hover:text-zinc-800 dark:hover:text-zinc-200"
              }`}
            >
              <t.icon className="h-3.5 w-3.5" />
              {t.label}
              {t.count !== undefined && (
                <span className="chip bg-zinc-100 text-zinc-600 dark:bg-zinc-800 dark:text-zinc-300">
                  {t.count}
                  {t.bytes ? ` · ${formatBytes(t.bytes)}` : ""}
                </span>
              )}
            </button>
          ))}
        </div>

        <div className="space-y-2 px-4 py-3 text-xs text-zinc-600 dark:text-zinc-300">
          {tab === "unoptimised" && (
            <p>
              Grabaciones que ocupan mucho para su duración (WAV, FLAC u otros formatos sin comprimir). Al optimizarlas se
              convierten a {formatLabel} (el formato de Ajustes); cada original solo se borra tras comprobar el nuevo archivo.
            </p>
          )}
          {tab === "orphans" && (
            <p>
              Archivos de la carpeta de audio que no pertenecen a ninguna sesión (por ejemplo, de una grabación que se cortó o
              de una sesión borrada a mano). Puedes crear una sesión para cada uno y transcribirlos después, o mandarlos a la
              Papelera de Windows.
            </p>
          )}
          {tab === "filter" && (
            <div className="flex flex-wrap items-center gap-3">
              <label className="flex items-center gap-1.5">
                Más de
                <input type="number" min={0} className="input h-7 w-20" value={minMb} onChange={(e) => setMinMb(Math.max(0, Number(e.target.value) || 0))} />
                MB
              </label>
              <label className="flex items-center gap-1.5">
                y con más de
                <input type="number" min={0} className="input h-7 w-20" value={olderDays} onChange={(e) => setOlderDays(Math.max(0, Number(e.target.value) || 0))} />
                días (0 = cualquier fecha)
              </label>
              <span className="text-zinc-500">
                {filtered.length} archivos · {formatBytes(filtered.reduce((t, f) => t + f.sizeBytes, 0))}
              </span>
            </div>
          )}
        </div>

        <div className="min-h-0 flex-1 overflow-y-auto border-y border-zinc-200 dark:border-zinc-800">
          {scanning && !report ? (
            <div className="flex justify-center py-10">
              <Spinner className="h-5 w-5 text-zinc-400" />
            </div>
          ) : !report ? (
            <div className="flex flex-col items-center gap-2 px-4 py-8 text-center text-xs text-zinc-500">
              <p>No se pudo revisar la carpeta de audio.</p>
              <button type="button" className="btn btn-sm" onClick={() => void scan()}>
                <RefreshCw className="h-3.5 w-3.5" /> Intentar otra vez
              </button>
            </div>
          ) : list.length === 0 ? (
            <p className="px-4 py-8 text-center text-xs text-zinc-500">
              {tab === "unoptimised" ? "Todo está optimizado." : tab === "orphans" ? "No hay archivos huérfanos." : "Ningún archivo cumple el filtro."}
            </p>
          ) : (
            <>
              <label className="sticky top-0 z-10 flex items-center gap-3 border-b border-zinc-200 bg-zinc-50 px-3 py-1.5 text-xs font-medium dark:border-zinc-800 dark:bg-zinc-900">
                <input
                  type="checkbox"
                  className="checkbox"
                  checked={allChecked}
                  onChange={() => setChecked(allChecked ? new Set() : new Set(list.map((f) => f.path)))}
                />
                {selected.length ? `${selected.length} seleccionados · ${formatBytes(selectedBytes)}` : "Seleccionar todos"}
              </label>
              {list.map((f) => (
                <FileRow key={f.path} f={f} checked={checked.has(f.path)} onToggle={() => toggle(f.path)} />
              ))}
            </>
          )}
        </div>

        {message && (
          <div className="px-4 pt-3">
            <Banner tone={message.tone} onClose={() => setMessage(null)}>
              {message.text}
            </Banner>
          </div>
        )}

        <div className="flex flex-wrap items-center justify-end gap-2 px-4 py-3">
          {tab === "unoptimised" && (
            <button type="button" className="btn btn-primary" disabled={busy || selected.length === 0} onClick={() => void optimise()}>
              {busy ? <Spinner /> : <Wand2 className="h-3.5 w-3.5" />}
              Optimizar seleccionados
            </button>
          )}
          {tab === "orphans" && (
            <>
              <button
                type="button"
                className={`btn ${confirm === "orphans" ? "btn-danger" : ""}`}
                disabled={busy || selected.length === 0}
                onClick={() => askThenRun("orphans", () => void removeOrphans())}
              >
                <Trash2 className="h-3.5 w-3.5" />
                {confirm === "orphans" ? "Pulsa otra vez para borrar" : "Enviar a la Papelera"}
              </button>
              <button type="button" className="btn btn-primary" disabled={busy || selected.length === 0} onClick={() => void adopt()}>
                {busy ? <Spinner /> : <FileQuestion className="h-3.5 w-3.5" />}
                Crear sesiones
              </button>
            </>
          )}
          {tab === "filter" && (
            <>
              <button type="button" className="btn" disabled={busy || selected.length === 0} onClick={() => void optimise()}>
                <Wand2 className="h-3.5 w-3.5" />
                Optimizar
              </button>
              <button
                type="button"
                className={`btn ${confirm === "filter" ? "btn-danger" : ""}`}
                disabled={busy || selected.length === 0}
                onClick={() => askThenRun("filter", () => void removeSessionAudio())}
                title="Quita el audio de esas sesiones; se conservan la transcripción, las notas y los documentos"
              >
                <Trash2 className="h-3.5 w-3.5" />
                {confirm === "filter" ? "Pulsa otra vez para quitar el audio" : "Quitar el audio de esas sesiones"}
              </button>
            </>
          )}
        </div>
      </div>
    </div>
  );
}
