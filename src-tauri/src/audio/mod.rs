pub mod capture;
pub mod codec;
pub mod devices;
pub mod importer;
pub mod process_loopback;
pub mod resampler;
pub mod vad;

use serde::{Deserialize, Serialize};

use crate::error::AppError;

pub const TARGET_SAMPLE_RATE: u32 = 16_000;
pub const WAVE_FORMAT_PCM: u16 = 1;
pub const WAVE_FORMAT_IEEE_FLOAT: u16 = 3;
pub const WAVE_FORMAT_EXTENSIBLE: u16 = 0xFFFE;

#[cfg(target_os = "windows")]
pub const KSDATAFORMAT_SUBTYPE_PCM: windows::core::GUID =
    windows::core::GUID::from_u128(0x00000001_0000_0010_8000_00aa00389b71);

#[cfg(target_os = "windows")]
pub const KSDATAFORMAT_SUBTYPE_IEEE_FLOAT: windows::core::GUID =
    windows::core::GUID::from_u128(0x00000003_0000_0010_8000_00aa00389b71);

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum AudioChannel {
    Mic,
    Loopback,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum CaptureMode {
    Dual,
    ProcessLoopback,
    SystemLoopback,
    MicOnly,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct AudioDeviceInfo {
    pub id: String,
    pub name: String,
    pub is_default: bool,
    pub is_input: bool,
    pub sample_rate: u32,
    pub channels: u16,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct AudioProcessInfo {
    pub pid: u32,
    pub name: String,
    pub display_name: String,
    pub is_active: bool,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct AudioDevicesSnapshot {
    pub inputs: Vec<AudioDeviceInfo>,
    pub outputs: Vec<AudioDeviceInfo>,
    pub processes: Vec<AudioProcessInfo>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct CaptureConfig {
    pub mode: CaptureMode,
    pub mic_device_id: Option<String>,
    pub loopback_device_id: Option<String>,
    pub target_pid: Option<u32>,
    pub include_mic_with_process: bool,
}

impl Default for CaptureConfig {
    fn default() -> Self {
        Self {
            mode: CaptureMode::Dual,
            mic_device_id: None,
            loopback_device_id: None,
            target_pid: None,
            include_mic_with_process: true,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct AudioLevelsEvent {
    pub mic_rms: f32,
    pub mic_peak: f32,
    pub loopback_rms: f32,
    pub loopback_peak: f32,
    pub cross_echo_detected: bool,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct AudioDeviceChangeEvent {
    pub kind: String,
    pub message: String,
    pub device_id: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct AudioCaptureStatus {
    pub active: bool,
    pub mode: CaptureMode,
    pub mic_device_name: Option<String>,
    pub loopback_label: Option<String>,
    pub hot_swap_count: u32,
    pub cross_echo_detected: bool,
}

#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct WavTestReport {
    pub mic_wav_path: Option<String>,
    pub loopback_wav_path: Option<String>,
    pub mic_samples: usize,
    pub loopback_samples: usize,
    pub mic_duration_ms: u64,
    pub loopback_duration_ms: u64,
    pub mic_peak: f32,
    pub loopback_peak: f32,
    pub sample_rate: u32,
}

#[derive(Debug, Clone)]
pub struct RawAudioChunk {
    pub channel: AudioChannel,
    pub samples_mono: Vec<f32>,
    pub sample_rate: u32,
    /// When WASAPI delivered the packet. Stamped on the capture thread so a busy
    /// resampler thread never makes a delay look like a gap in the audio.
    pub captured_at: std::time::Instant,
}

/// Decodes raw interleaved PCM/IEEE-float bytes into clamped mono `f32` samples.
pub fn decode_pcm_to_mono_f32(
    bytes: &[u8],
    channels: usize,
    bits_per_sample: u16,
    is_float: bool,
) -> Vec<f32> {
    if bytes.is_empty() || channels == 0 {
        return Vec::new();
    }

    let bytes_per_sample = usize::from(bits_per_sample / 8);
    if bytes_per_sample == 0 {
        return Vec::new();
    }

    let frame_size = bytes_per_sample * channels;
    if frame_size == 0 {
        return Vec::new();
    }

    let frame_count = bytes.len() / frame_size;
    let mut mono = Vec::with_capacity(frame_count);
    let inv_channels = 1.0 / (channels as f32);

    for frame_idx in 0..frame_count {
        let frame_offset = frame_idx * frame_size;
        let mut sum = 0.0_f32;

        for ch in 0..channels {
            let sample_offset = frame_offset + ch * bytes_per_sample;
            let sample = match (is_float, bits_per_sample) {
                (true, 32) => {
                    let slice = &bytes[sample_offset..sample_offset + 4];
                    let val = f32::from_le_bytes([slice[0], slice[1], slice[2], slice[3]]);
                    if val.is_finite() {
                        val
                    } else {
                        0.0
                    }
                }
                (false, 16) => {
                    let slice = &bytes[sample_offset..sample_offset + 2];
                    let val = i16::from_le_bytes([slice[0], slice[1]]);
                    f32::from(val) / 32_768.0
                }
                (false, 24) => {
                    let b0 = bytes[sample_offset] as i32;
                    let b1 = (bytes[sample_offset + 1] as i32) << 8;
                    let b2 = (bytes[sample_offset + 2] as i8 as i32) << 16;
                    let val = b0 | b1 | b2;
                    (val as f32) / 8_388_608.0
                }
                (false, 32) => {
                    let slice = &bytes[sample_offset..sample_offset + 4];
                    let val = i32::from_le_bytes([slice[0], slice[1], slice[2], slice[3]]);
                    (val as f64 / 2_147_483_648.0) as f32
                }
                _ => 0.0,
            };
            sum += sample;
        }

        mono.push((sum * inv_channels).clamp(-1.0, 1.0));
    }

    mono
}

/// RAII guard for COM initialization on dedicated audio OS threads.
#[cfg(target_os = "windows")]
pub struct ComGuard {
    should_uninit: bool,
}

#[cfg(target_os = "windows")]
impl ComGuard {
    pub fn new() -> Result<Self, AppError> {
        use windows::Win32::Foundation::RPC_E_CHANGED_MODE;
        use windows::Win32::System::Com::{CoInitializeEx, COINIT_MULTITHREADED};

        let hr = unsafe { CoInitializeEx(None, COINIT_MULTITHREADED) };
        if hr.is_ok() {
            Ok(Self {
                should_uninit: true,
            })
        } else if hr == RPC_E_CHANGED_MODE {
            Ok(Self {
                should_uninit: false,
            })
        } else {
            Err(AppError::Audio(format!(
                "No se pudo inicializar COM para captura de audio ({hr:?})."
            )))
        }
    }
}

#[cfg(target_os = "windows")]
impl Drop for ComGuard {
    fn drop(&mut self) {
        if self.should_uninit {
            unsafe {
                windows::Win32::System::Com::CoUninitialize();
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn decodes_16bit_stereo_to_clamped_mono() {
        let mut bytes = Vec::new();
        // Frame 1: L = 16384 (~0.5), R = 16384 (~0.5) => ~0.5
        bytes.extend_from_slice(&16_384_i16.to_le_bytes());
        bytes.extend_from_slice(&16_384_i16.to_le_bytes());
        // Frame 2: L = -32768 (-1.0), R = 32767 (~1.0) => ~0.0
        bytes.extend_from_slice(&(-32_768_i16).to_le_bytes());
        bytes.extend_from_slice(&32_767_i16.to_le_bytes());

        let mono = decode_pcm_to_mono_f32(&bytes, 2, 16, false);
        assert_eq!(mono.len(), 2);
        assert!((mono[0] - 0.5).abs() < 0.001);
        assert!(mono[1].abs() < 0.001);
    }

    #[test]
    fn decodes_32bit_float_handles_nan_and_clamps() {
        let mut bytes = Vec::new();
        bytes.extend_from_slice(&1.5_f32.to_le_bytes());
        bytes.extend_from_slice(&1.5_f32.to_le_bytes());
        bytes.extend_from_slice(&f32::NAN.to_le_bytes());
        bytes.extend_from_slice(&0.4_f32.to_le_bytes());

        let mono = decode_pcm_to_mono_f32(&bytes, 2, 32, true);
        assert_eq!(mono.len(), 2);
        assert_eq!(mono[0], 1.0);
        assert!((mono[1] - 0.2).abs() < 0.001);
    }
}
