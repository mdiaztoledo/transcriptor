import { useState } from "react";
import { Plus, RotateCcw, Save, Trash2 } from "lucide-react";
import { useAiStore } from "../../stores/useAiStore";
import type { PromptTemplateRecord } from "../../types";

export function PromptTemplatesPanel() {
  const {
    templates,
    profiles,
    saveTemplateAction,
    deleteTemplateAction,
    resetTemplatesAction,
  } = useAiStore();

  const [editingId, setEditingId] = useState<string | null>(null);
  const [name, setName] = useState("");
  const [description, setDescription] = useState("");
  const [systemPrompt, setSystemPrompt] = useState("");
  const [userPrompt, setUserPrompt] = useState("");
  const [preferredProfileId, setPreferredProfileId] = useState<string | null>(
    null
  );

  const loadTemplate = (tpl: PromptTemplateRecord) => {
    setEditingId(tpl.id);
    setName(tpl.name);
    setDescription(tpl.description);
    setSystemPrompt(tpl.systemPrompt);
    setUserPrompt(tpl.userPrompt);
    setPreferredProfileId(tpl.preferredProfileId);
  };

  const startNewTemplate = () => {
    setEditingId(null);
    setName("Nueva plantilla personalizada");
    setDescription("");
    setSystemPrompt(
      "Eres un analista experto en español. Responde en Markdown claro citando [HH:MM:SS]."
    );
    setUserPrompt(
      "Analiza la sesión «{{session_title}}»:\n\nNotas:\n{{notes}}\n\nTranscripción:\n{{transcript}}"
    );
    setPreferredProfileId(null);
  };

  return (
    <div className="grid gap-4 lg:grid-cols-12">
      {/* Templates list */}
      <div className="space-y-3 rounded-lg border border-zinc-200 bg-white p-4 lg:col-span-4 dark:border-zinc-800 dark:bg-zinc-900">
        <div className="flex flex-wrap items-center justify-between gap-2">
          <h3 className="text-sm font-semibold">Plantillas disponibles</h3>
          <div className="flex items-center gap-1.5">
            <button
              type="button"
              onClick={() => void resetTemplatesAction()}
              title="Restaurar plantillas incluidas de serie"
              className="inline-flex items-center gap-1 rounded-lg border border-zinc-200 px-2 py-1 text-[11px] font-medium text-zinc-600 hover:bg-zinc-100 dark:border-zinc-700 dark:text-zinc-300 dark:hover:bg-zinc-800"
            >
              <RotateCcw className="h-3 w-3" />
              Restaurar
            </button>
            <button
              type="button"
              onClick={startNewTemplate}
              className="inline-flex items-center gap-1 rounded-lg bg-accent-600 px-2.5 py-1 text-xs font-semibold text-white hover:bg-accent-700"
            >
              <Plus className="h-3.5 w-3.5" />
              Nueva
            </button>
          </div>
        </div>

        <div className="space-y-2">
          {templates.map((tpl) => (
            <div
              key={tpl.id}
              onClick={() => loadTemplate(tpl)}
              className={`cursor-pointer rounded-md border p-3 text-xs transition ${
                editingId === tpl.id
                  ? "border-accent-500 bg-accent-50/70 dark:border-accent-600 dark:bg-accent-950/40"
                  : "border-zinc-200 bg-zinc-50/70 hover:bg-zinc-100 dark:border-zinc-800 dark:bg-zinc-950/60 dark:hover:bg-zinc-800/70"
              }`}
            >
              <div className="flex items-center justify-between gap-2">
                <span className="font-semibold text-zinc-900 dark:text-zinc-100">
                  {tpl.name}
                </span>
                <div className="flex items-center gap-1">
                  {tpl.isBuiltin ? (
                    <span className="rounded bg-zinc-200 px-1.5 py-0.5 text-[10px] font-medium text-zinc-600 dark:bg-zinc-800 dark:text-zinc-300">
                      De serie
                    </span>
                  ) : (
                    <button
                      type="button"
                      onClick={(e) => {
                        e.stopPropagation();
                        void deleteTemplateAction(tpl.id).then(() => {
                          if (editingId === tpl.id) startNewTemplate();
                        });
                      }}
                      className="rounded p-1 text-rose-500 hover:bg-rose-100 dark:hover:bg-rose-950"
                      title="Eliminar plantilla"
                    >
                      <Trash2 className="h-3 w-3" />
                    </button>
                  )}
                </div>
              </div>
              {tpl.description && (
                <p className="mt-1 line-clamp-2 text-[11px] text-zinc-500 dark:text-zinc-400">
                  {tpl.description}
                </p>
              )}
            </div>
          ))}
        </div>
      </div>

      {/* Template editor */}
      <div className="space-y-3 rounded-lg border border-zinc-200 bg-white p-5 lg:col-span-8 dark:border-zinc-800 dark:bg-zinc-900">
        <div className="flex flex-wrap items-center justify-between gap-2">
          <h3 className="text-sm font-semibold">
            {editingId ? "Editar plantilla de prompt" : "Crear plantilla"}
          </h3>
          <span className="font-mono text-[11px] text-zinc-500 dark:text-zinc-400">
            Variables: {"{{session_title}}"} · {"{{notes}}"} · {"{{transcript}}"}
          </span>
        </div>

        <div className="grid gap-3 md:grid-cols-2">
          <div>
            <label className="block text-xs font-medium text-zinc-700 dark:text-zinc-300">
              Nombre
            </label>
            <input
              type="text"
              value={name}
              onChange={(e) => setName(e.target.value)}
              className="mt-1 w-full rounded-md border border-zinc-200 bg-zinc-50 px-3 py-2 text-xs outline-none focus:border-accent-500 dark:border-zinc-700 dark:bg-zinc-950"
            />
          </div>

          <div>
            <label className="block text-xs font-medium text-zinc-700 dark:text-zinc-300">
              Perfil de IA preferido (opcional)
            </label>
            <select
              value={preferredProfileId ?? ""}
              onChange={(e) => setPreferredProfileId(e.target.value || null)}
              className="mt-1 w-full rounded-md border border-zinc-200 bg-zinc-50 px-3 py-2 text-xs outline-none focus:border-accent-500 dark:border-zinc-700 dark:bg-zinc-950"
            >
              <option value="">Usar perfil seleccionado en el chat</option>
              {profiles.map((p) => (
                <option key={p.id} value={p.id}>
                  {p.name} ({p.model})
                </option>
              ))}
            </select>
          </div>
        </div>

        <div>
          <label className="block text-xs font-medium text-zinc-700 dark:text-zinc-300">
            Descripción breve
          </label>
          <input
            type="text"
            value={description}
            onChange={(e) => setDescription(e.target.value)}
            className="mt-1 w-full rounded-md border border-zinc-200 bg-zinc-50 px-3 py-2 text-xs outline-none focus:border-accent-500 dark:border-zinc-700 dark:bg-zinc-950"
          />
        </div>

        <div>
          <label className="block text-xs font-medium text-zinc-700 dark:text-zinc-300">
            Prompt de sistema
          </label>
          <textarea
            rows={3}
            value={systemPrompt}
            onChange={(e) => setSystemPrompt(e.target.value)}
            className="mt-1 w-full rounded-md border border-zinc-200 bg-zinc-50 px-3 py-2 text-xs outline-none focus:border-accent-500 dark:border-zinc-700 dark:bg-zinc-950"
          />
        </div>

        <div>
          <label className="block text-xs font-medium text-zinc-700 dark:text-zinc-300">
            Instrucción principal (prompt de usuario)
          </label>
          <textarea
            rows={6}
            value={userPrompt}
            onChange={(e) => setUserPrompt(e.target.value)}
            className="mt-1 w-full rounded-md border border-zinc-200 bg-zinc-50 px-3 py-2 font-mono text-xs outline-none focus:border-accent-500 dark:border-zinc-700 dark:bg-zinc-950"
          />
        </div>

        <div className="flex justify-end">
          <button
            type="button"
            disabled={!name.trim() || !userPrompt.trim()}
            onClick={() =>
              void saveTemplateAction({
                id: editingId,
                name,
                description,
                systemPrompt,
                userPrompt,
                preferredProfileId,
              })
            }
            className="inline-flex items-center gap-1.5 rounded-md bg-accent-600 px-4 py-2 text-xs font-semibold text-white transition hover:bg-accent-700 disabled:opacity-50"
          >
            <Save className="h-3.5 w-3.5" />
            Guardar plantilla
          </button>
        </div>
      </div>
    </div>
  );
}
