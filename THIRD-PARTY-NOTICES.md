# Avisos de terceros

Transcriptor se distribuye bajo la licencia MIT (ver [LICENSE](LICENSE)). Usa los siguientes componentes de terceros. Cada uno conserva su propia licencia.

## Motores de inferencia (se descargan o se enlazan)

| Componente | Uso | Licencia |
|---|---|---|
| [whisper.cpp](https://github.com/ggml-org/whisper.cpp) / [whisper-rs](https://codeberg.org/tazz4843/whisper-rs) | Transcripción (Whisper) | MIT |
| whisper.cpp (build Vulkan) | Servidor de Whisper compilado por este proyecto (b5907, `GGML_VULKAN=ON`), publicado en la release `whisper-vulkan-b5907` junto a su licencia | MIT |
| [llama.cpp](https://github.com/ggml-org/llama.cpp) | Motor del asistente de IA local (`llama-server`, builds Vulkan, CUDA y CPU) | MIT |
| [sherpa-onnx](https://github.com/k2-fsa/sherpa-onnx) | Motor Sherpa-ONNX y diarización | Apache-2.0 |
| [ONNX Runtime](https://github.com/microsoft/onnxruntime) y DirectML | Inferencia ONNX (VAD y embeddings) | MIT |
| [Silero VAD](https://github.com/snakers4/silero-vad) | Detección de voz (modelo descargable) | MIT |

Los pesos de los modelos (Whisper, Qwen, Gemma, etc.) tienen las licencias de sus autores; se descargan desde sus repositorios oficiales y no se incluyen en el instalador.

## Bibliotecas de Rust (principales)

| Componente | Licencia |
|---|---|
| [Tauri](https://tauri.app/) | MIT / Apache-2.0 |
| [SQLite (rusqlite, libsqlite3-sys)](https://github.com/rusqlite/rusqlite) | MIT (SQLite es de dominio público) |
| [sqlite-vec](https://github.com/asg017/sqlite-vec) | MIT / Apache-2.0 |
| [Symphonia](https://github.com/pdeljanov/Symphonia) (decodificación de audio) | MPL-2.0 (sin modificar) |
| [LAME](https://lame.sourceforge.io/) vía [mp3lame-encoder](https://github.com/DoumanAsh/mp3lame-encoder) (codificación MP3) | LGPL-3.0 (enlazada dinámicamente, sin modificar) |
| [libopus](https://opus-codec.org/) vía [opus](https://github.com/SpaceManiac/opus-rs) | BSD-3-Clause |
| [flacenc](https://github.com/yotarok/flacenc-rs), [claxon](https://github.com/ruuda/claxon), [hound](https://github.com/ruuda/hound) | Apache-2.0 |
| [ogg](https://github.com/RustAudio/ogg) | BSD-3-Clause |
| [ort](https://github.com/pykeio/ort), [tokenizers](https://github.com/huggingface/tokenizers) | MIT o Apache-2.0 |
| [reqwest](https://github.com/seanmonstar/reqwest), [serde](https://serde.rs/), [tokio](https://tokio.rs/), [chrono](https://github.com/chronotope/chrono) y demás | MIT y/o Apache-2.0 |

## Interfaz (npm)

React, Vite, Tailwind CSS, Zustand, react-markdown, remark-gfm, lucide-react y los paquetes `@tauri-apps/*`: todos MIT.

## Notas sobre las licencias copyleft

- **MPL-2.0 (Symphonia):** se usa tal cual, sin modificar sus archivos. Los cambios a sus archivos, si los hubiera, tendrían que publicarse bajo MPL-2.0.
- **LGPL-3.0 (LAME):** la biblioteca se enlaza dinámicamente y no se modifica. Quien quiera reemplazarla puede hacerlo.

Si detectas algún aviso que falte, abre un issue o un pull request.
