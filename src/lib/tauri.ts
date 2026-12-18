import { invoke } from "@tauri-apps/api/core";
import { emit, listen, type UnlistenFn } from "@tauri-apps/api/event";
import type {
  AiContextOptions,
  AiProfileRecord,
  AiStreamDeltaEvent,
  AiStreamDoneEvent,
  AiStreamErrorEvent,
  AppErrorPayload,
  AppSettingsRecord,
  AppShortcutEvent,
  AudioCaptureStatus,
  AudioDeviceChangeEvent,
  AudioDevicesSnapshot,
  AudioLevelsEvent,
  AudioRetentionReport,
  BatchResult,
  CaptureConfig,
  ConnectionTestResult,
  DownloadProgressEvent,
  EmbeddingSettingsRecord,
  DocumentSearchHit,
  ExportFormat,
  ExportOptions,
  HubFile,
  HubRepoHit,
  LocalLlmStatus,
  MaintenanceReport,
  StorageLocations,
  ExportOutput,
  FolderRecord,
  GlobalChatMessageRecord,
  HardwareReport,
  ImportedTranscriptionResult,
  LiveFinalEvent,
  LivePartialEvent,
  LiveSessionConfig,
  LiveSessionStatus,
  LiveSessionSummary,
  ModelEngine,
  ModelStatusItem,
  NoteRecord,
  OfflineTranscriptionResult,
  PromptTemplateRecord,
  ProviderKind,
  RagCitation,
  RagIndexStats,
  RagReindexProgressEvent,
  SaveAiProfileInput,
  SaveAppSettingsInput,
  SaveEmbeddingSettingsInput,
  SavePromptTemplateInput,
  SearchFilters,
  SearchHit,
  SegmentRecord,
  SessionAiState,
  SessionChatMessageRecord,
  SessionDetail,
  SessionFilter,
  SessionSummaryRecord,
  SystemStatus,
  TagRecord,
  WavTestReport,
} from "../types";

export function formatTauriError(err: unknown): string {
  if (typeof err === "string") {
    return err;
  }
  if (err && typeof err === "object") {
    const payload = err as Partial<AppErrorPayload>;
    if (typeof payload.message === "string" && payload.message.length > 0) {
      return payload.message;
    }
  }
  if (err instanceof Error && err.message) {
    return err.message;
  }
  return "Se produjo un error inesperado al comunicarse con el núcleo nativo.";
}

export async function getSystemStatus(): Promise<SystemStatus> {
  return invoke<SystemStatus>("get_system_status");
}

export async function refreshHardwareReport(): Promise<HardwareReport> {
  return invoke<HardwareReport>("refresh_hardware_report");
}

export async function listAudioSources(): Promise<AudioDevicesSnapshot> {
  return invoke<AudioDevicesSnapshot>("list_audio_sources");
}

export async function startAudioCapture(
  config: CaptureConfig
): Promise<AudioCaptureStatus> {
  return invoke<AudioCaptureStatus>("start_audio_capture", { config });
}

export async function stopAudioCapture(): Promise<AudioCaptureStatus> {
  return invoke<AudioCaptureStatus>("stop_audio_capture");
}

export async function getAudioStatus(): Promise<AudioCaptureStatus> {
  return invoke<AudioCaptureStatus>("get_audio_status");
}

export async function recordAudioTest(
  config: CaptureConfig,
  durationSecs = 5
): Promise<WavTestReport> {
  return invoke<WavTestReport>("record_audio_test", {
    config,
    durationSecs,
  });
}

export function onAudioLevels(
  callback: (event: AudioLevelsEvent) => void
): Promise<UnlistenFn> {
  return listen<AudioLevelsEvent>("audio:levels", (ev) => callback(ev.payload));
}

/** All channels silent for a while during a recording (and when sound returns). */
export interface AudioSilenceEvent {
  silent: boolean;
  silentMs: number;
  /** At the start of a recording: most likely the wrong devices. */
  early: boolean;
}

export function onAudioSilence(callback: (event: AudioSilenceEvent) => void): Promise<UnlistenFn> {
  return listen<AudioSilenceEvent>("audio:silence", (ev) => callback(ev.payload));
}

export function onAudioEcho(callback: (echo: boolean) => void): Promise<UnlistenFn> {
  return listen<boolean>("audio:echo", (ev) => callback(ev.payload));
}

/** Level bars on screen or not; while off the backend computes and sends nothing. */
export const setAudioLevelsEnabled = (enabled: boolean) => invoke<void>("set_audio_levels_enabled", { enabled });

export function onAudioDeviceEvent(
  callback: (event: AudioDeviceChangeEvent) => void
): Promise<UnlistenFn> {
  return listen<AudioDeviceChangeEvent>("audio:device-event", (ev) =>
    callback(ev.payload)
  );
}

export async function listModelCatalog(): Promise<ModelStatusItem[]> {
  return invoke<ModelStatusItem[]>("list_model_catalog");
}

export async function downloadModel(modelId: string): Promise<ModelStatusItem[]> {
  return invoke<ModelStatusItem[]>("download_model", { modelId });
}

export async function pauseModelDownload(modelId: string): Promise<void> {
  return invoke<void>("pause_model_download", { modelId });
}

export async function cancelModelDownload(modelId: string): Promise<void> {
  return invoke<void>("cancel_model_download", { modelId });
}

export async function deleteModel(modelId: string): Promise<ModelStatusItem[]> {
  return invoke<ModelStatusItem[]>("delete_model", { modelId });
}

export async function importLocalModel(
  filePath: string,
  name: string | null,
  engine: ModelEngine
): Promise<ModelStatusItem[]> {
  return invoke<ModelStatusItem[]>("import_local_model", {
    filePath,
    name,
    engine,
  });
}

export async function transcribeWavOffline(params: {
  wavPath: string;
  modelId: string;
  language?: string;
  initialPrompt?: string | null;
  useVad?: boolean;
}): Promise<OfflineTranscriptionResult> {
  return invoke<OfflineTranscriptionResult>("transcribe_wav_offline", {
    wavPath: params.wavPath,
    modelId: params.modelId,
    language: params.language,
    initialPrompt: params.initialPrompt,
    useVad: params.useVad,
  });
}

export function onModelDownloadProgress(
  callback: (event: DownloadProgressEvent) => void
): Promise<UnlistenFn> {
  return listen<DownloadProgressEvent>("model:download-progress", (ev) =>
    callback(ev.payload)
  );
}

export async function startLiveTranscription(
  config: LiveSessionConfig
): Promise<LiveSessionStatus> {
  return invoke<LiveSessionStatus>("start_live_transcription", { config });
}

export async function stopLiveTranscription(): Promise<LiveSessionSummary> {
  return invoke<LiveSessionSummary>("stop_live_transcription");
}

export async function setLivePaused(paused: boolean): Promise<LiveSessionStatus> {
  return invoke<LiveSessionStatus>("set_live_paused", { paused });
}

export async function setLiveTranscriptionPaused(paused: boolean): Promise<LiveSessionStatus> {
  return invoke<LiveSessionStatus>("set_live_transcription_paused", { paused });
}

/** Resumes a stopped transcription, optionally with another model or language. */
export async function resumeLiveTranscription(params: { modelId?: string | null; language?: string | null }): Promise<LiveSessionStatus> {
  return invoke<LiveSessionStatus>("resume_live_transcription", {
    modelId: params.modelId ?? null,
    language: params.language ?? null,
  });
}

export interface AudioFileInfo {
  path: string;
  fileName: string;
  format: string;
  formatLabel: string;
  lossless: boolean;
  sizeBytes: number;
  durationMs: number;
  sampleRate: number;
  channels: number;
  bitrateKbps: number;
  modifiedAt: string | null;
}

export interface ConversionAdvice {
  /** "ok" | "warn" | "same" */
  level: string;
  message: string;
  estimatedBytes: number;
}

export interface AudioFolderEntry {
  path: string;
  fileName: string;
  format: string;
  sizeBytes: number;
  modifiedAt: string | null;
  sessionId: string | null;
  sessionTitle: string | null;
}

export interface AudioFolderReport {
  audioDir: string;
  totalFiles: number;
  totalBytes: number;
  unoptimised: AudioFolderEntry[];
  unoptimisedBytes: number;
  orphans: AudioFolderEntry[];
  orphanBytes: number;
  missingFiles: number;
  all: AudioFolderEntry[];
}

export interface FileBatchResult {
  done: number;
  failed: number;
  bytes: number;
}

export const getSessionAudioInfo = (sessionId: string) =>
  invoke<AudioFileInfo | null>("get_session_audio_info", { sessionId });
export const getConversionAdvice = (sessionId: string, format: string, bitrateKbps?: number | null) =>
  invoke<ConversionAdvice>("get_conversion_advice", { sessionId, format, bitrateKbps: bitrateKbps ?? null });
export const convertSessionAudio = (sessionId: string, format: string, bitrateKbps?: number | null) =>
  invoke<AudioFileInfo>("convert_session_audio", { sessionId, format, bitrateKbps: bitrateKbps ?? null });
export const exportSessionAudio = (sessionId: string, destPath: string, format?: string | null, bitrateKbps?: number | null) =>
  invoke<string>("export_session_audio", { sessionId, destPath, format: format ?? null, bitrateKbps: bitrateKbps ?? null });
export const scanAudioFolder = () => invoke<AudioFolderReport>("scan_audio_folder");
export const deleteOrphanAudio = (paths: string[]) => invoke<FileBatchResult>("delete_orphan_audio", { paths });
export const adoptOrphanAudio = (paths: string[], folderId?: string | null) =>
  invoke<FileBatchResult>("adopt_orphan_audio", { paths, folderId: folderId ?? null });
export const removeSessionsAudioToTrash = (sessionIds: string[]) =>
  invoke<FileBatchResult>("remove_sessions_audio_to_trash", { sessionIds });
export const importAudioOnly = (
  filePath: string,
  opts: { folderId?: string | null; language?: string | null; title?: string | null; tagIds?: string[]; keepOriginal?: boolean } = {}
) =>
  invoke<SessionSummaryRecord>("import_audio_only", {
    filePath,
    folderId: opts.folderId ?? null,
    language: opts.language ?? null,
    title: opts.title ?? null,
    tagIds: opts.tagIds ?? [],
    keepOriginal: opts.keepOriginal ?? false,
  });

export interface GapTranscriptionResult {
  gapsDone: number;
  segmentsAdded: number;
  gapsLeft: number;
}

export async function transcribePendingGaps(params: {
  jobId?: string;
  sessionId: string;
  modelId: string;
  language?: string | null;
  initialPrompt?: string | null;
}): Promise<GapTranscriptionResult> {
  return invoke<GapTranscriptionResult>("transcribe_pending_gaps", {
    jobId: params.jobId ?? null,
    sessionId: params.sessionId,
    modelId: params.modelId,
    language: params.language ?? null,
    initialPrompt: params.initialPrompt ?? null,
  });
}

export interface CompressResult {
  converted: number;
  skipped: number;
  failed: number;
  bytesBefore: number;
  bytesAfter: number;
}

export async function compressSessionsAudio(params: {
  sessionIds?: string[] | null;
  format?: string | null;
  bitrateKbps?: number | null;
}): Promise<CompressResult> {
  return invoke<CompressResult>("compress_sessions_audio", {
    sessionIds: params.sessionIds ?? null,
    format: params.format ?? null,
    bitrateKbps: params.bitrateKbps ?? null,
  });
}

export async function getLiveStatus(): Promise<LiveSessionStatus> {
  return invoke<LiveSessionStatus>("get_live_status");
}

export async function getLiveSegments(): Promise<LiveFinalEvent[]> {
  return invoke<LiveFinalEvent[]>("get_live_segments");
}

export type JobPhase = "preparing" | "readingAudio" | "analysing" | "transcribing" | "saving" | "done" | "failed" | "cancelled";

/** Progress of an import or a retranscription (`job:progress`). */
export interface JobProgress {
  jobId: string;
  kind: "import" | "retranscribe" | "gaps" | "review";
  label: string;
  phase: JobPhase;
  /** 0 to 1 over the whole job. */
  fraction: number;
  audioMs: number;
  elapsedMs: number;
  remainingMs: number | null;
  /** Seconds of audio per second of work. */
  speedX: number | null;
  message: string;
  sessionId: string | null;
}

// --- Transcripts from other tools, sessions without audio, comparison and merge ---

export interface ParsedLine {
  speaker: string;
  startMs: number | null;
  endMs: number | null;
  text: string;
}

export interface ParsedTranscript {
  format: string;
  lines: ParsedLine[];
  hasTimes: boolean;
  speakers: string[];
  words: number;
}

export interface TranscriptPreview {
  fileName: string | null;
  source: string;
  parsed: ParsedTranscript;
  sample: ParsedLine[];
  durationMs: number | null;
  warnings: string[];
}

export interface SessionTranscriptRecord {
  id: string;
  sessionId: string;
  title: string;
  source: string;
  fileName: string | null;
  wordCount: number;
  hasTimes: boolean;
  speakers: string[];
  useInAi: boolean;
  createdAt: string;
  updatedAt: string;
}

export interface SessionTranscriptDetail extends SessionTranscriptRecord {
  lines: ParsedLine[];
}

export interface TranscriptInput {
  path?: string | null;
  text?: string | null;
  title?: string | null;
}

export interface TranscriptDifference {
  id: number;
  kind: "replace" | "insert" | "delete";
  primaryText: string;
  supportText: string;
  contextBefore: string;
  contextAfter: string;
  startMs: number | null;
  primarySpeaker: string;
  supportSpeaker: string;
  minor: boolean;
  block: boolean;
}

export interface SpeakerSuggestion {
  from: string;
  to: string;
  share: number;
  fragments: number;
}

export interface TranscriptComparison {
  transcriptId: string;
  fingerprint: string;
  similarity: number;
  primaryWords: number;
  supportWords: number;
  differences: TranscriptDifference[];
  relevant: number;
  speakers: SpeakerSuggestion[];
  fragmentsWithSpeaker: number;
  supportHasSpeakers: boolean;
}

export interface MergeDecision {
  id: number;
  choice: "primary" | "support" | "custom";
  text?: string | null;
}

export interface AiVerdict {
  id: number;
  choice: "primary" | "support" | "custom";
  text?: string | null;
  reason: string;
}

export interface AiReview {
  verdicts: AiVerdict[];
  summary: string;
  model: string;
  reviewed: number;
}

export const TRANSCRIPT_EXTENSIONS = ["vtt", "srt", "txt", "md", "markdown", "docx"];

export const previewTranscriptFile = (path: string) => invoke<TranscriptPreview>("preview_transcript_file", { path });
export const previewTranscriptText = (text: string) => invoke<TranscriptPreview>("preview_transcript_text", { text });
/** Adds a transcript; returns the supporting record, or null when it became the main one. */
export const addSessionTranscript = (sessionId: string, input: TranscriptInput, asMain = false) =>
  invoke<SessionTranscriptRecord | null>("add_session_transcript", { sessionId, input, asMain });
export const createManualSession = (input: {
  title: string;
  startedAt?: string | null;
  durationMs?: number | null;
  folderId?: string | null;
  tagIds?: string[];
  language?: string | null;
  transcript?: TranscriptInput | null;
}) => invoke<SessionSummaryRecord>("create_manual_session", { input });
export const listSessionTranscripts = (sessionId: string) =>
  invoke<SessionTranscriptRecord[]>("list_session_transcripts", { sessionId });
export const getSessionTranscript = (transcriptId: string) =>
  invoke<SessionTranscriptDetail>("get_session_transcript", { transcriptId });
export const updateSessionTranscript = (transcriptId: string, patch: { title?: string; useInAi?: boolean }) =>
  invoke<void>("update_session_transcript", { transcriptId, title: patch.title ?? null, useInAi: patch.useInAi ?? null });
export const deleteSessionTranscript = (transcriptId: string) => invoke<void>("delete_session_transcript", { transcriptId });
export const promoteSessionTranscript = (transcriptId: string) => invoke<number>("promote_session_transcript", { transcriptId });
export const compareSessionTranscript = (transcriptId: string) =>
  invoke<TranscriptComparison>("compare_session_transcript", { transcriptId });
export const reviewTranscriptDifferences = (jobId: string, transcriptId: string, profileId?: string | null, includeMinor = false) =>
  invoke<AiReview>("review_transcript_differences", { jobId, transcriptId, profileId: profileId ?? null, includeMinor });
export const applyTranscriptMerge = (transcriptId: string, fingerprint: string, decisions: MergeDecision[], useSpeakers: boolean) =>
  invoke<{ textsChanged: number; speakersChanged: number }>("apply_transcript_merge", { transcriptId, fingerprint, decisions, useSpeakers });

export interface ImportOptions {
  filePath: string;
  title?: string | null;
  folderId?: string | null;
  tagIds?: string[];
  /** "optimised" (default) | "original" | "none" */
  keepAudio?: "optimised" | "original" | "none";
  modelId: string;
  language?: string;
  initialPrompt?: string | null;
  useVad?: boolean;
  enableDiarization?: boolean;
  /** Put the audio on this existing session (created by hand, or with only a Teams text). */
  targetSessionId?: string | null;
}

export interface ImportForecast {
  filePath: string;
  fileName: string;
  sizeBytes: number;
  audioMs: number | null;
  estimateMs: number | null;
  /** True when the estimate comes from a real earlier run on this PC. */
  estimateIsLearned: boolean;
  optimisedBytes: number | null;
}

export interface RetranscribeForecast {
  audioMs: number | null;
  estimateMs: number | null;
  estimateIsLearned: boolean;
}

export const forecastImports = (filePaths: string[], modelId: string) =>
  invoke<ImportForecast[]>("forecast_imports", { filePaths, modelId });
export const forecastRetranscribe = (sessionId: string, modelId: string) =>
  invoke<RetranscribeForecast>("forecast_retranscribe", { sessionId, modelId });
export const forecastGaps = (sessionId: string, modelId: string) =>
  invoke<RetranscribeForecast>("forecast_gaps", { sessionId, modelId });
// --- Activity queue ---
import type { ActivityList, ActivityLoad, ActivityTask } from "../types/activity";
export type { ActivityList, ActivityLoad, ActivityTask };
export const listActivity = () => invoke<ActivityList>("list_activity");
export const setQueuePaused = (paused: boolean) => invoke<boolean>("set_queue_paused", { paused });
export const moveActivity = (id: string, to: number) => invoke<void>("move_activity", { id, to });
export const cancelActivity = (id: string) => invoke<void>("cancel_activity", { id });
export const clearActivityHistory = () => invoke<number>("clear_activity_history");
export const activityLoad = () => invoke<ActivityLoad>("activity_load");
export const enqueueImport = (options: ImportOptions) => invoke<ActivityTask>("enqueue_import", { options });
export const enqueueRetranscribe = (params: { sessionId: string; modelId: string; language?: string | null; initialPrompt?: string | null; enableDiarization?: boolean }) =>
  invoke<ActivityTask>("enqueue_retranscribe", { params: { ...params, language: params.language ?? null, initialPrompt: params.initialPrompt ?? null, enableDiarization: params.enableDiarization ?? false } });
export const enqueueGaps = (params: { sessionId: string; modelId: string; language?: string | null; initialPrompt?: string | null }) =>
  invoke<ActivityTask>("enqueue_gaps", { params: { ...params, language: params.language ?? null, initialPrompt: params.initialPrompt ?? null, enableDiarization: false } });
// --- Models in memory ---
import type { LoadedModel, MemoryReport, UnloadCheck } from "../types/activity";
export type { LoadedModel, MemoryReport, UnloadCheck };
export const loadedModels = () => invoke<MemoryReport>("loaded_models");
export const checkUnloadTranscription = () => invoke<UnloadCheck>("check_unload_transcription");
export const unloadTranscriptionModel = () => invoke<boolean>("unload_transcription_model");
export const unloadLocalAiModel = () => invoke<void>("unload_local_ai_model");
export const onActivityChanged = (callback: (id: string) => void) =>
  listen<string>("activity:changed", (ev) => callback(ev.payload));

export const cancelJob = (jobId: string) => invoke<boolean>("cancel_job", { jobId });

export async function importAndTranscribeMedia(jobId: string, options: ImportOptions): Promise<ImportedTranscriptionResult> {
  return invoke<ImportedTranscriptionResult>("import_and_transcribe_media", { jobId, options });
}

export function onJobProgress(callback: (event: JobProgress) => void): Promise<UnlistenFn> {
  return listen<JobProgress>("job:progress", (ev) => callback(ev.payload));
}

export function onTranscriptPartial(
  callback: (event: LivePartialEvent) => void
): Promise<UnlistenFn> {
  return listen<LivePartialEvent>("transcript:partial", (ev) =>
    callback(ev.payload)
  );
}

export function onTranscriptFinal(
  callback: (event: LiveFinalEvent) => void
): Promise<UnlistenFn> {
  return listen<LiveFinalEvent>("transcript:final", (ev) =>
    callback(ev.payload)
  );
}

// --- Library, Notes, FTS5 Search & Export ---

export async function listFolders(): Promise<FolderRecord[]> {
  return invoke<FolderRecord[]>("list_folders");
}

export async function createFolder(params: {
  name: string;
  parentId?: string | null;
  color?: string | null;
  vocabularyPrompt?: string | null;
}): Promise<FolderRecord> {
  return invoke<FolderRecord>("create_folder", {
    name: params.name,
    parentId: params.parentId ?? null,
    color: params.color ?? null,
    vocabularyPrompt: params.vocabularyPrompt ?? null,
  });
}

export async function updateFolder(params: {
  folderId: string;
  name: string;
  parentId?: string | null;
  color?: string | null;
  vocabularyPrompt?: string | null;
}): Promise<FolderRecord> {
  return invoke<FolderRecord>("update_folder", {
    folderId: params.folderId,
    name: params.name,
    parentId: params.parentId ?? null,
    color: params.color ?? null,
    vocabularyPrompt: params.vocabularyPrompt ?? null,
  });
}

export async function deleteFolder(folderId: string): Promise<void> {
  return invoke<void>("delete_folder", { folderId });
}

export async function listTags(): Promise<TagRecord[]> {
  return invoke<TagRecord[]>("list_tags");
}

export async function createTag(
  name: string,
  color?: string | null
): Promise<TagRecord> {
  return invoke<TagRecord>("create_tag", { name, color: color ?? null });
}

export async function deleteTag(tagId: string): Promise<void> {
  return invoke<void>("delete_tag", { tagId });
}

export async function setSessionTags(
  sessionId: string,
  tagIds: string[]
): Promise<TagRecord[]> {
  return invoke<TagRecord[]>("set_session_tags", { sessionId, tagIds });
}

export async function listSessions(
  filter?: SessionFilter
): Promise<SessionSummaryRecord[]> {
  return invoke<SessionSummaryRecord[]>("list_sessions", {
    filter: filter ?? {},
  });
}

export async function getSessionDetail(sessionId: string): Promise<SessionDetail> {
  return invoke<SessionDetail>("get_session_detail", { sessionId });
}

export async function updateSession(
  sessionId: string,
  patch: {
    title?: string;
    folderId?: string | null;
    summary?: string | null;
    isFavorite?: boolean;
  }
): Promise<SessionSummaryRecord> {
  return invoke<SessionSummaryRecord>("update_session", {
    sessionId,
    patch,
  });
}

export async function deleteSession(sessionId: string): Promise<void> {
  return invoke<void>("delete_session", { sessionId });
}

export async function updateSegment(params: {
  segmentId: number;
  text: string;
  speakerLabel?: string | null;
}): Promise<SegmentRecord> {
  return invoke<SegmentRecord>("update_segment", {
    segmentId: params.segmentId,
    text: params.text,
    speakerLabel: params.speakerLabel ?? null,
  });
}

export async function deleteSegment(segmentId: number): Promise<void> {
  return invoke<void>("delete_segment", { segmentId });
}

/** Deletes several lines at once (and the untranscribed stretches inside a cut). */
export async function deleteSegments(sessionId: string, segmentIds: number[], gapIds: number[] = []): Promise<number> {
  return invoke<number>("delete_segments", { sessionId, segmentIds, gapIds });
}

export async function renameSpeaker(params: {
  sessionId: string;
  oldSpeaker: string;
  newSpeaker: string;
}): Promise<number> {
  return invoke<number>("rename_speaker", params);
}

export async function mergeSegments(
  sessionId: string,
  segmentIds: number[]
): Promise<SegmentRecord> {
  return invoke<SegmentRecord>("merge_segments", { sessionId, segmentIds });
}

export async function splitSegment(
  segmentId: number,
  splitCharIndex: number
): Promise<SegmentRecord[]> {
  return invoke<SegmentRecord[]>("split_segment", {
    segmentId,
    splitCharIndex,
  });
}

export async function createNote(params: {
  sessionId: string;
  timestampMs: number;
  content: string;
}): Promise<NoteRecord> {
  return invoke<NoteRecord>("create_note", params);
}

export async function updateNote(
  noteId: string,
  content: string
): Promise<NoteRecord> {
  return invoke<NoteRecord>("update_note", { noteId, content });
}

export async function deleteNote(noteId: string): Promise<void> {
  return invoke<void>("delete_note", { noteId });
}

export async function searchTranscripts(
  query: string,
  filters?: SearchFilters
): Promise<SearchHit[]> {
  return invoke<SearchHit[]>("search_transcripts", {
    query,
    filters: filters ?? {},
  });
}

export async function exportSessionContent(
  sessionId: string,
  format: ExportFormat,
  options?: ExportOptions
): Promise<ExportOutput> {
  return invoke<ExportOutput>("export_session_content", { sessionId, format, options: options ?? null });
}

export async function exportSessionToFile(
  sessionId: string,
  format: ExportFormat,
  outputPath?: string | null,
  options?: ExportOptions
): Promise<string> {
  return invoke<string>("export_session_to_file", {
    sessionId,
    format,
    outputPath: outputPath ?? null,
    options: options ?? null,
  });
}

export async function exportAiOutput(params: {
  outputId: string;
  format: ExportFormat;
  includeTimestamps: boolean;
  outputPath?: string | null;
}): Promise<ExportOutput> {
  return invoke<ExportOutput>("export_ai_output", {
    outputId: params.outputId,
    format: params.format,
    includeTimestamps: params.includeTimestamps,
    outputPath: params.outputPath ?? null,
  });
}

// --- Session lifecycle & maintenance ---

export const trashSessions = (sessionIds: string[]) => invoke<BatchResult>("trash_sessions", { sessionIds });
export const restoreSessions = (sessionIds: string[]) => invoke<BatchResult>("restore_sessions", { sessionIds });
export const archiveSessions = (sessionIds: string[], archived: boolean) =>
  invoke<BatchResult>("archive_sessions", { sessionIds, archived });
export const deleteSessionsPermanently = (sessionIds: string[]) =>
  invoke<BatchResult>("delete_sessions_permanently", { sessionIds });
export const emptyTrash = () => invoke<BatchResult>("empty_trash");
export const deleteSessionsAudio = (sessionIds: string[]) =>
  invoke<BatchResult>("delete_sessions_audio", { sessionIds });
export const moveSessionsToFolder = (sessionIds: string[], folderId: string | null) =>
  invoke<BatchResult>("move_sessions_to_folder", { sessionIds, folderId });
export const tagSessions = (sessionIds: string[], tagId: string) =>
  invoke<BatchResult>("tag_sessions", { sessionIds, tagId });
/** Adds and/or removes several tags on several sessions in one go. */
export const setTagsOnSessions = (sessionIds: string[], addTagIds: string[], removeTagIds: string[]) =>
  invoke<BatchResult>("set_tags_on_sessions", { sessionIds, addTagIds, removeTagIds });
export const finalizeStuckSession = (sessionId: string) => invoke<void>("finalize_stuck_session", { sessionId });
export const getMaintenanceReport = () => invoke<MaintenanceReport>("get_maintenance_report");
export const runLibraryMaintenance = () => invoke<BatchResult>("run_library_maintenance");
export const revealSessionAudio = (sessionId: string | null) =>
  invoke<void>("reveal_session_audio", { sessionId });

export async function retranscribeSession(params: {
  jobId: string;
  sessionId: string;
  modelId: string;
  language?: string | null;
  initialPrompt?: string | null;
  enableDiarization?: boolean;
}): Promise<SessionDetail> {
  return invoke<SessionDetail>("retranscribe_session", {
    jobId: params.jobId,
    sessionId: params.sessionId,
    modelId: params.modelId,
    language: params.language ?? null,
    initialPrompt: params.initialPrompt ?? null,
    enableDiarization: params.enableDiarization ?? false,
  });
}

// --- Local LLM & translation ---

export const getLocalLlmStatus = () => invoke<LocalLlmStatus>("get_local_llm_status");
export const stopLocalLlm = () => invoke<void>("stop_local_llm");
export const selectLocalLlmModel = (modelId: string, makeDefault?: boolean) =>
  invoke<AiProfileRecord>("use_local_llm_model", { modelId, makeDefault: makeDefault ?? null });

export async function translateSession(params: {
  requestId: string;
  sessionId: string;
  profileId: string;
  targetLanguage: string;
}): Promise<void> {
  return invoke<void>("translate_session", {
    requestId: params.requestId,
    sessionId: params.sessionId,
    profileId: params.profileId,
    targetLanguage: params.targetLanguage,
  });
}

export const searchDocuments = (query: string, filters?: SearchFilters) =>
  invoke<DocumentSearchHit[]>("search_documents", { query, filters: filters ?? {} });

export const searchHubModels = (query: string) => invoke<HubRepoHit[]>("search_hub_models", { query });
export const listHubFiles = (repoId: string) => invoke<HubFile[]>("list_hub_files", { repoId });
export const addHubModel = (repoId: string, file: HubFile) =>
  invoke<ModelStatusItem[]>("add_hub_model", {
    repoId,
    file: file.path,
    sizeBytes: file.sizeBytes,
    sha256: file.sha256,
  });

// --- Storage locations ---

export const getStorageLocations = () => invoke<StorageLocations>("get_storage_locations");
export const changeStorageLocation = (kind: "data" | "models", newDir: string | null, copyExisting: boolean) =>
  invoke<StorageLocations>("change_storage_location", { kind, newDir, copyExisting });
export const restartApp = () => invoke<void>("restart_app");

// --- AI Engine, Profiles, Templates & Streaming Chat ---

export async function listAiProfiles(): Promise<AiProfileRecord[]> {
  return invoke<AiProfileRecord[]>("list_ai_profiles");
}

export async function saveAiProfile(params: {
  input: SaveAiProfileInput;
  apiKey?: string | null;
  clearApiKey?: boolean;
}): Promise<AiProfileRecord> {
  return invoke<AiProfileRecord>("save_ai_profile", {
    input: params.input,
    apiKey: params.apiKey ?? null,
    clearApiKey: params.clearApiKey ?? false,
  });
}

export async function deleteAiProfile(profileId: string): Promise<void> {
  return invoke<void>("delete_ai_profile", { profileId });
}

export interface ModelProbeResult {
  ok: boolean;
  message: string;
  reply: string | null;
  /** Set when the model only works at another temperature (usually 1.0). */
  suggestedTemperature: number | null;
  elapsedMs: number;
}

export type TranscriptionPreference = "fast" | "balanced" | "accurate";
export type AssistantChoice = "local" | "cloud" | "existingServer" | "none";

export interface SetupPlan {
  machineSummary: string;
  items: { modelId: string; name: string; reason: string; sizeBytes: number; installed: boolean }[];
  downloadBytes: number;
  transcriptionModelId: string;
  assistantModelId: string | null;
  /** How to show the text while recording on this PC. */
  textMode: "live" | "phrases" | "off";
  textModeReason: string;
  notes: string[];
}

/** What to install on this PC for the given preferences (first-run wizard). */
export const getSetupPlan = (transcription: TranscriptionPreference, assistant: AssistantChoice) =>
  invoke<SetupPlan>("plan_setup", { transcription, assistant });
export const isSetupCompleted = () => invoke<boolean>("get_setup_completed");
export const markSetupCompleted = (completed: boolean) => invoke<void>("set_setup_completed", { completed });

/** Sends a tiny real request with the profile's model and settings. */
export async function probeAiModel(params: {
  profileId?: string | null;
  providerKind: ProviderKind;
  baseUrl: string;
  model: string;
  apiKey?: string | null;
  temperature: number;
  timeoutSecs?: number;
}): Promise<ModelProbeResult> {
  return invoke<ModelProbeResult>("probe_ai_model", {
    profileId: params.profileId ?? null,
    providerKind: params.providerKind,
    baseUrl: params.baseUrl,
    model: params.model,
    apiKey: params.apiKey ?? null,
    temperature: params.temperature,
    timeoutSecs: params.timeoutSecs ?? 60,
  });
}

export async function testAiProfileConnection(params: {
  profileId?: string | null;
  providerKind: ProviderKind;
  baseUrl: string;
  apiKey?: string | null;
  timeoutSecs?: number;
}): Promise<ConnectionTestResult> {
  return invoke<ConnectionTestResult>("test_ai_profile_connection", {
    profileId: params.profileId ?? null,
    providerKind: params.providerKind,
    baseUrl: params.baseUrl,
    apiKey: params.apiKey ?? null,
    timeoutSecs: params.timeoutSecs ?? 30,
  });
}

export async function listPromptTemplates(): Promise<PromptTemplateRecord[]> {
  return invoke<PromptTemplateRecord[]>("list_prompt_templates");
}

export async function savePromptTemplate(
  input: SavePromptTemplateInput
): Promise<PromptTemplateRecord> {
  return invoke<PromptTemplateRecord>("save_prompt_template", { input });
}

export async function deletePromptTemplate(templateId: string): Promise<void> {
  return invoke<void>("delete_prompt_template", { templateId });
}

export async function resetBuiltinTemplates(): Promise<PromptTemplateRecord[]> {
  return invoke<PromptTemplateRecord[]>("reset_builtin_templates");
}

export async function getSessionAiState(
  sessionId: string,
  profileId?: string | null
): Promise<SessionAiState> {
  return invoke<SessionAiState>("get_session_ai_state", {
    sessionId,
    profileId: profileId ?? null,
  });
}

export async function streamSessionChat(params: {
  requestId: string;
  sessionId: string;
  profileId: string;
  userMessage: string;
  options?: AiContextOptions;
}): Promise<SessionChatMessageRecord> {
  return invoke<SessionChatMessageRecord>("stream_session_chat", {
    requestId: params.requestId,
    sessionId: params.sessionId,
    profileId: params.profileId,
    userMessage: params.userMessage,
    options: params.options ?? null,
  });
}

export async function runPromptTemplate(params: {
  requestId: string;
  sessionId: string;
  templateId: string;
  profileId?: string | null;
  options?: AiContextOptions;
}): Promise<void> {
  return invoke<void>("run_prompt_template", {
    requestId: params.requestId,
    sessionId: params.sessionId,
    templateId: params.templateId,
    profileId: params.profileId ?? null,
    options: params.options ?? null,
  });
}

export async function cancelAiStream(requestId: string): Promise<boolean> {
  return invoke<boolean>("cancel_ai_stream", { requestId });
}

export async function deleteSessionAiOutput(outputId: string): Promise<void> {
  return invoke<void>("delete_session_ai_output", { outputId });
}

export async function clearSessionChat(sessionId: string): Promise<void> {
  return invoke<void>("clear_session_chat", { sessionId });
}

export function onAiStreamDelta(
  callback: (event: AiStreamDeltaEvent) => void
): Promise<UnlistenFn> {
  return listen<AiStreamDeltaEvent>("ai:stream-delta", (ev) =>
    callback(ev.payload)
  );
}

export function onAiStreamDone(
  callback: (event: AiStreamDoneEvent) => void
): Promise<UnlistenFn> {
  return listen<AiStreamDoneEvent>("ai:stream-done", (ev) =>
    callback(ev.payload)
  );
}

export function onAiStreamError(
  callback: (event: AiStreamErrorEvent) => void
): Promise<UnlistenFn> {
  return listen<AiStreamErrorEvent>("ai:stream-error", (ev) =>
    callback(ev.payload)
  );
}

// --- Multi-Session Hybrid RAG & Embeddings ---

export async function getEmbeddingSettings(): Promise<EmbeddingSettingsRecord> {
  return invoke<EmbeddingSettingsRecord>("get_embedding_settings");
}

export async function saveEmbeddingSettings(params: {
  input: SaveEmbeddingSettingsInput;
  apiKey?: string | null;
  clearApiKey?: boolean;
}): Promise<EmbeddingSettingsRecord> {
  return invoke<EmbeddingSettingsRecord>("save_embedding_settings", {
    input: params.input,
    apiKey: params.apiKey ?? null,
    clearApiKey: params.clearApiKey ?? false,
  });
}

export async function getRagIndexStats(): Promise<RagIndexStats> {
  return invoke<RagIndexStats>("get_rag_index_stats");
}

export async function indexSingleSession(
  sessionId: string
): Promise<RagIndexStats> {
  return invoke<RagIndexStats>("index_single_session", { sessionId });
}

export async function reindexAllSessions(
  forceReset = false
): Promise<RagIndexStats> {
  return invoke<RagIndexStats>("reindex_all_sessions", { forceReset });
}

export async function searchHybridRag(
  query: string,
  filters?: SearchFilters,
  topK = 15
): Promise<RagCitation[]> {
  return invoke<RagCitation[]>("search_hybrid_rag", {
    query,
    filters: filters ?? {},
    topK,
  });
}

export async function listGlobalRagMessages(conversationId: string): Promise<GlobalChatMessageRecord[]> {
  return invoke<GlobalChatMessageRecord[]>("list_global_rag_messages", { conversationId });
}

export async function clearGlobalRagChat(conversationId: string): Promise<void> {
  return invoke<void>("clear_global_rag_chat", { conversationId });
}

/** A conversation with the library, limited to its own set of documents. */
export interface LibraryConversationRecord {
  id: string;
  title: string;
  filters: SearchFilters;
  messageCount: number;
  createdAt: string;
  updatedAt: string;
}

export const listLibraryConversations = () => invoke<LibraryConversationRecord[]>("list_library_conversations");
export const createLibraryConversation = (title: string | null, filters: SearchFilters) =>
  invoke<LibraryConversationRecord>("create_library_conversation", { title, filters });
export const updateLibraryConversation = (conversationId: string, title: string | null, filters: SearchFilters | null) =>
  invoke<void>("update_library_conversation", { conversationId, title, filters });
export const deleteLibraryConversation = (conversationId: string) =>
  invoke<void>("delete_library_conversation", { conversationId });
export const exportLibraryConversation = (conversationId: string) =>
  invoke<string>("export_library_conversation", { conversationId });
/** Writes an exported chat (.md, .txt or .json) to the path chosen in the Save dialog. */
export const saveChatExport = (destPath: string, content: string) => invoke<string>("save_chat_export", { destPath, content });
export const saveLibraryConversation = (conversationId: string, destPath: string) =>
  invoke<string>("save_library_conversation", { conversationId, destPath });

export async function streamGlobalRagChat(params: {
  requestId: string;
  conversationId: string;
  profileId: string;
  userMessage: string;
  filters?: SearchFilters;
  topK?: number;
}): Promise<GlobalChatMessageRecord> {
  return invoke<GlobalChatMessageRecord>("stream_global_rag_chat", {
    requestId: params.requestId,
    conversationId: params.conversationId,
    profileId: params.profileId,
    userMessage: params.userMessage,
    filters: params.filters ?? {},
    topK: params.topK ?? 8,
  });
}

export function onRagReindexProgress(
  callback: (event: RagReindexProgressEvent) => void
): Promise<UnlistenFn> {
  return listen<RagReindexProgressEvent>("rag:reindex-progress", (ev) =>
    callback(ev.payload)
  );
}

// --- Windows 11 Integration: System Tray, Overlay, Shortcuts & Settings ---

/** Drafts of the phrase in progress on/off during a recording (only the «live» mode wants them). */
export const setLivePreview = (enabled: boolean) => invoke<LiveSessionStatus>("set_live_preview", { enabled });
/** How the text is shown ("live" | "phrases" | "off") was changed from another window. */
export function onTextMode(callback: (mode: "live" | "phrases" | "off") => void): Promise<UnlistenFn> {
  return listen<"live" | "phrases" | "off">("live:text-mode", (ev) => callback(ev.payload));
}

export async function setLiveMicMuted(
  muted: boolean
): Promise<LiveSessionStatus> {
  return invoke<LiveSessionStatus>("set_live_mic_muted", { muted });
}

export async function addLiveQuickBookmark(
  content?: string | null
): Promise<number> {
  return invoke<number>("add_live_quick_bookmark", {
    content: content ?? null,
  });
}

export async function getAppSettings(): Promise<AppSettingsRecord> {
  return invoke<AppSettingsRecord>("get_app_settings");
}

export async function saveAppSettings(
  input: SaveAppSettingsInput
): Promise<AppSettingsRecord> {
  return invoke<AppSettingsRecord>("save_app_settings", { input });
}

export async function runAudioRetentionNow(): Promise<AudioRetentionReport> {
  return invoke<AudioRetentionReport>("run_audio_retention_now");
}

export async function getAudioStorageStats(): Promise<AudioRetentionReport> {
  return invoke<AudioRetentionReport>("get_audio_storage_stats");
}

/** Floating window with controls in front; the main window goes to the tray. */
export const enterOverlayMode = () => invoke<void>("enter_overlay_mode");
/** Main window back in front; the floating window closes. */
export const enterMainMode = () => invoke<void>("enter_main_mode");
/** Floating window as a small bar of controls (true) or with the subtitles (false). */
export const setOverlayCompact = (compact: boolean) => invoke<void>("set_overlay_compact", { compact });

/**
 * Asks the main window (it has the devices, model and folder chosen) to act on the
 * recording. Used by the floating window, which has none of that.
 */
export const sendLiveCommand = (action: "toggleRecording" | "toggleTranscription") =>
  emit("app:shortcut", { action, paused: null, micMuted: null, timestampMs: null });

/** Message from the main window for the floating one (an error starting, say). */
export function onOverlayNotice(callback: (message: string) => void): Promise<UnlistenFn> {
  return listen<string>("overlay:notice", (ev) => callback(ev.payload));
}

export async function toggleOverlayWindow(): Promise<boolean> {
  return invoke<boolean>("toggle_overlay_window");
}

export async function hideOverlayWindow(): Promise<void> {
  return invoke<void>("hide_overlay_window");
}

export async function showMainWindow(): Promise<void> {
  return invoke<void>("show_main_window");
}

export function onAppShortcut(
  callback: (event: AppShortcutEvent) => void
): Promise<UnlistenFn> {
  return listen<AppShortcutEvent>("app:shortcut", (ev) =>
    callback(ev.payload)
  );
}

// --- Updates ---

export interface UpdateInstaller {
  name: string;
  url: string;
  sizeBytes: number;
  sha256: string | null;
}

export interface UpdateInfo {
  current: string;
  latest: string;
  isNewer: boolean;
  notes: string;
  pageUrl: string;
  publishedAt: string | null;
  installer: UpdateInstaller | null;
}

export const checkForUpdates = () => invoke<UpdateInfo>("check_for_updates");
export const downloadUpdate = () => invoke<void>("download_update");
export const installUpdate = () => invoke<void>("install_update");
export const onUpdateProgress = (callback: (p: { downloadedBytes: number; totalBytes: number }) => void) =>
  listen<{ downloadedBytes: number; totalBytes: number }>("update:progress", (ev) => callback(ev.payload));
