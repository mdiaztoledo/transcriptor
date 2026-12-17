/** One task of the activity queue (transcriptions and their history). */
export interface ActivityTask {
  id: string;
  /** "import" | "retranscribe" | "gaps" */
  kind: string;
  label: string;
  sessionId: string | null;
  /** "queued" | "running" | "done" | "failed" | "cancelled" */
  status: string;
  position: number;
  message: string;
  resultSessionId: string | null;
  createdAt: string;
  startedAt: string | null;
  finishedAt: string | null;
}

export interface ActivityList {
  open: ActivityTask[];
  history: ActivityTask[];
  paused: boolean;
  runningId: string | null;
}

/** What is using this PC's models: decides whether a recording warns. */
export interface ActivityLoad {
  queuedTranscriptions: number;
  runningTranscription: boolean;
  transcriptionModelLoaded: string | null;
  localAiLoaded: string | null;
  localAiBusy: boolean;
  /** A task in progress would compete with a recording. */
  conflicts: boolean;
}

/** A model in memory and what it costs (RAM and video memory). */
export interface LoadedModel {
  /** "transcription" | "local-ai" */
  kind: string;
  name: string;
  inUse: boolean;
  inUseBy: string | null;
  /** Measured when the model was loaded; null when it could not be measured. */
  memory: { ramBytes: number; vramBytes: number } | null;
  autoReleaseSecs: number;
  gpu: boolean;
}

export interface MemoryReport {
  models: LoadedModel[];
  total: { ramBytes: number; vramBytes: number } | null;
}

export interface UnloadCheck {
  inUse: boolean;
  task: string | null;
}
