import { create } from "zustand";
import { persist, createJSONStorage } from "zustand/middleware";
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

/**
 * How the transcript is shown while recording:
 * - `live`: the text appears as it is spoken (the model redoes the phrase in progress
 *   about once a second: the most work).
 * - `phrases`: each phrase appears once finished (the model only transcribes finished
 *   phrases: almost as light as showing nothing).
 * - `off`: nothing is shown (and the floating window shrinks to a bar of controls).
 * The saved transcript is the same in all three.
 */
export type TextMode = "live" | "phrases" | "off";

interface PerformanceState {
  /**
   * For machines short of resources: no audio meters and no text while recording (main
   * window and floating window). The recording and the saved transcript are the same.
   */
  performanceMode: boolean;
  textMode: TextMode;
  /** The last mode that showed text, to go back to from «off». */
  lastVisibleMode: "live" | "phrases";
  setPerformanceMode: (on: boolean) => void;
  setTextMode: (mode: TextMode) => void;
}

export const usePerformanceStore = create<PerformanceState>()(
  persist(
    (set) => ({
      performanceMode: false,
      textMode: "live",
      lastVisibleMode: "live",
      setPerformanceMode: (performanceMode) => set({ performanceMode }),
      setTextMode: (textMode) =>
        set((s) => ({ textMode, lastVisibleMode: textMode === "off" ? s.lastVisibleMode : textMode })),
    }),
    {
      name: "transcriptor.performance",
      storage: sharedStorage,
      version: 2,
      // 0.9.1/0.9.2 stored a yes/no «liveText»: yes is «live», no is «off».
      migrate: (persisted) => {
        const p = (persisted ?? {}) as { performanceMode?: boolean; liveText?: boolean; textMode?: TextMode };
        const textMode: TextMode = p.textMode ?? (p.liveText === false ? "off" : "live");
        return { performanceMode: Boolean(p.performanceMode), textMode, lastVisibleMode: textMode === "off" ? "live" : textMode };
      },
    }
  )
);

type Prefs = Pick<PerformanceState, "performanceMode" | "textMode">;

/** The mode that really applies: performance mode always means no text. */
export const effectiveTextMode = (s: Prefs): TextMode => (s.performanceMode ? "off" : s.textMode);
/** Text is shown (live or by phrases). */
export const showsText = (s: Prefs) => effectiveTextMode(s) !== "off";
/** The model computes provisional text: only in live mode. */
export const wantsDrafts = (s: Prefs) => effectiveTextMode(s) === "live";
