import { create } from "zustand";
import { persist } from "zustand/middleware";
import { createJSONStorage } from "zustand/middleware";
import { IS_OVERLAY_WINDOW } from "../lib/persist";

/**
 * Both windows share these preferences. The floating window only reads them (the
 * main window writes), so a stale copy there can never overwrite a newer value.
 */
const sharedStorage = createJSONStorage(() =>
  IS_OVERLAY_WINDOW
    ? {
        length: 0,
        clear: () => {},
        key: () => null,
        getItem: (k: string) => window.localStorage.getItem(k),
        setItem: () => {},
        removeItem: () => {},
      }
    : window.localStorage
);

interface PerformanceState {
  /**
   * For machines short of resources: no audio meters, no live text (main window and
   * floating window), and no provisional text computed by the model. The recording
   * and the saved transcript are exactly the same.
   */
  performanceMode: boolean;
  /** Show the transcript as it is made (off: it is only in the Library afterwards). */
  liveText: boolean;
  setPerformanceMode: (on: boolean) => void;
  setLiveText: (on: boolean) => void;
}

export const usePerformanceStore = create<PerformanceState>()(
  persist(
    (set) => ({
      performanceMode: false,
      liveText: true,
      setPerformanceMode: (performanceMode) => set({ performanceMode }),
      setLiveText: (liveText) => set({ liveText }),
    }),
    { name: "transcriptor.performance", storage: sharedStorage, version: 1 }
  )
);

/** Live text is shown (and computed) only outside performance mode and when wanted. */
export const wantsLiveText = (s: Pick<PerformanceState, "performanceMode" | "liveText">) => !s.performanceMode && s.liveText;
