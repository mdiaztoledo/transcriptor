use crate::error::AppError;

#[cfg(target_os = "windows")]
pub fn activate_process_loopback_client(
    target_pid: u32,
) -> Result<(windows::Win32::Media::Audio::IAudioClient, u32, u16, u16, bool), AppError> {
    use std::ffi::c_void;
    use std::sync::{Arc, Mutex};

    use windows::core::{implement, Interface, HRESULT, IUnknown, PROPVARIANT};
    use windows::Win32::Foundation::{CloseHandle, HANDLE, WAIT_OBJECT_0};
    use windows::Win32::Media::Audio::{
        ActivateAudioInterfaceAsync, IActivateAudioInterfaceAsyncOperation,
        IActivateAudioInterfaceCompletionHandler, IActivateAudioInterfaceCompletionHandler_Impl,
        IAudioClient, AUDCLNT_SHAREMODE_SHARED, AUDCLNT_STREAMFLAGS_EVENTCALLBACK,
        AUDCLNT_STREAMFLAGS_LOOPBACK, AUDIOCLIENT_ACTIVATION_PARAMS,
        AUDIOCLIENT_ACTIVATION_PARAMS_0, AUDIOCLIENT_ACTIVATION_TYPE_PROCESS_LOOPBACK,
        AUDIOCLIENT_PROCESS_LOOPBACK_PARAMS, PROCESS_LOOPBACK_MODE_INCLUDE_TARGET_PROCESS_TREE,
        VIRTUAL_AUDIO_DEVICE_PROCESS_LOOPBACK, WAVEFORMATEX,
    };
    use windows::Win32::System::Threading::{CreateEventW, SetEvent, WaitForSingleObject};

    use crate::audio::WAVE_FORMAT_IEEE_FLOAT;

    /// Stack-allocated VT_BLOB representation binary-compatible with `PROPVARIANT`.
    /// Using a raw struct avoids `PropVariantClear` calling `CoTaskMemFree` on stack memory.
    #[repr(C)]
    struct BlobPropVariant {
        vt: u16,
        w_reserved1: u16,
        w_reserved2: u16,
        w_reserved3: u16,
        cb_size: u32,
        _pad: u32,
        p_blob_data: *mut u8,
    }

    const _: () = assert!(
        std::mem::size_of::<BlobPropVariant>() == std::mem::size_of::<PROPVARIANT>()
    );
    const VT_BLOB: u16 = 65;

    struct SendAudioClient(IAudioClient);
    // SAFETY: The calling thread initializes COM with COINIT_MULTITHREADED (MTA),
    // and ActivateAudioInterfaceAsync invokes ActivateCompleted on an MTA thread.
    // Ownership is transferred once under Mutex + Win32 Event synchronization.
    unsafe impl Send for SendAudioClient {}
    unsafe impl Sync for SendAudioClient {}

    #[implement(IActivateAudioInterfaceCompletionHandler)]
    struct ActivationHandler {
        event_raw: usize,
        result: Arc<Mutex<Option<Result<SendAudioClient, String>>>>,
    }

    impl IActivateAudioInterfaceCompletionHandler_Impl for ActivationHandler_Impl {
        fn ActivateCompleted(
            &self,
            activateoperation: Option<&IActivateAudioInterfaceAsyncOperation>,
        ) -> windows::core::Result<()> {
            let outcome = match activateoperation {
                None => Err("La operación de Process Loopback no devolvió resultado.".to_string()),
                Some(op) => {
                    let mut hr = HRESULT(0);
                    let mut iface: Option<IUnknown> = None;
                    if let Err(err) = unsafe { op.GetActivateResult(&mut hr, &mut iface) } {
                        Err(format!(
                            "Error obteniendo resultado de Process Loopback ({err})."
                        ))
                    } else if hr.is_err() {
                        Err(format!(
                            "Windows rechazó la activación de Process Loopback ({hr:?})."
                        ))
                    } else if let Some(unknown) = iface {
                        unknown
                            .cast::<IAudioClient>()
                            .map(SendAudioClient)
                            .map_err(|err| {
                                format!("No se pudo convertir a IAudioClient ({err}).")
                            })
                    } else {
                        Err("No se recibió interfaz IAudioClient para el proceso.".to_string())
                    }
                }
            };

            if let Ok(mut guard) = self.result.lock() {
                *guard = Some(outcome);
            }
            unsafe {
                let _ = SetEvent(HANDLE(self.event_raw as *mut c_void));
            }
            Ok(())
        }
    }

    if target_pid == 0 {
        return Err(AppError::Audio(
            "Debes seleccionar un proceso válido (PID distinto de 0) para Process Loopback."
                .to_string(),
        ));
    }

    let _com = crate::audio::ComGuard::new()?;

    let event = unsafe { CreateEventW(None, false, false, None) }.map_err(|err| {
        AppError::Audio(format!(
            "No se pudo crear el evento de sincronización para Process Loopback ({err})."
        ))
    })?;

    struct EventGuard(HANDLE);
    impl Drop for EventGuard {
        fn drop(&mut self) {
            unsafe {
                let _ = CloseHandle(self.0);
            }
        }
    }
    let _event_guard = EventGuard(event);

    let mut activation_params = AUDIOCLIENT_ACTIVATION_PARAMS {
        ActivationType: AUDIOCLIENT_ACTIVATION_TYPE_PROCESS_LOOPBACK,
        Anonymous: AUDIOCLIENT_ACTIVATION_PARAMS_0 {
            ProcessLoopbackParams: AUDIOCLIENT_PROCESS_LOOPBACK_PARAMS {
                TargetProcessId: target_pid,
                ProcessLoopbackMode: PROCESS_LOOPBACK_MODE_INCLUDE_TARGET_PROCESS_TREE,
            },
        },
    };

    let blob_prop = BlobPropVariant {
        vt: VT_BLOB,
        w_reserved1: 0,
        w_reserved2: 0,
        w_reserved3: 0,
        cb_size: std::mem::size_of::<AUDIOCLIENT_ACTIVATION_PARAMS>() as u32,
        _pad: 0,
        p_blob_data: (&mut activation_params as *mut AUDIOCLIENT_ACTIVATION_PARAMS).cast::<u8>(),
    };

    let shared_result: Arc<Mutex<Option<Result<SendAudioClient, String>>>> =
        Arc::new(Mutex::new(None));
    let handler: IActivateAudioInterfaceCompletionHandler = ActivationHandler {
        event_raw: event.0 as usize,
        result: Arc::clone(&shared_result),
    }
    .into();

    let _operation = unsafe {
        ActivateAudioInterfaceAsync(
            VIRTUAL_AUDIO_DEVICE_PROCESS_LOOPBACK,
            &IAudioClient::IID,
            Some((&blob_prop as *const BlobPropVariant).cast::<PROPVARIANT>()),
            &handler,
        )
    }
    .map_err(|err| {
        AppError::Audio(format!(
            "No se pudo activar Windows 11 Process Loopback para el PID {target_pid} ({err})."
        ))
    })?;

    let wait_status = unsafe { WaitForSingleObject(event, 3_000) };
    if wait_status != WAIT_OBJECT_0 {
        return Err(AppError::Audio(format!(
            "Tiempo de espera agotado activando Process Loopback para el PID {target_pid}."
        )));
    }

    let SendAudioClient(client) = shared_result
        .lock()
        .map_err(|_| AppError::Audio("Error interno leyendo resultado de Process Loopback.".into()))?
        .take()
        .ok_or_else(|| {
            AppError::Audio("Process Loopback completó sin devolver IAudioClient.".to_string())
        })?
        .map_err(AppError::Audio)?;

    let sample_rate = 48_000_u32;
    let channels = 2_u16;
    let bits_per_sample = 32_u16;
    let block_align = channels * (bits_per_sample / 8);

    let wave_format = WAVEFORMATEX {
        wFormatTag: WAVE_FORMAT_IEEE_FLOAT,
        nChannels: channels,
        nSamplesPerSec: sample_rate,
        nAvgBytesPerSec: sample_rate * u32::from(block_align),
        nBlockAlign: block_align,
        wBitsPerSample: bits_per_sample,
        cbSize: 0,
    };

    // 100 ms buffer in 100-ns units.
    let buffer_duration_hns = 1_000_000_i64;
    let stream_flags = AUDCLNT_STREAMFLAGS_LOOPBACK | AUDCLNT_STREAMFLAGS_EVENTCALLBACK;

    unsafe {
        client.Initialize(
            AUDCLNT_SHAREMODE_SHARED,
            stream_flags,
            buffer_duration_hns,
            0,
            &wave_format,
            None,
        )
    }
    .map_err(|err| {
        AppError::Audio(format!(
            "No se pudo inicializar el flujo Process Loopback para PID {target_pid} ({err})."
        ))
    })?;

    Ok((client, sample_rate, channels, bits_per_sample, true))
}
