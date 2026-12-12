# Guía de Compilación en Windows 11 (`x86_64-pc-windows-msvc`)

Este documento detalla los prerrequisitos del entorno y los comandos para compilar, probar y ejecutar **Transcriptor** de forma nativa en Windows 11.

## 1. Prerrequisitos Base (Fases 0 y 1)

1. **Visual Studio 2022** (Community, Professional o Enterprise) con la carga de trabajo:
   - *Desarrollo para el escritorio con C++* (MSVC v143 x64/x86 build tools)
   - *Windows 10/11 SDK* (`10.0.22000.0` o superior)
2. **Rust Toolchain (`x86_64-pc-windows-msvc`)**:
   - Instalar vía [`rustup`](https://rustup.rs/) con el host `x86_64-pc-windows-msvc` y perfil `default` (incluye `cargo`, `rustc`, `clippy` y `rustfmt`).
3. **Node.js 22+ y npm 10+**:
   - Necesario para Vite, TypeScript y `@tauri-apps/cli`.
4. **Microsoft Edge WebView2 Runtime**:
   - Viene preinstalado en Windows 11.

### Nota sobre PowerShell 5.1 (`ExecutionPolicy`)
Si la política de ejecución de PowerShell está restringida (`Restricted`), `npm` o `npx` pueden fallar al invocar `npm.ps1` / `npx.ps1`. En ese caso, utiliza siempre **`npm.cmd`** y **`npx.cmd`**:

```powershell
npm.cmd install
npm.cmd run build
npx.cmd tsc --noEmit
```

Y si `cargo` no figura aún en el `PATH` de la sesión actual de terminal:

```powershell
$env:PATH = "$env:USERPROFILE\.cargo\bin;$env:PATH"
```

## 2. Prerrequisitos Adicionales para Fases 2+ (Motores STT y Aceleración GPU)

Cuando se integren `whisper-rs`, `ort` (ONNX Runtime) y `sherpa-onnx`:

1. **CMake 3.26+** en el `PATH` (requerido para compilar `whisper.cpp` con MSVC).
2. **LLVM / Clang (`libclang.dll`)**:
   - Requerido por `bindgen` para generar bindings nativos de Windows MSVC (`whisper-rs-sys` / `sherpa-onnx-sys`).
   - Instalar mediante `winget install --id LLVM.LLVM -e` (en `C:\Program Files\LLVM\bin`) o extraer el MSI oficial en espacio de usuario (`%LOCALAPPDATA%\LLVM`), y configurar la variable `LIBCLANG_PATH` apuntando a la carpeta `bin` que contiene `libclang.dll`.
3. **ONNX Runtime (`ort`) y `sherpa-onnx`:**
   - `ort` usa carga dinámica (`load-dynamic`, `api-31`) para evitar acoplamiento con la versión de `msvcprt.lib`.
   - Requiere `onnxruntime.dll` (v1.31.0 x64) en `src-tauri/runtime/onnxruntime.dll`, en `%LOCALAPPDATA%\com.transcriptor.app\runtime\onnxruntime.dll`, junto al ejecutable o en `ORT_DYLIB_PATH`.
   - `sherpa-onnx` (`2.0.4`, feature `shared`) descarga sus binarios precompilados y enlaza contra `sherpa-onnx-c-api.dll` (copiada automáticamente en `target/<profile>/` y respaldada en `src-tauri/runtime/`).
4. **Base de datos vectorial (`sqlite-vec`) y reproducción local (`protocol-asset`):**
   - `sqlite-vec` (`0.1`) se compila estáticamente desde C mediante el compilador MSVC (`cl.exe`) y el crate `cc`, y se registra automáticamente vía `sqlite3_auto_extension` (`sqlite3_vec_init`) sobre `rusqlite` `bundled`.
   - `tauri` habilita la feature `protocol-asset` con alcance `$APPLOCALDATA/audio/**` en `tauri.conf.json` para reproducir en WebView2 los WAV grabados por sesión.
5. **Credenciales, streaming IA (`keyring` + `eventsource-stream`) y embeddings locales (`tokenizers`):**
   - `keyring` (`3`, feature `windows-native`) almacena de forma cifrada las API keys de perfiles IA en el Administrador de credenciales de Windows; nunca se persisten en SQLite ni en JSON.
   - `reqwest` (`stream` + `native-tls`) + `eventsource-stream` consumen SSE en tiempo real para Ollama, OpenAI, Anthropic, Gemini y endpoints compatibles.
   - `tokenizers` (`0.21`, feature `fancy-regex` en Rust puro) junto a `ort` permiten inferencia local 100% offline con `multilingual-e5-small` ONNX (384 dimensiones) sin dependencias C de Oniguruma.
6. **Aceleración GPU (Opcional según backend de compilación):**
   - **CUDA (NVIDIA):** Instalar [NVIDIA CUDA Toolkit](https://developer.nvidia.com/cuda-downloads) (12.x) y compilar con `--features whisper-cuda`.
   - **Vulkan (NVIDIA / AMD / Intel):** Instalar [LunarG Vulkan SDK](https://vulkan.lunarg.com/) y compilar con `--features whisper-vulkan`.

## 3. Comandos Principales

### Instalación de dependencias frontend
```powershell
npm.cmd install
```

### Verificación de tipos y compilación frontend
```powershell
npx.cmd tsc --noEmit
npm.cmd run build
```

### Verificación, lint y tests del backend Rust
```powershell
cd src-tauri
cargo check
cargo clippy --all-targets -- -D warnings
cargo test
```

### Ejecución en modo desarrollo (Tauri 2 + Vite)
```powershell
npm.cmd run tauri dev
```

### Vista previa solo de la interfaz (sin backend nativo)
`npm.cmd run dev` y abrir `http://localhost:1420` en un navegador. Fuera de Tauri se instala automáticamente un backend simulado (`src/dev/mockBackend.ts`) con sesiones, modelos y perfiles de ejemplo. Útil para iterar el diseño; no sustituye a probar en `tauri dev`.

### Empaquetado de instalador Windows (`.exe` NSIS y `.msi`)
```powershell
npm.cmd run tauri build
```
Las 5 DLLs nativas necesarias (`onnxruntime.dll` v1.31.0, `onnxruntime_providers_shared.dll`, `sherpa-onnx-c-api.dll`, `sherpa-onnx-cxx-api.dll`, `DirectML.dll`) ubicadas en `src-tauri/runtime/` se empaquetan vía `bundle.resources` junto a `transcriptor.exe`, generando instaladores autónomos en `src-tauri/target/release/bundle/nsis/` y `src-tauri/target/release/bundle/msi/`.
