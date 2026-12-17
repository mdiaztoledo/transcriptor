import { create } from "zustand";
import {
  cancelActivity,
  clearActivityHistory,
  formatTauriError,
  listActivity,
  moveActivity,
  onActivityChanged,
  setQueuePaused,
  type ActivityList,
  type ActivityTask,
} from "../lib/tauri";

interface ActivityState extends ActivityList {
  loaded: boolean;
  error: string | null;
  refresh: () => Promise<void>;
  pause: (paused: boolean) => Promise<void>;
  move: (id: string, to: number) => Promise<void>;
  cancel: (id: string) => Promise<void>;
  clearHistory: () => Promise<void>;
  clearError: () => void;
  /** The queue was paused for a recording: it resumes when that recording stops. */
  resumeAfterRecording: boolean;
  setResumeAfterRecording: (on: boolean) => void;
}

const EMPTY: ActivityList = { open: [], history: [], paused: false, runningId: null };

/**
 * The activity queue as the screens see it. It is refreshed on every change the backend
 * announces, so the sidebar indicator and the Activity screen never disagree.
 */
export const useActivityStore = create<ActivityState>()((set, get) => ({
  ...EMPTY,
  loaded: false,
  error: null,
  resumeAfterRecording: false,

  setResumeAfterRecording: (on) => set({ resumeAfterRecording: on }),

  refresh: async () => {
    try {
      const list = await listActivity();
      set({ ...list, loaded: true, error: null });
    } catch (err) {
      set({ loaded: true, error: formatTauriError(err) });
    }
  },

  // Errors are rethrown: a dialog that asked the user to choose must not close as if it
  // had worked when the queue did not change.
  pause: async (paused) => {
    try {
      await setQueuePaused(paused);
      set({ paused });
    } catch (err) {
      const msg = formatTauriError(err);
      set({ error: msg });
      throw new Error(msg);
    }
  },

  move: async (id, to) => {
    try {
      await moveActivity(id, to);
      await get().refresh();
    } catch (err) {
      set({ error: formatTauriError(err) });
    }
  },

  cancel: async (id) => {
    try {
      await cancelActivity(id);
      await get().refresh();
    } catch (err) {
      set({ error: formatTauriError(err) });
    }
  },

  clearHistory: async () => {
    try {
      await clearActivityHistory();
      await get().refresh();
    } catch (err) {
      set({ error: formatTauriError(err) });
    }
  },

  clearError: () => set({ error: null }),
}));

/** Keeps the store in step with the backend. Call once, from the app shell. */
export function startActivityWatch(): () => void {
  void useActivityStore.getState().refresh();
  // Progress bars move between events: a light refresh keeps the running task current.
  const timer = setInterval(() => {
    if (!document.hidden && useActivityStore.getState().open.length > 0) {
      void useActivityStore.getState().refresh();
    }
  }, 1500);
  let unlisten: (() => void) | null = null;
  void onActivityChanged(() => void useActivityStore.getState().refresh()).then((fn) => {
    unlisten = fn;
  });
  return () => {
    clearInterval(timer);
    unlisten?.();
  };
}

/** Summary used by the sidebar indicator. */
export function activitySummary(list: Pick<ActivityList, "open" | "runningId">): {
  count: number;
  running: ActivityTask | null;
  queued: number;
} {
  const running = list.open.find((t) => t.status === "running") ?? null;
  const queued = list.open.filter((t) => t.status === "queued").length;
  return { count: list.open.length, running, queued };
}
