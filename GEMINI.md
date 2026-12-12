# Especificación de Proyecto: Aplicación de Transcripción en Tiempo Real y Análisis con IA (Windows 11)

## 1. Visión General y Principios de Diseño

Desarrollar una aplicación de escritorio nativa para **Windows 11**, *local-first* y de alto rendimiento, capaz de capturar cualquier fuente de audio del ordenador en tiempo real (micrófono, salida completa del sistema o una aplicación específica como Teams, Zoom, Meet, Slack, navegador o reproductor multimedia), transcribirlo en local con modelos descargables (con soporte prioritario para **español**), organizar las transcripciones y realizar consultas inteligentes sobre ellas usando LLMs locales (Ollama, LM Studio, endpoints en red LAN) o APIs externas mediante API key.

### Principios obligatorios
- **Cero servidores externos obligatorios:** Toda la lógica (captura de audio, VAD, transcripción, base de datos y búsqueda vectorial) corre dentro del propio proceso de la aplicación. No debe depender de levantar servidores Python, Node ni Docker en segundo plano.
- **Máxima fluidez en Windows 11:** Bajo consumo de RAM, arranque rápido e interfaz siempre responsiva a 60 FPS incluso durante transcripción intensiva.
- **Arquitectura modular y extensible:** Motores de transcripción, proveedores de IA y almacenes de embeddings desacoplados mediante *traits* en Rust.
- **Privacidad por defecto:** Ningún audio ni transcripción sale del equipo salvo cuando el usuario invoque explícitamente un proveedor de IA externo configurado por él.

---

## 2. Stack Tecnológico

### Core / Backend (Rust + Tauri 2)
- **Framework de escritorio:** `Tauri 2` (WebView2 nativo de Windows 11).
- **Captura de audio (Windows):** `windows` (crate oficial de Microsoft para Win32/WASAPI, `IMMNotificationClient` y Windows 11 Process Loopback) y/o `wasapi`.
- **Procesamiento de audio:** `rubato` (remuestreo de alta calidad a 16 kHz mono PCM `f32`), `hound` (lectura/escritura WAV para pruebas y archivo), `symphonia` (decodificación de archivos importados MP3/M4A/FLAC/OGG/MP4) y soporte opcional de compresión a Opus para retención ligera.
- **VAD (Detección de actividad de voz):** `Silero VAD` ejecutado vía `ort` (ONNX Runtime).
- **Motores STT locales (arquitectura pluggable):**
  1. `whisper-rs` (bindings de `whisper.cpp`) con soporte seleccionable de backend: **CUDA**, **Vulkan**, **DirectML** o **CPU** (AVX2).
  2. `sherpa-onnx` (vía bindings Rust / C-API) para modelos rápidos en CPU/GPU (ej. **NVIDIA Parakeet TDT 0.6B v3**, SenseVoice) y diarización opcional.
- **Persistencia y Búsqueda:** `rusqlite` (SQLite embebido en un único archivo) con **FTS5** (búsqueda léxica exacta) y **`sqlite-vec`** (búsqueda semántica vectorial local).
- **Cliente HTTP / IA:** `reqwest` (con soporte de *streaming* SSE para respuestas en tiempo real) + `eventsource-stream`.
- **Seguridad de credenciales:** `keyring` (Windows Credential Manager / DPAPI) para almacenar API keys cifradas; nunca en texto plano en SQLite ni JSON.
- **Concurrencia:** `tokio` para E/S asíncrona (red, descargas, IPC con Tauri) + hilos dedicados del SO (`std::thread`) y canales *bounded* (`crossbeam-channel`) para captura de audio e inferencia pesada.

### Frontend (WebView2)
- **Framework:** React 19 + TypeScript + Vite + Tailwind CSS.
- **Estado y UI:** Zustand (estado ligero), Lucide Icons, renderizado de Markdown con soporte de tablas y bloques de código para las respuestas de IA.
- **Visualización:** Medidor de nivel de audio (VU meter en tiempo real vía eventos ligeros o `requestAnimationFrame`), reproductor de audio sincronizado con los segmentos de texto.

---

## 3. Estructura de Carpetas del Proyecto

```text
/
├── GEMINI.md                     # Esta especificación maestra
├── package.json
├── src/                          # Frontend (React + TypeScript + Tailwind)
│   ├── components/
│   │   ├── layout/               # Sidebar, barra superior, indicador de estado/grabación
│   │   ├── recorder/             # Controles de captura, selector de app/dispositivo, VU meter
│   │   ├── transcript/           # Visor en vivo (provisional + confirmado), editor, marcas de tiempo
│   │   ├── models/               # Gestor de descarga, catálogo y diagnóstico de hardware
│   │   ├── ai/                   # Chat de sesión, RAG global, gestor de plantillas de prompts
│   │   ├── library/              # Explorador de sesiones, carpetas, etiquetas y buscador híbrido
│   │   └── settings/             # Endpoints IA, atajos globales, audio, retención y privacidad
│   ├── stores/                   # Zustand stores
│   ├── lib/                      # Wrappers tipados de comandos/eventos Tauri
│   └── types/                    # Tipos TypeScript sincronizados con Rust
└── src-tauri/                    # Backend nativo Rust
    ├── Cargo.toml
    ├── tauri.conf.json
    └── src/
        ├── main.rs
        ├── lib.rs
        ├── audio/
        │   ├── mod.rs
        │   ├── devices.rs        # Enumeración de dispositivos y hot-swap (IMMNotificationClient)
        │   ├── capture.rs        # Captura dual: Micrófono + System Loopback
        │   ├── process_loopback.rs # Windows 11 Process Loopback (captura por PID/app)
        │   ├── resampler.rs      # Conversión 48/44.1kHz stereo -> 16kHz mono f32 (rubato)
        │   ├── vad.rs            # Silero VAD + segmentación con margen (pre/post speech pad)
        │   └── importer.rs       # Importación de archivos de audio/vídeo existentes
        ├── stt/
        │   ├── mod.rs            # Trait SttEngine + tipos comunes (Segment, PartialResult)
        │   ├── whisper_engine.rs # Implementación whisper-rs (GPU/CPU)
        │   ├── sherpa_engine.rs  # Implementación sherpa-onnx (Parakeet TDT, diarización)
        │   ├── pipeline.rs       # Orquestador: Audio -> VAD -> Buffer -> STT -> Eventos UI
        │   └── hardware.rs       # Detección de GPU (CUDA/Vulkan/DirectML), VRAM y CPU
        ├── models/
        │   ├── mod.rs
        │   ├── catalog.rs        # Catálogo extensible de modelos (Hugging Face)
        │   └── downloader.rs     # Descarga con progreso, reanudación, cancelación y SHA256
        ├── db/
        │   ├── mod.rs
        │   ├── migrations.rs     # Esquema SQLite + FTS5 + sqlite-vec
        │   ├── sessions.rs       # CRUD sesiones, segmentos, carpetas, etiquetas, notas
        │   └── search.rs         # Búsqueda léxica (FTS5) + vectorial (sqlite-vec) + híbrida
        ├── ai/
        │   ├── mod.rs            # Trait LlmProvider + tipos unificados de chat y streaming
        │   ├── openai_compat.rs  # Ollama, LM Studio, OpenAI, Groq, OpenRouter, vLLM, Custom
        │   ├── anthropic.rs      # Adaptador nativo Anthropic Messages API
        │   ├── gemini.rs         # Adaptador nativo Google Gemini API
        │   ├── embeddings.rs     # Generación de embeddings (Ollama / OpenAI / ONNX local)
        │   ├── rag.rs            # Chunking, recuperación híbrida y citas con timestamp
        │   └── prompts.rs        # Plantillas por defecto y personalizadas
        ├── export/
        │   └── mod.rs            # Exportación a Markdown, JSON, SRT, VTT, TXT
        ├── security/
        │   └── keyring.rs        # Gestión segura de API keys en Windows Credential Manager
        └── commands/             # Comandos Tauri expuestos al frontend
```

---

## 4. Especificación Funcional Detallada

### Módulo 1: Motor de Captura de Audio (Windows 11)
1. **Modos de captura seleccionables antes o durante la sesión:**
   - **Dual (Reuniones):** Micrófono (`Yo`) + Audio del sistema (`Interlocutores`) en dos flujos independientes. Esto etiqueta automáticamente al usuario frente al resto sin coste extra de diarización.
   - **Por aplicación (Windows 11 Process Loopback):** Listar procesos activos con sesión de audio (ej. `ms-teams.exe`, `Zoom.exe`, `chrome.exe`, `slack.exe`, `vlc.exe`) y capturar exclusivamente ese árbol de procesos (combinable con el micrófono).
   - **Solo sistema (Loopback global):** Ideal para transcribir vídeos de YouTube, cursos o podcasts.
   - **Solo micrófono:** Dictado o notas de voz.
2. **Resiliencia a cambios de hardware (Hot-Swap):**
   - Implementar `IMMNotificationClient` para detectar en caliente la conexión/desconexión de auriculares Bluetooth, cambio de dispositivo predeterminado o `AUDCLNT_E_DEVICE_INVALIDATED`.
   - Reenganchar automáticamente el stream en menos de 1 segundo sin perder la sesión ni bloquear la app, notificando discretamente en la UI.
3. **Calidad de señal y mitigación de eco:**
   - Remuestreo continuo a **16 kHz mono PCM `f32`** con `rubato`.
   - Indicador visual si se detecta eco cruzado (cuando el usuario usa altavoces en lugar de auriculares) y filtro opcional de supresión de ruido / reducción de duplicados por correlación temporal entre canal de micrófono y loopback.
4. **Grabación e importación de audio:**
   - Opción configurable para guardar el audio de la sesión (WAV o comprimido en Opus) vinculado a los timestamps, permitiendo reproducir un fragmento concreto al hacer clic en el texto o **re-transcribir** una sesión completa con un modelo más potente a posteriori.
   - **Importación offline:** Arrastrar y soltar archivos locales (`.mp3`, `.wav`, `.m4a`, `.ogg`, `.mp4`, `.mkv`) para transcribirlos por lotes en una nueva sesión.

### Módulo 2: Motor de Transcripción Pluggable (STT + VAD)
1. **Interfaz común (`SttEngine`):**
   - Métodos para cargar/descargar modelo en memoria (liberando VRAM cuando no se usa o tras un tiempo de inactividad configurable), transcribir segmento y reportar soporte de GPU/CPU.
2. **Motores soportados:**
   - **Whisper (`whisper-rs`):** Modelos GGML/GGUF (`small`, `medium`, `large-v3`, `large-v3-turbo`, variantes cuantizadas `Q5_0`/`Q8_0`). Excelente precisión en español con aceleración CUDA/Vulkan/DirectML.
   - **Sherpa-ONNX:** Soporte para **NVIDIA Parakeet TDT 0.6B v3** (multilingüe con español, altísima velocidad incluso en equipos sin GPU dedicada) y opción de activar diarización de múltiples hablantes sobre el canal de *loopback*.
3. **Pipeline en tiempo real con Silero VAD:**
   - Parámetros configurables en ajustes avanzados: umbral de sensibilidad VAD, silencio mínimo para cortar frase (ej. 500–800 ms), duración máxima de segmento (ej. 15–25 s) y margen pre/post habla (*speech pad*).
   - **Experiencia fluida:** Emitir resultados **provisionales** (texto en cursiva/atenuado mientras alguien habla) que se consolidan en **segmentos confirmados** con marca de tiempo `[HH:MM:SS]` y etiqueta de origen (`Yo` / `Interlocutor` / `Hablante N`) al detectarse pausa.
   - **Anti-alucinaciones:** Filtrar bucles repetitivos típicos de Whisper en silencios o ruido blanco.
4. **Control de idioma y vocabulario técnico:**
   - Selector de idioma explícito (por defecto **`es` - Español**; opciones: `auto`, `en`, `ca`, `fr`, `de`, `pt`, etc.).
   - Campo de **Vocabulario / Prompt inicial** (global y por carpeta/proyecto) para inyectar términos técnicos, acrónimos o nombres propios y mejorar drásticamente la precisión de Whisper.

### Módulo 3: Gestor de Modelos Integrado
- **Diagnóstico de hardware automático:** Al iniciar, detectar GPU disponible (NVIDIA CUDA, AMD/Intel Vulkan/DirectML), VRAM aproximada, CPU y RAM del sistema, marcando con una insignia qué modelos irán fluidos en tiempo real en el equipo actual.
- **Catálogo integrado y extensible:** Listado curado desde Hugging Face con: nombre, motor (`whisper.cpp` / `sherpa-onnx`), idiomas soportados, tamaño en disco, VRAM/RAM estimada, velocidad relativa y precisión recomendada para español.
- **Descarga robusta:** Barra de progreso en tiempo real, velocidad MB/s, soporte para pausar/reanudar/cancelar, validación de integridad (SHA256) y almacenamiento en `%LOCALAPPDATA%\<AppName>\models` (con opción de cambiar la ruta de carpeta de modelos en ajustes).
- **Importación manual:** Botón para registrar modelos locales (`.bin`, `.gguf`, directorios `.onnx`) ya descargados por el usuario.

### Módulo 4: Organización, Edición y Persistencia (SQLite)
- **Esquema de datos:**
  - `folders` (proyectos o categorías jerárquicas).
  - `sessions` (título, fecha inicio/fin, duración, modo de captura, app origen, modelo STT usado, idioma, ruta de audio opcional, carpeta, resumen generado, estado favorita).
  - `segments` (session_id, speaker_label, channel `mic|loopback`, start_ms, end_ms, text, confidence, is_edited).
  - `notes` (anotaciones manuales o marcadores rápidos con timestamp insertados por el usuario durante la grabación).
  - `tags` y relación `session_tags`.
  - `segments_fts` (tabla virtual **FTS5** sincronizada mediante triggers).
  - `chunks` + `chunk_embeddings` (tabla virtual **`sqlite-vec`** para RAG multisesión).
- **Edición ágil:** Corregir palabras en cualquier segmento, renombrar hablantes en bloque (ej. reemplazar `Interlocutores` o `Hablante 1` por un nombre real), fusionar/dividir segmentos y añadir notas con timestamp durante una reunión en vivo.
- **Exportación:** Un clic para copiar o exportar en **Markdown** (con metadatos y notas), **TXT**, **JSON**, **SRT** y **VTT**.
- **Política de retención de audio:** Configurable (conservar siempre, comprimir a Opus, o borrar audio automáticamente tras X días manteniendo la transcripción).

### Módulo 5: Consultas con IA, Endpoints Flexibles y RAG
1. **Gestor de Perfiles / Endpoints de IA:**
   - El usuario puede crear múltiples perfiles y elegir cuál está activo por defecto o cambiarlo al vuelo desde el chat:
     - **Ollama (Local o Servidor en red LAN):** `base_url` editable (ej. `http://localhost:11434` o `http://192.168.x.x:11434`), con botón **"Probar conexión y listar modelos"** (`/api/tags`) para elegir el modelo sin escribirlo a mano.
     - **LM Studio / llama.cpp / vLLM / OpenAI-Compatible:** `base_url` personalizada + API key opcional + listado automático de `/v1/models`.
     - **Proveedores Cloud:** OpenAI, Anthropic (Claude), Google Gemini, Groq, OpenRouter (API keys guardadas exclusivamente en Windows Credential Manager vía `keyring`).
   - Configuración por perfil de parámetros avanzados: `temperature`, `max_tokens`, `context_window` estimado y `timeout`.
2. **Modos de consulta:**
   - **Chat sobre la sesión actual:** Envía la transcripción completa (con contador estimado de tokens y aviso si supera la ventana de contexto del modelo, activando automáticamente chunking/RAG si excede el límite).
   - **Chat Global / Multisesión (RAG Híbrido):** Filtrar por carpeta, etiquetas o rango de fechas y consultar sobre decenas de transcripciones. Recuperación híbrida combinando **FTS5 + `sqlite-vec`** (Reciprocal Rank Fusion).
   - **Citas interactivas:** Instruir al LLM para citar referencias `[Sesión | HH:MM:SS]` que la UI renderiza como enlaces clickables para saltar al punto exacto de la transcripción (y del audio si existe).
3. **Configuración de Embeddings (para RAG):**
   - Seleccionable: vía endpoint Ollama/OpenAI-compatible (ej. `bge-m3`, `nomic-embed-text`, `text-embedding-3-small`) o modelo ONNX multilingüe local embebido (`multilingual-e5-small`) para funcionar 100% offline sin siquiera tener Ollama encendido.
   - Re-indexación en segundo plano con indicador de progreso.
4. **Plantillas de Prompts (Acciones de 1 clic):**
   - Incluidas de serie (editables) + creación de plantillas ilimitadas:
     - *Acta de reunión ejecutiva* (Resumen, Decisiones tomadas, Action Items con responsable/plazo, Riesgos/Bloqueos).
     - *Resumen ejecutivo en bullets*.
     - *Extracción de tareas* (formato Markdown / JSON).
     - *Puntos abiertos y preguntas sin responder*.
     - *Limpiar y estructurar notas de dictado*.
   - Cada plantilla permite asignar un perfil de IA preferido y guardar su resultado como pestaña/documento asociado a la sesión.

### Módulo 6: Interfaz de Usuario e Integración con Windows 11
- **Diseño limpio y productivo:** Tema claro/oscuro sincronizado con Windows 11. Diseño de 3 paneles colapsables: Biblioteca/Carpetas (izquierda), Transcripción + Audio/Notas (centro), Panel de IA/Resúmenes (derecha).
- **System Tray:** Minimizar a la bandeja del sistema con menú rápido (Iniciar/Detener grabación, Abrir ventana, Salir) e icono con punto rojo cuando la captura está activa.
- **Modo Mini-Ventana Flotante (Overlay):** Ventana compacta opcional *always-on-top* que muestra subtítulos en vivo de las últimas 2-3 líneas, botón de pausa y botón de "Marcador rápido" durante una videollamada.
- **Atajos globales configurables:** Iniciar/Detener grabación, Pausar/Reanudar, Silenciar micrófono, Insertar marcador de tiempo.
- **Transparencia y RGPD:** Indicador visual claro de estado "Transcribiendo" y aviso opcional configurable al iniciar una captura de reunión recordando informar a los participantes.

---

## 5. Requisitos Técnicos y Concurrencia

- **Aislamiento de hilos:**
  - *Hilo Audio Capture (OS thread, prioridad alta):* Solo captura WASAPI y envía bloques PCM por `crossbeam-channel`. Nunca ejecuta E/S de disco ni inferencia.
  - *Hilo Audio Prep + VAD (OS thread):* Remuestrea con `rubato`, ejecuta Silero VAD, envía niveles VU a la UI (limitados a ~20 Hz) y encola fragmentos de voz hacia el motor STT.
  - *Hilo STT Inference (OS thread):* Ejecuta `whisper-rs` o `sherpa-onnx` y emite eventos IPC (`transcript:partial`, `transcript:final`) hacia Tauri.
  - *Runtime Tokio:* Descargas de modelos, llamadas HTTP/streaming a LLMs, consultas SQLite (vía `spawn_blocking`) y comandos Tauri.
- **Manejo de errores:** Prohibido usar `.unwrap()` o `.expect()` en rutas de producción. Usar `thiserror` para errores tipados de dominio propagados limpiamente al frontend con mensajes accionables en español.
- **Gestión de memoria:** Liberar o descargar el modelo STT automáticamente cuando el usuario cambia de modelo o tras un periodo de inactividad configurable.

---

## 6. Plan de Desarrollo Incremental y Puertas de Verificación

El desarrollo DEBE ejecutarse fase por fase. **No avanzar a la siguiente fase hasta que los criterios de verificación de la fase actual pasen completamente.**

### Fase 0: Scaffolding y Diagnóstico Base
- Inicializar proyecto Tauri 2 + Rust + React + TypeScript + Tailwind + SQLite (`rusqlite`).
- Implementar detección de hardware (`hardware.rs`) y pantalla inicial de estado.
- **Verificación:** `cargo check`, `cargo clippy`, `npm run build` y `cargo tauri dev` arrancan sin errores en Windows 11.

### Fase 1: Pipeline de Audio y Captura Dual (WASAPI)
- Implementar enumeración de dispositivos, captura de micrófono + loopback del sistema, **Process Loopback** (Windows 11), `IMMNotificationClient` (hot-swap) y remuestreo a 16 kHz mono (`rubato`).
- Añadir comando de prueba que graba 5 segundos de cada canal en archivos WAV separados (`mic_test.wav` y `loopback_test.wav`).
- **Verificación:** Test unitario del resampler (48 kHz estéreo -> 16 kHz mono sin clipping) + verificación real de ambos canales capturados y recuperación tras desconectar/cambiar dispositivo.

### Fase 2: VAD + Gestor de Modelos + Transcripción Offline (WAV -> Texto)
- Integrar catálogo de modelos, gestor de descargas con progreso/SHA256 y detección de modelos locales.
- Implementar `SttEngine` con `whisper-rs` y `Silero VAD`.
- **Verificación:** Test automatizado en Rust que transcribe un archivo `.wav` en español y devuelve segmentos con timestamps coherentes.

### Fase 3: Transcripción en Tiempo Real + Segundo Motor (`sherpa-onnx`)
- Conectar `Audio -> VAD -> STT -> Eventos Tauri` con resultados provisionales y confirmados en vivo.
- Integrar segundo backend `sherpa-onnx` (soporte Parakeet TDT 0.6B v3 y opción de diarización) seleccionable desde ajustes.
- Implementar importación de archivos multimedia externos.
- **Verificación:** Reproducir audio en español en el PC mientras se habla por micrófono; la UI muestra segmentos separados (`Yo` / `Interlocutores`) en tiempo real con latencia < 2 segundos y sin bloquear la interfaz.

### Fase 4: Persistencia SQLite, Organización, Edición y Exportación
- Implementar migraciones SQLite + FTS5 + `sqlite-vec`.
- UI completa de biblioteca: carpetas, etiquetas, edición de segmentos/hablantes, notas en vivo, reproductor sincronizado y exportación (MD, TXT, JSON, SRT, VTT).
- **Verificación:** Tests de integración CRUD + búsqueda FTS5 en < 50 ms sobre 10.000 segmentos sintéticos + exportación válida en todos los formatos.

### Fase 5: Motor de IA, Endpoints Flexibles y Plantillas
- Implementar `keyring` para API keys y gestor de perfiles (Ollama local/LAN con auto-listado de modelos, LM Studio, OpenAI, Anthropic, Gemini, Groq, OpenRouter, Custom).
- Implementar chat con *streaming* sobre la sesión activa y sistema de plantillas de prompts editables.
- **Verificación:** Pruebas contra un endpoint mock/local verificando streaming SSE, manejo de errores de red/autenticación y generación de acta estructurada.

### Fase 6: RAG Multisesión Híbrido
- Implementar pipeline de chunking + generación de embeddings (Ollama / OpenAI / ONNX local) almacenados en `sqlite-vec`.
- Implementar búsqueda híbrida (FTS5 + vectorial) y chat global con citas clickables `[Sesión | HH:MM:SS]`.
- **Verificación:** Test automatizado de recuperación semántica sobre múltiples sesiones de prueba verificando relevancia y navegación al timestamp.

### Fase 7: Pulido Windows 11 y Empaquetado
- Integrar System Tray, atajos globales, modo mini-ventana flotante (*overlay* de subtítulos) y políticas de retención de audio.
- Configurar empaquetado de instalador Windows (`.msi` / `.exe` NSIS) asegurando que las DLLs nativas necesarias (CUDA/Vulkan/ONNX Runtime según perfil de compilación) queden bien resueltas.
- **Verificación:** `cargo tauri build` genera un instalador funcional que se ejecuta en limpio sin dependencias externas instaladas.

---

## 7. Reglas de Operación para el Agente (Gemini)

1. **Sin código de relleno ni mocks silenciosos:** No dejes `TODO` críticos ni funciones vacías en las funcionalidades completadas de cada fase.
2. **Compilación y tests continuos:** Después de cada cambio relevante en Rust o TypeScript, ejecuta `cargo check` / `cargo test` y verifica tipos en frontend (`tsc --noEmit`).
3. **Interfaz en español:** Todos los textos visibles de la UI, plantillas por defecto y mensajes de error para el usuario deben estar en español claro y natural. El código, comentarios técnicos y nombres de símbolos deben escribirse en inglés.
4. **Decisiones de dependencias:** Antes de fijar versiones en `Cargo.toml`, verifica compatibilidad con Windows 11 MSVC (`x86_64-pc-windows-msvc`), Tauri 2 y compilación de `whisper-rs` / `ort` (documentando en un `BUILD_WINDOWS.md` cualquier prerrequisito puntual como LLVM/Clang, CMake o CUDA Toolkit si se compila con soporte GPU).
5. **Confirmación entre fases:** Al terminar cada fase, presenta un breve resumen de lo implementado, los comandos de prueba ejecutados con su resultado y pide confirmación o continúa según se te indique.
