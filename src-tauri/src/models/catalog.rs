use std::collections::HashMap;
use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};

use crate::error::AppError;
use crate::models::downloader::compute_file_sha256;
use crate::models::{
    CustomModelRecord, DownloadState, ModelCatalogEntry, ModelEngine, ModelStatusItem,
};
use crate::stt::hardware::{evaluate_model_for_hardware, HardwareReport, ModelCompatibility};
use crate::stt::whisper_server::WhisperBackend;

pub const SILERO_VAD_MODEL_ID: &str = "silero-vad-v5";
pub const PARAKEET_TDT_V3_MODEL_ID: &str = "parakeet-tdt-0.6b-v3";
pub const DIARIZATION_SEGMENTATION_ID: &str = "diarization-pyannote-3-0";
pub const DIARIZATION_EMBEDDING_ID: &str = "diarization-3dspeaker";
pub const EMBEDDING_E5_SMALL_MODEL_ID: &str = "multilingual-e5-small";

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ModelRegistry {
    pub verified_hashes: HashMap<String, String>,
    pub custom_models: Vec<CustomModelRecord>,
    /// GGUF models added from the Hugging Face search. They behave like catalog
    /// entries (download, pause, verify, delete) but are user-chosen.
    #[serde(default)]
    pub hub_models: Vec<ModelCatalogEntry>,
}

impl ModelRegistry {
    pub fn load(path: &Path) -> Result<Self, AppError> {
        if !path.exists() {
            return Ok(Self::default());
        }
        let raw = std::fs::read_to_string(path)?;
        let parsed = serde_json::from_str(&raw).map_err(|err| {
            AppError::Model(format!(
                "No se pudo leer el registro local de modelos ({err})."
            ))
        })?;
        Ok(parsed)
    }

    pub fn save(&self, path: &Path) -> Result<(), AppError> {
        if let Some(parent) = path.parent() {
            std::fs::create_dir_all(parent)?;
        }
        let json = serde_json::to_string_pretty(self).map_err(|err| {
            AppError::Model(format!(
                "No se pudo serializar el registro de modelos ({err})."
            ))
        })?;
        let tmp_path = path.with_extension("json.tmp");
        std::fs::write(&tmp_path, json)?;
        std::fs::rename(&tmp_path, path)?;
        Ok(())
    }
}

pub fn curated_catalog() -> Vec<ModelCatalogEntry> {
    vec![
        ModelCatalogEntry {
            id: SILERO_VAD_MODEL_ID.to_string(),
            name: "Silero VAD v5 (Detección de voz)".to_string(),
            engine: ModelEngine::SileroVad,
            filename: "silero_vad.onnx".to_string(),
            url: "https://github.com/snakers4/silero-vad/raw/v5.1.2/src/silero_vad/data/silero_vad.onnx".to_string(),
            size_bytes: 2_327_524,
            sha256: None,
            languages: vec!["multilingual".to_string()],
            estimated_vram_mb: 0,
            estimated_ram_mb: 32,
            spanish_quality: "Necesario para segmentar voz".to_string(),
            relative_speed: "Tiempo real (< 1 ms/frame)".to_string(),
            description: "Modelo ONNX ligero para detectar actividad de voz y recortar silencios antes de transcribir.".to_string(),
        },
        ModelCatalogEntry {
            id: "whisper-tiny".to_string(),
            name: "Whisper Tiny (Pruebas rápidas)".to_string(),
            engine: ModelEngine::WhisperCpp,
            filename: "ggml-tiny.bin".to_string(),
            url: "https://huggingface.co/ggerganov/whisper.cpp/resolve/main/ggml-tiny.bin".to_string(),
            size_bytes: 77_691_713,
            sha256: None,
            languages: vec!["es".to_string(), "en".to_string(), "multilingual".to_string()],
            estimated_vram_mb: 390,
            estimated_ram_mb: 500,
            spanish_quality: "Básica (ideal para pruebas y equipos muy ligeros)".to_string(),
            relative_speed: "Muy rápida (~10x)".to_string(),
            description: "Modelo compacto multilingüe de arranque instantáneo para verificar flujo completo o dictado rápido.".to_string(),
        },
        ModelCatalogEntry {
            id: "whisper-small".to_string(),
            name: "Whisper Small".to_string(),
            engine: ModelEngine::WhisperCpp,
            filename: "ggml-small.bin".to_string(),
            url: "https://huggingface.co/ggerganov/whisper.cpp/resolve/main/ggml-small.bin".to_string(),
            size_bytes: 487_601_967,
            sha256: None,
            languages: vec!["es".to_string(), "en".to_string(), "multilingual".to_string()],
            estimated_vram_mb: 900,
            estimated_ram_mb: 1_200,
            spanish_quality: "Buena (equilibrado en CPU/GPU)".to_string(),
            relative_speed: "Rápida (~4x)".to_string(),
            description: "Buen equilibrio entre velocidad y comprensión del español en portátiles o sin GPU dedicada.".to_string(),
        },
        ModelCatalogEntry {
            id: "whisper-large-v3-turbo-q5".to_string(),
            name: "Whisper Large-v3 Turbo (Q5_0)".to_string(),
            engine: ModelEngine::WhisperCpp,
            filename: "ggml-large-v3-turbo-q5_0.bin".to_string(),
            url: "https://huggingface.co/ggerganov/whisper.cpp/resolve/main/ggml-large-v3-turbo-q5_0.bin".to_string(),
            size_bytes: 574_041_195,
            sha256: None,
            languages: vec!["es".to_string(), "en".to_string(), "multilingual".to_string()],
            estimated_vram_mb: 1_200,
            estimated_ram_mb: 1_600,
            spanish_quality: "Excelente en español (recomendado)".to_string(),
            relative_speed: "Muy rápida (~6x)".to_string(),
            description: "Variante cuantizada Q5_0 de Large-v3 Turbo: máxima velocidad con calidad sobresaliente en español.".to_string(),
        },
        ModelCatalogEntry {
            id: "whisper-medium".to_string(),
            name: "Whisper Medium".to_string(),
            engine: ModelEngine::WhisperCpp,
            filename: "ggml-medium.bin".to_string(),
            url: "https://huggingface.co/ggerganov/whisper.cpp/resolve/main/ggml-medium.bin".to_string(),
            size_bytes: 1_533_774_781,
            sha256: None,
            languages: vec!["es".to_string(), "en".to_string(), "multilingual".to_string()],
            estimated_vram_mb: 2_000,
            estimated_ram_mb: 2_400,
            spanish_quality: "Muy alta".to_string(),
            relative_speed: "Media (~2x)".to_string(),
            description: "Modelo sólido de gama media para reuniones técnicas con acentos variados en español.".to_string(),
        },
        ModelCatalogEntry {
            id: "whisper-large-v3-q5".to_string(),
            name: "Whisper Large-v3 (Q5_0)".to_string(),
            engine: ModelEngine::WhisperCpp,
            filename: "ggml-large-v3-q5_0.bin".to_string(),
            url: "https://huggingface.co/ggerganov/whisper.cpp/resolve/main/ggml-large-v3-q5_0.bin".to_string(),
            size_bytes: 1_081_140_203,
            sha256: None,
            languages: vec!["es".to_string(), "en".to_string(), "multilingual".to_string()],
            estimated_vram_mb: 1_800,
            estimated_ram_mb: 2_200,
            spanish_quality: "Máxima precisión en español".to_string(),
            relative_speed: "Media-rápida".to_string(),
            description: "Cuantización Q5_0 del modelo Large-v3 completo, ideal para vocabulario complejo y máxima fidelidad.".to_string(),
        },
        ModelCatalogEntry {
            id: "whisper-large-v3-turbo".to_string(),
            name: "Whisper Large-v3 Turbo (FP16)".to_string(),
            engine: ModelEngine::WhisperCpp,
            filename: "ggml-large-v3-turbo.bin".to_string(),
            url: "https://huggingface.co/ggerganov/whisper.cpp/resolve/main/ggml-large-v3-turbo.bin".to_string(),
            size_bytes: 1_624_555_275,
            sha256: None,
            languages: vec!["es".to_string(), "en".to_string(), "multilingual".to_string()],
            estimated_vram_mb: 2_200,
            estimated_ram_mb: 2_600,
            spanish_quality: "Excelente (sin cuantización)".to_string(),
            relative_speed: "Rápida en GPU".to_string(),
            description: "Versión completa sin cuantizar de Large-v3 Turbo para equipos con GPU dedicada.".to_string(),
        },
        ModelCatalogEntry {
            id: PARAKEET_TDT_V3_MODEL_ID.to_string(),
            name: "NVIDIA Parakeet TDT 0.6B v3 (INT8)".to_string(),
            engine: ModelEngine::SherpaOnnx,
            filename: "sherpa-onnx-nemo-parakeet-tdt-0.6b-v3-int8".to_string(),
            url: "https://github.com/k2-fsa/sherpa-onnx/releases/download/asr-models/sherpa-onnx-nemo-parakeet-tdt-0.6b-v3-int8.tar.bz2".to_string(),
            size_bytes: 487_211_443,
            sha256: None,
            languages: vec!["es".to_string(), "en".to_string(), "multilingual".to_string()],
            estimated_vram_mb: 1_400,
            estimated_ram_mb: 1_800,
            spanish_quality: "Muy alta en español (ultrarrápido en CPU)".to_string(),
            relative_speed: "Ultrarrápida (~12x en CPU)".to_string(),
            description: "Modelo NeMo Parakeet TDT v3 cuantizado INT8 vía Sherpa-ONNX: excelente precisión multilingüe y bajísima latencia incluso sin GPU.".to_string(),
        },
        ModelCatalogEntry {
            id: DIARIZATION_SEGMENTATION_ID.to_string(),
            name: "Pyannote Segmentation 3.0 (Diarización)".to_string(),
            engine: ModelEngine::SherpaOnnx,
            filename: "sherpa-onnx-pyannote-segmentation-3-0".to_string(),
            url: "https://github.com/k2-fsa/sherpa-onnx/releases/download/speaker-segmentation-models/sherpa-onnx-pyannote-segmentation-3-0.tar.bz2".to_string(),
            size_bytes: 6_958_444,
            sha256: None,
            languages: vec!["multilingual".to_string()],
            estimated_vram_mb: 0,
            estimated_ram_mb: 120,
            spanish_quality: "Segmentación de múltiples hablantes".to_string(),
            relative_speed: "Muy rápida".to_string(),
            description: "Modelo de segmentación de turnos de palabra necesario para distinguir Hablante 1, Hablante 2, etc. en el audio del sistema.".to_string(),
        },
        ModelCatalogEntry {
            id: DIARIZATION_EMBEDDING_ID.to_string(),
            name: "3D-Speaker ERes2Net (Embeddings de hablante)".to_string(),
            engine: ModelEngine::SherpaOnnx,
            filename: "3dspeaker_speech_eres2net_base_sv_zh-cn_3dspeaker_16k.onnx".to_string(),
            url: "https://github.com/k2-fsa/sherpa-onnx/releases/download/speaker-recongition-models/3dspeaker_speech_eres2net_base_sv_zh-cn_3dspeaker_16k.onnx".to_string(),
            size_bytes: 39_593_762,
            sha256: None,
            languages: vec!["multilingual".to_string()],
            estimated_vram_mb: 0,
            estimated_ram_mb: 180,
            spanish_quality: "Identificación de voces (diarización)".to_string(),
            relative_speed: "Muy rápida".to_string(),
            description: "Extractor de huellas vocales utilizado junto a Pyannote Segmentation para agrupar intervenciones por hablante.".to_string(),
        },
        ModelCatalogEntry {
            id: EMBEDDING_E5_SMALL_MODEL_ID.to_string(),
            name: "Multilingual-E5-Small (Embeddings RAG offline)".to_string(),
            engine: ModelEngine::OnnxEmbedding,
            filename: "multilingual-e5-small/model_quantized.onnx".to_string(),
            url: "https://huggingface.co/Xenova/multilingual-e5-small/resolve/main/onnx/model_quantized.onnx".to_string(),
            size_bytes: 118_000_000,
            sha256: None,
            languages: vec!["es".to_string(), "en".to_string(), "multilingual".to_string()],
            estimated_vram_mb: 0,
            estimated_ram_mb: 260,
            spanish_quality: "Embeddings semánticos multilingües (384D)".to_string(),
            relative_speed: "Muy rápida en CPU (INT8)".to_string(),
            description: "Modelo ONNX cuantizado para búsqueda semántica y RAG multisesión 100% offline sin depender de Ollama.".to_string(),
        },
        llama_runtime_entry(LlamaBackend::Vulkan),
        llama_runtime_entry(LlamaBackend::Cuda),
        llama_runtime_entry(LlamaBackend::Cpu),
        whisper_runtime_entry(WhisperBackend::Cuda),
        whisper_runtime_entry(WhisperBackend::Vulkan),
        llm_entry(
            "llm-qwen3.5-0.8b",
            "Qwen 3.5 0.8B",
            "unsloth/Qwen3.5-0.8B-GGUF",
            "Qwen3.5-0.8B-Q8_0.gguf",
            811843840,
            "0ad885ffd4bb022fc4f0d33a3308fa108ef8613159d3b3a67e23abca056b7a6c",
            1500,
            "Básica",
            "Instantánea",
            "El más pequeño. Para equipos muy justos de memoria; resúmenes cortos.",
        ),
        llm_entry(
            "llm-qwen3.5-2b",
            "Qwen 3.5 2B",
            "unsloth/Qwen3.5-2B-GGUF",
            "Qwen3.5-2B-Q4_K_M.gguf",
            1280835840,
            "aaf42c8b7c3cab2bf3d69c355048d4a0ee9973d48f16c731c0520ee914699223",
            2400,
            "Aceptable",
            "Muy rápida",
            "Ligero y rápido en cualquier portátil. Bien para resúmenes rápidos.",
        ),
        llm_entry(
            "llm-qwen3.5-4b",
            "Qwen 3.5 4B",
            "unsloth/Qwen3.5-4B-GGUF",
            "Qwen3.5-4B-Q4_K_M.gguf",
            2740937888,
            "00fe7986ff5f6b463e62455821146049db6f9313603938a70800d1fb69ef11a4",
            4200,
            "Buena",
            "Rápida",
            "Buen punto de partida: actas, tareas y traducción en equipos con 16 GB.",
        ),
        llm_entry(
            "llm-gemma4-e4b",
            "Gemma 4 E4B",
            "unsloth/gemma-4-E4B-it-GGUF",
            "gemma-4-E4B-it-Q4_K_M.gguf",
            4977171584,
            "85a896a047553e842f25297ee5b031d64ff30147d9c4af17b1e4b394cd1fab87",
            6500,
            "Muy buena",
            "Rápida",
            "Redacta con mucha naturalidad en español. Optimizado para portátiles.",
        ),
        llm_entry(
            "llm-qwen3.5-9b",
            "Qwen 3.5 9B",
            "unsloth/Qwen3.5-9B-GGUF",
            "Qwen3.5-9B-Q4_K_M.gguf",
            5680522464,
            "03b74727a860a56338e042c4420bb3f04b2fec5734175f4cb9fa853daf52b7e8",
            7500,
            "Muy buena",
            "Media",
            "Más preciso con reuniones largas y técnicas. Ideal con gráfica de 8 GB.",
        ),
        llm_entry(
            "llm-gemma4-12b",
            "Gemma 4 12B",
            "unsloth/gemma-4-12b-it-GGUF",
            "gemma-4-12b-it-Q4_K_M.gguf",
            7121861440,
            "0a270ec9fe6b34f4a0d33992b6135117b484ebc4766ab76b51d4ae8c457e4c42",
            9500,
            "Excelente",
            "Media",
            "Muy buena redacción y comprensión. Necesita 16 GB de RAM o gráfica de 12 GB.",
        ),
        llm_entry(
            "llm-gemma4-26b-a4b",
            "Gemma 4 26B-A4B (MoE)",
            "unsloth/gemma-4-26B-A4B-it-GGUF",
            "gemma-4-26B-A4B-it-UD-Q4_K_M.gguf",
            16947541728,
            "f2c28b3dc4776931ac6f879e11f203dec637ea0f14267a86ec8f6165f63f293f",
            19000,
            "Excelente",
            "Media",
            "Mezcla de expertos: calidad de modelo grande con velocidad de uno de 4B. Necesita 32 GB de RAM.",
        ),
        llm_entry(
            "llm-qwen3.8-27b",
            "Qwen 3.8 27B",
            "unsloth/Qwen3.8-27B-GGUF",
            "Qwen3.8-27B-UD-Q4_K_M.gguf",
            16564259744,
            "1bce504dfecd84153666928a41d8a66706f0158d3a317bc5196b72819d7dc529",
            19000,
            "Excelente",
            "Lenta sin gráfica",
            "La mejor calidad densa hasta 27B. Recomendado con gráfica de 24 GB.",
        ),
        llm_entry(
            "llm-qwen4-35b-a3b",
            "Qwen 4 35B-A3B (MoE)",
            "bartowski/Qwen4-35B-A3B-GGUF",
            "Qwen4-35B-A3B-IQ2_XS.gguf",
            23586042144,
            "557255ac4a25fdf2f5339a1257c7a5382f9b0f94ecd363c66c6f1b7ac2148bf2",
            26000,
            "Excelente",
            "Media",
            "El más capaz: activa solo 3B por palabra, así que va rápido pese a su tamaño. Cuantización ligera (IQ2) para caber en 32 GB de RAM.",
        ),
    ]
}

#[allow(clippy::too_many_arguments)]
fn llm_entry(
    id: &str,
    name: &str,
    repo: &str,
    file: &str,
    size_bytes: u64,
    sha256: &str,
    ram_mb: u64,
    quality: &str,
    speed: &str,
    description: &str,
) -> ModelCatalogEntry {
    ModelCatalogEntry {
        id: id.to_string(),
        name: name.to_string(),
        engine: ModelEngine::LlamaCpp,
        filename: format!("llm/{file}"),
        url: format!("https://huggingface.co/{repo}/resolve/main/{file}"),
        size_bytes,
        sha256: Some(sha256.to_string()),
        languages: vec!["es".to_string(), "en".to_string(), "multilingual".to_string()],
        estimated_vram_mb: ram_mb,
        estimated_ram_mb: ram_mb,
        spanish_quality: quality.to_string(),
        relative_speed: speed.to_string(),
        description: description.to_string(),
    }
}

/// llama.cpp release pinned by build number.
const LLAMA_BUILD: &str = "b13171";

/// Builds of llama-server for Windows. Vulkan runs on NVIDIA, AMD and Intel GPUs;
/// CUDA only on NVIDIA but is faster there; CPU needs no GPU driver at all.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum LlamaBackend {
    Vulkan,
    Cuda,
    Cpu,
}

impl LlamaBackend {
    pub fn id(self) -> &'static str {
        match self {
            Self::Vulkan => "llama-runtime",
            Self::Cuda => "llama-runtime-cuda",
            Self::Cpu => "llama-runtime-cpu",
        }
    }

    /// Release asset and its size and SHA-256 (taken from the GitHub release metadata).
    /// The CUDA build also needs the CUDA runtime DLLs of the same release, which are
    /// installed next to it (see `cuda_runtime_asset`).
    fn asset(self) -> (&'static str, u64, &'static str) {
        match self {
            Self::Vulkan => (
                "vulkan-x64",
                39_010_051,
                "71436f810fce3195ce5f90603184cc14da31f5401c60d1624ef8c723ff74a0cd",
            ),
            Self::Cuda => (
                "cuda-12.4-x64",
                377_856_069,
                "eeb76673d161f9711eccc069628d922ed2e21447f9204908a8b51c48bf07207b",
            ),
            Self::Cpu => (
                "cpu-x64",
                25_741_203,
                "5d91f747a77f5418ba825ec7f6b7a51c31fdbada720a51ad6ba3c3982525fbef",
            ),
        }
    }

    /// Each build lives in its own folder so several can be installed at once.
    /// Vulkan keeps the original folder name used by earlier versions.
    pub fn dir_name(self) -> &'static str {
        match self {
            Self::Vulkan => "llama.cpp",
            Self::Cuda => "llama.cpp-cuda",
            Self::Cpu => "llama.cpp-cpu",
        }
    }

    pub fn all() -> [Self; 3] {
        [Self::Cuda, Self::Vulkan, Self::Cpu]
    }

    pub fn from_id(id: &str) -> Option<Self> {
        Self::all().into_iter().find(|b| b.id() == id)
    }

    pub fn url(self) -> String {
        let (suffix, _, _) = self.asset();
        format!("https://github.com/ggml-org/llama.cpp/releases/download/{LLAMA_BUILD}/llama-{LLAMA_BUILD}-bin-win-{suffix}.zip")
    }
}

/// CUDA runtime DLLs (cudart, cublas) that the CUDA llama.cpp build needs.
pub const LLAMA_CUDART_ID: &str = "llama-cudart-cuda";
pub fn cuda_runtime_url() -> String {
    format!("https://github.com/ggml-org/llama.cpp/releases/download/{LLAMA_BUILD}/cudart-llama-bin-win-cuda-12.4-x64.zip")
}
pub const CUDA_RUNTIME_SHA256: &str = "8c79a9b226de4b3cacfd1f83d24f962d0773be79f1e7b75c6af4ded7e32ae1d6";
pub const CUDA_RUNTIME_SIZE: u64 = 391_443_627;

fn llama_runtime_entry(backend: LlamaBackend) -> ModelCatalogEntry {
    let (_, size, sha) = backend.asset();
    let (name, description) = match backend {
        LlamaBackend::Vulkan => (
            "Motor de IA local · Vulkan (NVIDIA, AMD, Intel)",
            "Usa la gráfica de cualquier fabricante. Recomendado si no tienes NVIDIA o no sabes cuál usar.",
        ),
        LlamaBackend::Cuda => (
            "Motor de IA local · CUDA (solo NVIDIA)",
            "Más rápido que Vulkan en tarjetas NVIDIA. Incluye las librerías CUDA (≈770 MB en total). Requiere un driver NVIDIA reciente.",
        ),
        LlamaBackend::Cpu => (
            "Motor de IA local · solo procesador",
            "Para equipos sin gráfica útil. Lento con modelos grandes, pero no necesita ningún controlador.",
        ),
    };
    ModelCatalogEntry {
        id: backend.id().to_string(),
        name: name.to_string(),
        engine: ModelEngine::LlamaRuntime,
        filename: backend.dir_name().to_string(),
        url: backend.url(),
        size_bytes: size,
        sha256: Some(sha.to_string()),
        languages: vec!["multilingual".to_string()],
        estimated_vram_mb: 0,
        estimated_ram_mb: 0,
        spanish_quality: "—".to_string(),
        relative_speed: "—".to_string(),
        description: description.to_string(),
    }
}

/// Download of the Whisper server build for a GPU backend.
/// CUDA: official whisper.cpp b5907 zip (bundles the CUDA runtime DLLs).
/// Vulkan: built by this project from the same whisper.cpp b5907 source with the
/// Vulkan SDK; its only system requirement is the `vulkan-1.dll` that every GPU
/// driver installs. Published as an asset of our own GitHub release (see README).
pub fn whisper_runtime_entry(backend: WhisperBackend) -> ModelCatalogEntry {
    let (name, url, size, sha, speed, description) = match backend {
        WhisperBackend::Cuda => (
            "Aceleración NVIDIA (CUDA) para Whisper",
            "https://github.com/ggml-org/whisper.cpp/releases/download/b5907/whisper-bin-win-cuda-12.4.0-x64.zip",
            735_571_214_u64,
            "34f872ce724ca1ff0a4afca481853e5ee74250f8cb22153e499f953562846039",
            "Varias veces más rápido en tarjetas NVIDIA",
            "Transcribe con la tarjeta NVIDIA (CUDA). Incluye las librerías necesarias: no hay que instalar nada más. Requiere un driver NVIDIA reciente.",
        ),
        WhisperBackend::Vulkan => (
            "Aceleración por gráfica (Vulkan) para Whisper",
            "https://github.com/mdiaztoledo/transcriptor/releases/download/whisper-vulkan-b5907/whisper-bin-win-vulkan-x64.zip",
            14_172_937_u64,
            "c43c9e6393aa39c083d51eadd4788cdd8264170a2a1f8cd83bd54a29744c4ac7",
            "Varias veces más rápido en tarjetas AMD, Intel o NVIDIA",
            "Transcribe con la tarjeta gráfica usando Vulkan: NVIDIA, AMD o Intel. Incluye todo lo necesario; solo requiere el driver de la gráfica, que ya trae Windows al día.",
        ),
    };
    ModelCatalogEntry {
        id: backend.id().to_string(),
        name: name.to_string(),
        engine: ModelEngine::WhisperRuntime,
        filename: backend.dir_name().to_string(),
        url: url.to_string(),
        size_bytes: size,
        sha256: Some(sha.to_string()),
        languages: vec!["multilingual".to_string()],
        estimated_vram_mb: 0,
        estimated_ram_mb: 0,
        spanish_quality: "—".to_string(),
        relative_speed: speed.to_string(),
        description: description.to_string(),
    }
}

/// For the installed-check: a runtime folder counts only once its server exe exists.
pub(crate) fn installed_marker(entry: &ModelCatalogEntry, models_dir: &Path) -> PathBuf {
    if entry.engine == ModelEngine::LlamaRuntime {
        let backend = LlamaBackend::from_id(&entry.id).unwrap_or(LlamaBackend::Vulkan);
        crate::ai::local_llm::server_exe_for(models_dir, backend)
    } else if entry.engine == ModelEngine::WhisperRuntime {
        let backend = WhisperBackend::from_id(&entry.id).unwrap_or(WhisperBackend::Cuda);
        crate::stt::whisper_server::server_exe(models_dir, backend)
    } else {
        models_dir.join(&entry.filename)
    }
}

pub fn find_catalog_entry(model_id: &str) -> Option<ModelCatalogEntry> {
    curated_catalog().into_iter().find(|e| e.id == model_id)
}

/// Curated catalog plus models added from Hugging Face.
pub fn find_any_entry(model_id: &str, registry_path: &Path) -> Option<ModelCatalogEntry> {
    find_catalog_entry(model_id).or_else(|| {
        ModelRegistry::load(registry_path)
            .ok()?
            .hub_models
            .into_iter()
            .find(|e| e.id == model_id)
    })
}

pub fn add_hub_model(registry_path: &Path, entry: ModelCatalogEntry) -> Result<(), AppError> {
    let mut registry = ModelRegistry::load(registry_path)?;
    registry.hub_models.retain(|e| e.id != entry.id);
    registry.hub_models.push(entry);
    registry.save(registry_path)
}

/// Whether a GPU runtime suits this machine: "optimal" marks the one to download.
fn runtime_fit(entry: &ModelCatalogEntry, hw: &HardwareReport) -> Option<(ModelCompatibility, String)> {
    let nvidia = hw.gpus.iter().any(|g| g.supports_cuda);
    let any_gpu = hw.gpus.iter().any(|g| g.supports_vulkan && (g.is_dedicated || g.shared_memory_mb >= 4_096));
    let verdict = |ok: bool, good: &str, bad: &str| {
        if ok {
            (ModelCompatibility::Optimal, good.to_string())
        } else {
            (ModelCompatibility::Limited, bad.to_string())
        }
    };
    match entry.engine {
        ModelEngine::WhisperRuntime => Some(match WhisperBackend::from_id(&entry.id)? {
            WhisperBackend::Cuda => verdict(nvidia, "Recomendado: tienes una tarjeta NVIDIA.", "No sirve en este equipo: necesita una tarjeta NVIDIA."),
            WhisperBackend::Vulkan if nvidia => (ModelCompatibility::Compatible, "Funciona en tu NVIDIA, pero CUDA es más rápido.".to_string()),
            WhisperBackend::Vulkan => verdict(any_gpu, "Recomendado: usa tu tarjeta gráfica (AMD o Intel).", "Sin gráfica compatible: transcribe con el procesador."),
        }),
        ModelEngine::LlamaRuntime => Some(match LlamaBackend::from_id(&entry.id)? {
            LlamaBackend::Cuda => verdict(nvidia, "Recomendado: el más rápido en tu tarjeta NVIDIA.", "No sirve en este equipo: necesita una tarjeta NVIDIA."),
            LlamaBackend::Vulkan if nvidia => (ModelCompatibility::Compatible, "Funciona en tu NVIDIA, pero el motor CUDA es más rápido.".to_string()),
            LlamaBackend::Vulkan => verdict(any_gpu, "Recomendado: usa tu tarjeta gráfica.", "Sin gráfica compatible: usaría el procesador."),
            LlamaBackend::Cpu if any_gpu || nvidia => (ModelCompatibility::Compatible, "Solo si no quieres usar la gráfica.".to_string()),
            LlamaBackend::Cpu => (ModelCompatibility::Optimal, "Recomendado: este equipo no tiene una gráfica útil para la IA.".to_string()),
        }),
        _ => None,
    }
}

pub fn list_models(
    models_dir: &Path,
    registry_path: &Path,
    hardware: &HardwareReport,
    download_states: &HashMap<String, DownloadState>,
) -> Result<Vec<ModelStatusItem>, AppError> {
    let registry = ModelRegistry::load(registry_path)?;
    let mut items = Vec::new();

    let hub = registry.hub_models.clone();
    for entry in curated_catalog().into_iter().chain(hub) {
        let target_path = models_dir.join(&entry.filename);
        let installed = installed_marker(&entry, models_dir).exists();
        let actual_size_bytes = if installed {
            path_size_bytes(&target_path)
        } else {
            None
        };
        let verified_sha256 = if installed {
            registry.verified_hashes.get(&entry.id).cloned()
        } else {
            None
        };

        let (compatibility, compatibility_reason) = if let Some(r) = runtime_fit(&entry, hardware) {
            r
        } else if matches!(entry.engine, ModelEngine::SileroVad | ModelEngine::OnnxEmbedding) {
                (
                    ModelCompatibility::Optimal,
                    "Modelo ONNX ultraligero compatible con cualquier CPU.".to_string(),
                )
            } else {
            evaluate_model_for_hardware(
                entry.engine.as_hardware_label(),
                entry.estimated_vram_mb,
                entry.estimated_ram_mb,
                hardware,
            )
        };

        let download_state = download_states
            .get(&entry.id)
            .copied()
            .unwrap_or(if installed {
                DownloadState::Completed
            } else {
                DownloadState::Idle
            });

        items.push(ModelStatusItem {
            id: entry.id,
            name: entry.name,
            engine: entry.engine,
            filename: entry.filename,
            url: entry.url,
            size_bytes: entry.size_bytes,
            sha256: entry.sha256,
            languages: entry.languages,
            estimated_vram_mb: entry.estimated_vram_mb,
            estimated_ram_mb: entry.estimated_ram_mb,
            spanish_quality: entry.spanish_quality,
            relative_speed: entry.relative_speed,
            description: entry.description,
            installed,
            local_path: installed.then(|| target_path.to_string_lossy().into_owned()),
            actual_size_bytes,
            verified_sha256,
            compatibility,
            compatibility_reason,
            download_state,
            is_custom: false,
        });
    }

    for custom in registry.custom_models {
        let path = PathBuf::from(&custom.local_path);
        let installed = path.exists();
        let filename = path
            .file_name()
            .map(|n| n.to_string_lossy().into_owned())
            .unwrap_or_else(|| custom.id.clone());

        let (compatibility, compatibility_reason) = (
            ModelCompatibility::Compatible,
            "Modelo importado manualmente por el usuario.".to_string(),
        );

        items.push(ModelStatusItem {
            id: custom.id,
            name: custom.name,
            engine: custom.engine,
            filename,
            url: String::new(),
            size_bytes: custom.size_bytes,
            sha256: custom.sha256.clone(),
            languages: vec!["multilingual".to_string()],
            estimated_vram_mb: 0,
            estimated_ram_mb: 0,
            spanish_quality: "Importado localmente".to_string(),
            relative_speed: "Según modelo".to_string(),
            description: "Modelo local registrado desde el disco del usuario.".to_string(),
            installed,
            local_path: installed.then_some(custom.local_path),
            actual_size_bytes: installed.then_some(custom.size_bytes),
            verified_sha256: custom.sha256,
            compatibility,
            compatibility_reason,
            download_state: if installed {
                DownloadState::Completed
            } else {
                DownloadState::Error
            },
            is_custom: true,
        });
    }

    Ok(items)
}

pub fn resolve_model_path(
    model_id: &str,
    models_dir: &Path,
    registry_path: &Path,
) -> Result<PathBuf, AppError> {
    resolve_model_with_engine(model_id, models_dir, registry_path).map(|(p, _)| p)
}

pub fn resolve_model_with_engine(
    model_id: &str,
    models_dir: &Path,
    registry_path: &Path,
) -> Result<(PathBuf, ModelEngine), AppError> {
    if let Some(entry) = find_any_entry(model_id, registry_path) {
        let path = models_dir.join(&entry.filename);
        if installed_marker(&entry, models_dir).exists() {
            return Ok((path, entry.engine));
        }
        return Err(AppError::Model(format!(
            "El modelo '{}' no está descargado todavía en {}.",
            entry.name,
            path.display()
        )));
    }

    let registry = ModelRegistry::load(registry_path)?;
    if let Some(custom) = registry.custom_models.into_iter().find(|m| m.id == model_id) {
        let path = PathBuf::from(&custom.local_path);
        if path.exists() {
            return Ok((path, custom.engine));
        }
        return Err(AppError::Model(format!(
            "El archivo del modelo importado '{}' ya no existe en {}.",
            custom.name,
            path.display()
        )));
    }

    Err(AppError::Model(format!(
        "No se encontró ningún modelo con identificador '{model_id}'."
    )))
}

pub fn register_local_model(
    registry_path: &Path,
    file_path: &Path,
    name: Option<String>,
    engine: ModelEngine,
) -> Result<CustomModelRecord, AppError> {
    if !file_path.exists() {
        return Err(AppError::Model(format!(
            "La ruta '{}' no existe en el sistema.",
            file_path.display()
        )));
    }

    let is_valid_ext = file_path.is_dir()
        || matches!(
            file_path
                .extension()
                .and_then(|e| e.to_str())
                .map(|e| e.to_ascii_lowercase())
                .as_deref(),
            Some("bin" | "gguf" | "onnx")
        );

    if !is_valid_ext {
        return Err(AppError::Model(
            "Formato no compatible. Selecciona un archivo .bin, .gguf, .onnx o carpeta de modelo."
                .to_string(),
        ));
    }

    let (size_bytes, sha256) = if file_path.is_file() {
        let size = std::fs::metadata(file_path)?.len();
        let hash = compute_file_sha256(file_path)?;
        (size, Some(hash))
    } else {
        (0, None)
    };

    let stem = file_path
        .file_stem()
        .or_else(|| file_path.file_name())
        .map(|s| s.to_string_lossy().into_owned())
        .unwrap_or_else(|| "modelo-local".to_string());

    let display_name = name
        .map(|n| n.trim().to_string())
        .filter(|n| !n.is_empty())
        .unwrap_or_else(|| stem.clone());

    let canonical = std::fs::canonicalize(file_path).unwrap_or_else(|_| file_path.to_path_buf());
    let canonical_str = canonical.to_string_lossy().into_owned();

    let slug: String = stem
        .chars()
        .map(|c| {
            if c.is_ascii_alphanumeric() {
                c.to_ascii_lowercase()
            } else {
                '-'
            }
        })
        .collect();
    let id = format!(
        "custom-{}-{}",
        slug.trim_matches('-'),
        chrono::Utc::now().timestamp()
    );

    let record = CustomModelRecord {
        id,
        name: display_name,
        engine,
        local_path: canonical_str,
        size_bytes,
        sha256,
    };

    let mut registry = ModelRegistry::load(registry_path)?;
    registry
        .custom_models
        .retain(|existing| existing.local_path != record.local_path);
    registry.custom_models.push(record.clone());
    registry.save(registry_path)?;

    Ok(record)
}

pub fn delete_model(
    model_id: &str,
    models_dir: &Path,
    registry_path: &Path,
) -> Result<(), AppError> {
    let mut registry = ModelRegistry::load(registry_path)?;

    if let Some(entry) = find_any_entry(model_id, registry_path) {
        let target = models_dir.join(&entry.filename);
        let part = models_dir.join(format!("{}.part", entry.filename));
        let archive_part = models_dir.join(format!("{}.tar.bz2.part", entry.filename));
        if target.is_dir() {
            std::fs::remove_dir_all(&target)?;
        } else if target.is_file() {
            std::fs::remove_file(&target)?;
        }
        if part.is_file() {
            std::fs::remove_file(&part)?;
        }
        if archive_part.is_file() {
            std::fs::remove_file(&archive_part)?;
        }
        registry.verified_hashes.remove(model_id);
        // Models added from Hugging Face disappear from the list once deleted.
        registry.hub_models.retain(|e| e.id != model_id);
        registry.save(registry_path)?;
        return Ok(());
    }

    let before = registry.custom_models.len();
    registry.custom_models.retain(|m| m.id != model_id);
    if registry.custom_models.len() == before {
        return Err(AppError::Model(format!(
            "No se encontró el modelo '{model_id}' para eliminar."
        )));
    }
    registry.save(registry_path)?;
    Ok(())
}

fn path_size_bytes(path: &Path) -> Option<u64> {
    if path.is_file() {
        return std::fs::metadata(path).ok().map(|m| m.len());
    }
    if !path.is_dir() {
        return None;
    }
    let mut total = 0_u64;
    let Ok(entries) = std::fs::read_dir(path) else {
        return None;
    };
    for entry in entries.flatten() {
        if let Some(sz) = path_size_bytes(&entry.path()) {
            total = total.saturating_add(sz);
        }
    }
    Some(total)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::stt::hardware::detect_hardware;

    #[test]
    fn registers_resolves_and_unregisters_local_model_cleanly() {
        let dir = std::env::temp_dir().join(format!(
            "transcriptor_catalog_test_{}_{}",
            std::process::id(),
            chrono::Utc::now().timestamp_nanos_opt().unwrap_or_default()
        ));
        std::fs::create_dir_all(&dir).expect("temp dir created");

        let model_file = dir.join("custom-es.gguf");
        std::fs::write(&model_file, b"gguf-mock-payload").expect("mock model written");

        let registry_path = dir.join("models_registry.json");
        let rec = register_local_model(
            &registry_path,
            &model_file,
            Some("Mi Whisper Local".to_string()),
            ModelEngine::WhisperCpp,
        )
        .expect("local model registered");

        assert!(rec.sha256.is_some());
        assert_eq!(rec.size_bytes, 17);

        let resolved =
            resolve_model_path(&rec.id, &dir, &registry_path).expect("custom model resolves");
        assert!(resolved.is_file());

        let hw = detect_hardware();
        let list = list_models(&dir, &registry_path, &hw, &HashMap::new()).expect("list models");
        assert!(list.iter().any(|m| m.id == rec.id && m.installed && m.is_custom));

        delete_model(&rec.id, &dir, &registry_path).expect("unregister succeeds");
        assert!(resolve_model_path(&rec.id, &dir, &registry_path).is_err());

        let _ = std::fs::remove_dir_all(&dir);
    }
}
