import { create } from "zustand";
import { makeRequestId } from "../lib/format";
import {
  cancelAiStream,
  clearSessionChat,
  deleteAiProfile,
  deletePromptTemplate,
  deleteSessionAiOutput,
  formatTauriError,
  getSessionAiState,
  listAiProfiles,
  listPromptTemplates,
  resetBuiltinTemplates,
  runPromptTemplate,
  saveAiProfile,
  savePromptTemplate,
  streamSessionChat,
  testAiProfileConnection,
  translateSession,
} from "../lib/tauri";
import type {
  AiContextOptions,
  AiProfileRecord,
  AiStreamDeltaEvent,
  AiStreamDoneEvent,
  AiStreamErrorEvent,
  ConnectionTestResult,
  PromptTemplateRecord,
  ProviderKind,
  SaveAiProfileInput,
  SavePromptTemplateInput,
  SessionAiState,
} from "../types";

interface AiStoreState {
  profiles: AiProfileRecord[];
  templates: PromptTemplateRecord[];
  selectedSessionId: string | null;
  selectedProfileId: string | null;
  sessionAiState: SessionAiState | null;
  activeRequestId: string | null;
  activeStreamKind: "chat" | "template" | null;
  activeTemplateTitle: string | null;
  streamingText: string;
  activeOutputId: string | null;
  testingConnection: boolean;
  connectionTestResult: ConnectionTestResult | null;
  loading: boolean;
  notice: string | null;
  error: string | null;
  contextOptions: AiContextOptions;
  /** Set when the user jumps here from a specific session; the AI view opens on it. */
  focusedSessionId: string | null;

  setContextOptions: (patch: Partial<AiContextOptions>) => void;
  setFocusedSession: (id: string | null) => void;
  /** Library → assistant: open the assistant on exactly this session. */
  openForSession: (sessionId: string) => void;
  translateSessionAction: (targetLanguage: string) => Promise<void>;
  /** Show or hide [HH:MM:SS] references while reading documents and answers. */
  showTimestamps: boolean;
  setShowTimestamps: (v: boolean) => void;
  loadInitial: (preferredSessionId?: string | null) => Promise<void>;
  selectSession: (sessionId: string | null) => Promise<void>;
  selectProfile: (profileId: string | null) => Promise<void>;
  setActiveOutputId: (id: string | null) => void;

  saveProfileAction: (params: {
    input: SaveAiProfileInput;
    apiKey?: string | null;
    clearApiKey?: boolean;
  }) => Promise<AiProfileRecord | null>;
  deleteProfileAction: (profileId: string) => Promise<void>;
  testConnectionAction: (params: {
    profileId?: string | null;
    providerKind: ProviderKind;
    baseUrl: string;
    apiKey?: string | null;
    timeoutSecs?: number;
  }) => Promise<ConnectionTestResult | null>;

  saveTemplateAction: (input: SavePromptTemplateInput) => Promise<void>;
  deleteTemplateAction: (templateId: string) => Promise<void>;
  resetTemplatesAction: () => Promise<void>;

  sendChatMessage: (userMessage: string) => Promise<void>;
  executeTemplate: (template: PromptTemplateRecord) => Promise<void>;
  stopActiveStream: () => Promise<void>;
  deleteOutputAction: (outputId: string) => Promise<void>;
  clearChatAction: () => Promise<void>;

  handleStreamDelta: (ev: AiStreamDeltaEvent) => void;
  handleStreamDone: (ev: AiStreamDoneEvent) => Promise<void>;
  handleStreamError: (ev: AiStreamErrorEvent) => void;
  clearMessages: () => void;
}

const CONTEXT_OPTIONS_KEY = "transcriptor.ai-context";

function loadContextOptions(): AiContextOptions {
  const fallback: AiContextOptions = { includeNotes: true };
  try {
    const raw = window.localStorage.getItem(CONTEXT_OPTIONS_KEY);
    return raw ? { ...fallback, ...JSON.parse(raw) } : fallback;
  } catch {
    return fallback;
  }
}

export const useAiStore = create<AiStoreState>((set, get) => ({
  profiles: [],
  templates: [],
  selectedSessionId: null,
  selectedProfileId: null,
  sessionAiState: null,
  activeRequestId: null,
  activeStreamKind: null,
  activeTemplateTitle: null,
  streamingText: "",
  activeOutputId: null,
  testingConnection: false,
  connectionTestResult: null,
  loading: false,
  notice: null,
  error: null,
  contextOptions: loadContextOptions(),
  focusedSessionId: null,

  setContextOptions: (patch) => {
    const contextOptions = { ...get().contextOptions, ...patch };
    try {
      window.localStorage.setItem(CONTEXT_OPTIONS_KEY, JSON.stringify(contextOptions));
    } catch {
      // Ignore storage errors.
    }
    set({ contextOptions });
  },

  setFocusedSession: (focusedSessionId) => set({ focusedSessionId }),

  openForSession: (sessionId) => {
    set({ focusedSessionId: sessionId });
    void get().selectSession(sessionId);
  },

  showTimestamps: (() => {
    try {
      return window.localStorage.getItem("transcriptor.ai-show-ts") !== "0";
    } catch {
      return true;
    }
  })(),
  setShowTimestamps: (showTimestamps) => {
    try {
      window.localStorage.setItem("transcriptor.ai-show-ts", showTimestamps ? "1" : "0");
    } catch {
      // Ignore storage errors.
    }
    set({ showTimestamps });
  },

  translateSessionAction: async (targetLanguage) => {
    const sessionId = get().selectedSessionId;
    const profileId = get().selectedProfileId;
    if (!sessionId || !profileId || get().activeRequestId) return;
    const requestId = makeRequestId();
    set({
      activeRequestId: requestId,
      activeStreamKind: "template",
      activeTemplateTitle: "Traducción",
      streamingText: "",
      error: null,
    });
    try {
      await translateSession({ requestId, sessionId, profileId, targetLanguage });
    } catch (err) {
      set({
        activeRequestId: null,
        activeStreamKind: null,
        activeTemplateTitle: null,
        streamingText: "",
        error: formatTauriError(err),
      });
    }
  },

  loadInitial: async (preferredSessionId = null) => {
    set({ loading: true, error: null });
    try {
      const [profiles, templates] = await Promise.all([
        listAiProfiles(),
        listPromptTemplates(),
      ]);

      const currentProfileId = get().selectedProfileId;
      const validProfile =
        currentProfileId && profiles.some((p) => p.id === currentProfileId)
          ? currentProfileId
          : (profiles.find((p) => p.isDefault) ?? profiles[0])?.id ?? null;

      const targetSessionId =
        preferredSessionId ?? get().selectedSessionId ?? null;

      set({
        profiles,
        templates,
        selectedProfileId: validProfile,
        selectedSessionId: targetSessionId,
        loading: false,
      });

      if (targetSessionId) {
        await get().selectSession(targetSessionId);
      }
    } catch (err) {
      set({ loading: false, error: formatTauriError(err) });
    }
  },

  selectSession: async (sessionId) => {
    set({ selectedSessionId: sessionId, error: null });
    if (!sessionId) {
      set({ sessionAiState: null, activeOutputId: null });
      return;
    }

    try {
      const state = await getSessionAiState(sessionId, get().selectedProfileId);
      // The user may have moved on to another session while this was loading.
      if (get().selectedSessionId !== sessionId) return;
      const currentOutput = get().activeOutputId;
      const nextOutput =
        currentOutput && state.outputs.some((o) => o.id === currentOutput)
          ? currentOutput
          : state.outputs[0]?.id ?? null;
      set({ sessionAiState: state, activeOutputId: nextOutput });
    } catch (err) {
      set({ error: formatTauriError(err) });
    }
  },

  selectProfile: async (profileId) => {
    set({ selectedProfileId: profileId });
    const sessionId = get().selectedSessionId;
    if (sessionId) {
      await get().selectSession(sessionId);
    }
  },

  setActiveOutputId: (activeOutputId) => set({ activeOutputId }),

  saveProfileAction: async (params) => {
    set({ error: null });
    try {
      const saved = await saveAiProfile(params);
      const profiles = await listAiProfiles();
      set({
        profiles,
        selectedProfileId: saved.id,
        notice: `Perfil «${saved.name}» guardado correctamente.`,
      });
      if (get().selectedSessionId) {
        await get().selectSession(get().selectedSessionId);
      }
      return saved;
    } catch (err) {
      set({ error: formatTauriError(err) });
      return null;
    }
  },

  deleteProfileAction: async (profileId) => {
    set({ error: null });
    try {
      await deleteAiProfile(profileId);
      const profiles = await listAiProfiles();
      const nextProfileId =
        get().selectedProfileId === profileId
          ? (profiles.find((p) => p.isDefault) ?? profiles[0])?.id ?? null
          : get().selectedProfileId;
      set({
        profiles,
        selectedProfileId: nextProfileId,
        notice: "Perfil eliminado.",
      });
    } catch (err) {
      set({ error: formatTauriError(err) });
    }
  },

  testConnectionAction: async (params) => {
    set({ testingConnection: true, connectionTestResult: null, error: null });
    try {
      const result = await testAiProfileConnection(params);
      set({ testingConnection: false, connectionTestResult: result });
      return result;
    } catch (err) {
      set({ testingConnection: false, error: formatTauriError(err) });
      return null;
    }
  },

  saveTemplateAction: async (input) => {
    set({ error: null });
    try {
      const saved = await savePromptTemplate(input);
      const templates = await listPromptTemplates();
      set({ templates, notice: `Plantilla «${saved.name}» guardada.` });
    } catch (err) {
      set({ error: formatTauriError(err) });
    }
  },

  deleteTemplateAction: async (templateId) => {
    set({ error: null });
    try {
      await deletePromptTemplate(templateId);
      const templates = await listPromptTemplates();
      set({ templates, notice: "Plantilla personalizada eliminada." });
    } catch (err) {
      set({ error: formatTauriError(err) });
    }
  },

  resetTemplatesAction: async () => {
    set({ error: null });
    try {
      const templates = await resetBuiltinTemplates();
      set({ templates, notice: "Plantillas predeterminadas restauradas." });
    } catch (err) {
      set({ error: formatTauriError(err) });
    }
  },

  sendChatMessage: async (userMessage) => {
    const sessionId = get().selectedSessionId;
    const profileId = get().selectedProfileId;
    if (!sessionId || !profileId) {
      set({
        error: "Selecciona una sesión y un perfil de IA activo antes de consultar.",
      });
      return;
    }
    if (get().activeRequestId) {
      return;
    }

    const requestId = makeRequestId();
    set({
      activeRequestId: requestId,
      activeStreamKind: "chat",
      activeTemplateTitle: null,
      streamingText: "",
      error: null,
    });

    try {
      const userMsg = await streamSessionChat({
        requestId,
        sessionId,
        profileId,
        userMessage,
        options: get().contextOptions,
      });
      set((state) => ({
        sessionAiState: state.sessionAiState
          ? {
              ...state.sessionAiState,
              chatMessages: [...state.sessionAiState.chatMessages, userMsg],
            }
          : null,
      }));
    } catch (err) {
      set({
        activeRequestId: null,
        activeStreamKind: null,
        streamingText: "",
        error: formatTauriError(err),
      });
    }
  },

  executeTemplate: async (template) => {
    const sessionId = get().selectedSessionId;
    if (!sessionId) {
      set({ error: "Selecciona una sesión de la biblioteca primero." });
      return;
    }
    if (get().activeRequestId) {
      return;
    }

    const requestId = makeRequestId();
    const chosenProfile = template.preferredProfileId ?? get().selectedProfileId;
    set({
      activeRequestId: requestId,
      activeStreamKind: "template",
      activeTemplateTitle: template.name,
      streamingText: "",
      error: null,
    });

    try {
      await runPromptTemplate({
        requestId,
        sessionId,
        templateId: template.id,
        profileId: chosenProfile,
        options: get().contextOptions,
      });
    } catch (err) {
      set({
        activeRequestId: null,
        activeStreamKind: null,
        activeTemplateTitle: null,
        streamingText: "",
        error: formatTauriError(err),
      });
    }
  },

  stopActiveStream: async () => {
    const reqId = get().activeRequestId;
    if (!reqId) return;
    try {
      await cancelAiStream(reqId);
    } catch {
      // The request is already gone on the backend: nothing will end it, so free the UI.
      set({ activeRequestId: null, activeStreamKind: null, activeTemplateTitle: null, streamingText: "" });
    }
  },

  deleteOutputAction: async (outputId) => {
    set({ error: null });
    try {
      await deleteSessionAiOutput(outputId);
      await get().selectSession(get().selectedSessionId);
      set({ notice: "Documento generado eliminado." });
    } catch (err) {
      set({ error: formatTauriError(err) });
    }
  },

  clearChatAction: async () => {
    const sessionId = get().selectedSessionId;
    if (!sessionId) return;
    set({ error: null });
    try {
      await clearSessionChat(sessionId);
      await get().selectSession(sessionId);
      set({ notice: "Historial de chat de esta sesión limpiado." });
    } catch (err) {
      set({ error: formatTauriError(err) });
    }
  },

  handleStreamDelta: (ev) => {
    if (get().activeRequestId !== ev.requestId) return;
    set((state) => ({ streamingText: state.streamingText + ev.delta }));
  },

  handleStreamDone: async (ev) => {
    if (get().activeRequestId !== ev.requestId) return;
    set({
      activeRequestId: null,
      activeStreamKind: null,
      activeTemplateTitle: null,
      streamingText: "",
    });
    if (ev.sessionId === get().selectedSessionId) {
      await get().selectSession(ev.sessionId);
      if (ev.outputId) {
        set({ activeOutputId: ev.outputId });
      }
    }
  },

  handleStreamError: (ev) => {
    if (get().activeRequestId !== ev.requestId) return;
    set({
      activeRequestId: null,
      activeStreamKind: null,
      activeTemplateTitle: null,
      streamingText: "",
      error: ev.message,
    });
  },

  clearMessages: () => set({ notice: null, error: null }),
}));
