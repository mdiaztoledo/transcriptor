import { useCallback, useRef, useState } from "react";
import { Plus, X } from "lucide-react";
import { useLibraryStore } from "../../stores/useLibraryStore";
import { useClickOutside } from "../library/SessionDetailPane";

/**
 * Picks the tags a new session will have, with the same look as the tag picker of a
 * session in the Library: chips for the chosen tags and a «+ etiqueta» box where you
 * type to search or create one. Nothing in the library changes until the session
 * exists (new tags are created on the spot).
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
  const [busy, setBusy] = useState(false);
  const ref = useRef<HTMLDivElement | null>(null);
  const close = useCallback(() => setOpen(false), []);
  useClickOutside(ref, close, open);

  const chosen = value.map((id) => tags.find((t) => t.id === id)).filter((t) => t !== undefined);
  const q = query.trim().toLowerCase();
  const available = tags.filter((t) => !value.includes(t.id));
  const matches = available.filter((t) => t.name.toLowerCase().includes(q)).slice(0, 8);
  const exact = tags.find((t) => t.name.toLowerCase() === q);

  const pick = (id: string) => {
    if (!value.includes(id)) onChange([...value, id]);
    setQuery("");
    setOpen(false);
  };
  const create = async () => {
    if (busy || !query.trim()) return;
    setBusy(true);
    const tag = await createTagAction(query.trim());
    setBusy(false);
    if (tag) pick(tag.id);
  };

  return (
    <div className="flex flex-wrap items-center gap-1.5">
      {chosen.map((t) => (
        <button
          key={t.id}
          type="button"
          disabled={disabled}
          className="chip bg-zinc-100 text-zinc-700 hover:bg-red-50 hover:text-red-700 disabled:opacity-60 dark:bg-zinc-800 dark:text-zinc-300"
          onClick={() => onChange(value.filter((id) => id !== t.id))}
          title="Quitar etiqueta"
        >
          #{t.name}
          <X className="h-2.5 w-2.5 opacity-60" />
        </button>
      ))}
      <div ref={ref} className="relative">
        <input
          className="h-7 w-32 rounded-md border border-dashed border-zinc-300 bg-white px-2 text-xs outline-none focus:border-accent-500 disabled:opacity-60 dark:border-zinc-700 dark:bg-zinc-900"
          value={query}
          disabled={disabled}
          onFocus={() => setOpen(true)}
          onChange={(e) => {
            setQuery(e.target.value);
            setOpen(true);
          }}
          onKeyDown={(e) => {
            if (e.key === "Enter") {
              e.preventDefault();
              if (exact) pick(exact.id);
              else void create();
            }
            if (e.key === "Escape") {
              e.stopPropagation();
              setOpen(false);
            }
          }}
          placeholder="+ etiqueta"
          aria-label="Añadir etiqueta"
        />
        {open && (matches.length > 0 || q || tags.length === 0) && (
          <div className="absolute left-0 z-40 mt-1 w-48 overflow-hidden rounded-md border border-zinc-200 bg-white py-1 shadow-lg dark:border-zinc-700 dark:bg-zinc-900">
            {matches.map((t) => (
              <button
                key={t.id}
                type="button"
                className="flex w-full items-center gap-2 px-2.5 py-1 text-left text-xs hover:bg-zinc-100 dark:hover:bg-zinc-800"
                onMouseDown={(e) => {
                  e.preventDefault();
                  pick(t.id);
                }}
              >
                #{t.name}
                <span className="ml-auto text-[10px] text-zinc-400">{t.sessionCount}</span>
              </button>
            ))}
            {q && !exact && (
              <button
                type="button"
                disabled={busy}
                className="flex w-full items-center gap-2 px-2.5 py-1 text-left text-xs text-accent-700 hover:bg-zinc-100 dark:text-accent-300 dark:hover:bg-zinc-800"
                onMouseDown={(e) => {
                  e.preventDefault();
                  void create();
                }}
              >
                <Plus className="h-3 w-3" /> Crear «{query.trim()}»
              </button>
            )}
            {!q && tags.length === 0 && <p className="px-2.5 py-1 text-[11px] text-zinc-500">Escribe un nombre para crear la primera etiqueta.</p>}
          </div>
        )}
      </div>
    </div>
  );
}
