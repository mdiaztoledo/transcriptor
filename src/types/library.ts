export interface FolderRecord {
  id: string;
  name: string;
  parentId: string | null;
  color: string | null;
  vocabularyPrompt: string | null;
  createdAt: string;
  updatedAt: string;
  sessionCount: number;
}

export interface TagRecord {
  id: string;
  name: string;
  color: string;
  createdAt: string;
  sessionCount: number;
}

export interface SegmentRecord {
  id: number;
  sessionId: string;
  speakerLabel: string;
  channel: string;
  startMs: number;
  endMs: number;
  text: string;
  confidence: number | null;
  isEdited: boolean;
}

export interface NoteRecord {
  id: string;
  sessionId: string;
  timestampMs: number;
  content: string;
  createdAt: string;
  updatedAt: string;
}

export interface SessionSummaryRecord {
  id: string;
  title: string;
  startedAt: string;
  endedAt: string | null;
  durationMs: number;
  captureMode: string;
  sourceApp: string | null;
  sttModel: string;
  sttEngine: string;
  language: string;
  audioPath: string | null;
  folderId: string | null;
  summary: string | null;
  isFavorite: boolean;
  createdAt: string;
  updatedAt: string;
  segmentCount: number;
  noteCount: number;
  tags: TagRecord[];
  archivedAt: string | null;
  deletedAt: string | null;
  /** Stretches of the recording that have audio but no transcription yet. */
  gapCount?: number;
  /** When the main transcript was first changed by hand (null = untouched). */
  editedAt?: string | null;
  /** Lines of the main transcript deleted by hand. */
  removedLines?: number;
}

/** A stretch of the audio that was recorded but not transcribed. */
export interface GapRecord {
  id: number;
  sessionId: string;
  startMs: number;
  endMs: number;
}

export interface SessionDetail {
  session: SessionSummaryRecord;
  segments: SegmentRecord[];
  notes: NoteRecord[];
  gaps?: GapRecord[];
}

export interface SessionFilter {
  folderId?: string | null;
  unfiledOnly?: boolean;
  tagId?: string | null;
  favoriteOnly?: boolean;
  searchTitle?: string | null;
  limit?: number;
  view?: LibraryView;
}

export type LibraryView = "active" | "archived" | "trash" | "all";

export interface ExportOptions {
  includeHeader: boolean;
  includeTimestamps: boolean;
  includeSpeakers: boolean;
  includeNotes: boolean;
}

export interface BatchResult {
  affected: number;
  filesRemoved: number;
}

export interface MaintenanceReport {
  activeSessions: number;
  archivedSessions: number;
  trashedSessions: number;
  unfinishedSessions: number;
  untranscribedSessions: number;
  emptySessions: number;
}

export interface SearchFilters {
  folderId?: string | null;
  tagId?: string | null;
  sessionId?: string | null;
  fromDate?: string | null;
  toDate?: string | null;
  limit?: number;
}

export interface SearchHit {
  segmentId: number;
  sessionId: string;
  sessionTitle: string;
  sessionStartedAt: string;
  speakerLabel: string;
  startMs: number;
  endMs: number;
  text: string;
  snippet: string;
  score: number;
}

export interface DocumentSearchHit {
  outputId: string;
  sessionId: string;
  sessionTitle: string;
  documentTitle: string;
  snippet: string;
  score: number;
  /** "document" (minutes, summaries…) or "transcript" (a supporting transcript). */
  kind?: "document" | "transcript";
}

export type ExportFormat = "markdown" | "txt" | "json" | "srt" | "vtt";

export interface ExportOutput {
  format: ExportFormat;
  suggestedFilename: string;
  mimeType: string;
  content: string;
}
