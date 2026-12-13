import { useEffect, useMemo, useState } from "react";
import { open } from "@tauri-apps/plugin-dialog";
import { Bot, CheckCircle2, Download, FolderPlus, Mic, Pause, Play, RefreshCw, ShieldCheck, Trash2, X } from "lucide-react";
import { getLocalLlmStatus, stopLocalLlm, selectLocalLlmModel } from "../../lib/tauri";
import { useAiStore } from "../../stores/useAiStore";
import { LOCAL_PROFILE_ID } from "../../types";
import type { LocalLlmStatus } from "../../types";
import { AiProfilesPanel } from "../ai/AiProfilesPanel";
import { HubSearchPanel } from "./HubSearchPanel";
import { formatBytes } from "../../lib/format";
import { useAppStore } from "../../stores/useAppStore";
import { useModelsStore } from "../../stores/useModelsStore";
import type { ModelCompatibility, ModelEngine, ModelStatusItem } from "../../types";
import { Banner, Field, Spinner, StoreMessages, TabBar, ViewHeader } from "../ui/primitives";

const COMPAT: Record<ModelCompatibility, { label: string; cls: string }> = {
  optimal: { label: "Fluido", cls: "text-emerald-700 dark:text-emerald-400" },
  compatible: { label: "Aceptable", cls: "text-amber-700 dark:text-amber-400" },
  limited: { label: "Lento", cls: "text-red-700 dark:text-red-400" },
};

const GROUPS: { title: string; description: string; match: (m: ModelStatusItem) => boolean }[] = [
  {
    title: "Transcripción",
    description: "Convierten la voz en texto. Necesitas al menos uno.",
    match: (m) =>
      (m.engine === "whisperCpp" || m.engine === "sherpaOnnx" || m.engine === "whisperRuntime") &&
      !m.id.startsWith("diarization-"),
  },
  {
    title: "Detección de voz",
    description: "Imprescindible: decide cuándo alguien está hablando.",
    match: (m) => m.engine === "sileroVad",
  },
  {
    title: "Identificar interlocutores",
    description: "Opcional. Separa a varias personas que hablan por el mismo canal. Hacen falta los dos.",
    match: (m) => m.id.startsWith("diarization-"),
  },
  {
    title: "Búsqueda por significado",
    description: "Opcional. Permite buscar y preguntar a la biblioteca sin conexión.",
    match: (m) => m.engine === "onnxEmbedding",
  },
];

const ASSISTANT_GROUPS: typeof GROUPS = [
  {
    title: "IA en este equipo",
    description:
      "Resúmenes, actas, preguntas y traducción sin internet ni cuentas. Primero el motor, después un modelo: de más ligero a más capaz.",
    match: (m) => m.engine === "llamaRuntime" || m.engine === "llamaCpp",
  },
];

function ModelRow({ model }: { model: ModelStatusItem }) {
  const { progressById, startDownload, pauseDownload, cancelDownload, removeModel } = useModelsStore();
  const [confirmRemove, setConfirmRemove] = useState(false);
  const progress = progressById[model.id];
  const downloading = model.downloadState === "downloading" || model.downloadState === "verifying";
  const paused = model.downloadState === "paused";
  const compat = COMPAT[model.compatibility];

  return (
    <div className="border-b border-zinc-100 px-4 py-2.5 last:border-b-0 dark:border-zinc-800">
      <div className="flex flex-wrap items-center gap-x-4 gap-y-1">
        <div className="min-w-0 flex-1 basis-64">
          <div className="flex items-center gap-2">
            <span className="text-[13px] font-semibold">{model.name}</span>
            {model.installed && <CheckCircle2 className="h-3.5 w-3.5 text-emerald-600" aria-label="Instalado" />}
            {model.isCustom && <span className="chip bg-zinc-100 text-zinc-600 dark:bg-zinc-800 dark:text-zinc-300">Importado</span>}
          </div>
          <p className="mt-0.5 line-clamp-2 text-xs text-zinc-500 dark:text-zinc-400">{model.description}</p>
        </div>
        <div className="grid w-72 shrink-0 grid-cols-[4.5rem_5.5rem_1fr] gap-x-3 text-xs">
          <div>
            <p className="text-zinc-400">Tamaño</p>
            <p className="truncate font-medium text-zinc-700 dark:text-zinc-300">{formatBytes(model.actualSizeBytes ?? model.sizeBytes)}</p>
          </div>
          <div>
            <p className="text-zinc-400">{model.engine === "llamaCpp" ? "Calidad" : "Español"}</p>
            <p className="truncate font-medium text-zinc-700 dark:text-zinc-300" title={model.spanishQuality}>{model.spanishQuality}</p>
          </div>
          <div title={model.compatibilityReason}>
            <p className="text-zinc-400">{model.engine === "whisperRuntime" || model.engine === "llamaRuntime" ? "Para tu equipo" : "En tu equipo"}</p>
            <p className={`truncate font-medium ${compat.cls}`}>{model.engine === "llamaRuntime" || model.engine === "whisperRuntime"
                ? model.compatibility === "optimal"
                  ? "Recomendado"
                  : model.compatibility === "compatible"
                    ? "Opcional"
                    : "No aplica"
                : compat.label}</p>
          </div>
        </div>
        <div className="flex w-56 shrink-0 justify-end gap-1.5">
          {model.installed && model.engine === "llamaCpp" && (
            <UseLocalModelButton modelId={model.id} />
          )}
          {model.installed ? (
            confirmRemove ? (
              <>
                <button type="button" className="btn btn-danger btn-sm" onClick={() => void removeModel(model.id)}>
                  {model.isCustom ? "Quitar" : "Borrar"}
                </button>
                <button type="button" className="icon-btn" onClick={() => setConfirmRemove(false)}>
                  <X className="h-3.5 w-3.5" />
                </button>
              </>
            ) : (
              <button type="button" className="btn btn-ghost btn-sm" onClick={() => setConfirmRemove(true)}>
                <Trash2 className="h-3.5 w-3.5" />
                {model.isCustom ? "Quitar" : "Borrar"}
              </button>
            )
          ) : downloading ? (
            <>
              <button type="button" className="btn btn-sm" onClick={() => void pauseDownload(model.id)} disabled={model.downloadState === "verifying"}>
                <Pause className="h-3.5 w-3.5" />
                Pausar
              </button>
              <button type="button" className="icon-btn" onClick={() => void cancelDownload(model.id)} title="Cancelar">
                <X className="h-3.5 w-3.5" />
              </button>
            </>
          ) : (
            <>
              <button type="button" className="btn btn-primary btn-sm" onClick={() => void startDownload(model.id)}>
                {paused ? <Play className="h-3.5 w-3.5" /> : <Download className="h-3.5 w-3.5" />}
                {paused ? "Reanudar" : "Descargar"}
              </button>
              {paused && (
                <button type="button" className="icon-btn" onClick={() => void cancelDownload(model.id)} title="Descartar descarga">
                  <X className="h-3.5 w-3.5" />
                </button>
              )}
            </>
          )}
        </div>
      </div>

      {(downloading || paused) && progress && (
        <div className="mt-2 flex items-center gap-3">
          <div className="h-1.5 flex-1 overflow-hidden rounded-full bg-zinc-200 dark:bg-zinc-800">
            <div className="h-full rounded-full bg-accent-600 transition-[width]" style={{ width: `${Math.min(progress.percent, 100)}%` }} />
          </div>
          <span className="timestamp w-56 shrink-0 text-right text-zinc-500">
            {progress.status === "verifying"
              ? "Verificando integridad…"
              : `${formatBytes(progress.downloadedBytes)} de ${formatBytes(progress.totalBytes)}${
                  progress.speedBytesPerSec > 0 && !paused ? ` · ${(progress.speedBytesPerSec / 1024 ** 2).toFixed(1)} MB/s` : ""
                }`}
          </span>
        </div>
      )}
      {model.installed && model.verifiedSha256 && (
        <p className="mt-1 flex items-center gap-1 text-[11px] text-zinc-400" title={model.verifiedSha256}>
          <ShieldCheck className="h-3 w-3" /> SHA-256 verificado
        </p>
      )}
    </div>
  );
}

function UseLocalModelButton({ modelId }: { modelId: string }) {
  const profiles = useAiStore((s) => s.profiles);
  const local = profiles.find((p) => p.id === LOCAL_PROFILE_ID);
  const active = local?.model === modelId;
  const [busy, setBusy] = useState(false);
  return (
    <button
      type="button"
      className={`btn btn-sm ${active ? "border-emerald-300 bg-emerald-50 text-emerald-800 dark:border-emerald-800 dark:bg-emerald-950/50 dark:text-emerald-200" : ""}`}
      disabled={busy || active}
      title={active ? "Es el modelo del perfil «IA local»" : "Usar este modelo en el Asistente IA"}
      onClick={() => {
        setBusy(true);
        void selectLocalLlmModel(modelId)
          .then(() => useAiStore.getState().loadInitial(useAiStore.getState().selectedSessionId))
          .finally(() => setBusy(false));
      }}
    >
      {active ? <CheckCircle2 className="h-3.5 w-3.5" /> : <Bot className="h-3.5 w-3.5" />}
      {active ? "En uso" : "Usar"}
    </button>
  );
}

function LocalLlmStatusBar() {
  const [status, setStatus] = useState<LocalLlmStatus | null>(null);
  useEffect(() => {
    const read = () => void getLocalLlmStatus().then(setStatus).catch(() => {});
    read();
    const t = setInterval(read, 4000);
    return () => clearInterval(t);
  }, []);
  if (!status?.running) return null;
  const backendLabel = { cuda: "NVIDIA CUDA", vulkan: "Vulkan (gráfica)", cpu: "solo procesador" }[status.backend ?? ""] ?? "";
  return (
    <Banner
      tone="success"
      action={
        <button type="button" className="btn btn-sm" onClick={() => void stopLocalLlm().then(() => setStatus({ ...status, running: false }))}>
          Liberar memoria
        </button>
      }
    >
      La IA local está cargada en memoria ({status.modelId}){backendLabel && `, con ${backendLabel}`}. Se descarga sola al cerrar la aplicación.
    </Banner>
  );
}

export function ModelManagerView() {
  const systemStatus = useAppStore((s) => s.systemStatus);
  const tab = useAppStore((s) => s.modelsTab);
  const setTab = useAppStore((s) => s.setModelsTab);
  const { models, loading, error, loadCatalog, registerLocal, clearError } = useModelsStore();
  const ai = useAiStore();
  const [showImport, setShowImport] = useState(false);
  const [localPath, setLocalPath] = useState("");
  const [localName, setLocalName] = useState("");
  const [localEngine, setLocalEngine] = useState<ModelEngine>("whisperCpp");

  useEffect(() => {
    void loadCatalog();
    if (ai.profiles.length === 0) void ai.loadInitial(ai.selectedSessionId);
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [loadCatalog]);

  const recommended = useMemo(() => {
    const stt = models.filter(GROUPS[0].match);
    return stt.find((m) => m.compatibility === "optimal" && m.id.includes("turbo")) ?? stt.find((m) => m.compatibility === "optimal");
  }, [models]);

  const pick = async (directory: boolean) => {
    const res = await open({
      directory,
      multiple: false,
      title: directory ? "Carpeta del modelo sherpa-onnx" : "Archivo del modelo",
      filters: directory ? undefined : [{ name: "Modelos", extensions: ["bin", "gguf", "onnx"] }],
    });
    if (typeof res === "string") setLocalPath(res);
  };

  const groups = tab === "assistant" ? ASSISTANT_GROUPS : GROUPS;

  return (
    <div className="flex min-h-0 flex-1 flex-col">
      <ViewHeader
        title="Modelos"
        description={`Se guardan en ${systemStatus?.modelsDir ?? "la carpeta de modelos"} (puedes cambiarla en Ajustes → Almacenamiento).`}
        actions={
          <>
            {tab === "transcription" && (
              <button type="button" className="btn btn-sm" onClick={() => setShowImport((v) => !v)}>
                <FolderPlus className="h-3.5 w-3.5" />
                Usar un modelo que ya tengo
              </button>
            )}
            <button type="button" className="icon-btn" onClick={() => void loadCatalog()} disabled={loading} title="Actualizar">
              {loading ? <Spinner /> : <RefreshCw className="h-3.5 w-3.5" />}
            </button>
          </>
        }
        tabs={
          <TabBar
            value={tab}
            onChange={setTab}
            tabs={[
              { value: "transcription", label: "Transcripción", icon: Mic },
              { value: "assistant", label: "Asistente IA", icon: Bot, badge: ai.profiles.length || undefined },
            ]}
          />
        }
      />

      <div className="min-h-0 flex-1 overflow-y-auto">
        <div className="mx-auto max-w-5xl space-y-4 p-4">
          {error && (
            <Banner tone="error" onClose={clearError}>
              {error}
            </Banner>
          )}

          {tab === "transcription" && recommended && !recommended.installed && (
            <Banner tone="info">
              Para este equipo recomendamos <strong>{recommended.name}</strong>: buena calidad en español y fluido en tiempo real.
            </Banner>
          )}
          {tab === "assistant" && <LocalLlmStatusBar />}

          {tab === "transcription" && showImport && (
            <section className="panel space-y-3 p-4">
              <p className="text-[13px] font-semibold">Registrar un modelo descargado por tu cuenta</p>
              <div className="grid gap-3 md:grid-cols-[1fr_12rem]">
                <Field label="Ubicación">
                  <div className="flex gap-1.5">
                    <input className="input font-mono text-xs" value={localPath} onChange={(e) => setLocalPath(e.target.value)} placeholder={"C:\\modelos\\ggml-large-v3-turbo.bin"} />
                    <button type="button" className="btn" onClick={() => void pick(localEngine === "sherpaOnnx")}>
                      Examinar…
                    </button>
                  </div>
                </Field>
                <Field label="Tipo">
                  <select className="input" value={localEngine} onChange={(e) => setLocalEngine(e.target.value as ModelEngine)}>
                    <option value="whisperCpp">Whisper (.bin / .gguf)</option>
                    <option value="sherpaOnnx">sherpa-onnx (carpeta)</option>
                    <option value="sileroVad">Silero VAD (.onnx)</option>
                  </select>
                </Field>
              </div>
              <Field label="Nombre (opcional)">
                <input className="input" value={localName} onChange={(e) => setLocalName(e.target.value)} placeholder="Mi Whisper afinado" />
              </Field>
              <div className="flex justify-end gap-2">
                <button type="button" className="btn btn-ghost" onClick={() => setShowImport(false)}>
                  Cancelar
                </button>
                <button
                  type="button"
                  className="btn btn-primary"
                  disabled={!localPath.trim()}
                  onClick={() =>
                    void registerLocal(localPath.trim(), localName.trim() || null, localEngine).then(() => {
                      setLocalPath("");
                      setLocalName("");
                      setShowImport(false);
                    })
                  }
                >
                  Registrar
                </button>
              </div>
            </section>
          )}

          {groups.map((group) => {
            const items = models.filter(group.match);
            if (items.length === 0) return null;
            return (
              <section key={group.title} className="panel overflow-hidden">
                <div className="border-b border-zinc-200 px-4 py-2.5 dark:border-zinc-800">
                  <h2 className="text-[13px] font-semibold">{group.title}</h2>
                  <p className="text-xs text-zinc-500 dark:text-zinc-400">{group.description}</p>
                </div>
                {items.map((m) => (
                  <ModelRow key={m.id} model={m} />
                ))}
              </section>
            );
          })}

          {tab === "assistant" && <HubSearchPanel />}

          {tab === "assistant" && (
            <section className="panel overflow-hidden">
              <div className="border-b border-zinc-200 px-4 py-2.5 dark:border-zinc-800">
                <h2 className="text-[13px] font-semibold">Conexiones</h2>
                <p className="text-xs text-zinc-500 dark:text-zinc-400">
                  Ollama o LM Studio en este equipo o en tu red, o proveedores en la nube (OpenAI, Anthropic, Gemini…). Las claves se guardan cifradas en Windows.
                </p>
              </div>
              <div className="p-3">
                <StoreMessages notice={ai.notice} error={ai.error} onClear={ai.clearMessages} className="mb-3" />
                <AiProfilesPanel />
              </div>
            </section>
          )}
        </div>
      </div>
    </div>
  );
}
