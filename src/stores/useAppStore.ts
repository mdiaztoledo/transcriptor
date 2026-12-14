import { create } from "zustand";
import { persist } from "zustand/middleware";
import { uiStorage } from "../lib/persist";
import {
  formatTauriError,
  getSystemStatus,
  refreshHardwareReport,
} from "../lib/tauri";
import type { AppSection, SystemStatus, ThemePreference } from "../types";

export type SettingsTab = "general" | "shortcuts" | "storage" | "maintenance" | "system";
export type ModelsTab = "transcription" | "assistant";

interface AppStoreState {
  systemStatus: SystemStatus | null;
  loading: boolean;
  refreshingHardware: boolean;
  error: string | null;
  activeSection: AppSection;
  /** Section shown before the current one (to keep Library and assistant in step). */
  previousSection: AppSection | null;
  settingsTab: SettingsTab;
  modelsTab: ModelsTab;
  navCollapsed: boolean;
  libraryCollectionsOpen: boolean;
  theme: ThemePreference;
  /** The setup wizard is open (first run, or reopened from Settings). */
  setupOpen: boolean;
  setSetupOpen: (open: boolean) => void;
  loadSystemStatus: () => Promise<void>;
  refreshHardware: () => Promise<void>;
  setActiveSection: (section: AppSection) => void;
  openSettings: (tab: SettingsTab) => void;
  setSettingsTab: (tab: SettingsTab) => void;
  openModels: (tab: ModelsTab) => void;
  setModelsTab: (tab: ModelsTab) => void;
  toggleNav: () => void;
  toggleLibraryCollections: () => void;
  setTheme: (theme: ThemePreference) => void;
}

export const useAppStore = create<AppStoreState>()(
  persist(
    (set, get) => ({
      systemStatus: null,
      loading: false,
      refreshingHardware: false,
      error: null,
      activeSection: "recorder",
      previousSection: null,
      settingsTab: "general",
      modelsTab: "transcription",
      navCollapsed: false,
      libraryCollectionsOpen: true,
      theme: "system",
      setupOpen: false,
      setSetupOpen: (setupOpen) => set({ setupOpen }),

      loadSystemStatus: async () => {
        set({ loading: true, error: null });
        try {
          const status = await getSystemStatus();
          set({ systemStatus: status, loading: false });
        } catch (err) {
          set({ loading: false, error: formatTauriError(err) });
        }
      },

      refreshHardware: async () => {
        set({ refreshingHardware: true, error: null });
        try {
          const hardware = await refreshHardwareReport();
          const current = get().systemStatus;
          set({
            refreshingHardware: false,
            systemStatus: current ? { ...current, hardware } : null,
          });
        } catch (err) {
          set({ refreshingHardware: false, error: formatTauriError(err) });
        }
      },

      setActiveSection: (activeSection) =>
        set((s) => ({ activeSection, previousSection: s.activeSection === activeSection ? s.previousSection : s.activeSection })),
      openSettings: (settingsTab) => set((s) => ({ activeSection: "settings", previousSection: s.activeSection, settingsTab })),
      setSettingsTab: (settingsTab) => set({ settingsTab }),
      openModels: (modelsTab) => set((s) => ({ activeSection: "models", previousSection: s.activeSection, modelsTab })),
      setModelsTab: (modelsTab) => set({ modelsTab }),
      toggleNav: () => set((s) => ({ navCollapsed: !s.navCollapsed })),
      toggleLibraryCollections: () =>
        set((s) => ({ libraryCollectionsOpen: !s.libraryCollectionsOpen })),
      setTheme: (theme) => set({ theme }),
    }),
    {
      name: "transcriptor.ui",
      storage: uiStorage,
      version: 2,
      partialize: (s) => ({
        theme: s.theme,
        navCollapsed: s.navCollapsed,
        libraryCollectionsOpen: s.libraryCollectionsOpen,
      }),
    }
  )
);
