import { useCallback, useEffect, useMemo, useRef, useState } from "react";
import { save } from "@tauri-apps/plugin-dialog";
import {
  Archive,
  ArchiveRestore,
  ArrowDownToLine,
  ArrowUpToLine,
  ListChecks,
  Bot,
  BookmarkPlus,
  CircleStop,
  FolderOpen,
  MoreHorizontal,
  RefreshCw,
  RotateCcw,
  VolumeX,
  ChevronDown,
  Copy,
  Download,
  Edit3,
  FileAudio,
  FilePlus2,
  FileText,
  GitCompare,
  Merge,
  Scissors,
  Star,
  StickyNote,
  Trash2,
  Users,
  X,
} from "lucide-react";
import { CAPTURE_MODE_LABEL, formatDateTime, formatDuration, formatShortClock, LANGUAGE_OPTIONS } from "../../lib/format";
import { useModelsStore } from "../../stores/useModelsStore";
import { useAiStore } from "../../stores/useAiStore";
import { useAppStore } from "../../stores/useAppStore";
import { useLibraryStore } from "../../stores/useLibraryStore";
import { useJobsStore } from "../../stores/useJobsStore";
import { useActivityStore } from "../../stores/useActivityStore";
import { JobProgressBar } from "../ui/JobProgressBar";
import { FolderChoice } from "../ui/FolderChoice";
import { listSessionTranscripts } from "../../lib/tauri";
import { open } from "@tauri-apps/plugin-dialog";
import { ImportDialog, MEDIA_EXTENSIONS } from "../recorder/ImportDialog";
import { AddTranscriptDialog } from "./AddTranscriptDialog";
import { TranscriptsPanel } from "./TranscriptsPanel";
import { forecastGaps, forecastRetranscribe, type RetranscribeForecast } from "../../lib/tauri";
import type { ExportFormat, ExportOptions, NoteRecord, SegmentRecord, SessionSummaryRecord, TagRecord } from "../../types";
import { AudioPlayerBar } from "../transcript/AudioPlayerBar";
import { SessionAudioPanel } from "./SessionAudioPanel";
import { Banner, EmptyState, Field, Modal, Spinner, TabBar } from "../ui/primitives";
import { FindInPane } from "../ui/FindInPane";
import { speakerTone } from "../recorder/LiveTranscriptPane";

const EXPORT_FORMATS: { id: ExportFormat; label: string; ext: string; hint: string }[] = [
  { id: "txt", label: "Texto", ext: "txt", hint: "Texto plano, fácil de leer" },
  { id: "markdown", label: "Markdown", ext: "md", hint: "Documento con formato" },
  { id: "srt", label: "Subtítulos SRT", ext: "srt", hint: "Para reproductores de vídeo" },
  { id: "vtt", label: "Subtítulos VTT", ext: "vtt", hint: "Para la web" },
  { id: "json", label: "JSON", ext: "json", hint: "Datos estructurados" },
];

export function useClickOutside(ref: React.RefObject<HTMLElement | null>, onOutside: () => void, active: boolean) {
  useEffect(() => {
    if (!active) return;
    const handler = (e: MouseEvent) => {
      if (ref.current && !ref.current.contains(e.target as Node)) onOutside();
    };
    const onKey = (e: KeyboardEvent) => e.key === "Escape" && onOutside();
    document.addEventListener("mousedown", handler);
    document.addEventListener("keydown", onKey);
    return () => {
      document.removeEventListener("mousedown", handler);
      document.removeEventListener("keydown", onKey);
    };
  }, [ref, onOutside, active]);
}

function ExportMenu({ session, hasSpeakers, hasNotes }: { session: SessionSummaryRecord; hasSpeakers: boolean; hasNotes: boolean }) {
  const { copyExport, saveExportFile, exportOptions, setExportOptions } = useLibraryStore();
  const [open, setOpen] = useState(false);
  const ref = useRef<HTMLDivElement | null>(null);
  const close = useCallback(() => setOpen(false), []);
  useClickOutside(ref, close, open);
  const opts = { ...exportOptions, includeSpeakers: exportOptions.includeSpeakers && hasSpeakers };

  const saveAs = async (fmt: (typeof EXPORT_FORMATS)[number]) => {
    setOpen(false);
    const safeTitle = session.title.replace(/[\\/:*?"<>|]+/g, " ").trim() || "transcripcion";
    const path = await save({
      title: "Guardar transcripción",
      defaultPath: `${safeTitle}.${fmt.ext}`,
      filters: [{ name: fmt.label, extensions: [fmt.ext] }],
    });
    if (path) await saveExportFile(session.id, fmt.id, path, opts);
  };

  const check = (key: keyof ExportOptions, label: string, hint: string, disabled = false) => (
    <label className={`flex items-start gap-2 px-3 py-1 text-[13px] ${disabled ? "opacity-45" : ""}`} title={hint}>
      <input
        type="checkbox"
        className="checkbox mt-0.5"
        disabled={disabled}
        checked={!disabled && exportOptions[key]}
        onChange={(e) => setExportOptions({ [key]: e.target.checked })}
      />
      <span>{label}</span>
    </label>
  );

  return (
    <div ref={ref} className="relative">
      <button type="button" className="btn btn-sm" onClick={() => setOpen((v) => !v)} aria-expanded={open}>
        <Download className="h-3.5 w-3.5" />
        Exportar
        <ChevronDown className="h-3 w-3 opacity-60" />
      </button>
      {open && (
        <div className="absolute right-0 z-30 mt-1 w-72 overflow-hidden rounded-md border border-zinc-200 bg-white py-1.5 shadow-lg dark:border-zinc-700 dark:bg-zinc-900">
          <p className="px-3 pb-1 text-[11px] font-semibold text-zinc-500">Incluir</p>
          {check("includeHeader", "Cabecera (título, fecha, duración…)", "Datos de la sesión al principio")}
          {check("includeTimestamps", "Marcas de tiempo", "[00:12:34] antes de cada frase. Los subtítulos siempre llevan tiempos.")}
          {check("includeSpeakers", "Nombres de los hablantes", "Solo si la transcripción distingue hablantes", !hasSpeakers)}
          {check("includeNotes", "Mis notas", "Las notas y marcadores de la sesión", !hasNotes)}
          <div className="my-1.5 h-px bg-zinc-200 dark:bg-zinc-800" />
          {EXPORT_FORMATS.map((fmt) => (
            <div key={fmt.id} className="flex items-center gap-1 px-1">
              <button
                type="button"
                className="flex flex-1 flex-col items-start rounded px-2 py-1 text-left hover:bg-zinc-100 dark:hover:bg-zinc-800"
                onClick={() => void saveAs(fmt)}
                title={`Guardar como ${fmt.label}`}
              >
                <span className="text-[13px] font-medium">{fmt.label}</span>
                <span className="text-[11px] text-zinc-500">{fmt.hint}</span>
              </button>
              <button
                type="button"
                className="icon-btn"
                title={`Copiar como ${fmt.label}`}
                onClick={() => {
                  setOpen(false);
                  void copyExport(session.id, fmt.id, opts);
                }}
              >
                <Copy className="h-3.5 w-3.5" />
              </button>
            </div>
          ))}
        </div>
      )}
    </div>
  );
}

function RetranscribeDialog({
  session,
  onClose,
  gapsOnly = false,
}: {
  session: SessionSummaryRecord;
  onClose: () => void;
  /** Transcribe only the stretches that were recorded without text. */
  gapsOnly?: boolean;
}) {
  const { retranscribe, transcribeGaps, cancelRetranscribe, retranscribing: busyAny, retranscribingSessionId, retranscribingJobId } = useLibraryStore();
  const job = useJobsStore((s) => (retranscribingJobId ? s.jobs[retranscribingJobId] : undefined));
  const [forecast, setForecast] = useState<RetranscribeForecast | null>(null);
  // Busy only when this session is the one being transcribed.
  const retranscribing = busyAny && retranscribingSessionId === session.id;
  const models = useModelsStore((s) => s.models);
  const loadCatalog = useModelsStore((s) => s.loadCatalog);
  const sttModels = models.filter(
    (m) => m.installed && (m.engine === "whisperCpp" || m.engine === "sherpaOnnx") && !m.id.startsWith("diarization-")
  );
  const diarizationReady =
    models.some((m) => m.id === "diarization-pyannote-3-0" && m.installed) &&
    models.some((m) => m.id === "diarization-3dspeaker" && m.installed);
  const [modelId, setModelId] = useState(session.sttModel || "");
  const [language, setLanguage] = useState(session.language || "es");
  const [prompt, setPrompt] = useState("");
  const [diarize, setDiarize] = useState(false);

  useEffect(() => {
    void loadCatalog();
  }, [loadCatalog]);
  useEffect(() => {
    if (sttModels.length && !sttModels.some((m) => m.id === modelId)) setModelId(sttModels[0].id);
  }, [sttModels, modelId]);
  // How long it should take with the chosen model, from its real speed on this PC.
  useEffect(() => {
    if (!modelId) {
      setForecast(null);
      return;
    }
    let alive = true;
    (gapsOnly ? forecastGaps(session.id, modelId) : forecastRetranscribe(session.id, modelId))
      .then((f) => alive && setForecast(f))
      .catch(() => alive && setForecast(null));
    return () => {
      alive = false;
    };
  }, [session.id, modelId, gapsOnly]);

  return (
    <div className="shrink-0 space-y-3 border-b border-zinc-200 bg-zinc-50 px-4 py-3 dark:border-zinc-800 dark:bg-zinc-950/40">
      <div className="flex items-center justify-between">
        <p className="text-[13px] font-semibold">
          {gapsOnly ? "Transcribir los tramos pendientes" : session.segmentCount === 0 ? "Transcribir el audio" : "Volver a transcribir"}
        </p>
        <button type="button" className="icon-btn" onClick={onClose} disabled={retranscribing} title="Cerrar">
          <X className="h-4 w-4" />
        </button>
      </div>
      <p className="text-xs text-zinc-500">
        {gapsOnly
          ? "Solo se transcriben los tramos marcados como pendientes, desde el audio guardado. El resto del texto no cambia."
          : "Se sustituye el texto actual. Las notas, etiquetas, carpeta y documentos de IA se conservan."}
      </p>
      <div className="grid gap-2 sm:grid-cols-[1fr_9rem]">
        <Field label="Modelo">
          <select
            className="input"
            value={modelId}
            onChange={(e) => {
              if (e.target.value === "__configure") useAppStore.getState().openModels("transcription");
              else setModelId(e.target.value);
            }}
            disabled={retranscribing}
          >
            {sttModels.length === 0 && <option value="">Ningún modelo instalado</option>}
            {sttModels.map((m) => (
              <option key={m.id} value={m.id}>
                {m.name}
              </option>
            ))}
            <option value="__configure">Descargar o gestionar modelos…</option>
          </select>
        </Field>
        <Field label="Idioma">
          <select className="input" value={language} onChange={(e) => setLanguage(e.target.value)} disabled={retranscribing}>
            {LANGUAGE_OPTIONS.map((l) => (
              <option key={l.code} value={l.code}>
                {l.label}
              </option>
            ))}
          </select>
        </Field>
      </div>
      {!gapsOnly && (
        <Field label="Vocabulario (opcional)" hint="Si está vacío se usa el de la carpeta.">
          <input className="input" value={prompt} onChange={(e) => setPrompt(e.target.value)} disabled={retranscribing} placeholder="Nombres, siglas…" />
        </Field>
      )}
      {!gapsOnly && (
        <label className={`flex items-center gap-2 text-xs ${diarizationReady ? "" : "opacity-50"}`}>
          <input type="checkbox" className="checkbox" checked={diarize && diarizationReady} disabled={!diarizationReady || retranscribing} onChange={(e) => setDiarize(e.target.checked)} />
          Distinguir hablantes {!diarizationReady && "(descarga los modelos de diarización en Modelos)"}
        </label>
      )}
      {!retranscribing && forecast?.estimateMs != null && (
        <p className="text-xs text-zinc-600 dark:text-zinc-300">
          {gapsOnly ? "Tramos pendientes" : "Audio"} {forecast.audioMs != null ? formatDuration(forecast.audioMs) : "?"} · tiempo estimado{" "}
          <strong>≈ {formatDuration(forecast.estimateMs)}</strong>{" "}
          <span className="text-zinc-500">
            {forecast.estimateIsLearned ? "(velocidad real de este PC con este modelo)" : "(estimación; se afinará con el uso)"}
          </span>
        </p>
      )}
      {retranscribing && <JobProgressBar job={job} />}
      <div className="flex justify-end gap-2">
        {retranscribing && (
          <button type="button" className="btn" onClick={() => void cancelRetranscribe()}>
            Cancelar
          </button>
        )}
        <button
          type="button"
          className="btn btn-primary"
          disabled={!modelId || retranscribing}
          onClick={() =>
            void (gapsOnly
              ? transcribeGaps({ sessionId: session.id, modelId, language })
              : retranscribe({
                  sessionId: session.id,
                  modelId,
                  language,
                  initialPrompt: prompt.trim() || null,
                  enableDiarization: diarize && diarizationReady,
                })
            ).then((ok) => ok && onClose())
          }
        >
          {retranscribing && <Spinner />}
          {retranscribing ? "Transcribiendo…" : "Transcribir"}
        </button>
      </div>
    </div>
  );
}

function TagPicker({
  available,
  value,
  onChange,
  onPick,
  onCreate,
}: {
  available: TagRecord[];
  value: string;
  onChange: (v: string) => void;
  onPick: (tagId: string) => void;
  onCreate: () => void;
}) {
  const [open, setOpen] = useState(false);
  const ref = useRef<HTMLDivElement | null>(null);
  const close = useCallback(() => setOpen(false), []);
  useClickOutside(ref, close, open);
  const q = value.trim().toLowerCase();
  const matches = available.filter((t) => t.name.toLowerCase().includes(q)).slice(0, 8);
  const exact = available.find((t) => t.name.toLowerCase() === q);
  return (
    <div ref={ref} className="relative">
      <input
        className="h-6 w-32 rounded border border-dashed border-zinc-300 bg-white px-1.5 text-xs outline-none focus:border-accent-500 dark:border-zinc-700 dark:bg-zinc-900"
        value={value}
        onFocus={() => setOpen(true)}
        onChange={(e) => {
          onChange(e.target.value);
          setOpen(true);
        }}
        onKeyDown={(e) => {
          if (e.key === "Enter") {
            e.preventDefault();
            if (exact) {
              onPick(exact.id);
              onChange("");
            } else if (value.trim()) {
              onCreate();
            }
            setOpen(false);
          }
        }}
        placeholder="+ etiqueta"
        aria-label="Añadir etiqueta"
      />
      {open && (matches.length > 0 || q) && (
        <div className="absolute left-0 z-30 mt-1 w-48 overflow-hidden rounded-md border border-zinc-200 bg-white py-1 shadow-lg dark:border-zinc-700 dark:bg-zinc-900">
          {matches.map((t) => (
            <button
              key={t.id}
              type="button"
              className="flex w-full items-center gap-2 px-2.5 py-1 text-left text-xs hover:bg-zinc-100 dark:hover:bg-zinc-800"
              onMouseDown={(e) => {
                e.preventDefault();
                onPick(t.id);
                onChange("");
                setOpen(false);
              }}
            >
              #{t.name}
              <span className="ml-auto text-[10px] text-zinc-400">{t.sessionCount}</span>
            </button>
          ))}
          {q && !exact && (
            <button
              type="button"
              className="flex w-full items-center gap-2 px-2.5 py-1 text-left text-xs text-accent-700 hover:bg-zinc-100 dark:text-accent-300 dark:hover:bg-zinc-800"
              onMouseDown={(e) => {
                e.preventDefault();
                onCreate();
                setOpen(false);
              }}
            >
              Crear «{value.trim()}»
            </button>
          )}
        </div>
      )}
    </div>
  );
}

function MoreMenu({
  session,
  onRetranscribe,
  onAddAudio,
  onAddTranscript,
}: {
  session: SessionSummaryRecord;
  onRetranscribe: () => void;
  onAddAudio: () => void;
  onAddTranscript: () => void;
}) {
  const { revealAudio, batch, finalizeStuck } = useLibraryStore();
  const [open, setOpen] = useState(false);
  const [confirmAudio, setConfirmAudio] = useState(false);
  const ref = useRef<HTMLDivElement | null>(null);
  const close = useCallback(() => {
    setOpen(false);
    setConfirmAudio(false);
  }, []);
  useClickOutside(ref, close, open);
  const hasAudio = Boolean(session.audioPath);
  const archived = Boolean(session.archivedAt);
  const item = (label: string, Icon: typeof Bot, onClick: () => void, opts: { disabled?: boolean; danger?: boolean; hint?: string } = {}) => (
    <button
      type="button"
      disabled={opts.disabled}
      title={opts.hint}
      onClick={() => {
        onClick();
      }}
      className={`flex w-full items-center gap-2 px-3 py-1.5 text-left text-[13px] hover:bg-zinc-100 disabled:opacity-40 dark:hover:bg-zinc-800 ${
        opts.danger ? "text-red-700 dark:text-red-300" : ""
      }`}
    >
      <Icon className="h-3.5 w-3.5 shrink-0" />
      {label}
    </button>
  );
  return (
    <div ref={ref} className="relative">
      <button type="button" className="icon-btn" onClick={() => setOpen((v) => !v)} title="Más acciones" aria-expanded={open}>
        <MoreHorizontal className="h-4 w-4" />
      </button>
      {open && (
        <div className="absolute right-0 z-30 mt-1 w-60 overflow-hidden rounded-md border border-zinc-200 bg-white py-1 shadow-lg dark:border-zinc-700 dark:bg-zinc-900">
          {item(session.segmentCount === 0 ? "Transcribir el audio" : "Volver a transcribir…", RefreshCw, () => {
            close();
            onRetranscribe();
          }, { disabled: !hasAudio, hint: hasAudio ? "Con otro modelo u otras opciones" : "Sin audio guardado" })}
          {!hasAudio &&
            item("Añadir audio y transcribirlo…", FileAudio, () => {
              close();
              onAddAudio();
            }, { hint: "La grabación de esta reunión: se guarda y se transcribe; el texto que ya tenga se conserva como apoyo" })}
          {item("Añadir transcripción…", FilePlus2, () => {
            close();
            onAddTranscript();
          }, { hint: "De Teams, Zoom, subtítulos, Word o texto pegado" })}
          {item("Mostrar el audio en la carpeta", FolderOpen, () => {
            close();
            void revealAudio(session.id);
          }, { disabled: !hasAudio })}
          {!session.endedAt &&
            item("Marcar como terminada", CircleStop, () => {
              close();
              void finalizeStuck(session.id);
            }, { hint: "La sesión se quedó «en curso» por un cierre inesperado" })}
          <div className="my-1 h-px bg-zinc-200 dark:bg-zinc-800" />
          {item(archived ? "Sacar del archivo" : "Archivar", archived ? ArchiveRestore : Archive, () => {
            close();
            void batch(archived ? "unarchive" : "archive", [session.id]);
          })}
          {confirmAudio
            ? item("Pulsa otra vez para borrar el audio", VolumeX, () => {
                close();
                void batch("deleteAudio", [session.id]);
              }, { danger: true })
            : item("Borrar solo el audio…", VolumeX, () => setConfirmAudio(true), {
                disabled: !hasAudio,
                hint: "El texto, las notas y los documentos se conservan",
              })}
        </div>
      )}
    </div>
  );
}

/** A deletion waiting for the user's confirmation. */
interface PendingCut {
  ids: number[];
  gapIds: number[];
  count: number;
  fromMs: number;
  toMs: number;
}

function SegmentRow({
  seg,
  active,
  selected,
  selectionMode,
  onSeek,
  onToggleSelect,
  onStartSelect,
  onCutBefore,
  onCutAfter,
}: {
  seg: SegmentRecord;
  active: boolean;
  selected: boolean;
  selectionMode: boolean;
  onSeek: (ms: number) => void;
  /** `range` is true with Shift: marks every line from the last one clicked to this one. */
  onToggleSelect: (id: number, range: boolean) => void;
  onStartSelect: (id: number) => void;
  onCutBefore: (id: number) => void;
  onCutAfter: (id: number) => void;
}) {
  const { saveSegmentEdit, deleteSegmentAction, splitSegmentAction } = useLibraryStore();
  const [editing, setEditing] = useState(false);
  const [text, setText] = useState(seg.text);
  const [speaker, setSpeaker] = useState(seg.speakerLabel);
  const [confirmDelete, setConfirmDelete] = useState(false);
  const textRef = useRef<HTMLTextAreaElement | null>(null);

  useEffect(() => {
    if (!editing) {
      setText(seg.text);
      setSpeaker(seg.speakerLabel);
    }
  }, [seg.text, seg.speakerLabel, editing]);

  const save = async () => {
    const ok = await saveSegmentEdit(seg.id, text, speaker);
    if (ok) setEditing(false);
  };

  const splitAtCursor = async () => {
    const el = textRef.current;
    if (!el) return;
    // Character (code point) index, as expected by the backend.
    const idx = Array.from(el.value.slice(0, el.selectionStart)).length;
    if (idx <= 0 || idx >= Array.from(el.value).length) return;
    if (el.value !== seg.text) {
      const ok = await saveSegmentEdit(seg.id, el.value, speaker);
      if (!ok) return;
    }
    await splitSegmentAction(seg.id, idx);
    setEditing(false);
  };

  return (
    <div
      data-segment-start={seg.startMs}
      onClick={selectionMode ? (e) => onToggleSelect(seg.id, e.shiftKey) : undefined}
      className={`group relative grid grid-cols-[3.25rem_1fr] gap-x-3 rounded-md px-2 py-1.5 transition-colors ${
        selectionMode ? "cursor-pointer select-none " : ""
      }${active ? "bg-accent-50 dark:bg-accent-950/40" : selected ? "bg-amber-50 dark:bg-amber-950/30" : "hover:bg-zinc-50 dark:hover:bg-zinc-800/40"}`}
    >
      <div className="flex flex-col items-end gap-1 pt-0.5">
        {selectionMode ? (
          <input type="checkbox" className="checkbox mt-0.5" checked={selected} onChange={() => {}} aria-label="Seleccionar línea" />
        ) : (
          <button
            type="button"
            onClick={() => onSeek(seg.startMs)}
            className="timestamp text-zinc-400 hover:text-accent-700 hover:underline dark:text-zinc-500 dark:hover:text-accent-300"
            title="Reproducir desde aquí"
          >
            {formatShortClock(seg.startMs)}
          </button>
        )}
      </div>

      <div className="min-w-0">
        {editing ? (
          <div className="space-y-1.5 py-0.5">
            <input className="input h-7 w-48 text-xs" value={speaker} onChange={(e) => setSpeaker(e.target.value)} placeholder="Hablante" />
            <textarea
              ref={textRef}
              autoFocus
              className="input text-[14px]"
              rows={Math.min(8, Math.max(2, Math.ceil(text.length / 90)))}
              value={text}
              onChange={(e) => setText(e.target.value)}
              onKeyDown={(e) => {
                if (e.key === "Enter" && (e.ctrlKey || e.metaKey)) void save();
                if (e.key === "Escape") setEditing(false);
              }}
            />
            <div className="flex items-center gap-1.5">
              <button type="button" className="btn btn-primary btn-sm" onClick={() => void save()} disabled={!text.trim()}>
                Guardar
              </button>
              <button type="button" className="btn btn-ghost btn-sm" onClick={() => setEditing(false)}>
                Cancelar
              </button>
              <button
                type="button"
                className="btn btn-ghost btn-sm ml-auto"
                onClick={() => void splitAtCursor()}
                title="Coloca el cursor donde quieras cortar y pulsa aquí"
              >
                <Scissors className="h-3.5 w-3.5" />
                Dividir en el cursor
              </button>
            </div>
            <p className="text-[11px] text-zinc-500">Ctrl + Intro para guardar · Esc para cancelar</p>
          </div>
        ) : (
          <>
            {(seg.speakerLabel.trim() || seg.isEdited) && (
              <p className={`text-xs font-semibold ${speakerTone(seg.channel)}`}>
                {seg.speakerLabel}
                {seg.isEdited && <span className={`font-normal text-zinc-400 ${seg.speakerLabel ? "ml-1.5" : ""}`}>editado</span>}
              </p>
            )}
            <p
              className={`text-[14px] leading-relaxed ${
                seg.channel === "loopback" ? "text-zinc-700 dark:text-zinc-200" : "text-zinc-800 dark:text-zinc-100"
              } ${!seg.speakerLabel.trim() && seg.channel === "loopback" ? "border-l-2 border-peer-300 pl-2 dark:border-peer-700" : ""}`}
              onDoubleClick={() => !selectionMode && setEditing(true)}
            >
              {seg.text}
            </p>
          </>
        )}
      </div>

      {!editing && !selectionMode && (
        <div className="absolute top-1 right-1 hidden items-center gap-0.5 rounded-md border border-zinc-200 bg-white p-0.5 shadow-sm group-hover:flex dark:border-zinc-700 dark:bg-zinc-900">
          {confirmDelete ? (
            <>
              <button type="button" className="btn btn-danger btn-sm h-6" onClick={() => void deleteSegmentAction(seg.id)}>
                Borrar
              </button>
              <button type="button" className="icon-btn h-6 w-6" onClick={() => setConfirmDelete(false)}>
                <X className="h-3 w-3" />
              </button>
            </>
          ) : (
            <>
              <button type="button" className="icon-btn h-6 w-6" title="Editar (doble clic)" onClick={() => setEditing(true)}>
                <Edit3 className="h-3.5 w-3.5" />
              </button>
              <button type="button" className="icon-btn h-6 w-6" title="Marcar varias líneas, desde esta" onClick={() => onStartSelect(seg.id)}>
                <ListChecks className="h-3.5 w-3.5" />
              </button>
              <button type="button" className="icon-btn h-6 w-6 hover:text-red-600" title="Eliminar desde aquí hasta el inicio" onClick={() => onCutBefore(seg.id)}>
                <ArrowUpToLine className="h-3.5 w-3.5" />
              </button>
              <button type="button" className="icon-btn h-6 w-6 hover:text-red-600" title="Eliminar desde aquí hasta el final" onClick={() => onCutAfter(seg.id)}>
                <ArrowDownToLine className="h-3.5 w-3.5" />
              </button>
              <button type="button" className="icon-btn h-6 w-6 hover:text-red-600" title="Borrar fragmento" onClick={() => setConfirmDelete(true)}>
                <Trash2 className="h-3.5 w-3.5" />
              </button>
            </>
          )}
        </div>
      )}
    </div>
  );
}

function NotesPanel({
  sessionId,
  notes,
  playbackMs,
  onSeek,
}: {
  sessionId: string;
  notes: NoteRecord[];
  playbackMs: number;
  onSeek: (ms: number) => void;
}) {
  const { addNoteAction, updateNoteAction, deleteNoteAction } = useLibraryStore();
  const [draft, setDraft] = useState("");
  const [editingId, setEditingId] = useState<string | null>(null);
  const [editDraft, setEditDraft] = useState("");

  const add = async () => {
    if (!draft.trim()) return;
    await addNoteAction(sessionId, playbackMs, draft);
    setDraft("");
  };

  return (
    <div className="mx-auto max-w-3xl space-y-3 p-4">
      <div className="flex gap-2">
        <input
          className="input flex-1"
          value={draft}
          onChange={(e) => setDraft(e.target.value)}
          onKeyDown={(e) => e.key === "Enter" && void add()}
          placeholder={`Nueva nota en ${formatShortClock(playbackMs)}`}
        />
        <button type="button" className="btn btn-primary" disabled={!draft.trim()} onClick={() => void add()}>
          <BookmarkPlus className="h-3.5 w-3.5" />
          Añadir
        </button>
      </div>
      <p className="text-[11px] text-zinc-500">La nota se ancla al punto actual del reproductor.</p>

      {notes.length === 0 ? (
        <EmptyState icon={StickyNote} title="Sin notas">
          Las notas y marcadores que añadas durante la grabación o aquí aparecerán con su marca de tiempo.
        </EmptyState>
      ) : (
        <ul className="divide-y divide-zinc-100 rounded-md border border-zinc-200 dark:divide-zinc-800 dark:border-zinc-800">
          {notes.map((n) => (
            <li key={n.id} className="group flex items-start gap-3 px-3 py-2">
              <button type="button" className="timestamp pt-0.5 text-accent-700 hover:underline dark:text-accent-300" onClick={() => onSeek(n.timestampMs)}>
                {formatShortClock(n.timestampMs)}
              </button>
              {editingId === n.id ? (
                <input
                  autoFocus
                  className="input h-7 flex-1"
                  value={editDraft}
                  onChange={(e) => setEditDraft(e.target.value)}
                  onKeyDown={(e) => {
                    if (e.key === "Enter") void updateNoteAction(n.id, editDraft).then(() => setEditingId(null));
                    if (e.key === "Escape") setEditingId(null);
                  }}
                  onBlur={() => setEditingId(null)}
                />
              ) : (
                <p className="flex-1 text-[13px] text-zinc-800 dark:text-zinc-200">{n.content}</p>
              )}
              <div className="hidden gap-0.5 group-hover:flex">
                <button
                  type="button"
                  className="icon-btn h-6 w-6"
                  onClick={() => {
                    setEditingId(n.id);
                    setEditDraft(n.content);
                  }}
                  title="Editar"
                >
                  <Edit3 className="h-3 w-3" />
                </button>
                <button type="button" className="icon-btn h-6 w-6 hover:text-red-600" onClick={() => void deleteNoteAction(n.id)} title="Borrar">
                  <Trash2 className="h-3 w-3" />
                </button>
              </div>
            </li>
          ))}
        </ul>
      )}
    </div>
  );
}

export function SessionDetailPane() {
  const {
    activeDetail,
    loadingDetail,
    selectedSessionId,
    tags,
    pendingSeekMs,
    consumePendingSeek,
    updateSessionMeta,
    deleteSessionAction,
    setSessionTagsAction,
    createTagAction,
    renameSpeakerAction,
    mergeSegmentsAction,
    deleteSegmentsAction,
    batch,
  } = useLibraryStore();
  const setActiveSection = useAppStore((s) => s.setActiveSection);

  const [tab, setTab] = useState<"transcript" | "notes" | "audio" | "transcripts">("transcript");
  const [transcriptCount, setTranscriptCount] = useState<number | null>(null);
  const [addTranscriptOpen, setAddTranscriptOpen] = useState(false);
  const [addAudioFiles, setAddAudioFiles] = useState<string[] | null>(null);
  const [editingTitle, setEditingTitle] = useState(false);
  const [titleDraft, setTitleDraft] = useState("");
  const [confirmDelete, setConfirmDelete] = useState(false);
  const [showRetranscribe, setShowRetranscribe] = useState(false);
  const [gapsOnly, setGapsOnly] = useState(false);
  const [playbackMs, setPlaybackMs] = useState(0);
  const [seekMs, setSeekMs] = useState<number | null>(null);
  const [selectionMode, setSelectionMode] = useState(false);
  const [selectedIds, setSelectedIds] = useState<number[]>([]);
  const [anchorId, setAnchorId] = useState<number | null>(null);
  const [pendingCut, setPendingCut] = useState<PendingCut | null>(null);
  const [cutting, setCutting] = useState(false);
  const [renameOpen, setRenameOpen] = useState(false);
  const [renameFrom, setRenameFrom] = useState("");
  const [renameTo, setRenameTo] = useState("");
  const [tagInput, setTagInput] = useState("");
  const [follow, setFollow] = useState(true);
  const scrollRef = useRef<HTMLDivElement | null>(null);

  const sessionId = activeDetail?.session.id ?? null;
  // Tasks of this session in the activity queue (waiting or running).
  const activityOpen = useActivityStore((s) => s.open);
  const queuedHere = useMemo(
    () => activityOpen.filter((t) => t.sessionId === sessionId),
    [activityOpen, sessionId]
  );

  useEffect(() => {
    setEditingTitle(false);
    setConfirmDelete(false);
    setSelectionMode(false);
    setSelectedIds([]);
    setAnchorId(null);
    setPendingCut(null);
    setRenameOpen(false);
    setShowRetranscribe(false);
    setPlaybackMs(0);
    setTab("transcript");
    setTranscriptCount(null);
    scrollRef.current?.scrollTo({ top: 0 });
    if (sessionId) {
      void listSessionTranscripts(sessionId)
        .then((l) => setTranscriptCount(l.length))
        .catch(() => setTranscriptCount(null));
    }
  }, [sessionId]);

  useEffect(() => {
    if (pendingSeekMs !== null && activeDetail) {
      setTab("transcript");
      setSeekMs(pendingSeekMs);
      setPlaybackMs(pendingSeekMs);
      consumePendingSeek();
      // Scroll the matching segment into view even when there is no audio.
      requestAnimationFrame(() => scrollToMs(pendingSeekMs, "center"));
    }
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [pendingSeekMs, activeDetail]);

  const speakers = useMemo(() => {
    const set = new Set<string>();
    activeDetail?.segments.forEach((s) => s.speakerLabel.trim() && set.add(s.speakerLabel));
    return Array.from(set);
  }, [activeDetail]);

  const activeSegId = useMemo(() => {
    if (!activeDetail?.session.audioPath) return null;
    const seg = activeDetail.segments.find(
      (s) => playbackMs >= s.startMs && playbackMs < Math.max(s.endMs, s.startMs + 400)
    );
    return seg?.id ?? null;
  }, [activeDetail, playbackMs]);

  const scrollToMs = (ms: number, block: ScrollLogicalPosition) => {
    const root = scrollRef.current;
    if (!root) return;
    const rows = Array.from(root.querySelectorAll<HTMLElement>("[data-segment-start]"));
    let target: HTMLElement | undefined;
    for (const row of rows) {
      if (Number(row.dataset.segmentStart) <= ms) target = row;
      else break;
    }
    target?.scrollIntoView({ block, behavior: "smooth" });
  };

  // Follow playback: keep the active segment visible.
  useEffect(() => {
    if (!follow || activeSegId === null) return;
    const root = scrollRef.current;
    const row = root?.querySelector<HTMLElement>(`[data-segment-start="${activeDetail?.segments.find((s) => s.id === activeSegId)?.startMs}"]`);
    if (!root || !row) return;
    const r = row.getBoundingClientRect();
    const c = root.getBoundingClientRect();
    if (r.top < c.top + 8 || r.bottom > c.bottom - 8) {
      row.scrollIntoView({ block: "center", behavior: "smooth" });
    }
  }, [activeSegId, follow, activeDetail]);

  const handleSeek = useCallback((ms: number) => {
    setSeekMs(ms);
    setPlaybackMs(ms);
  }, []);
  const onSeekHandled = useCallback(() => setSeekMs(null), []);
  const onTime = useCallback((ms: number) => setPlaybackMs(ms), []);

  if (!activeDetail) {
    return (
      <div className="flex h-full items-center justify-center">
        {loadingDetail || selectedSessionId ? (
          <Spinner className="h-5 w-5 text-zinc-400" />
        ) : (
          <EmptyState icon={FileText} title="Selecciona una sesión">
            Elige una grabación de la lista para leerla, escucharla, editarla o exportarla.
          </EmptyState>
        )}
      </div>
    );
  }

  const { session, segments, notes } = activeDetail;
  const gaps = activeDetail.gaps ?? [];
  // Text and untranscribed stretches in timeline order.
  const timeline = [
    ...segments.map((seg) => ({ kind: "seg" as const, seg, at: seg.startMs })),
    ...gaps.map((gap) => ({ kind: "gap" as const, gap, at: gap.startMs })),
  ].sort((a, b) => a.at - b.at);
  const sessionTagIds = session.tags.map((t) => t.id);

  // --- Bulk selection and cuts -------------------------------------------------------
  const toggleSelect = (id: number, range: boolean) => {
    setSelectedIds((prev) => {
      if (range && anchorId !== null && anchorId !== id) {
        const a = segments.findIndex((x) => x.id === anchorId);
        const b = segments.findIndex((x) => x.id === id);
        if (a >= 0 && b >= 0) {
          const [from, to] = a < b ? [a, b] : [b, a];
          const ids = segments.slice(from, to + 1).map((x) => x.id);
          return Array.from(new Set([...prev, ...ids]));
        }
      }
      return prev.includes(id) ? prev.filter((x) => x !== id) : [...prev, id];
    });
    setAnchorId(id);
  };
  const leaveSelection = () => {
    setSelectionMode(false);
    setSelectedIds([]);
    setAnchorId(null);
  };
  const startSelectionAt = (id: number) => {
    setSelectionMode(true);
    setSelectedIds([id]);
    setAnchorId(id);
  };
  /** Asks to delete these lines; untranscribed stretches that fall inside the cut go with them. */
  const askCut = (ids: number[], gapIds: number[]) => {
    const picked = segments.filter((x) => ids.includes(x.id));
    if (picked.length === 0) return;
    setPendingCut({
      ids,
      gapIds,
      count: picked.length,
      fromMs: Math.min(...picked.map((x) => x.startMs)),
      toMs: Math.max(...picked.map((x) => x.endMs)),
    });
  };
  const cutFrom = (id: number, direction: "before" | "after") => {
    const at = timeline.findIndex((item) => item.kind === "seg" && item.seg.id === id);
    if (at < 0) return;
    const part = direction === "before" ? timeline.slice(0, at + 1) : timeline.slice(at);
    askCut(
      part.flatMap((item) => (item.kind === "seg" ? [item.seg.id] : [])),
      part.flatMap((item) => (item.kind === "gap" ? [item.gap.id] : []))
    );
  };
  const askCutSelection = () => {
    const chosen = new Set(selectedIds);
    // A gap goes too when the lines on both sides of it are being deleted.
    const gapIds: number[] = [];
    timeline.forEach((item, i) => {
      if (item.kind !== "gap") return;
      const before = [...timeline.slice(0, i)].reverse().find((x) => x.kind === "seg");
      const after = timeline.slice(i + 1).find((x) => x.kind === "seg");
      if (before?.kind === "seg" && after?.kind === "seg" && chosen.has(before.seg.id) && chosen.has(after.seg.id)) {
        gapIds.push(item.gap.id);
      }
    });
    askCut(selectedIds, gapIds);
  };
  const confirmCut = async () => {
    if (!pendingCut) return;
    setCutting(true);
    const n = await deleteSegmentsAction(session.id, pendingCut.ids, pendingCut.gapIds);
    setCutting(false);
    if (n > 0 || pendingCut.ids.length === 0) {
      setPendingCut(null);
      leaveSelection();
    }
  };

  const saveTitle = async () => {
    if (titleDraft.trim() && titleDraft.trim() !== session.title) {
      await updateSessionMeta(session.id, { title: titleDraft.trim() });
    }
    setEditingTitle(false);
  };

  const addTag = async () => {
    const name = tagInput.trim();
    if (!name) return;
    const tag = await createTagAction(name);
    if (tag && !sessionTagIds.includes(tag.id)) {
      await setSessionTagsAction(session.id, [...sessionTagIds, tag.id]);
    }
    setTagInput("");
  };

  const unusedTags = tags.filter((t) => !sessionTagIds.includes(t.id));
  const vadReady = useModelsStore.getState().models.some((m) => m.id === "silero-vad-v5" && m.installed);

  const pickAudioForSession = async () => {
    const picked = await open({
      multiple: false,
      directory: false,
      title: "Elegir la grabación de esta reunión",
      filters: [{ name: "Audio y vídeo", extensions: MEDIA_EXTENSIONS }],
    });
    if (typeof picked === "string") setAddAudioFiles([picked]);
  };

  return (
    <div className="flex h-full min-h-0 flex-col">
      {/* Header */}
      <div className="shrink-0 border-b border-zinc-200 px-4 pt-3 dark:border-zinc-800">
        <div className="flex items-start gap-3">
          <div className="min-w-0 flex-1">
            {editingTitle ? (
              <input
                autoFocus
                className="input h-8 text-base font-semibold"
                value={titleDraft}
                onChange={(e) => setTitleDraft(e.target.value)}
                onBlur={() => void saveTitle()}
                onKeyDown={(e) => {
                  if (e.key === "Enter") void saveTitle();
                  if (e.key === "Escape") setEditingTitle(false);
                }}
              />
            ) : (
              <div className="flex max-w-full items-center gap-1">
                <h2
                  className="truncate text-base font-semibold tracking-tight"
                  onDoubleClick={() => {
                    setTitleDraft(session.title);
                    setEditingTitle(true);
                  }}
                >
                  {session.title}
                </h2>
                <button
                  type="button"
                  className="icon-btn h-6 w-6 shrink-0"
                  onClick={() => {
                    setTitleDraft(session.title);
                    setEditingTitle(true);
                  }}
                  title="Cambiar nombre"
                  aria-label="Cambiar nombre"
                >
                  <Edit3 className="h-3.5 w-3.5" />
                </button>
              </div>
            )}
            <p className="mt-0.5 truncate text-xs text-zinc-500 dark:text-zinc-400">
              {formatDateTime(session.startedAt)} <span className="text-zinc-300 dark:text-zinc-600">|</span> {formatDuration(session.durationMs)}{" "}
              <span className="text-zinc-300 dark:text-zinc-600">|</span> {CAPTURE_MODE_LABEL[session.captureMode] ?? session.captureMode}{" "}
              {session.sttModel && (
                <>
                  {" "}
                  <span className="text-zinc-300 dark:text-zinc-600">|</span> {session.sttModel}
                </>
              )}
            </p>
          </div>

          <div className="flex shrink-0 items-center gap-1.5">
            <button
              type="button"
              className="icon-btn"
              onClick={() => void updateSessionMeta(session.id, { isFavorite: !session.isFavorite })}
              title={session.isFavorite ? "Quitar de favoritas" : "Marcar como favorita"}
            >
              <Star className={`h-4 w-4 ${session.isFavorite ? "fill-amber-400 text-amber-500" : ""}`} />
            </button>
            {session.deletedAt ? (
              <button type="button" className="btn btn-primary btn-sm" onClick={() => void batch("restore", [session.id])}>
                <RotateCcw className="h-3.5 w-3.5" />
                Restaurar
              </button>
            ) : (
              <button
                type="button"
                className="btn btn-sm"
                disabled={segments.length === 0}
                title={segments.length === 0 ? "Transcribe la sesión primero" : "Resumir o preguntar sobre esta sesión"}
                onClick={() => {
                  useAiStore.getState().openForSession(session.id);
                  setActiveSection("ai");
                }}
              >
                <Bot className="h-3.5 w-3.5" />
                Asistente IA
              </button>
            )}
            <ExportMenu session={session} hasSpeakers={speakers.length > 0} hasNotes={notes.length > 0} />
            {!session.deletedAt && (
              <MoreMenu
                session={session}
                onRetranscribe={() => {
                  setGapsOnly(false);
                  setShowRetranscribe(true);
                }}
                onAddAudio={() => void pickAudioForSession()}
                onAddTranscript={() => setAddTranscriptOpen(true)}
              />
            )}
            {confirmDelete ? (
              <>
                <button
                  type="button"
                  className="btn btn-danger btn-sm"
                  onClick={() => void (session.deletedAt ? batch("deletePermanently", [session.id]) : deleteSessionAction(session.id))}
                >
                  {session.deletedAt ? "Borrar para siempre" : "Mover a la papelera"}
                </button>
                <button type="button" className="icon-btn" onClick={() => setConfirmDelete(false)} title="Cancelar">
                  <X className="h-4 w-4" />
                </button>
              </>
            ) : (
              <button
                type="button"
                className="icon-btn hover:text-red-600"
                onClick={() => setConfirmDelete(true)}
                title={session.deletedAt ? "Borrar para siempre" : "Mover a la papelera"}
              >
                <Trash2 className="h-4 w-4" />
              </button>
            )}
          </div>
        </div>

        {/* Organize row */}
        <div className="mt-2 flex flex-wrap items-center gap-1.5 pb-2">
          <div className="w-44">
            <FolderChoice size="sm" value={session.folderId ?? null} onChange={(id) => void updateSessionMeta(session.id, { folderId: id })} />
          </div>
          {session.tags.map((t) => (
            <button
              key={t.id}
              type="button"
              className="chip bg-zinc-100 text-zinc-700 hover:bg-red-50 hover:text-red-700 dark:bg-zinc-800 dark:text-zinc-300"
              onClick={() => void setSessionTagsAction(session.id, sessionTagIds.filter((id) => id !== t.id))}
              title="Quitar etiqueta"
            >
              #{t.name}
              <X className="h-2.5 w-2.5 opacity-60" />
            </button>
          ))}
          <TagPicker
            available={unusedTags}
            value={tagInput}
            onChange={setTagInput}
            onPick={(id) => void setSessionTagsAction(session.id, [...sessionTagIds, id])}
            onCreate={() => void addTag()}
          />
        </div>

        <div className="-mb-px flex items-end justify-between gap-2">
          <TabBar
            value={tab}
            onChange={setTab}
            tabs={[
              { value: "transcript", label: "Transcripción", icon: FileText, badge: segments.length },
              { value: "notes", label: "Notas", icon: StickyNote, badge: notes.length },
              ...(session.audioPath ? [{ value: "audio" as const, label: "Audio", icon: FileAudio }] : []),
              { value: "transcripts" as const, label: "Transcripciones", icon: GitCompare, badge: transcriptCount ?? undefined },
            ]}
          />
          {tab === "transcript" && segments.length > 0 && (
            <div className="flex items-center gap-1 pb-1">
              <FindInPane className="w-44" targetRef={scrollRef} contentKey={`${session.id}:${segments.length}:${session.updatedAt}`} placeholder="Buscar en la transcripción" />
              <button
                type="button"
                className={`btn btn-ghost btn-sm ${renameOpen ? "bg-zinc-100 dark:bg-zinc-800" : ""}`}
                onClick={() => {
                  setRenameOpen((v) => !v);
                  setRenameFrom(speakers[0] ?? "");
                  setRenameTo("");
                }}
              >
                <Users className="h-3.5 w-3.5" />
                Hablantes
              </button>
              <button
                type="button"
                className={`btn btn-ghost btn-sm ${selectionMode ? "bg-zinc-100 dark:bg-zinc-800" : ""}`}
                title="Marca varias líneas para eliminarlas o unirlas"
                onClick={() => (selectionMode ? leaveSelection() : setSelectionMode(true))}
              >
                <ListChecks className="h-3.5 w-3.5" />
                Seleccionar
              </button>
            </div>
          )}
        </div>
      </div>

      {showRetranscribe && <RetranscribeDialog session={session} gapsOnly={gapsOnly} onClose={() => setShowRetranscribe(false)} />}

      {!showRetranscribe && (() => {
        const removed = session.removedLines ?? 0;
        const hasGaps = gaps.length > 0 && !!session.endedAt;
        const edited = !!session.editedAt;
        // Lines whose words were changed (deleting lines alone does not count as that).
        const reworded = segments.some((x) => x.isEdited) || (edited && removed === 0);
        if (!hasGaps && removed === 0 && !edited) return null;
        // Missing audio (gaps) is a warning; hand edits are only information.
        return (
          <div className="shrink-0 px-4 pt-2">
            <Banner
              tone={hasGaps ? "warning" : "info"}
              action={
                hasGaps && session.audioPath ? (
                  <button
                    type="button"
                    className="btn btn-primary btn-sm"
                    onClick={() => {
                      setGapsOnly(true);
                      setShowRetranscribe(true);
                    }}
                  >
                    Transcribir tramos pendientes
                  </button>
                ) : undefined
              }
            >
              <div className="space-y-1">
                {hasGaps && (
                  <p>
                    Transcripción incompleta: {gaps.length === 1 ? "hay 1 tramo" : `hay ${gaps.length} tramos`} (
                    {formatDuration(gaps.reduce((t, g) => t + (g.endMs - g.startMs), 0))}) grabados sin transcribir.
                    {session.audioPath ? " El audio está guardado, así que puedes completarlos cuando quieras." : " Esta sesión no tiene audio guardado."}
                  </p>
                )}
                {removed > 0 && (
                  <p>
                    Transcripción modificada e incompleta: se {removed === 1 ? "ha eliminado 1 línea" : `han eliminado ${removed} líneas`} a mano
                    (partes que no interesaban). El audio original no cambia.
                  </p>
                )}
                {reworded && (
                  <p>
                    Transcripción modificada a mano: se han corregido o ajustado líneas. Es normal al pulir una reunión; si la vuelves a transcribir se pierden esos cambios.
                  </p>
                )}
              </div>
            </Banner>
          </div>
        );
      })()}

      {queuedHere.length > 0 && (
        <div className="shrink-0 px-4 pt-2">
          <Banner
            tone="info"
            action={
              <button type="button" className="btn btn-sm" onClick={() => useAppStore.getState().setActiveSection("activity")}>
                Ver en Actividad
              </button>
            }
          >
            {queuedHere.some((t) => t.status === "running")
              ? "Esta sesión se está transcribiendo en segundo plano. Puedes seguirla o cancelarla desde Actividad."
              : `Esta sesión espera su turno en Actividad (${queuedHere.length === 1 ? "una tarea" : `${queuedHere.length} tareas`}).`}
          </Banner>
        </div>
      )}

      {!session.endedAt && !showRetranscribe && (
        <div className="shrink-0 px-4 pt-2">
          <Banner
            tone="warning"
            action={
              <button type="button" className="btn btn-sm" onClick={() => void useLibraryStore.getState().finalizeStuck(session.id)}>
                <CircleStop className="h-3.5 w-3.5" />
                Marcar como terminada
              </button>
            }
          >
            Esta sesión figura como «en curso». Si no la estás grabando ahora, se quedó así por un cierre inesperado.
          </Banner>
        </div>
      )}
      {session.endedAt && segments.length === 0 && session.audioPath && !showRetranscribe && (
        <div className="shrink-0 px-4 pt-2">
          <Banner
            tone="info"
            action={
              <button
                type="button"
                className="btn btn-primary btn-sm"
                onClick={() => {
                  setGapsOnly(false);
                  setShowRetranscribe(true);
                }}
              >
                Transcribir ahora
              </button>
            }
          >
            Esta sesión solo tiene audio. Transcríbela cuando quieras.
          </Banner>
        </div>
      )}

      {tab === "transcript" && renameOpen && (
        <div className="flex shrink-0 flex-wrap items-center gap-2 border-b border-zinc-200 bg-zinc-50 px-4 py-2 text-xs dark:border-zinc-800 dark:bg-zinc-950/40">
          <span className="text-zinc-600 dark:text-zinc-400">Renombrar</span>
          <select className="input h-7 w-auto" value={renameFrom} onChange={(e) => setRenameFrom(e.target.value)}>
            {speakers.map((s) => (
              <option key={s} value={s}>
                {s}
              </option>
            ))}
          </select>
          <span className="text-zinc-500">a</span>
          <input
            autoFocus
            className="input h-7 w-48"
            value={renameTo}
            onChange={(e) => setRenameTo(e.target.value)}
            onKeyDown={(e) => {
              if (e.key === "Enter" && renameTo.trim()) {
                void renameSpeakerAction(session.id, renameFrom, renameTo).then(() => setRenameOpen(false));
              }
            }}
            placeholder="Nombre real"
          />
          <button
            type="button"
            className="btn btn-primary btn-sm"
            disabled={!renameFrom || !renameTo.trim()}
            onClick={() => void renameSpeakerAction(session.id, renameFrom, renameTo).then(() => setRenameOpen(false))}
          >
            Renombrar en toda la sesión
          </button>
          <button type="button" className="icon-btn ml-auto" onClick={() => setRenameOpen(false)} title="Cerrar">
            <X className="h-3.5 w-3.5" />
          </button>
        </div>
      )}

      {tab === "transcript" && selectionMode && (
        <div className="flex shrink-0 flex-wrap items-center gap-2 border-b border-zinc-200 bg-amber-50 px-4 py-2 text-xs dark:border-zinc-800 dark:bg-amber-950/30">
          <span className="text-amber-900 dark:text-amber-100">
            {selectedIds.length === 0
              ? "Marca líneas con un clic. Con Mayús + clic marcas todas las de en medio."
              : selectedIds.length === 1
                ? "1 línea marcada."
                : `${selectedIds.length} líneas marcadas.`}
          </span>
          <button type="button" className="btn btn-ghost btn-sm" onClick={() => setSelectedIds(segments.map((x) => x.id))}>
            Marcar todas
          </button>
          {selectedIds.length > 0 && (
            <button type="button" className="btn btn-ghost btn-sm" onClick={() => setSelectedIds([])}>
              Quitar marcas
            </button>
          )}
          <button
            type="button"
            className="btn btn-sm ml-auto"
            disabled={selectedIds.length < 2}
            title="Junta las líneas marcadas en una sola"
            onClick={() =>
              void mergeSegmentsAction(session.id, selectedIds).then(() => {
                leaveSelection();
              })
            }
          >
            <Merge className="h-3.5 w-3.5" />
            Unir
          </button>
          <button type="button" className="btn btn-danger btn-sm" disabled={selectedIds.length === 0} onClick={askCutSelection}>
            <Trash2 className="h-3.5 w-3.5" />
            Eliminar
          </button>
          <button type="button" className="btn btn-ghost btn-sm" onClick={leaveSelection}>
            Terminar
          </button>
        </div>
      )}

      {/* Body */}
      <div
        ref={scrollRef}
        className="min-h-0 flex-1 overflow-y-auto"
        onWheel={() => setFollow(false)}
        onMouseDown={() => setFollow(false)}
      >
        {tab === "transcripts" ? (
          <TranscriptsPanel session={session} hasMain={segments.length > 0} onCountChange={setTranscriptCount} />
        ) : tab === "audio" ? (
          <SessionAudioPanel session={session} />
        ) : tab === "notes" ? (
          <NotesPanel sessionId={session.id} notes={notes} playbackMs={playbackMs} onSeek={handleSeek} />
        ) : segments.length === 0 && gaps.length === 0 ? (
          session.audioPath ? (
            <EmptyState icon={FileText} title="Sin texto">
              No se detectó voz en esta sesión.
            </EmptyState>
          ) : (
            <EmptyState
              icon={FileText}
              title="Sesión sin audio ni texto"
              action={
                <div className="flex flex-wrap justify-center gap-2">
                  <button type="button" className="btn btn-primary btn-sm" onClick={() => setAddTranscriptOpen(true)}>
                    <FilePlus2 className="h-3.5 w-3.5" /> Añadir transcripción
                  </button>
                  <button type="button" className="btn btn-sm" onClick={() => void pickAudioForSession()}>
                    <FileAudio className="h-3.5 w-3.5" /> Añadir audio y transcribir
                  </button>
                </div>
              }
            >
              Añade la transcripción de Teams (o de otra herramienta), o la grabación para transcribirla aquí.
            </EmptyState>
          )
        ) : (
          <div className="mx-auto max-w-3xl space-y-0.5 px-3 py-3">
            {timeline.map((item) =>
              item.kind === "gap" ? (
                <button
                  key={`gap-${item.gap.id}`}
                  type="button"
                  onClick={() => {
                    setFollow(true);
                    handleSeek(item.gap.startMs);
                  }}
                  className="grid w-full grid-cols-[3.5rem_1fr] gap-x-3 text-left"
                  title="Escuchar este tramo"
                >
                  <span className="timestamp pt-1 text-right text-amber-600 dark:text-amber-400">{formatShortClock(item.gap.startMs)}</span>
                  <span className="rounded-md border border-dashed border-amber-300 bg-amber-50 px-2.5 py-1 text-xs text-amber-800 dark:border-amber-800 dark:bg-amber-950/30 dark:text-amber-200">
                    Sin transcribir · {formatShortClock(item.gap.startMs)} – {formatShortClock(item.gap.endMs)}
                  </span>
                </button>
              ) : (
                <SegmentRow
                  key={item.seg.id}
                  seg={item.seg}
                  active={item.seg.id === activeSegId}
                  selected={selectedIds.includes(item.seg.id)}
                  selectionMode={selectionMode}
                  onSeek={(ms) => {
                    setFollow(true);
                    handleSeek(ms);
                  }}
                  onToggleSelect={toggleSelect}
                  onStartSelect={startSelectionAt}
                  onCutBefore={(id) => cutFrom(id, "before")}
                  onCutAfter={(id) => cutFrom(id, "after")}
                />
              )
            )}
          </div>
        )}
      </div>

      {pendingCut && (
        <Modal label="Eliminar líneas" busy={cutting} onClose={() => setPendingCut(null)} className="max-w-md">
          <div className="flex items-center justify-between border-b border-zinc-200 px-4 py-3 dark:border-zinc-800">
            <h2 className="flex items-center gap-2 text-sm font-semibold">
              <Trash2 className="h-4 w-4 text-red-600" />
              {pendingCut.count === 1 ? "Eliminar 1 línea" : `Eliminar ${pendingCut.count} líneas`}
            </h2>
            <button type="button" className="icon-btn" onClick={() => setPendingCut(null)} disabled={cutting} title="Cerrar">
              <X className="h-4 w-4" />
            </button>
          </div>
          <div className="space-y-2 p-4 text-xs text-zinc-600 dark:text-zinc-300">
            <p>
              Se quita de la transcripción lo que hay entre {formatShortClock(pendingCut.fromMs)} y {formatShortClock(pendingCut.toMs)}
              {pendingCut.gapIds.length > 0 && ` (con ${pendingCut.gapIds.length === 1 ? "un tramo sin transcribir" : `${pendingCut.gapIds.length} tramos sin transcribir`})`}.
            </p>
            <p>El audio y las notas no cambian. Esta acción no se puede deshacer, y la sesión quedará marcada como incompleta porque se ha eliminado parte de la transcripción.</p>
          </div>
          <div className="flex justify-end gap-2 border-t border-zinc-200 px-4 py-3 dark:border-zinc-800">
            <button type="button" className="btn btn-sm" onClick={() => setPendingCut(null)} disabled={cutting}>
              Cancelar
            </button>
            <button type="button" className="btn btn-danger btn-sm" onClick={() => void confirmCut()} disabled={cutting}>
              {cutting ? <Spinner className="h-3.5 w-3.5" /> : <Trash2 className="h-3.5 w-3.5" />}
              Eliminar
            </button>
          </div>
        </Modal>
      )}

      {addTranscriptOpen && (
        <AddTranscriptDialog
          sessionId={session.id}
          hasMain={segments.length > 0}
          onClose={() => setAddTranscriptOpen(false)}
          onAdded={(supportId) => {
            void useLibraryStore.getState().refreshActiveDetail();
            void listSessionTranscripts(session.id).then((l) => setTranscriptCount(l.length)).catch(() => {});
            if (supportId) setTab("transcripts");
          }}
        />
      )}
      {addAudioFiles && (
        <ImportDialog
          files={addAudioFiles}
          transcribe
          vadInstalled={vadReady}
          diarizationReady={false}
          targetSession={{ id: session.id, title: session.title, hasText: segments.length > 0 }}
          onClose={(created) => {
            setAddAudioFiles(null);
            if (created.length > 0) {
              void useLibraryStore.getState().refreshActiveDetail();
              void listSessionTranscripts(session.id).then((l) => setTranscriptCount(l.length)).catch(() => {});
            }
          }}
        />
      )}

      {/* Player */}
      <div className="shrink-0 border-t border-zinc-200 bg-zinc-50 dark:border-zinc-800 dark:bg-zinc-950/40">
        <AudioPlayerBar
          audioPath={session.audioPath}
          fallbackDurationMs={session.durationMs}
          seekRequestMs={seekMs}
          onSeekHandled={onSeekHandled}
          onTimeUpdateMs={onTime}
        />
      </div>
    </div>
  );
}
