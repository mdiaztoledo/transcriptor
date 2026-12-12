export type ProviderKind =
  | "ollama"
  | "lmStudio"
  | "openai"
  | "anthropic"
  | "gemini"
  | "groq"
  | "openRouter"
  | "custom";

export interface AiProfileRecord {
  id: string;
  name: string;
  providerKind: ProviderKind;
  baseUrl: string;
  model: string;
  temperature: number;
  maxTokens: number;
  contextWindow: number;
  timeoutSecs: number;
  isDefault: boolean;
  hasApiKey: boolean;
  createdAt: string;
  updatedAt: string;
}

export interface SaveAiProfileInput {
  id: string | null;
  name: string;
  providerKind: ProviderKind;
  baseUrl: string;
  model: string;
  temperature: number;
  maxTokens: number;
  contextWindow: number;
  timeoutSecs: number;
  isDefault: boolean;
}

export interface AiContextOptions {
  includeNotes: boolean;
}

export interface HubRepoHit {
  id: string;
  downloads: number;
  likes: number;
  updatedAt: string | null;
}

export interface HubFile {
  path: string;
  sizeBytes: number;
  sha256: string | null;
  quant: string;
}

export interface LocalLlmStatus {
  running: boolean;
  modelId: string | null;
  baseUrl: string | null;
  runtimeInstalled: boolean;
  /** "cuda" | "vulkan" | "cpu" for the build that is loaded. */
  backend: string | null;
}

export const LOCAL_PROFILE_ID = "profile-local-llm";

export interface ConnectionTestResult {
  ok: boolean;
  models: string[];
  message: string;
}

export interface PromptTemplateRecord {
  id: string;
  name: string;
  description: string;
  systemPrompt: string;
  userPrompt: string;
  preferredProfileId: string | null;
  isBuiltin: boolean;
  sortOrder: number;
  createdAt: string;
  updatedAt: string;
}

export interface SavePromptTemplateInput {
  id: string | null;
  name: string;
  description: string;
  systemPrompt: string;
  userPrompt: string;
  preferredProfileId: string | null;
}

export interface SessionAiOutputRecord {
  id: string;
  sessionId: string;
  templateId: string | null;
  title: string;
  profileId: string | null;
  modelUsed: string;
  content: string;
  createdAt: string;
  updatedAt: string;
}

export interface SessionChatMessageRecord {
  id: string;
  sessionId: string;
  role: "user" | "assistant" | "system";
  content: string;
  profileId: string | null;
  modelUsed: string | null;
  createdAt: string;
}

export interface SessionContextInfo {
  estimatedTokens: number;
  budgetTokens: number;
  contextWindow: number;
  exceedsWindow: boolean;
  truncated: boolean;
}

export interface SessionAiState {
  sessionId: string;
  sessionTitle: string;
  contextInfo: SessionContextInfo;
  outputs: SessionAiOutputRecord[];
  chatMessages: SessionChatMessageRecord[];
}

export interface AiStreamDeltaEvent {
  requestId: string;
  sessionId: string;
  delta: string;
}

export interface AiStreamDoneEvent {
  requestId: string;
  sessionId: string;
  fullText: string;
  outputId: string | null;
  citations?: RagCitation[] | null;
}

export interface AiStreamErrorEvent {
  requestId: string;
  sessionId: string;
  message: string;
}

export type EmbeddingProviderKind = "ollama" | "openaiCompat" | "localOnnx";

export interface EmbeddingSettingsRecord {
  providerKind: EmbeddingProviderKind;
  baseUrl: string;
  model: string;
  profileId: string | null;
  embeddingDim: number;
  chunkMaxChars: number;
  chunkOverlapChars: number;
  hasApiKey: boolean;
  updatedAt: string;
}

export interface SaveEmbeddingSettingsInput {
  providerKind: EmbeddingProviderKind;
  baseUrl: string;
  model: string;
  profileId: string | null;
  chunkMaxChars: number;
  chunkOverlapChars: number;
}

export interface RagIndexStats {
  totalSessions: number;
  indexedSessions: number;
  totalChunks: number;
  embeddingDim: number;
  embeddingModel: string | null;
}

export interface RagCitation {
  sessionId: string;
  sessionTitle: string;
  startMs: number;
  endMs: number;
  timestampLabel: string;
  citationTag: string;
  excerpt: string;
  score: number;
  matchSource: "hybrid" | "semantic" | "lexical" | string;
}

export interface GlobalChatMessageRecord {
  id: string;
  role: "user" | "assistant" | "system";
  content: string;
  citations: RagCitation[];
  profileId: string | null;
  modelUsed: string | null;
  createdAt: string;
}

export interface RagReindexProgressEvent {
  current: number;
  total: number;
  sessionTitle: string;
  chunksIndexed: number;
  status: "running" | "completed" | "error" | string;
  error: string | null;
}
