import { enterMainMode, enterOverlayMode } from "./tauri";
import { useAudioStore } from "../stores/useAudioStore";
import { usePerformanceStore } from "../stores/usePerformanceStore";

/**
 * «Modo rendimiento»: not a mode you enter and leave, just the lightest settings: text
 * hidden while recording and the audio channels hidden. Everything stays where it is.
 */
export function applyPerformanceSettings() {
  usePerformanceStore.getState().setTextMode("off");
  useAudioStore.getState().setShowMeters(false);
}

/**
 * «Modo compacto»: the same light settings, and the floating window as a bar of
 * controls. What was set before is remembered, so turning it off puts it back.
 */
export async function enterCompactMode() {
  const perf = usePerformanceStore.getState();
  if (!perf.beforeCompact) {
    perf.setBeforeCompact({ textMode: perf.textMode, showMeters: useAudioStore.getState().showMeters });
  }
  applyPerformanceSettings();
  await enterOverlayMode();
}

/** Leaves the compact mode: the view set before comes back. `toMainWindow` also brings the main window back. */
export async function leaveCompactMode(toMainWindow: boolean) {
  const perf = usePerformanceStore.getState();
  const before = perf.beforeCompact;
  if (before) {
    perf.setTextMode(before.textMode);
    useAudioStore.getState().setShowMeters(before.showMeters);
    perf.setBeforeCompact(null);
  }
  if (toMainWindow) await enterMainMode();
}
