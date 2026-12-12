pub mod catalog;
pub mod downloader;

use serde::{Deserialize, Serialize};

use crate::stt::hardware::ModelCompatibility;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum ModelEngine {
    WhisperCpp,
    SileroVad,
    SherpaOnnx,
    OnnxEmbedding,
    /// GGUF chat model for the built-in AI assistant (llama.cpp).
    LlamaCpp,
    /// The llama.cpp server runtime itself (zip with llama-server.exe).
    LlamaRuntime,
    /// whisper.cpp server built with CUDA (runs Whisper on NVIDIA GPUs).
    WhisperRuntime,
}

impl ModelEngine {
    pub fn as_hardware_label(&self) -> &'static str {
        match self {
            Self::WhisperCpp => "whisper.cpp",
            Self::SileroVad => "silero-vad",
            Self::SherpaOnnx => "sherpa-onnx",
            Self::OnnxEmbedding => "onnx-embedding",
            Self::LlamaCpp => "llama.cpp",
            Self::LlamaRuntime => "llama.cpp-runtime",
            Self::WhisperRuntime => "whisper.cpp-runtime",
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ModelCatalogEntry {
    pub id: String,
    pub name: String,
    pub engine: ModelEngine,
    pub filename: String,
    pub url: String,
    pub size_bytes: u64,
    pub sha256: Option<String>,
    pub languages: Vec<String>,
    pub estimated_vram_mb: u64,
    pub estimated_ram_mb: u64,
    pub spanish_quality: String,
    pub relative_speed: String,
    pub description: String,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum DownloadState {
    Idle,
    Downloading,
    Verifying,
    Paused,
    Completed,
    Error,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ModelStatusItem {
    pub id: String,
    pub name: String,
    pub engine: ModelEngine,
    pub filename: String,
    pub url: String,
    pub size_bytes: u64,
    pub sha256: Option<String>,
    pub languages: Vec<String>,
    pub estimated_vram_mb: u64,
    pub estimated_ram_mb: u64,
    pub spanish_quality: String,
    pub relative_speed: String,
    pub description: String,
    pub installed: bool,
    pub local_path: Option<String>,
    pub actual_size_bytes: Option<u64>,
    pub verified_sha256: Option<String>,
    pub compatibility: ModelCompatibility,
    pub compatibility_reason: String,
    pub download_state: DownloadState,
    pub is_custom: bool,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct DownloadProgressEvent {
    pub model_id: String,
    pub status: DownloadState,
    pub downloaded_bytes: u64,
    pub total_bytes: u64,
    pub speed_bytes_per_sec: f64,
    pub percent: f32,
    pub message: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct CustomModelRecord {
    pub id: String,
    pub name: String,
    pub engine: ModelEngine,
    pub local_path: String,
    pub size_bytes: u64,
    pub sha256: Option<String>,
}
