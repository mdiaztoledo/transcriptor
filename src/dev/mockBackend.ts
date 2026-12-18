/**
 * Browser-only IPC mock so the UI can be previewed with `npm run dev` outside
 * Tauri. Loaded dynamically from main.tsx only in dev when no Tauri runtime is
 * present; never bundled into the desktop build path.
 */
import { mockIPC } from "@tauri-apps/api/mocks";

const now = Date.now();
const iso = (offsetMin: number) => new Date(now - offsetMin * 60_000).toISOString();

const tags = [
  { id: "t1", name: "producto", color: "#6366f1", createdAt: iso(9000), sessionCount: 2 },
  { id: "t2", name: "cliente", color: "#10b981", createdAt: iso(9000), sessionCount: 1 },
];
const folders = [
  { id: "f1", name: "Comités", parentId: null, color: null, vocabularyPrompt: "OKR, roadmap", createdAt: iso(9000), updatedAt: iso(9000), sessionCount: 2, },
  { id: "f2", name: "Clientes", parentId: null, color: null, vocabularyPrompt: null, createdAt: iso(9000), updatedAt: iso(9000), sessionCount: 1 },
];
const mkSession = (id: string, title: string, minAgo: number, dur: number, mode: string, folderId: string | null, fav = false, t: typeof tags = []) => ({
  id, title, startedAt: iso(minAgo), endedAt: iso(minAgo - dur / 60000), durationMs: dur, captureMode: mode, sourceApp: null,
  sttModel: "whisper-large-v3-turbo-q5", sttEngine: "whisper.cpp", language: "es", audioPath: "C:\\audio\\demo.wav", folderId, summary: null,
  isFavorite: fav, createdAt: iso(minAgo), updatedAt: iso(minAgo), segmentCount: 6, noteCount: 1, tags: t,
  archivedAt: null as string | null, deletedAt: null as string | null,
  editedAt: null as string | null, removedLines: 0,
});
const sessions = [
  { ...mkSession("s1", "Comité de producto semanal", 45, 2_730_000, "dual", "f1", true, [tags[0]]), editedAt: "2026-12-18T09:00:00Z", removedLines: 3 },
  mkSession("s2", "Llamada con Acme — renovación", 300, 1_520_000, "processLoopback", "f2", false, [tags[1]]),
  mkSession("s3", "Dictado: ideas para el Q1", 1600, 240_000, "micOnly", null),
  mkSession("s4", "Entrevista técnica backend", 4500, 3_100_000, "dual", "f1", false, [tags[0]]),
  { ...mkSession("s5", "Llamada que se cortó", 9000, 600_000, "dual", null), endedAt: null, segmentCount: 0 },
];
const lines: [string, string, string][] = [
  ["mic", "Yo", "Buenos días a todos. Empezamos con el estado del roadmap del primer trimestre."],
  ["loopback", "", "Perfecto. Por nuestra parte la migración a la nueva base de datos está casi terminada, falta validar los índices."],
  ["loopback", "", "Calculamos que estará lista el jueves si no aparecen bloqueos."],
  ["mic", "Yo", "Bien. Entonces Laura se encarga de la validación y lo revisamos el viernes en el comité."],
  ["loopback", "", "De acuerdo. Otra cosa: el cliente ha pedido exportar las actas en Word, ¿lo metemos en este sprint?"],
  ["mic", "Yo", "Lo apunto como punto abierto y lo decidimos con producto."],
];
const segments = lines.map(([channel, speakerLabel, text], i) => ({
  id: i + 1, sessionId: "s1", speakerLabel, channel, startMs: i * 14_000 + 2000, endMs: i * 14_000 + 13_000, text, confidence: 0.9, isEdited: i === 2,
}));

const mockTranscripts = [
  { id: "tr1", sessionId: "s1", title: "Transcripción de Teams", source: "teams", fileName: "reunion.vtt", wordCount: 118, hasTimes: true, speakers: ["Ana López", "Luis Pérez"], useInAi: true, createdAt: iso(30), updatedAt: iso(30) },
];

const live = {
  active: false, paused: false, transcriptionPaused: false, micMuted: false, sessionId: null as string | null, elapsedMs: 0, modelId: null, engineId: null,
  language: "es", diarizationActive: false, segmentsCount: 0, avgLatencyMs: 0,
};
let liveStarted = 0;

const model = (id: string, name: string, engine: string, size: number, installed: boolean, quality: string, compat: string, description: string) => ({
  id, name, engine, filename: id, url: "", sizeBytes: size, sha256: null, languages: ["es"], estimatedVramMb: 0, estimatedRamMb: 800,
  spanishQuality: quality, relativeSpeed: "Rápido", description, installed, localPath: null, actualSizeBytes: installed ? size : null,
  verifiedSha256: installed ? "be07e048e1e599ad46341c8d2a135645097a538221678b7acdd1b1919c6e1b21" : null, compatibility: compat,
  compatibilityReason: "Estimación según CPU/GPU", downloadState: "idle", isCustom: false,
});
const models = [
  model("silero-vad-v5", "Silero VAD v5", "sileroVad", 2_300_000, true, "—", "optimal", "Detector de actividad de voz ligero."),
  model("whisper-tiny", "Whisper Tiny", "whisperCpp", 77_000_000, true, "Básica", "optimal", "Muy rápido, ideal para pruebas."),
  model("whisper-large-v3-turbo-q5", "Whisper Large v3 Turbo (Q5)", "whisperCpp", 574_000_000, false, "Excelente", "optimal", "El mejor equilibrio entre calidad y velocidad para español."),
  model("whisper-medium", "Whisper Medium", "whisperCpp", 1_530_000_000, false, "Muy buena", "compatible", "Más preciso que Small, más lento."),
  model("parakeet-tdt-0.6b-v3", "Parakeet TDT 0.6B v3", "sherpaOnnx", 640_000_000, false, "Muy buena", "optimal", "Rapidísimo en CPU, multilingüe europeo."),
  model("diarization-pyannote-3-0", "Pyannote Segmentation 3.0", "sherpaOnnx", 6_000_000, false, "—", "optimal", "Segmenta turnos de habla."),
  model("diarization-3dspeaker", "3D-Speaker ERes2Net", "sherpaOnnx", 38_000_000, false, "—", "optimal", "Huella de voz para agrupar hablantes."),
  model("multilingual-e5-small", "Multilingual-E5-Small", "onnxEmbedding", 118_000_000, false, "Buena", "optimal", "Embeddings offline para búsqueda semántica."),
  model("whisper-cuda-runtime", "Aceleración NVIDIA (CUDA) para Whisper", "whisperRuntime", 735_571_214, false, "—", "optimal", "Transcribe con la tarjeta NVIDIA (CUDA). Incluye las librerías necesarias."),
  model("whisper-vulkan-runtime", "Aceleración por gráfica (Vulkan) para Whisper", "whisperRuntime", 14_172_937, false, "—", "compatible", "Transcribe con la tarjeta gráfica usando Vulkan: NVIDIA, AMD o Intel."),
  model("llama-runtime", "Motor de IA local (llama.cpp)", "llamaRuntime", 39_010_051, true, "—", "optimal", "Ejecuta en este equipo los modelos de abajo, sin internet ni Ollama."),
  model("llm-qwen2.5-3b", "Qwen 2.5 3B Instruct", "llamaCpp", 1_929_903_264, true, "Buena", "optimal", "Buen equilibrio para resúmenes, actas y traducción en tiempo real."),
  model("llm-gemma3-4b", "Gemma 3 4B Instruct", "llamaCpp", 2_489_758_112, false, "Muy buena", "compatible", "Redacta muy bien en español."),
];

const profiles = [
  { id: "profile-ollama-local", name: "Ollama local", providerKind: "ollama", baseUrl: "http://localhost:11434", model: "llama3.1:8b", temperature: 0.3, maxTokens: 2048, contextWindow: 32768, timeoutSecs: 120, isDefault: true, hasApiKey: false, createdAt: iso(9000), updatedAt: iso(9000) },
];
const templates = ["Resumen rápido", "Acta ejecutiva", "Resumen", "Tareas", "Puntos abiertos", "Limpiar dictado"].map((name, i) => ({
  id: `tpl-${i}`, name, description: `Genera: ${name}`, systemPrompt: "", userPrompt: "{{transcript}}", preferredProfileId: null, isBuiltin: true, sortOrder: i, createdAt: iso(9000), updatedAt: iso(9000),
}));

const hardware = {
  osName: "Windows 11 Pro", osVersion: "26300", cpu: { brand: "AMD Ryzen 7 7840HS", physicalCores: 8, logicalCores: 16, hasAvx2: true, hasFma: true },
  totalRamMb: 32768, availableRamMb: 18000,
  gpus: [{ name: "NVIDIA GeForce RTX 4060 Laptop", vendor: "nvidia", vramMb: 8192, sharedMemoryMb: 16000, isDedicated: true, supportsCuda: true, supportsVulkan: true, supportsDirectml: true }],
  recommendedBackend: "cuda", availableBackends: ["cuda", "vulkan", "directMl", "cpu"],
  recommendations: models.filter((m) => m.engine === "whisperCpp").map((m) => ({ id: m.id, name: m.name, engine: m.engine, estimatedVramMb: 900, estimatedRamMb: 1200, spanishQuality: m.spanishQuality, compatibility: m.compatibility, reason: "" })),
};

export function installMockBackend() {
  // The audio player needs convertFileSrc, which mockIPC does not provide.
  const internals = window as unknown as { __TAURI_INTERNALS__?: Record<string, unknown> };
  queueMicrotask(() => {
    if (internals.__TAURI_INTERNALS__) internals.__TAURI_INTERNALS__.convertFileSrc = (p: string) => `about:blank#${encodeURIComponent(p)}`;
  });
  mockIPC((cmd, args) => {
    const a = (args ?? {}) as Record<string, unknown>;
    switch (cmd) {
      case "get_system_status":
        return { appVersion: "0.2.0", dataDir: "C:\\Users\\demo\\AppData\\Local\\com.transcriptor.app", modelsDir: "C:\\Users\\demo\\AppData\\Local\\com.transcriptor.app\\models", audioDir: "", database: { sqliteVersion: "3.46.0", journalMode: "wal", fts5Enabled: true, vecEnabled: true, vecVersion: "v0.1.6", schemaVersion: 4, dbPath: "C:\\Users\\demo\\AppData\\Local\\com.transcriptor.app\\transcriptor.db" }, hardware };
      case "refresh_hardware_report":
        return hardware;
      case "list_audio_sources":
        return { inputs: [{ id: "mic1", name: "Micrófono (Realtek Audio)", isDefault: true, isInput: true, sampleRate: 48000, channels: 2 }], outputs: [{ id: "out1", name: "Altavoces (Realtek Audio)", isDefault: true, isInput: false, sampleRate: 48000, channels: 2 }], processes: [{ pid: 4242, name: "ms-teams.exe", displayName: "Microsoft Teams", isActive: true }] };
      case "get_audio_status":
        return { active: false, mode: "dual", micDeviceName: null, loopbackLabel: null, hotSwapCount: 0, crossEchoDetected: false };
      case "list_model_catalog":
        return models;
      case "get_live_status":
        return { ...live, elapsedMs: live.active ? Date.now() - liveStarted : 0 };
      case "get_live_segments":
        return [];
      case "start_live_transcription":
        live.active = true;
        live.sessionId = "live";
        liveStarted = Date.now();
        return { ...live };
      case "stop_live_transcription":
        live.active = false;
        return { sessionId: "s1", audioPath: null, durationMs: Date.now() - liveStarted, segments: [], avgLatencyMs: 900 };
      case "get_app_settings":
        return { minimizeToTray: true, showGdprNotice: true, audioRetentionPolicy: "keep_forever", audioRetentionDays: 30, customModelsDir: null, hotkeyToggleRecording: "Ctrl+Shift+R", hotkeyTogglePause: "Ctrl+Shift+P", hotkeyToggleMute: "Ctrl+Shift+M", hotkeyQuickBookmark: "Ctrl+Shift+B", hotkeyToggleOverlay: "Ctrl+Shift+O", launchAtLogin: false, startMinimized: false, trashRetentionDays: 30, audioFormat: "opus", audioBitrateKbps: 24, acceleration: "auto", updatedAt: iso(0) };
      case "resume_live_transcription":
        live.transcriptionPaused = false;
        if (a.modelId) live.modelId = a.modelId as never;
        if (a.language) live.language = a.language as string;
        return { ...live, elapsedMs: Date.now() - liveStarted };
      case "get_session_audio_info":
        return { path: "C:\\Users\\demo\\AppData\\Local\\com.transcriptor.app\\audio\\3f2a9c.wav", fileName: "3f2a9c.wav", format: "wav", formatLabel: "WAV (sin comprimir)", lossless: true, sizeBytes: 172_800_000, durationMs: 5_400_000, sampleRate: 16000, channels: 1, bitrateKbps: 256, modifiedAt: iso(2) };
      case "get_conversion_advice":
        return a.format === "wav" ? { level: "same", message: "El audio ya está en ese formato.", estimatedBytes: 0 } : { level: "ok", message: `Tamaño estimado: ${a.format === "opus" ? "16.2" : "32.4"} MB (ahora 172.8 MB).`, estimatedBytes: 16_200_000 };
      case "convert_session_audio":
        return { path: "x.opus", fileName: "3f2a9c.opus", format: "opus", formatLabel: "Opus (comprimido, con pérdidas)", lossless: false, sizeBytes: 16_200_000, durationMs: 5_400_000, sampleRate: 16000, channels: 1, bitrateKbps: 24, modifiedAt: iso(0) };
      case "export_session_audio":
        return String(a.destPath);
      case "scan_audio_folder": {
        const f = (name: string, size: number, sid: string | null, title: string | null, days: number) => ({ path: `C:\\audio\\${name}`, fileName: name, format: name.split(".").pop(), sizeBytes: size, modifiedAt: iso(days), sessionId: sid, sessionTitle: title });
        const all = [f("a1.wav", 172_800_000, "s1", "Reunión de equipo semanal", 40), f("a2.wav", 96_000_000, "s2", "Entrevista con cliente", 12), f("a3.opus", 16_200_000, "s3", "Daily", 2)];
        const orphans = [f("c7e1.wav", 54_000_000, null, null, 30), f("9b0d.opus", 4_100_000, null, null, 5)];
        return { audioDir: "C:\\Users\\demo\\AppData\\Local\\com.transcriptor.app\\audio", totalFiles: 5, totalBytes: 343_100_000, unoptimised: all.slice(0, 2), unoptimisedBytes: 268_800_000, orphans, orphanBytes: 58_100_000, missingFiles: 1, all: [...all, ...orphans] };
      }
      case "delete_orphan_audio":
      case "adopt_orphan_audio":
      case "remove_sessions_audio_to_trash":
        return { done: (a.paths as unknown[] | undefined)?.length ?? (a.sessionIds as unknown[] | undefined)?.length ?? 0, failed: 0, bytes: 58_100_000 };
      case "list_activity":
        return {
          open: [
            { id: "a1", kind: "retranscribe", label: "Comité de producto semanal", sessionId: "s1", status: "running", position: 0, message: "Transcribiendo", resultSessionId: null, createdAt: iso(3), startedAt: iso(2), finishedAt: null },
            { id: "a2", kind: "import", label: "reunion-cliente.m4a", sessionId: null, status: "queued", position: 1, message: "", resultSessionId: null, createdAt: iso(2), startedAt: null, finishedAt: null },
            { id: "a3", kind: "gaps", label: "Llamada con Acme", sessionId: "s2", status: "queued", position: 2, message: "", resultSessionId: null, createdAt: iso(1), startedAt: null, finishedAt: null },
          ],
          history: [
            { id: "h1", kind: "import", label: "nota-de-voz.mp3", sessionId: null, status: "done", position: 0, message: "54 fragmentos transcritos.", resultSessionId: "s3", createdAt: iso(60), startedAt: iso(59), finishedAt: iso(58) },
            { id: "h2", kind: "import", label: "entrevista.wav", sessionId: null, status: "failed", position: 0, message: "No se pudo decodificar el archivo.", resultSessionId: null, createdAt: iso(90), startedAt: iso(89), finishedAt: iso(88) },
          ],
          paused: false,
          runningId: "a1",
        };
      case "loaded_models":
        return {
          models: [
            { kind: "transcription", name: "ggml-small.bin", inUse: true, inUseBy: "Volver a transcribir", memory: { ramBytes: 309_000_000, vramBytes: 917_000_000 }, autoReleaseSecs: 300, gpu: true },
            { kind: "transcription", name: "ggml-large-v3-turbo-q5_0.bin", inUse: true, inUseBy: "Grabación en curso", memory: null, autoReleaseSecs: 0, gpu: true },
            { kind: "local-ai", name: "Qwen 3.5 4B", inUse: false, inUseBy: null, memory: { ramBytes: 1_200_000_000, vramBytes: 3_100_000_000 }, autoReleaseSecs: 0, gpu: true },
          ],
          total: { ramBytes: 1_509_000_000, vramBytes: 4_017_000_000 },
        };
      case "check_unload_transcription":
        return { inUse: true, task: "Volver a transcribir" };
      case "unload_transcription_model":
      case "unload_local_ai_model":
        return true;
      case "activity_load":
        return { queuedTranscriptions: 3, runningTranscription: true, transcriptionModelLoaded: "ggml-small.bin", localAiLoaded: null, localAiBusy: false, conflicts: true };
      case "set_queue_paused":
        return Boolean(a.paused);
      case "move_activity":
      case "cancel_activity":
      case "clear_activity_history":
        return null;
      case "forecast_gaps":
        return { audioMs: 420_000, estimateMs: 61_000, estimateIsLearned: true };
      case "set_live_preview":
        return { ...live, livePreview: Boolean(a.enabled) };
      case "set_audio_levels_enabled":
      case "enter_overlay_mode":
      case "enter_main_mode":
        return null;
      case "create_folder": {
        const f = { id: `f${folders.length + 1}`, name: String(a.name), parentId: null, color: null, vocabularyPrompt: null, createdAt: iso(0), updatedAt: iso(0), sessionCount: 0 };
        folders.push(f);
        return f;
      }
      case "preview_transcript_text":
      case "preview_transcript_file": {
        const sample = [
          { speaker: "Ana López", startMs: 3000, endMs: 9000, text: "Buenos días a todos. Empezamos con el estado del roadmap del primer trimestre." },
          { speaker: "Luis Pérez", startMs: 16000, endMs: 27000, text: "Por nuestra parte la migración a la nueva base de datos está casi terminada." },
        ];
        return { fileName: a.path ? String(a.path).split(/[\\/]/).pop() : null, source: a.path ? "teams" : "pasted", parsed: { format: "vtt", lines: sample, hasTimes: true, speakers: ["Ana López", "Luis Pérez"], words: 26 }, sample, durationMs: 27000, warnings: [] };
      }
      case "add_session_transcript":
        return { ...mockTranscripts[0], id: `tr${Date.now()}` };
      case "create_manual_session":
        return sessions[0];
      case "list_session_transcripts":
        return mockTranscripts;
      case "get_session_transcript":
        return { ...mockTranscripts[0], lines: [{ speaker: "Ana López", startMs: 2000, endMs: 13000, text: "Buenos días a todos. Empezamos con el estado del roadmap del primer trimestre." }] };
      case "update_session_transcript":
      case "delete_session_transcript":
        return null;
      case "promote_session_transcript":
        return 6;
      case "compare_session_transcript":
        return {
          transcriptId: a.transcriptId, fingerprint: "abc", similarity: 0.91, primaryWords: 120, supportWords: 118, relevant: 2,
          supportHasSpeakers: true, fragmentsWithSpeaker: 5,
          speakers: [{ from: "", to: "Luis Pérez", share: 1, fragments: 3 }, { from: "Yo", to: "Ana López", share: 1, fragments: 2 }],
          differences: [
            { id: 0, kind: "replace", primaryText: "roadmap", supportText: "road map", contextBefore: "Empezamos con el estado del", contextAfter: "del primer trimestre.", startMs: 2000, primarySpeaker: "Yo", supportSpeaker: "Ana López", minor: false, block: false },
            { id: 1, kind: "replace", primaryText: "Laura", supportText: "Lorena", contextBefore: "Bien. Entonces", contextAfter: "se encarga de la validación", startMs: 44000, primarySpeaker: "Yo", supportSpeaker: "Ana López", minor: false, block: false },
            { id: 2, kind: "insert", primaryText: "", supportText: "eh", contextBefore: "De acuerdo.", contextAfter: "Otra cosa:", startMs: 58000, primarySpeaker: "", supportSpeaker: "Luis Pérez", minor: true, block: false },
          ],
        };
      case "review_transcript_differences":
        return { verdicts: [{ id: 1, choice: "support", reason: "Lorena aparece en el vocabulario de la carpeta" }, { id: 0, choice: "primary", reason: "«roadmap» es el término habitual" }], summary: "La IA ha revisado 2 diferencias: propone tomar 1 de la transcripción de apoyo, corregir 0 a mano y mantener 1 como están.", model: "llama3.1:8b", reviewed: 2 };
      case "apply_transcript_merge":
        return { textsChanged: 1, speakersChanged: a.useSpeakers ? 5 : 0 };
      case "forecast_imports":
        return ((a.filePaths as string[]) ?? []).map((p, i) => ({
          filePath: p, fileName: p.split(/[\\/]/).pop(), sizeBytes: 48_000_000 + i * 1_000_000,
          audioMs: 3_600_000 + i * 600_000, estimateMs: 420_000 + i * 70_000, estimateIsLearned: i === 0, optimisedBytes: 14_400_000,
        }));
      case "forecast_retranscribe":
        return { audioMs: 1_800_000, estimateMs: 190_000, estimateIsLearned: true };
      case "cancel_job":
        return true;
      case "import_and_transcribe_media":
        return { sessionId: sessions[0]?.id ?? null, segments: [], durationMs: 1000, text: "" };
      case "import_audio_only":
        return sessions[0];
      case "set_live_transcription_paused":
        live.transcriptionPaused = Boolean(a.paused);
        return { ...live, elapsedMs: Date.now() - liveStarted };
      case "compress_sessions_audio":
        return { converted: 3, skipped: 0, failed: 0, bytesBefore: 540_000_000, bytesAfter: 36_000_000 };
      case "transcribe_pending_gaps":
        return { gapsDone: 1, segmentsAdded: 4, gapsLeft: 0 };
      case "get_audio_storage_stats":
        return { filesRemoved: 0, bytesFreed: 0, sessionsUpdated: 0, totalAudioFiles: 12, totalAudioBytes: 812_000_000 };
      case "list_folders":
        return folders;
      case "list_tags":
        return tags;
      case "list_sessions": {
        const f = (a.filter ?? {}) as Record<string, unknown>;
        const view = (f.view as string) ?? "active";
        return sessions.filter((s) =>
          (view === "trash" ? s.deletedAt : view === "archived" ? !s.deletedAt && s.archivedAt : !s.deletedAt && !s.archivedAt) &&
          (!f.favoriteOnly || s.isFavorite) && (!f.unfiledOnly || !s.folderId) && (!f.folderId || s.folderId === f.folderId) && (!f.tagId || s.tags.some((t) => t.id === f.tagId))
        );
      }
      case "trash_sessions":
        for (const id of a.sessionIds as string[]) { const s = sessions.find((x) => x.id === id); if (s) s.deletedAt = iso(0); }
        return { affected: (a.sessionIds as string[]).length, filesRemoved: 0 };
      case "archive_sessions":
        for (const id of a.sessionIds as string[]) { const s = sessions.find((x) => x.id === id); if (s) s.archivedAt = a.archived ? iso(0) : null; }
        return { affected: (a.sessionIds as string[]).length, filesRemoved: 0 };
      case "restore_sessions":
        for (const id of a.sessionIds as string[]) { const s = sessions.find((x) => x.id === id); if (s) { s.deletedAt = null; s.archivedAt = null; } }
        return { affected: (a.sessionIds as string[]).length, filesRemoved: 0 };
      case "move_sessions_to_folder":
        for (const id of a.sessionIds as string[]) { const s = sessions.find((x) => x.id === id); if (s) s.folderId = (a.folderId as string) ?? null; }
        return { affected: (a.sessionIds as string[]).length, filesRemoved: 0 };
      case "get_maintenance_report":
        return { activeSessions: 4, archivedSessions: 0, trashedSessions: 0, unfinishedSessions: 1, untranscribedSessions: 0, emptySessions: 0 };
      case "get_storage_locations":
        return { dataDir: "C:\\Users\\demo\\AppData\\Local\\com.transcriptor.app", modelsDir: "C:\\Users\\demo\\AppData\\Local\\com.transcriptor.app\\models", defaultDataDir: "C:\\Users\\demo\\AppData\\Local\\com.transcriptor.app", defaultModelsDir: "C:\\Users\\demo\\AppData\\Local\\com.transcriptor.app\\models", restartRequired: false };
      case "search_documents":
        return [{ outputId: "o1", sessionId: "s1", sessionTitle: "Comité de producto semanal", documentTitle: "Acta ejecutiva", snippet: "Laura valida los [[índices]] antes del viernes", score: 1 }];
      case "search_hub_models":
        return [{ id: "unsloth/Qwen3.5-4B-GGUF", downloads: 1668836, likes: 300, updatedAt: null }, { id: "unsloth/gemma-4-12b-it-GGUF", downloads: 2111900, likes: 500, updatedAt: null }];
      case "list_hub_files":
        return [
          { path: "Qwen3.5-4B-Q3_K_M.gguf", sizeBytes: 2200000000, sha256: null, quant: "Q3_K_M" },
          { path: "Qwen3.5-4B-Q4_K_M.gguf", sizeBytes: 2740937888, sha256: "00fe", quant: "Q4_K_M" },
          { path: "Qwen3.5-4B-Q8_0.gguf", sizeBytes: 4500000000, sha256: null, quant: "Q8_0" },
        ];
      case "get_local_llm_status":
        return { running: false, modelId: null, baseUrl: null, runtimeInstalled: true };
      case "check_for_updates":
        return { current: "0.10.2", latest: "0.10.3", isNewer: true, notes: "- **Etiqueta «Modificada»** en verde\n- **Buscar actualizaciones** en Ajustes", pageUrl: "https://github.com/mdiaztoledo/transcriptor/releases/tag/v0.10.3", publishedAt: "2026-12-19T10:00:00Z", installer: { name: "Transcriptor_0.10.3_x64-setup.exe", url: "https://github.com/mdiaztoledo/transcriptor/releases/download/v0.10.3/x.exe", sizeBytes: 23252062, sha256: "00" } };
      case "download_update":
      case "install_update":
        return null;
      case "delete_segments": {
        const ids = a.segmentIds as number[];
        let n = 0;
        for (const id of ids) { const i = segments.findIndex((g) => g.id === id); if (i >= 0) { segments.splice(i, 1); n++; } }
        const s = sessions.find((x) => x.id === a.sessionId);
        if (s) { s.editedAt = s.editedAt ?? iso(0); s.removedLines += n; s.segmentCount = segments.length; }
        return n;
      }
      case "get_session_detail": {
        const s = sessions.find((x) => x.id === a.sessionId) ?? sessions[0];
        return { session: s, segments: segments.map((g) => ({ ...g, sessionId: s.id })), notes: [{ id: "n1", sessionId: s.id, timestampMs: 44_000, content: "Decisión: Laura valida los índices", createdAt: iso(40), updatedAt: iso(40) }] };
      }
      case "search_transcripts":
        return [{ segmentId: 2, sessionId: "s1", sessionTitle: "Comité de producto semanal", sessionStartedAt: iso(45), speakerLabel: "Interlocutores", startMs: 16_000, endMs: 27_000, text: "", snippet: "la [[migración]] a la nueva base de datos está casi terminada", score: 1 }];
      case "list_ai_profiles":
        return profiles;
      case "list_prompt_templates":
        return templates;
      case "get_session_ai_state":
        return { sessionId: a.sessionId, sessionTitle: "", contextInfo: { estimatedTokens: 6400, budgetTokens: 28000, contextWindow: 32768, exceedsWindow: false, truncated: false }, outputs: [{ id: "o1", sessionId: a.sessionId, templateId: "tpl-0", title: "Acta ejecutiva", profileId: null, modelUsed: "llama3.1:8b", content: "## Acta\n\n**Decisiones**\n\n- Laura valida los índices antes del viernes [00:00:44].\n- La exportación a Word queda como punto abierto [00:01:00].\n\n**Próximos pasos**\n\n| Tarea | Responsable | Fecha |\n|---|---|---|\n| Validar índices | Laura | Jueves |", createdAt: iso(30), updatedAt: iso(30) }], chatMessages: Array.from({ length: 14 }, (_, i) => ({ id: `m${i}`, sessionId: a.sessionId, role: i % 2 === 0 ? "user" : "assistant", content: i % 2 === 0 ? `Pregunta ${i / 2 + 1}: ¿qué se dijo sobre la migración?` : `Se dijo que la migración está casi terminada y que falta validar los índices (respuesta ${(i + 1) / 2}).\n\nLaura se encarga de la validación; el comité lo revisa el viernes.`, profileId: null, modelUsed: null, createdAt: iso(20 - i) })) };
      case "get_embedding_settings":
        return { providerKind: "localOnnx", baseUrl: "", model: "multilingual-e5-small", profileId: null, embeddingDim: 384, chunkMaxChars: 900, chunkOverlapChars: 150, hasApiKey: false, updatedAt: iso(0) };
      case "get_rag_index_stats":
        return { totalSessions: 4, indexedSessions: 2, totalChunks: 38, embeddingDim: 1024, embeddingModel: "bge-m3" };
      case "list_global_rag_messages":
        return a.conversationId === "c1"
          ? [
              { id: "m1", role: "user", content: "¿Qué se decidió sobre el presupuesto?", citations: [], profileId: null, modelUsed: null, createdAt: iso(1) },
              { id: "m2", role: "assistant", content: "Se acordó **revisarlo en enero** [Comité de producto semanal | 00:12:40].", citations: [{ sessionId: "s1", sessionTitle: "Comité de producto semanal", startMs: 760000, endMs: 770000, timestampLabel: "00:12:40", citationTag: "Comité de producto semanal | 00:12:40", excerpt: "…revisarlo en enero…", score: 0.9, matchSource: "hybrid" }], profileId: null, modelUsed: null, createdAt: iso(1) },
            ]
          : [];
      case "list_library_conversations":
        return [
          { id: "c1", title: "Presupuesto 2027", filters: { tagId: "t1" }, messageCount: 2, createdAt: iso(1), updatedAt: iso(1) },
          { id: "c2", title: "Decisiones de producto", filters: {}, messageCount: 4, createdAt: iso(3), updatedAt: iso(3) },
        ];
      case "create_library_conversation":
        return { id: "c3", title: a.title || "Nueva consulta", filters: a.filters ?? {}, messageCount: 0, createdAt: iso(0), updatedAt: iso(0) };
      case "update_library_conversation":
      case "delete_library_conversation":
        return null;
      case "export_library_conversation":
        return "# Presupuesto 2027\n\n_Consulta sobre una etiqueta._\n";
      case "save_library_conversation":
        return String(a.destPath);
      case "get_setup_completed":
        return (window as unknown as { __setupDone?: boolean }).__setupDone ?? false;
      case "set_setup_completed":
        (window as unknown as { __setupDone?: boolean }).__setupDone = Boolean(a.completed);
        return null;
      case "plan_setup":
        return {
          machineSummary: "AMD Ryzen 9 5900X · 12 núcleos · 32 GB de RAM · gráfica NVIDIA (24 GB)",
          textMode: "live",
          textModeReason: "Tu gráfica va sobrada: puedes ver el texto mientras se habla sin que el equipo lo note.",
          items: [
            { modelId: "silero-vad-v5", name: "Silero VAD v5 (Detección de voz)", reason: "Imprescindible: detecta cuándo hay voz.", sizeBytes: 2327524, installed: true },
            { modelId: "whisper-large-v3-turbo-q5", name: "Whisper Large-v3 Turbo Q5", reason: "El mejor equilibrio entre calidad y velocidad para este equipo.", sizeBytes: 574000000, installed: false },
            { modelId: "whisper-cuda-runtime", name: "Aceleración NVIDIA (CUDA) para Whisper", reason: "Usa tu tarjeta NVIDIA para transcribir mucho más rápido.", sizeBytes: 735571214, installed: false },
            { modelId: "multilingual-e5-small", name: "Multilingual-E5-Small (Embeddings RAG offline)", reason: "Búsqueda por significado en toda la biblioteca, sin internet.", sizeBytes: 118000000, installed: false },
          ],
          downloadBytes: 1427571214,
          transcriptionModelId: "whisper-large-v3-turbo-q5",
          assistantModelId: a.assistant === "local" ? "llm-gemma4-12b" : null,
          notes: a.assistant === "cloud" ? ["Después elegirás el proveedor y pegarás tu clave; se probará con una pregunta real antes de guardarla."] : [],
        };
      case "set_tags_on_sessions": {
        const ids = (a.sessionIds as string[]) ?? [];
        const add = (a.addTagIds as string[]) ?? [];
        const remove = (a.removeTagIds as string[]) ?? [];
        (window as unknown as { __lastTagCall?: unknown }).__lastTagCall = { ids, add, remove };
        for (const sess of sessions) {
          if (!ids.includes(sess.id)) continue;
          sess.tags = sess.tags.filter((t: { id: string }) => !remove.includes(t.id));
          for (const id of add) {
            const tag = tags.find((t) => t.id === id);
            if (tag && !sess.tags.some((t: { id: string }) => t.id === id)) sess.tags.push(tag);
          }
        }
        return { affected: ids.length * (add.length + remove.length), filesRemoved: 0 };
      }
      case "probe_ai_model":
        return Number(a.temperature) === 1
          ? { ok: true, message: "El modelo responde correctamente (0.8 s).", reply: "listo", suggestedTemperature: null, elapsedMs: 800 }
          : { ok: false, message: "Este modelo no acepta la temperatura 0.3; con 1.0 sí funciona. Cámbiala a 1.0 para poder usarlo.", reply: "listo", suggestedTemperature: 1, elapsedMs: 1200 };
      case "plugin:event|listen":
        return Math.floor(Math.random() * 1e9);
      case "plugin:event|unlisten":
        return null;
      default:
        return null;
    }
  });
}
