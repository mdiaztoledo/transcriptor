# Transcriptor

Aplicación de escritorio para **Windows 11** que transcribe audio en tiempo real, **en tu propio equipo**, y te deja organizar las grabaciones y consultarlas con una IA. Ningún audio ni texto sale del ordenador salvo que tú configures un proveedor de IA externo.

Hecha con Tauri 2 (Rust) y React + TypeScript. Interfaz en español.

## Licencia

MIT, ver [LICENSE](LICENSE). Los componentes de terceros y sus licencias están en [THIRD-PARTY-NOTICES.md](THIRD-PARTY-NOTICES.md).

## Qué hace

- **Transcripción en directo** de tu micrófono, de todo el sonido del sistema o de una aplicación concreta (Teams, Zoom, Meet, el navegador…), con distinción entre «tú» y «los demás». Motores Whisper y Sherpa-ONNX, con detección de voz Silero.
- **Aceleración por GPU NVIDIA (CUDA)** para Whisper: con large-v3-turbo en una RTX 3090 la transcripción va en tiempo real sin carga apreciable de CPU. Sin NVIDIA usa el procesador.
- **El audio es lo primero**: puedes parar la transcripción sin parar la grabación, cambiar de modelo o de idioma y reanudar. Los tramos sin transcribir quedan marcados (la sesión aparece como «Incompleta») y se completan después desde el audio guardado.
- **Audio ligero**: las grabaciones se guardan en **Opus** (≈16 MB por cada 90 min) por defecto; también MP3, FLAC o WAV. Conversión de grabaciones antiguas y mantenimiento de la carpeta de audio (archivos sin optimizar, huérfanos, grandes o antiguos).
- **Importar audio y vídeo de otros programas**, varios a la vez: MP3, M4A/AAC, Opus, Vorbis, FLAC, WAV, AIFF, MP4, MKV, WebM…
- **Biblioteca**: carpetas, etiquetas, favoritas, archivo y papelera, búsqueda de texto completo (transcripciones y documentos), notas con marca de tiempo, edición de fragmentos y hablantes, exportación a TXT, Markdown, SRT, VTT y JSON.
- **Asistente de IA**: actas, resúmenes, tareas, traducción de sesiones y preguntas sobre una o varias reuniones. Usa Ollama, LM Studio, cualquier API compatible con OpenAI, Anthropic o Gemini, o un **modelo local integrado** (llama.cpp) descargable desde el catálogo o desde Hugging Face. Las claves de API se guardan en el Administrador de credenciales de Windows.

## Instalación

Descarga el instalador desde la sección **[Releases](../../releases)**:

- `Transcriptor_x.y.z_x64-setup.exe` (instalador recomendado)
- `Transcriptor_x.y.z_x64_es-ES.msi`

Los modelos no vienen incluidos: la primera vez, abre **Modelos** y descarga la detección de voz (Silero VAD) y al menos un modelo de transcripción. Para empezar, *Whisper Small* va bien en cualquier equipo y *large-v3-turbo* es lo mejor con una gráfica NVIDIA.

### Aceleración por gráfica

La sección **Modelos** marca como «Recomendado» el motor adecuado para tu equipo. En **Ajustes → General → Aceleración por gráfica** puedes forzar el uso del procesador.

| | Transcripción (Whisper) | Asistente de IA local |
|---|---|---|
| **NVIDIA** | «Aceleración NVIDIA (CUDA) para Whisper» (≈735 MB) | «Motor de IA local · CUDA» (≈770 MB) o Vulkan |
| **AMD / Intel** | Procesador | «Motor de IA local · Vulkan» (≈39 MB) |
| **Sin gráfica** | Procesador (un hilo por núcleo físico) | «Motor de IA local · solo procesador» (≈26 MB) |

Medido en una RTX 3090 con un Ryzen 9 5900X (12 núcleos): Whisper large-v3-turbo tarda 0,9 s en GPU frente a 7,7 s en CPU por cada 10 s de audio. El asistente con Qwen 3.5 9B genera unos 129 tokens/s con CUDA, 109 con Vulkan y 8 en CPU. Los motores incluyen sus librerías: no hay que instalar CUDA ni nada más, solo un driver de la gráfica reciente.

## Compilar desde el código

Requisitos: Windows 11, Visual Studio 2022 con «Desarrollo para el escritorio con C++», Rust (`x86_64-pc-windows-msvc`), Node.js 22+, CMake 3.26+ y LLVM (`LIBCLANG_PATH`). Detalles en [BUILD_WINDOWS.md](BUILD_WINDOWS.md).

```powershell
npm install
npm run tauri dev      # desarrollo
npm run tauri build    # instaladores en src-tauri\target\release\bundle
```

**Librerías nativas (`src-tauri/runtime/`)**: el instalador empaqueta cinco DLL que no están en este repositorio por su tamaño: `onnxruntime.dll`, `onnxruntime_providers_shared.dll`, `DirectML.dll`, `sherpa-onnx-c-api.dll` y `sherpa-onnx-cxx-api.dll`. Las de sherpa-onnx las descarga la propia compilación en `src-tauri/target/sherpa-onnx-prebuilt`; `onnxruntime.dll` (versión 1.31.0) y `DirectML.dll` son redistribuibles oficiales de Microsoft (ONNX Runtime con DirectML): descárgalas de su distribución oficial. Copia las cinco a `src-tauri/runtime/` antes de `npm run tauri build`.

Comprobaciones del código:

```powershell
cd src-tauri
cargo clippy --all-targets -- -D warnings
cargo test -- --test-threads=1
cd ..
npx tsc --noEmit
```

Algunos tests necesitan los modelos *Whisper tiny* y *Silero VAD* descargados desde la propia aplicación.

Para ver solo la interfaz en el navegador, sin el backend nativo: `npm run dev` y abrir `http://localhost:1420` (usa datos de ejemplo).

## Estructura

- `src/`: interfaz React (vistas, almacenes Zustand, puente con Tauri).
- `src-tauri/src/`: backend Rust: captura de audio WASAPI, VAD, motores de transcripción, códecs de audio, base de datos SQLite (FTS5 + sqlite-vec), proveedores de IA y modelo local.
- `CHANGELOG.md`: historial de cambios por versión.
- `THIRD-PARTY-NOTICES.md`: licencias de las dependencias.

## Privacidad

Todo se procesa y se guarda en tu equipo (`%LOCALAPPDATA%\com.transcriptor.app`, movible desde Ajustes). Graba solo con el consentimiento de los participantes: la aplicación muestra un recordatorio antes de empezar.
