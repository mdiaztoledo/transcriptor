import type { AudioChannel, CaptureConfig } from "./audio";

export interface VadConfig {
  threshold: number;
  minSilenceMs: number;
  minSpeechMs: number;
  maxSegmentMs: number;
  speechPadMs: number;
}

export interface LiveSessionConfig {
  capture: CaptureConfig;
  modelId: string;
  language: string;
  initialPrompt: string | null;
  vad: VadConfig;
  enableDiarization: boolean;
  partialIntervalMs: number | null;
  sessionTitle?: string | null;
  folderId?: string | null;
  tagIds?: string[];
  saveAudio?: boolean;
  recordOnly?: boolean;
  /** Compute the provisional text while people speak (off: much less work). */
  livePreview?: boolean;
}

export interface LivePartialEvent {
  /** Session the text belongs to (a stopped one may still be finishing). */
  sessionId?: string | null;
  utteranceId: number;
  channel: AudioChannel;
  speakerLabel: string;
  startMs: number;
  endMs: number;
  text: string;
  latencyMs: number;
}

export interface LiveFinalEvent {
  sessionId?: string | null;
  id: string;
  utteranceId: number;
  channel: AudioChannel;
  speakerLabel: string;
  startMs: number;
  endMs: number;
  text: string;
  latencyMs: number;
}

export interface LiveSessionStatus {
  active: boolean;
  paused: boolean;
  /** Transcription stopped while the audio keeps being recorded. */
  transcriptionPaused: boolean;
  micMuted: boolean;
  sessionId: string | null;
  elapsedMs: number;
  modelId: string | null;
  engineId: string | null;
  language: string;
  diarizationActive: boolean;
  segmentsCount: number;
  avgLatencyMs: number;
  /** Speech audio waiting to be transcribed; grows when the model is slower than real time. */
  backlogMs: number;
  /** The audio file could not be written (disk full, folder gone): it is not being saved. */
  audioWriteFailed?: boolean;
  /** Provisional text is being computed while people speak. */
  livePreview?: boolean;
}

export interface LiveSessionSummary {
  sessionId: string | null;
  audioPath: string | null;
  durationMs: number;
  segments: LiveFinalEvent[];
  avgLatencyMs: number;
}

export interface ImportedTranscriptSegment {
  startMs: number;
  endMs: number;
  speakerLabel: string;
  text: string;
}

export interface ImportedTranscriptionResult {
  filePath: string;
  modelId: string;
  engineId: string;
  language: string;
  durationMs: number;
  processingMs: number;
  vadSegmentsCount: number;
  diarizationUsed: boolean;
  segments: ImportedTranscriptSegment[];
  fullText: string;
  sessionId: string | null;
  audioPath: string | null;
}
