import { useEffect, useState } from "react";
import { save } from "@tauri-apps/plugin-dialog";
import { AlertTriangle, Download, FileAudio, FolderOpen, RefreshCw } from "lucide-react";
import {
  convertSessionAudio,
  exportSessionAudio,
  formatTauriError,
  getConversionAdvice,
  getSessionAudioInfo,
} from "../../lib/tauri";
import type { AudioFileInfo, ConversionAdvice } from "../../lib/tauri";
import { formatBytes, formatDateTime, formatDuration } from "../../lib/format";
import { useLibraryStore } from "../../stores/useLibraryStore";
import type { SessionSummaryRecord } from "../../types";
import { Banner, Field, Spinner } from "../ui/primitives";

const TARGETS: { value: string; label: string; bitrates: number[]; kbps: number }[] = [
  { value: "opus", label: "Opus · el más ligero para voz", bitrates: [16, 24, 32, 48], kbps: 24 },
  { value: "mp3", label: "MP3 · se reproduce en todas partes", bitrates: [32, 48, 64, 96, 128], kbps: 48 },
  { value: "flac", label: "FLAC · sin pérdidas", bitrates: [], kbps: 0 },
  { value: "wav", label: "WAV · sin comprimir", bitrates: [], kbps: 0 },
];

function Prop({ label, value }: { label: string; value: string }) {
  return (
    <div className="min-w-0">
      <dt className="text-[11px] text-zinc-500 dark:text-zinc-400">{label}</dt>
      <dd className="truncate text-[13px] font-medium" title={value}>
        {value}
      </dd>
    </div>
  );
}

/** Properties of the session recording, plus conversion and "save a copy as…". */
export function SessionAudioPanel({ session }: { session: SessionSummaryRecord }) {
  const revealAudio = useLibraryStore((s) => s.revealAudio);
  const refreshActiveDetail = useLibraryStore((s) => s.refreshActiveDetail);
  const [info, setInfo] = useState<AudioFileInfo | null>(null);
  const [loading, setLoading] = useState(true);
  const [target, setTarget] = useState("mp3");
  const [kbps, setKbps] = useState(48);
  const [advice, setAdvice] = useState<ConversionAdvice | null>(null);
  const [busy, setBusy] = useState<"convert" | "export" | null>(null);
  const [message, setMessage] = useState<{ tone: "success" | "error"; text: string } | null>(null);

  useEffect(() => {
    let alive = true;
    setLoading(true);
    setMessage(null);
    void getSessionAudioInfo(session.id)
      .then((i) => {
        if (!alive) return;
        setInfo(i);
        // Suggest the most useful change: lossless → Opus, Opus → MP3, MP3 → Opus.
        const next = i && (i.lossless || i.format === "mp3") ? "opus" : "mp3";
        setTarget(next);
        setKbps(TARGETS.find((t) => t.value === next)?.kbps ?? 24);
      })
      .catch(() => alive && setInfo(null))
      .finally(() => alive && setLoading(false));
    return () => {
      alive = false;
    };
    // Keyed on the session only: a conversion changes the path, and must keep the
    // format and quality the user just chose.
  }, [session.id]);

  const targetDef = TARGETS.find((t) => t.value === target) ?? TARGETS[0];

  useEffect(() => {
    if (!info) return;
    let alive = true;
    void getConversionAdvice(session.id, target, targetDef.bitrates.length ? kbps : null)
      .then((a) => alive && setAdvice(a))
      .catch(() => alive && setAdvice(null));
    return () => {
      alive = false;
    };
  }, [info, session.id, target, kbps, targetDef.bitrates.length]);

  if (loading) {
    return (
      <div className="flex justify-center py-10">
        <Spinner className="h-5 w-5 text-zinc-400" />
      </div>
    );
  }
  if (!info) {
    return (
      <div className="mx-auto max-w-3xl px-4 py-6">
        <Banner tone="info">Esta sesión no tiene audio guardado (o el archivo ya no está en la carpeta de audio).</Banner>
      </div>
    );
  }

  const bitrateArg = targetDef.bitrates.length ? kbps : null;

  const convert = async () => {
    setBusy("convert");
    setMessage(null);
    try {
      const next = await convertSessionAudio(session.id, target, bitrateArg);
      setInfo(next);
      await refreshActiveDetail();
      void useLibraryStore.getState().refreshList();
      setMessage({
        tone: "success",
        text: `Convertido a ${next.format.toUpperCase()}: ahora ocupa ${formatBytes(next.sizeBytes)} (antes ${formatBytes(info.sizeBytes)}). El archivo anterior está en la Papelera de Windows.`,
      });
    } catch (err) {
      setMessage({ tone: "error", text: formatTauriError(err) });
    } finally {
      setBusy(null);
    }
  };

  const exportCopy = async () => {
    const safe = session.title.replace(/[\\/:*?"<>|]+/g, " ").trim() || "audio";
    const ext = target;
    const dest = await save({
      title: "Guardar una copia del audio",
      defaultPath: `${safe}.${ext}`,
      filters: [{ name: ext.toUpperCase(), extensions: [ext] }],
    });
    if (!dest) return;
    setBusy("export");
    setMessage(null);
    try {
      const saved = await exportSessionAudio(session.id, dest, target, bitrateArg);
      setMessage({ tone: "success", text: `Copia guardada en ${saved}. El audio de la sesión no ha cambiado.` });
    } catch (err) {
      setMessage({ tone: "error", text: formatTauriError(err) });
    } finally {
      setBusy(null);
    }
  };

  const same = advice?.level === "same";

  return (
    <div className="mx-auto max-w-3xl space-y-4 px-4 py-4">
      <section className="panel">
        <div className="panel-header">
          <div className="panel-title">
            <FileAudio className="h-4 w-4 text-zinc-400" />
            Archivo de audio
          </div>
          <button type="button" className="btn btn-ghost btn-sm" onClick={() => void revealAudio(session.id)}>
            <FolderOpen className="h-3.5 w-3.5" />
            Mostrar en la carpeta
          </button>
        </div>
        <dl className="grid grid-cols-2 gap-x-6 gap-y-3 px-4 py-3 sm:grid-cols-3">
          <Prop label="Nombre" value={info.fileName} />
          <Prop label="Formato" value={info.formatLabel} />
          <Prop label="Tamaño" value={formatBytes(info.sizeBytes)} />
          <Prop label="Duración" value={info.durationMs ? formatDuration(info.durationMs) : "—"} />
          <Prop label="Calidad" value={info.bitrateKbps ? `${info.bitrateKbps} kbps${info.lossless ? " (media)" : ""}` : "—"} />
          <Prop
            label="Muestreo"
            value={info.sampleRate ? `${(info.sampleRate / 1000).toFixed(info.sampleRate % 1000 ? 1 : 0)} kHz · ${info.channels === 1 ? "mono" : `${info.channels} canales`}` : "—"}
          />
          <Prop label="Modificado" value={info.modifiedAt ? formatDateTime(info.modifiedAt) : "—"} />
          <div className="col-span-2 min-w-0">
            <dt className="text-[11px] text-zinc-500 dark:text-zinc-400">Ubicación</dt>
            <dd className="truncate font-mono text-[11px] text-zinc-600 dark:text-zinc-300" title={info.path}>
              {info.path}
            </dd>
          </div>
        </dl>
      </section>

      <section className="panel space-y-3 px-4 py-3">
        <p className="text-[13px] font-semibold">Cambiar de formato o guardar una copia</p>
        <div className="grid gap-2 sm:grid-cols-[1fr_9rem]">
          <Field label="Formato">
            <select
              className="input"
              value={target}
              disabled={busy !== null}
              onChange={(e) => {
                setTarget(e.target.value);
                setKbps(TARGETS.find((t) => t.value === e.target.value)?.kbps ?? 24);
              }}
            >
              {TARGETS.map((t) => (
                <option key={t.value} value={t.value}>
                  {t.label}
                </option>
              ))}
            </select>
          </Field>
          {targetDef.bitrates.length > 0 && (
            <Field label="Calidad">
              <select className="input" value={kbps} disabled={busy !== null} onChange={(e) => setKbps(Number(e.target.value))}>
                {targetDef.bitrates.map((b) => (
                  <option key={b} value={b}>
                    {b} kbps{b === targetDef.kbps ? " (rec.)" : ""}
                  </option>
                ))}
              </select>
            </Field>
          )}
        </div>

        {advice && (
          <p
            className={`flex gap-2 rounded-md px-2.5 py-2 text-xs leading-snug ${
              advice.level === "warn"
                ? "bg-amber-50 text-amber-900 dark:bg-amber-950/40 dark:text-amber-200"
                : "bg-zinc-50 text-zinc-600 dark:bg-zinc-800/60 dark:text-zinc-300"
            }`}
          >
            {advice.level === "warn" && <AlertTriangle className="mt-0.5 h-3.5 w-3.5 shrink-0" />}
            {advice.message}
          </p>
        )}

        <div className="flex flex-wrap justify-end gap-2">
          <button
            type="button"
            className="btn"
            disabled={busy !== null}
            onClick={() => void exportCopy()}
            title="Crea un archivo aparte (por ejemplo para llevarlo a otro aparato). La sesión no cambia."
          >
            {busy === "export" ? <Spinner /> : <Download className="h-3.5 w-3.5" />}
            Guardar una copia…
          </button>
          <button
            type="button"
            className={`btn ${advice?.level === "warn" ? "" : "btn-primary"}`}
            disabled={busy !== null || same}
            onClick={() => void convert()}
            title="Sustituye el audio de la sesión. El archivo anterior va a la Papelera de Windows."
          >
            {busy === "convert" ? <Spinner /> : <RefreshCw className="h-3.5 w-3.5" />}
            {advice?.level === "warn" ? "Convertir de todos modos" : "Convertir el audio de la sesión"}
          </button>
        </div>
        {message && (
          <Banner tone={message.tone} onClose={() => setMessage(null)}>
            {message.text}
          </Banner>
        )}
      </section>
    </div>
  );
}
