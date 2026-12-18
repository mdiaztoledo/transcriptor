import { useCallback, useEffect, useState } from "react";
import type { ReactNode } from "react";
import { open } from "@tauri-apps/plugin-dialog";
import {
  Archive,
  FolderOpen,
  HardDrive,
  Keyboard,
  Loader2,
  Monitor,
  RotateCcw,
  Settings2,
  Sparkles,
  Trash2,
  Wrench,
} from "lucide-react";
import {
  changeStorageLocation,
  compressSessionsAudio,
  formatTauriError,
  getAppSettings,
  getAudioStorageStats,
  getMaintenanceReport,
  getStorageLocations,
  restartApp,
  revealSessionAudio,
  runAudioRetentionNow,
  runLibraryMaintenance,
  saveAppSettings,
} from "../../lib/tauri";
import { formatBytes } from "../../lib/format";
import { useAppStore } from "../../stores/useAppStore";
import type { SettingsTab } from "../../stores/useAppStore";
import { useLibraryStore } from "../../stores/useLibraryStore";
import type {
  AppSettingsRecord,
  AudioRetentionReport,
  MaintenanceReport,
  SaveAppSettingsInput,
  StorageLocations,
} from "../../types";
import { HardwareDiagnosticsView } from "../models/HardwareDiagnosticsView";
import { UpdatePanel } from "./UpdatePanel";
import { AudioMaintenanceDialog } from "../library/AudioMaintenanceDialog";
import { Banner, Spinner, StoreMessages, TabBar, ViewHeader } from "../ui/primitives";

const DEFAULT_FORM: SaveAppSettingsInput = {
  minimizeToTray: true,
  showGdprNotice: true,
  audioRetentionPolicy: "keep_forever",
  audioRetentionDays: 30,
  customModelsDir: null,
  hotkeyToggleRecording: "Ctrl+Shift+R",
  hotkeyTogglePause: "Ctrl+Shift+P",
  hotkeyToggleMute: "Ctrl+Shift+M",
  hotkeyQuickBookmark: "Ctrl+Shift+B",
  hotkeyToggleOverlay: "Ctrl+Shift+O",
  launchAtLogin: false,
  startMinimized: false,
  trashRetentionDays: 30,
  audioFormat: "opus",
  audioBitrateKbps: 24,
  acceleration: "auto",
};

function toForm(s: AppSettingsRecord): SaveAppSettingsInput {
  return {
    minimizeToTray: s.minimizeToTray,
    showGdprNotice: s.showGdprNotice,
    audioRetentionPolicy: s.audioRetentionPolicy,
    audioRetentionDays: s.audioRetentionDays,
    customModelsDir: s.customModelsDir,
    hotkeyToggleRecording: s.hotkeyToggleRecording,
    hotkeyTogglePause: s.hotkeyTogglePause,
    hotkeyToggleMute: s.hotkeyToggleMute,
    hotkeyQuickBookmark: s.hotkeyQuickBookmark,
    hotkeyToggleOverlay: s.hotkeyToggleOverlay,
    launchAtLogin: s.launchAtLogin,
    startMinimized: s.startMinimized,
    trashRetentionDays: s.trashRetentionDays,
    audioFormat: s.audioFormat,
    audioBitrateKbps: s.audioBitrateKbps,
    acceleration: s.acceleration,
  };
}

/** "1 grabación convertida" / "3 grabaciones convertidas". */
function plural(n: number, one: string, many: string): string {
  return `${n} ${n === 1 ? one : many}`;
}

const AUDIO_FORMATS: {
  value: string;
  label: string;
  hint: string;
  bitrates: number[];
  defaultKbps: number;
}[] = [
  {
    value: "opus",
    label: "Opus (recomendado)",
    hint: "Voz muy nítida con un tamaño mínimo: ≈16 MB cada 90 min a 24 kbps. Es lo que usan las llamadas de voz. Se reproduce en la aplicación.",
    bitrates: [16, 24, 32, 48],
    defaultKbps: 24,
  },
  {
    value: "mp3",
    label: "MP3",
    hint: "Lo reproduce cualquier aparato o programa. ≈32 MB cada 90 min a 48 kbps.",
    bitrates: [32, 48, 64, 96],
    defaultKbps: 48,
  },
  {
    value: "flac",
    label: "FLAC (sin pérdidas)",
    hint: "Idéntico al original pero la mitad de grande: ≈60-90 MB cada 90 min. Para quien quiera conservar la calidad exacta.",
    bitrates: [],
    defaultKbps: 0,
  },
  {
    value: "wav",
    label: "WAV (sin comprimir)",
    hint: "≈170 MB cada 90 min. No recomendado salvo que otro programa lo exija.",
    bitrates: [],
    defaultKbps: 0,
  },
];

const HOTKEYS: { key: keyof SaveAppSettingsInput; label: string }[] = [
  { key: "hotkeyToggleRecording", label: "Empezar o detener la grabación" },
  { key: "hotkeyTogglePause", label: "Pausar o reanudar" },
  { key: "hotkeyToggleMute", label: "Silenciar mi micrófono" },
  { key: "hotkeyQuickBookmark", label: "Añadir un marcador" },
  { key: "hotkeyToggleOverlay", label: "Mostrar u ocultar los subtítulos flotantes" },
];

/** Captures a key combination and renders it in the "Ctrl+Shift+R" format the backend parses. */
function HotkeyInput({ value, onChange }: { value: string; onChange: (v: string) => void }) {
  const [recording, setRecording] = useState(false);
  return (
    <input
      readOnly
      className={`input w-48 text-center font-mono text-xs ${recording ? "border-accent-500 ring-2 ring-accent-500/20" : ""}`}
      value={recording ? "Pulsa la combinación (Esc cancela)" : value || "Desactivado"}
      onFocus={() => setRecording(true)}
      onBlur={() => setRecording(false)}
      onKeyDown={(e) => {
        if (!recording) return;
        // Tab moves on to the next field as usual (no keyboard trap).
        if (e.key === "Tab") return;
        e.preventDefault();
        const el = e.target as HTMLInputElement;
        if (e.key === "Escape") return el.blur();
        if (e.key === "Backspace" || e.key === "Delete") {
          onChange("");
          return el.blur();
        }
        if (["Control", "Shift", "Alt", "Meta"].includes(e.key)) return;
        const parts: string[] = [];
        if (e.ctrlKey) parts.push("Ctrl");
        if (e.altKey) parts.push("Alt");
        if (e.shiftKey) parts.push("Shift");
        if (e.metaKey) parts.push("Super");
        if (parts.length === 0) return; // global shortcuts need a modifier
        const code = e.code;
        parts.push(code.startsWith("Key") ? code.slice(3) : code.startsWith("Digit") ? code.slice(5) : code);
        onChange(parts.join("+"));
        el.blur();
      }}
    />
  );
}

/** One setting: title + description on the left, control right-aligned in a fixed column. */
function Row({ title, description, children }: { title: string; description?: ReactNode; children: ReactNode }) {
  return (
    <div className="grid grid-cols-1 items-center gap-x-6 gap-y-2 border-b border-zinc-100 px-4 py-3 last:border-b-0 sm:grid-cols-[1fr_auto] dark:border-zinc-800">
      <div className="min-w-0">
        <p className="text-[13px] font-medium">{title}</p>
        {description && <p className="mt-0.5 text-xs leading-snug text-zinc-500 dark:text-zinc-400">{description}</p>}
      </div>
      <div className="flex justify-start sm:justify-end">{children}</div>
    </div>
  );
}

function Toggle({ checked, onChange, label, disabled }: { checked: boolean; onChange: (v: boolean) => void; label: string; disabled?: boolean }) {
  return (
    <button
      type="button"
      role="switch"
      aria-checked={checked}
      aria-label={label}
      disabled={disabled}
      onClick={() => onChange(!checked)}
      className={`relative inline-flex h-5 w-9 shrink-0 items-center rounded-full transition-colors disabled:opacity-40 ${
        checked ? "bg-accent-600" : "bg-zinc-300 dark:bg-zinc-700"
      }`}
    >
      <span
        className="inline-block h-4 w-4 rounded-full bg-white shadow transition-transform"
        style={{ transform: `translateX(${checked ? 18 : 2}px)` }}
      />
    </button>
  );
}

function FolderSetting({
  title,
  description,
  current,
  isDefault,
  onChange,
  onReset,
  onReveal,
  busy,
}: {
  title: string;
  description: string;
  current: string;
  isDefault: boolean;
  onChange: () => void;
  onReset: () => void;
  onReveal?: () => void;
  busy: boolean;
}) {
  return (
    <div className="border-b border-zinc-100 px-4 py-3 last:border-b-0 dark:border-zinc-800">
      <p className="text-[13px] font-medium">{title}</p>
      <p className="mt-0.5 text-xs text-zinc-500 dark:text-zinc-400">{description}</p>
      <div className="mt-2 flex flex-wrap items-center gap-2">
        <code className="min-w-0 flex-1 truncate rounded bg-zinc-100 px-2 py-1.5 text-[11px] dark:bg-zinc-800" title={current}>
          {current}
        </code>
        {onReveal && (
          <button type="button" className="icon-btn" onClick={onReveal} title="Abrir en el Explorador">
            <FolderOpen className="h-4 w-4" />
          </button>
        )}
        <button type="button" className="btn btn-sm" onClick={onChange} disabled={busy}>
          Cambiar…
        </button>
        {!isDefault && (
          <button type="button" className="btn btn-ghost btn-sm" onClick={onReset} disabled={busy}>
            <RotateCcw className="h-3.5 w-3.5" />
            Por defecto
          </button>
        )}
      </div>
    </div>
  );
}

function AudioFormatSection({
  form,
  setForm,
  savedAudioFormat,
  disabled = false,
  onMessage,
  onDone,
}: {
  form: SaveAppSettingsInput;
  setForm: (f: SaveAppSettingsInput) => void;
  /** The format and bitrate currently saved in the database (not the unsaved form). */
  savedAudioFormat: { format: string; kbps: number };
  /** Settings could not be read: the saved format above is only a default. */
  disabled?: boolean;
  onMessage: (notice: string | null, error: string | null) => void;
  onDone: () => void;
}) {
  const [compressing, setCompressing] = useState(false);
  const current = AUDIO_FORMATS.find((f) => f.value === form.audioFormat) ?? AUDIO_FORMATS[0];

  const compressAll = async () => {
    if (disabled) return;
    // Re-encodes every recording, archived ones included: only with the saved settings.
    if (!window.confirm("Se convertirán todas las grabaciones guardadas al formato de Ajustes. Los originales van a la Papelera de Windows. ¿Continuar?")) return;
    setCompressing(true);
    try {
      const r = await compressSessionsAudio({ format: savedAudioFormat.format, bitrateKbps: savedAudioFormat.kbps });
      onMessage(
        r.converted > 0
          ? `${plural(r.converted, "grabación convertida", "grabaciones convertidas")}: de ${formatBytes(r.bytesBefore)} a ${formatBytes(r.bytesAfter)}.${r.failed ? ` ${plural(r.failed, "no se pudo convertir y se dejó", "no se pudieron convertir y se dejaron")} como estaba${r.failed === 1 ? "" : "n"}.` : ""}`
          : r.failed > 0
            ? `${plural(r.failed, "grabación no se pudo convertir; se dejó", "grabaciones no se pudieron convertir; se dejaron")} como estaba${r.failed === 1 ? "" : "n"}.`
            : "No había grabaciones que convertir.",
        null
      );
    } catch (err) {
      onMessage(null, formatTauriError(err));
    } finally {
      setCompressing(false);
      onDone();
    }
  };

  return (
    <section className="panel">
      <Row title="Formato de las grabaciones nuevas" description={current.hint}>
        <select
          className="input w-64"
          value={current.value}
          onChange={(e) => {
            const f = AUDIO_FORMATS.find((x) => x.value === e.target.value) ?? AUDIO_FORMATS[0];
            setForm({ ...form, audioFormat: f.value, audioBitrateKbps: f.defaultKbps || form.audioBitrateKbps });
          }}
        >
          {AUDIO_FORMATS.map((f) => (
            <option key={f.value} value={f.value}>
              {f.label}
            </option>
          ))}
        </select>
      </Row>
      {current.bitrates.length > 0 && (
        <Row title="Calidad" description="Más kbps = más calidad y más tamaño. Para transcribir, el valor por defecto sobra.">
          <select
            className="input w-64"
            value={current.bitrates.includes(form.audioBitrateKbps) ? form.audioBitrateKbps : current.defaultKbps}
            onChange={(e) => setForm({ ...form, audioBitrateKbps: Number(e.target.value) })}
          >
            {current.bitrates.map((b) => (
              <option key={b} value={b}>
                {b} kbps{b === current.defaultKbps ? " (recomendado)" : ""}
              </option>
            ))}
          </select>
        </Row>
      )}
      <Row
        title="Convertir las grabaciones que ya tienes"
        description="Pasa todas las grabaciones guardadas (por ejemplo los WAV antiguos) al formato que tienes guardado. Los originales van a la Papelera de Windows tras comprobar el nuevo archivo. Los cambios sin guardar no se aplican."
      >
        <button type="button" className="btn" disabled={compressing || disabled} onClick={() => void compressAll()}>
          {compressing ? <Loader2 className="h-3.5 w-3.5 animate-spin" /> : <HardDrive className="h-3.5 w-3.5" />}
          Convertir ahora
        </button>
      </Row>
    </section>
  );
}

function StorageTab({
  form,
  setForm,
  saved,
  loadFailed,
  onMessage,
}: {
  form: SaveAppSettingsInput;
  setForm: (f: SaveAppSettingsInput) => void;
  /** The last saved settings (the form may hold unsaved edits). */
  saved: SaveAppSettingsInput;
  /** Settings could not be read: `saved` holds defaults, not the user's policy. */
  loadFailed: boolean;
  onMessage: (notice: string | null, error: string | null) => void;
}) {
  const [stats, setStats] = useState<AudioRetentionReport | null>(null);
  const [locations, setLocations] = useState<StorageLocations | null>(null);
  const [cleaning, setCleaning] = useState(false);
  const [moving, setMoving] = useState(false);
  const [pendingMove, setPendingMove] = useState<{ kind: "data" | "models"; dir: string | null } | null>(null);

  const refresh = useCallback(() => {
    void getAudioStorageStats().then(setStats).catch(() => {});
    void getStorageLocations().then(setLocations).catch(() => {});
  }, []);
  useEffect(refresh, [refresh]);

  const choose = async (kind: "data" | "models") => {
    const dir = await open({ directory: true, multiple: false, title: kind === "data" ? "Nueva carpeta de datos" : "Nueva carpeta de modelos" });
    if (typeof dir === "string") setPendingMove({ kind, dir });
  };

  const apply = async (copy: boolean) => {
    if (!pendingMove) return;
    setMoving(true);
    try {
      const loc = await changeStorageLocation(pendingMove.kind, pendingMove.dir, copy);
      setLocations(loc);
      onMessage(
        copy
          ? "Copia terminada. Reinicia la aplicación para empezar a usar la nueva carpeta; la antigua no se borra."
          : "Ubicación guardada. Reinicia la aplicación para usarla.",
        null
      );
    } catch (err) {
      onMessage(null, formatTauriError(err));
    } finally {
      setMoving(false);
      setPendingMove(null);
    }
  };

  // Deletes audio by the SAVED policy only: never saves the form behind the user's back.
  const retentionDirty =
    form.audioRetentionPolicy !== saved.audioRetentionPolicy || form.audioRetentionDays !== saved.audioRetentionDays;
  const cleanNow = async () => {
    if (loadFailed) return;
    if (!window.confirm(`Se borrará el audio de las sesiones con más de ${saved.audioRetentionDays} días. La transcripción, las notas y los documentos se conservan. ¿Continuar?`)) return;
    setCleaning(true);
    try {
      const report = await runAudioRetentionNow();
      setStats(report);
      onMessage(
        report.filesRemoved > 0
          ? `${report.filesRemoved === 1 ? "Se borró 1 audio" : `Se borraron ${report.filesRemoved} audios`} (${formatBytes(report.bytesFreed)}). Las transcripciones se conservan.`
          : "No hay audios antiguos que borrar con la política actual.",
        null
      );
    } catch (err) {
      onMessage(null, formatTauriError(err));
    } finally {
      setCleaning(false);
    }
  };

  return (
    <div className="space-y-4">
      {locations?.restartRequired && (
        <Banner
          tone="warning"
          action={
            <button type="button" className="btn btn-primary btn-sm" onClick={() => void restartApp()}>
              Reiniciar ahora
            </button>
          }
        >
          Hay un cambio de carpeta pendiente. Se aplicará al reiniciar la aplicación.
        </Banner>
      )}

      <section className="panel">
        {locations && (
          <>
            <FolderSetting
              title="Carpeta de datos"
              description="Base de datos con las sesiones, el audio grabado y las exportaciones."
              current={locations.dataDir}
              isDefault={locations.dataDir === locations.defaultDataDir}
              onChange={() => void choose("data")}
              onReset={() => setPendingMove({ kind: "data", dir: null })}
              onReveal={() => void revealSessionAudio(null)}
              busy={moving}
            />
            <FolderSetting
              title="Carpeta de modelos"
              description="Modelos de transcripción y de IA descargados (pueden ocupar varios GB)."
              current={locations.modelsDir}
              isDefault={locations.modelsDir === locations.defaultModelsDir}
              onChange={() => void choose("models")}
              onReset={() => setPendingMove({ kind: "models", dir: null })}
              busy={moving}
            />
          </>
        )}
        {pendingMove && (
          <div className="border-t border-zinc-100 bg-zinc-50 px-4 py-3 dark:border-zinc-800 dark:bg-zinc-950/40">
            <p className="text-[13px]">
              {pendingMove.dir ? (
                <>
                  Usar <code className="text-xs">{pendingMove.dir}</code> como carpeta de {pendingMove.kind === "data" ? "datos" : "modelos"}.
                </>
              ) : (
                <>Volver a la carpeta de {pendingMove.kind === "data" ? "datos" : "modelos"} por defecto.</>
              )}
            </p>
            <p className="mt-0.5 text-xs text-zinc-500">
              ¿Copiar allí lo que ya tienes? Si eliges no copiar, la aplicación empezará con esa carpeta tal como esté.
            </p>
            <div className="mt-2 flex flex-wrap gap-2">
              <button type="button" className="btn btn-primary btn-sm" disabled={moving} onClick={() => void apply(true)}>
                {moving && <Spinner />}
                Copiar y usar
              </button>
              <button type="button" className="btn btn-sm" disabled={moving} onClick={() => void apply(false)}>
                Usar sin copiar
              </button>
              <button type="button" className="btn btn-ghost btn-sm" disabled={moving} onClick={() => setPendingMove(null)}>
                Cancelar
              </button>
            </div>
          </div>
        )}
      </section>

      <AudioFormatSection
        form={form}
        setForm={setForm}
        savedAudioFormat={{ format: saved.audioFormat, kbps: saved.audioBitrateKbps }}
        disabled={loadFailed}
        onMessage={onMessage}
        onDone={refresh}
      />

      <section className="panel">
        <Row
          title="Audio guardado"
          description={stats ? `${stats.totalAudioFiles} archivos, ${formatBytes(stats.totalAudioBytes)} en total.` : undefined}
        >
          <select className="input w-64" value={form.audioRetentionPolicy} onChange={(e) => setForm({ ...form, audioRetentionPolicy: e.target.value })}>
            <option value="keep_forever">Conservar siempre</option>
            <option value="delete_after_days">Borrar el audio pasado un tiempo</option>
          </select>
        </Row>
        {form.audioRetentionPolicy === "delete_after_days" && (
          <Row title="Borrar audio con más de" description="La transcripción, las notas y los documentos de IA se conservan.">
            <div className="flex items-center gap-2">
              <input
                type="number"
                min={1}
                max={3650}
                className="input w-20"
                value={form.audioRetentionDays}
                onChange={(e) => setForm({ ...form, audioRetentionDays: Number(e.target.value) || 30 })}
              />
              <span className="text-xs text-zinc-500">días</span>
            </div>
          </Row>
        )}
        <Row
          title="Aplicar ahora"
          description={retentionDirty ? "Guarda primero los cambios de la política." : "Borra ya los audios que cumplen la política guardada."}
        >
          <button
            type="button"
            className="btn"
            disabled={cleaning || loadFailed || retentionDirty || saved.audioRetentionPolicy === "keep_forever"}
            onClick={() => void cleanNow()}
          >
            {cleaning ? <Loader2 className="h-3.5 w-3.5 animate-spin" /> : <Trash2 className="h-3.5 w-3.5" />}
            Limpiar
          </button>
        </Row>
      </section>
    </div>
  );
}

function MaintenanceTab({ form, setForm, onMessage }: { form: SaveAppSettingsInput; setForm: (f: SaveAppSettingsInput) => void; onMessage: (n: string | null, e: string | null) => void }) {
  const [report, setReport] = useState<MaintenanceReport | null>(null);
  const [audioMaintenance, setAudioMaintenance] = useState(false);
  const [running, setRunning] = useState(false);
  const setActiveSection = useAppStore((s) => s.setActiveSection);
  const setCollection = useLibraryStore((s) => s.setCollection);
  const refresh = useCallback(() => void getMaintenanceReport().then(setReport).catch(() => {}), []);
  useEffect(refresh, [refresh]);

  const goto = (kind: "archived" | "trash") => {
    void setCollection({ kind });
    setActiveSection("library");
  };

  const stat = (label: string, value: number | undefined, tone = "") => (
    <div>
      <p className="text-xs text-zinc-500 dark:text-zinc-400">{label}</p>
      <p className={`text-lg font-semibold tabular-nums ${tone}`}>{value ?? "—"}</p>
    </div>
  );

  return (
    <div className="space-y-4">
      <section className="panel">
        <div className="grid grid-cols-2 gap-4 p-4 sm:grid-cols-3">
          {stat("En la biblioteca", report?.activeSessions)}
          {stat("Archivadas", report?.archivedSessions)}
          {stat("En la papelera", report?.trashedSessions)}
          {stat("Sin transcribir (solo audio)", report?.untranscribedSessions)}
          {stat("Atascadas «en curso»", report?.unfinishedSessions, report?.unfinishedSessions ? "text-amber-600" : "")}
          {stat("Vacías (sin audio ni texto)", report?.emptySessions, report?.emptySessions ? "text-amber-600" : "")}
        </div>
      </section>

      <section className="panel">
        <Row
          title="Revisar la biblioteca"
          description="Cierra las sesiones que se quedaron «en curso» por un cierre inesperado y manda a la papelera las que no tienen audio, texto ni notas."
        >
          <button
            type="button"
            className="btn"
            disabled={running}
            onClick={() => {
              setRunning(true);
              void runLibraryMaintenance()
                .then((r) => onMessage(r.affected ? `Revisión hecha: ${r.affected} sesiones arregladas.` : "Todo está en orden.", null))
                .catch((err) => onMessage(null, formatTauriError(err)))
                .finally(() => {
                  setRunning(false);
                  refresh();
                  void useLibraryStore.getState().refreshList();
                });
            }}
          >
            {running ? <Spinner /> : <Wrench className="h-3.5 w-3.5" />}
            Revisar ahora
          </button>
        </Row>
        <Row
          title="Mantenimiento de audio"
          description="Busca grabaciones sin optimizar (WAV antiguos), archivos huérfanos sin sesión y audios grandes o antiguos para convertirlos o borrarlos en lote."
        >
          <button type="button" className="btn" onClick={() => setAudioMaintenance(true)}>
            <HardDrive className="h-3.5 w-3.5" /> Revisar la carpeta de audio
          </button>
        </Row>
        {audioMaintenance && <AudioMaintenanceDialog onClose={() => setAudioMaintenance(false)} />}
        <Row title="Vaciar la papelera automáticamente" description="Las sesiones borradas se eliminan del todo pasado este tiempo.">
          <div className="flex items-center gap-2">
            <input
              type="number"
              min={1}
              max={3650}
              className="input w-20"
              value={form.trashRetentionDays}
              onChange={(e) => setForm({ ...form, trashRetentionDays: Number(e.target.value) || 30 })}
            />
            <span className="text-xs text-zinc-500">días</span>
          </div>
        </Row>
        <Row title="Archivo y papelera" description="El archivo guarda sesiones que no quieres ver en la lista pero no quieres borrar.">
          <div className="flex gap-2">
            <button type="button" className="btn btn-sm" onClick={() => goto("archived")}>
              <Archive className="h-3.5 w-3.5" /> Ver archivo
            </button>
            <button type="button" className="btn btn-sm" onClick={() => goto("trash")}>
              <Trash2 className="h-3.5 w-3.5" /> Ver papelera
            </button>
          </div>
        </Row>
      </section>
      <p className="px-1 text-xs text-zinc-500">
        Consejo: en la Biblioteca puedes marcar varias sesiones (casilla o Ctrl+clic, Mayús+clic para un rango) para archivarlas, quitarles el audio o borrarlas de una vez.
      </p>
    </div>
  );
}

export function SettingsView() {
  const { settingsTab, setSettingsTab, systemStatus, refreshHardware, refreshingHardware } = useAppStore();
  const [form, setForm] = useState<SaveAppSettingsInput>(DEFAULT_FORM);
  const [saved, setSaved] = useState<SaveAppSettingsInput>(DEFAULT_FORM);
  const [loading, setLoading] = useState(true);
  /** Settings could not be read: saving now would replace them with defaults. */
  const [loadFailed, setLoadFailed] = useState(false);
  const [saving, setSaving] = useState(false);
  const [notice, setNotice] = useState<string | null>(null);
  const [error, setError] = useState<string | null>(null);

  useEffect(() => {
    let alive = true;
    void getAppSettings()
      .then((s) => {
        if (!alive) return;
        const f = toForm(s);
        setForm(f);
        setSaved(f);
      })
      .catch((err) => {
        if (!alive) return;
        setLoadFailed(true);
        setError(`No se pudieron leer los ajustes: ${formatTauriError(err)}. No se puede guardar hasta que se lean bien (reinicia la aplicación).`);
      })
      .finally(() => alive && setLoading(false));
    return () => {
      alive = false;
    };
  }, []);

  const dirty = JSON.stringify(form) !== JSON.stringify(saved);

  const save = async () => {
    if (loadFailed) return;
    setSaving(true);
    setError(null);
    try {
      const f = toForm(await saveAppSettings(form));
      setSaved(f);
      setForm(f);
      setNotice("Ajustes guardados.");
    } catch (err) {
      // The backend saves first and only then registers shortcuts: a message that says
      // "Ajustes guardados" means the settings are in place, only a shortcut failed.
      const text = formatTauriError(err);
      if (text.includes("Ajustes guardados, pero")) {
        setSaved(form);
        setNotice(text);
      } else {
        setError(text);
      }
    } finally {
      setSaving(false);
    }
  };

  const onMessage = (n: string | null, e: string | null) => {
    setNotice(n);
    setError(e);
  };

  const tabs: { value: SettingsTab; label: string; icon: typeof Monitor }[] = [
    { value: "general", label: "General", icon: Settings2 },
    { value: "shortcuts", label: "Atajos", icon: Keyboard },
    { value: "storage", label: "Almacenamiento", icon: HardDrive },
    { value: "maintenance", label: "Mantenimiento", icon: Wrench },
    { value: "system", label: "Sistema", icon: Monitor },
  ];

  return (
    <div className="flex min-h-0 flex-1 flex-col">
      <ViewHeader
        title="Ajustes"
        actions={
          settingsTab !== "system" && (
            <button type="button" className="btn btn-primary" disabled={!dirty || saving || loadFailed} onClick={() => void save()}>
              {saving && <Loader2 className="h-3.5 w-3.5 animate-spin" />}
              {dirty ? "Guardar cambios" : "Guardado"}
            </button>
          )
        }
        tabs={<TabBar value={settingsTab} onChange={setSettingsTab} tabs={tabs} />}
      />

      <div className="min-h-0 flex-1 overflow-y-auto">
        <div className="mx-auto max-w-4xl space-y-4 p-4">
          <StoreMessages notice={notice} error={error} onClear={() => onMessage(null, null)} />

          {loading && settingsTab !== "system" ? (
            <div className="flex justify-center py-12">
              <Loader2 className="h-5 w-5 animate-spin text-zinc-400" />
            </div>
          ) : settingsTab === "general" ? (
            <>
            <UpdatePanel />
            <section className="panel">
              <Row
                title="Asistente de configuración"
                description="Vuelve a elegir, según tu equipo, el modelo de transcripción, el asistente de IA y la búsqueda en la biblioteca, y descarga lo necesario."
              >
                <button type="button" className="btn" onClick={() => useAppStore.getState().setSetupOpen(true)}>
                  <Sparkles className="h-3.5 w-3.5" /> Abrir el asistente
                </button>
              </Row>
              <Row
                title="Aceleración por gráfica"
                description={
                  <>
                    Para la transcripción y el asistente de IA. «Automática» usa la gráfica si tienes instalado su motor en
                    Modelos: CUDA en NVIDIA, Vulkan en AMD, Intel o NVIDIA. Si no, usa el procesador. «Solo procesador» nunca
                    usa la gráfica.
                    {" "}
                    <button type="button" className="underline" onClick={() => useAppStore.getState().openModels("transcription")}>
                      Ir a Modelos
                    </button>
                  </>
                }
              >
                <select className="input w-64" value={form.acceleration} onChange={(e) => setForm({ ...form, acceleration: e.target.value })}>
                  <option value="auto">Automática (recomendada)</option>
                  <option value="cpu">Solo procesador</option>
                </select>
              </Row>
              <Row title="Iniciar con Windows" description="Abre Transcriptor al entrar en tu sesión de Windows.">
                <Toggle label="Iniciar con Windows" checked={form.launchAtLogin} onChange={(v) => setForm({ ...form, launchAtLogin: v })} />
              </Row>
              <Row
                title="Arrancar minimizado en la bandeja"
                description="Al iniciarse con Windows, queda en el área de notificación sin abrir la ventana."
              >
                <Toggle
                  label="Arrancar minimizado"
                  checked={form.startMinimized}
                  disabled={!form.launchAtLogin}
                  onChange={(v) => setForm({ ...form, startMinimized: v })}
                />
              </Row>
              <Row
                title="Seguir en la bandeja al cerrar"
                description="La grabación y los atajos siguen funcionando con la ventana cerrada. Para salir, usa el menú del icono de la bandeja."
              >
                <Toggle label="Minimizar a la bandeja" checked={form.minimizeToTray} onChange={(v) => setForm({ ...form, minimizeToTray: v })} />
              </Row>
              <Row title="Recordatorio de privacidad" description="Muestra un aviso para informar a los participantes antes de grabar (RGPD).">
                <Toggle label="Aviso de privacidad" checked={form.showGdprNotice} onChange={(v) => setForm({ ...form, showGdprNotice: v })} />
              </Row>
            </section>
            </>
          ) : settingsTab === "shortcuts" ? (
            <section className="panel">
              <p className="border-b border-zinc-100 px-4 py-2.5 text-xs text-zinc-500 dark:border-zinc-800 dark:text-zinc-400">
                Funcionan desde cualquier aplicación. Haz clic en un atajo y pulsa la nueva combinación; Supr lo desactiva.
              </p>
              {HOTKEYS.map((h) => (
                <Row key={h.key} title={h.label}>
                  <HotkeyInput value={String(form[h.key] ?? "")} onChange={(v) => setForm({ ...form, [h.key]: v })} />
                </Row>
              ))}
            </section>
          ) : settingsTab === "storage" ? (
            <StorageTab form={form} setForm={setForm} saved={saved} loadFailed={loadFailed} onMessage={onMessage} />
          ) : settingsTab === "maintenance" ? (
            <MaintenanceTab form={form} setForm={setForm} onMessage={onMessage} />
          ) : systemStatus ? (
            <HardwareDiagnosticsView status={systemStatus} refreshing={refreshingHardware} onRefresh={() => void refreshHardware()} />
          ) : (
            <div className="flex justify-center py-12">
              <Loader2 className="h-5 w-5 animate-spin text-zinc-400" />
            </div>
          )}
        </div>
      </div>
    </div>
  );
}
