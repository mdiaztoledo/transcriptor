import { useCallback, useRef, useState } from "react";
import { Check, Plus, Tag, X } from "lucide-react";
import { useLibraryStore } from "../../stores/useLibraryStore";
import { useClickOutside } from "../library/SessionDetailPane";

/**
 * Picks the tags a new session will have. Unlike the batch picker it changes nothing
 * in the library: it only reports the chosen ids (new tags are created on the spot).
 */
export function TagChoice({
  value,
  onChange,
  disabled = false,
}: {
  value: string[];
  onChange: (ids: string[]) => void;
  disabled?: boolean;
}) {
  const { tags, createTagAction } = useLibraryStore();
  const [open, setOpen] = useState(false);
  const [query, setQuery] = useState("");
  const ref = useRef<HTMLDivElement | null>(null);
  const close = useCallback(() => {
    setOpen(false);
    setQuery("");
  }, []);
  useClickOutside(ref, close, open);

  const q = query.trim().toLowerCase();
  const filtered = tags.filter((t) => t.name.toLowerCase().includes(q));
  const exact = tags.some((t) => t.name.toLowerCase() === q);
  const chosen = value.map((id) => tags.find((t) => t.id === id)).filter((t) => t !== undefined);

  const toggle = (id: string) => onChange(value.includes(id) ? value.filter((x) => x !== id) : [...value, id]);
  const create = async () => {
    const tag = await createTagAction(query.trim());
    if (tag) {
      onChange([...value, tag.id]);
      setQuery("");
    }
  };

  return (
    <div ref={ref} className="relative">
      <div className="flex flex-wrap items-center gap-1">
        {chosen.map((t) => (
          <span
            key={t.id}
            className="inline-flex items-center gap-1 rounded-full bg-zinc-100 px-2 py-0.5 text-[11px] dark:bg-zinc-800"
          >
            #{t.name}
            {!disabled && (
              <button type="button" onClick={() => toggle(t.id)} aria-label={`Quitar la etiqueta ${t.name}`} className="text-zinc-500 hover:text-zinc-900 dark:hover:text-zinc-100">
                <X className="h-3 w-3" />
              </button>
            )}
          </span>
        ))}
        <button
          type="button"
          className="btn btn-ghost btn-sm"
          disabled={disabled}
          aria-expanded={open}
          onClick={() => (open ? close() : setOpen(true))}
        >
          <Tag className="h-3 w-3" /> {chosen.length === 0 ? "Sin etiquetas · añadir" : "Añadir"}
        </button>
      </div>
      {open && (
        <div className="absolute left-0 z-40 mt-1 w-64 rounded-md border border-zinc-200 bg-white p-2 shadow-lg dark:border-zinc-700 dark:bg-zinc-900">
          <input
            autoFocus
            className="input h-7 w-full text-xs"
            placeholder="Buscar o crear etiqueta"
            value={query}
            onChange={(e) => setQuery(e.target.value)}
            onKeyDown={(e) => {
              if (e.key === "Enter" && q && !exact) void create();
              if (e.key === "Escape") {
                e.stopPropagation();
                close();
              }
            }}
            aria-label="Buscar o crear etiqueta"
          />
          <ul className="mt-1.5 max-h-48 overflow-y-auto" role="listbox" aria-multiselectable="true">
            {filtered.map((t) => {
              const on = value.includes(t.id);
              return (
                <li key={t.id}>
                  <button
                    type="button"
                    role="option"
                    aria-selected={on}
                    onClick={() => toggle(t.id)}
                    className="flex w-full items-center gap-2 rounded px-1.5 py-1 text-left text-xs hover:bg-zinc-100 dark:hover:bg-zinc-800"
                  >
                    <span className={`flex h-4 w-4 shrink-0 items-center justify-center rounded border ${on ? "border-accent-600 bg-accent-600 text-white" : "border-zinc-300 dark:border-zinc-600"}`}>
                      {on && <Check className="h-3 w-3" />}
                    </span>
                    <span className="min-w-0 flex-1 truncate">#{t.name}</span>
                  </button>
                </li>
              );
            })}
            {q && !exact && (
              <li>
                <button type="button" onClick={() => void create()} className="flex w-full items-center gap-2 rounded px-1.5 py-1 text-left text-xs text-accent-700 hover:bg-zinc-100 dark:text-accent-300 dark:hover:bg-zinc-800">
                  <Plus className="h-3.5 w-3.5" /> Crear «{query.trim()}»
                </button>
              </li>
            )}
            {filtered.length === 0 && !q && <li className="px-1.5 py-1 text-xs text-zinc-500">Aún no hay etiquetas. Escribe un nombre para crear la primera.</li>}
          </ul>
        </div>
      )}
    </div>
  );
}
