import { useEffect, useMemo, useState } from "react";
import { Bot, CheckCircle2, Cloud, Cpu, Gauge, Loader2, Server, Sparkles, XCircle } from "lucide-react";
import { formatTauriError, getSetupPlan, markSetupCompleted, selectLocalLlmModel } from "../../lib/tauri";
import type { AssistantChoice, SetupPlan, TranscriptionPreference } from "../../lib/tauri";
import { formatBytes } from "../../lib/format";
import { useAiStore } from "../../stores/useAiStore";
import { useAppStore } from "../../stores/useAppStore";
import { useLiveTranscriptStore } from "../../stores/useLiveTranscriptStore";
import { usePerformanceStore } from "../../stores/usePerformanceStore";
import { useModelsStore } from "../../stores/useModelsStore";
import { useRagStore } from "../../stores/useRagStore";
import { Modal, Spinner } from "../ui/primitives";

type Step = "questions" | "plan" | "install" | "done";

function Choice<T extends string>({
  value,
  current,
  onPick,
  icon: Icon,
  title,
  text,
}: {
  value: T;
  current: T;
  onPick: (v: T) => void;
  icon: typeof Bot;
  title: string;
  text: string;
}) {
  const active = value === current;
  return (
    <button
      type="button"
      role="radio"
      aria-checked={active}
      onClick={() => onPick(value)}
      className={`flex w-full items-start gap-3 rounded-lg border p-3 text-left transition ${
        active
          ? "border-accent-500 bg-accent-50 ring-1 ring-accent-500 dark:bg-accent-950/40"
          : "border-zinc-200 hover:border-zinc-300 dark:border-zinc-700 dark:hover:border-zinc-600"
      }`}
    >
      <Icon className={`mt-0.5 h-5 w-5 shrink-0 ${active ? "text-accent-600" : "text-zinc-400"}`} />
      <span>
        <span className="block text-[13px] font-semibold">{title}</span>
        <span className="block text-xs text-zinc-500 dark:text-zinc-400">{text}</span>
      </span>
    </button>
  );
}

/**
 * First-run setup: two questions, a plan tailored to this PC, then the downloads.
 * Also opened again from Ajustes → General.
 */
export function SetupWizard({ onClose }: { onClose: () => void }) {
  const [step, setStep] = useState<Step>("questions");
  const [transcription, setTranscription] = useState<TranscriptionPreference>("balanced");
  const [assistant, setAssistant] = useState<AssistantChoice>("local");
  const [plan, setPlan] = useState<SetupPlan | null>(null);
  const [planning, setPlanning] = useState(false);
  const [error, setError] = useState<string | null>(null);
  const [failed, setFailed] = useState<Record<string, string>>({});
  const { models, progressById, loadCatalog, startDownload } = useModelsStore();

  useEffect(() => {
    void loadCatalog();
  }, [loadCatalog]);

  const makePlan = async () => {
    setPlanning(true);
    setError(null);
    try {
      setPlan(await getSetupPlan(transcription, assistant));
      setStep("plan");
    } catch (err) {
      setError(formatTauriError(err));
    } finally {
      setPlanning(false);
    }
  };

  const install = async () => {
    if (!plan) return;
    setStep("install");
    setFailed({});
    // One at a time: several large downloads in parallel would only compete.
    for (const item of plan.items) {
      if (models.find((m) => m.id === item.modelId)?.installed) continue;
      try {
        await startDownload(item.modelId);
        await loadCatalog();
        const now = useModelsStore.getState().models.find((m) => m.id === item.modelId);
        if (!now?.installed) setFailed((f) => ({ ...f, [item.modelId]: useModelsStore.getState().error ?? "No se completó." }));
      } catch (err) {
        setFailed((f) => ({ ...f, [item.modelId]: formatTauriError(err) }));
      }
    }
    // Configure only what is really installed: a selection pointing at a failed
    // download would leave the recorder on a model that does not exist.
    const installed = (id: string) => useModelsStore.getState().models.find((m) => m.id === id)?.installed === true;
    if (installed(plan.transcriptionModelId)) {
      useLiveTranscriptStore.getState().setSelectedModelId(plan.transcriptionModelId);
    }
    // How the text is shown while recording, chosen for this PC (changeable any time).
    usePerformanceStore.getState().setTextMode(plan.textMode);
    if (plan.assistantModelId && installed(plan.assistantModelId)) {
      try {
        // Becomes the default only when no assistant is configured yet: it must not
        // replace a cloud provider the user already chose.
        const hasDefault = useAiStore.getState().profiles.some((p) => p.isDefault);
        await selectLocalLlmModel(plan.assistantModelId, !hasDefault);
        await useAiStore.getState().loadInitial(useAiStore.getState().selectedSessionId);
      } catch (err) {
        setFailed((f) => ({ ...f, [plan.assistantModelId as string]: formatTauriError(err) }));
      }
    }
    void useRagStore.getState().loadInitial();
    // Only a complete setup counts: if something failed, the wizard is offered again at
    // the next start instead of leaving a half-installed PC that never asks again.
    const stillMissing = plan.items.some((i) => !useModelsStore.getState().models.find((m) => m.id === i.modelId)?.installed);
    if (!stillMissing) await markSetupCompleted(true);
    setStep("done");
  };

  const installedNow = useMemo(() => new Set(models.filter((m) => m.installed).map((m) => m.id)), [models]);
  const busy = step === "install";

  const finish = (goto?: "ai" | "models") => {
    onClose();
    if (goto === "ai") useAppStore.getState().openModels("assistant");
  };

  return (
    // X or Escape only close it: the wizard is offered again at the next start unless
    // the setup finished or the user chose "Saltar".
    <Modal label="Asistente de configuración" busy={busy} onClose={onClose} className="max-w-2xl">
      <div className="flex items-center gap-2 border-b border-zinc-200 px-5 py-3 dark:border-zinc-800">
        <Sparkles className="h-5 w-5 text-accent-600" />
        <p className="text-sm font-semibold">Configurar Transcriptor para este equipo</p>
      </div>

      <div className="min-h-0 flex-1 overflow-y-auto px-5 py-4">
        {step === "questions" && (
          <div className="space-y-5">
            <section>
              <p className="mb-2 text-[13px] font-semibold">Transcripción en directo: ¿qué prefieres?</p>
              <div className="grid gap-2 sm:grid-cols-3" role="radiogroup" aria-label="Transcripción">
                <Choice value="fast" current={transcription} onPick={setTranscription} icon={Gauge} title="Rápida" text="Modelo ligero. Va fluido en cualquier equipo." />
                <Choice value="balanced" current={transcription} onPick={setTranscription} icon={Sparkles} title="Equilibrada" text="La mejor relación calidad/velocidad para tu PC." />
                <Choice value="accurate" current={transcription} onPick={setTranscription} icon={CheckCircle2} title="Máxima calidad" text="El modelo más preciso que tu PC puede usar en directo." />
              </div>
            </section>
            <section>
              <p className="mb-2 text-[13px] font-semibold">Asistente de IA (resúmenes, actas, preguntas)</p>
              <div className="grid gap-2 sm:grid-cols-2" role="radiogroup" aria-label="Asistente de IA">
                <Choice value="local" current={assistant} onPick={setAssistant} icon={Cpu} title="En este equipo" text="Privado y sin cuentas. Se descarga un modelo adaptado a tu PC." />
                <Choice value="cloud" current={assistant} onPick={setAssistant} icon={Cloud} title="En la nube" text="OpenAI, Anthropic, Gemini… Necesitas una clave de API." />
                <Choice value="existingServer" current={assistant} onPick={setAssistant} icon={Server} title="Ollama o LM Studio" text="Ya tengo un servidor de IA en este equipo o en la red." />
                <Choice value="none" current={assistant} onPick={setAssistant} icon={XCircle} title="Ahora no" text="Solo transcribir. Lo podrás configurar más tarde." />
              </div>
            </section>
            {error && <p className="text-xs text-red-600">{error}</p>}
          </div>
        )}

        {step === "plan" && plan && (
          <div className="space-y-3">
            <p className="text-xs text-zinc-500">{plan.machineSummary}</p>
            <ul className="divide-y divide-zinc-100 rounded-md border border-zinc-200 dark:divide-zinc-800 dark:border-zinc-800">
              {plan.items.map((i) => (
                <li key={i.modelId} className="flex items-start gap-3 px-3 py-2">
                  {i.installed ? (
                    <CheckCircle2 className="mt-0.5 h-4 w-4 shrink-0 text-emerald-600" aria-label="Ya instalado" />
                  ) : (
                    <span className="mt-0.5 h-4 w-4 shrink-0 rounded-full border border-zinc-300 dark:border-zinc-600" />
                  )}
                  <span className="min-w-0 flex-1">
                    <span className="block text-[13px] font-medium">{i.name}</span>
                    <span className="block text-xs text-zinc-500">{i.reason}</span>
                  </span>
                  <span className="shrink-0 text-xs tabular-nums text-zinc-500">{i.installed ? "instalado" : formatBytes(i.sizeBytes)}</span>
                </li>
              ))}
            </ul>
            <p className="rounded-md bg-zinc-50 px-3 py-2 text-xs text-zinc-600 dark:bg-zinc-950/40 dark:text-zinc-300">
              <span className="font-medium">
                Texto al grabar: {plan.textMode === "live" ? "en directo" : plan.textMode === "phrases" ? "frase a frase" : "oculto"}.
              </span>{" "}
              {plan.textModeReason}
            </p>
            {plan.notes.map((n) => (
              <p key={n} className="text-xs text-zinc-600 dark:text-zinc-300">
                {n}
              </p>
            ))}
            <p className="text-[13px] font-semibold">
              {plan.downloadBytes > 0 ? `Se descargarán ${formatBytes(plan.downloadBytes)}.` : "Todo lo necesario ya está instalado."}
            </p>
          </div>
        )}

        {(step === "install" || step === "done") && plan && (
          <div className="space-y-2">
            <ul className="space-y-1.5">
              {plan.items.map((i) => {
                const p = progressById[i.modelId];
                const ok = installedNow.has(i.modelId);
                const err = failed[i.modelId];
                return (
                  <li key={i.modelId} className="rounded-md border border-zinc-200 px-3 py-2 dark:border-zinc-800">
                    <div className="flex items-center gap-2 text-[13px]">
                      {ok ? (
                        <CheckCircle2 className="h-4 w-4 text-emerald-600" />
                      ) : err ? (
                        <XCircle className="h-4 w-4 text-red-600" />
                      ) : p ? (
                        <Loader2 className="h-4 w-4 animate-spin text-accent-600" />
                      ) : (
                        <span className="h-4 w-4 rounded-full border border-zinc-300 dark:border-zinc-600" />
                      )}
                      <span className="flex-1">{i.name}</span>
                      {p && !ok && !err && <span className="text-xs tabular-nums text-zinc-500">{Math.round(p.percent)} %</span>}
                    </div>
                    {p && !ok && !err && (
                      <div className="mt-1.5 h-1 overflow-hidden rounded bg-zinc-200 dark:bg-zinc-800">
                        <div className="h-full bg-accent-500 transition-all" style={{ width: `${p.percent}%` }} />
                      </div>
                    )}
                    {err && <p className="mt-1 text-xs text-red-600">{err}</p>}
                  </li>
                );
              })}
            </ul>
            {step === "done" && (
              <div className="rounded-md bg-emerald-50 px-3 py-2 text-xs text-emerald-900 dark:bg-emerald-950/40 dark:text-emerald-200">
                {Object.keys(failed).length === 0
                  ? "Listo. Ya puedes grabar y transcribir."
                  : "Casi listo: algunos componentes no se pudieron descargar. Puedes reintentarlo desde Modelos."}
                {assistant === "cloud" || assistant === "existingServer"
                  ? " Falta configurar el asistente: elige proveedor y modelo, y se probará con una pregunta real."
                  : ""}
              </div>
            )}
          </div>
        )}
      </div>

      <div className="flex items-center justify-between gap-2 border-t border-zinc-200 px-5 py-3 dark:border-zinc-800">
        {step === "questions" && (
          <>
            <button type="button" className="btn btn-ghost btn-sm" onClick={() => void markSetupCompleted(true).then(onClose)}>
              Saltar
            </button>
            <button type="button" className="btn btn-primary" disabled={planning} onClick={() => void makePlan()}>
              {planning && <Spinner />}
              Ver qué necesito
            </button>
          </>
        )}
        {step === "plan" && (
          <>
            <button type="button" className="btn btn-ghost btn-sm" onClick={() => setStep("questions")}>
              Atrás
            </button>
            <button type="button" className="btn btn-primary" onClick={() => void install()}>
              {plan && plan.downloadBytes > 0 ? "Descargar y configurar" : "Configurar"}
            </button>
          </>
        )}
        {step === "install" && <p className="flex items-center gap-2 text-xs text-zinc-500"><Spinner /> Descargando… puedes seguir usando el equipo.</p>}
        {step === "done" && (
          <>
            <span />
            <div className="flex gap-2">
              {(assistant === "cloud" || assistant === "existingServer") && (
                <button type="button" className="btn" onClick={() => finish("ai")}>
                  Configurar el asistente
                </button>
              )}
              <button type="button" className="btn btn-primary" onClick={() => finish()}>
                Empezar
              </button>
            </div>
          </>
        )}
      </div>
    </Modal>
  );
}
