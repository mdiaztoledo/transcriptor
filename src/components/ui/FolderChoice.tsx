import { useCallback, useRef, useState } from "react";
import { Check, ChevronDown, Folder, FolderPlus, Inbox } from "lucide-react";
import { useLibraryStore } from "../../stores/useLibraryStore";
import { useClickOutside } from "../library/SessionDetailPane";

/**
 * Folder picker that can also create a folder on the spot (type a name and press
 * Enter or «Crear»), like the tag pickers. `null` is «Sin carpeta».
 */
export function FolderChoice({
  value,
  onChange,
  disabled = false,
  size = "md",
  placeholder = "Sin carpeta",
  /** Shown as the first option instead of «Sin carpeta» (e.g. «Mover a…» in a batch bar). */
  title,
  align = "left",
}: {
  value: string | null;
  onChange: (folderId: string | null) => void;
  disabled?: boolean;
  size?: "sm" | "md";
  placeholder?: string;
  title?: string;
  /** Which edge the list lines up with: "right" for pickers at the right of a column. */
  align?: "left" | "right";
}) {
  const { folders, createFolderQuick } = useLibraryStore();
  const [open, setOpen] = useState(false);
  const [query, setQuery] = useState("");
  const [busy, setBusy] = useState(false);
  const [error, setError] = useState<string | null>(null);
  const ref = useRef<HTMLDivElement | null>(null);
  const close = useCallback(() => {
    setOpen(false);
    setQuery("");
    setError(null);
  }, []);
  useClickOutside(ref, close, open);

  const q = query.trim().toLowerCase();
  const filtered = folders.filter((f) => f.name.toLowerCase().includes(q));
  const exact = folders.some((f) => f.name.toLowerCase() === q);
  const current = folders.find((f) => f.id === value);

  const pick = (id: string | null) => {
    onChange(id);
    close();
  };
  const create = async () => {
    if (busy) return;
    setBusy(true);
    setError(null);
    const f = await createFolderQuick(query);
    setBusy(false);
    if (f) pick(f.id);
    else setError(useLibraryStore.getState().error ?? "No se pudo crear la carpeta.");
  };

  const h = size === "sm" ? "h-6 text-xs" : "h-8 text-[13px]";
  return (
    <div ref={ref} className="relative">
      <button
        type="button"
        disabled={disabled}
        onClick={() => (open ? close() : setOpen(true))}
        aria-haspopup="listbox"
        aria-expanded={open}
        title={title ?? "Carpeta"}
        className={`flex w-full min-w-0 items-center gap-1.5 rounded-md border border-zinc-300 bg-white px-2 text-left text-zinc-700 disabled:opacity-50 dark:border-zinc-700 dark:bg-zinc-900 dark:text-zinc-200 ${h}`}
      >
        {current ? <Folder className="h-3.5 w-3.5 shrink-0 text-zinc-400" /> : <Inbox className="h-3.5 w-3.5 shrink-0 text-zinc-400" />}
        <span className="min-w-0 flex-1 truncate">{title && !current ? title : (current?.name ?? placeholder)}</span>
        <ChevronDown className="h-3.5 w-3.5 shrink-0 text-zinc-400" />
      </button>
      {open && (
        <div
          className={`absolute z-40 mt-1 w-56 max-w-[calc(100vw-1rem)] rounded-md border border-zinc-200 bg-white p-2 shadow-lg dark:border-zinc-700 dark:bg-zinc-900 ${
            align === "right" ? "right-0" : "left-0"
          }`}
        >
          <input
            autoFocus
            className="input h-7 w-full text-xs"
            placeholder="Buscar o crear carpeta"
            value={query}
            onChange={(e) => setQuery(e.target.value)}
            onKeyDown={(e) => {
              if (e.key === "Enter") {
                e.preventDefault();
                if (q && !exact) void create();
                else if (q && exact) pick(folders.find((f) => f.name.toLowerCase() === q)?.id ?? null);
              }
              if (e.key === "Escape") {
                e.stopPropagation();
                close();
              }
            }}
            aria-label="Buscar o crear carpeta"
          />
          <ul className="mt-1.5 max-h-56 overflow-y-auto" role="listbox">
            {!q && (
              <li>
                <button type="button" role="option" aria-selected={value === null} onClick={() => pick(null)} className="flex w-full items-center gap-2 rounded px-1.5 py-1 text-left text-xs hover:bg-zinc-100 dark:hover:bg-zinc-800">
                  <Inbox className="h-3.5 w-3.5 text-zinc-400" />
                  <span className="flex-1">Sin carpeta</span>
                  {value === null && !title && <Check className="h-3 w-3 text-accent-600" />}
                </button>
              </li>
            )}
            {filtered.map((f) => (
              <li key={f.id}>
                <button type="button" role="option" aria-selected={value === f.id} onClick={() => pick(f.id)} className="flex w-full items-center gap-2 rounded px-1.5 py-1 text-left text-xs hover:bg-zinc-100 dark:hover:bg-zinc-800">
                  <Folder className="h-3.5 w-3.5 text-zinc-400" />
                  <span className="min-w-0 flex-1 truncate">{f.name}</span>
                  {value === f.id && <Check className="h-3 w-3 text-accent-600" />}
                </button>
              </li>
            ))}
            {q && !exact && (
              <li>
                <button type="button" disabled={busy} onClick={() => void create()} className="flex w-full items-center gap-2 rounded px-1.5 py-1 text-left text-xs text-accent-700 hover:bg-zinc-100 dark:text-accent-300 dark:hover:bg-zinc-800">
                  <FolderPlus className="h-3.5 w-3.5" /> Crear carpeta «{query.trim()}»
                </button>
              </li>
            )}
          </ul>
          {error && <p className="px-1.5 pt-1 text-[11px] text-red-600 dark:text-red-400">{error}</p>}
          {!q && folders.length === 0 && <p className="px-1.5 pt-1 text-[11px] text-zinc-500">Escribe un nombre para crear la primera carpeta.</p>}
        </div>
      )}
    </div>
  );
}
