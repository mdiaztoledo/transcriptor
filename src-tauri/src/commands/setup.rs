//! First-run setup: looks at this PC and proposes what to install for transcription,
//! the AI assistant and library search, then (from the UI) downloads it.
//!
//! The plan is computed here, next to the hardware report and the model catalog, so
//! the wizard never guesses: every choice is something this PC can actually run.

use serde::{Deserialize, Serialize};
use tauri::State;

use crate::commands::system::AppState;
use crate::error::AppError;
use crate::models::catalog::{curated_catalog, LlamaBackend, EMBEDDING_E5_SMALL_MODEL_ID, SILERO_VAD_MODEL_ID};
use crate::stt::hardware::HardwareReport;
use crate::stt::whisper_server::WhisperBackend;

/// What matters most for live transcription.
#[derive(Debug, Clone, Copy, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub enum TranscriptionPreference {
    /// Light model: real time even on modest PCs.
    Fast,
    /// Best balance for this PC.
    Balanced,
    /// Most accurate model this PC can still run.
    Accurate,
}

/// Where the assistant's AI runs.
#[derive(Debug, Clone, Copy, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub enum AssistantChoice {
    /// Built-in local model: private, no account, uses this PC.
    Local,
    /// An online provider (OpenAI, Anthropic, Gemini…): needs an API key.
    Cloud,
    /// Ollama / LM Studio already running on this PC or the network.
    ExistingServer,
    /// No assistant for now.
    None,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct PlannedItem {
    pub model_id: String,
    pub name: String,
    /// Why it is in the plan, in plain words.
    pub reason: String,
    pub size_bytes: u64,
    pub installed: bool,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct SetupPlan {
    /// One-line description of the PC as the wizard understood it.
    pub machine_summary: String,
    pub items: Vec<PlannedItem>,
    /// Bytes still to download.
    pub download_bytes: u64,
    /// Model the recorder should select once installed.
    pub transcription_model_id: String,
    /// Local AI model to select in the assistant (only for `Local`).
    pub assistant_model_id: Option<String>,
    /// How to show the text while recording: "live", "phrases" or "off".
    pub text_mode: String,
    /// Why, in one sentence.
    pub text_mode_reason: String,
    pub notes: Vec<String>,
}

/// The parts of the hardware report the planner uses (also lets tests fake a PC).
#[derive(Debug, Clone, Copy)]
struct Machine {
    nvidia: bool,
    any_gpu: bool,
    /// Largest dedicated video memory, MB.
    vram_mb: u64,
    ram_mb: u64,
    physical_cores: usize,
}

impl Machine {
    fn from_report(hw: &HardwareReport) -> Self {
        Self {
            nvidia: hw.gpus.iter().any(|g| g.supports_cuda),
            any_gpu: hw.gpus.iter().any(|g| g.supports_vulkan && (g.is_dedicated || g.shared_memory_mb >= 4_096)),
            vram_mb: hw.gpus.iter().filter(|g| g.is_dedicated).map(|g| g.vram_mb).max().unwrap_or(0),
            ram_mb: hw.total_ram_mb,
            physical_cores: hw.cpu.physical_cores,
        }
    }

    fn gpu_label(&self) -> &'static str {
        if self.nvidia {
            "gráfica NVIDIA"
        } else if self.any_gpu {
            "gráfica AMD/Intel"
        } else {
            "sin gráfica útil"
        }
    }
}

/// How the transcript is shown while recording, for this PC.
///
/// Live drafts make the model redo the phrase in progress about once a second, which is
/// only comfortable when the model has a lot of headroom: a graphics card, or many
/// processor cores with the light model. Showing each phrase once finished is the
/// balanced choice and the default. Only a PC short of both memory and cores is better
/// off showing nothing while it records.
fn text_mode(m: Machine, model_id: &str) -> (&'static str, &'static str) {
    let gpu = m.nvidia || m.any_gpu;
    let heavy_model = matches!(model_id, "whisper-large-v3-turbo-q5" | "whisper-medium" | "whisper-large-v3");
    if m.ram_mb < 6_144 && m.physical_cores <= 4 && !gpu {
        return ("off", "Este equipo va justo de memoria y procesador: es mejor no mostrar el texto mientras se graba. Se transcribe igual y lo tendrás completo en la Biblioteca.");
    }
    if gpu && (m.nvidia && m.vram_mb >= 6_000 || !m.nvidia && m.ram_mb >= 12_288) {
        return ("live", "Tu gráfica va sobrada: puedes ver el texto mientras se habla sin que el equipo lo note.");
    }
    if !gpu && m.physical_cores >= 12 && !heavy_model {
        return ("live", "Tu procesador tiene muchos núcleos: puedes ver el texto mientras se habla.");
    }
    ("phrases", "Cada frase aparece entera al terminarla. Es lo más equilibrado: el equipo trabaja mucho menos que mostrando el texto palabra a palabra. Puedes cambiarlo cuando quieras al grabar.")
}

/// Whisper model for this PC and preference. On a GPU every model runs in real time,
/// so the preference picks among them; on the CPU the heavier ones are only offered
/// to PCs with enough cores to keep up.
fn transcription_model(m: Machine, pref: TranscriptionPreference) -> &'static str {
    let gpu = m.nvidia || m.any_gpu;
    match (pref, gpu) {
        (TranscriptionPreference::Fast, true) => "whisper-small",
        (TranscriptionPreference::Balanced | TranscriptionPreference::Accurate, true) if m.vram_mb >= 3_000 || !m.nvidia => {
            "whisper-large-v3-turbo-q5"
        }
        (_, true) => "whisper-small",
        (TranscriptionPreference::Fast, false) => "whisper-tiny",
        (TranscriptionPreference::Balanced, false) => "whisper-small",
        (TranscriptionPreference::Accurate, false) if m.physical_cores >= 8 => "whisper-large-v3-turbo-q5",
        (TranscriptionPreference::Accurate, false) => "whisper-small",
    }
}

/// Largest local AI model that fits: in video memory when there is a GPU (fast),
/// otherwise in RAM with room left for the app and the transcription model.
fn assistant_model(m: Machine) -> &'static str {
    // (id, memory needed in MB) from the catalog, smallest first.
    const LADDER: &[(&str, u64)] = &[
        ("llm-qwen3.5-2b", 2_400),
        ("llm-qwen3.5-4b", 4_200),
        ("llm-qwen3.5-9b", 7_500),
        ("llm-gemma4-12b", 9_500),
    ];
    let budget = if m.nvidia || (m.any_gpu && m.vram_mb > 0) {
        // Keep ~2 GB of video memory for Whisper.
        m.vram_mb.saturating_sub(2_000)
    } else {
        // CPU: a 9B model is too slow to be pleasant; cap at 4B and half the RAM.
        (m.ram_mb / 2).min(4_200)
    };
    LADDER
        .iter()
        .rev()
        .find(|(_, need)| *need <= budget)
        .map(|(id, _)| *id)
        .unwrap_or("llm-qwen3.5-2b")
}

fn plan_for(m: Machine, pref: TranscriptionPreference, assistant: AssistantChoice) -> (Vec<(&'static str, String)>, &'static str, Option<&'static str>) {
    let mut items: Vec<(&'static str, String)> = Vec::new();
    items.push((SILERO_VAD_MODEL_ID, "Imprescindible: detecta cuándo hay voz.".to_string()));

    let stt = transcription_model(m, pref);
    items.push((
        stt,
        match pref {
            TranscriptionPreference::Fast => "El más ligero que transcribe bien en tiempo real en este equipo.".to_string(),
            TranscriptionPreference::Balanced => "El mejor equilibrio entre calidad y velocidad para este equipo.".to_string(),
            TranscriptionPreference::Accurate => "El más preciso que este equipo puede usar en directo.".to_string(),
        },
    ));
    if m.nvidia {
        items.push((WhisperBackend::Cuda.id(), "Usa tu tarjeta NVIDIA para transcribir mucho más rápido.".to_string()));
    } else if m.any_gpu {
        items.push((WhisperBackend::Vulkan.id(), "Usa tu tarjeta gráfica para transcribir más rápido.".to_string()));
    }

    // Library search: tiny, offline, and useful whatever assistant is chosen.
    items.push((EMBEDDING_E5_SMALL_MODEL_ID, "Búsqueda por significado en toda la biblioteca, sin internet.".to_string()));

    let mut assistant_id = None;
    if assistant == AssistantChoice::Local {
        let runtime = if m.nvidia {
            LlamaBackend::Cuda
        } else if m.any_gpu {
            LlamaBackend::Vulkan
        } else {
            LlamaBackend::Cpu
        };
        items.push((runtime.id(), format!("Motor de IA local para tu equipo ({}).", m.gpu_label())));
        let model = assistant_model(m);
        items.push((model, "El modelo de IA más capaz que funciona con fluidez en este equipo.".to_string()));
        assistant_id = Some(model);
    }
    (items, stt, assistant_id)
}

#[tauri::command]
pub fn plan_setup(
    state: State<'_, AppState>,
    transcription: TranscriptionPreference,
    assistant: AssistantChoice,
) -> Result<SetupPlan, AppError> {
    let hw = state
        .hardware
        .lock()
        .map_err(|_| AppError::Hardware("No se pudo leer el hardware.".to_string()))?
        .clone();
    let m = Machine::from_report(&hw);
    let (wanted, stt, assistant_id) = plan_for(m, transcription, assistant);
    let (text_mode, text_mode_reason) = text_mode(m, stt);
    let catalog = curated_catalog();
    let mut items = Vec::new();
    let mut download_bytes = 0_u64;
    for (id, reason) in wanted {
        let Some(entry) = catalog.iter().find(|e| e.id == id) else { continue };
        let installed = crate::models::catalog::installed_marker(entry, &state.models_dir).exists();
        // The CUDA AI engine also fetches its runtime DLLs.
        let extra = if id == LlamaBackend::Cuda.id() { crate::models::catalog::CUDA_RUNTIME_SIZE } else { 0 };
        if !installed {
            download_bytes += entry.size_bytes + extra;
        }
        items.push(PlannedItem {
            model_id: id.to_string(),
            name: entry.name.clone(),
            reason,
            size_bytes: entry.size_bytes + extra,
            installed,
        });
    }
    let mut notes = Vec::new();
    match assistant {
        AssistantChoice::Cloud => notes.push(
            "Después elegirás el proveedor y pegarás tu clave; se probará con una pregunta real antes de guardarla."
                .to_string(),
        ),
        AssistantChoice::ExistingServer => notes.push(
            "Después indicarás la dirección de tu Ollama o LM Studio y se probará que responde.".to_string(),
        ),
        AssistantChoice::None => notes.push("Podrás configurar el asistente más tarde desde Modelos o Ajustes.".to_string()),
        AssistantChoice::Local => {}
    }
    if !m.nvidia && !m.any_gpu {
        notes.push("Este equipo no tiene una gráfica útil para IA: todo funcionará con el procesador.".to_string());
    }
    Ok(SetupPlan {
        machine_summary: format!(
            "{} · {} núcleos · {:.0} GB de RAM · {}",
            hw.cpu.brand.trim(),
            hw.cpu.physical_cores,
            hw.total_ram_mb as f64 / 1024.0,
            if m.vram_mb > 0 { format!("{} ({:.0} GB)", m.gpu_label(), m.vram_mb as f64 / 1024.0) } else { m.gpu_label().to_string() }
        ),
        items,
        download_bytes,
        transcription_model_id: stt.to_string(),
        assistant_model_id: assistant_id.map(ToString::to_string),
        text_mode: text_mode.to_string(),
        text_mode_reason: text_mode_reason.to_string(),
        notes,
    })
}

/// Whether the first-run wizard was completed (or skipped) already.
#[tauri::command]
pub fn get_setup_completed(state: State<'_, AppState>) -> bool {
    setup_flag_path(&state).is_file()
}

#[tauri::command]
pub fn set_setup_completed(state: State<'_, AppState>, completed: bool) -> Result<(), AppError> {
    let path = setup_flag_path(&state);
    if completed {
        std::fs::write(&path, chrono::Utc::now().to_rfc3339())?;
    } else if path.is_file() {
        std::fs::remove_file(&path)?;
    }
    Ok(())
}

fn setup_flag_path(state: &AppState) -> std::path::PathBuf {
    state.app_data_dir.join("setup_completed")
}

#[cfg(test)]
mod tests {
    use super::*;

    const RTX3090: Machine = Machine { nvidia: true, any_gpu: true, vram_mb: 24_576, ram_mb: 32_768, physical_cores: 12 };
    const LAPTOP_INTEL: Machine = Machine { nvidia: false, any_gpu: true, vram_mb: 0, ram_mb: 16_384, physical_cores: 4 };
    const OLD_PC: Machine = Machine { nvidia: false, any_gpu: false, vram_mb: 0, ram_mb: 8_192, physical_cores: 4 };
    const SMALL_NVIDIA: Machine = Machine { nvidia: true, any_gpu: true, vram_mb: 2_048, ram_mb: 16_384, physical_cores: 6 };

    fn ids(m: Machine, p: TranscriptionPreference, a: AssistantChoice) -> Vec<&'static str> {
        plan_for(m, p, a).0.into_iter().map(|(id, _)| id).collect()
    }

    #[test]
    fn nvidia_gets_cuda_engines_and_a_large_local_model() {
        let v = ids(RTX3090, TranscriptionPreference::Balanced, AssistantChoice::Local);
        assert!(v.contains(&"whisper-cuda-runtime") && v.contains(&"llm-gemma4-12b") && v.contains(&"llama-runtime-cuda"), "{v:?}");
        assert!(v.contains(&"whisper-large-v3-turbo-q5"));
        assert!(v.contains(&"multilingual-e5-small"), "library search is always set up");
    }

    #[test]
    fn integrated_gpu_gets_vulkan_and_no_cuda() {
        let v = ids(LAPTOP_INTEL, TranscriptionPreference::Balanced, AssistantChoice::Local);
        assert!(v.contains(&"whisper-vulkan-runtime") && v.contains(&"llama-runtime"), "{v:?}");
        assert!(!v.iter().any(|i| i.contains("cuda")));
    }

    #[test]
    fn cpu_only_pc_gets_light_models_and_the_cpu_engine() {
        let v = ids(OLD_PC, TranscriptionPreference::Accurate, AssistantChoice::Local);
        assert!(v.contains(&"whisper-small"), "4 cores cannot run large in real time: {v:?}");
        assert!(v.contains(&"llama-runtime-cpu"));
        assert!(v.contains(&"llm-qwen3.5-4b") || v.contains(&"llm-qwen3.5-2b"));
        assert!(!v.iter().any(|i| i.contains("runtime") && (i.contains("cuda") || i.contains("vulkan"))));
    }

    #[test]
    fn a_small_nvidia_card_does_not_get_models_that_overflow_it() {
        assert_eq!(transcription_model(SMALL_NVIDIA, TranscriptionPreference::Accurate), "whisper-small");
        assert_eq!(assistant_model(SMALL_NVIDIA), "llm-qwen3.5-2b");
    }

    #[test]
    fn the_text_mode_follows_the_power_of_the_pc() {
        // Strong graphics card: live text is affordable.
        assert_eq!(text_mode(RTX3090, "whisper-large-v3-turbo-q5").0, "live");
        // A typical laptop (integrated graphics, 16 GB) and a small NVIDIA card: phrases.
        assert_eq!(text_mode(LAPTOP_INTEL, "whisper-small").0, "live", "16 GB with a usable GPU is comfortable");
        assert_eq!(text_mode(SMALL_NVIDIA, "whisper-small").0, "phrases");
        // No GPU, 8 GB, 4 cores: not short enough for «off», not strong enough for «live».
        assert_eq!(text_mode(OLD_PC, "whisper-small").0, "phrases");
        // Really short of resources: nothing while recording.
        let tiny = Machine { nvidia: false, any_gpu: false, vram_mb: 0, ram_mb: 4_096, physical_cores: 2 };
        assert_eq!(text_mode(tiny, "whisper-tiny").0, "off");
        // A 16-core CPU with a light model can afford it; with the heavy one it cannot.
        let big_cpu = Machine { nvidia: false, any_gpu: false, vram_mb: 0, ram_mb: 32_768, physical_cores: 16 };
        assert_eq!(text_mode(big_cpu, "whisper-small").0, "live");
        assert_eq!(text_mode(big_cpu, "whisper-large-v3-turbo-q5").0, "phrases");
    }

    #[test]
    fn cloud_or_no_assistant_downloads_no_local_ai() {
        for a in [AssistantChoice::Cloud, AssistantChoice::ExistingServer, AssistantChoice::None] {
            let v = ids(RTX3090, TranscriptionPreference::Fast, a);
            assert!(!v.iter().any(|i| i.starts_with("llm-") || i.starts_with("llama-")), "{a:?}: {v:?}");
        }
    }

    #[test]
    fn every_planned_id_exists_in_the_catalog() {
        let catalog = curated_catalog();
        for m in [RTX3090, LAPTOP_INTEL, OLD_PC, SMALL_NVIDIA] {
            for p in [TranscriptionPreference::Fast, TranscriptionPreference::Balanced, TranscriptionPreference::Accurate] {
                for id in ids(m, p, AssistantChoice::Local) {
                    assert!(catalog.iter().any(|e| e.id == id), "{id} is not in the catalog");
                }
            }
        }
    }
}
