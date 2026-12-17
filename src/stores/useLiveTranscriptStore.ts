import { create } from "zustand";
import { persist } from "zustand/middleware";
import { uiStorage } from "../lib/persist";
import { newJobId, useJobsStore } from "./useJobsStore";
import { usePerformanceStore, wantsDrafts } from "./usePerformanceStore";
import { useActivityStore } from "./useActivityStore";
import { useRecordingConflict } from "./useRecordingConflict";
import { enqueueGaps } from "../lib/tauri";
import {
  addLiveQuickBookmark,
  cancelJob,
  formatTauriError,
  getLiveSegments,
  getLiveStatus,
  importAndTranscribeMedia,
  importAudioOnly,
  setLiveMicMuted,
  setLivePaused,
  setLiveTranscriptionPaused,
  resumeLiveTranscription,
  startLiveTranscription,
  stopLiveTranscription,
} from "../lib/tauri";
import type {
  AudioChannel,
  CaptureConfig,
  ImportedTranscriptionResult,
  LiveFinalEvent,
  LivePartialEvent,
  LiveSessionStatus,
  LiveSessionSummary,
  VadConfig,
} from "../types";

interface LiveTranscriptStoreState {
  status: LiveSessionStatus;
  partials: Partial<Record<AudioChannel, LivePartialEvent>>;
  segments: LiveFinalEvent[];
  /** Stretches recorded without transcription (toMs is null while still stopped). */
  gaps: { fromMs: number; toMs: number | null }[];
  lastSummary: LiveSessionSummary | null;
  selectedModelId: string;
  language: string;
  initialPrompt: string;
  sessionTitle: string;
  folderId: string | null;
  /** Tags for the next recording; never kept between recordings. */
  tagIds: string[];
  saveAudio: boolean;
  recordOnly: boolean;
  enableDiarization: boolean;
  vadConfig: VadConfig;
  toggling: boolean;
  /** A new model is being loaded before transcription resumes. */
  switchingModel: boolean;
  importingMedia: boolean;
  /** Batch import progress: files done / total, current file name. */
  importQueue: { done: number; total: number; current: string; jobId: string | null; failed: string[] } | null;
  importedResult: ImportedTranscriptionResult | null;
  error: string | null;

  syncLiveState: () => Promise<void>;
  refreshStatus: () => Promise<void>;
  setSelectedModelId: (id: string) => void;
  setLanguage: (lang: string) => void;
  setInitialPrompt: (prompt: string) => void;
  setSessionTitle: (title: string) => void;
  setFolderId: (folderId: string | null) => void;
  setTagIds: (tagIds: string[]) => void;
  setSaveAudio: (save: boolean) => void;
  setRecordOnly: (v: boolean) => void;
  setEnableDiarization: (enable: boolean) => void;
  updateVadConfig: (patch: Partial<VadConfig>) => void;
  resetVadConfig: () => void;
  applyPartial: (ev: LivePartialEvent) => void;
  applyFinal: (ev: LiveFinalEvent) => void;
  startLive: (capture: CaptureConfig) => Promise<void>;
  stopLive: () => Promise<void>;
  togglePause: () => Promise<void>;
  /** Stops/resumes only the transcription; the audio keeps being recorded. */
  toggleTranscription: () => Promise<void>;
  toggleMicMute: () => Promise<void>;
  addBookmark: (content?: string | null) => Promise<number | null>;
  clearTranscript: () => void;
  /**
   * Imports several files one after another. Each file has its own name; folder, tags
   * and what to do with the audio are shared. `transcribe` false stores only the audio.
   */
  runBatchImport: (params: {
    items: { filePath: string; title: string }[];
    transcribe: boolean;
    modelId: string;
    language: string;
    initialPrompt: string | null;
    useVad: boolean;
    enableDiarization: boolean;
    folderId: string | null;
    tagIds: string[];
    keepAudio: "optimised" | "original" | "none";
    /** Put the (single) file on this existing session. */
    targetSessionId?: string | null;
  }) => Promise<string[]>;
  /** Cancels the file being imported and the ones still waiting. */
  cancelImport: () => Promise<void>;
  clearImportedResult: () => void;
  clearError: () => void;
}

const DEFAULT_STATUS: LiveSessionStatus = {
  active: false,
  paused: false,
  transcriptionPaused: false,
  micMuted: false,
  sessionId: null,
  elapsedMs: 0,
  modelId: null,
  engineId: null,
  language: "es",
  diarizationActive: false,
  segmentsCount: 0,
  avgLatencyMs: 0,
  backlogMs: 0,
};

export const DEFAULT_VAD: VadConfig = {
  threshold: 0.5,
  minSilenceMs: 550,
  minSpeechMs: 250,
  maxSegmentMs: 20_000,
  speechPadMs: 200,
};

/** Set by «Cancelar» while a batch import runs. */
let importCancelled = false;
/** Set while the user has chosen how to record with activity in progress (one start). */
let recordingDecided = false;
export function markRecordingDecided() {
  recordingDecided = true;
}

/** Set when a recording was started as «solo audio, transcribir después en la cola». */
export let queueAudioAfterRecording = false;
export function setQueueAudioAfterRecording(on: boolean) {
  queueAudioAfterRecording = on;
}

export const useLiveTranscriptStore = create<LiveTranscriptStoreState>()(
  persist(
    (set, get) => ({
      status: DEFAULT_STATUS,
      partials: {},
      segments: [],
      gaps: [],
      lastSummary: null,
      switchingModel: false,
      selectedModelId: "",
      language: "es",
      initialPrompt: "",
      sessionTitle: "",
      folderId: null,
      tagIds: [],
      saveAudio: true,
      recordOnly: false,
      enableDiarization: false,
      vadConfig: DEFAULT_VAD,
      toggling: false,
      importingMedia: false,
      importQueue: null,
      importedResult: null,
      error: null,

      syncLiveState: async () => {
        try {
          const [status, segments] = await Promise.all([
            getLiveStatus(),
            getLiveSegments(),
          ]);
          // Only replace the transcript when the backend has something to show;
          // otherwise keep whatever the user is looking at.
          set((s) => ({
            status,
            segments: status.active || segments.length > 0 ? segments : s.segments,
          }));
        } catch {
          // Ignore transient sync errors (e.g. during startup).
        }
      },

      refreshStatus: async () => {
        try {
          const status = await getLiveStatus();
          // The clock moves every time: it is drawn by its own ticker, so a change in
          // elapsed time alone is not worth redrawing every screen that reads `status`.
          const prev = get().status;
          const same = (Object.keys(status) as (keyof LiveSessionStatus)[]).every(
            (k) => k === "elapsedMs" || status[k] === prev[k]
          );
          if (same && Math.abs(status.elapsedMs - prev.elapsedMs) < 4_000) return;
          set({ status });
        } catch {
          // Ignore transient status errors.
        }
      },

      setSelectedModelId: (selectedModelId) => set({ selectedModelId }),
      setLanguage: (language) => set({ language }),
      setInitialPrompt: (initialPrompt) => set({ initialPrompt }),
      setSessionTitle: (sessionTitle) => set({ sessionTitle }),
      setFolderId: (folderId) => set({ folderId }),
      setTagIds: (tagIds) => set({ tagIds }),
      setSaveAudio: (saveAudio) => set({ saveAudio }),
      setRecordOnly: (recordOnly) => set({ recordOnly }),
      setEnableDiarization: (enableDiarization) => set({ enableDiarization }),
      updateVadConfig: (patch) =>
        set((state) => ({ vadConfig: { ...state.vadConfig, ...patch } })),
      resetVadConfig: () => set({ vadConfig: DEFAULT_VAD }),

      applyPartial: (ev) =>
        set((state) => {
          // Drafts are only wanted in «live» mode; one still in flight when the mode
          // changed is not drawn.
          if (!wantsDrafts(usePerformanceStore.getState())) return state;
          // Lines from a previous session that is still finishing belong in the Library,
          // not in the live view of the recording now in progress.
          if (ev.sessionId && state.status.sessionId && ev.sessionId !== state.status.sessionId) return state;
          // Ignore stale partials that arrive after their final segment.
          if (state.segments.some((s) => s.utteranceId === ev.utteranceId && s.channel === ev.channel)) {
            return state;
          }
          return { partials: { ...state.partials, [ev.channel]: ev } };
        }),

      applyFinal: (ev) =>
        set((state) => {
          if (ev.sessionId && state.status.sessionId && ev.sessionId !== state.status.sessionId) return state;
          const nextPartials = { ...state.partials };
          const currentPartial = nextPartials[ev.channel];
          if (!currentPartial || currentPartial.utteranceId <= ev.utteranceId) {
            delete nextPartials[ev.channel];
          }
          if (state.segments.some((s) => s.id === ev.id)) {
            return { partials: nextPartials };
          }
          const nextSegments = [...state.segments, ev];
          // `status` is left alone: replacing it on every phrase would redraw every
          // screen that reads it (the count comes with the next status refresh).
          return { partials: nextPartials, segments: nextSegments };
        }),

      startLive: async (capture) => {
        const state = get();
        if (state.toggling || state.status.active) return;
        // Work in the activity queue would compete with the recording: the user decides
        // first, from any place that starts a recording (keyboard shortcut, tray, screen).
        if (!recordingDecided && !state.recordOnly && useActivityStore.getState().open.length > 0) {
          useRecordingConflict.getState().ask(capture);
          return;
        }
        recordingDecided = false;
        if (!state.selectedModelId && !state.recordOnly) {
          set({
            error:
              "Elige un modelo de transcripción instalado antes de empezar. Puedes descargar uno en Modelos.",
          });
          return;
        }

        set({ toggling: true, error: null, partials: {}, segments: [], gaps: [], lastSummary: null });
        try {
          const status = await startLiveTranscription({
            capture,
            modelId: state.selectedModelId,
            language: state.language,
            initialPrompt: state.initialPrompt.trim() || null,
            vad: state.vadConfig,
            enableDiarization: state.enableDiarization,
            partialIntervalMs: 850,
            sessionTitle: state.sessionTitle.trim() || null,
            folderId: state.folderId,
            tagIds: state.tagIds,
            saveAudio: state.recordOnly || state.saveAudio,
            recordOnly: state.recordOnly,
            livePreview: wantsDrafts(usePerformanceStore.getState()),
          });
          set({ status, toggling: false });
        } catch (err) {
          set({ toggling: false, error: formatTauriError(err) });
        }
      },

      stopLive: async () => {
        if (get().toggling) return;
        set({ toggling: true, error: null });
        try {
          const summary = await stopLiveTranscription();
          // The queue paused for this recording resumes now; a queue the user paused stays paused.
          const act = useActivityStore.getState();
          if (act.resumeAfterRecording) {
            act.setResumeAfterRecording(false);
            // A failed resume is shown by the activity screen; it must not break stopping.
            void act.pause(false).catch(() => {});
          }
          // «Solo grabar y encolar»: the audio just saved is transcribed by the queue.
          const sid = summary.sessionId;
          if (sid && summary.audioPath) {
            const wants = queueAudioAfterRecording;
            queueAudioAfterRecording = false;
            if (wants) {
              void enqueueGaps({ sessionId: sid, modelId: get().selectedModelId, language: get().language })
                .catch(() => {})
                .finally(() => void useActivityStore.getState().refresh());
            }
          }
          set({
            status: {
              ...DEFAULT_STATUS,
              language: get().language,
              segmentsCount: summary.segments.length,
              avgLatencyMs: summary.avgLatencyMs,
            },
            partials: {},
            segments: summary.segments.length > 0 ? summary.segments : get().segments,
            lastSummary: summary,
            sessionTitle: "",
            // Folder and tags are chosen for each recording; the next one starts clean.
            folderId: null,
            tagIds: [],
            toggling: false,
          });
        } catch (err) {
          set({ toggling: false, error: formatTauriError(err) });
        }
      },

      togglePause: async () => {
        const nextPaused = !get().status.paused;
        try {
          const status = await setLivePaused(nextPaused);
          set({ status, partials: nextPaused ? {} : get().partials });
        } catch (err) {
          set({ error: formatTauriError(err) });
        }
      },

      toggleTranscription: async () => {
        const next = !get().status.transcriptionPaused;
        const { selectedModelId, language, status: before } = get();
        const changes = !next && (selectedModelId !== before.modelId || language !== before.language);
        try {
          if (changes) set({ switchingModel: true, error: null });
          // Resuming goes through the backend that swaps model/language (old model is
          // unloaded first); the recording keeps running the whole time.
          const status = next
            ? await setLiveTranscriptionPaused(true)
            : await resumeLiveTranscription({ modelId: selectedModelId, language });
          set({ switchingModel: false });
          const gaps = [...get().gaps];
          if (next) {
            gaps.push({ fromMs: status.elapsedMs, toMs: null });
          } else if (gaps.length > 0 && gaps[gaps.length - 1].toMs === null) {
            gaps[gaps.length - 1] = { ...gaps[gaps.length - 1], toMs: status.elapsedMs };
          }
          set({ status, gaps, partials: next ? {} : get().partials });
        } catch (err) {
          set({ switchingModel: false, error: formatTauriError(err) });
          // The backend may have changed the state before failing: show what it is now.
          await get().refreshStatus();
        }
      },

      toggleMicMute: async () => {
        const nextMuted = !get().status.micMuted;
        try {
          const status = await setLiveMicMuted(nextMuted);
          set({ status });
        } catch (err) {
          set({ error: formatTauriError(err) });
        }
      },

      addBookmark: async (content) => {
        try {
          return await addLiveQuickBookmark(content ?? null);
        } catch (err) {
          set({ error: formatTauriError(err) });
          return null;
        }
      },

      clearTranscript: () => set({ partials: {}, segments: [], gaps: [], lastSummary: null }),

      cancelImport: async () => {
        importCancelled = true;
        const jobId = get().importQueue?.jobId;
        if (jobId) await cancelJob(jobId).catch(() => false);
      },

      runBatchImport: async (params) => {
        const total = params.items.length;
        const created: string[] = [];
        const failed: string[] = [];
        importCancelled = false;
        set({ importingMedia: true, error: null, importedResult: null });
        for (const [i, item] of params.items.entries()) {
          if (importCancelled) break;
          const name = item.filePath.split(/[\\/]/).pop() ?? item.filePath;
          const jobId = newJobId();
          set({ importQueue: { done: i, total, current: name, jobId, failed: [...failed] } });
          try {
            if (params.transcribe) {
              const r = await importAndTranscribeMedia(jobId, {
                filePath: item.filePath,
                title: item.title.trim() || null,
                folderId: params.folderId,
                tagIds: params.tagIds,
                keepAudio: params.keepAudio,
                modelId: params.modelId,
                language: params.language,
                initialPrompt: params.initialPrompt,
                useVad: params.useVad,
                enableDiarization: params.enableDiarization,
                targetSessionId: params.targetSessionId ?? null,
              });
              if (r.sessionId) created.push(r.sessionId);
            } else {
              const s = await importAudioOnly(item.filePath, {
                folderId: params.folderId,
                language: params.language,
                title: item.title.trim() || null,
                tagIds: params.tagIds,
                keepOriginal: params.keepAudio === "original",
              });
              created.push(s.id);
            }
          } catch (err) {
            // A file the user cancelled is not an error.
            if (!importCancelled) failed.push(`${name}: ${formatTauriError(err)}`);
          } finally {
            useJobsStore.getState().forget(jobId);
          }
        }
        set({
          importingMedia: false,
          importQueue: null,
          error: failed.length ? `No se pudieron importar ${failed.length} de ${total} archivos:\n${failed.join("\n")}` : null,
        });
        return created;
      },

      clearImportedResult: () => set({ importedResult: null }),
      clearError: () => set({ error: null }),
    }),
    {
      name: "transcriptor.live-config",
      storage: uiStorage,
      version: 1,
      partialize: (s) => ({
        selectedModelId: s.selectedModelId,
        language: s.language,
        initialPrompt: s.initialPrompt,
        saveAudio: s.saveAudio,
        // recordOnly is not kept: a «solo audio» chosen for one recording must not turn
        // every later recording into an audio-only one.
        enableDiarization: s.enableDiarization,
        vadConfig: s.vadConfig,
      }),
      // Deep-merge so a stored vadConfig missing newer keys keeps the defaults.
      merge: (persisted, current) => {
        const p = (persisted ?? {}) as Partial<LiveTranscriptStoreState>;
        // Folder and tags are chosen per recording; an older version stored the folder.
        delete p.folderId;
        return {
          ...current,
          ...p,
          vadConfig: { ...DEFAULT_VAD, ...(p.vadConfig ?? {}) },
        };
      },
    }
  )
);
