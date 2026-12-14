import { create } from "zustand";
import { makeRequestId } from "../lib/format";
import {
  cancelAiStream,
  clearGlobalRagChat,
  createLibraryConversation,
  deleteLibraryConversation,
  exportLibraryConversation,
  listLibraryConversations,
  updateLibraryConversation,
  formatTauriError,
  getEmbeddingSettings,
  getRagIndexStats,
  indexSingleSession,
  listGlobalRagMessages,
  reindexAllSessions,
  saveEmbeddingSettings,
  streamGlobalRagChat,
} from "../lib/tauri";
import type { LibraryConversationRecord } from "../lib/tauri";
import type {
  AiStreamDeltaEvent,
  AiStreamDoneEvent,
  AiStreamErrorEvent,
  EmbeddingSettingsRecord,
  GlobalChatMessageRecord,
  RagIndexStats,
  RagReindexProgressEvent,
  SaveEmbeddingSettingsInput,
  SearchFilters,
} from "../types";

export const GLOBAL_CHAT_STREAM_SESSION_ID = "__global__";

interface RagStoreState {
  embeddingSettings: EmbeddingSettingsRecord | null;
  indexStats: RagIndexStats | null;
  reindexProgress: RagReindexProgressEvent | null;
  reindexing: boolean;
  messages: GlobalChatMessageRecord[];
  /** Saved conversations with the library, most recent first. */
  conversations: LibraryConversationRecord[];
  activeConversationId: string | null;
  /** Set of documents the active conversation is limited to. */
  filters: SearchFilters;
  activeRequestId: string | null;
  streamingText: string;
  loading: boolean;
  notice: string | null;
  error: string | null;

  loadInitial: () => Promise<void>;
  refreshStats: () => Promise<void>;
  updateFilters: (patch: Partial<SearchFilters>) => void;
  resetFilters: () => void;

  saveSettingsAction: (params: {
    input: SaveEmbeddingSettingsInput;
    apiKey?: string | null;
    clearApiKey?: boolean;
  }) => Promise<boolean>;
  reindexAllAction: (forceReset?: boolean) => Promise<void>;
  indexSessionAction: (sessionId: string) => Promise<void>;

  sendGlobalQuestion: (
    profileId: string | null,
    question: string
  ) => Promise<void>;
  stopGlobalStream: () => Promise<void>;
  clearGlobalHistory: () => Promise<void>;

  openConversation: (id: string) => Promise<void>;
  /** Starts an empty conversation, keeping (or setting) the current set of documents. */
  newConversation: (filters?: SearchFilters) => Promise<void>;
  renameConversation: (id: string, title: string) => Promise<void>;
  removeConversation: (id: string) => Promise<void>;
  /** The conversation as Markdown, for copying or saving. */
  exportConversation: (id: string) => Promise<string | null>;

  setReindexProgress: (ev: RagReindexProgressEvent) => void;
  handleStreamDelta: (ev: AiStreamDeltaEvent) => void;
  handleStreamDone: (ev: AiStreamDoneEvent) => Promise<void>;
  handleStreamError: (ev: AiStreamErrorEvent) => void;
  clearMessages: () => void;
}


export const useRagStore = create<RagStoreState>((set, get) => ({
  embeddingSettings: null,
  indexStats: null,
  reindexProgress: null,
  reindexing: false,
  messages: [],
  conversations: [],
  activeConversationId: null,
  filters: {},
  activeRequestId: null,
  streamingText: "",
  loading: false,
  notice: null,
  error: null,

  loadInitial: async () => {
    set({ loading: true, error: null });
    try {
      const [embeddingSettings, indexStats, conversations] = await Promise.all([
        getEmbeddingSettings(),
        getRagIndexStats(),
        listLibraryConversations(),
      ]);
      set({ embeddingSettings, indexStats, conversations, loading: false });
      // Reopen the conversation that was open, or the most recent one.
      const keep = get().activeConversationId;
      const target = conversations.find((c) => c.id === keep) ?? conversations[0];
      if (target) await get().openConversation(target.id);
    } catch (err) {
      set({ loading: false, error: formatTauriError(err) });
    }
  },

  refreshStats: async () => {
    try {
      const indexStats = await getRagIndexStats();
      set({ indexStats });
    } catch {
      // Ignore transient refresh failures.
    }
  },

  updateFilters: (patch) => {
    set((state) => ({ filters: { ...state.filters, ...patch } }));
    // The conversation remembers its set of documents.
    const id = get().activeConversationId;
    if (id) void updateLibraryConversation(id, null, get().filters).catch(() => {});
  },

  resetFilters: () => {
    set({ filters: {} });
    const id = get().activeConversationId;
    if (id) void updateLibraryConversation(id, null, {}).catch(() => {});
  },

  openConversation: async (id) => {
    if (get().activeRequestId) return; // finish (or stop) the current answer first
    const conv = get().conversations.find((c) => c.id === id);
    set({ activeConversationId: id, filters: conv?.filters ?? {}, messages: [], error: null });
    try {
      const messages = await listGlobalRagMessages(id);
      if (get().activeConversationId === id) set({ messages });
    } catch (err) {
      set({ error: formatTauriError(err) });
    }
  },

  newConversation: async (filters) => {
    if (get().activeRequestId) return;
    // Created lazily on the first question, so empty conversations do not pile up.
    set({ activeConversationId: null, messages: [], filters: filters ?? get().filters, error: null });
  },

  renameConversation: async (id, title) => {
    try {
      await updateLibraryConversation(id, title, null);
      set((s) => ({ conversations: s.conversations.map((c) => (c.id === id ? { ...c, title } : c)) }));
    } catch (err) {
      set({ error: formatTauriError(err) });
    }
  },

  removeConversation: async (id) => {
    try {
      await deleteLibraryConversation(id);
      const conversations = get().conversations.filter((c) => c.id !== id);
      set({ conversations });
      if (get().activeConversationId === id) {
        if (conversations[0]) await get().openConversation(conversations[0].id);
        else set({ activeConversationId: null, messages: [] });
      }
    } catch (err) {
      set({ error: formatTauriError(err) });
    }
  },

  exportConversation: async (id) => {
    try {
      return await exportLibraryConversation(id);
    } catch (err) {
      set({ error: formatTauriError(err) });
      return null;
    }
  },

  saveSettingsAction: async (params) => {
    set({ error: null });
    try {
      const embeddingSettings = await saveEmbeddingSettings(params);
      set({
        embeddingSettings,
        notice: "Configuración de embeddings guardada correctamente.",
      });
      return true;
    } catch (err) {
      set({ error: formatTauriError(err) });
      return false;
    }
  },

  reindexAllAction: async (forceReset = false) => {
    set({ reindexing: true, reindexProgress: null, error: null });
    try {
      const indexStats = await reindexAllSessions(forceReset);
      // The backend keeps going when single sessions fail and reports them in the
      // last progress event: show that instead of a plain "completed".
      const last = get().reindexProgress;
      const partial = last?.status === "error" && last.current >= last.total ? last.error : null;
      set({
        reindexing: false,
        indexStats,
        notice: partial
          ? null
          : `Re-indexación completada: ${indexStats.indexedSessions} sesiones (${indexStats.totalChunks} fragmentos, ${indexStats.embeddingDim}D).`,
        error: partial ? `Re-indexación terminada con avisos: ${partial}` : null,
      });
    } catch (err) {
      set({ reindexing: false, error: formatTauriError(err) });
    }
  },

  indexSessionAction: async (sessionId) => {
    set({ error: null });
    try {
      const indexStats = await indexSingleSession(sessionId);
      set({
        indexStats,
        notice: "Sesión indexada en el almacén vectorial.",
      });
    } catch (err) {
      set({ error: formatTauriError(err) });
    }
  },

  sendGlobalQuestion: async (profileId, question) => {
    if (!profileId) {
      set({ error: "Selecciona un perfil de IA activo antes de preguntar." });
      return;
    }
    if (get().activeRequestId) return;

    const requestId = makeRequestId();
    set({ activeRequestId: requestId, streamingText: "", error: null });

    try {
      // The first question opens a conversation named after it.
      let conversationId = get().activeConversationId;
      if (!conversationId) {
        const title = question.trim().replace(/\s+/g, " ").slice(0, 60);
        const created = await createLibraryConversation(title, get().filters);
        conversationId = created.id;
        set((s) => ({ activeConversationId: created.id, conversations: [created, ...s.conversations] }));
      }
      const userMsg = await streamGlobalRagChat({
        requestId,
        conversationId,
        profileId,
        userMessage: question,
        filters: get().filters,
        topK: 8,
      });
      set((state) => ({ messages: [...state.messages, userMsg] }));
    } catch (err) {
      set({
        activeRequestId: null,
        streamingText: "",
        error: formatTauriError(err),
      });
    }
  },

  stopGlobalStream: async () => {
    const reqId = get().activeRequestId;
    if (reqId) {
      await cancelAiStream(reqId);
    }
  },

  clearGlobalHistory: async () => {
    set({ error: null });
    try {
      const id = get().activeConversationId;
      if (!id) return;
      await clearGlobalRagChat(id);
      set({ messages: [], notice: "Conversación vaciada." });
      void listLibraryConversations().then((conversations) => set({ conversations }));
    } catch (err) {
      set({ error: formatTauriError(err) });
    }
  },

  setReindexProgress: (reindexProgress) => set({ reindexProgress }),

  handleStreamDelta: (ev) => {
    if (
      ev.sessionId !== GLOBAL_CHAT_STREAM_SESSION_ID ||
      get().activeRequestId !== ev.requestId
    ) {
      return;
    }
    set((state) => ({ streamingText: state.streamingText + ev.delta }));
  },

  handleStreamDone: async (ev) => {
    if (
      ev.sessionId !== GLOBAL_CHAT_STREAM_SESSION_ID ||
      get().activeRequestId !== ev.requestId
    ) {
      return;
    }
    set({ activeRequestId: null, streamingText: "" });
    try {
      const id = get().activeConversationId;
      if (!id) return;
      const [messages, conversations] = await Promise.all([listGlobalRagMessages(id), listLibraryConversations()]);
      // The user may have switched to another conversation while this one answered.
      if (get().activeConversationId === id) set({ messages });
      set({ conversations });
    } catch {
      // Ignore refresh failure.
    }
  },

  handleStreamError: (ev) => {
    if (
      ev.sessionId !== GLOBAL_CHAT_STREAM_SESSION_ID ||
      get().activeRequestId !== ev.requestId
    ) {
      return;
    }
    set({
      activeRequestId: null,
      streamingText: "",
      error: ev.message,
    });
  },

  clearMessages: () => set({ notice: null, error: null }),
}));
