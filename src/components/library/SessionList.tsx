import { useEffect, useMemo, useState } from "react";
import {
  Archive,
  ArchiveRestore,
  CalendarPlus,
  GitCompare,
  CheckSquare,
  MinusSquare,
  FileText,
  RotateCcw,
  Search,
  Square,
  Star,
  Trash2,
  VolumeX,
  X,
} from "lucide-react";
import {
  CAPTURE_MODE_LABEL,
  formatDayGroup,
  formatDuration,
  formatShortClock,
  formatTime,
} from "../../lib/format";
import { useAiStore } from "../../stores/useAiStore";
import { useAppStore } from "../../stores/useAppStore";
import { useLibraryStore } from "../../stores/useLibraryStore";
import type { SessionSummaryRecord } from "../../types";
import { EmptyState, Segmented, Spinner } from "../ui/primitives";
import { setDraggedSessions } from "./dnd";
import { FolderChoice } from "../ui/FolderChoice";
import { BatchTagPicker } from "./BatchTagPicker";
import { NewSessionDialog } from "./NewSessionDialog";

function Highlighted({ snippet }: { snippet: string }) {
  const parts = snippet.split(/(\[\[.*?\]\])/g);
  return (
    <>
      {parts.map((part, i) =>
        part.startsWith("[[") && part.endsWith("]]") ? (
          <mark key={i} className="rounded-sm bg-amber-200/80 px-0.5 text-zinc-900 dark:bg-amber-500/30 dark:text-amber-100">
            {part.slice(2, -2)}
          </mark>
        ) : (
          <span key={i}>{part}</span>
        )
      )}
    </>
  );
}

export function SessionList() {
  const {
    sessions,
    selectedSessionId,
    loadingList,
    searchQuery,
    searchMode,
    searchHits,
    documentHits,
    hybridHits,
    searching,
    collection,
    tagFilter,
    tags,
    folders,
    selectSession,
    setSearchQuery,
    runSearch,
    setSearchMode,
    clearSearch,
    setTagFilter,
    checkedIds,
    toggleChecked,
    setChecked,
    clearChecked,
    batch,
    emptyTrashAction,
    moveToFolder,
    pageSize,
    showMore,
  } = useLibraryStore();
  const [confirm, setConfirm] = useState<"deletePermanently" | "deleteAudio" | "emptyTrash" | null>(null);
  const [newSessionOpen, setNewSessionOpen] = useState(false);
  const openDocument = (sessionId: string, outputId: string) => {
    const ai = useAiStore.getState();
    ai.setFocusedSession(sessionId);
    void ai.selectSession(sessionId).then(() => ai.setActiveOutputId(outputId));
    useAppStore.getState().setActiveSection("ai");
  };
  const inTrash = collection.kind === "trash";
  const inArchive = collection.kind === "archived";
  const selecting = checkedIds.length > 0;
  const allChecked = sessions.length > 0 && sessions.every((x) => checkedIds.includes(x.id));
  const someChecked = !allChecked && sessions.some((x) => checkedIds.includes(x.id));

  const [draft, setDraft] = useState(searchQuery);

  // Debounce the full-text search so each keystroke doesn't hit SQLite.
  useEffect(() => {
    setSearchQuery(draft);
    if (!draft.trim()) return;
    const t = setTimeout(() => void runSearch(draft), 220);
    return () => clearTimeout(t);
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [draft]);

  const grouped = useMemo(() => {
    const groups: { label: string; items: SessionSummaryRecord[] }[] = [];
    for (const s of sessions) {
      const label = formatDayGroup(s.startedAt);
      const last = groups[groups.length - 1];
      if (last && last.label === label) last.items.push(s);
      else groups.push({ label, items: [s] });
    }
    return groups;
  }, [sessions]);

  const scopeLabel =
    collection.kind === "trash"
      ? "Papelera"
      : collection.kind === "archived"
        ? "Archivo"
        : collection.kind === "favorites"
      ? "Favoritas"
      : collection.kind === "unfiled"
        ? "Sin carpeta"
        : collection.kind === "folder"
          ? folders.find((f) => f.id === collection.folderId)?.name ?? "Carpeta"
          : "Todas las sesiones";
  const activeTag = tags.find((t) => t.id === tagFilter);
  const isSearching = Boolean(searchQuery.trim());

  return (
    <div className="flex h-full min-h-0 flex-col">
      <div className="shrink-0 space-y-2 border-b border-zinc-200 p-2.5 dark:border-zinc-800">
        <div className="flex items-center gap-1.5">
        <div className="relative min-w-0 flex-1">
          <Search className="pointer-events-none absolute top-2 left-2.5 h-4 w-4 text-zinc-400" />
          <input
            className="input pr-7 pl-8"
            value={draft}
            onChange={(e) => setDraft(e.target.value)}
            onKeyDown={(e) => {
              if (e.key === "Escape") {
                setDraft("");
                clearSearch();
              }
            }}
            placeholder="Buscar en las transcripciones"
          />
          {draft && (
            <button
              type="button"
              className="absolute top-1.5 right-1.5 rounded p-0.5 text-zinc-400 hover:text-zinc-700"
              onClick={() => {
                setDraft("");
                clearSearch();
              }}
              title="Borrar búsqueda"
            >
              <X className="h-3.5 w-3.5" />
            </button>
          )}
        </div>
          <button
            type="button"
            className="btn btn-sm h-8 shrink-0"
            onClick={() => setNewSessionOpen(true)}
            title="Crear una sesión para una reunión que no se grabó aquí: con la transcripción de Teams, con un audio, o vacía"
          >
            <CalendarPlus className="h-3.5 w-3.5" /> Nueva
          </button>
        </div>
        {newSessionOpen && <NewSessionDialog onClose={() => setNewSessionOpen(false)} />}
        {isSearching ? (
          <Segmented
            value={searchMode}
            onChange={(m) => void setSearchMode(m)}
            className="w-full [&>button]:flex-1 [&>button]:justify-center"
            options={[
              { value: "fts5", label: "Palabras exactas", title: "Búsqueda léxica (FTS5)" },
              { value: "hybrid", label: "Por significado", title: "Búsqueda semántica + léxica. Requiere índice IA." },
            ]}
          />
        ) : (
          <div className="flex items-center gap-1.5 px-0.5 text-xs text-zinc-500 dark:text-zinc-400">
            <button
              type="button"
              disabled={sessions.length === 0}
              onClick={() => (allChecked ? clearChecked() : setChecked(sessions.map((x) => x.id)))}
              className="shrink-0 text-zinc-400 hover:text-accent-700 disabled:opacity-40 dark:hover:text-accent-300"
              title={allChecked ? "Quitar la selección" : "Seleccionar todas"}
              aria-label={allChecked ? "Quitar la selección" : "Seleccionar todas"}
            >
              {allChecked ? (
                <CheckSquare className="h-4 w-4 text-accent-600" />
              ) : someChecked ? (
                <MinusSquare className="h-4 w-4 text-accent-600" />
              ) : (
                <Square className="h-4 w-4" />
              )}
            </button>
            <span className="truncate font-medium text-zinc-700 dark:text-zinc-300">{scopeLabel}</span>
            {activeTag && (
              <button
                type="button"
                className="chip bg-accent-100 text-accent-800 dark:bg-accent-950 dark:text-accent-200"
                onClick={() => void setTagFilter(null)}
                title="Quitar filtro de etiqueta"
              >
                #{activeTag.name}
                <X className="h-3 w-3" />
              </button>
            )}
            <span className="ml-auto shrink-0">{sessions.length}</span>
            {loadingList && <Spinner className="h-3 w-3" />}
            {inTrash && sessions.length > 0 && (
              confirm === "emptyTrash" ? (
                <>
                  <button
                    type="button"
                    className="btn btn-danger btn-sm h-6"
                    onClick={() => {
                      void emptyTrashAction();
                      setConfirm(null);
                    }}
                  >
                    Sí, vaciar
                  </button>
                  <button type="button" className="icon-btn h-6 w-6" onClick={() => setConfirm(null)} title="Cancelar">
                    <X className="h-3.5 w-3.5" />
                  </button>
                </>
              ) : (
                <button
                  type="button"
                  className="btn btn-sm h-6 text-red-700 dark:text-red-300"
                  onClick={() => setConfirm("emptyTrash")}
                  title="Borrar para siempre todo lo que hay en la papelera"
                >
                  <Trash2 className="h-3 w-3" /> Vaciar papelera
                </button>
              )
            )}
          </div>
        )}
      </div>

      {selecting && !isSearching && (
        <div className="shrink-0 border-b border-zinc-200 bg-accent-50/70 px-2.5 py-2 dark:border-zinc-800 dark:bg-accent-950/40">
          <div className="flex items-center gap-2 text-xs">
            <span className="font-semibold text-accent-900 dark:text-accent-100">{checkedIds.length} seleccionadas</span>
            {!allChecked && (
              <button type="button" className="text-accent-700 hover:underline dark:text-accent-300" onClick={() => setChecked(sessions.map((x) => x.id))}>
                Seleccionar todas ({sessions.length})
              </button>
            )}
            <button type="button" className="icon-btn ml-auto h-6 w-6" onClick={clearChecked} title="Quitar selección">
              <X className="h-3.5 w-3.5" />
            </button>
          </div>
          {confirm ? (
            <div className="mt-1.5 flex items-center gap-1.5">
              <span className="flex-1 text-[11px] text-red-800 dark:text-red-200">
                {confirm === "deleteAudio"
                  ? "Se borrará el audio; el texto y las notas se conservan."
                  : "Se borrarán para siempre, con su audio."}
              </span>
              <button
                type="button"
                className="btn btn-danger btn-sm"
                onClick={() => {
                  if (confirm === "deletePermanently" || confirm === "deleteAudio") void batch(confirm);
                  setConfirm(null);
                }}
              >
                Confirmar
              </button>
              <button type="button" className="btn btn-ghost btn-sm" onClick={() => setConfirm(null)}>
                No
              </button>
            </div>
          ) : (
            <div className="mt-1.5 flex flex-wrap gap-1">
              {inTrash ? (
                <>
                  <button type="button" className="btn btn-sm" onClick={() => void batch("restore")}>
                    <RotateCcw className="h-3.5 w-3.5" /> Restaurar
                  </button>
                  <button type="button" className="btn btn-sm text-red-700 dark:text-red-300" onClick={() => setConfirm("deletePermanently")}>
                    <Trash2 className="h-3.5 w-3.5" /> Borrar para siempre
                  </button>
                </>
              ) : (
                <>
                  <div className="w-36">
                    <FolderChoice size="sm" value={null} title="Mover a…" onChange={(id) => void moveToFolder(checkedIds, id)} />
                  </div>
                  <BatchTagPicker ids={checkedIds} />
                  {inArchive ? (
                    <button type="button" className="btn btn-sm" onClick={() => void batch("unarchive")} title="Sacar del archivo">
                      <ArchiveRestore className="h-3.5 w-3.5" /> Desarchivar
                    </button>
                  ) : (
                    <button type="button" className="btn btn-sm" onClick={() => void batch("archive")} title="Ocultar de la lista sin borrar">
                      <Archive className="h-3.5 w-3.5" /> Archivar
                    </button>
                  )}
                  <button type="button" className="btn btn-sm" onClick={() => setConfirm("deleteAudio")} title="Borrar solo el audio">
                    <VolumeX className="h-3.5 w-3.5" /> Quitar audio
                  </button>
                  <button type="button" className="btn btn-sm text-red-700 dark:text-red-300" onClick={() => void batch("trash")} title="Mover a la papelera">
                    <Trash2 className="h-3.5 w-3.5" /> Papelera
                  </button>
                </>
              )}
            </div>
          )}
        </div>
      )}

      {inTrash && !selecting && sessions.length > 0 && (
        <p className="shrink-0 border-b border-zinc-200 px-3 py-1.5 text-[11px] text-zinc-500 dark:border-zinc-800">
          Se vacía sola pasados los días configurados en Ajustes → Mantenimiento.
        </p>
      )}

      <div className="min-h-0 flex-1 overflow-y-auto">
        {isSearching ? (
          <div className="p-1.5">
            <p className="px-1.5 py-1 text-[11px] text-zinc-500">
              {searching
                ? "Buscando…"
                : searchMode === "hybrid"
                  ? `${hybridHits.length} resultados`
                  : `${searchHits.length} en transcripciones · ${documentHits.length} en documentos`}
            </p>
            {searchMode === "fts5" && documentHits.length > 0 && (
              <div className="mb-1 border-b border-zinc-100 pb-1 dark:border-zinc-800">
                <p className="px-1.5 pt-1 pb-0.5 text-[11px] font-semibold text-zinc-500">En actas, resúmenes y transcripciones de apoyo</p>
                {documentHits.map((hit) => (
                  <button
                    key={hit.outputId}
                    type="button"
                    onClick={() =>
                      hit.kind === "transcript" ? void useLibraryStore.getState().selectSession(hit.sessionId) : openDocument(hit.sessionId, hit.outputId)
                    }
                    className="block w-full rounded-md px-2 py-2 text-left hover:bg-zinc-100 dark:hover:bg-zinc-800"
                    title={hit.kind === "transcript" ? "Abrir la sesión (está en su pestaña «Transcripciones»)" : "Abrir el documento en el Asistente IA"}
                  >
                    <div className="flex items-center gap-2 text-xs">
                      {hit.kind === "transcript" ? (
                        <GitCompare className="h-3.5 w-3.5 shrink-0 text-peer-600 dark:text-peer-400" />
                      ) : (
                        <FileText className="h-3.5 w-3.5 shrink-0 text-accent-600 dark:text-accent-400" />
                      )}
                      <span className="truncate font-semibold text-zinc-800 dark:text-zinc-100">{hit.documentTitle}</span>
                      <span className="ml-auto shrink-0 truncate text-[11px] text-zinc-400">{hit.sessionTitle}</span>
                    </div>
                    <p className="mt-0.5 line-clamp-2 text-xs leading-relaxed text-zinc-600 dark:text-zinc-400">
                      <Highlighted snippet={hit.snippet} />
                    </p>
                  </button>
                ))}
                {searchHits.length > 0 && (
                  <p className="px-1.5 pt-2 pb-0.5 text-[11px] font-semibold text-zinc-500">En las transcripciones</p>
                )}
              </div>
            )}
            {searchMode === "hybrid"
              ? hybridHits.map((hit, i) => (
                  <button
                    key={`${hit.sessionId}-${hit.startMs}-${i}`}
                    type="button"
                    onClick={() => void selectSession(hit.sessionId, hit.startMs)}
                    className="block w-full rounded-md px-2 py-2 text-left hover:bg-zinc-100 dark:hover:bg-zinc-800"
                  >
                    <div className="flex items-center gap-2 text-xs">
                      <span className="truncate font-semibold text-zinc-800 dark:text-zinc-100">{hit.sessionTitle}</span>
                      <span className="timestamp ml-auto shrink-0 text-accent-700 dark:text-accent-300">{hit.timestampLabel}</span>
                    </div>
                    <p className="mt-0.5 line-clamp-2 text-xs text-zinc-600 dark:text-zinc-400">{hit.excerpt}</p>
                  </button>
                ))
              : searchHits.map((hit) => (
                  <button
                    key={hit.segmentId}
                    type="button"
                    onClick={() => void selectSession(hit.sessionId, hit.startMs)}
                    className={`block w-full rounded-md px-2 py-2 text-left hover:bg-zinc-100 dark:hover:bg-zinc-800 ${
                      hit.sessionId === selectedSessionId ? "bg-zinc-100 dark:bg-zinc-800/70" : ""
                    }`}
                  >
                    <div className="flex items-center gap-2 text-xs">
                      <span className="truncate font-semibold text-zinc-800 dark:text-zinc-100">{hit.sessionTitle}</span>
                      <span className="timestamp ml-auto shrink-0 text-accent-700 dark:text-accent-300">{formatShortClock(hit.startMs)}</span>
                    </div>
                    <p className="mt-0.5 line-clamp-3 text-xs leading-relaxed text-zinc-600 dark:text-zinc-400">
                      {hit.speakerLabel && <span className="font-medium text-zinc-500">{hit.speakerLabel}: </span>}
                      <Highlighted snippet={hit.snippet} />
                    </p>
                  </button>
                ))}
            {!searching && (searchMode === "hybrid" ? hybridHits.length : searchHits.length + documentHits.length) === 0 && (
              <EmptyState icon={Search} title="Sin coincidencias">
                {searchMode === "hybrid"
                  ? "Si nunca has indexado la biblioteca, hazlo desde Asistente IA → Toda la biblioteca."
                  : "Prueba con otras palabras o cambia a «Por significado»."}
              </EmptyState>
            )}
          </div>
        ) : sessions.length === 0 && !loadingList ? (
          <EmptyState icon={inTrash ? Trash2 : inArchive ? Archive : FileText} title={inTrash ? "La papelera está vacía" : inArchive ? "No hay sesiones archivadas" : "No hay sesiones aquí"}>
            {inTrash
              ? "Lo que borres llega aquí primero, por si te equivocas."
              : inArchive
                ? "Archiva las sesiones que ya no necesitas a mano: no se borran y puedes recuperarlas."
                : "Las grabaciones y archivos que transcribas aparecerán en esta lista."}
          </EmptyState>
        ) : (
          grouped.map((group) => (
            <div key={group.label}>
              <p className="sticky top-0 z-10 bg-white/95 px-3 pt-2.5 pb-1 text-[11px] font-semibold text-zinc-500 backdrop-blur dark:bg-zinc-900/95 dark:text-zinc-400">
                {group.label}
              </p>
              <div className="px-1.5 pb-1">
                {group.items.map((s) => {
                  const selected = s.id === selectedSessionId;
                  const checked = checkedIds.includes(s.id);
                  return (
                    <div
                      key={s.id}
                      draggable={!inTrash}
                      onDragStart={(e) => {
                        const ids = checked ? checkedIds : [s.id];
                        setDraggedSessions(e, ids);
                      }}
                      onClick={(e) => {
                        if (e.ctrlKey || e.metaKey) toggleChecked(s.id);
                        else if (e.shiftKey) toggleChecked(s.id, true);
                        else if (selecting) toggleChecked(s.id);
                        else void selectSession(s.id);
                      }}
                      aria-current={selected ? "true" : undefined}
                      className={`group relative flex w-full cursor-pointer gap-2 rounded-md px-2 py-2 text-left transition-colors ${
                        checked
                          ? "bg-accent-100/70 dark:bg-accent-900/40"
                          : selected
                            ? "bg-accent-50 dark:bg-accent-950/50"
                            : "hover:bg-zinc-100 dark:hover:bg-zinc-800/70"
                      }`}
                    >
                      {selected && !checked && <span className="absolute top-2 bottom-2 left-0 w-[3px] rounded-full bg-accent-600" />}
                      <button
                        type="button"
                        onClick={(e) => {
                          e.stopPropagation();
                          toggleChecked(s.id, e.shiftKey);
                        }}
                        className={`mt-0.5 shrink-0 text-zinc-400 hover:text-accent-700 ${
                          selecting || checked ? "" : "opacity-0 group-hover:opacity-100"
                        }`}
                        title="Seleccionar (Mayús para un rango)"
                        aria-label="Seleccionar sesión"
                      >
                        {checked ? <CheckSquare className="h-4 w-4 text-accent-600" /> : <Square className="h-4 w-4" />}
                      </button>
                      <div className="min-w-0 flex-1">
                        <div className="flex items-start gap-1.5">
                          <span
                            className={`line-clamp-2 flex-1 text-[13px] leading-snug font-medium ${
                              selected ? "text-accent-900 dark:text-accent-50" : "text-zinc-800 dark:text-zinc-100"
                            }`}
                          >
                            {s.title}
                          </span>
                          {s.isFavorite && <Star className="mt-0.5 h-3 w-3 shrink-0 fill-amber-400 text-amber-500" />}
                        </div>
                        <div className="mt-0.5 flex flex-wrap items-center gap-x-1.5 gap-y-0.5 text-[11px] text-zinc-500 dark:text-zinc-400">
                          <span>{formatTime(s.startedAt)}</span>
                          <span className="text-zinc-300 dark:text-zinc-600">|</span>
                          <span className="shrink-0">{formatDuration(s.durationMs)}</span>
                          <span className="text-zinc-300 dark:text-zinc-600">|</span>
                          <span className="shrink-0">{CAPTURE_MODE_LABEL[s.captureMode] ?? s.captureMode}</span>
                          {!s.endedAt && <span className="chip ml-auto shrink-0 bg-red-100 text-red-700 dark:bg-red-950 dark:text-red-300">En curso</span>}
                          {s.endedAt && (s.gapCount ?? 0) > 0 && (
                            <span className="chip ml-auto shrink-0 bg-amber-100 text-amber-800 dark:bg-amber-950 dark:text-amber-300" title="Hay tramos sin transcribir">
                              Incompleta
                            </span>
                          )}
                          {/* Edited by hand (also when lines were removed): a good sign, not a problem. */}
                          {s.editedAt && (
                            <span
                              className={`chip shrink-0 bg-emerald-100 text-emerald-800 dark:bg-emerald-950 dark:text-emerald-300 ${
                                s.endedAt && (s.gapCount ?? 0) > 0 ? "" : "ml-auto"
                              }`}
                              title={(s.removedLines ?? 0) > 0 ? "Revisada a mano: se han corregido o eliminado partes" : "Revisada a mano: se han corregido líneas"}
                            >
                              Modificada
                            </span>
                          )}
                          {s.endedAt && s.segmentCount === 0 && s.audioPath && (
                            <span className="chip ml-auto shrink-0 bg-amber-100 text-amber-800 dark:bg-amber-950 dark:text-amber-300">Sin transcribir</span>
                          )}
                        </div>
                        {s.tags.length > 0 && (
                          <div className="mt-1 flex flex-wrap gap-1">
                            {s.tags.map((t) => (
                              <span key={t.id} className="text-[10px] font-medium text-zinc-500 dark:text-zinc-400">
                                #{t.name}
                              </span>
                            ))}
                          </div>
                        )}
                      </div>
                    </div>
                  );
                })}
              </div>
            </div>
          ))
        )}
        {/* A full page means there may be older sessions that are not loaded yet. */}
        {!searching && !searchQuery.trim() && sessions.length >= pageSize && (
          <div className="px-3 py-3 text-center">
            <p className="mb-1.5 text-[11px] text-zinc-500">Se muestran las {sessions.length} sesiones más recientes.</p>
            <button type="button" className="btn btn-sm" disabled={loadingList} onClick={() => void showMore()}>
              {loadingList ? <Spinner /> : null}
              Mostrar más antiguas
            </button>
          </div>
        )}
      </div>
    </div>
  );
}
