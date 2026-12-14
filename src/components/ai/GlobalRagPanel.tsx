import { useEffect, useState } from "react";
import { save } from "@tauri-apps/plugin-dialog";
import { Check, Copy, Database, Download, Edit3, MessageSquarePlus, RefreshCw, Settings2, Trash2, X } from "lucide-react";
import { formatTauriError, saveLibraryConversation } from "../../lib/tauri";
import { useAiStore } from "../../stores/useAiStore";
import { useAppStore } from "../../stores/useAppStore";
import { useLibraryStore } from "../../stores/useLibraryStore";
import { useModelsStore } from "../../stores/useModelsStore";
import { useRagStore } from "../../stores/useRagStore";
import type { EmbeddingProviderKind, RagCitation } from "../../types";
import { EmptyState, Field, Spinner, StoreMessages, useStickToBottom } from "../ui/primitives";
import { AiModelSelect, ChatComposer } from "./AiWorkspaceView";
import { MarkdownRenderer } from "./MarkdownRenderer";

const PROVIDER_DEFAULTS: Record<EmbeddingProviderKind, { url: string; model: string }> = {
  ollama: { url: "http://localhost:11434", model: "bge-m3" },
  openaiCompat: { url: "https://api.openai.com/v1", model: "text-embedding-3-small" },
  localOnnx: { url: "", model: "multilingual-e5-small" },
};

function EmbeddingSettings({ onClose }: { onClose: () => void }) {
  const setActiveSection = useAppStore((s) => s.setActiveSection);
  const models = useModelsStore((s) => s.models);
  const { embeddingSettings, saveSettingsAction } = useRagStore();
  const [providerKind, setProviderKind] = useState<EmbeddingProviderKind>(embeddingSettings?.providerKind ?? "localOnnx");
  const [baseUrl, setBaseUrl] = useState(embeddingSettings?.baseUrl ?? PROVIDER_DEFAULTS.localOnnx.url);
  const [model, setModel] = useState(embeddingSettings?.model ?? PROVIDER_DEFAULTS.localOnnx.model);
  const [apiKey, setApiKey] = useState("");
  const [chunkMax, setChunkMax] = useState(embeddingSettings?.chunkMaxChars ?? 900);
  const [chunkOverlap, setChunkOverlap] = useState(embeddingSettings?.chunkOverlapChars ?? 150);
  const e5Installed = models.some((m) => m.id === "multilingual-e5-small" && m.installed);

  const switchProvider = (next: EmbeddingProviderKind) => {
    setProviderKind(next);
    setBaseUrl(PROVIDER_DEFAULTS[next].url);
    setModel(PROVIDER_DEFAULTS[next].model);
  };

  return (
    <div className="shrink-0 space-y-3 border-b border-zinc-200 bg-zinc-50 px-4 py-3 dark:border-zinc-800 dark:bg-zinc-950/40">
      <div className="flex items-center justify-between">
        <p className="text-[13px] font-semibold">Motor de búsqueda por significado (embeddings)</p>
        <button type="button" className="icon-btn" onClick={onClose} title="Cerrar">
          <X className="h-4 w-4" />
        </button>
      </div>
      <div className="grid gap-3 md:grid-cols-3">
        <Field label="Motor">
          <select className="input" value={providerKind} onChange={(e) => switchProvider(e.target.value as EmbeddingProviderKind)}>
            <option value="localOnnx">En este equipo (sin conexión)</option>
            <option value="ollama">Ollama</option>
            <option value="openaiCompat">OpenAI o compatible</option>
          </select>
        </Field>
        {providerKind === "localOnnx" ? (
          <div className="flex items-end md:col-span-2">
            <p className={`text-xs ${e5Installed ? "text-emerald-700 dark:text-emerald-400" : "text-amber-700 dark:text-amber-400"}`}>
              {e5Installed ? (
                "Modelo Multilingual-E5-Small instalado. Funciona 100 % sin conexión."
              ) : (
                <>
                  Descarga «Multilingual-E5-Small» en{" "}
                  <button type="button" className="font-semibold underline" onClick={() => setActiveSection("models")}>
                    Modelos
                  </button>
                  .
                </>
              )}
            </p>
          </div>
        ) : (
          <>
            <Field label="Dirección del servidor">
              <input className="input font-mono text-xs" value={baseUrl} onChange={(e) => setBaseUrl(e.target.value)} />
            </Field>
            <Field label="Modelo">
              <input className="input font-mono text-xs" value={model} onChange={(e) => setModel(e.target.value)} placeholder="bge-m3, nomic-embed-text…" />
            </Field>
          </>
        )}
      </div>
      <div className="grid gap-3 md:grid-cols-3">
        <Field label="Tamaño de fragmento (caracteres)">
          <input type="number" className="input" min={250} max={4000} step={50} value={chunkMax} onChange={(e) => setChunkMax(Number(e.target.value))} />
        </Field>
        <Field label="Solapamiento (caracteres)">
          <input type="number" className="input" min={0} max={1000} step={25} value={chunkOverlap} onChange={(e) => setChunkOverlap(Number(e.target.value))} />
        </Field>
        {providerKind === "openaiCompat" && (
          <Field label="Clave API" hint="Se guarda cifrada en el Administrador de credenciales de Windows.">
            <input
              type="password"
              className="input"
              value={apiKey}
              onChange={(e) => setApiKey(e.target.value)}
              placeholder={embeddingSettings?.hasApiKey ? "Guardada (escribe para cambiarla)" : "sk-…"}
            />
          </Field>
        )}
      </div>
      <div className="flex justify-end">
        <button
          type="button"
          className="btn btn-primary"
          onClick={() =>
            void saveSettingsAction({
              input: {
                providerKind,
                baseUrl,
                model,
                // Keep the stored link to an AI profile instead of wiping it on every save.
                profileId: embeddingSettings?.profileId ?? null,
                chunkMaxChars: Math.max(200, chunkMax || 900),
                chunkOverlapChars: Math.min(Math.max(0, chunkOverlap || 0), Math.floor(Math.max(200, chunkMax || 900) / 2)),
              },
              apiKey: apiKey.trim() || null,
              clearApiKey: false,
            }).then((ok) => ok && onClose())
          }
        >
          Guardar
        </button>
      </div>
      <p className="text-[11px] text-zinc-500">Si cambias de motor o de modelo, vuelve a indexar la biblioteca.</p>
    </div>
  );
}

export function GlobalRagPanel() {
  const setActiveSection = useAppStore((s) => s.setActiveSection);
  const { folders, tags, sessions, selectSession: selectInLibrary } = useLibraryStore();
  const { selectedProfileId, selectProfile, showTimestamps, setShowTimestamps } = useAiStore();
  const loadCatalog = useModelsStore((s) => s.loadCatalog);
  const {
    embeddingSettings,
    indexStats,
    reindexProgress,
    reindexing,
    messages,
    filters,
    activeRequestId,
    streamingText,
    notice,
    error,
    conversations,
    activeConversationId,
    openConversation,
    newConversation,
    renameConversation,
    removeConversation,
    exportConversation,
    loadInitial,
    updateFilters,
    resetFilters,
    reindexAllAction,
    sendGlobalQuestion,
    stopGlobalStream,
    clearGlobalHistory,
    clearMessages,
  } = useRagStore();
  const [showSettings, setShowSettings] = useState(false);
  const [renamingId, setRenamingId] = useState<string | null>(null);
  const [renameDraft, setRenameDraft] = useState("");
  const [confirmDelete, setConfirmDelete] = useState<string | null>(null);
  const [copied, setCopied] = useState(false);
  const [exportMsg, setExportMsg] = useState<string | null>(null);
  const busy = Boolean(activeRequestId);

  const copyConversation = async () => {
    if (!activeConversationId) return;
    const md = await exportConversation(activeConversationId);
    if (!md) return;
    try {
      await navigator.clipboard.writeText(md);
      setCopied(true);
      setTimeout(() => setCopied(false), 1500);
    } catch {
      setExportMsg("No se pudo usar el portapapeles.");
    }
  };

  const saveConversation = async () => {
    const conv = conversations.find((c) => c.id === activeConversationId);
    if (!conv) return;
    const safe = conv.title.replace(/[\\/:*?"<>|]+/g, " ").trim() || "consulta";
    const path = await save({ title: "Guardar la consulta", defaultPath: `${safe}.md`, filters: [{ name: "Markdown", extensions: ["md"] }] });
    if (!path) return;
    try {
      const saved = await saveLibraryConversation(conv.id, path);
      setExportMsg(`Guardada en ${saved}`);
    } catch (err) {
      setExportMsg(formatTauriError(err));
    }
  };
  const { ref } = useStickToBottom<HTMLDivElement>(`${messages.length}:${streamingText.length}`);

  useEffect(() => {
    void loadInitial();
    void loadCatalog();
  }, [loadInitial, loadCatalog]);

  const openCitationByTitle = (title: string, ms: number) => {
    const clean = title.trim().toLowerCase();
    const match =
      sessions.find((s) => s.title.toLowerCase() === clean) ?? sessions.find((s) => s.title.toLowerCase().includes(clean));
    if (match) {
      void selectInLibrary(match.id, ms);
      setActiveSection("library");
    }
  };
  const openCitation = (c: RagCitation) => {
    void selectInLibrary(c.sessionId, c.startMs);
    setActiveSection("library");
  };

  const notIndexed = (indexStats?.indexedSessions ?? 0) < (indexStats?.totalSessions ?? 0);
  const hasFilters = Boolean(filters.folderId || filters.tagId || filters.fromDate);

  const active = conversations.find((c) => c.id === activeConversationId) ?? null;

  return (
    <div className="flex min-h-0 flex-1">
      {/* Saved conversations: each keeps its own messages and set of documents. */}
      <aside className="flex w-56 shrink-0 flex-col border-r border-zinc-200 bg-zinc-50/60 dark:border-zinc-800 dark:bg-zinc-950/40">
        <div className="p-2">
          <button type="button" className="btn btn-sm w-full" disabled={busy} onClick={() => void newConversation()}>
            <MessageSquarePlus className="h-3.5 w-3.5" />
            Nueva consulta
          </button>
        </div>
        <ul className="min-h-0 flex-1 overflow-y-auto px-1.5 pb-2" aria-label="Consultas guardadas">
          {conversations.length === 0 && (
            <li className="px-2 py-3 text-[11px] text-zinc-500">Las consultas se guardan solas al hacer la primera pregunta.</li>
          )}
          {conversations.map((c) => {
            const isActive = c.id === activeConversationId;
            return (
              <li key={c.id} className={`group rounded-md ${isActive ? "bg-white shadow-sm dark:bg-zinc-800" : "hover:bg-white/70 dark:hover:bg-zinc-800/60"}`}>
                {renamingId === c.id ? (
                  <input
                    autoFocus
                    className="input h-7 w-full text-xs"
                    value={renameDraft}
                    onChange={(e) => setRenameDraft(e.target.value)}
                    onKeyDown={(e) => {
                      if (e.key === "Enter") {
                        void renameConversation(c.id, renameDraft.trim() || c.title);
                        setRenamingId(null);
                      }
                      if (e.key === "Escape") setRenamingId(null);
                    }}
                    onBlur={() => setRenamingId(null)}
                    aria-label="Nombre de la consulta"
                  />
                ) : (
                  <div className="flex items-center">
                    <button
                      type="button"
                      disabled={busy && !isActive}
                      onClick={() => void openConversation(c.id)}
                      className="min-w-0 flex-1 px-2 py-1.5 text-left"
                      title={c.title}
                    >
                      <span className={`block truncate text-xs ${isActive ? "font-semibold" : ""}`}>{c.title}</span>
                      <span className="block text-[10px] text-zinc-500">
                        {c.messageCount} mensajes{c.filters.folderId || c.filters.tagId || c.filters.fromDate ? " · filtrada" : ""}
                      </span>
                    </button>
                    <div className="hidden shrink-0 pr-1 group-hover:flex group-focus-within:flex">
                      <button
                        type="button"
                        className="icon-btn h-6 w-6"
                        title="Renombrar"
                        onClick={() => {
                          setRenamingId(c.id);
                          setRenameDraft(c.title);
                        }}
                      >
                        <Edit3 className="h-3 w-3" />
                      </button>
                      <button
                        type="button"
                        className={`icon-btn h-6 w-6 ${confirmDelete === c.id ? "text-red-600" : ""}`}
                        title={confirmDelete === c.id ? "Pulsa otra vez para borrar" : "Borrar la consulta"}
                        disabled={busy && isActive}
                        onClick={() => {
                          if (confirmDelete === c.id) {
                            void removeConversation(c.id);
                            setConfirmDelete(null);
                          } else setConfirmDelete(c.id);
                        }}
                        onBlur={() => setConfirmDelete((x) => (x === c.id ? null : x))}
                      >
                        <Trash2 className="h-3 w-3" />
                      </button>
                    </div>
                  </div>
                )}
              </li>
            );
          })}
        </ul>
      </aside>

    <div className="flex min-h-0 min-w-0 flex-1 flex-col">
      <div className="flex shrink-0 flex-wrap items-center gap-2 border-b border-zinc-200 bg-white px-4 py-2 dark:border-zinc-800 dark:bg-zinc-900">
        <select className="input w-auto" value={filters.folderId ?? ""} onChange={(e) => updateFilters({ folderId: e.target.value || null })} aria-label="Carpeta">
          <option value="">Todas las carpetas</option>
          {folders.map((f) => (
            <option key={f.id} value={f.id}>
              {f.name}
            </option>
          ))}
        </select>
        <select className="input w-auto" value={filters.tagId ?? ""} onChange={(e) => updateFilters({ tagId: e.target.value || null })} aria-label="Etiqueta">
          <option value="">Todas las etiquetas</option>
          {tags.map((t) => (
            <option key={t.id} value={t.id}>
              #{t.name}
            </option>
          ))}
        </select>
        <label className="flex items-center gap-1.5 text-xs text-zinc-500">
          Desde
          <input type="date" className="input w-auto" value={filters.fromDate ?? ""} onChange={(e) => updateFilters({ fromDate: e.target.value || null })} />
        </label>
        {hasFilters && (
          <button type="button" className="btn btn-ghost btn-sm" onClick={resetFilters}>
            Quitar filtros
          </button>
        )}
        <label className="ml-auto flex items-center gap-1.5 text-xs text-zinc-600 dark:text-zinc-300">
          <input type="checkbox" className="checkbox" checked={showTimestamps} onChange={(e) => setShowTimestamps(e.target.checked)} />
          Ver marcas de tiempo
        </label>
        <AiModelSelect value={selectedProfileId} onChange={(id) => void selectProfile(id)} />
      </div>

      <div className="flex shrink-0 flex-wrap items-center gap-3 border-b border-zinc-200 px-4 py-2 text-xs dark:border-zinc-800">
        <Database className="h-4 w-4 text-zinc-400" />
        <span className="text-zinc-600 dark:text-zinc-300">
          {indexStats?.indexedSessions ?? 0} de {indexStats?.totalSessions ?? 0} sesiones indexadas
          <span className="text-zinc-400"> ({indexStats?.totalChunks ?? 0} fragmentos{embeddingSettings ? `, ${embeddingSettings.model}` : ""})</span>
        </span>
        {reindexing && reindexProgress && reindexProgress.total > 0 && (
          <span className="flex items-center gap-2 text-accent-700 dark:text-accent-300">
            <Spinner />
            {reindexProgress.current + 1}/{reindexProgress.total}: {reindexProgress.sessionTitle}
          </span>
        )}
        <div className="ml-auto flex items-center gap-1.5">
          <button type="button" className="btn btn-ghost btn-sm" onClick={() => setShowSettings((v) => !v)}>
            <Settings2 className="h-3.5 w-3.5" />
            Motor
          </button>
          <button
            type="button"
            className={`btn btn-sm ${notIndexed ? "btn-primary" : ""}`}
            disabled={reindexing}
            onClick={() => void reindexAllAction(false)}
            title="Prepara las sesiones para la búsqueda por significado"
          >
            {reindexing ? <Spinner /> : <RefreshCw className="h-3.5 w-3.5" />}
            {reindexing ? "Indexando…" : notIndexed ? "Indexar biblioteca" : "Reindexar"}
          </button>
          <button type="button" className="icon-btn" title="Copiar la consulta (Markdown)" disabled={!active || messages.length === 0} onClick={() => void copyConversation()}>
            {copied ? <Check className="h-3.5 w-3.5 text-emerald-600" /> : <Copy className="h-3.5 w-3.5" />}
          </button>
          <button type="button" className="icon-btn" title="Guardar la consulta como archivo" disabled={!active || messages.length === 0} onClick={() => void saveConversation()}>
            <Download className="h-3.5 w-3.5" />
          </button>
          <button type="button" className="icon-btn" title="Vaciar esta consulta" disabled={messages.length === 0 || busy} onClick={() => void clearGlobalHistory()}>
            <X className="h-3.5 w-3.5" />
          </button>
        </div>
      </div>

      {showSettings && <EmbeddingSettings onClose={() => setShowSettings(false)} />}

      {(notice || error || exportMsg) && (
        <div className="shrink-0 px-4 pt-2">
          <StoreMessages
            notice={notice ?? exportMsg}
            error={error}
            onClear={() => {
              clearMessages();
              setExportMsg(null);
            }}
          />
        </div>
      )}

      <div ref={ref} className="min-h-0 flex-1 overflow-y-auto">
        <div className="mx-auto max-w-3xl space-y-3 p-4">
          {messages.length === 0 && !activeRequestId ? (
            <EmptyState icon={Database} title="Pregunta a todas tus sesiones a la vez">
              «¿Qué decidimos sobre el presupuesto del cuarto trimestre?» La respuesta cita la sesión y el minuto exacto; pulsa la cita para abrirla.
              {notIndexed && " Antes, indexa la biblioteca."}
            </EmptyState>
          ) : (
            <>
              {messages.map((m) =>
                m.role === "user" ? (
                  <div key={m.id} className="ml-16 rounded-lg bg-accent-600 px-3 py-2 text-[13px] whitespace-pre-wrap text-white">
                    {m.content}
                  </div>
                ) : (
                  <div key={m.id} className="rounded-lg border border-zinc-200 bg-white px-3.5 py-2.5 dark:border-zinc-800 dark:bg-zinc-900">
                    <MarkdownRenderer content={m.content} onNavigateCitation={openCitationByTitle} hideTimestamps={!showTimestamps} />
                    {m.citations.length > 0 && (
                      <div className="mt-2.5 flex flex-wrap gap-1 border-t border-zinc-100 pt-2 dark:border-zinc-800">
                        <span className="mr-1 text-[11px] text-zinc-500">Fuentes:</span>
                        {m.citations.map((c, i) => (
                          <button
                            key={`${c.sessionId}-${c.startMs}-${i}`}
                            type="button"
                            onClick={() => openCitation(c)}
                            title={c.excerpt}
                            className="chip bg-zinc-100 text-zinc-700 hover:bg-accent-100 hover:text-accent-800 dark:bg-zinc-800 dark:text-zinc-300 dark:hover:bg-accent-950"
                          >
                            {c.citationTag}
                          </button>
                        ))}
                      </div>
                    )}
                  </div>
                )
              )}
              {activeRequestId && (
                <div className="rounded-lg border border-accent-200 bg-white px-3.5 py-2.5 dark:border-accent-900 dark:bg-zinc-900">
                  {streamingText ? (
                    <MarkdownRenderer content={streamingText} onNavigateCitation={openCitationByTitle} hideTimestamps={!showTimestamps} />
                  ) : (
                    <p className="flex items-center gap-2 text-xs text-zinc-500">
                      <Spinner /> Buscando en tus sesiones…
                    </p>
                  )}
                </div>
              )}
            </>
          )}
        </div>
      </div>

      <div className="mx-auto w-full max-w-3xl">
        <ChatComposer
          disabled={!selectedProfileId}
          busy={Boolean(activeRequestId)}
          placeholder="Pregunta sobre cualquier tema de tus reuniones"
          onSend={(q) => void sendGlobalQuestion(selectedProfileId, q)}
          onStop={() => void stopGlobalStream()}
        />
      </div>
    </div>
    </div>
  );
}
