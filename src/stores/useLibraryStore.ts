import { create } from "zustand";
import { newJobId, useJobsStore } from "./useJobsStore";
import { useActivityStore } from "./useActivityStore";
import { enqueueGaps, enqueueRetranscribe } from "../lib/tauri";
import {
  archiveSessions,
  deleteSessionsAudio,
  deleteSessionsPermanently,
  emptyTrash,
  finalizeStuckSession,
  moveSessionsToFolder,
  restoreSessions,
  revealSessionAudio,
  retranscribeSession,
  cancelJob,
  transcribePendingGaps,
  tagSessions,
  setTagsOnSessions,
  trashSessions,
  createFolder,
  createNote,
  createTag,
  deleteFolder,
  deleteNote,
  deleteSegment,
  deleteSegments,
  deleteTag,
  exportSessionContent,
  exportSessionToFile,
  formatTauriError,
  getSessionDetail,
  listFolders,
  listSessions,
  listTags,
  mergeSegments,
  renameSpeaker,
  searchDocuments,
  searchHybridRag,
  searchTranscripts,
  setSessionTags,
  splitSegment,
  updateFolder,
  updateNote,
  updateSegment,
  updateSession,
} from "../lib/tauri";
import type {
  BatchResult,
  DocumentSearchHit,
  ExportFormat,
  ExportOptions,
  LibraryView,
  FolderRecord,
  RagCitation,
  SearchHit,
  SessionDetail,
  SessionFilter,
  SessionSummaryRecord,
  TagRecord,
} from "../types";

export type LibrarySearchMode = "fts5" | "hybrid";

/** Which collection the session list shows. Exactly one is active at a time. */
export type LibraryCollection =
  | { kind: "all" }
  | { kind: "favorites" }
  | { kind: "unfiled" }
  | { kind: "folder"; folderId: string }
  | { kind: "archived" }
  | { kind: "trash" };

export const DEFAULT_EXPORT_OPTIONS: ExportOptions = {
  includeHeader: true,
  includeTimestamps: false,
  includeSpeakers: true,
  includeNotes: false,
};

interface LibraryStoreState {
  folders: FolderRecord[];
  tags: TagRecord[];
  sessions: SessionSummaryRecord[];
  selectedSessionId: string | null;
  activeDetail: SessionDetail | null;
  collection: LibraryCollection;
  tagFilter: string | null;
  titleFilter: string;
  searchQuery: string;
  searchMode: LibrarySearchMode;
  searchHits: SearchHit[];
  documentHits: DocumentSearchHit[];
  hybridHits: RagCitation[];
  searching: boolean;
  loadingList: boolean;
  loadingDetail: boolean;
  pendingSeekMs: number | null;
  notice: string | null;
  error: string | null;
  /** Sessions ticked for batch actions. */
  checkedIds: string[];
  /** How many sessions the list asks for (grows with "Mostrar más"). */
  pageSize: number;
  /** Loads the next page of older sessions. */
  showMore: () => Promise<void>;
  exportOptions: ExportOptions;
  retranscribing: boolean;
  /** Id of the retranscription running now, to follow its progress or cancel it. */
  retranscribingJobId: string | null;
  cancelRetranscribe: () => Promise<void>;
  /** Session being retranscribed, so the busy state does not leak to other sessions. */
  retranscribingSessionId: string | null;

  loadAll: () => Promise<void>;
  toggleChecked: (id: string, range?: boolean) => void;
  setChecked: (ids: string[]) => void;
  clearChecked: () => void;
  setExportOptions: (patch: Partial<ExportOptions>) => void;
  batch: (
    action: "trash" | "restore" | "archive" | "unarchive" | "deletePermanently" | "deleteAudio",
    ids?: string[]
  ) => Promise<void>;
  emptyTrashAction: () => Promise<void>;
  moveToFolder: (ids: string[], folderId: string | null) => Promise<void>;
  tagMany: (ids: string[], tagId: string) => Promise<void>;
  /** Several tags added and/or removed on several sessions at once. */
  setTagsMany: (ids: string[], add: string[], remove: string[]) => Promise<void>;
  finalizeStuck: (sessionId: string) => Promise<void>;
  revealAudio: (sessionId: string | null) => Promise<void>;
  retranscribe: (params: {
    sessionId: string;
    modelId: string;
    language?: string | null;
    initialPrompt?: string | null;
    enableDiarization?: boolean;
  }) => Promise<boolean>;
  /** Transcribes the stretches left without text (live transcription was stopped). */
  transcribeGaps: (params: { sessionId: string; modelId: string; language?: string | null }) => Promise<boolean>;
  /** Same as `retranscribe`/`transcribeGaps` but run right away, outside the queue. */
  retranscribeNow: (params: {
    sessionId: string;
    modelId: string;
    language?: string | null;
    initialPrompt?: string | null;
    enableDiarization?: boolean;
  }) => Promise<boolean>;
  transcribeGapsNow: (params: { sessionId: string; modelId: string; language?: string | null }) => Promise<boolean>;
  refreshList: () => Promise<void>;
  setCollection: (collection: LibraryCollection) => Promise<void>;
  setTagFilter: (tagId: string | null) => Promise<void>;
  setTitleFilter: (title: string) => Promise<void>;
  selectSession: (sessionId: string, seekMs?: number | null) => Promise<void>;
  consumePendingSeek: () => void;
  refreshActiveDetail: () => Promise<void>;

  createFolderAction: (params: {
    name: string;
    vocabularyPrompt?: string | null;
    color?: string | null;
  }) => Promise<void>;
  /** Creates a folder from a picker and returns it (null if it failed), without a notice. */
  createFolderQuick: (name: string) => Promise<FolderRecord | null>;
  updateFolderAction: (params: {
    folderId: string;
    name: string;
    vocabularyPrompt?: string | null;
    color?: string | null;
  }) => Promise<void>;
  deleteFolderAction: (folderId: string) => Promise<void>;

  createTagAction: (name: string) => Promise<TagRecord | null>;
  deleteTagAction: (tagId: string) => Promise<void>;
  setSessionTagsAction: (sessionId: string, tagIds: string[]) => Promise<void>;

  updateSessionMeta: (
    sessionId: string,
    patch: {
      title?: string;
      folderId?: string | null;
      summary?: string | null;
      isFavorite?: boolean;
    }
  ) => Promise<void>;
  deleteSessionAction: (sessionId: string) => Promise<void>;

  saveSegmentEdit: (
    segmentId: number,
    text: string,
    speakerLabel?: string | null
  ) => Promise<boolean>;
  deleteSegmentAction: (segmentId: number) => Promise<void>;
  /** Deletes several lines in one go. Returns how many were deleted. */
  deleteSegmentsAction: (sessionId: string, segmentIds: number[], gapIds?: number[]) => Promise<number>;
  renameSpeakerAction: (
    sessionId: string,
    oldSpeaker: string,
    newSpeaker: string
  ) => Promise<void>;
  mergeSegmentsAction: (sessionId: string, segmentIds: number[]) => Promise<void>;
  splitSegmentAction: (segmentId: number, splitCharIndex: number) => Promise<void>;

  addNoteAction: (sessionId: string, timestampMs: number, content: string) => Promise<void>;
  updateNoteAction: (noteId: string, content: string) => Promise<void>;
  deleteNoteAction: (noteId: string) => Promise<void>;

  runSearch: (query: string) => Promise<void>;
  setSearchQuery: (query: string) => void;
  setSearchMode: (mode: LibrarySearchMode) => Promise<void>;
  clearSearch: () => void;

  copyExport: (sessionId: string, format: ExportFormat, options?: ExportOptions) => Promise<void>;
  saveExportFile: (
    sessionId: string,
    format: ExportFormat,
    outputPath?: string | null,
    options?: ExportOptions
  ) => Promise<void>;
  clearMessages: () => void;
}

/** Sessions loaded per page; "Mostrar más" adds another page. */
export const LIBRARY_PAGE = 500;

function buildFilter(s: {
  collection: LibraryCollection;
  tagFilter: string | null;
  titleFilter: string;
  pageSize: number;
}): SessionFilter {
  const view: LibraryView =
    s.collection.kind === "archived" ? "archived" : s.collection.kind === "trash" ? "trash" : "active";
  const filter: SessionFilter = { limit: s.pageSize, view };
  if (s.collection.kind === "favorites") filter.favoriteOnly = true;
  if (s.collection.kind === "unfiled") filter.unfiledOnly = true;
  if (s.collection.kind === "folder") filter.folderId = s.collection.folderId;
  if (s.tagFilter) filter.tagId = s.tagFilter;
  if (s.titleFilter.trim()) filter.searchTitle = s.titleFilter.trim();
  return filter;
}

const EXPORT_OPTIONS_KEY = "transcriptor.export-options";

function loadExportOptions(): ExportOptions {
  try {
    const raw = window.localStorage.getItem(EXPORT_OPTIONS_KEY);
    return raw ? { ...DEFAULT_EXPORT_OPTIONS, ...JSON.parse(raw) } : DEFAULT_EXPORT_OPTIONS;
  } catch {
    return DEFAULT_EXPORT_OPTIONS;
  }
}

function saveExportOptions(opts: ExportOptions) {
  try {
    window.localStorage.setItem(EXPORT_OPTIONS_KEY, JSON.stringify(opts));
  } catch {
    // Ignore storage quota errors.
  }
}

// Monotonic tokens to drop out-of-order responses when the user clicks fast.
let listToken = 0;
let detailToken = 0;
let searchToken = 0;

export const useLibraryStore = create<LibraryStoreState>((set, get) => {
  /** Runs a mutation, then refreshes the detail + list. Returns success. */
  const mutate = async (
    action: () => Promise<unknown>,
    notice?: string
  ): Promise<boolean> => {
    set({ error: null });
    try {
      await action();
      await get().refreshActiveDetail();
      if (notice) set({ notice });
      return true;
    } catch (err) {
      set({ error: formatTauriError(err) });
      return false;
    }
  };

  return {
    folders: [],
    tags: [],
    sessions: [],
    selectedSessionId: null,
    activeDetail: null,
    collection: { kind: "all" },
    tagFilter: null,
    titleFilter: "",
    searchQuery: "",
    searchMode: "fts5",
    searchHits: [],
    documentHits: [],
    hybridHits: [],
    searching: false,
    loadingList: false,
    loadingDetail: false,
    pendingSeekMs: null,
    notice: null,
    error: null,
    checkedIds: [],
    pageSize: LIBRARY_PAGE,
    showMore: async () => {
      set({ pageSize: get().pageSize + LIBRARY_PAGE });
      await get().refreshList();
    },
    exportOptions: loadExportOptions(),
    retranscribing: false,
    retranscribingJobId: null,
    retranscribingSessionId: null,

    toggleChecked: (id, range = false) => {
      const { checkedIds, sessions } = get();
      if (range && checkedIds.length > 0) {
        const last = checkedIds[checkedIds.length - 1];
        const a = sessions.findIndex((s) => s.id === last);
        const b = sessions.findIndex((s) => s.id === id);
        if (a >= 0 && b >= 0) {
          const [from, to] = a < b ? [a, b] : [b, a];
          const span = sessions.slice(from, to + 1).map((s) => s.id);
          set({ checkedIds: Array.from(new Set([...checkedIds, ...span])) });
          return;
        }
      }
      set({
        checkedIds: checkedIds.includes(id) ? checkedIds.filter((x) => x !== id) : [...checkedIds, id],
      });
    },
    setChecked: (checkedIds) => set({ checkedIds }),
    clearChecked: () => set({ checkedIds: [] }),

    setExportOptions: (patch) => {
      const exportOptions = { ...get().exportOptions, ...patch };
      saveExportOptions(exportOptions);
      set({ exportOptions });
    },

    batch: async (action, ids) => {
      const targets = ids ?? get().checkedIds;
      if (targets.length === 0) return;
      set({ error: null });
      try {
        let res: BatchResult;
        switch (action) {
          case "trash":
            res = await trashSessions(targets);
            break;
          case "restore":
            res = await restoreSessions(targets);
            break;
          case "archive":
            res = await archiveSessions(targets, true);
            break;
          case "unarchive":
            res = await archiveSessions(targets, false);
            break;
          case "deletePermanently":
            res = await deleteSessionsPermanently(targets);
            break;
          case "deleteAudio":
            res = await deleteSessionsAudio(targets);
            break;
        }
        const n = targets.length;
        const plural = n === 1 ? "sesión" : "sesiones";
        const messages: Record<typeof action, string> = {
          trash: `${n} ${plural} en la papelera.`,
          restore: `${n} ${plural} restaurada${n === 1 ? "" : "s"}.`,
          archive: `${n} ${plural} archivada${n === 1 ? "" : "s"}.`,
          unarchive: `${n} ${plural} de vuelta en la biblioteca.`,
          deletePermanently: `${n} ${plural} eliminada${n === 1 ? "" : "s"} definitivamente.`,
          deleteAudio: `Audio borrado de ${res.affected} ${res.affected === 1 ? "sesión" : "sesiones"}.`,
        };
        // Selection leaves the current view for every action except deleting audio.
        const leavesView = action !== "deleteAudio";
        const selected = get().selectedSessionId;
        set({ checkedIds: get().checkedIds.filter((id) => !targets.includes(id)) });
        if (leavesView && selected && targets.includes(selected)) {
          set({ selectedSessionId: null, activeDetail: null });
        }
        await get().refreshActiveDetail();
        set({ notice: messages[action] });
      } catch (err) {
        set({ error: formatTauriError(err) });
      }
    },

    emptyTrashAction: async () => {
      set({ error: null });
      try {
        const res = await emptyTrash();
        set({ selectedSessionId: null, activeDetail: null, checkedIds: [] });
        await get().refreshList();
        set({ notice: `Papelera vaciada (${res.affected} sesiones).` });
      } catch (err) {
        set({ error: formatTauriError(err) });
      }
    },

    moveToFolder: async (ids, folderId) => {
      const name = folderId ? get().folders.find((f) => f.id === folderId)?.name : "Sin carpeta";
      await mutate(
        () => moveSessionsToFolder(ids, folderId),
        `${ids.length === 1 ? "Sesión movida" : `${ids.length} sesiones movidas`} a «${name ?? "carpeta"}».`
      );
    },

    tagMany: async (ids, tagId) => {
      const tag = get().tags.find((t) => t.id === tagId);
      await mutate(() => tagSessions(ids, tagId), `Etiqueta #${tag?.name ?? ""} añadida.`);
    },

    setTagsMany: async (ids, add, remove) => {
      const names = (list: string[]) => list.map((id) => `#${get().tags.find((t) => t.id === id)?.name ?? ""}`).join(" ");
      const parts = [
        add.length ? `añadidas ${names(add)}` : "",
        remove.length ? `quitadas ${names(remove)}` : "",
      ].filter(Boolean);
      await mutate(
        () => setTagsOnSessions(ids, add, remove),
        `${ids.length === 1 ? "1 sesión" : `${ids.length} sesiones`}: ${parts.join(", ")}.`
      );
    },

    finalizeStuck: async (sessionId) => {
      await mutate(() => finalizeStuckSession(sessionId), "Sesión marcada como terminada.");
    },

    revealAudio: async (sessionId) => {
      try {
        await revealSessionAudio(sessionId);
      } catch (err) {
        set({ error: formatTauriError(err) });
      }
    },

    retranscribe: async (params) => {
      // Queued in the activity list: it runs after what is already waiting, and can be
      // paused, reordered or cancelled from there. The session shows the state meanwhile.
      try {
        await enqueueRetranscribe({
          sessionId: params.sessionId,
          modelId: params.modelId,
          language: params.language ?? null,
          initialPrompt: params.initialPrompt ?? null,
          enableDiarization: params.enableDiarization ?? false,
        });
        void useActivityStore.getState().refresh();
        set({ notice: "Añadida a Actividad: se transcribirá cuando le toque." });
        return true;
      } catch (err) {
        set({ error: formatTauriError(err) });
        return false;
      }
    },

    retranscribeNow: async (params) => {
      const jobId = newJobId();
      set({ retranscribing: true, retranscribingSessionId: params.sessionId, retranscribingJobId: jobId, error: null });
      try {
        const detail = await retranscribeSession({ ...params, jobId });
        if (get().selectedSessionId === params.sessionId) set({ activeDetail: detail });
        await get().refreshList();
        set({ retranscribing: false, retranscribingSessionId: null, retranscribingJobId: null, notice: `Transcripción nueva: ${detail.segments.length} fragmentos.` });
        return true;
      } catch (err) {
        const cancelled = useJobsStore.getState().jobs[jobId]?.phase === "cancelled";
        set({
          retranscribing: false,
          retranscribingSessionId: null,
          retranscribingJobId: null,
          error: cancelled ? null : formatTauriError(err),
          notice: cancelled ? "Cancelado: la transcripción anterior se ha conservado." : get().notice,
        });
        return false;
      } finally {
        useJobsStore.getState().forget(jobId);
      }
    },

    cancelRetranscribe: async () => {
      const id = get().retranscribingJobId;
      if (id) await cancelJob(id).catch(() => false);
    },

    transcribeGaps: async (params) => {
      try {
        await enqueueGaps({ sessionId: params.sessionId, modelId: params.modelId, language: params.language ?? null });
        void useActivityStore.getState().refresh();
        set({ notice: "Tramos pendientes añadidos a Actividad." });
        return true;
      } catch (err) {
        set({ error: formatTauriError(err) });
        return false;
      }
    },

    transcribeGapsNow: async (params) => {
      const jobId = newJobId();
      set({ retranscribing: true, retranscribingSessionId: params.sessionId, retranscribingJobId: jobId, error: null });
      try {
        const r = await transcribePendingGaps({ ...params, jobId });
        if (get().selectedSessionId === params.sessionId) await get().refreshActiveDetail();
        await get().refreshList();
        const cancelled = useJobsStore.getState().jobs[jobId]?.phase === "cancelled";
        set({
          retranscribing: false,
          retranscribingSessionId: null,
          retranscribingJobId: null,
          notice: cancelled
            ? `Cancelado: ${r.gapsDone} tramos hechos (${r.segmentsAdded} fragmentos), ${r.gapsLeft} siguen pendientes.`
            : `Tramos completados: ${r.segmentsAdded} fragmentos nuevos.`,
        });
        return !cancelled;
      } catch (err) {
        const cancelled = useJobsStore.getState().jobs[jobId]?.phase === "cancelled";
        if (get().selectedSessionId === params.sessionId) await get().refreshActiveDetail();
        set({
          retranscribing: false,
          retranscribingSessionId: null,
          retranscribingJobId: null,
          error: cancelled ? null : formatTauriError(err),
          notice: cancelled ? "Cancelado: los tramos siguen pendientes." : get().notice,
        });
        return false;
      } finally {
        useJobsStore.getState().forget(jobId);
      }
    },

    loadAll: async () => {
      const token = ++listToken;
      set({ loadingList: true });
      try {
        const [folders, tags, sessions] = await Promise.all([
          listFolders(),
          listTags(),
          listSessions(buildFilter(get())),
        ]);
        if (token !== listToken) return;
        // The selection only ever holds sessions that are on screen: after a move, an
        // archive or a filter change, hidden ones must not stay ticked, or the next batch
        // action (trash, delete audio…) would hit sessions the user cannot see.
        const visible = new Set(sessions.map((x) => x.id));
        set({
          folders,
          tags,
          sessions,
          loadingList: false,
          checkedIds: get().checkedIds.filter((id) => visible.has(id)),
        });

        const selected = get().selectedSessionId;
        if (selected) {
          // Keep the selection even if it is outside the current filter.
          if (!get().activeDetail || get().activeDetail?.session.id !== selected) {
            await get().selectSession(selected);
          }
        } else if (sessions[0]) {
          await get().selectSession(sessions[0].id);
        }
      } catch (err) {
        if (token !== listToken) return;
        set({ loadingList: false, error: formatTauriError(err) });
      }
    },

    refreshList: async () => {
      const token = ++listToken;
      set({ loadingList: true });
      try {
        const [folders, tags, sessions] = await Promise.all([
          listFolders(),
          listTags(),
          listSessions(buildFilter(get())),
        ]);
        if (token !== listToken) return;
        // The selection only ever holds sessions that are on screen: after a move, an
        // archive or a filter change, hidden ones must not stay ticked, or the next batch
        // action (trash, delete audio…) would hit sessions the user cannot see.
        const visible = new Set(sessions.map((x) => x.id));
        set({
          folders,
          tags,
          sessions,
          loadingList: false,
          checkedIds: get().checkedIds.filter((id) => visible.has(id)),
        });
      } catch (err) {
        if (token !== listToken) return;
        set({ loadingList: false, error: formatTauriError(err) });
      }
    },

    setCollection: async (collection) => {
      set({ collection, checkedIds: [], pageSize: LIBRARY_PAGE });
      await get().refreshList();
    },

    setTagFilter: async (tagFilter) => {
      set({ tagFilter });
      await get().refreshList();
    },

    setTitleFilter: async (titleFilter) => {
      set({ titleFilter });
      await get().refreshList();
    },

    selectSession: async (sessionId, seekMs = null) => {
      const token = ++detailToken;
      set({
        selectedSessionId: sessionId,
        loadingDetail: true,
        pendingSeekMs: seekMs ?? null,
      });
      try {
        const activeDetail = await getSessionDetail(sessionId);
        if (token !== detailToken) return;
        set({ activeDetail, loadingDetail: false });
      } catch (err) {
        if (token !== detailToken) return;
        set({
          loadingDetail: false,
          activeDetail: null,
          selectedSessionId: null,
          error: formatTauriError(err),
        });
      }
    },

    consumePendingSeek: () => set({ pendingSeekMs: null }),

    refreshActiveDetail: async () => {
      const id = get().selectedSessionId;
      const listPromise = get().refreshList();
      if (!id) {
        await listPromise;
        return;
      }
      const token = ++detailToken;
      try {
        const activeDetail = await getSessionDetail(id);
        if (token === detailToken) set({ activeDetail });
      } catch (err) {
        set({ error: formatTauriError(err) });
      }
      await listPromise;
    },

    createFolderAction: async ({ name, vocabularyPrompt, color }) => {
      await mutate(
        () => createFolder({ name, vocabularyPrompt, color }),
        `Carpeta «${name.trim()}» creada.`
      );
    },

    createFolderQuick: async (name) => {
      const clean = name.trim();
      if (!clean) return null;
      const existing = get().folders.find((f) => f.name.toLowerCase() === clean.toLowerCase());
      if (existing) return existing;
      set({ error: null });
      try {
        const folder = await createFolder({ name: clean });
        set({ folders: await listFolders() });
        return folder;
      } catch (err) {
        set({ error: formatTauriError(err) });
        return null;
      }
    },

    updateFolderAction: async (params) => {
      const parent = get().folders.find((f) => f.id === params.folderId)?.parentId ?? null;
      await mutate(() => updateFolder({ ...params, parentId: parent }), "Carpeta actualizada.");
    },

    deleteFolderAction: async (folderId) => {
      const c = get().collection;
      if (c.kind === "folder" && c.folderId === folderId) {
        set({ collection: { kind: "all" } });
      }
      await mutate(() => deleteFolder(folderId), "Carpeta eliminada. Sus sesiones pasan a «Sin carpeta».");
    },

    createTagAction: async (name) => {
      set({ error: null });
      try {
        const tag = await createTag(name);
        set({ tags: await listTags() });
        return tag;
      } catch (err) {
        set({ error: formatTauriError(err) });
        return null;
      }
    },

    deleteTagAction: async (tagId) => {
      if (get().tagFilter === tagId) set({ tagFilter: null });
      await mutate(() => deleteTag(tagId), "Etiqueta eliminada.");
    },

    setSessionTagsAction: async (sessionId, tagIds) => {
      await mutate(() => setSessionTags(sessionId, tagIds));
    },

    updateSessionMeta: async (sessionId, patch) => {
      await mutate(() => updateSession(sessionId, patch));
    },

    deleteSessionAction: async (sessionId) => {
      set({ error: null });
      try {
        await trashSessions([sessionId]);
        const remaining = get().sessions.filter((s) => s.id !== sessionId);
        if (get().selectedSessionId === sessionId) {
          const idx = get().sessions.findIndex((s) => s.id === sessionId);
          const next = remaining[Math.min(Math.max(idx, 0), remaining.length - 1)];
          set({ selectedSessionId: null, activeDetail: null, sessions: remaining });
          if (next) await get().selectSession(next.id);
        }
        await get().refreshList();
        set({ notice: "Sesión movida a la papelera. Puedes restaurarla desde «Papelera»." });
      } catch (err) {
        set({ error: formatTauriError(err) });
      }
    },

    saveSegmentEdit: async (segmentId, text, speakerLabel) =>
      mutate(() => updateSegment({ segmentId, text, speakerLabel })),

    deleteSegmentAction: async (segmentId) => {
      await mutate(() => deleteSegment(segmentId));
    },

    deleteSegmentsAction: async (sessionId, segmentIds, gapIds = []) => {
      set({ error: null });
      try {
        const n = await deleteSegments(sessionId, segmentIds, gapIds);
        await get().refreshActiveDetail();
        await get().refreshList();
        set({ notice: n === 1 ? "Línea eliminada." : `${n} líneas eliminadas.` });
        return n;
      } catch (err) {
        set({ error: formatTauriError(err) });
        return 0;
      }
    },

    renameSpeakerAction: async (sessionId, oldSpeaker, newSpeaker) => {
      set({ error: null });
      try {
        const count = await renameSpeaker({ sessionId, oldSpeaker, newSpeaker });
        await get().refreshActiveDetail();
        set({
          notice: `«${oldSpeaker}» renombrado a «${newSpeaker.trim()}» en ${count} fragmentos.`,
        });
      } catch (err) {
        set({ error: formatTauriError(err) });
      }
    },

    mergeSegmentsAction: async (sessionId, segmentIds) => {
      await mutate(() => mergeSegments(sessionId, segmentIds), "Fragmentos unidos.");
    },

    splitSegmentAction: async (segmentId, splitCharIndex) => {
      await mutate(() => splitSegment(segmentId, splitCharIndex), "Fragmento dividido.");
    },

    addNoteAction: async (sessionId, timestampMs, content) => {
      await mutate(() => createNote({ sessionId, timestampMs, content }));
    },

    updateNoteAction: async (noteId, content) => {
      await mutate(() => updateNote(noteId, content));
    },

    deleteNoteAction: async (noteId) => {
      await mutate(() => deleteNote(noteId));
    },

    setSearchQuery: (searchQuery) => {
      set({ searchQuery });
      if (!searchQuery.trim()) {
        searchToken++;
        set({ searchHits: [], documentHits: [], hybridHits: [], searching: false });
      }
    },

    runSearch: async (query) => {
      const trimmed = query.trim();
      const token = ++searchToken;
      if (!trimmed) {
        set({ searchHits: [], documentHits: [], hybridHits: [], searching: false });
        return;
      }
      set({ searching: true });
      try {
        const { collection, tagFilter, searchMode } = get();
        const searchFilters = {
          folderId: collection.kind === "folder" ? collection.folderId : null,
          tagId: tagFilter,
          limit: 60,
        };
        if (searchMode === "hybrid") {
          const hybridHits = await searchHybridRag(trimmed, searchFilters, 25);
          if (token === searchToken) set({ hybridHits, searchHits: [], searching: false });
        } else {
          const [searchHits, documentHits] = await Promise.all([
            searchTranscripts(trimmed, searchFilters),
            searchDocuments(trimmed, { ...searchFilters, limit: 20 }).catch(() => [] as DocumentSearchHit[]),
          ]);
          if (token === searchToken) set({ searchHits, documentHits, hybridHits: [], searching: false });
        }
      } catch (err) {
        if (token === searchToken) set({ searching: false, error: formatTauriError(err) });
      }
    },

    setSearchMode: async (searchMode) => {
      set({ searchMode });
      if (get().searchQuery.trim()) {
        await get().runSearch(get().searchQuery);
      }
    },

    clearSearch: () => {
      searchToken++;
      set({ searchQuery: "", searchHits: [], documentHits: [], hybridHits: [], searching: false });
    },

    copyExport: async (sessionId, format, options) => {
      set({ error: null });
      try {
        const output = await exportSessionContent(sessionId, format, options ?? get().exportOptions);
        await navigator.clipboard.writeText(output.content);
        set({ notice: `Transcripción copiada como ${output.format.toUpperCase()}.` });
      } catch (err) {
        set({ error: formatTauriError(err) });
      }
    },

    saveExportFile: async (sessionId, format, outputPath, options) => {
      set({ error: null });
      try {
        const savedPath = await exportSessionToFile(
          sessionId,
          format,
          outputPath ?? null,
          options ?? get().exportOptions
        );
        set({ notice: `Guardado en ${savedPath}` });
      } catch (err) {
        set({ error: formatTauriError(err) });
      }
    },

    clearMessages: () => set({ notice: null, error: null }),
  };
});
