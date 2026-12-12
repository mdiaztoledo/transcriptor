use serde::Serialize;
use thiserror::Error;

/// Domain error type propagated cleanly to the Tauri frontend.
#[derive(Debug, Error)]
pub enum AppError {
    #[error("Error de base de datos: {0}")]
    Database(String),

    #[error("Error de entrada/salida: {0}")]
    Io(String),

    #[error("Error de diagnóstico de hardware: {0}")]
    Hardware(String),

    #[error("Error de audio: {0}")]
    Audio(String),

    #[error("Error de transcripción (STT): {0}")]
    Stt(String),

    #[error("Error en el gestor de modelos: {0}")]
    Model(String),

    #[error("Error de red: {0}")]
    Network(String),

    #[error("Error del motor de IA: {0}")]
    Ai(String),

    #[error("Error de seguridad/credenciales: {0}")]
    Security(String),

    #[error("Error interno de la aplicación: {0}")]
    Internal(String),
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
struct SerializedError {
    code: &'static str,
    message: String,
}

impl AppError {
    pub fn code(&self) -> &'static str {
        match self {
            Self::Database(_) => "DATABASE_ERROR",
            Self::Io(_) => "IO_ERROR",
            Self::Hardware(_) => "HARDWARE_ERROR",
            Self::Audio(_) => "AUDIO_ERROR",
            Self::Stt(_) => "STT_ERROR",
            Self::Model(_) => "MODEL_ERROR",
            Self::Network(_) => "NETWORK_ERROR",
            Self::Ai(_) => "AI_ERROR",
            Self::Security(_) => "SECURITY_ERROR",
            Self::Internal(_) => "INTERNAL_ERROR",
        }
    }
}

impl Serialize for AppError {
    fn serialize<S>(&self, serializer: S) -> Result<S::Ok, S::Error>
    where
        S: serde::Serializer,
    {
        SerializedError {
            code: self.code(),
            message: self.to_string(),
        }
        .serialize(serializer)
    }
}

impl From<rusqlite::Error> for AppError {
    fn from(err: rusqlite::Error) -> Self {
        Self::Database(format!("No se pudo completar la operación en SQLite ({err})"))
    }
}

impl From<std::io::Error> for AppError {
    fn from(err: std::io::Error) -> Self {
        Self::Io(format!("Fallo al acceder al sistema de archivos ({err})"))
    }
}
