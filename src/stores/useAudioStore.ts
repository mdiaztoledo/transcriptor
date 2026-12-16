import { create } from "zustand";
import { persist } from "zustand/middleware";
import { uiStorage } from "../lib/persist";
import {
  type AudioSilenceEvent,
  formatTauriError,
  getAudioStatus,
  listAudioSources,
  recordAudioTest,
  startAudioCapture,
  stopAudioCapture,
} from "../lib/tauri";
import type {
  AudioCaptureStatus,
  AudioDeviceChangeEvent,
  AudioDevicesSnapshot,
  CaptureConfig,
  CaptureMode,
  WavTestReport,
} from "../types";

interface AudioStoreState {
  sources: AudioDevicesSnapshot | null;
  loadingSources: boolean;
  config: CaptureConfig;
  status: AudioCaptureStatus;
  /** Level bars shown (off by default: then nothing is measured or sent). */
  showMeters: boolean;
  silence: AudioSilenceEvent | null;
  echo: boolean;
  lastDeviceEvent: AudioDeviceChangeEvent | null;
  testingWav: boolean;
  wavReport: WavTestReport | null;
  togglingCapture: boolean;
  error: string | null;

  loadSources: () => Promise<void>;
  refreshStatus: () => Promise<void>;
  setMode: (mode: CaptureMode) => void;
  setMicDeviceId: (id: string | null) => void;
  setLoopbackDeviceId: (id: string | null) => void;
  setTargetPid: (pid: number | null) => void;
  setIncludeMicWithProcess: (include: boolean) => void;
  setShowMeters: (show: boolean) => void;
  setSilence: (event: AudioSilenceEvent | null) => void;
  setEcho: (echo: boolean) => void;
  setLastDeviceEvent: (event: AudioDeviceChangeEvent | null) => void;
  startCapture: () => Promise<void>;
  stopCapture: () => Promise<void>;
  runWavTest: (durationSecs?: number) => Promise<void>;
  clearError: () => void;
}

export const useAudioStore = create<AudioStoreState>()(
  persist(
  (set, get) => ({
  sources: null,
  loadingSources: false,
  config: {
    mode: "dual",
    micDeviceId: null,
    loopbackDeviceId: null,
    targetPid: null,
    includeMicWithProcess: true,
  },
  status: {
    active: false,
    mode: "dual",
    micDeviceName: null,
    loopbackLabel: null,
    hotSwapCount: 0,
    crossEchoDetected: false,
  },
  showMeters: false,
  silence: null,
  echo: false,
  lastDeviceEvent: null,
  testingWav: false,
  wavReport: null,
  togglingCapture: false,
  error: null,

  loadSources: async () => {
    set({ loadingSources: true, error: null });
    try {
      const sources = await listAudioSources();
      const current = get().config;
      const validPid =
        current.targetPid &&
        sources.processes.some((p) => p.pid === current.targetPid)
          ? current.targetPid
          : (sources.processes[0]?.pid ?? null);
      set({
        sources,
        loadingSources: false,
        config: { ...current, targetPid: validPid },
      });
    } catch (err) {
      set({
        loadingSources: false,
        error: formatTauriError(err),
      });
    }
  },

  refreshStatus: async () => {
    try {
      const status = await getAudioStatus();
      set({ status });
    } catch {
      // Ignore transient status sync failures.
    }
  },

  setMode: (mode) =>
    set((state) => ({
      config: { ...state.config, mode },
      error: null,
    })),

  setMicDeviceId: (micDeviceId) =>
    set((state) => ({
      config: { ...state.config, micDeviceId },
    })),

  setLoopbackDeviceId: (loopbackDeviceId) =>
    set((state) => ({
      config: { ...state.config, loopbackDeviceId },
    })),

  setTargetPid: (targetPid) =>
    set((state) => ({
      config: { ...state.config, targetPid },
    })),

  setIncludeMicWithProcess: (includeMicWithProcess) =>
    set((state) => ({
      config: { ...state.config, includeMicWithProcess },
    })),

  setShowMeters: (showMeters) => set({ showMeters }),
  setSilence: (silence) => set({ silence: silence?.silent ? silence : null }),
  setEcho: (echo) => set((state) => ({ echo, status: { ...state.status, crossEchoDetected: echo } })),

  setLastDeviceEvent: (lastDeviceEvent) =>
    set((state) => ({
      lastDeviceEvent,
      status:
        lastDeviceEvent && lastDeviceEvent.kind.endsWith("reconnected")
          ? { ...state.status, hotSwapCount: state.status.hotSwapCount + 1 }
          : state.status,
    })),

  startCapture: async () => {
    set({ togglingCapture: true, error: null });
    try {
      const status = await startAudioCapture(get().config);
      set({ status, togglingCapture: false });
    } catch (err) {
      set({
        togglingCapture: false,
        error: formatTauriError(err),
      });
    }
  },

  stopCapture: async () => {
    set({ togglingCapture: true, error: null });
    try {
      const status = await stopAudioCapture();
      set({
        status,
        echo: false,
        silence: null,
        togglingCapture: false,
      });
    } catch (err) {
      set({
        togglingCapture: false,
        error: formatTauriError(err),
      });
    }
  },

  runWavTest: async (durationSecs = 5) => {
    set({ testingWav: true, error: null });
    try {
      const wavReport = await recordAudioTest(get().config, durationSecs);
      const status = await getAudioStatus();
      set({
        wavReport,
        status,
        testingWav: false,
      });
    } catch (err) {
      set({
        testingWav: false,
        error: formatTauriError(err),
      });
    }
  },

  clearError: () => set({ error: null }),
  }),
  {
    name: "transcriptor.capture-config",
      storage: uiStorage,
    version: 1,
    // Device ids and PIDs can disappear between runs; only the mode and the
    // "include mic" preference are stable enough to remember.
    partialize: (s) => ({
      showMeters: s.showMeters,
      config: {
        ...s.config,
        micDeviceId: null,
        loopbackDeviceId: null,
        targetPid: null,
      },
    }),
    merge: (persisted, current) => {
      const p = persisted as Partial<AudioStoreState> | undefined;
      return {
        ...current,
        showMeters: p?.showMeters ?? false,
        config: { ...current.config, ...(p?.config ?? {}) },
      };
    },
  }
  )
);
