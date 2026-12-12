import { useState } from "react";
import { Archive, Edit3, Folder, FolderPlus, HardDrive, Inbox, Layers, Star, Tag, Trash2, X } from "lucide-react";
import { AudioMaintenanceDialog } from "./AudioMaintenanceDialog";
import { useLibraryStore } from "../../stores/useLibraryStore";
import type { LibraryCollection } from "../../stores/useLibraryStore";
import type { FolderRecord } from "../../types";
import { isSessionDrag, readDraggedSessions } from "./dnd";

function sameCollection(a: LibraryCollection, b: LibraryCollection) {
  if (a.kind !== b.kind) return false;
  return a.kind !== "folder" || (b.kind === "folder" && a.folderId === b.folderId);
}

export function LibraryCollections() {
  const {
    folders,
    tags,
    collection,
    tagFilter,
    setCollection,
    setTagFilter,
    createFolderAction,
    updateFolderAction,
    deleteFolderAction,
    createTagAction,
    deleteTagAction,
    moveToFolder,
    batch,
    tagMany,
  } = useLibraryStore();

  const [folderForm, setFolderForm] = useState<{ editing: FolderRecord | null; name: string; vocab: string } | null>(null);
  const [confirmDeleteFolder, setConfirmDeleteFolder] = useState<string | null>(null);
  const [newTag, setNewTag] = useState("");
  const [dropTarget, setDropTarget] = useState<string | null>(null);
  const [maintenanceOpen, setMaintenanceOpen] = useState(false);

  /** Drop handlers: folders move sessions, "Archivo"/"Papelera" archive or trash them, tags tag them. */
  const dropProps = (key: string, onDrop: (ids: string[]) => void) => ({
    onDragOver: (e: React.DragEvent) => {
      if (!isSessionDrag(e)) return;
      e.preventDefault();
      e.dataTransfer.dropEffect = "move";
      if (dropTarget !== key) setDropTarget(key);
    },
    onDragLeave: () => setDropTarget((t) => (t === key ? null : t)),
    onDrop: (e: React.DragEvent) => {
      e.preventDefault();
      setDropTarget(null);
      const ids = readDraggedSessions(e);
      if (ids.length) onDrop(ids);
    },
  });

  const item = (
    target: LibraryCollection,
    label: string,
    Icon: typeof Folder,
    count?: number,
    onDrop?: (ids: string[]) => void
  ) => {
    const active = sameCollection(collection, target);
    const key = target.kind === "folder" ? `folder:${target.folderId}` : target.kind;
    const dropping = dropTarget === key;
    return (
      <button
        type="button"
        onClick={() => void setCollection(target)}
        aria-current={active ? "true" : undefined}
        {...(onDrop ? dropProps(key, onDrop) : {})}
        className={`flex h-7 w-full items-center gap-2 rounded-md px-2 text-[13px] transition-colors ${
          dropping
            ? "bg-accent-100 ring-2 ring-accent-500 ring-inset dark:bg-accent-900/60"
            : active
              ? "bg-accent-50 font-semibold text-accent-800 dark:bg-accent-950/60 dark:text-accent-100"
              : "text-zinc-700 hover:bg-zinc-100 dark:text-zinc-300 dark:hover:bg-zinc-800"
        }`}
      >
        <Icon className="h-3.5 w-3.5 shrink-0 opacity-70" />
        <span className="truncate">{label}</span>
        {count !== undefined && <span className="ml-auto text-[11px] text-zinc-400">{count}</span>}
      </button>
    );
  };

  const saveFolder = async () => {
    if (!folderForm || !folderForm.name.trim()) return;
    if (folderForm.editing) {
      await updateFolderAction({
        folderId: folderForm.editing.id,
        name: folderForm.name,
        vocabularyPrompt: folderForm.vocab.trim() || null,
        color: folderForm.editing.color,
      });
    } else {
      await createFolderAction({ name: folderForm.name, vocabularyPrompt: folderForm.vocab.trim() || null });
    }
    setFolderForm(null);
  };

  return (
    <div className="flex h-full flex-col overflow-y-auto p-2">
      <div className="space-y-0.5">
        {item({ kind: "all" }, "Todas", Layers)}
        {item({ kind: "favorites" }, "Favoritas", Star)}
        {item({ kind: "unfiled" }, "Sin carpeta", Inbox, undefined, (ids) => void moveToFolder(ids, null))}
      </div>

      <div className="mt-4 flex items-center justify-between px-2">
        <span className="text-xs font-semibold text-zinc-500 dark:text-zinc-400">Carpetas</span>
        <button
          type="button"
          className="icon-btn h-6 w-6"
          title="Nueva carpeta"
          onClick={() => setFolderForm({ editing: null, name: "", vocab: "" })}
        >
          <FolderPlus className="h-3.5 w-3.5" />
        </button>
      </div>

      {folderForm && (
        <div className="mx-1 mt-1.5 space-y-1.5 rounded-md border border-zinc-200 bg-zinc-50 p-2 dark:border-zinc-700 dark:bg-zinc-950">
          <input
            autoFocus
            className="input h-7"
            value={folderForm.name}
            onChange={(e) => setFolderForm({ ...folderForm, name: e.target.value })}
            onKeyDown={(e) => {
              if (e.key === "Enter") void saveFolder();
              if (e.key === "Escape") setFolderForm(null);
            }}
            placeholder="Nombre de la carpeta"
          />
          <textarea
            className="input resize-none text-xs"
            rows={2}
            value={folderForm.vocab}
            onChange={(e) => setFolderForm({ ...folderForm, vocab: e.target.value })}
            placeholder="Vocabulario para sus grabaciones (opcional)"
          />
          <div className="flex justify-end gap-1">
            <button type="button" className="btn btn-ghost btn-sm" onClick={() => setFolderForm(null)}>
              Cancelar
            </button>
            <button type="button" className="btn btn-primary btn-sm" disabled={!folderForm.name.trim()} onClick={() => void saveFolder()}>
              {folderForm.editing ? "Guardar" : "Crear"}
            </button>
          </div>
        </div>
      )}

      <div className="mt-1 space-y-0.5">
        {folders.length === 0 && !folderForm && (
          <p className="px-2 py-1 text-[11px] leading-snug text-zinc-400">
            Crea carpetas y arrastra las sesiones a ellas para organizarlas.
          </p>
        )}
        {folders.map((f) => (
          <div key={f.id} className="group relative">
            {item({ kind: "folder", folderId: f.id }, f.name, Folder, f.sessionCount, (ids) => void moveToFolder(ids, f.id))}
            <div className="absolute top-0.5 right-1 hidden items-center gap-0.5 rounded bg-white/90 group-hover:flex dark:bg-zinc-900/90">
              {confirmDeleteFolder === f.id ? (
                <>
                  <button
                    type="button"
                    className="chip bg-red-600 text-white"
                    onClick={() => {
                      void deleteFolderAction(f.id);
                      setConfirmDeleteFolder(null);
                    }}
                  >
                    Borrar
                  </button>
                  <button type="button" className="icon-btn h-6 w-6" onClick={() => setConfirmDeleteFolder(null)}>
                    <X className="h-3 w-3" />
                  </button>
                </>
              ) : (
                <>
                  <button
                    type="button"
                    className="icon-btn h-6 w-6"
                    title="Editar carpeta"
                    onClick={() => setFolderForm({ editing: f, name: f.name, vocab: f.vocabularyPrompt ?? "" })}
                  >
                    <Edit3 className="h-3 w-3" />
                  </button>
                  <button
                    type="button"
                    className="icon-btn h-6 w-6 hover:text-red-600"
                    title="Eliminar carpeta (las sesiones no se borran)"
                    onClick={() => setConfirmDeleteFolder(f.id)}
                  >
                    <Trash2 className="h-3 w-3" />
                  </button>
                </>
              )}
            </div>
          </div>
        ))}
      </div>

      <div className="mt-4 flex items-center justify-between px-2">
        <span className="text-xs font-semibold text-zinc-500 dark:text-zinc-400">Etiquetas</span>
        {tagFilter && (
          <button type="button" className="text-[11px] text-accent-700 hover:underline dark:text-accent-300" onClick={() => void setTagFilter(null)}>
            Quitar filtro
          </button>
        )}
      </div>
      <div className="mt-1 space-y-0.5">
        {tags.length === 0 && (
          <p className="px-2 py-1 text-[11px] leading-snug text-zinc-400">
            Las etiquetas se añaden desde una sesión. Arrastra sesiones sobre una etiqueta para aplicarla.
          </p>
        )}
        {tags.map((t) => {
          const active = tagFilter === t.id;
          const key = `tag:${t.id}`;
          return (
            <div key={t.id} className="group relative">
              <button
                type="button"
                onClick={() => void setTagFilter(active ? null : t.id)}
                title={active ? "Quitar filtro" : "Mostrar solo sesiones con esta etiqueta"}
                {...dropProps(key, (ids) => void tagMany(ids, t.id))}
                className={`flex h-7 w-full items-center gap-2 rounded-md px-2 text-[13px] transition-colors ${
                  dropTarget === key
                    ? "bg-accent-100 ring-2 ring-accent-500 ring-inset dark:bg-accent-900/60"
                    : active
                      ? "bg-accent-600 font-semibold text-white"
                      : "text-zinc-700 hover:bg-zinc-100 dark:text-zinc-300 dark:hover:bg-zinc-800"
                }`}
              >
                <Tag className="h-3.5 w-3.5 shrink-0 opacity-70" />
                <span className="truncate">{t.name}</span>
                <span className={`ml-auto text-[11px] ${active ? "text-white/80" : "text-zinc-400"}`}>{t.sessionCount}</span>
              </button>
              <button
                type="button"
                className="icon-btn absolute top-0.5 right-1 hidden h-6 w-6 bg-white/90 group-hover:inline-flex hover:text-red-600 dark:bg-zinc-900/90"
                onClick={() => void deleteTagAction(t.id)}
                title="Eliminar etiqueta (se quita de todas las sesiones)"
              >
                <X className="h-3 w-3" />
              </button>
            </div>
          );
        })}
      </div>
      <input
        className="input mx-1 mt-1.5 h-7 w-auto text-xs"
        value={newTag}
        onChange={(e) => setNewTag(e.target.value)}
        onKeyDown={(e) => {
          if (e.key === "Enter" && newTag.trim()) {
            void createTagAction(newTag.trim()).then(() => setNewTag(""));
          }
        }}
        placeholder="Nueva etiqueta + Intro"
      />

      <div className="mt-auto space-y-0.5 border-t border-zinc-200 pt-2 dark:border-zinc-800">
        {item({ kind: "archived" }, "Archivo", Archive, undefined, (ids) => void batch("archive", ids))}
        {item({ kind: "trash" }, "Papelera", Trash2, undefined, (ids) => void batch("trash", ids))}
        <button
          type="button"
          onClick={() => setMaintenanceOpen(true)}
          className="flex w-full items-center gap-2 rounded-md px-2 py-1.5 text-left text-[13px] text-zinc-600 hover:bg-zinc-100 dark:text-zinc-300 dark:hover:bg-zinc-800"
          title="Buscar audios sin optimizar, archivos huérfanos y grabaciones grandes o antiguas"
        >
          <HardDrive className="h-4 w-4 shrink-0 text-zinc-400" />
          Mantenimiento de audio
        </button>
      </div>
      {maintenanceOpen && <AudioMaintenanceDialog onClose={() => setMaintenanceOpen(false)} />}
    </div>
  );
}
