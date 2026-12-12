import type { ModelCompatibility } from "./system";

export type ModelEngine =
  | "whisperCpp"
  | "sileroVad"
  | "sherpaOnnx"
  | "onnxEmbedding"
  | "llamaCpp"
  | "llamaRuntime"
  | "whisperRuntime";

export type DownloadState =
  | "idle"
  | "downloading"
  | "verifying"
  | "paused"
  | "completed"
  | "error";

export interface ModelStatusItem {
  id: string;
  name: string;
  engine: ModelEngine;
  filename: string;
  url: string;
  sizeBytes: number;
  sha256: string | null;
  languages: string[];
  estimatedVramMb: number;
  estimatedRamMb: number;
  spanishQuality: string;
  relativeSpeed: string;
  description: string;
  installed: boolean;
  localPath: string | null;
  actualSizeBytes: number | null;
  verifiedSha256: string | null;
  compatibility: ModelCompatibility;
  compatibilityReason: string;
  downloadState: DownloadState;
  isCustom: boolean;
}

export interface DownloadProgressEvent {
  modelId: string;
  status: DownloadState;
  downloadedBytes: number;
  totalBytes: number;
  speedBytesPerSec: number;
  percent: number;
  message: string | null;
}

export interface TranscriptSegment {
  startMs: number;
  endMs: number;
  text: string;
}

export interface OfflineTranscriptionResult {
  modelId: string;
  language: string;
  durationMs: number;
  processingMs: number;
  vadSegmentsCount: number;
  segments: TranscriptSegment[];
  fullText: string;
}
