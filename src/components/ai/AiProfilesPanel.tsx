import { useEffect, useState } from "react";
import {
  CheckCircle2,
  KeyRound,
  Loader2,
  PlugZap,
  Plus,
  Save,
  ShieldCheck,
  Star,
  Trash2,
} from "lucide-react";
import { useAiStore } from "../../stores/useAiStore";
import { formatTauriError, probeAiModel } from "../../lib/tauri";
import type { ModelProbeResult } from "../../lib/tauri";
import type { AiProfileRecord, ProviderKind } from "../../types";

/** Providers that run on someone else's servers. */
const CLOUD: ProviderKind[] = ["openai", "anthropic", "gemini", "groq", "openRouter"];

/**
 * Sensible starting values per kind of provider. Cloud models have large limits and
 * several of them (OpenAI reasoning models, some routed ones) only accept the default
 * temperature, 1.0; local models are better kept short and focused.
 */
function defaultsFor(kind: ProviderKind): { temperature: number; maxTokens: number; contextWindow: number } {
  return CLOUD.includes(kind)
    ? { temperature: 1, maxTokens: 8192, contextWindow: 128_000 }
    : { temperature: 0.3, maxTokens: 2048, contextWindow: 32_768 };
}

const PROVIDER_OPTIONS: {
  id: ProviderKind;
  label: string;
  defaultUrl: string;
  defaultModel: string;
  requiresKey: boolean;
}[] = [
  {
    id: "ollama",
    label: "Ollama (Local / Red LAN)",
    defaultUrl: "http://localhost:11434",
    defaultModel: "llama3.1:8b",
    requiresKey: false,
  },
  {
    id: "lmStudio",
    label: "LM Studio / llama.cpp",
    defaultUrl: "http://localhost:1234/v1",
    defaultModel: "local-model",
    requiresKey: false,
  },
  {
    id: "openai",
    label: "OpenAI",
    defaultUrl: "https://api.openai.com/v1",
    defaultModel: "gpt-4o-mini",
    requiresKey: true,
  },
  {
    id: "anthropic",
    label: "Anthropic (Claude)",
    defaultUrl: "https://api.anthropic.com",
    defaultModel: "claude-sonnet-4-5",
    requiresKey: true,
  },
  {
    id: "gemini",
    label: "Google Gemini",
    defaultUrl: "https://generativelanguage.googleapis.com",
    defaultModel: "gemini-2.5-flash",
    requiresKey: true,
  },
  {
    id: "groq",
    label: "Groq",
    defaultUrl: "https://api.groq.com/openai/v1",
    defaultModel: "llama-3.3-70b-versatile",
    requiresKey: true,
  },
  {
    id: "openRouter",
    label: "OpenRouter",
    defaultUrl: "https://openrouter.ai/api/v1",
    defaultModel: "openai/gpt-4o-mini",
    requiresKey: true,
  },
  {
    id: "custom",
    label: "vLLM / Custom OpenAI-Compatible",
    defaultUrl: "http://localhost:8000/v1",
    defaultModel: "default",
    requiresKey: false,
  },
];

export function AiProfilesPanel() {
  const {
    profiles,
    testingConnection,
    connectionTestResult,
    saveProfileAction,
    deleteProfileAction,
    testConnectionAction,
  } = useAiStore();

  const [editingId, setEditingId] = useState<string | null>(null);
  const [name, setName] = useState("");
  const [providerKind, setProviderKind] = useState<ProviderKind>("ollama");
  const [baseUrl, setBaseUrl] = useState("http://localhost:11434");
  const [model, setModel] = useState("llama3.1:8b");
  const [apiKeyInput, setApiKeyInput] = useState("");
  const [clearStoredKey, setClearStoredKey] = useState(false);
  const [hasExistingKey, setHasExistingKey] = useState(false);
  const [temperature, setTemperature] = useState(0.3);
  const [maxTokens, setMaxTokens] = useState(2048);
  const [contextWindow, setContextWindow] = useState(32768);
  const [timeoutSecs, setTimeoutSecs] = useState(120);
  const [isDefault, setIsDefault] = useState(false);
  const [probing, setProbing] = useState(false);
  const [probe, setProbe] = useState<ModelProbeResult | null>(null);

  /** One tiny real question with the exact settings that will be used. */
  const runProbe = async (overrides?: { temperature?: number; profileId?: string | null }): Promise<ModelProbeResult | null> => {
    setProbing(true);
    setProbe(null);
    try {
      const r = await probeAiModel({
        // After a save the form state has not re-rendered yet: use the saved id so the
        // stored API key is found.
        profileId: overrides?.profileId ?? editingId,
        providerKind,
        baseUrl,
        model,
        apiKey: apiKeyInput.trim() || null,
        temperature: overrides?.temperature ?? temperature,
        timeoutSecs,
      });
      setProbe(r);
      return r;
    } catch (err) {
      const r: ModelProbeResult = { ok: false, message: formatTauriError(err), reply: null, suggestedTemperature: null, elapsedMs: 0 };
      setProbe(r);
      return r;
    } finally {
      setProbing(false);
    }
  };

  const loadIntoForm = (profile: AiProfileRecord) => {
    setEditingId(profile.id);
    setName(profile.name);
    setProviderKind(profile.providerKind);
    setBaseUrl(profile.baseUrl);
    setModel(profile.model);
    setApiKeyInput("");
    setClearStoredKey(false);
    setHasExistingKey(profile.hasApiKey);
    setTemperature(profile.temperature);
    setMaxTokens(profile.maxTokens);
    setContextWindow(profile.contextWindow);
    setTimeoutSecs(profile.timeoutSecs);
    setIsDefault(profile.isDefault);
  };

  const resetForNew = () => {
    setEditingId(null);
    setName("Nuevo perfil IA");
    setProviderKind("ollama");
    setBaseUrl("http://localhost:11434");
    setModel("llama3.1:8b");
    setApiKeyInput("");
    setClearStoredKey(false);
    setHasExistingKey(false);
    setTemperature(0.3);
    setMaxTokens(2048);
    setContextWindow(32768);
    setTimeoutSecs(120);
    setIsDefault(profiles.length === 0);
  };

  // Open the default profile in the editor instead of an empty form.
  useEffect(() => {
    if (editingId || profiles.length === 0) return;
    const initial = profiles.find((p) => p.isDefault) ?? profiles[0];
    loadIntoForm(initial);
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [profiles]);

  const handleProviderChange = (nextKind: ProviderKind) => {
    const prevMeta = PROVIDER_OPTIONS.find((p) => p.id === providerKind);
    const nextMeta = PROVIDER_OPTIONS.find((p) => p.id === nextKind);
    setProviderKind(nextKind);
    if (nextMeta && (!baseUrl.trim() || baseUrl === prevMeta?.defaultUrl)) {
      setBaseUrl(nextMeta.defaultUrl);
    }
    if (nextMeta && (!model.trim() || model === prevMeta?.defaultModel)) {
      setModel(nextMeta.defaultModel);
    }
    // Switching between local and cloud resets the limits to what suits that kind,
    // unless the user had already changed them from the previous kind's defaults.
    const prev = defaultsFor(providerKind);
    const next = defaultsFor(nextKind);
    if (temperature === prev.temperature) setTemperature(next.temperature);
    if (maxTokens === prev.maxTokens) setMaxTokens(next.maxTokens);
    if (contextWindow === prev.contextWindow) setContextWindow(next.contextWindow);
    setProbe(null);
  };

  const handleSave = async () => {
    // Save first: a slow or unreachable model must never block saving the profile.
    // The check runs right after, and the result is shown next to the saved profile.
    const saved = await saveProfileAction({
      input: {
        id: editingId,
        name,
        providerKind,
        baseUrl,
        model,
        temperature,
        maxTokens,
        contextWindow,
        timeoutSecs,
        isDefault,
      },
      apiKey: apiKeyInput.trim() || null,
      clearApiKey: clearStoredKey,
    });
    if (saved) {
      loadIntoForm(saved);
      await runProbe({ profileId: saved.id });
    }
  };

  const handleTest = async () => {
    const result = await testConnectionAction({
      profileId: editingId,
      providerKind,
      baseUrl,
      apiKey: apiKeyInput.trim() || null,
      timeoutSecs,
    });
    if (result && result.models.length > 0 && !result.models.includes(model)) {
      setModel(result.models[0]);
    }
  };

  return (
    <div className="grid gap-4 lg:grid-cols-12">
      {/* Profiles List */}
      <div className="space-y-2.5 rounded-lg border border-zinc-200 bg-white p-4 lg:col-span-4 dark:border-zinc-800 dark:bg-zinc-900">
        <div className="flex items-center justify-between">
          <h3 className="text-sm font-semibold">Perfiles configurados</h3>
          <button
            type="button"
            onClick={resetForNew}
            className="inline-flex items-center gap-1 rounded-lg bg-accent-600 px-2.5 py-1 text-xs font-semibold text-white hover:bg-accent-700"
          >
            <Plus className="h-3.5 w-3.5" />
            Nuevo perfil
          </button>
        </div>

        <div className="space-y-2">
          {profiles.map((p) => (
            <div
              key={p.id}
              onClick={() => loadIntoForm(p)}
              className={`cursor-pointer rounded-md border p-3 text-xs transition ${
                editingId === p.id
                  ? "border-accent-500 bg-accent-50/70 dark:border-accent-600 dark:bg-accent-950/40"
                  : "border-zinc-200 bg-zinc-50/70 hover:bg-zinc-100 dark:border-zinc-800 dark:bg-zinc-950/60 dark:hover:bg-zinc-800/70"
              }`}
            >
              <div className="flex items-center justify-between gap-2">
                <span className="font-semibold text-zinc-900 dark:text-zinc-100">
                  {p.name}
                </span>
                <div className="flex items-center gap-1">
                  {p.isDefault && (
                    <span className="inline-flex items-center gap-1 rounded bg-amber-100 px-1.5 py-0.5 text-[10px] font-semibold text-amber-800 dark:bg-amber-950 dark:text-amber-300">
                      <Star className="h-2.5 w-2.5 fill-current" />
                      Por defecto
                    </span>
                  )}
                  {profiles.length > 1 && (
                    <button
                      type="button"
                      onClick={(e) => {
                        e.stopPropagation();
                        void deleteProfileAction(p.id).then(() => {
                          if (editingId === p.id) {
                            resetForNew();
                          }
                        });
                      }}
                      className="rounded p-1 text-rose-500 hover:bg-rose-100 dark:hover:bg-rose-950"
                      title="Eliminar perfil"
                    >
                      <Trash2 className="h-3 w-3" />
                    </button>
                  )}
                </div>
              </div>
              <p className="mt-1 truncate text-[11px] text-zinc-500 dark:text-zinc-400">
                {PROVIDER_OPTIONS.find((o) => o.id === p.providerKind)?.label ?? p.providerKind} · {p.model || "sin modelo"}
              </p>
              <p className="mt-0.5 truncate font-mono text-[10px] text-zinc-400">
                {p.baseUrl}
              </p>
            </div>
          ))}
        </div>
      </div>

      {/* Editor Form */}
      <div className="space-y-4 rounded-lg border border-zinc-200 bg-white p-5 lg:col-span-8 dark:border-zinc-800 dark:bg-zinc-900">
        <div className="flex flex-wrap items-center justify-between gap-2">
          <div>
            <h3 className="text-sm font-semibold">
              {editingId ? "Editar perfil de IA" : "Crear perfil de IA"}
            </h3>
            <p className="text-xs text-zinc-500 dark:text-zinc-400">
              Las API keys se guardan cifradas en Windows Credential Manager.
            </p>
          </div>
          <span className="inline-flex items-center gap-1 rounded-full bg-emerald-50 px-2 py-0.5 text-[11px] font-medium text-emerald-700 dark:bg-emerald-950/60 dark:text-emerald-300">
            <ShieldCheck className="h-3.5 w-3.5" />
            Cifrado por Windows
          </span>
        </div>

        <div className="grid gap-3 md:grid-cols-2">
          <div>
            <label className="block text-xs font-medium text-zinc-700 dark:text-zinc-300">
              Nombre del perfil
            </label>
            <input
              type="text"
              value={name}
              onChange={(e) => setName(e.target.value)}
              placeholder="Ej. Ollama Oficina LAN, Claude Sonnet..."
              className="mt-1 w-full rounded-md border border-zinc-200 bg-zinc-50 px-3 py-2 text-xs outline-none focus:border-accent-500 dark:border-zinc-700 dark:bg-zinc-950"
            />
          </div>

          <div>
            <label className="block text-xs font-medium text-zinc-700 dark:text-zinc-300">
              Proveedor
            </label>
            <select
              value={providerKind}
              onChange={(e) =>
                handleProviderChange(e.target.value as ProviderKind)
              }
              className="mt-1 w-full rounded-md border border-zinc-200 bg-zinc-50 px-3 py-2 text-xs outline-none focus:border-accent-500 dark:border-zinc-700 dark:bg-zinc-950"
            >
              {PROVIDER_OPTIONS.map((opt) => (
                <option key={opt.id} value={opt.id}>
                  {opt.label}
                </option>
              ))}
            </select>
          </div>
        </div>

        <div className="grid gap-3 md:grid-cols-12">
          <div className="md:col-span-8">
            <label className="block text-xs font-medium text-zinc-700 dark:text-zinc-300">
              URL Base (local, red LAN o cloud)
            </label>
            <input
              type="text"
              value={baseUrl}
              onChange={(e) => setBaseUrl(e.target.value)}
              placeholder="http://localhost:11434 o http://192.168.1.50:11434"
              className="mt-1 w-full rounded-md border border-zinc-200 bg-zinc-50 px-3 py-2 font-mono text-xs outline-none focus:border-accent-500 dark:border-zinc-700 dark:bg-zinc-950"
            />
          </div>

          <div className="flex items-end md:col-span-4">
            <button
              type="button"
              onClick={() => void handleTest()}
              disabled={testingConnection || !baseUrl.trim()}
              className="inline-flex w-full items-center justify-center gap-1.5 rounded-md border border-accent-200 bg-accent-50 px-3 py-2 text-xs font-semibold text-accent-700 transition hover:bg-accent-100 disabled:opacity-50 dark:border-accent-900 dark:bg-accent-950/60 dark:text-accent-300"
            >
              {testingConnection ? (
                <Loader2 className="h-3.5 w-3.5 animate-spin" />
              ) : (
                <PlugZap className="h-3.5 w-3.5" />
              )}
              Probar y listar modelos
            </button>
          </div>
        </div>

        {connectionTestResult && (
          <div
            className={`rounded-md border px-3 py-2 text-xs ${
              connectionTestResult.ok
                ? "border-emerald-200 bg-emerald-50 text-emerald-900 dark:border-emerald-900/60 dark:bg-emerald-950/40 dark:text-emerald-200"
                : "border-red-200 bg-red-50 text-red-900 dark:border-red-900/60 dark:bg-red-950/40 dark:text-red-200"
            }`}
          >
            <div className="flex items-center gap-1.5 font-medium">
              <CheckCircle2 className="h-3.5 w-3.5" />
              {connectionTestResult.message}
            </div>
          </div>
        )}

        <div className="grid gap-3 md:grid-cols-2">
          <div>
            <label className="block text-xs font-medium text-zinc-700 dark:text-zinc-300">
              Modelo
            </label>
            {connectionTestResult && connectionTestResult.models.length > 0 ? (
              <div className="mt-1 space-y-1.5">
                <select
                  value={
                    connectionTestResult.models.includes(model)
                      ? model
                      : "__custom__"
                  }
                  onChange={(e) => {
                    if (e.target.value !== "__custom__") {
                      setModel(e.target.value);
                    }
                  }}
                  className="w-full rounded-md border border-zinc-200 bg-zinc-50 px-3 py-2 text-xs outline-none focus:border-accent-500 dark:border-zinc-700 dark:bg-zinc-950"
                >
                  {connectionTestResult.models.map((m) => (
                    <option key={m} value={m}>
                      {m}
                    </option>
                  ))}
                  <option value="__custom__">Escribir manualmente...</option>
                </select>
                <input
                  type="text"
                  value={model}
                  onChange={(e) => setModel(e.target.value)}
                  className="w-full rounded-md border border-zinc-200 bg-zinc-50 px-3 py-1.5 font-mono text-xs outline-none focus:border-accent-500 dark:border-zinc-700 dark:bg-zinc-950"
                />
              </div>
            ) : (
              <input
                type="text"
                value={model}
                onChange={(e) => setModel(e.target.value)}
                placeholder="Ej. llama3.1:8b, gpt-4o-mini..."
                className="mt-1 w-full rounded-md border border-zinc-200 bg-zinc-50 px-3 py-2 font-mono text-xs outline-none focus:border-accent-500 dark:border-zinc-700 dark:bg-zinc-950"
              />
            )}
          </div>

          <div>
            <div className="flex items-center justify-between">
              <label className="inline-flex items-center gap-1 text-xs font-medium text-zinc-700 dark:text-zinc-300">
                <KeyRound className="h-3.5 w-3.5" />
                API Key (opcional en local)
              </label>
              {hasExistingKey && !clearStoredKey && (
                <button
                  type="button"
                  onClick={() => setClearStoredKey(true)}
                  className="text-[11px] font-medium text-rose-600 hover:underline dark:text-rose-400"
                >
                  Borrar clave guardada
                </button>
              )}
            </div>
            <input
              type="password"
              value={apiKeyInput}
              onChange={(e) => {
                setApiKeyInput(e.target.value);
                setClearStoredKey(false);
              }}
              placeholder={
                hasExistingKey && !clearStoredKey
                  ? "•••••••••••• (guardada en Windows Credential Manager)"
                  : "Pega aquí tu API key..."
              }
              className="mt-1 w-full rounded-md border border-zinc-200 bg-zinc-50 px-3 py-2 text-xs outline-none focus:border-accent-500 dark:border-zinc-700 dark:bg-zinc-950"
            />
          </div>
        </div>

        {/* Advanced generation parameters */}
        <div className="grid gap-3 rounded-md border border-zinc-200 bg-zinc-50 p-3 text-xs sm:grid-cols-4 dark:border-zinc-800 dark:bg-zinc-950/60">
          <div>
            <label className="block font-medium text-zinc-600 dark:text-zinc-300">
              Temperatura ({temperature.toFixed(1)})
            </label>
            <input
              type="range"
              min={0}
              max={1.5}
              step={0.1}
              value={temperature}
              onChange={(e) => setTemperature(Number(e.target.value))}
              className="mt-2 w-full accent-accent-600"
            />
          </div>

          <div>
            <label className="block font-medium text-zinc-600 dark:text-zinc-300">
              Max tokens
            </label>
            <input
              type="number"
              min={128}
              max={32768}
              step={128}
              value={maxTokens}
              onChange={(e) => setMaxTokens(Number(e.target.value))}
              className="mt-1 w-full rounded-lg border border-zinc-200 bg-white px-2.5 py-1.5 dark:border-zinc-700 dark:bg-zinc-900"
            />
          </div>

          <div>
            <label className="block font-medium text-zinc-600 dark:text-zinc-300">
              Ventana contexto
            </label>
            <input
              type="number"
              min={1024}
              max={1048576}
              step={1024}
              value={contextWindow}
              onChange={(e) => setContextWindow(Number(e.target.value))}
              className="mt-1 w-full rounded-lg border border-zinc-200 bg-white px-2.5 py-1.5 dark:border-zinc-700 dark:bg-zinc-900"
            />
          </div>

          <div>
            <label className="block font-medium text-zinc-600 dark:text-zinc-300">
              Timeout (s)
            </label>
            <input
              type="number"
              min={10}
              max={600}
              step={10}
              value={timeoutSecs}
              onChange={(e) => setTimeoutSecs(Number(e.target.value))}
              className="mt-1 w-full rounded-lg border border-zinc-200 bg-white px-2.5 py-1.5 dark:border-zinc-700 dark:bg-zinc-900"
            />
          </div>
        </div>

        <div className="flex flex-wrap items-center justify-between gap-3 pt-1">
          <label className="inline-flex items-center gap-2 text-xs text-zinc-700 dark:text-zinc-300">
            <input
              type="checkbox"
              checked={isDefault}
              onChange={(e) => setIsDefault(e.target.checked)}
              className="rounded border-zinc-300 text-accent-600 focus:ring-accent-500"
            />
            Establecer como perfil de IA predeterminado
          </label>

          <button
            type="button"
            onClick={() => void runProbe()}
            disabled={probing || !baseUrl.trim() || !model.trim()}
            className="inline-flex items-center gap-1.5 rounded-md border border-zinc-300 px-4 py-2 text-xs font-semibold text-zinc-700 transition hover:bg-zinc-50 disabled:opacity-50 dark:border-zinc-700 dark:text-zinc-200 dark:hover:bg-zinc-800"
            title="Envía una pregunta mínima con este modelo, temperatura y límite, para comprobar que funciona"
          >
            {probing ? <Loader2 className="h-3.5 w-3.5 animate-spin" /> : <CheckCircle2 className="h-3.5 w-3.5" />}
            Probar el modelo
          </button>
          <button
            type="button"
            onClick={() => void handleSave()}
            disabled={!name.trim() || !baseUrl.trim() || probing}
            className="inline-flex items-center gap-1.5 rounded-md bg-accent-600 px-4 py-2 text-xs font-semibold text-white transition hover:bg-accent-700 disabled:opacity-50"
          >
            <Save className="h-3.5 w-3.5" />
            Guardar y probar
          </button>
        </div>
        {probe && (
          <div
            role="status"
            className={`rounded-md border px-3 py-2 text-xs ${
              probe.ok
                ? "border-emerald-200 bg-emerald-50 text-emerald-800 dark:border-emerald-900 dark:bg-emerald-950/40 dark:text-emerald-200"
                : "border-amber-300 bg-amber-50 text-amber-900 dark:border-amber-800 dark:bg-amber-950/40 dark:text-amber-200"
            }`}
          >
            <p className="font-medium">{probe.message}</p>
            {probe.reply && <p className="mt-0.5 opacity-80">Respuesta: «{probe.reply}»</p>}
            {probe.suggestedTemperature !== null && (
              <button
                type="button"
                className="mt-1.5 rounded border border-current px-2 py-0.5 font-semibold"
                onClick={() => {
                  setTemperature(probe.suggestedTemperature ?? 1);
                  void runProbe({ temperature: probe.suggestedTemperature ?? 1 });
                }}
              >
                Usar temperatura {probe.suggestedTemperature.toFixed(1)} y volver a probar
              </button>
            )}
          </div>
        )}
      </div>
    </div>
  );
}
