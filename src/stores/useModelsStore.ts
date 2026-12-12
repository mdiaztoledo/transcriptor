import { create } from "zustand";
import {
  cancelModelDownload,
  deleteModel,
  downloadModel,
  formatTauriError,
  importLocalModel,
  listModelCatalog,
  pauseModelDownload,
  transcribeWavOffline,
} from "../lib/tauri";
import type {
  DownloadProgressEvent,
  ModelEngine,
  ModelStatusItem,
  OfflineTranscriptionResult,
} from "../types";

interface ModelsStoreState {
  models: ModelStatusItem[];
  loading: boolean;
  progressById: Record<string, DownloadProgressEvent>;
  transcribing: boolean;
  transcription: OfflineTranscriptionResult | null;
  error: string | null;

  loadCatalog: () => Promise<void>;
  startDownload: (modelId: string) => Promise<void>;
  pauseDownload: (modelId: string) => Promise<void>;
  cancelDownload: (modelId: string) => Promise<void>;
  removeModel: (modelId: string) => Promise<void>;
  registerLocal: (
    filePath: string,
    name: string | null,
    engine: ModelEngine
  ) => Promise<void>;
  applyProgress: (ev: DownloadProgressEvent) => void;
  runOfflineTranscription: (params: {
    wavPath: string;
    modelId: string;
    language: string;
    initialPrompt: string | null;
    useVad: boolean;
  }) => Promise<void>;
  clearError: () => void;
}

export const useModelsStore = create<ModelsStoreState>((set, get) => ({
  models: [],
  loading: false,
  progressById: {},
  transcribing: false,
  transcription: null,
  error: null,

  loadCatalog: async () => {
    set({ loading: true, error: null });
    try {
      const models = await listModelCatalog();
      set({ models, loading: false });
    } catch (err) {
      set({ loading: false, error: formatTauriError(err) });
    }
  },

  startDownload: async (modelId) => {
    set({ error: null });
    try {
      const models = await downloadModel(modelId);
      set({ models });
    } catch (err) {
      const msg = formatTauriError(err);
      if (!msg.toLowerCase().includes("pausada") && !msg.toLowerCase().includes("cancelada")) {
        set({ error: msg });
      }
      await get().loadCatalog();
    }
  },

  pauseDownload: async (modelId) => {
    try {
      await pauseModelDownload(modelId);
      await get().loadCatalog();
    } catch (err) {
      set({ error: formatTauriError(err) });
    }
  },

  cancelDownload: async (modelId) => {
    try {
      await cancelModelDownload(modelId);
      set((state) => {
        const next = { ...state.progressById };
        delete next[modelId];
        return { progressById: next };
      });
      await get().loadCatalog();
    } catch (err) {
      set({ error: formatTauriError(err) });
    }
  },

  removeModel: async (modelId) => {
    set({ error: null });
    try {
      const models = await deleteModel(modelId);
      set((state) => {
        const next = { ...state.progressById };
        delete next[modelId];
        return { models, progressById: next };
      });
    } catch (err) {
      set({ error: formatTauriError(err) });
    }
  },

  registerLocal: async (filePath, name, engine) => {
    set({ error: null });
    try {
      const models = await importLocalModel(filePath, name, engine);
      set({ models });
    } catch (err) {
      set({ error: formatTauriError(err) });
    }
  },

  applyProgress: (ev) =>
    set((state) => ({
      progressById: { ...state.progressById, [ev.modelId]: ev },
      models: state.models.map((m) =>
        m.id === ev.modelId ? { ...m, downloadState: ev.status } : m
      ),
    })),

  runOfflineTranscription: async (params) => {
    set({ transcribing: true, error: null });
    try {
      const transcription = await transcribeWavOffline(params);
      set({ transcribing: false, transcription });
    } catch (err) {
      set({ transcribing: false, error: formatTauriError(err) });
    }
  },

  clearError: () => set({ error: null }),
}));
