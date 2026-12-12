import { createJSONStorage } from "zustand/middleware";

export const IS_OVERLAY_WINDOW =
  typeof window !== "undefined" &&
  new URLSearchParams(window.location.search).get("mode") === "overlay";

const noopStorage: Storage = {
  length: 0,
  clear: () => {},
  getItem: () => null,
  key: () => null,
  removeItem: () => {},
  setItem: () => {},
};

/**
 * Persisted UI preferences live in the main window only. The overlay webview
 * shares localStorage and would otherwise overwrite newer values with its
 * stale in-memory copy on every live event.
 */
export const uiStorage = createJSONStorage(() =>
  IS_OVERLAY_WINDOW ? noopStorage : window.localStorage
);
