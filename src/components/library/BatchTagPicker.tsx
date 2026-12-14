import { useMemo, useRef, useState, useCallback } from "react";
import { Check, Minus, Plus, Tag } from "lucide-react";
import { useLibraryStore } from "../../stores/useLibraryStore";
import { useClickOutside } from "./SessionDetailPane";

type Mark = "all" | "some" | "none";

/**
 * Tags several sessions at once. Each tag shows whether all, some or none of the
 * selected sessions have it; clicking cycles it, and nothing is applied until
 * «Aplicar», so several tags can be added and removed in one step.
 */
export function BatchTagPicker({ ids }: { ids: string[] }) {
  const { tags, sessions, setTagsMany, createTagAction } = useLibraryStore();
  const [open, setOpen] = useState(false);
  const [query, setQuery] = useState("");
  /** Changes not yet applied: tag id → wanted state. */
  const [wanted, setWanted] = useState<Record<string, "add" | "remove">>({});
  const [saving, setSaving] = useState(false);
  const ref = useRef<HTMLDivElement | null>(null);
  const close = useCallback(() => {
    setOpen(false);
    setWanted({});
    setQuery("");
  }, []);
  useClickOutside(ref, close, open);

  // What the selection has now, per tag.
  const current = useMemo(() => {
    const selected = sessions.filter((s) => ids.includes(s.id));
    const marks: Record<string, Mark> = {};
    for (const t of tags) {
      const n = selected.filter((s) => s.tags.some((x) => x.id === t.id)).length;
      marks[t.id] = n === 0 ? "none" : n === selected.length ? "all" : "some";
    }
    return marks;
  }, [sessions, ids, tags]);

  /** Mark shown for a tag: the pending change if any, else what the selection has now. */
  const shown = (id: string, pending: Record<string, "add" | "remove"> = wanted): Mark => {
    const w = pending[id];
    if (w === "add") return "all";
    if (w === "remove") return "none";
    return current[id] ?? "none";
  };

  // Click cycles: the tag is added everywhere, removed everywhere, or left as it was.
  // Works on the latest pending state, so fast double clicks cannot lose a change.
  const toggle = (id: string) =>
    setWanted((prev) => {
      const next = { ...prev };
      const original = current[id] ?? "none";
      // Order: none -> add -> remove -> unchanged.
      if (prev[id] === undefined) {
        // Nothing pending: the next step is the opposite of what the selection has.
        next[id] = original === "none" ? "add" : "remove";
      } else if (prev[id] === "add") {
        next[id] = "remove";
      } else {
        delete next[id];
      }
      // Pending changes that equal the current state are not changes at all.
      if (next[id] === "add" && original === "all") delete next[id];
      if (next[id] === "remove" && original === "none") delete next[id];
      return next;
    });

  const q = query.trim().toLowerCase();
  const filtered = tags.filter((t) => t.name.toLowerCase().includes(q));
  const exact = tags.some((t) => t.name.toLowerCase() === q);
  const add = Object.entries(wanted).filter(([, v]) => v === "add").map(([k]) => k);
  const remove = Object.entries(wanted).filter(([, v]) => v === "remove").map(([k]) => k);

  const create = async () => {
    const tag = await createTagAction(query.trim());
    if (tag) {
      setWanted((p) => ({ ...p, [tag.id]: "add" }));
      setQuery("");
    }
  };

  const apply = async () => {
    setSaving(true);
    await setTagsMany(ids, add, remove);
    setSaving(false);
    close();
  };

  return (
    <div ref={ref} className="relative">
      <button
        type="button"
        className="btn btn-sm"
        onClick={() => (open ? close() : setOpen(true))}
        aria-expanded={open}
        title="Añadir o quitar etiquetas en las sesiones seleccionadas"
      >
        <Tag className="h-3.5 w-3.5" /> Etiquetas
      </button>
      {open && (
        <div className="absolute left-0 z-30 mt-1 w-64 rounded-md border border-zinc-200 bg-white p-2 shadow-lg dark:border-zinc-700 dark:bg-zinc-900">
          <input
            autoFocus
            className="input h-7 w-full text-xs"
            placeholder="Buscar o crear etiqueta"
            value={query}
            onChange={(e) => setQuery(e.target.value)}
            onKeyDown={(e) => {
              if (e.key === "Enter" && q && !exact) void create();
              if (e.key === "Escape") close();
            }}
            aria-label="Buscar o crear etiqueta"
          />
          <ul className="mt-1.5 max-h-56 overflow-y-auto" role="listbox" aria-multiselectable="true">
            {filtered.map((t) => {
              const m = shown(t.id);
              return (
                <li key={t.id}>
                  <button
                    type="button"
                    role="option"
                    aria-selected={m === "all"}
                    onClick={() => toggle(t.id)}
                    className="flex w-full items-center gap-2 rounded px-1.5 py-1 text-left text-xs hover:bg-zinc-100 dark:hover:bg-zinc-800"
                  >
                    <span
                      className={`flex h-4 w-4 shrink-0 items-center justify-center rounded border ${
                        m === "none" ? "border-zinc-300 dark:border-zinc-600" : "border-accent-600 bg-accent-600 text-white"
                      }`}
                    >
                      {m === "all" && <Check className="h-3 w-3" />}
                      {m === "some" && <Minus className="h-3 w-3" />}
                    </span>
                    <span className="min-w-0 flex-1 truncate">#{t.name}</span>
                    {wanted[t.id] && <span className="text-[10px] text-accent-700 dark:text-accent-300">{wanted[t.id] === "add" ? "añadir" : "quitar"}</span>}
                  </button>
                </li>
              );
            })}
            {q && !exact && (
              <li>
                <button
                  type="button"
                  onClick={() => void create()}
                  className="flex w-full items-center gap-2 rounded px-1.5 py-1 text-left text-xs text-accent-700 hover:bg-zinc-100 dark:text-accent-300 dark:hover:bg-zinc-800"
                >
                  <Plus className="h-3.5 w-3.5" /> Crear «{query.trim()}»
                </button>
              </li>
            )}
            {tags.length === 0 && !q && <li className="px-1.5 py-1 text-[11px] text-zinc-500">Escribe para crear la primera etiqueta.</li>}
          </ul>
          <div className="mt-2 flex items-center justify-between gap-2 border-t border-zinc-100 pt-2 dark:border-zinc-800">
            <span className="text-[11px] text-zinc-500">
              {ids.length === 1 ? "1 sesión" : `${ids.length} sesiones`}
            </span>
            <button
              type="button"
              className="btn btn-primary btn-sm"
              disabled={saving || (add.length === 0 && remove.length === 0)}
              onClick={() => void apply()}
            >
              Aplicar{add.length + remove.length > 0 ? ` (${add.length + remove.length})` : ""}
            </button>
          </div>
        </div>
      )}
    </div>
  );
}
