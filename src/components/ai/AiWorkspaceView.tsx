import { useCallback, useEffect, useRef, useState } from "react";
import { save } from "@tauri-apps/plugin-dialog";
import {
  AlertTriangle,
  Bot,
  Check,
  ChevronDown,
  Copy,
  Database,
  Download,
  FileText,
  Languages,
  Search,
  Library,
  PlugZap,
  Send,
  Sparkles,
  Square,
  Trash2,
  Wand2,
} from "lucide-react";
import { useAiStore } from "../../stores/useAiStore";
import { useAppStore } from "../../stores/useAppStore";
import { useLibraryStore } from "../../stores/useLibraryStore";
import { exportAiOutput, formatTauriError } from "../../lib/tauri";
import { formatDateTime, LANGUAGE_OPTIONS } from "../../lib/format";
import { LOCAL_PROFILE_ID } from "../../types";
import type { ExportFormat } from "../../types";
import { useClickOutside } from "../library/SessionDetailPane";
import { FindInPane } from "../ui/FindInPane";
import { EmptyState, Field, Spinner, StoreMessages, TabBar, ViewHeader, useStickToBottom } from "../ui/primitives";
import { GlobalRagPanel } from "./GlobalRagPanel";
import { MarkdownRenderer } from "./MarkdownRenderer";
import { ChatExportMenu, CopyMessageButton } from "./ChatExport";
import { PromptTemplatesPanel } from "./PromptTemplatesPanel";

type AiTab = "session" | "global" | "templates";

export function ChatComposer({
  disabled,
  busy,
  placeholder,
  onSend,
  onStop,
}: {
  disabled: boolean;
  busy: boolean;
  placeholder: string;
  onSend: (text: string) => void;
  onStop: () => void;
}) {
  const [text, setText] = useState("");
  const send = () => {
    const t = text.trim();
    if (!t || disabled || busy) return;
    setText("");
    onSend(t);
  };
  return (
    <div className="flex shrink-0 items-end gap-2 border-t border-zinc-200 p-2.5 dark:border-zinc-800">
      <textarea
        rows={Math.min(5, Math.max(1, text.split("\n").length))}
        value={text}
        disabled={disabled}
        onChange={(e) => setText(e.target.value)}
        onKeyDown={(e) => {
          if (e.key === "Enter" && !e.shiftKey) {
            e.preventDefault();
            send();
          }
        }}
        placeholder={placeholder}
        className="input min-h-8 flex-1 resize-none"
      />
      {busy ? (
        <button type="button" className="btn btn-danger" onClick={onStop}>
          <Square className="h-3 w-3 fill-current" />
          Detener
        </button>
      ) : (
        <button type="button" className="btn btn-primary" disabled={disabled || !text.trim()} onClick={send}>
          <Send className="h-3.5 w-3.5" />
          Enviar
        </button>
      )}
    </div>
  );
}

/** Session picker with quick search and folder/tag filters. */
function SessionPicker({ disabled }: { disabled: boolean }) {
  const sessions = useLibraryStore((s) => s.sessions);
  const folders = useLibraryStore((s) => s.folders);
  const tags = useLibraryStore((s) => s.tags);
  const { selectedSessionId, selectSession } = useAiStore();
  const [open, setOpen] = useState(false);
  const [q, setQ] = useState("");
  const [folderId, setFolderId] = useState("");
  const [tagId, setTagId] = useState("");
  const ref = useRef<HTMLDivElement | null>(null);
  const close = useCallback(() => setOpen(false), []);
  useClickOutside(ref, close, open);
  const current = sessions.find((s) => s.id === selectedSessionId);
  const filtered = sessions.filter(
    (s) =>
      (!q.trim() || s.title.toLowerCase().includes(q.trim().toLowerCase())) &&
      (!folderId || (folderId === "__none" ? !s.folderId : s.folderId === folderId)) &&
      (!tagId || s.tags.some((t) => t.id === tagId))
  );
  return (
    <div ref={ref} className="relative min-w-56 flex-1 sm:max-w-md">
      <button
        type="button"
        disabled={disabled}
        onClick={() => setOpen((v) => !v)}
        className="input flex items-center gap-2 text-left disabled:opacity-60"
        aria-expanded={open}
      >
        <FileText className="h-3.5 w-3.5 shrink-0 text-zinc-400" />
        <span className="min-w-0 flex-1 truncate">{current?.title ?? "Elige una sesión"}</span>
        {current && <span className="shrink-0 text-[11px] text-zinc-400">{formatDateTime(current.startedAt)}</span>}
        <ChevronDown className="h-3.5 w-3.5 shrink-0 opacity-60" />
      </button>
      {open && (
        <div className="absolute left-0 z-40 mt-1 w-[min(32rem,90vw)] overflow-hidden rounded-md border border-zinc-200 bg-white shadow-lg dark:border-zinc-700 dark:bg-zinc-900">
          <div className="space-y-1.5 border-b border-zinc-200 p-2 dark:border-zinc-800">
            <div className="relative">
              <Search className="pointer-events-none absolute top-2 left-2.5 h-3.5 w-3.5 text-zinc-400" />
              <input autoFocus className="input pl-8" value={q} onChange={(e) => setQ(e.target.value)} placeholder="Buscar por nombre" />
            </div>
            <div className="flex gap-1.5">
              <select className="input h-7 text-xs" value={folderId} onChange={(e) => setFolderId(e.target.value)} aria-label="Carpeta">
                <option value="">Todas las carpetas</option>
                <option value="__none">Sin carpeta</option>
                {folders.map((f) => (
                  <option key={f.id} value={f.id}>
                    {f.name}
                  </option>
                ))}
              </select>
              <select className="input h-7 text-xs" value={tagId} onChange={(e) => setTagId(e.target.value)} aria-label="Etiqueta">
                <option value="">Todas las etiquetas</option>
                {tags.map((t) => (
                  <option key={t.id} value={t.id}>
                    #{t.name}
                  </option>
                ))}
              </select>
            </div>
          </div>
          <div className="max-h-80 overflow-y-auto py-1">
            {filtered.length === 0 && <p className="px-3 py-4 text-center text-xs text-zinc-500">Ninguna sesión coincide.</p>}
            {filtered.map((s) => (
              <button
                key={s.id}
                type="button"
                onClick={() => {
                  void selectSession(s.id);
                  setOpen(false);
                }}
                className={`flex w-full items-center gap-2 px-3 py-1.5 text-left hover:bg-zinc-100 dark:hover:bg-zinc-800 ${
                  s.id === selectedSessionId ? "bg-accent-50 dark:bg-accent-950/50" : ""
                }`}
              >
                <span className="min-w-0 flex-1 truncate text-[13px]">{s.title}</span>
                {s.segmentCount === 0 && <span className="chip bg-amber-100 text-amber-800 dark:bg-amber-950 dark:text-amber-300">sin texto</span>}
                <span className="shrink-0 text-[11px] text-zinc-400">{formatDateTime(s.startedAt)}</span>
              </button>
            ))}
          </div>
        </div>
      )}
    </div>
  );
}

/** AI model selector that also leads to the place where models are configured. */
export function AiModelSelect({ disabled, value, onChange }: { disabled?: boolean; value: string | null; onChange: (id: string) => void }) {
  const profiles = useAiStore((s) => s.profiles);
  const openModels = useAppStore((s) => s.openModels);
  return (
    <select
      className="input w-auto max-w-64"
      value={value ?? ""}
      disabled={disabled}
      onChange={(e) => {
        if (e.target.value === "__configure") openModels("assistant");
        else onChange(e.target.value);
      }}
      aria-label="Modelo de IA"
    >
      {profiles.map((p) => (
        <option key={p.id} value={p.id}>
          {p.name}
          {p.id === LOCAL_PROFILE_ID ? "" : ` (${p.model || "sin modelo"})`}
        </option>
      ))}
      <option value="__configure">Añadir o configurar modelos…</option>
    </select>
  );
}

function OptionToggles() {
  const { contextOptions, setContextOptions, showTimestamps, setShowTimestamps } = useAiStore();
  return (
    <div className="flex items-center gap-3 text-xs text-zinc-600 dark:text-zinc-300">
      <label className="flex items-center gap-1.5" title="Tener en cuenta las notas que tomaste">
        <input type="checkbox" className="checkbox" checked={contextOptions.includeNotes} onChange={(e) => setContextOptions({ includeNotes: e.target.checked })} />
        Mis notas
      </label>
      <label className="flex items-center gap-1.5" title="Mostrar u ocultar las referencias [HH:MM:SS]. El documento las conserva siempre.">
        <input type="checkbox" className="checkbox" checked={showTimestamps} onChange={(e) => setShowTimestamps(e.target.checked)} />
        Ver marcas de tiempo
      </label>
    </div>
  );
}

const DOC_FORMATS: { id: ExportFormat; label: string; ext: string }[] = [
  { id: "markdown", label: "Markdown (.md)", ext: "md" },
  { id: "txt", label: "Texto (.txt)", ext: "txt" },
  { id: "json", label: "JSON (.json)", ext: "json" },
];

function DocumentExportMenu({ outputId, title }: { outputId: string; title: string }) {
  const [open, setOpen] = useState(false);
  const showTimestamps = useAiStore((s) => s.showTimestamps);
  const [withTs, setWithTs] = useState(showTimestamps);
  useEffect(() => setWithTs(showTimestamps), [showTimestamps]);
  const [msg, setMsg] = useState<string | null>(null);
  const ref = useRef<HTMLDivElement | null>(null);
  const close = useCallback(() => setOpen(false), []);
  useClickOutside(ref, close, open);

  const run = async (fmt: (typeof DOC_FORMATS)[number], mode: "save" | "copy") => {
    setOpen(false);
    try {
      if (mode === "copy") {
        const out = await exportAiOutput({ outputId, format: fmt.id, includeTimestamps: withTs });
        await navigator.clipboard.writeText(out.content);
        setMsg("Copiado");
      } else {
        const path = await save({
          title: "Guardar documento",
          defaultPath: `${title.replace(/[\\/:*?"<>|]+/g, " ").trim() || "documento"}.${fmt.ext}`,
          filters: [{ name: fmt.label, extensions: [fmt.ext] }],
        });
        if (!path) return;
        await exportAiOutput({ outputId, format: fmt.id, includeTimestamps: withTs, outputPath: path });
        setMsg("Guardado");
      }
    } catch (err) {
      setMsg(formatTauriError(err));
    }
    setTimeout(() => setMsg(null), 2500);
  };

  return (
    <div ref={ref} className="relative">
      <button type="button" className="btn btn-ghost btn-sm" onClick={() => setOpen((v) => !v)}>
        <Download className="h-3.5 w-3.5" />
        {msg ?? "Exportar"}
      </button>
      {open && (
        <div className="absolute right-0 z-30 mt-1 w-60 overflow-hidden rounded-md border border-zinc-200 bg-white py-1.5 shadow-lg dark:border-zinc-700 dark:bg-zinc-900">
          <label className="flex items-center gap-2 px-3 py-1 text-[13px]">
            <input type="checkbox" className="checkbox" checked={withTs} onChange={(e) => setWithTs(e.target.checked)} />
            Incluir marcas de tiempo
          </label>
          <div className="my-1 h-px bg-zinc-200 dark:bg-zinc-800" />
          {DOC_FORMATS.map((f) => (
            <div key={f.id} className="flex items-center gap-1 px-1">
              <button type="button" className="flex-1 rounded px-2 py-1.5 text-left text-[13px] hover:bg-zinc-100 dark:hover:bg-zinc-800" onClick={() => void run(f, "save")}>
                {f.label}
              </button>
              <button type="button" className="icon-btn" title="Copiar" onClick={() => void run(f, "copy")}>
                <Copy className="h-3.5 w-3.5" />
              </button>
            </div>
          ))}
        </div>
      )}
    </div>
  );
}

function TranslateButton({ disabled }: { disabled: boolean }) {
  const translateSessionAction = useAiStore((s) => s.translateSessionAction);
  const [open, setOpen] = useState(false);
  const [lang, setLang] = useState("en");
  const ref = useRef<HTMLDivElement | null>(null);
  const close = useCallback(() => setOpen(false), []);
  useClickOutside(ref, close, open);
  return (
    <div ref={ref} className="relative">
      <button type="button" className="btn btn-sm" disabled={disabled} onClick={() => setOpen((v) => !v)} title="Guardar una traducción de toda la sesión">
        <Languages className="h-3 w-3 text-accent-600 dark:text-accent-400" />
        Traducir…
      </button>
      {open && (
        <div className="absolute left-0 z-30 mt-1 w-64 space-y-2 rounded-md border border-zinc-200 bg-white p-3 shadow-lg dark:border-zinc-700 dark:bg-zinc-900">
          <Field label="Traducir toda la sesión al">
            <select className="input" value={lang} onChange={(e) => setLang(e.target.value)}>
              {LANGUAGE_OPTIONS.filter((l) => l.code !== "auto").map((l) => (
                <option key={l.code} value={l.code}>
                  {l.label}
                </option>
              ))}
            </select>
          </Field>
          <p className="text-[11px] text-zinc-500">
            Se traduce línea a línea con las mismas marcas de tiempo, y se guarda como un documento más. La transcripción original no cambia.
          </p>
          <button
            type="button"
            className="btn btn-primary btn-sm w-full"
            onClick={() => {
              setOpen(false);
              void translateSessionAction(lang);
            }}
          >
            Traducir
          </button>
        </div>
      )}
    </div>
  );
}

function SessionAssistant() {
  const setActiveSection = useAppStore((s) => s.setActiveSection);
  const sessions = useLibraryStore((s) => s.sessions);
  const selectInLibrary = useLibraryStore((s) => s.selectSession);
  const {
    templates,
    selectedSessionId,
    selectedProfileId,
    sessionAiState,
    activeRequestId,
    activeStreamKind,
    activeTemplateTitle,
    streamingText,
    activeOutputId,
    selectProfile,
    setActiveOutputId,
    sendChatMessage,
    executeTemplate,
    stopActiveStream,
    deleteOutputAction,
    clearChatAction,
    showTimestamps,
  } = useAiStore();
  const [copied, setCopied] = useState<string | null>(null);
  const docRef = useRef<HTMLDivElement | null>(null);

  const busy = Boolean(activeRequestId);
  const streamingChat = busy && activeStreamKind === "chat";
  const streamingTemplate = busy && activeStreamKind === "template";
  const activeOutput =
    sessionAiState?.outputs.find((o) => o.id === activeOutputId) ?? sessionAiState?.outputs[0] ?? null;
  const chat = sessionAiState?.chatMessages ?? [];
  const { ref: chatRef } = useStickToBottom<HTMLDivElement>(`${chat.length}:${streamingChat ? streamingText.length : 0}`);
  const current = sessions.find((s) => s.id === selectedSessionId);
  const noText = current ? current.segmentCount === 0 : false;

  const jump = (ms: number) => {
    if (!selectedSessionId) return;
    void selectInLibrary(selectedSessionId, ms);
    setActiveSection("library");
  };

  const copy = async (id: string, text: string) => {
    try {
      await navigator.clipboard.writeText(text);
    } catch {
      return; // the clipboard can be locked by another app: just do not claim "copied"
    }
    setCopied(id);
    setTimeout(() => setCopied(null), 1500);
  };

  if (sessions.length === 0) {
    return (
      <EmptyState icon={FileText} title="Todavía no hay sesiones" className="flex-1">
        Graba o importa una conversación y vuelve aquí para resumirla o hacerle preguntas.
      </EmptyState>
    );
  }

  return (
    <div className="flex min-h-0 flex-1 flex-col">
      {/* Context bar */}
      <div className="flex shrink-0 flex-wrap items-center gap-2 border-b border-zinc-200 bg-white px-4 py-2 dark:border-zinc-800 dark:bg-zinc-900">
        <SessionPicker disabled={busy} />
        {selectedSessionId && (
          <button
            type="button"
            className="btn btn-sm"
            title="Abrir esta misma sesión en la Biblioteca (transcripción, audio y notas)"
            onClick={() => {
              void selectInLibrary(selectedSessionId);
              setActiveSection("library");
            }}
          >
            <Library className="h-3.5 w-3.5" />
            Ver transcripción
          </button>
        )}
        <AiModelSelect disabled={busy} value={selectedProfileId} onChange={(id) => void selectProfile(id)} />
        <OptionToggles />
        {sessionAiState && (
          <span
            className={`ml-auto inline-flex items-center gap-1 text-xs ${
              sessionAiState.contextInfo.exceedsWindow ? "text-amber-700 dark:text-amber-400" : "text-zinc-500"
            }`}
            title="Tamaño aproximado de la transcripción frente a la ventana de contexto del modelo"
          >
            {sessionAiState.contextInfo.exceedsWindow && <AlertTriangle className="h-3.5 w-3.5" />}
            ~{sessionAiState.contextInfo.estimatedTokens.toLocaleString("es-ES")} de{" "}
            {sessionAiState.contextInfo.budgetTokens.toLocaleString("es-ES")} tokens
            {sessionAiState.contextInfo.exceedsWindow && " (se recortará)"}
          </span>
        )}
      </div>

      <div className="grid min-h-0 flex-1 grid-cols-1 gap-3 p-3 lg:grid-cols-[minmax(0,1.15fr)_minmax(0,1fr)]">
        {/* Documents */}
        <section className="panel flex min-h-0 flex-col overflow-hidden">
          <div className="panel-header">
            <span className="panel-title">
              <Wand2 className="h-4 w-4 text-zinc-400" />
              Documentos
            </span>
            {streamingTemplate && (
              <button type="button" className="btn btn-danger btn-sm" onClick={() => void stopActiveStream()}>
                <Square className="h-3 w-3 fill-current" />
                Detener
              </button>
            )}
          </div>
          <div className="flex shrink-0 flex-wrap gap-1.5 border-b border-zinc-200 px-3 py-2 dark:border-zinc-800">
            {noText && <p className="w-full text-xs text-amber-700 dark:text-amber-400">Esta sesión aún no tiene texto. Transcríbela desde la Biblioteca.</p>}
            {templates.map((tpl) => (
              <button
                key={tpl.id}
                type="button"
                disabled={!selectedSessionId || busy || noText}
                onClick={() => void executeTemplate(tpl)}
                title={tpl.description}
                className="btn btn-sm"
              >
                <Sparkles className="h-3 w-3 text-accent-600 dark:text-accent-400" />
                {tpl.name}
              </button>
            ))}
            <TranslateButton disabled={!selectedSessionId || busy || noText} />
          </div>

          {sessionAiState && sessionAiState.outputs.length > 0 && !streamingTemplate && (
            <div className="flex shrink-0 gap-1 overflow-x-auto border-b border-zinc-200 px-3 py-1.5 dark:border-zinc-800">
              {sessionAiState.outputs.map((o) => (
                <button
                  key={o.id}
                  type="button"
                  onClick={() => setActiveOutputId(o.id)}
                  className={`h-6 shrink-0 rounded px-2 text-xs font-medium ${
                    activeOutput?.id === o.id
                      ? "bg-zinc-900 text-white dark:bg-zinc-100 dark:text-zinc-900"
                      : "text-zinc-600 hover:bg-zinc-100 dark:text-zinc-400 dark:hover:bg-zinc-800"
                  }`}
                >
                  {o.title}
                </button>
              ))}
            </div>
          )}

          {activeOutput && !streamingTemplate && (
            <div className="flex shrink-0 flex-wrap items-center gap-2 border-b border-zinc-200 px-3 py-1.5 text-[11px] text-zinc-500 dark:border-zinc-800">
              <span className="min-w-0 truncate">Generado con {activeOutput.modelUsed}</span>
              <span className="ml-auto" />
              <FindInPane
                className="w-52"
                targetRef={docRef}
                contentKey={`${activeOutput.id}:${showTimestamps}`}
                placeholder="Buscar en el documento"
              />
              <DocumentExportMenu outputId={activeOutput.id} title={activeOutput.title} />
              <button type="button" className="btn btn-ghost btn-sm" onClick={() => void copy(activeOutput.id, activeOutput.content)}>
                {copied === activeOutput.id ? <Check className="h-3.5 w-3.5 text-emerald-600" /> : <Copy className="h-3.5 w-3.5" />}
                Copiar
              </button>
              <button type="button" className="icon-btn hover:text-red-600" title="Eliminar documento" onClick={() => void deleteOutputAction(activeOutput.id)}>
                <Trash2 className="h-3.5 w-3.5" />
              </button>
            </div>
          )}

          <div ref={docRef} className="min-h-0 flex-1 overflow-y-auto p-4">
            {streamingTemplate ? (
              <>
                <p className="mb-3 flex items-center gap-2 text-xs font-medium text-accent-700 dark:text-accent-300">
                  <Spinner /> Generando «{activeTemplateTitle}»…
                </p>
                <MarkdownRenderer content={streamingText || "…"} onSeekTimestampMs={jump} hideTimestamps={!showTimestamps} />
              </>
            ) : activeOutput ? (
              <>
                <MarkdownRenderer content={activeOutput.content} onSeekTimestampMs={jump} hideTimestamps={!showTimestamps} />
              </>
            ) : (
              <EmptyState icon={Wand2} title="Genera un documento con un clic">
                Elige una plantilla de arriba: acta, resumen, tareas… Las marcas de tiempo del resultado te llevan al momento exacto de la grabación.
              </EmptyState>
            )}
          </div>
        </section>

        {/* Chat */}
        <section className="panel flex min-h-0 flex-col overflow-hidden">
          <div className="panel-header">
            <span className="panel-title">
              <Bot className="h-4 w-4 text-zinc-400" />
              Preguntar sobre esta sesión
            </span>
            <div className="flex items-center gap-1">
              {chat.length > 0 && (
                <FindInPane
                  className="w-44"
                  targetRef={chatRef}
                  contentKey={`${chat.length}:${chat[chat.length - 1]?.id ?? ""}`}
                  paused={streamingChat}
                  placeholder="Buscar en el chat"
                />
              )}
              <ChatExportMenu
                title={`Preguntas sobre «${sessionAiState?.sessionTitle ?? "la sesión"}»`}
                disabled={chat.length === 0}
                lines={chat.map((m) => ({ role: m.role, content: m.content, createdAt: m.createdAt }))}
              />
              <button type="button" className="btn btn-ghost btn-sm" disabled={chat.length === 0 || busy} onClick={() => void clearChatAction()}>
                <Trash2 className="h-3.5 w-3.5" />
                Borrar chat
              </button>
            </div>
          </div>
          <div ref={chatRef} className="min-h-0 flex-1 space-y-3 overflow-y-auto p-3">
            {chat.length === 0 && !streamingChat ? (
              <EmptyState icon={Bot} title="Haz una pregunta">
                «¿Qué se decidió sobre el presupuesto?», «¿Quién se encarga de la migración?»…
              </EmptyState>
            ) : (
              <>
                {chat.map((m) =>
                  m.role === "user" ? (
                    <div key={m.id} className="ml-10 rounded-lg bg-accent-600 px-3 py-2 text-[13px] whitespace-pre-wrap text-white">
                      {m.content}
                    </div>
                  ) : (
                    <div key={m.id} className="relative mr-4 rounded-lg border border-zinc-200 px-3 py-2 dark:border-zinc-800">
                      <div className="absolute top-1 right-1">
                        <CopyMessageButton content={m.content} />
                      </div>
                      <MarkdownRenderer content={m.content} onSeekTimestampMs={jump} hideTimestamps={!showTimestamps} />
                    </div>
                  )
                )}
                {streamingChat && (
                  <div className="mr-4 rounded-lg border border-accent-200 px-3 py-2 dark:border-accent-900">
                    {streamingText ? (
                      <MarkdownRenderer content={streamingText} onSeekTimestampMs={jump} hideTimestamps={!showTimestamps} />
                    ) : (
                      <p className="flex items-center gap-2 text-xs text-zinc-500">
                        <Spinner /> Pensando…
                      </p>
                    )}
                  </div>
                )}
              </>
            )}
          </div>
          <ChatComposer
            disabled={!selectedSessionId || !selectedProfileId || noText || (busy && !streamingChat)}
            busy={streamingChat}
            placeholder="Escribe tu pregunta (Mayús + Intro para salto de línea)"
            onSend={(t) => void sendChatMessage(t)}
            onStop={() => void stopActiveStream()}
          />
        </section>
      </div>
    </div>
  );
}

export function AiWorkspaceView() {
  const [tab, setTab] = useState<AiTab>("session");
  const refreshLibrary = useLibraryStore((s) => s.refreshList);
  const sessions = useLibraryStore((s) => s.sessions);
  const librarySelected = useLibraryStore((s) => s.selectedSessionId);
  const openModels = useAppStore((s) => s.openModels);
  const { profiles, templates, selectedSessionId, focusedSessionId, loadInitial, notice, error, clearMessages } = useAiStore();

  useEffect(() => {
    void refreshLibrary();
    // Coming from a session in the Library: open exactly that one.
    const focus = useAiStore.getState().focusedSessionId;
    if (focus) {
      setTab("session");
      useAiStore.getState().setFocusedSession(null);
    }
    // Otherwise follow the session the user has open in the Library, so moving
    // between both views always shows the same session.
    const fromLibrary = useAppStore.getState().previousSection === "library";
    void loadInitial(focus ?? (fromLibrary ? librarySelected : null) ?? selectedSessionId ?? librarySelected ?? null);
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [focusedSessionId]);

  // Pick the newest session once the list arrives if nothing is selected yet.
  useEffect(() => {
    if (!selectedSessionId && sessions[0]) {
      void useAiStore.getState().selectSession(librarySelected ?? sessions[0].id);
    }
  }, [sessions, selectedSessionId, librarySelected]);

  const noProfile = profiles.length === 0;

  return (
    <div className="flex min-h-0 flex-1 flex-col">
      <ViewHeader
        title="Asistente IA"
        description="Resume, extrae tareas, traduce o pregunta a tus transcripciones."
        actions={
          <button type="button" className="btn btn-sm" onClick={() => openModels("assistant")}>
            <PlugZap className="h-3.5 w-3.5" />
            Configurar modelos
          </button>
        }
        tabs={
          <TabBar
            value={tab}
            onChange={setTab}
            tabs={[
              { value: "session", label: "Una sesión", icon: FileText },
              { value: "global", label: "Toda la biblioteca", icon: Database },
              { value: "templates", label: "Plantillas", icon: Wand2, badge: templates.length },
            ]}
          />
        }
      />
      {(notice || error) && (
        <div className="shrink-0 px-3 pt-3">
          <StoreMessages notice={notice} error={error} onClear={clearMessages} />
        </div>
      )}
      {noProfile ? (
        <EmptyState
          icon={PlugZap}
          title="Elige un modelo de IA"
          className="flex-1"
          action={
            <button type="button" className="btn btn-primary" onClick={() => openModels("assistant")}>
              Ir a Modelos
            </button>
          }
        >
          Descarga uno para usarlo sin internet en este equipo, o conecta Ollama, LM Studio o un proveedor en la nube.
        </EmptyState>
      ) : tab === "session" ? (
        <SessionAssistant />
      ) : tab === "global" ? (
        <GlobalRagPanel />
      ) : (
        <div className="min-h-0 flex-1 overflow-y-auto p-3">
          <PromptTemplatesPanel />
        </div>
      )}
    </div>
  );
}
