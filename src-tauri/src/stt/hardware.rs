use std::path::PathBuf;

use serde::Serialize;
use sysinfo::{CpuRefreshKind, MemoryRefreshKind, RefreshKind, System};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub enum GpuVendor {
    Nvidia,
    Amd,
    Intel,
    Unknown,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct GpuInfo {
    pub name: String,
    pub vendor: GpuVendor,
    pub vram_mb: u64,
    pub shared_memory_mb: u64,
    pub is_dedicated: bool,
    pub supports_cuda: bool,
    pub supports_vulkan: bool,
    pub supports_directml: bool,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct CpuInfo {
    pub brand: String,
    pub physical_cores: usize,
    pub logical_cores: usize,
    pub has_avx2: bool,
    pub has_fma: bool,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub enum ComputeBackend {
    Cuda,
    Vulkan,
    DirectMl,
    Cpu,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub enum ModelCompatibility {
    Optimal,
    Compatible,
    Limited,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ModelRecommendation {
    pub id: String,
    pub name: String,
    pub engine: String,
    pub estimated_vram_mb: u64,
    pub estimated_ram_mb: u64,
    pub spanish_quality: String,
    pub compatibility: ModelCompatibility,
    pub reason: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct HardwareReport {
    pub os_name: String,
    pub os_version: String,
    pub cpu: CpuInfo,
    pub total_ram_mb: u64,
    pub available_ram_mb: u64,
    pub gpus: Vec<GpuInfo>,
    pub recommended_backend: ComputeBackend,
    pub available_backends: Vec<ComputeBackend>,
    pub recommendations: Vec<ModelRecommendation>,
}

/// Detects local CPU, RAM, OS, GPUs, and computes model recommendations for Spanish STT.
pub fn detect_hardware() -> HardwareReport {
    let mut sys = System::new_with_specifics(
        RefreshKind::nothing()
            .with_cpu(CpuRefreshKind::everything())
            .with_memory(MemoryRefreshKind::everything()),
    );
    sys.refresh_cpu_all();
    sys.refresh_memory();

    let cpu = detect_cpu(&sys);
    let total_ram_mb = sys.total_memory() / (1024 * 1024);
    let available_ram_mb = sys.available_memory() / (1024 * 1024);

    let os_name = System::name().unwrap_or_else(|| "Windows".to_string());
    let os_version = System::long_os_version()
        .or_else(System::os_version)
        .unwrap_or_else(|| "Desconocida".to_string());

    let gpus = detect_gpus();
    let (recommended_backend, available_backends) = select_backends(&gpus);
    let recommendations =
        build_recommendations(&cpu, total_ram_mb, &gpus, recommended_backend);

    HardwareReport {
        os_name,
        os_version,
        cpu,
        total_ram_mb,
        available_ram_mb,
        gpus,
        recommended_backend,
        available_backends,
        recommendations,
    }
}

fn detect_cpu(sys: &System) -> CpuInfo {
    let brand = sys
        .cpus()
        .first()
        .map(|c| c.brand().trim().to_string())
        .filter(|s| !s.is_empty())
        .unwrap_or_else(|| "Procesador x86_64".to_string());

    let logical_cores = sys.cpus().len().max(1);
    let physical_cores = sys.physical_core_count().unwrap_or(logical_cores).max(1);

    let (has_avx2, has_fma) = detect_x86_features();

    CpuInfo {
        brand,
        physical_cores,
        logical_cores,
        has_avx2,
        has_fma,
    }
}

#[cfg(any(target_arch = "x86", target_arch = "x86_64"))]
fn detect_x86_features() -> (bool, bool) {
    (
        std::arch::is_x86_feature_detected!("avx2"),
        std::arch::is_x86_feature_detected!("fma"),
    )
}

#[cfg(not(any(target_arch = "x86", target_arch = "x86_64")))]
fn detect_x86_features() -> (bool, bool) {
    (false, false)
}

fn system32_has_dll(dll_name: &str) -> bool {
    let root = std::env::var_os("SystemRoot")
        .map(PathBuf::from)
        .unwrap_or_else(|| PathBuf::from(r"C:\Windows"));
    root.join("System32").join(dll_name).is_file()
}

#[cfg(target_os = "windows")]
fn detect_gpus() -> Vec<GpuInfo> {
    use windows::Win32::Graphics::Dxgi::{
        CreateDXGIFactory1, IDXGIFactory1, DXGI_ADAPTER_FLAG_SOFTWARE, DXGI_ERROR_NOT_FOUND,
    };

    let has_cuda_runtime = system32_has_dll("nvcuda.dll");
    let has_vulkan_runtime = system32_has_dll("vulkan-1.dll");

    let Ok(factory) = (unsafe { CreateDXGIFactory1::<IDXGIFactory1>() }) else {
        return Vec::new();
    };

    let mut gpus = Vec::new();
    let mut index = 0u32;

    loop {
        let adapter = match unsafe { factory.EnumAdapters1(index) } {
            Ok(adapter) => adapter,
            Err(err) if err.code() == DXGI_ERROR_NOT_FOUND => break,
            Err(_) => break,
        };
        index = index.saturating_add(1);

        let Ok(desc) = (unsafe { adapter.GetDesc1() }) else {
            continue;
        };

        // Skip software renderers such as Microsoft Basic Render Driver.
        if (desc.Flags & (DXGI_ADAPTER_FLAG_SOFTWARE.0 as u32)) != 0 {
            continue;
        }

        let name = utf16_cstr_to_string(&desc.Description);
        let vendor = match desc.VendorId {
            0x10DE => GpuVendor::Nvidia,
            0x1002 | 0x1022 => GpuVendor::Amd,
            0x8086 => GpuVendor::Intel,
            _ => GpuVendor::Unknown,
        };

        let vram_mb = (desc.DedicatedVideoMemory as u64) / (1024 * 1024);
        let shared_memory_mb = (desc.SharedSystemMemory as u64) / (1024 * 1024);
        let is_dedicated = vram_mb >= 512;

        gpus.push(GpuInfo {
            name,
            vendor,
            vram_mb,
            shared_memory_mb,
            is_dedicated,
            supports_cuda: vendor == GpuVendor::Nvidia && is_dedicated && has_cuda_runtime,
            supports_vulkan: has_vulkan_runtime,
            supports_directml: true,
        });
    }

    gpus.sort_by(|a, b| {
        b.is_dedicated
            .cmp(&a.is_dedicated)
            .then_with(|| b.vram_mb.cmp(&a.vram_mb))
    });

    gpus
}

#[cfg(not(target_os = "windows"))]
fn detect_gpus() -> Vec<GpuInfo> {
    Vec::new()
}

#[cfg(target_os = "windows")]
fn utf16_cstr_to_string(buf: &[u16]) -> String {
    let len = buf.iter().position(|&c| c == 0).unwrap_or(buf.len());
    String::from_utf16_lossy(&buf[..len]).trim().to_string()
}

pub fn select_backends(gpus: &[GpuInfo]) -> (ComputeBackend, Vec<ComputeBackend>) {
    let mut available = Vec::new();

    if gpus.iter().any(|g| g.supports_cuda) {
        available.push(ComputeBackend::Cuda);
    }
    if gpus.iter().any(|g| g.supports_vulkan) {
        available.push(ComputeBackend::Vulkan);
    }
    if gpus.iter().any(|g| g.supports_directml) {
        available.push(ComputeBackend::DirectMl);
    }
    available.push(ComputeBackend::Cpu);

    let recommended = available.first().copied().unwrap_or(ComputeBackend::Cpu);
    (recommended, available)
}

pub fn build_recommendations(
    cpu: &CpuInfo,
    total_ram_mb: u64,
    gpus: &[GpuInfo],
    recommended_backend: ComputeBackend,
) -> Vec<ModelRecommendation> {
    struct CatalogEntry {
        id: &'static str,
        name: &'static str,
        engine: &'static str,
        estimated_vram_mb: u64,
        estimated_ram_mb: u64,
        spanish_quality: &'static str,
    }

    const ENTRIES: &[CatalogEntry] = &[
        CatalogEntry {
            id: "whisper-large-v3-turbo",
            name: "Whisper Large-v3 Turbo",
            engine: "whisper.cpp",
            estimated_vram_mb: 2_200,
            estimated_ram_mb: 2_600,
            spanish_quality: "Excelente (alta velocidad)",
        },
        CatalogEntry {
            id: "whisper-large-v3-q5",
            name: "Whisper Large-v3 (Q5_0)",
            engine: "whisper.cpp",
            estimated_vram_mb: 1_800,
            estimated_ram_mb: 2_200,
            spanish_quality: "Máxima precisión en español",
        },
        CatalogEntry {
            id: "whisper-medium",
            name: "Whisper Medium",
            engine: "whisper.cpp",
            estimated_vram_mb: 2_000,
            estimated_ram_mb: 2_400,
            spanish_quality: "Muy alta",
        },
        CatalogEntry {
            id: "parakeet-tdt-0.6b-v3",
            name: "NVIDIA Parakeet TDT 0.6B v3",
            engine: "sherpa-onnx",
            estimated_vram_mb: 1_400,
            estimated_ram_mb: 1_800,
            spanish_quality: "Muy alta (ultrarrápido en CPU/GPU)",
        },
        CatalogEntry {
            id: "whisper-small",
            name: "Whisper Small",
            engine: "whisper.cpp",
            estimated_vram_mb: 900,
            estimated_ram_mb: 1_200,
            spanish_quality: "Buena (ligero)",
        },
    ];

    let max_dedicated_vram_mb = gpus
        .iter()
        .filter(|g| g.is_dedicated)
        .map(|g| g.vram_mb)
        .max()
        .unwrap_or(0);
    let has_gpu_accel = matches!(
        recommended_backend,
        ComputeBackend::Cuda | ComputeBackend::Vulkan | ComputeBackend::DirectMl
    );

    ENTRIES
        .iter()
        .map(|entry| {
            let (compatibility, reason) = evaluate_model(
                entry.engine,
                entry.estimated_vram_mb,
                entry.estimated_ram_mb,
                max_dedicated_vram_mb,
                has_gpu_accel,
                recommended_backend,
                cpu,
                total_ram_mb,
            );

            ModelRecommendation {
                id: entry.id.to_string(),
                name: entry.name.to_string(),
                engine: entry.engine.to_string(),
                estimated_vram_mb: entry.estimated_vram_mb,
                estimated_ram_mb: entry.estimated_ram_mb,
                spanish_quality: entry.spanish_quality.to_string(),
                compatibility,
                reason,
            }
        })
        .collect()
}

pub fn evaluate_model_for_hardware(
    engine: &str,
    estimated_vram_mb: u64,
    estimated_ram_mb: u64,
    report: &HardwareReport,
) -> (ModelCompatibility, String) {
    let max_dedicated_vram_mb = report
        .gpus
        .iter()
        .filter(|g| g.is_dedicated)
        .map(|g| g.vram_mb)
        .max()
        .unwrap_or(0);
    let has_gpu_accel = matches!(
        report.recommended_backend,
        ComputeBackend::Cuda | ComputeBackend::Vulkan | ComputeBackend::DirectMl
    );

    evaluate_model(
        engine,
        estimated_vram_mb,
        estimated_ram_mb,
        max_dedicated_vram_mb,
        has_gpu_accel,
        report.recommended_backend,
        &report.cpu,
        report.total_ram_mb,
    )
}

#[allow(clippy::too_many_arguments)]
fn evaluate_model(
    engine: &str,
    estimated_vram_mb: u64,
    estimated_ram_mb: u64,
    max_dedicated_vram_mb: u64,
    has_gpu_accel: bool,
    recommended_backend: ComputeBackend,
    cpu: &CpuInfo,
    total_ram_mb: u64,
) -> (ModelCompatibility, String) {
    if total_ram_mb < estimated_ram_mb.saturating_add(2_048) {
        return (
            ModelCompatibility::Limited,
            format!(
                "RAM ajustada ({total_ram_mb} MB disponibles en total para ~{} MB requeridos).",
                estimated_ram_mb
            ),
        );
    }

    if has_gpu_accel && max_dedicated_vram_mb >= estimated_vram_mb.saturating_add(512) {
        let backend_label = match recommended_backend {
            ComputeBackend::Cuda => "CUDA",
            ComputeBackend::Vulkan => "Vulkan",
            ComputeBackend::DirectMl => "DirectML",
            ComputeBackend::Cpu => "CPU",
        };
        return (
            ModelCompatibility::Optimal,
            format!(
                "Fluido en tiempo real con aceleración {backend_label} ({max_dedicated_vram_mb} MB VRAM)."
            ),
        );
    }

    if engine == "sherpa-onnx" && cpu.has_avx2 && cpu.physical_cores >= 4 {
        return (
            ModelCompatibility::Optimal,
            format!(
                "Fluido en tiempo real en CPU ({} núcleos físicos con AVX2).",
                cpu.physical_cores
            ),
        );
    }

    if estimated_ram_mb <= 1_400 && cpu.has_avx2 && cpu.physical_cores >= 4 {
        return (
            ModelCompatibility::Optimal,
            "Modelo ligero apto para tiempo real incluso sin GPU dedicada.".to_string(),
        );
    }

    if cpu.has_avx2 && cpu.physical_cores >= 6 {
        return (
            ModelCompatibility::Compatible,
            "Ejecutable en CPU con AVX2; puede requerir mayor latencia en modelos grandes."
                .to_string(),
        );
    }

    (
        ModelCompatibility::Limited,
        "Sin GPU dedicada suficiente; recomendado solo para procesamiento offline.".to_string(),
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    fn sample_cpu(cores: usize, avx2: bool) -> CpuInfo {
        CpuInfo {
            brand: "AMD Ryzen Test".to_string(),
            physical_cores: cores,
            logical_cores: cores * 2,
            has_avx2: avx2,
            has_fma: avx2,
        }
    }

    #[test]
    fn detect_hardware_reports_valid_host_metrics() {
        let report = detect_hardware();
        assert!(report.cpu.physical_cores >= 1);
        assert!(report.cpu.logical_cores >= report.cpu.physical_cores);
        assert!(report.total_ram_mb > 0);
        assert!(report.available_backends.contains(&ComputeBackend::Cpu));
        assert!(!report.recommendations.is_empty());
    }

    #[test]
    fn rtx_cuda_24gb_marks_all_models_optimal() {
        let gpu = GpuInfo {
            name: "NVIDIA GeForce RTX 3090".to_string(),
            vendor: GpuVendor::Nvidia,
            vram_mb: 24_576,
            shared_memory_mb: 16_384,
            is_dedicated: true,
            supports_cuda: true,
            supports_vulkan: true,
            supports_directml: true,
        };
        let (backend, available) = select_backends(std::slice::from_ref(&gpu));
        assert_eq!(backend, ComputeBackend::Cuda);
        assert_eq!(
            available,
            vec![
                ComputeBackend::Cuda,
                ComputeBackend::Vulkan,
                ComputeBackend::DirectMl,
                ComputeBackend::Cpu,
            ]
        );

        let recs = build_recommendations(&sample_cpu(12, true), 32_768, &[gpu], backend);
        assert!(recs
            .iter()
            .all(|r| r.compatibility == ModelCompatibility::Optimal));
    }

    #[test]
    fn integrated_vulkan_4gb_evaluates_mixed_compatibility() {
        let gpu = GpuInfo {
            name: "AMD Radeon Graphics".to_string(),
            vendor: GpuVendor::Amd,
            vram_mb: 4_096,
            shared_memory_mb: 8_192,
            is_dedicated: true,
            supports_cuda: false,
            supports_vulkan: true,
            supports_directml: true,
        };
        let (backend, _) = select_backends(std::slice::from_ref(&gpu));
        assert_eq!(backend, ComputeBackend::Vulkan);

        let recs = build_recommendations(&sample_cpu(6, true), 16_384, &[gpu], backend);
        let turbo = recs
            .iter()
            .find(|r| r.id == "whisper-large-v3-turbo")
            .expect("turbo entry exists");
        assert_eq!(turbo.compatibility, ModelCompatibility::Optimal);
    }

    #[test]
    fn cpu_only_prefers_lightweight_and_sherpa_models() {
        let (backend, available) = select_backends(&[]);
        assert_eq!(backend, ComputeBackend::Cpu);
        assert_eq!(available, vec![ComputeBackend::Cpu]);

        let recs = build_recommendations(&sample_cpu(8, true), 16_384, &[], backend);
        let parakeet = recs
            .iter()
            .find(|r| r.id == "parakeet-tdt-0.6b-v3")
            .expect("parakeet entry exists");
        let small = recs
            .iter()
            .find(|r| r.id == "whisper-small")
            .expect("small entry exists");
        let turbo = recs
            .iter()
            .find(|r| r.id == "whisper-large-v3-turbo")
            .expect("turbo entry exists");

        assert_eq!(parakeet.compatibility, ModelCompatibility::Optimal);
        assert_eq!(small.compatibility, ModelCompatibility::Optimal);
        assert_eq!(turbo.compatibility, ModelCompatibility::Compatible);
    }
}
