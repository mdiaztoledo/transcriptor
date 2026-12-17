import { create } from "zustand";
import type { CaptureConfig } from "../types";

interface RecordingConflictState {
  /** A recording waiting for the user's choice, with the capture it would use. */
  pending: { capture: CaptureConfig } | null;
  ask: (capture: CaptureConfig) => void;
  clear: () => void;
}

/** Holds the question «record with activity in progress?» so it can come from anywhere. */
export const useRecordingConflict = create<RecordingConflictState>()((set) => ({
  pending: null,
  ask: (capture) => set({ pending: { capture } }),
  clear: () => set({ pending: null }),
}));
