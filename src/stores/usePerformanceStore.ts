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

/** What the compact mode changed, to put it back when it is turned off. */
export interface ViewBeforeCompact {
  textMode: TextMode;
  showMeters: boolean;
}

interface PerformanceState {
  textMode: TextMode;
  /** The last mode that showed text, to go back to from «off». */
  lastVisibleMode: "live" | "phrases";
  /** Set while the compact mode is on: the view to restore. */
  beforeCompact: ViewBeforeCompact | null;
  setTextMode: (mode: TextMode) => void;
  setBeforeCompact: (v: ViewBeforeCompact | null) => void;
}

export const usePerformanceStore = create<PerformanceState>()(
  persist(
    (set) => ({
      textMode: "live",
      lastVisibleMode: "live",
      beforeCompact: null,
      setTextMode: (textMode) =>
        set((s) => ({ textMode, lastVisibleMode: textMode === "off" ? s.lastVisibleMode : textMode })),
      setBeforeCompact: (beforeCompact) => set({ beforeCompact }),
    }),
    {
      name: "transcriptor.performance",
      storage: sharedStorage,
      version: 3,
      // 0.9.1/0.9.2 stored a yes/no «liveText»; up to 0.10.0 a «performanceMode» switch,
      // which meant «text hidden»: both become the text mode they stood for.
      migrate: (persisted) => {
        const p = (persisted ?? {}) as { performanceMode?: boolean; liveText?: boolean; textMode?: TextMode };
        let textMode: TextMode = p.textMode ?? (p.liveText === false ? "off" : "live");
        if (p.performanceMode) textMode = "off";
        return { textMode, lastVisibleMode: textMode === "off" ? "live" : textMode, beforeCompact: null };
      },
    }
  )
);

type Prefs = Pick<PerformanceState, "textMode">;

/** The text mode in force. */
export const effectiveTextMode = (s: Prefs): TextMode => s.textMode;
/** Text is shown (live or by phrases). */
export const showsText = (s: Prefs) => effectiveTextMode(s) !== "off";
/** The model computes provisional text: only in live mode. */
export const wantsDrafts = (s: Prefs) => effectiveTextMode(s) === "live";
