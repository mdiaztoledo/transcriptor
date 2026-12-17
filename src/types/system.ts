export type GpuVendor = "nvidia" | "amd" | "intel" | "unknown";

export type ComputeBackend = "cuda" | "vulkan" | "directMl" | "cpu";

export type ModelCompatibility = "optimal" | "compatible" | "limited";

export interface GpuInfo {
  name: string;
  vendor: GpuVendor;
  vramMb: number;
  sharedMemoryMb: number;
  isDedicated: boolean;
  supportsCuda: boolean;
  supportsVulkan: boolean;
  supportsDirectml: boolean;
}

export interface CpuInfo {
  brand: string;
  physicalCores: number;
  logicalCores: number;
  hasAvx2: boolean;
  hasFma: boolean;
}

export interface ModelRecommendation {
  id: string;
  name: string;
  engine: string;
  estimatedVramMb: number;
  estimatedRamMb: number;
  spanishQuality: string;
  compatibility: ModelCompatibility;
  reason: string;
}

export interface HardwareReport {
  osName: string;
  osVersion: string;
  cpu: CpuInfo;
  totalRamMb: number;
  availableRamMb: number;
  gpus: GpuInfo[];
  recommendedBackend: ComputeBackend;
  availableBackends: ComputeBackend[];
  recommendations: ModelRecommendation[];
}

export interface DatabaseStatus {
  sqliteVersion: string;
  journalMode: string;
  fts5Enabled: boolean;
  vecEnabled: boolean;
  vecVersion: string | null;
  schemaVersion: number;
  dbPath: string;
}

export interface SystemStatus {
  appVersion: string;
  dataDir: string;
  modelsDir: string;
  audioDir: string;
  database: DatabaseStatus;
  hardware: HardwareReport;
}

export interface AppErrorPayload {
  code: string;
  message: string;
}

export type AppSection =
  | "recorder"
  | "library"
  | "models"
  | "ai"
  | "activity"
  | "settings";

export type ThemePreference = "system" | "light" | "dark";

export interface AppSettingsRecord {
  minimizeToTray: boolean;
  showGdprNotice: boolean;
  audioRetentionPolicy: "keep_forever" | "delete_after_days" | string;
  audioRetentionDays: number;
  customModelsDir: string | null;
  hotkeyToggleRecording: string;
  hotkeyTogglePause: string;
  hotkeyToggleMute: string;
  hotkeyQuickBookmark: string;
  hotkeyToggleOverlay: string;
  launchAtLogin: boolean;
  startMinimized: boolean;
  trashRetentionDays: number;
  /** "opus" | "mp3" | "flac" | "wav" */
  audioFormat: string;
  audioBitrateKbps: number;
  /** "auto" uses the NVIDIA/GPU engine when available; "cpu" forces the processor. */
  acceleration: string;
  updatedAt: string;
}

export interface SaveAppSettingsInput {
  minimizeToTray: boolean;
  showGdprNotice: boolean;
  audioRetentionPolicy: string;
  audioRetentionDays: number;
  customModelsDir: string | null;
  hotkeyToggleRecording: string;
  hotkeyTogglePause: string;
  hotkeyToggleMute: string;
  hotkeyQuickBookmark: string;
  hotkeyToggleOverlay: string;
  launchAtLogin: boolean;
  startMinimized: boolean;
  trashRetentionDays: number;
  audioFormat: string;
  audioBitrateKbps: number;
  acceleration: string;
}

export interface StorageLocations {
  dataDir: string;
  modelsDir: string;
  defaultDataDir: string;
  defaultModelsDir: string;
  restartRequired: boolean;
}

export interface AudioRetentionReport {
  filesRemoved: number;
  bytesFreed: number;
  sessionsUpdated: number;
  totalAudioFiles: number;
  totalAudioBytes: number;
}

export interface AppShortcutEvent {
  action: "toggleRecording" | "togglePause" | "toggleMute" | "quickBookmark" | string;
  paused: boolean | null;
  micMuted: boolean | null;
  timestampMs: number | null;
}
