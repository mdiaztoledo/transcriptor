import { memo, useEffect, useMemo, useState } from "react";
import { useShallow } from "zustand/react/shallow";
import { open } from "@tauri-apps/plugin-dialog";
import {
  AppWindow,
  Activity,
  ChevronDown,
  FileAudio,
  FileText,
  FolderOpen,
  Headphones,
  Mic,
  MicOff,
  Pause,
  Play,
  RefreshCw,
  Square,
  Volume2,
} from "lucide-react";
import { getAppSettings } from "../../lib/tauri";
import { formatShortClock, LANGUAGE_OPTIONS } from "../../lib/format";
import { useAppStore } from "../../stores/useAppStore";
import { useAudioStore } from "../../stores/useAudioStore";
import { useLibraryStore } from "../../stores/useLibraryStore";
import { useLiveTranscriptStore } from "../../stores/useLiveTranscriptStore";
import { useModelsStore } from "../../stores/useModelsStore";
import type { CaptureMode } from "../../types";
import { Banner, Field, Segmented, Spinner } from "../ui/primitives";
import { TagChoice } from "../ui/TagChoice";
import { FolderChoice } from "../ui/FolderChoice";
import { ImportDialog, MEDIA_EXTENSIONS } from "./ImportDialog";
import { LiveTranscriptPane } from "./LiveTranscriptPane";
import { AudioMeters } from "./AudioMeters";
import { QuietTranscriptNotice } from "./QuietTranscriptNotice";
import { usePerformanceStore, wantsLiveText } from "../../stores/usePerformanceStore";

const MODES: { mode: CaptureMode; title: string; hint: string; icon: typeof Mic }[] = [
  { mode: "dual", title: "Reunión", hint: "Tu micrófono + el audio del equipo", icon: Headphones },
  { mode: "processLoopback", title: "Aplicación", hint: "Solo el audio de una app (Teams, Zoom…)", icon: AppWindow },
  { mode: "systemLoopback", title: "Sistema", hint: "Todo lo que suena por los altavoces", icon: Volume2 },
  { mode: "micOnly", title: "Micrófono", hint: "Dictado o notas de voz", icon: Mic },
];


/**
 * The recording clock. It ticks on its own, so only these few characters are redrawn
 * twice a second, not the whole recording screen.
 */
const ElapsedClock = memo(function ElapsedClock({ active, paused, baseMs }: { active: boolean; paused: boolean; baseMs: number }) {
  const [ms, setMs] = useState(baseMs);
  useEffect(() => {
    setMs(baseMs);
    if (!active || paused) return;
    const started = Date.now() - baseMs;
    const t = setInterval(() => setMs(Date.now() - started), 500);
    return () => clearInterval(t);
  }, [active, paused, baseMs]);
  return <>{formatShortClock(active ? ms : 0)}</>;
});

export function RecorderView() {
  const setActiveSection = useAppStore((s) => s.setActiveSection);
  const audio = useAudioStore();
  const { models, loadCatalog } = useModelsStore();
  const refreshLibrary = useLibraryStore((s) => s.refreshList);
  const selectInLibrary = useLibraryStore((s) => s.selectSession);
  // Everything except the live text: a new phrase or provisional line must not redraw
  // this whole screen (devices, lists, options), only the transcript pane.
  const live = useLiveTranscriptStore(
    useShallow((s) => {
      const { segments: _s, partials: _p, gaps: _g, ...rest } = s;
      void _s;
      void _p;
      void _g;
      return rest;
    })
  );

  const [showAdvanced, setShowAdvanced] = useState(false);
  const performanceMode = usePerformanceStore((s) => s.performanceMode);
  const wantsLive = usePerformanceStore(wantsLiveText);
  /** Files picked and waiting for the user to confirm how to import them. */
  const [importing, setImporting] = useState<{ files: string[]; transcribe: boolean } | null>(null);
  const openModels = useAppStore((s) => s.openModels);
  const [gdprVisible, setGdprVisible] = useState(false);

  useEffect(() => {
    void audio.loadSources();
    void audio.refreshStatus();
    void loadCatalog();
    void refreshLibrary();
    void getAppSettings()
      .then((s) => setGdprVisible(s.showGdprNotice))
      .catch(() => {});
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, []);



  const sttModels = useMemo(
    () =>
      models.filter(
        (m) => m.installed && (m.engine === "whisperCpp" || m.engine === "sherpaOnnx") && !m.id.startsWith("diarization-")
      ),
    [models]
  );
  const vadInstalled = models.some((m) => m.id === "silero-vad-v5" && m.installed);
  const diarizationReady =
    models.some((m) => m.id === "diarization-pyannote-3-0" && m.installed) &&
    models.some((m) => m.id === "diarization-3dspeaker" && m.installed);

  // Auto-pick a model when none (or a removed one) is selected.
  useEffect(() => {
    if (models.length === 0) return;
    if (!sttModels.some((m) => m.id === live.selectedModelId)) {
      live.setSelectedModelId(sttModels[0]?.id ?? "");
    }
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [sttModels, models.length]);

  const { config, sources, status: captureStatus } = audio;
  const isLive = live.status.active;
  const locked = isLive || live.toggling || audio.testingWav;
  // While transcription is stopped (audio still recording) model and language can be
  // changed; they apply when transcription resumes.
  const sttEditable =
    isLive && live.status.transcriptionPaused && live.status.engineId !== "solo-audio" && !live.switchingModel;
  const sttLocked = locked && !sttEditable;
  const showMic = config.mode === "dual" || config.mode === "micOnly" || (config.mode === "processLoopback" && config.includeMicWithProcess);
  const showOutput = config.mode === "dual" || config.mode === "systemLoopback";
  const showProcess = config.mode === "processLoopback";
  const monitoring = captureStatus.active || isLive || audio.testingWav;

  const recordOnly = live.recordOnly;
  const missingSetup = !vadInstalled || (!recordOnly && sttModels.length === 0);
  const canStart =
    !locked && !missingSetup && (recordOnly || Boolean(live.selectedModelId)) && !(showProcess && !config.targetPid);


  const error = audio.error || live.error;

  /** Picks one or more files; each becomes a session (transcribed now or audio only). */
  const importFiles = async (transcribe: boolean) => {
    const picked = await open({
      multiple: true,
      directory: false,
      title: transcribe ? "Elegir archivos para importar y transcribir" : "Elegir archivos para importar (solo audio)",
      filters: [{ name: "Audio y vídeo", extensions: MEDIA_EXTENSIONS }],
    });
    const files = Array.isArray(picked) ? picked : typeof picked === "string" ? [picked] : [];
    if (files.length === 0 || (transcribe && !live.selectedModelId)) return;
    setImporting({ files, transcribe });
  };

  const finishImport = async (created: string[]) => {
    setImporting(null);
    await useLibraryStore.getState().refreshList();
    if (created.length > 0) {
      await selectInLibrary(created[created.length - 1]);
      setActiveSection("library");
    }
  };

  const startStop = async () => {
    if (isLive) {
      void live.stopLive();
      return;
    }
    // Let the old capture finish before a new one opens the same devices. If it cannot
    // be stopped, still try to start: the backend reports a real problem by itself.
    if (captureStatus.active) {
      try {
        await audio.stopCapture();
      } catch {
        /* the start below shows any real error */
      }
    }
    void live.startLive(config);
  };

  return (
    <div className="flex min-h-0 flex-1">
      {/* Setup column */}
      <aside className="flex w-80 shrink-0 flex-col border-r border-zinc-200 bg-white dark:border-zinc-800 dark:bg-zinc-900">
        <div className="flex h-12 shrink-0 items-center justify-between border-b border-zinc-200 px-4 dark:border-zinc-800">
          <h1 className="text-base font-semibold tracking-tight">Grabar</h1>
          <button
            type="button"
            onClick={() => void audio.loadSources()}
            disabled={audio.loadingSources || locked}
            className="icon-btn"
            title="Volver a detectar dispositivos y aplicaciones"
          >
            <RefreshCw className={`h-3.5 w-3.5 ${audio.loadingSources ? "animate-spin" : ""}`} />
          </button>
        </div>

        <div className="min-h-0 flex-1 space-y-4 overflow-y-auto p-4">
          {missingSetup && (
            <Banner
              tone="warning"
              action={
                <button type="button" className="btn btn-sm" onClick={() => setActiveSection("models")}>
                  Ir a Modelos
                </button>
              }
            >
              {!vadInstalled && sttModels.length === 0
                ? "Descarga «Silero VAD» y un modelo de transcripción para empezar."
                : !vadInstalled
                  ? "Falta «Silero VAD», necesario para detectar cuándo se habla."
                  : "Descarga un modelo de transcripción (recomendado: Whisper Large v3 Turbo)."}
            </Banner>
          )}

          <div>
            <span className="field-label">Qué quieres transcribir</span>
            <div className="grid grid-cols-2 gap-1.5">
              {MODES.map((m) => {
                const Icon = m.icon;
                const selected = config.mode === m.mode;
                return (
                  <button
                    key={m.mode}
                    type="button"
                    disabled={locked || captureStatus.active}
                    onClick={() => audio.setMode(m.mode)}
                    title={m.hint}
                    aria-pressed={selected}
                    className={`flex items-center gap-2 rounded-md border px-2.5 py-2 text-left text-[13px] transition-colors disabled:opacity-60 ${
                      selected
                        ? "border-accent-500 bg-accent-50 font-semibold text-accent-800 dark:border-accent-500 dark:bg-accent-950/60 dark:text-accent-100"
                        : "border-zinc-200 text-zinc-700 hover:border-zinc-300 hover:bg-zinc-50 dark:border-zinc-800 dark:text-zinc-300 dark:hover:bg-zinc-800/60"
                    }`}
                  >
                    <Icon className="h-4 w-4 shrink-0" />
                    {m.title}
                  </button>
                );
              })}
            </div>
            <p className="mt-1.5 text-[11px] text-zinc-500 dark:text-zinc-400">
              {MODES.find((m) => m.mode === config.mode)?.hint}
            </p>
          </div>

          {showProcess && (
            <Field label="Aplicación">
              {sources && sources.processes.length === 0 ? (
                <p className="rounded-md border border-dashed border-zinc-300 p-2 text-xs text-zinc-500 dark:border-zinc-700">
                  Ninguna aplicación está reproduciendo audio. Abre la llamada y pulsa el botón de recargar.
                </p>
              ) : (
                <select
                  className="input"
                  value={config.targetPid ?? ""}
                  disabled={locked}
                  onChange={(e) => audio.setTargetPid(e.target.value ? Number(e.target.value) : null)}
                >
                  {sources?.processes.map((p) => (
                    <option key={p.pid} value={p.pid}>
                      {p.displayName}
                      {p.isActive ? " (sonando)" : ""}
                    </option>
                  ))}
                </select>
              )}
              <label className="mt-2 flex items-center gap-2 text-xs text-zinc-600 dark:text-zinc-300">
                <input
                  type="checkbox"
                  className="checkbox"
                  checked={config.includeMicWithProcess}
                  disabled={locked}
                  onChange={(e) => audio.setIncludeMicWithProcess(e.target.checked)}
                />
                Incluir también mi micrófono
              </label>
            </Field>
          )}

          {showMic && (
            <Field label="Micrófono">
              <select
                className="input"
                value={config.micDeviceId ?? ""}
                disabled={locked || captureStatus.active}
                onChange={(e) => audio.setMicDeviceId(e.target.value || null)}
              >
                <option value="">Predeterminado de Windows</option>
                {sources?.inputs.map((d) => (
                  <option key={d.id} value={d.id}>
                    {d.name}
                  </option>
                ))}
              </select>
            </Field>
          )}

          {showOutput && (
            <Field label="Salida de audio a capturar">
              <select
                className="input"
                value={config.loopbackDeviceId ?? ""}
                disabled={locked || captureStatus.active}
                onChange={(e) => audio.setLoopbackDeviceId(e.target.value || null)}
              >
                <option value="">Predeterminada de Windows</option>
                {sources?.outputs.map((d) => (
                  <option key={d.id} value={d.id}>
                    {d.name}
                  </option>
                ))}
              </select>
            </Field>
          )}

          <div className="h-px bg-zinc-200 dark:bg-zinc-800" />

          <div>
            <span className="field-label">Durante la grabación</span>
            <Segmented
              value={recordOnly ? "record" : "transcribe"}
              disabled={locked}
              onChange={(v) => live.setRecordOnly(v === "record")}
              className="w-full [&>button]:flex-1 [&>button]:justify-center"
              options={[
                { value: "transcribe", label: "Transcribir en vivo" },
                { value: "record", label: "Solo grabar audio", title: "Graba sin transcribir; transcríbela después desde la Biblioteca" },
              ]}
            />
            {recordOnly && (
              <p className="mt-1.5 text-[11px] text-zinc-500 dark:text-zinc-400">
                Se guarda solo el audio. Podrás transcribirlo más tarde desde la Biblioteca con el modelo que quieras.
              </p>
            )}
          </div>

          {!recordOnly && (
          <Field label="Modelo de transcripción">
            <select
              className="input"
              value={live.selectedModelId}
              disabled={sttLocked}
              onChange={(e) => {
                if (e.target.value === "__configure") openModels("transcription");
                else live.setSelectedModelId(e.target.value);
              }}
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
          )}

          <div className="grid grid-cols-2 gap-2">
            <Field label="Idioma">
              <select className="input" value={live.language} disabled={sttLocked} onChange={(e) => live.setLanguage(e.target.value)}>
                {LANGUAGE_OPTIONS.map((l) => (
                  <option key={l.code} value={l.code}>
                    {l.label}
                  </option>
                ))}
              </select>
            </Field>
            <Field label="Guardar en">
              <FolderChoice value={live.folderId} onChange={live.setFolderId} disabled={locked} />
            </Field>
          </div>

          <Field label="Etiquetas" hint="Por defecto, ninguna. Solo para esta grabación.">
            <TagChoice value={live.tagIds} onChange={live.setTagIds} disabled={locked} />
          </Field>

          <Field label="Título" hint="Si lo dejas vacío se usa la fecha y hora.">
            <input
              className="input"
              value={live.sessionTitle}
              disabled={locked}
              onChange={(e) => live.setSessionTitle(e.target.value)}
              placeholder="Ej. Comité de producto"
            />
          </Field>

          {!recordOnly && (
          <Field
            label="Vocabulario"
            hint="Nombres propios, siglas o términos técnicos que deben escribirse bien. Si está vacío se usa el de la carpeta."
          >
            <textarea
              className="input resize-none"
              rows={2}
              value={live.initialPrompt}
              disabled={locked}
              onChange={(e) => live.setInitialPrompt(e.target.value)}
              placeholder="Kubernetes, OKR, María Fernández…"
            />
          </Field>
          )}

          <div>
            <button
              type="button"
              onClick={() => setShowAdvanced((v) => !v)}
              className="flex w-full items-center justify-between text-xs font-medium text-zinc-600 hover:text-zinc-900 dark:text-zinc-400 dark:hover:text-zinc-100"
            >
              Opciones avanzadas
              <ChevronDown className={`h-3.5 w-3.5 transition-transform ${showAdvanced ? "rotate-180" : ""}`} />
            </button>
            {showAdvanced && (
              <div className="mt-3 space-y-3">
                <label className={`flex items-start gap-2 text-xs text-zinc-700 dark:text-zinc-300 ${recordOnly ? "opacity-50" : ""}`}>
                  <input type="checkbox" className="checkbox mt-0.5" checked={recordOnly || live.saveAudio} disabled={locked || recordOnly} onChange={(e) => live.setSaveAudio(e.target.checked)} />
                  <span>Guardar el audio para poder reproducirlo después</span>
                </label>
                {!recordOnly && (
                  <label className={`flex items-start gap-2 text-xs text-zinc-700 dark:text-zinc-300 ${performanceMode ? "opacity-50" : ""}`}>
                    <input
                      type="checkbox"
                      className="checkbox mt-0.5"
                      checked={wantsLive}
                      disabled={performanceMode}
                      onChange={(e) => usePerformanceStore.getState().setLiveText(e.target.checked)}
                    />
                    <span>
                      Mostrar el texto mientras se habla
                      <span className="block text-[11px] text-zinc-500">
                        {performanceMode
                          ? "Desactivado por el modo rendimiento."
                          : "Si lo desactivas, el modelo solo transcribe frases terminadas (sin borradores): va más desahogado. El texto guardado es el mismo. Se puede cambiar durante la grabación."}
                      </span>
                    </span>
                  </label>
                )}
                <label className="flex items-start gap-2 text-xs text-zinc-700 dark:text-zinc-300">
                  <input
                    type="checkbox"
                    className="checkbox mt-0.5"
                    checked={live.enableDiarization && diarizationReady}
                    disabled={locked || !diarizationReady}
                    onChange={(e) => live.setEnableDiarization(e.target.checked)}
                  />
                  <span>
                    Distinguir varios interlocutores
                    {!diarizationReady && (
                      <span className="block text-[11px] text-zinc-500">Requiere los dos modelos de diarización.</span>
                    )}
                  </span>
                </label>
                <Field label={`Sensibilidad de voz: ${live.vadConfig.threshold.toFixed(2)}`} hint="Más alto ignora más ruido de fondo.">
                  <input
                    type="range"
                    min={0.2}
                    max={0.85}
                    step={0.05}
                    disabled={locked}
                    value={live.vadConfig.threshold}
                    onChange={(e) => live.updateVadConfig({ threshold: Number(e.target.value) })}
                    className="w-full accent-accent-600"
                  />
                </Field>
                <div className="grid grid-cols-2 gap-2">
                  <Field label="Pausa para cortar (ms)">
                    <input type="number" className="input" min={250} max={2000} step={50} disabled={locked} value={live.vadConfig.minSilenceMs} onChange={(e) => live.updateVadConfig({ minSilenceMs: Number(e.target.value) })} />
                  </Field>
                  <Field label="Fragmento máx. (s)">
                    <input
                      type="number"
                      className="input"
                      min={5}
                      max={30}
                      step={1}
                      disabled={locked}
                      value={Math.round(live.vadConfig.maxSegmentMs / 1000)}
                      onChange={(e) => live.updateVadConfig({ maxSegmentMs: Number(e.target.value) * 1000 })}
                    />
                  </Field>
                </div>
                <button type="button" className="btn btn-ghost btn-sm" disabled={locked} onClick={live.resetVadConfig}>
                  Restablecer valores
                </button>
              </div>
            )}
          </div>
        </div>

        <div className="shrink-0 space-y-2 border-t border-zinc-200 p-3 dark:border-zinc-800">
          {
            <>
              <button
                type="button"
                onClick={() => void importFiles(true)}
                disabled={locked || live.importingMedia || sttModels.length === 0}
                className="btn w-full"
                title="Uno o varios archivos de audio o vídeo; cada uno se guarda como sesión y se transcribe con el modelo y el idioma elegidos arriba"
              >
                <FileAudio className="h-3.5 w-3.5" />
                Importar y transcribir…
              </button>
              <button
                type="button"
                onClick={() => void importFiles(false)}
                disabled={locked || live.importingMedia}
                className="btn btn-ghost btn-sm w-full"
                title="Guarda los archivos como sesiones sin transcribir (rápido). Podrás transcribirlos después desde la Biblioteca."
              >
                Importar solo el audio…
              </button>
            </>
          }
        </div>
      </aside>

      {importing && (
        <ImportDialog
          files={importing.files}
          transcribe={importing.transcribe}
          vadInstalled={vadInstalled}
          diarizationReady={diarizationReady}
          onClose={(created) => void finishImport(created)}
        />
      )}

      {/* Live column */}
      <div className="flex min-w-0 flex-1 flex-col gap-3 p-3">
        {/* Control bar */}
        <section className="panel flex shrink-0 flex-wrap items-center gap-x-4 gap-y-3 px-3 py-2.5">
          <button
            type="button"
            onClick={() => void startStop()}
            disabled={isLive ? live.toggling : !canStart}
            className={`btn h-9 px-4 text-[13px] font-semibold ${isLive ? "btn-danger" : "btn-primary"}`}
          >
            {live.toggling ? <Spinner /> : isLive ? <Square className="h-3.5 w-3.5 fill-current" /> : <span className="h-2.5 w-2.5 rounded-full bg-red-400 ring-2 ring-white/40" />}
            {isLive ? "Detener" : live.toggling ? "Preparando…" : recordOnly ? "Grabar" : "Empezar"}
          </button>

          {isLive && (
            <>
              <button type="button" className="btn h-9" onClick={() => void live.togglePause()}>
                {live.status.paused ? <Play className="h-3.5 w-3.5" /> : <Pause className="h-3.5 w-3.5" />}
                {live.status.paused ? "Reanudar" : "Pausar"}
              </button>
              {live.status.engineId !== "solo-audio" && (
                <button
                  type="button"
                  className={`btn h-9 ${live.status.transcriptionPaused ? "border-amber-300 bg-amber-50 text-amber-800 dark:border-amber-800 dark:bg-amber-950/40 dark:text-amber-200" : ""}`}
                  onClick={() => void live.toggleTranscription()}
                  disabled={live.switchingModel}
                  title={
                    live.status.transcriptionPaused
                      ? "Volver a transcribir en directo. El tramo sin transcribir queda marcado y podrás transcribirlo después desde el audio."
                      : "Dejar de transcribir pero seguir grabando el audio. Podrás transcribir lo que falte después."
                  }
                >
                  {live.switchingModel ? <Spinner /> : <FileText className="h-3.5 w-3.5" />}
                  {live.switchingModel
                    ? "Cargando modelo…"
                    : live.status.transcriptionPaused
                      ? "Reanudar transcripción"
                      : "Parar transcripción"}
                </button>
              )}
              {showMic && (
                <button
                  type="button"
                  className={`btn h-9 ${live.status.micMuted ? "border-red-300 bg-red-50 text-red-700 dark:border-red-900 dark:bg-red-950/50 dark:text-red-200" : ""}`}
                  onClick={() => void live.toggleMicMute()}
                  title={live.status.micMuted ? "Volver a escuchar tu micrófono" : "Dejar de transcribir tu micrófono"}
                >
                  {live.status.micMuted ? <MicOff className="h-3.5 w-3.5" /> : <Mic className="h-3.5 w-3.5" />}
                  {live.status.micMuted ? "Mic silenciado" : "Silenciar mic"}
                </button>
              )}
            </>
          )}

          <div className="flex items-baseline gap-2">
            <span
              className={`timestamp text-xl font-semibold ${
                isLive ? (live.status.paused ? "text-amber-600" : "text-zinc-900 dark:text-zinc-50") : "text-zinc-300 dark:text-zinc-700"
              }`}
            >
              <ElapsedClock active={isLive} paused={live.status.paused} baseMs={live.status.elapsedMs} />
            </span>
            {isLive && (
              <span className={`text-xs font-medium ${live.status.paused ? "text-amber-600" : "text-red-600 dark:text-red-400"}`}>
                {live.status.paused
                  ? "En pausa"
                  : live.status.engineId === "solo-audio"
                    ? "Grabando"
                    : live.status.transcriptionPaused
                      ? "Grabando · sin transcribir"
                      : "Transcribiendo"}
              </span>
            )}
          </div>

          {performanceMode ? (
            <div className="flex-1 text-[11px] text-zinc-400">Modo rendimiento: sin canales ni texto en vivo.</div>
          ) : audio.showMeters && monitoring ? (
            <AudioMeters showMic={showMic} showOther={showOutput || showProcess} otherLabel={showProcess ? "Aplicación" : "Los demás"} />
          ) : (
            <div className="flex-1 text-[11px] text-zinc-400">
              {audio.showMeters ? "Los canales se ven al grabar o con «Probar audio»." : ""}
            </div>
          )}
          {!performanceMode && (
          <button
            type="button"
            className="btn btn-ghost btn-sm"
            onClick={() => audio.setShowMeters(!audio.showMeters)}
            aria-pressed={audio.showMeters}
            title={
              audio.showMeters
                ? "Ocultar los niveles. Ocultos no se mide ni se dibuja nada: no consumen."
                : "Ver el volumen de cada canal (tu micrófono y el audio del equipo) para comprobar que se oye"
            }
          >
            <Activity className="h-3.5 w-3.5" />
            {audio.showMeters ? "Ocultar canales" : "Ver canales"}
          </button>
          )}

          {!isLive && (
            <button
              type="button"
              className="btn btn-ghost btn-sm"
              onClick={() => {
                if (!captureStatus.active) audio.setShowMeters(true);
                void (captureStatus.active ? audio.stopCapture() : audio.startCapture());
              }}
              disabled={audio.togglingCapture || live.toggling || audio.testingWav}
              title="Comprobar los niveles de audio sin transcribir"
            >
              {captureStatus.active ? "Parar prueba" : "Probar audio"}
            </button>
          )}
        </section>

        {gdprVisible && !isLive && (
          <Banner tone="info" onClose={() => setGdprVisible(false)}>
            Avisa a los participantes antes de grabar o transcribir una conversación. Todo se procesa en este equipo.
          </Banner>
        )}
        {isLive && live.status.audioWriteFailed && (
          <Banner tone="error">
            No se está guardando el audio de esta grabación (¿disco lleno o carpeta de audio no disponible?). Libera
            espacio o cambia la carpeta en Ajustes → Almacenamiento y vuelve a grabar. Lo ya grabado sigue en el
            archivo de la sesión.
          </Banner>
        )}
        {isLive && live.status.backlogMs > 8_000 && (
          <Banner tone="warning">
            El modelo no da abasto: hay {Math.round(live.status.backlogMs / 1000)} s de conversación pendientes de
            transcribir. El texto llegará con retraso. Puedes usar un modelo más pequeño, o «Parar transcripción»: el
            audio sigue grabándose y lo que falte lo transcribes después desde la Biblioteca.
          </Banner>
        )}
        {isLive && live.status.transcriptionPaused && (
          <Banner tone="info">
            La transcripción está parada, pero el audio se sigue grabando. Si te equivocaste de modelo o de idioma,
            cámbialos en el panel de la izquierda antes de pulsar «Reanudar transcripción» (el modelo anterior se
            descarga de memoria antes de cargar el nuevo). El tramo sin transcribir queda marcado y podrás
            completarlo desde la Biblioteca («Transcribir tramos pendientes»).
          </Banner>
        )}
        {isLive && audio.silence && (
          <Banner
            tone="warning"
            action={
              !audio.showMeters || performanceMode ? (
                <button
                  type="button"
                  className="btn btn-sm"
                  onClick={() => {
                    usePerformanceStore.getState().setPerformanceMode(false);
                    audio.setShowMeters(true);
                  }}
                >
                  Ver canales
                </button>
              ) : undefined
            }
          >
            {audio.silence.early
              ? `No llega ningún sonido desde que empezaste (${Math.round(audio.silence.silentMs / 1000)} s). Puede que el micrófono o la salida de audio elegidos no sean los correctos: detén la grabación, revisa los dispositivos a la izquierda y vuelve a empezar.`
              : `No se oye nada en ningún canal desde hace ${Math.round(audio.silence.silentMs / 60000)} min. Si la reunión sigue, revisa que el micrófono y la salida de audio sean los correctos.`}
          </Banner>
        )}
        {audio.echo && (
          <Banner tone="warning">
            El micrófono está captando el sonido de los altavoces. Usa auriculares para evitar frases duplicadas.
          </Banner>
        )}
        {audio.lastDeviceEvent && isLive && (
          <Banner tone="info" onClose={() => audio.setLastDeviceEvent(null)}>
            {audio.lastDeviceEvent.message}
          </Banner>
        )}
        {error && (
          <Banner
            tone="error"
            onClose={() => {
              audio.clearError();
              live.clearError();
            }}
          >
            {error}
          </Banner>
        )}
        {!isLive && live.lastSummary?.sessionId && (
          <Banner
            tone="success"
            onClose={() => live.clearTranscript()}
            action={
              <button
                type="button"
                className="btn btn-sm"
                onClick={() => {
                  if (live.lastSummary?.sessionId) {
                    void selectInLibrary(live.lastSummary.sessionId);
                    setActiveSection("library");
                  }
                }}
              >
                <FolderOpen className="h-3.5 w-3.5" />
                Abrir en Biblioteca
              </button>
            }
          >
            {live.lastSummary.segments.length > 0
              ? `Sesión guardada: ${live.lastSummary.segments.length} fragmentos${live.lastSummary.audioPath ? " con audio" : ""}.`
              : live.lastSummary.audioPath
                ? "Audio guardado. Transcríbelo cuando quieras desde la Biblioteca."
                : "Sesión guardada."}
          </Banner>
        )}

        {wantsLive ? <LiveTranscriptPane /> : <QuietTranscriptNotice performanceMode={performanceMode} />}
      </div>
    </div>
  );
}
