# HANDOFF — Estado Actual y Guía de Continuación de Transcriptor

> **Propósito de este documento:** Permitir que cualquier desarrollador o agente de IA que entre en este repositorio comprenda de inmediato el objetivo del proyecto, lo que ya está implementado y verificado, dónde se almacenan los datos y modelos, cómo se cargan los motores nativos y qué puntos concretos quedan parciales o pendientes respecto a [`GEMINI.md`](GEMINI.md).

---

## 1. Resumen Ejecutivo y Estado Global

- **Proyecto:** **Transcriptor** (`v0.3.0`, ver [`CHANGELOG.md`](CHANGELOG.md), identificador Tauri `com.transcriptor.app`).
- **Objetivo:** Aplicación de escritorio nativa para **Windows 11** (`x86_64-pc-windows-msvc`), *local-first* y sin servidores externos obligatorios, capaz de capturar audio del sistema/micrófono/aplicación específica, transcribir en local (con foco en **español**), persistir sesiones en SQLite con búsqueda léxica + vectorial y analizar las transcripciones mediante LLMs locales o APIs externas.
- **Stack implementado:**
  - **Backend:** Rust (edition 2021), Tauri `2` (`protocol-asset`, `tray-icon`, `image-png`), `tauri-plugin-global-shortcut`, `windows` `0.58`, `rubato` `0.16`, `symphonia` `0.6`, `hound` `3.5`, `whisper-rs` `0.16`, `ort` `2.0.0-rc.15`, `sherpa-onnx` `2.0.4`, `rusqlite` `0.32` (`bundled`), `sqlite-vec` `0.1`, `tokenizers` `0.21` (`fancy-regex`), `keyring` `3` (`windows-native`), `reqwest` `0.13`, `eventsource-stream` `0.2`.
  - **Frontend:** React 19, TypeScript, Vite `6.4.6`, Tailwind CSS, Zustand, Lucide Icons.
- **Estado de desarrollo:** **Fases 0 a 7 completadas y verificadas** conforme a [`GEMINI.md`](GEMINI.md):
  - `cargo check` y `cargo clippy --all-targets -- -D warnings`: **0 errores, 0 avisos** (`#![cfg_attr(not(test), deny(clippy::unwrap_used, clippy::expect_used))]` activo en `src-tauri/src/lib.rs`).
  - `cargo test`: **40/40 tests pasando** (incluye tests reales de captura WASAPI dual, remuestreo `rubato`, `whisper-rs` offline + vivo, `sherpa-onnx`, SQLite FTS5 + `sqlite-vec` + RRF, SSE mock, RAG, retención de audio e iconos de bandeja).
  - `npx.cmd tsc --noEmit` y `npm.cmd run build`: **0 errores**.
  - `npm.cmd run tauri build`: compilación release y empaquetado exitosos generando:
    - `src-tauri/target/release/transcriptor.exe` (`26,128,896` bytes)
    - `src-tauri/target/release/bundle/msi/Transcriptor_0.1.0_x64_es-ES.msi` (`27,942,912` bytes)
    - `src-tauri/target/release/bundle/nsis/Transcriptor_0.1.0_x64-setup.exe` (`21,811,065` bytes)
    - Verificado el arranque autónomo de `transcriptor.exe` junto a las 5 DLLs de runtime en carpeta aislada con `PATH` limpio del sistema y sin `ORT_DYLIB_PATH`.
- **Control de versiones:** Actualmente **no existe repositorio `.git`** en la carpeta raíz del proyecto (`c:\Users\mdiaz\Documents\Antigravity\Transcriptor`). Se recomienda inicializar Git (`git init`) antes de empezar nuevas iteraciones o refactors.

### Documentación de referencia en la raíz
- [`GEMINI.md`](GEMINI.md): Especificación funcional completa, arquitectura objetivo, plan por fases (0–7) y reglas de operación.
- [`BUILD_WINDOWS.md`](BUILD_WINDOWS.md): Prerrequisitos de Windows 11 (Visual Studio MSVC, Windows SDK, LLVM/`LIBCLANG_PATH`, CMake) y comandos de compilación.
- **`HANDOFF.md`** *(este archivo)*: Foto real del código, rutas en disco, carga de modelos/DLLs y trabajo pendiente o parcial.

---

## 2. Mapa Real de Carpetas y Módulos

### Backend Rust (`src-tauri/src/`)

| Ruta | Responsabilidad principal |
| :--- | :--- |
| `src-tauri/src/lib.rs` | Arranque de Tauri (`run()`), `initialize_app_state` (creación de carpetas, apertura DB, retención de audio al inicio), setup de System Tray y atajos globales, gestión de cierre a bandeja (`on_window_event`) y registro de los **69 comandos Tauri** en `invoke_handler`. |
| `src-tauri/src/main.rs` | Punto de entrada estándar de Windows que invoca `transcriptor_lib::run()`. |
| `src-tauri/src/error.rs` | Error tipado de dominio `AppError` con `thiserror` y mensajes accionables en español. |
| `src-tauri/src/desktop.rs` | System Tray (`setup_system_tray`, `build_tray_icons` normal y punto rojo al grabar, `update_tray_recording_state`), ventana `overlay` (`toggle_overlay_window`, `show_main_window`) y atajos globales (`register_app_shortcuts`, `AppShortcutEvent`). |
| `src-tauri/src/audio/mod.rs` | Tipos comunes de audio (`AudioChannel`, `CaptureConfig`, `CaptureMode`, `TARGET_SAMPLE_RATE = 16_000`, `ComGuard`). |
| `src-tauri/src/audio/devices.rs` | Enumeración de dispositivos WASAPI y procesos de audio activos, más `IMMNotificationClient` para detección de eventos hardware. |
| `src-tauri/src/audio/capture.rs` | `AudioManager`: captura dual (micrófono + loopback), hot-swap automático ante cambio/invalidación de dispositivo y detección de eco cruzado entre canales. |
| `src-tauri/src/audio/process_loopback.rs` | Captura aislada por PID en Windows 11 (`ActivateAudioInterfaceAsync` con `VIRTUAL_AUDIO_DEVICE_PROCESS_LOOPBACK` y `PROCESS_LOOPBACK_MODE_INCLUDE_TARGET_PROCESS_TREE`). |
| `src-tauri/src/audio/resampler.rs` | `AudioResampler` basado en `rubato` y downmix a mono PCM `f32` a 16 kHz sin clipping. |
| `src-tauri/src/audio/vad.rs` | `SileroVad` (Silero VAD v5 vía `ort`), `VadConfig`, `SpeechSegment` y resolución singleton del runtime ONNX (`ort_environment()`). |
| `src-tauri/src/audio/importer.rs` | Decodificación offline de audio/vídeo (`.mp3`, `.wav`, `.m4a`, `.ogg`, `.flac`, `.mp4`, `.mkv`) vía `symphonia` + remuestreo + transcripción completa (`transcribe_media_file`). |
| `src-tauri/src/stt/mod.rs` | Trait `SttEngine`, `TranscribeOptions`, `TranscriptSegment`, `OfflineTranscriptionResult` y filtro anti-alucinaciones/silencio (`clean_and_filter_segment`). |
| `src-tauri/src/stt/whisper_engine.rs` | `WhisperEngine` (`whisper-rs` / `whisper.cpp`) para inferencia segmentada en vivo y `transcribe_wav_file` offline. |
| `src-tauri/src/stt/sherpa_engine.rs` | `SherpaEngine` (`sherpa-onnx`, layouts Parakeet TDT `nemo_transducer` y SenseVoice) + `SherpaDiarizer` (`OfflineSpeakerDiarization`) y asignación por solapamiento (`resolve_speaker_label`). |
| `src-tauri/src/stt/pipeline.rs` | `LivePipelineManager`: orquesta hilos OS dedicados (Captura -> VAD/Resampler -> Cola STT -> Escritor WAV/SQLite + eventos `transcript:partial` y `transcript:final`), pausa y `mic_muted`. |
| `src-tauri/src/stt/hardware.rs` | Detección DXGI/CPU/RAM (`detect_hardware`) y matriz de compatibilidad por modelo (`evaluate_model_for_hardware`). |
| `src-tauri/src/models/mod.rs` | Modelos de datos del catálogo, estado de descarga (`DownloadProgressEvent`, `DownloadState`) y registros personalizados (`CustomModelRecord`). |
| `src-tauri/src/models/catalog.rs` | Catálogo curado de **11 entradas** (`curated_catalog`), `ModelRegistry`, resolución de rutas (`resolve_model_path`, `resolve_model_with_engine`), registro manual y borrado. |
| `src-tauri/src/models/downloader.rs` | `ModelDownloader`: descarga asíncrona con cabecera HTTP `Range` (reanudación), pausa/cancelación atómica, eventos de progreso, verificación SHA256, descompresión `.tar.bz2` y descarga auxiliar de `tokenizer.json`. |
| `src-tauri/src/db/mod.rs` | `Database::open`: registro de `sqlite-vec` vía `sqlite3_auto_extension` (`sqlite3_vec_init`), WAL, foreign keys y ejecución de migraciones. |
| `src-tauri/src/db/migrations.rs` | Esquema idempotente versionado hasta **`LATEST_SCHEMA_VERSION = 4`**. |
| `src-tauri/src/db/sessions.rs` | CRUD de carpetas (`folders`), etiquetas (`tags`), sesiones (`sessions`), segmentos (`segments`) y notas (`notes`), más edición/fusión/división/renombrado de hablantes. |
| `src-tauri/src/db/search.rs` | Búsqueda léxica FTS5, búsqueda vectorial `sqlite-vec` (`vec0`) y fusión híbrida Reciprocal Rank Fusion (RRF). |
| `src-tauri/src/db/ai.rs` | Persistencia de perfiles IA, plantillas de prompts, salidas guardadas y mensajes de chat por sesión. |
| `src-tauri/src/db/rag.rs` | Persistencia de configuración de embeddings, chunks y mensajes del chat RAG global. |
| `src-tauri/src/db/settings.rs` | `AppSettingsRecord`, `SaveAppSettingsInput`, `AudioRetentionReport`, estadísticas de almacenamiento y ejecución de borrado por retención (`apply_audio_retention`). |
| `src-tauri/src/ai/mod.rs` | Trait `LlmProvider`, `AiStreamRegistry` (cancelación de streams SSE), cliente HTTP común y mapeo de errores. |
| `src-tauri/src/ai/openai_compat.rs` | Adaptador unificado para Ollama (incluyendo listado `/api/tags`), LM Studio, OpenAI, Groq, OpenRouter y Custom OpenAI-compatible (`/v1/models`, chat SSE). |
| `src-tauri/src/ai/anthropic.rs` | Adaptador nativo para Anthropic Messages API con streaming SSE. |
| `src-tauri/src/ai/gemini.rs` | Adaptador nativo para Google Gemini API con streaming SSE. |
| `src-tauri/src/ai/embeddings.rs` | `EmbeddingProvider` con 3 implementaciones: `OllamaEmbeddingProvider` (`/api/embed` + fallback legacy `/api/embeddings`), OpenAI-compatible (`/v1/embeddings`) y `LocalOnnxEmbeddingProvider` (`multilingual-e5-small` + `tokenizers`). |
| `src-tauri/src/ai/rag.rs` | Chunking con solapamiento y marcas temporales, indexación incremental/global y recuperación híbrida con citas `[Sesión | HH:MM:SS]`. |
| `src-tauri/src/ai/prompts.rs` | 5 plantillas integradas editables por defecto y restauración. |
| `src-tauri/src/export/mod.rs` | Exportación a Markdown, TXT, JSON, SRT y VTT. |
| `src-tauri/src/security/keyring.rs` | Almacenamiento seguro en Windows Credential Manager (DPAPI) bajo servicio `com.transcriptor.app.ai`. |
| `src-tauri/src/commands/*.rs` | Capas de comandos Tauri: `system.rs`, `audio.rs`, `models.rs`, `stt.rs`, `library.rs`, `ai.rs`, `rag.rs`, `settings.rs`. |

### Frontend React + TypeScript (`src/`) — reorganizado en v0.2.0

| Ruta | Responsabilidad principal |
| :--- | :--- |
| `src/App.tsx` | Detecta `?mode=overlay` para `OverlaySubtitlesView`; si no, `AppShell` + vista activa (`recorder`, `library`, `ai`, `models`, `settings`). |
| `src/main.tsx` | Arranque. En `npm run dev` fuera de Tauri instala `src/dev/mockBackend.ts` (IPC simulado) para previsualizar la UI en el navegador. |
| `src/index.css` | Tokens de diseño (`accent-*` verde azulado, `peer-*` violeta), clases de componentes (`.panel`, `.btn`, `.input`, `.segmented`, `.chip`…). |
| `src/lib/tauri.ts` | Wrappers tipados de `invoke`/`listen`. |
| `src/lib/eventBridge.ts` | **Único** punto de suscripción a eventos nativos (`transcript:*`, `audio:*`, `ai:stream-*`, `rag:*`, `model:*`, `app:shortcut`). `subscribeAll` limpia de forma segura listeners asíncronos. No registrar listeners en las vistas. |
| `src/lib/format.ts` | Formato de tiempos, fechas, tamaños, etiquetas de modo de captura e idiomas. |
| `src/lib/persist.ts` | Almacenamiento de preferencias (desactivado en la ventana overlay). |
| `src/components/ui/primitives.tsx` | `Banner`, `StoreMessages`, `EmptyState`, `Field`, `Segmented`, `TabBar`, `ViewHeader`, `Spinner`, hook `useStickToBottom`. |
| `src/components/layout/AppShell.tsx` | Barra lateral (Grabar, Biblioteca, Asistente IA, Modelos, Ajustes), indicador de grabación con cronómetro, botón de subtítulos flotantes y tema. |
| `src/components/recorder/RecorderView.tsx` | Columna de configuración (modo, dispositivos, modelo, idioma, carpeta, vocabulario, VAD) + barra de control y VU. Importar archivo con diálogo nativo. |
| `src/components/recorder/LiveTranscriptPane.tsx` | Transcripción en vivo por turnos, auto-scroll que respeta la lectura, notas/marcadores. |
| `src/components/recorder/OverlaySubtitlesView.tsx` | Ventana flotante de subtítulos. |
| `src/components/library/*` | `LibraryView` (layout), `LibraryCollections`, `SessionList` (búsqueda FTS5/híbrida con debounce), `SessionDetailPane` (texto, notas, edición, exportación, reproductor). |
| `src/components/transcript/AudioPlayerBar.tsx` | Reproductor `asset://` con seek desde la transcripción. |
| `src/components/ai/*` | `AiWorkspaceView` (pestañas + `SessionAssistant` + `ChatComposer`), `GlobalRagPanel`, `AiProfilesPanel`, `PromptTemplatesPanel`, `MarkdownRenderer`. |
| `src/components/models/ModelManagerView.tsx` | Catálogo agrupado por función, descargas, importación local. |
| `src/components/models/HardwareDiagnosticsView.tsx` | Diagnóstico de hardware y BD (se muestra en Ajustes → Sistema). |
| `src/components/settings/SettingsView.tsx` | Pestañas General, Atajos (captura de combinación), Almacenamiento, Sistema. |
| `src/stores/*.ts` | Zustand. `useLibraryStore` usa `collection` (all/favorites/unfiled/folder) + `tagFilter` y descarta respuestas fuera de orden. `useAppStore`, `useAudioStore` y `useLiveTranscriptStore` persisten preferencias. |

--- | :--- |
| `src/App.tsx` | Detecta `?mode=overlay` para renderizar `OverlaySubtitlesView`; en modo normal envuelve en `AppShell` y conmuta entre `diagnostics`, `recorder`, `library`, `models`, `ai`, `settings`. |
| `src/components/layout/AppShell.tsx` | Layout de 3 paneles, selector de tema sincronizado con Windows, indicador **"Transcribiendo"** / **"Pausado"**, botón de **Overlay** y listener de atajos globales `onAppShortcut`. |
| `src/components/recorder/AudioCaptureView.tsx` | Modos de captura (Dual, Process Loopback, Sistema, Micrófono), VU meters, controles en vivo (iniciar, silenciar mic, pausar, detener), parámetros VAD, aviso RGPD configurable e importación offline. |
| `src/components/recorder/OverlaySubtitlesView.tsx` | Mini-ventana flotante compacta *always-on-top* y arrastrable con subtítulos en tiempo real, pausa y marcador rápido. |
| `src/components/transcript/LiveTranscriptView.tsx` | Visor de segmentos provisionales y confirmados en vivo. |
| `src/components/transcript/AudioPlayerBar.tsx` | Reproductor sincronizado con las marcas de tiempo mediante `asset://` (`protocol-asset`). |
| `src/components/models/HardwareDiagnosticsView.tsx` | Diagnóstico de CPU/RAM/GPU/SQLite y recomendaciones por modelo. |
| `src/components/models/ModelManagerView.tsx` | Catálogo curado, barra de progreso/pausa/cancelación, importación de modelos locales y prueba WAV offline. |
| `src/components/library/LibraryView.tsx` | Explorador de carpetas y sesiones, etiquetas, edición inline de segmentos, fusión/división, renombrado masivo de hablantes, notas con timestamp, búsqueda FTS5 y exportación a 5 formatos. |
| `src/components/ai/AiWorkspaceView.tsx` | Espacio de análisis IA sobre la sesión activa o RAG global. |
| `src/components/ai/AiProfilesPanel.tsx` | Perfiles IA (Ollama, LM Studio, OpenAI, Anthropic, Gemini, Groq, OpenRouter, Custom), botón probar conexión y gestión segura de API key. |
| `src/components/ai/PromptTemplatesPanel.tsx` | Plantillas de 1 clic, creación/edición de prompts y salidas guardadas por sesión. |
| `src/components/ai/GlobalRagPanel.tsx` | Chat multisesión RAG híbrido con filtros, configuración de embeddings, reindexado y citas clickables `[Sesión | HH:MM:SS]`. |
| `src/components/ai/MarkdownRenderer.tsx` | Renderizado de respuestas IA en Markdown con tablas y bloques de código. |
| `src/components/settings/SettingsView.tsx` | Bandeja del sistema, atajos globales editables, política de retención de audio + estadísticas + limpieza manual, carpeta personalizada de modelos y aviso RGPD. |
| `src/stores/*.ts` | Zustand stores: `useAppStore`, `useAudioStore`, `useModelsStore`, `useLiveTranscriptStore`, `useLibraryStore`, `useAiStore`, `useRagStore`. |
| `src/lib/tauri.ts` | Wrappers tipados `invoke` y `listen` de Tauri. |
| `src/types/*.ts` | Tipos sincronizados con Rust (`ai.ts`, `audio.ts`, `library.ts`, `models.ts`, `system.ts`, `transcript.ts`). |


### Añadido en v0.3.0 (resumen para quien continúe)

| Ruta | Qué hace |
| :--- | :--- |
| `src-tauri/src/paths.rs` | Carpeta de datos y de modelos configurables. La elección vive en `%LOCALAPPDATA%\com.transcriptor.app\locations.json` (no en la BD, que está dentro de la carpeta de datos). Se aplica al reiniciar. |
| `src-tauri/src/db/lifecycle.rs` | Archivo, papelera (soft delete `deleted_at`), lotes, sesiones atascadas, re-transcripción (`replace_session_segments`), informe de mantenimiento. |
| `src-tauri/src/db/migrations.rs` v5 | Columnas `archived_at`/`deleted_at`, ajustes de autoarranque/atajo overlay/retención de papelera, limpieza de etiquetas genéricas, plantilla «Resumen informal». |
| `src-tauri/src/ai/local_llm.rs` | Servidor llama.cpp (`llama-server.exe`) como proceso hijo en 127.0.0.1 con un GGUF del catálogo. Perfil fijo `profile-local-llm`; `commands::ai::resolve_runtime_profile` lo arranca bajo demanda. |
| `src-tauri/src/export/mod.rs` | `ExportOptions` (cabecera, tiempos, hablantes, notas), `export_ai_document`, `strip_timestamps`. |
| `src-tauri/src/stt/pipeline.rs` | `record_only` (motor nulo), `SpeakerLabels` (sin «Interlocutores»), checkpoint del WAV cada 10 s. |
| `src/stores/useTranslationStore.ts` | Traducción en vivo solo en pantalla (cola, salta líneas viejas si el modelo se retrasa). |
| `src/components/library/dnd.ts` | Arrastrar sesiones a carpetas, etiquetas, Archivo y Papelera. |

Pendiente conocido: la re-transcripción trabaja sobre el WAV mezclado, así que pierde la separación «Yo / los demás» del directo (solo la diarización distingue hablantes).

---

## 3. Dónde se Guardan Datos, Modelos, Audios y Credenciales

En tiempo de ejecución, `initialize_app_state` (`src-tauri/src/lib.rs`) resuelve la carpeta de datos mediante `app.path().app_local_data_dir()`, que en Windows 11 corresponde a:

```text
%LOCALAPPDATA%\com.transcriptor.app\
```

Contenido real de esa carpeta (verificado en el equipo actual):

- `transcriptor.db` (+ `-wal` / `-shm`): Base de datos SQLite en modo WAL con esquema `v4`.
- `models\`: Directorio donde se descargan los modelos del catálogo. Actualmente contiene en este equipo:
  - `silero_vad.onnx` (Silero VAD v5)
  - `ggml-tiny.bin` (Whisper Tiny)
- `models_registry.json`: Registro local en JSON con hashes SHA256 verificados y rutas de modelos importados manualmente. Formato actual observado:
  ```json
  {
    "verifiedHashes": {
      "silero-vad-v5": "2623a2953f6ff3d2c1e61740c6cdb7168133479b267dfef114a4a3cc5bdd788f",
      "whisper-tiny": "be07e048e1e599ad46341c8d2a135645097a538221678b7acdd1b1919c6e1b21"
    },
    "customModels": []
  }
  ```
- `audio\`: Archivos WAV PCM 16 kHz mono grabados por sesión (`<session_id>.wav`). El frontend accede a ellos mediante `asset://` gracias al permiso en `src-tauri/tauri.conf.json`:
  ```json
  "assetProtocol": {
    "enable": true,
    "scope": ["$APPLOCALDATA/audio/**"]
  }
  ```
- `runtime\`: Carpeta opcional en `%LOCALAPPDATA%\com.transcriptor.app\runtime\` (actualmente contiene copias de `onnxruntime.dll`, `onnxruntime_providers_shared.dll`, `sherpa-onnx-c-api.dll`).
- `EBWebView\`: Datos internos del runtime WebView2.
- **Credenciales (API keys):** Nunca se guardan en SQLite ni JSON. Se almacenan en el **Administrador de credenciales de Windows (DPAPI)** mediante `keyring` (`src-tauri/src/security/keyring.rs`):
  - Servicio: `"com.transcriptor.app.ai"`
  - Cuentas: `"profile:<profile_id>"` para perfiles LLM y `"embedding:default"` para el proveedor de embeddings cuando requiere clave.

> **Nota importante sobre `customModelsDir`:** Aunque `app_settings` persiste `custom_models_dir` y `SettingsView.tsx` permite editarlo, el backend actual sigue leyendo y descargando siempre sobre `AppState.models_dir` (`%LOCALAPPDATA%\com.transcriptor.app\models\`). Ver sección 6.

---

## 4. Cómo se Descargan, Resuelven y Cargan Modelos y DLLs Nativas

### 4.1. Catálogo curado y descarga (`src-tauri/src/models/catalog.rs` y `downloader.rs`)
`curated_catalog()` define **11 modelos**:
1. `silero-vad-v5` (`ModelEngine::SileroVad`) -> `silero_vad.onnx` (obligatorio en live; opcional en offline).
2. `whisper-tiny` (`ModelEngine::WhisperCpp`) -> `ggml-tiny.bin`
3. `whisper-small` (`ModelEngine::WhisperCpp`) -> `ggml-small.bin`
4. `whisper-large-v3-turbo-q5` (`ModelEngine::WhisperCpp`) -> `ggml-large-v3-turbo-q5_0.bin`
5. `whisper-medium` (`ModelEngine::WhisperCpp`) -> `ggml-medium.bin`
6. `whisper-large-v3-q5` (`ModelEngine::WhisperCpp`) -> `ggml-large-v3-q5_0.bin`
7. `whisper-large-v3-turbo` (`ModelEngine::WhisperCpp`) -> `ggml-large-v3-turbo.bin`
8. `parakeet-tdt-0.6b-v3` (`ModelEngine::SherpaOnnx`) -> descarga `.tar.bz2` y extrae la carpeta `sherpa-onnx-nemo-parakeet-tdt-0.6b-v3-int8/` (resuelve componente único raíz al extraer).
9. `diarization-pyannote-3-0` (`ModelEngine::SherpaOnnx`) -> `.tar.bz2` -> carpeta `sherpa-onnx-pyannote-segmentation-3-0/`.
10. `diarization-3dspeaker` (`ModelEngine::SherpaOnnx`) -> `3dspeaker_speech_eres2net_base_sv_zh-cn_3dspeaker_16k.onnx`.
11. `multilingual-e5-small` (`ModelEngine::OnnxEmbedding`) -> `multilingual-e5-small/model_quantized.onnx` + descarga automática auxiliar de `tokenizer.json` en esa misma subcarpeta mediante `ensure_auxiliary_files()`.

Las descargas escriben primero en `<filename>.part` (o `.tar.bz2.part`), permiten pausar y reanudar con cabecera HTTP `Range: bytes=<existing>-`, emiten eventos `model:download-progress` cada 100 ms, calculan el SHA256 resultante y lo registran en `models_registry.json`. La importación manual (`import_local_model`) registra la ruta original en `customModels` dentro de `models_registry.json` sin duplicar archivos.

### 4.2. Resolución de rutas y carga en memoria de cada motor
- **Resolución (`resolve_model_with_engine` / `resolve_model_path`):** Busca primero por `id` en `curated_catalog()` dentro de `state.models_dir`; si no está en el catálogo, busca en `models_registry.json` (`customModels`).
- **Whisper (`src-tauri/src/stt/whisper_engine.rs`):**
  - `WhisperEngine` encapsula `Option<WhisperContext>` y carga modelos GGML/GGUF con `WhisperContext::new_with_params(path, ctx_params)`.
  - `use_gpu` solo se activa si el binario se compiló con `--features whisper-cuda` o `--features whisper-vulkan` y el hardware detectado no es `ComputeBackend::Cpu` (ver `should_use_gpu` en `commands/stt.rs` y `commands/models.rs`).
  - **En transcripción en vivo (`pipeline.rs`):** el hilo STT instancia su propio motor mediante `create_engine_for_model(...)`, carga el modelo antes de iniciar el bucle y lo libera al parar la sesión (`join` de hilos).
  - **En transcripción offline (`commands/models.rs`):** reutiliza el mutex `AppState.whisper` llamando a `ensure_loaded(model_path, use_gpu)`.
- **Sherpa-ONNX (`src-tauri/src/stt/sherpa_engine.rs`):**
  - `SherpaEngine::load_model` espera una **carpeta extraída** y ejecuta `detect_sherpa_layout()`:
    - Requiere `tokens.txt`.
    - Si detecta `encoder*.onnx` + `decoder*.onnx` + `joiner*.onnx` (priorizando variantes con `int8` en el nombre), configura un `OfflineTransducerModelConfig` y asigna `model_type = Some("nemo_transducer")` si la ruta contiene `parakeet` o `nemo`.
    - Si detecta `model*.onnx`, configura `OfflineSenseVoiceModelConfig`.
  - Actualmente fija `provider: Some("cpu".to_string())`.
  - **Diarización (`SherpaDiarizer`):** requiere tener descargados `diarization-pyannote-3-0` y `diarization-3dspeaker`. Se ejecuta sobre segmentos del canal `Loopback` asignando hablante por máximo solapamiento temporal (`resolve_speaker_label`).
- **Silero VAD v5 (`src-tauri/src/audio/vad.rs`) y Embeddings ONNX (`src-tauri/src/ai/embeddings.rs`):**
  - Ambos comparten `ort_environment()` (`OnceLock<Result<Environment, String>>` en `audio/vad.rs`).
  - Al usar `ort` con `features = ["std", "load-dynamic", "api-31"]`, `resolve_ort_dylib_path()` busca `onnxruntime.dll` (v1.31.0) en este orden exacto:
    1. Variable de entorno `ORT_DYLIB_PATH`
    2. `%LOCALAPPDATA%\com.transcriptor.app\runtime\onnxruntime.dll`
    3. `CARGO_MANIFEST_DIR/runtime/onnxruntime.dll` (en desarrollo / `cargo test`)
    4. Junto al ejecutable (`current_exe().parent()/onnxruntime.dll`, producción instalada)
    5. `"onnxruntime.dll"` resuelta por `PATH` de Windows.
  - `LocalOnnxEmbeddingProvider::load` exige `model_quantized.onnx` y su hermano `tokenizer.json` en el mismo directorio; genera embeddings de 384 dimensiones normalizados L2 con prefijos `passage: ` / `query: `.

### 4.3. DLLs Nativas en `src-tauri/runtime/` y Empaquetado
Las **5 DLLs nativas** están almacenadas en `src-tauri/runtime/`:
- `onnxruntime.dll` (`17,253,176` B)
- `onnxruntime_providers_shared.dll` (`21,816` B)
- `sherpa-onnx-c-api.dll` (`5,864,960` B)
- `sherpa-onnx-cxx-api.dll` (`846,848` B)
- `DirectML.dll` (`18,527,776` B)

`src-tauri/build.rs` las copia automáticamente hacia `target/<profile>/` y `target/<profile>/deps/` en cada build para que `cargo test` y `cargo tauri dev` encuentren `sherpa-onnx-c-api.dll` / `onnxruntime.dll`. En release, `src-tauri/tauri.conf.json` las declara en `bundle.resources` para instalarlas en el mismo directorio que `transcriptor.exe`.

---

## 5. Esquema de Base de Datos SQLite (`LATEST_SCHEMA_VERSION = 4`)

Definido íntegramente en `src-tauri/src/db/migrations.rs` (con `WAL` + `FOREIGN KEY` + extensión `sqlite-vec` registrada automáticamente en `Database::open`):

- **v0 (`initial_bootstrap`):** `schema_migrations`.
- **v1 (`phase4_core_schema_fts5_vec`):**
  - `folders` (incluye `vocabulary_prompt`)
  - `sessions`, `segments`, `notes`, `tags`, `session_tags`
  - `segments_fts` (tabla virtual FTS5 con `tokenize='unicode61 remove_diacritics 2'` sincronizada con triggers `segments_ai`, `segments_ad`, `segments_au`)
  - `chunks` y `chunk_embeddings` (`vec0` con `embedding float[384] distance_metric=cosine`; `db/rag.rs` soporta recrearla dinámicamente si cambia la dimensión del proveedor de embeddings)
- **v2 (`phase5_ai_profiles_templates_and_chat`):**
  - `ai_profiles` (perfil inicial semilla `profile-ollama-local` -> `http://localhost:11434`, `llama3.1:8b`)
  - `prompt_templates` (5 plantillas integradas editables)
  - `session_ai_outputs`, `session_chat_messages`
- **v3 (`phase6_rag_embeddings_and_global_chat`):**
  - `embedding_settings` (fila única `id = 1`, por defecto `ollama` `nomic-embed-text`, `dim = 384`, `chunk_max_chars = 900`, `chunk_overlap_chars = 150`)
  - `global_chat_messages`
- **v4 (`phase7_app_settings_and_audio_retention`):**
  - `app_settings` (fila única `id = 1`: `minimize_to_tray = 1`, `show_gdpr_notice = 1`, `audio_retention_policy = 'keep_forever'`, `audio_retention_days = 30`, `custom_models_dir = NULL`, `hotkey_toggle_recording = 'Ctrl+Shift+R'`, `hotkey_toggle_pause = 'Ctrl+Shift+P'`, `hotkey_toggle_mute = 'Ctrl+Shift+M'`, `hotkey_quick_bookmark = 'Ctrl+Shift+B'`)

---

## 6. Qué Está Hecho vs. Qué Falta o Está Parcial (respecto a `GEMINI.md`)

### Funcionalidad completada
- **Captura WASAPI Windows 11:** Dual (Mic + System Loopback), por proceso (`Process Loopback` con `ActivateAudioInterfaceAsync`), solo sistema, solo micrófono, hot-swap con `IMMNotificationClient`, detector de eco cruzado, remuestreo `rubato` a 16 kHz mono, importación multimedia vía `symphonia`.
- **Transcripción STT y VAD:** Silero VAD v5 (`ort`), motor Whisper (`whisper-rs`), motor Sherpa-ONNX (Parakeet TDT v3 y SenseVoice) + diarización opcional en loopback, pipeline en vivo con resultados provisionales y confirmados en hilos OS aislados (`crossbeam-channel`), filtro anti-alucinaciones y prompt inicial por sesión o carpeta.
- **Gestor de modelos y hardware:** Diagnóstico DXGI/CPU/RAM, catálogo curado de 11 modelos, descargas reanudables con barra de progreso y SHA256, importación manual y prueba WAV offline.
- **Persistencia, biblioteca y exportación:** SQLite WAL + FTS5 + `sqlite-vec`, carpetas con vocabulario propio, etiquetas, edición de texto, fusión/división de segmentos, renombrado masivo de hablantes, notas con timestamp, reproductor de audio sincronizado y exportación en Markdown, TXT, JSON, SRT y VTT.
- **IA y RAG multisesión:** `keyring` DPAPI para API keys, perfiles Ollama (con auto-listado `/api/tags`), LM Studio / OpenAI-compat (`/v1/models`), Anthropic y Gemini con streaming SSE y cancelación; plantillas de 1 clic editables; RAG híbrido FTS5 + `sqlite-vec` (RRF) con embeddings Ollama / OpenAI-compat / `multilingual-e5-small` ONNX local y citas clickables `[Sesión | HH:MM:SS]`.
- **Integración Windows 11 y empaquetado:** System Tray con icono grabando, mini-ventana Overlay *always-on-top*, atajos globales configurables, silenciado de micrófono en vivo, indicador visual **"Transcribiendo"**, aviso RGPD configurable, política de retención WAV e instaladores autónomos `.msi` y `.exe` NSIS.

### Puntos parciales o pendientes para futuras iteraciones

| Área | Estado actual en código | Qué habría que hacer para completarlo |
| :--- | :--- | :--- |
| **`custom_models_dir` en runtime** | **Parcial:** Se guarda en `app_settings` (`db/settings.rs`) y tiene UI en `SettingsView.tsx`, pero `lib.rs` inicializa `AppState.models_dir = app_data_dir.join("models")` y `commands/models.rs`, `commands/stt.rs` y `commands/rag.rs` leen directamente `&state.models_dir`. | Crear un helper `effective_models_dir(&AppState)` que consulte `app_settings.custom_models_dir` (validando permisos/creación de directorio) y usarlo en catálogo, descargas, borrado, STT y embeddings. |
| **Aceleración GPU en el binario/instalador** | **Parcial:** `Cargo.toml` define las features opcionales `whisper-cuda` y `whisper-vulkan`, pero `default = []`. El `.exe` y los instaladores actuales se compilaron solo para CPU en Whisper. Además, `SherpaEngine` fija `provider: Some("cpu")` y `ort_environment()` no registra aún el Execution Provider DirectML pese a empaquetar `DirectML.dll`. | Compilar con `--features whisper-cuda` o `--features whisper-vulkan` (empaquetando las DLLs del runtime GPU correspondiente si se redistribuye) y exponer selector de provider CUDA/DirectML para ONNX/Sherpa. |
| **Compresión de audio a Opus** | **Pendiente:** La retención implementa `keep_forever` y `delete_after_days` sobre WAV en `db/settings.rs`. | Añadir codificación Opus opcional (p. ej. tras finalizar sesión o en tarea de retención) y verificar reproducción desde WebView2. |
| **Re-transcribir una sesión guardada** | **Pendiente en UI/flujo:** Existen `transcribe_wav_offline` e `import_and_transcribe_media` (crea una sesión nueva), pero no un comando que re-transcriba in-place una sesión existente usando su `audio_path` y reemplace sus segmentos. | Añadir comando Tauri (`retranscribe_session`) y botón en `LibraryView.tsx` reutilizando `audio_path` + reindexado RAG posterior. |
| **Descarga automática de VRAM por inactividad** | **Parcial:** El pipeline en vivo libera el motor al detener la sesión, pero `AppState.whisper` (usado en offline) mantiene el modelo cargado indefinidamente tras `ensure_loaded`. | Añadir marca temporal de último uso y tarea periódica / timeout configurable en `AppSettings` para llamar a `unload_model()`. |
| **Digests SHA256 predefinidos en catálogo** | **Parcial:** En `models/catalog.rs` los campos `sha256` están a `None` (se calcula el hash tras descargar y se guarda en `models_registry.json`, pero no se valida contra un hash esperado fijo antes de aceptar la descarga). | Rellenar los hashes SHA256 oficiales verificados en `curated_catalog()`. |
| **Mejoras menores de audio y UX** | **Pendiente opcional:** Drag & drop de archivos en el navegador sobre `AudioCaptureView.tsx`; vocabulario técnico global persistido en `app_settings` (hoy existe por carpeta y por sesión); filtro DSP de supresión de ruido / deduplicación textual mic-loopback; aviso menor de `tauri build` por el identificador `com.transcriptor.app` terminado en `.app` (inofensivo en Windows). | Añadir listener `tauri://drag-drop` en el frontend, columna `default_vocabulary` en `app_settings` si se desea global, y heurística opcional de deduplicación temporal entre canales. |

---

## 7. Guía Rápida para Continuar el Desarrollo (Comandos y Reglas)

### Peculiaridades del entorno Windows 11 / PowerShell 5.1
1. La política de ejecución restringe `.ps1`: usa siempre **`npm.cmd`** y **`npx.cmd`**.
2. En PowerShell 5.1 no uses `&&` ni `||`; separa comandos con `;` y comprueba `$LASTEXITCODE`.
3. En terminales nuevas, asegura `PATH` y `LIBCLANG_PATH` antes de invocar `cargo` o `tauri`:

```powershell
$env:PATH = "$env:USERPROFILE\.cargo\bin;c:\Users\mdiaz\Documents\Antigravity\Transcriptor\src-tauri\target\debug;c:\Users\mdiaz\Documents\Antigravity\Transcriptor\src-tauri\runtime;$env:PATH"
$env:LIBCLANG_PATH = [System.Environment]::GetEnvironmentVariable("LIBCLANG_PATH", "User")
```

### Suite completa de verificación

```powershell
# 1. Backend Rust: compilación, lint estricto y tests
Set-Location "c:\Users\mdiaz\Documents\Antigravity\Transcriptor\src-tauri"
cargo check
if ($LASTEXITCODE -eq 0) { cargo clippy --all-targets -- -D warnings }
if ($LASTEXITCODE -eq 0) { cargo test -- --nocapture }

# 2. Frontend React / TypeScript
Set-Location "c:\Users\mdiaz\Documents\Antigravity\Transcriptor"
npx.cmd tsc --noEmit
if ($LASTEXITCODE -eq 0) { npm.cmd run build }

# 3. Desarrollo interactivo o generación de instaladores Windows
npm.cmd run tauri dev
# o para instaladores release (.msi y NSIS .exe):
npm.cmd run tauri build
```

### Reglas obligatorias de diseño (`GEMINI.md`)
- **Prohibido `.unwrap()` y `.expect()` en código de producción** (forzado por `#![cfg_attr(not(test), deny(clippy::unwrap_used, clippy::expect_used))]`).
- **Idioma:** Toda la UI, plantillas por defecto y mensajes de `AppError` visibles al usuario van en **español claro y natural**. Todo el código, comentarios técnicos y nombres de símbolos van en **inglés**.
- **Privacidad y arquitectura local-first:** Cero servidores externos obligatorios; API keys exclusivamente en Windows Credential Manager vía `keyring`; nunca en SQLite ni JSON.
