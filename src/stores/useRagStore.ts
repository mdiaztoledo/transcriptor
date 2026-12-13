import { create } from "zustand";
import { makeRequestId } from "../lib/format";
import {
  cancelAiStream,
  clearGlobalRagChat,
  formatTauriError,
  getEmbeddingSettings,
  getRagIndexStats,
  indexSingleSession,
  listGlobalRagMessages,
  reindexAllSessions,
  saveEmbeddingSettings,
  streamGlobalRagChat,
} from "../lib/tauri";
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
  filters: {},
  activeRequestId: null,
  streamingText: "",
  loading: false,
  notice: null,
  error: null,

  loadInitial: async () => {
    set({ loading: true, error: null });
    try {
      const [embeddingSettings, indexStats, messages] = await Promise.all([
        getEmbeddingSettings(),
        getRagIndexStats(),
        listGlobalRagMessages(),
      ]);
      set({ embeddingSettings, indexStats, messages, loading: false });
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

  updateFilters: (patch) =>
    set((state) => ({ filters: { ...state.filters, ...patch } })),

  resetFilters: () => set({ filters: {} }),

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
      const userMsg = await streamGlobalRagChat({
        requestId,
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
      await clearGlobalRagChat();
      set({ messages: [], notice: "Historial del chat global limpiado." });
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
      const messages = await listGlobalRagMessages();
      set({ messages });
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
