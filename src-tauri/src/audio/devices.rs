use std::collections::HashMap;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;
use std::thread::JoinHandle;

use crossbeam_channel::Sender;
use sysinfo::{ProcessRefreshKind, ProcessesToUpdate, RefreshKind, System};

use crate::audio::{AudioDeviceInfo, AudioDevicesSnapshot, AudioProcessInfo};
use crate::error::AppError;

#[derive(Debug, Clone)]
pub enum HotSwapSignal {
    DefaultDeviceChanged {
        is_input: bool,
        device_id: Option<String>,
    },
    DeviceStateChanged {
        device_id: String,
        state: u32,
    },
    DeviceAdded {
        device_id: String,
    },
    DeviceRemoved {
        device_id: String,
    },
}

/// Enumerates active input devices, output devices, and active audio processes.
pub fn list_audio_sources() -> Result<AudioDevicesSnapshot, AppError> {
    let (inputs, outputs) = list_audio_devices()?;
    let processes = list_audio_processes()?;
    Ok(AudioDevicesSnapshot {
        inputs,
        outputs,
        processes,
    })
}

#[cfg(target_os = "windows")]
pub fn list_audio_devices() -> Result<(Vec<AudioDeviceInfo>, Vec<AudioDeviceInfo>), AppError> {
    use windows::Win32::Media::Audio::{
        eCapture, eRender, IMMDeviceEnumerator, MMDeviceEnumerator,
    };
    use windows::Win32::System::Com::{CoCreateInstance, CLSCTX_ALL};

    let _com = crate::audio::ComGuard::new()?;

    let enumerator: IMMDeviceEnumerator =
        unsafe { CoCreateInstance(&MMDeviceEnumerator, None, CLSCTX_ALL) }.map_err(|err| {
            AppError::Audio(format!(
                "No se pudo crear el enumerador de dispositivos de audio ({err})."
            ))
        })?;

    let inputs = enumerate_flow(&enumerator, eCapture, true)?;
    let outputs = enumerate_flow(&enumerator, eRender, false)?;

    Ok((inputs, outputs))
}

#[cfg(not(target_os = "windows"))]
pub fn list_audio_devices() -> Result<(Vec<AudioDeviceInfo>, Vec<AudioDeviceInfo>), AppError> {
    Ok((Vec::new(), Vec::new()))
}

#[cfg(target_os = "windows")]
fn enumerate_flow(
    enumerator: &windows::Win32::Media::Audio::IMMDeviceEnumerator,
    flow: windows::Win32::Media::Audio::EDataFlow,
    is_input: bool,
) -> Result<Vec<AudioDeviceInfo>, AppError> {
    use windows::Win32::Devices::FunctionDiscovery::PKEY_Device_FriendlyName;
    use windows::Win32::Media::Audio::{eConsole, IAudioClient, DEVICE_STATE_ACTIVE};
    use windows::Win32::System::Com::{CoTaskMemFree, CLSCTX_ALL, STGM_READ};

    let default_id = unsafe { enumerator.GetDefaultAudioEndpoint(flow, eConsole) }
        .ok()
        .and_then(|dev| read_device_id(&dev));

    let collection = unsafe { enumerator.EnumAudioEndpoints(flow, DEVICE_STATE_ACTIVE) }.map_err(
        |err| {
            AppError::Audio(format!(
                "No se pudieron enumerar los dispositivos de audio activos ({err})."
            ))
        },
    )?;

    let count = unsafe { collection.GetCount() }.unwrap_or(0);
    let mut devices = Vec::with_capacity(count as usize);

    for idx in 0..count {
        let Ok(device) = (unsafe { collection.Item(idx) }) else {
            continue;
        };
        let Some(id) = read_device_id(&device) else {
            continue;
        };

        let name = unsafe { device.OpenPropertyStore(STGM_READ) }
            .ok()
            .and_then(|store| unsafe { store.GetValue(&PKEY_Device_FriendlyName) }.ok())
            .map(|prop| prop.to_string())
            .filter(|s| !s.trim().is_empty())
            .unwrap_or_else(|| {
                if is_input {
                    format!("Micrófono {}", idx + 1)
                } else {
                    format!("Salida de audio {}", idx + 1)
                }
            });

        let (sample_rate, channels) =
            unsafe { device.Activate::<IAudioClient>(CLSCTX_ALL, None) }
                .ok()
                .and_then(|client| unsafe { client.GetMixFormat() }.ok())
                .map(|fmt_ptr| {
                    let (sr, ch) = unsafe { ((*fmt_ptr).nSamplesPerSec, (*fmt_ptr).nChannels) };
                    unsafe { CoTaskMemFree(Some(fmt_ptr as *const _)) };
                    (sr, ch)
                })
                .unwrap_or((48_000, 2));

        let is_default = default_id.as_deref() == Some(id.as_str());
        devices.push(AudioDeviceInfo {
            id,
            name,
            is_default,
            is_input,
            sample_rate,
            channels,
        });
    }

    devices.sort_by(|a, b| b.is_default.cmp(&a.is_default).then_with(|| a.name.cmp(&b.name)));
    Ok(devices)
}

#[cfg(target_os = "windows")]
pub fn read_device_id(device: &windows::Win32::Media::Audio::IMMDevice) -> Option<String> {
    let pwstr = unsafe { device.GetId() }.ok()?;
    let id = unsafe { pwstr.to_string() }.ok();
    unsafe {
        windows::Win32::System::Com::CoTaskMemFree(Some(pwstr.0 as *const _));
    }
    id.filter(|s| !s.is_empty())
}

#[cfg(target_os = "windows")]
pub fn list_audio_processes() -> Result<Vec<AudioProcessInfo>, AppError> {
    use windows::core::Interface;
    use windows::Win32::Media::Audio::{
        eRender, AudioSessionStateActive, IAudioSessionControl2, IAudioSessionManager2,
        IMMDeviceEnumerator, MMDeviceEnumerator, DEVICE_STATE_ACTIVE,
    };
    use windows::Win32::System::Com::{CoCreateInstance, CLSCTX_ALL};

    let _com = crate::audio::ComGuard::new()?;

    let enumerator: IMMDeviceEnumerator =
        unsafe { CoCreateInstance(&MMDeviceEnumerator, None, CLSCTX_ALL) }.map_err(|err| {
            AppError::Audio(format!(
                "No se pudo acceder a las sesiones de audio del sistema ({err})."
            ))
        })?;

    let collection = unsafe { enumerator.EnumAudioEndpoints(eRender, DEVICE_STATE_ACTIVE) }
        .map_err(|err| {
            AppError::Audio(format!(
                "No se pudieron consultar los dispositivos de reproducción ({err})."
            ))
        })?;

    let mut pid_active: HashMap<u32, bool> = HashMap::new();
    let dev_count = unsafe { collection.GetCount() }.unwrap_or(0);

    for dev_idx in 0..dev_count {
        let Ok(device) = (unsafe { collection.Item(dev_idx) }) else {
            continue;
        };
        let Ok(manager) = (unsafe { device.Activate::<IAudioSessionManager2>(CLSCTX_ALL, None) })
        else {
            continue;
        };
        let Ok(session_enum) = (unsafe { manager.GetSessionEnumerator() }) else {
            continue;
        };
        let session_count = unsafe { session_enum.GetCount() }.unwrap_or(0);

        for s_idx in 0..session_count {
            let Ok(control) = (unsafe { session_enum.GetSession(s_idx) }) else {
                continue;
            };
            let Ok(control2) = control.cast::<IAudioSessionControl2>() else {
                continue;
            };
            let Ok(pid) = (unsafe { control2.GetProcessId() }) else {
                continue;
            };
            if pid == 0 {
                continue;
            }
            let is_active = unsafe { control.GetState() }
                .map(|state| state == AudioSessionStateActive)
                .unwrap_or(false);

            pid_active
                .entry(pid)
                .and_modify(|active| *active = *active || is_active)
                .or_insert(is_active);
        }
    }

    let mut sys = System::new_with_specifics(
        RefreshKind::nothing().with_processes(ProcessRefreshKind::nothing()),
    );
    sys.refresh_processes(ProcessesToUpdate::All, true);

    let mut result = Vec::with_capacity(pid_active.len());
    for (pid, is_active) in pid_active {
        let sys_pid = sysinfo::Pid::from_u32(pid);
        let exe_name = sys
            .process(sys_pid)
            .map(|p| p.name().to_string_lossy().into_owned())
            .filter(|n| !n.is_empty())
            .unwrap_or_else(|| format!("proceso-{pid}.exe"));

        let display_name = friendly_process_name(&exe_name);
        result.push(AudioProcessInfo {
            pid,
            name: exe_name,
            display_name,
            is_active,
        });
    }

    result.sort_by(|a, b| {
        b.is_active
            .cmp(&a.is_active)
            .then_with(|| a.display_name.cmp(&b.display_name))
            .then_with(|| a.pid.cmp(&b.pid))
    });

    Ok(result)
}

#[cfg(not(target_os = "windows"))]
pub fn list_audio_processes() -> Result<Vec<AudioProcessInfo>, AppError> {
    Ok(Vec::new())
}

fn friendly_process_name(exe_name: &str) -> String {
    let lower = exe_name.to_ascii_lowercase();
    match lower.as_str() {
        "ms-teams.exe" | "teams.exe" => "Microsoft Teams".to_string(),
        "zoom.exe" => "Zoom".to_string(),
        "chrome.exe" => "Google Chrome".to_string(),
        "msedge.exe" => "Microsoft Edge".to_string(),
        "firefox.exe" => "Mozilla Firefox".to_string(),
        "slack.exe" => "Slack".to_string(),
        "discord.exe" => "Discord".to_string(),
        "vlc.exe" => "VLC Media Player".to_string(),
        "spotify.exe" => "Spotify".to_string(),
        _ => exe_name
            .strip_suffix(".exe")
            .or_else(|| exe_name.strip_suffix(".EXE"))
            .unwrap_or(exe_name)
            .to_string(),
    }
}

/// Watches Windows endpoint changes via `IMMNotificationClient` on a dedicated OS thread.
pub struct DeviceHotSwapWatcher {
    stop: Arc<AtomicBool>,
    handle: Option<JoinHandle<()>>,
}

impl DeviceHotSwapWatcher {
    #[cfg(target_os = "windows")]
    pub fn start(signal_tx: Sender<HotSwapSignal>) -> Result<Self, AppError> {
        let stop = Arc::new(AtomicBool::new(false));
        let stop_thread = Arc::clone(&stop);

        let (ready_tx, ready_rx) = crossbeam_channel::bounded::<Result<(), String>>(1);

        let handle = std::thread::Builder::new()
            .name("wasapi-hotswap-watcher".to_string())
            .spawn(move || {
                run_watcher_loop(stop_thread, signal_tx, ready_tx);
            })
            .map_err(|err| {
                AppError::Audio(format!(
                    "No se pudo iniciar el hilo de supervisión de dispositivos ({err})."
                ))
            })?;

        match ready_rx.recv() {
            Ok(Ok(())) => Ok(Self {
                stop,
                handle: Some(handle),
            }),
            Ok(Err(msg)) => {
                stop.store(true, Ordering::Release);
                let _ = handle.join();
                Err(AppError::Audio(msg))
            }
            Err(_) => {
                stop.store(true, Ordering::Release);
                let _ = handle.join();
                Err(AppError::Audio(
                    "El hilo de supervisión de dispositivos se cerró inesperadamente.".to_string(),
                ))
            }
        }
    }

    #[cfg(not(target_os = "windows"))]
    pub fn start(_signal_tx: Sender<HotSwapSignal>) -> Result<Self, AppError> {
        Ok(Self {
            stop: Arc::new(AtomicBool::new(false)),
            handle: None,
        })
    }
}

impl Drop for DeviceHotSwapWatcher {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::Release);
        if let Some(handle) = self.handle.take() {
            let _ = handle.join();
        }
    }
}

#[cfg(target_os = "windows")]
#[windows::core::implement(windows::Win32::Media::Audio::IMMNotificationClient)]
struct NotificationClient {
    tx: Sender<HotSwapSignal>,
}

#[cfg(target_os = "windows")]
impl windows::Win32::Media::Audio::IMMNotificationClient_Impl for NotificationClient_Impl {
    fn OnDeviceStateChanged(
        &self,
        pwstrdeviceid: &windows::core::PCWSTR,
        dwnewstate: windows::Win32::Media::Audio::DEVICE_STATE,
    ) -> windows::core::Result<()> {
        let device_id = unsafe { pwstrdeviceid.to_string() }.unwrap_or_default();
        let _ = self.tx.try_send(HotSwapSignal::DeviceStateChanged {
            device_id,
            state: dwnewstate.0,
        });
        Ok(())
    }

    fn OnDeviceAdded(&self, pwstrdeviceid: &windows::core::PCWSTR) -> windows::core::Result<()> {
        let device_id = unsafe { pwstrdeviceid.to_string() }.unwrap_or_default();
        let _ = self.tx.try_send(HotSwapSignal::DeviceAdded { device_id });
        Ok(())
    }

    fn OnDeviceRemoved(&self, pwstrdeviceid: &windows::core::PCWSTR) -> windows::core::Result<()> {
        let device_id = unsafe { pwstrdeviceid.to_string() }.unwrap_or_default();
        let _ = self
            .tx
            .try_send(HotSwapSignal::DeviceRemoved { device_id });
        Ok(())
    }

    fn OnDefaultDeviceChanged(
        &self,
        flow: windows::Win32::Media::Audio::EDataFlow,
        role: windows::Win32::Media::Audio::ERole,
        pwstrdefaultdeviceid: &windows::core::PCWSTR,
    ) -> windows::core::Result<()> {
        use windows::Win32::Media::Audio::{eCapture, eConsole};
        if role != eConsole {
            return Ok(());
        }
        let device_id = if pwstrdefaultdeviceid.is_null() {
            None
        } else {
            unsafe { pwstrdefaultdeviceid.to_string() }
                .ok()
                .filter(|s| !s.is_empty())
        };
        let _ = self.tx.try_send(HotSwapSignal::DefaultDeviceChanged {
            is_input: flow == eCapture,
            device_id,
        });
        Ok(())
    }

    fn OnPropertyValueChanged(
        &self,
        _pwstrdeviceid: &windows::core::PCWSTR,
        _key: &windows::Win32::UI::Shell::PropertiesSystem::PROPERTYKEY,
    ) -> windows::core::Result<()> {
        Ok(())
    }
}

#[cfg(target_os = "windows")]
fn run_watcher_loop(
    stop: Arc<AtomicBool>,
    signal_tx: Sender<HotSwapSignal>,
    ready_tx: Sender<Result<(), String>>,
) {
    use windows::Win32::Media::Audio::{
        IMMDeviceEnumerator, IMMNotificationClient, MMDeviceEnumerator,
    };
    use windows::Win32::System::Com::{CoCreateInstance, CLSCTX_ALL};

    let Ok(_com) = crate::audio::ComGuard::new() else {
        let _ = ready_tx.send(Err(
            "No se pudo inicializar COM en el supervisor de dispositivos.".to_string(),
        ));
        return;
    };

    let enumerator: IMMDeviceEnumerator =
        match unsafe { CoCreateInstance(&MMDeviceEnumerator, None, CLSCTX_ALL) } {
            Ok(e) => e,
            Err(err) => {
                let _ = ready_tx.send(Err(format!(
                    "No se pudo registrar IMMDeviceEnumerator para hot-swap ({err})."
                )));
                return;
            }
        };

    let client: IMMNotificationClient = NotificationClient { tx: signal_tx }.into();
    if let Err(err) = unsafe { enumerator.RegisterEndpointNotificationCallback(&client) } {
        let _ = ready_tx.send(Err(format!(
            "No se pudo registrar IMMNotificationClient ({err})."
        )));
        return;
    }

    let _ = ready_tx.send(Ok(()));

    while !stop.load(Ordering::Acquire) {
        std::thread::sleep(std::time::Duration::from_millis(50));
    }

    let _ = unsafe { enumerator.UnregisterEndpointNotificationCallback(&client) };
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn enumerates_host_audio_sources_without_error() {
        let snapshot = list_audio_sources().expect("list_audio_sources succeeds on Windows 11");
        // Verify structured snapshot fields are valid (inputs/outputs may vary on headless setups).
        for dev in snapshot.inputs.iter().chain(snapshot.outputs.iter()) {
            assert!(!dev.id.is_empty());
            assert!(!dev.name.is_empty());
            assert!(dev.sample_rate > 0);
        }
    }

    #[test]
    fn hot_swap_watcher_registers_and_drops_cleanly() {
        let (tx, _rx) = crossbeam_channel::bounded(16);
        let watcher = DeviceHotSwapWatcher::start(tx).expect("IMMNotificationClient registers");
        std::thread::sleep(std::time::Duration::from_millis(60));
        drop(watcher);
    }
}
