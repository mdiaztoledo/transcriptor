import { create } from "zustand";
import { persist } from "zustand/middleware";
import { uiStorage } from "../lib/persist";
import {
  checkForUpdates,
  downloadUpdate,
  formatTauriError,
  installUpdate,
  onUpdateProgress,
  type UpdateInfo,
} from "../lib/tauri";

export type UpdateStep = "idle" | "checking" | "downloading" | "ready" | "installing";

interface UpdateState {
  info: UpdateInfo | null;
  step: UpdateStep;
  error: string | null;
  progress: { downloadedBytes: number; totalBytes: number } | null;
  /** When the last search that reached GitHub finished (ISO), and whether it was automatic. */
  lastCheckedAt: string | null;
  lastCheckAutomatic: boolean;
  /** Version whose notice the user dismissed («Más tarde»): it is not announced again. */
  dismissedVersion: string | null;

  /** `silent`: the automatic search at start — errors are not shown. */
  check: (silent?: boolean) => Promise<void>;
  download: () => Promise<void>;
  install: () => Promise<void>;
  dismiss: () => void;
  clearError: () => void;
}

export const useUpdateStore = create<UpdateState>()(
  persist(
    (set, get) => ({
      info: null,
      step: "idle",
      error: null,
      progress: null,
      lastCheckedAt: null,
      lastCheckAutomatic: false,
      dismissedVersion: null,

      check: async (silent = false) => {
        if (get().step !== "idle") return;
        set({ step: silent ? "idle" : "checking", error: null });
        try {
          const info = await checkForUpdates();
          set({ info, lastCheckedAt: new Date().toISOString(), lastCheckAutomatic: silent });
        } catch (err) {
          if (!silent) set({ error: formatTauriError(err) });
        }
        if (!silent) set({ step: "idle" });
      },

      download: async () => {
        if (get().step !== "idle") return;
        set({ step: "downloading", error: null, progress: null });
        try {
          await downloadUpdate();
          set({ step: "ready" });
        } catch (err) {
          set({ step: "idle", error: formatTauriError(err) });
        }
      },

      install: async () => {
        if (get().step !== "ready") return;
        set({ step: "installing", error: null });
        try {
          await installUpdate(); // the app closes itself when the installer starts
        } catch (err) {
          set({ step: "ready", error: formatTauriError(err) });
        }
      },

      dismiss: () => {
        const v = get().info?.latest;
        if (v) set({ dismissedVersion: v });
      },
      clearError: () => set({ error: null }),
    }),
    {
      name: "transcriptor.updates",
      storage: uiStorage,
      version: 1,
      partialize: (s) => ({
        lastCheckedAt: s.lastCheckedAt,
        lastCheckAutomatic: s.lastCheckAutomatic,
        dismissedVersion: s.dismissedVersion,
      }),
    }
  )
);

let started = false;

/**
 * Once per start of the app (main window): waits a few seconds so it never competes with
 * the start-up, then looks for a newer version without any message. Only a newer version
 * is announced; a failure (no Internet…) is ignored and keeps the date of the last search.
 */
export function startAutomaticUpdateCheck() {
  if (started) return;
  started = true;
  void onUpdateProgress((p) => useUpdateStore.setState({ progress: p }));
  window.setTimeout(() => void useUpdateStore.getState().check(true), 4000);
}

/** «hoy a las 10:15», «ayer a las 18:02» or «18 dic 2026, 10:15». */
export function describeCheckTime(iso: string, now = new Date()): string {
  const d = new Date(iso);
  if (Number.isNaN(d.getTime())) return "";
  const time = d.toLocaleTimeString("es-ES", { hour: "2-digit", minute: "2-digit" });
  const day = (x: Date) => new Date(x.getFullYear(), x.getMonth(), x.getDate()).getTime();
  const diffDays = Math.round((day(now) - day(d)) / 86_400_000);
  if (diffDays === 0) return `hoy a las ${time}`;
  if (diffDays === 1) return `ayer a las ${time}`;
  return `${d.toLocaleDateString("es-ES", { day: "numeric", month: "short", year: "numeric" })}, ${time}`;
}
