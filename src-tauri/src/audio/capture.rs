use std::collections::VecDeque;
use std::fs::File;
use std::io::BufWriter;
use std::path::Path;
use std::sync::atomic::{AtomicBool, AtomicU32, AtomicU64, Ordering};
use std::sync::{Arc, Mutex};
use std::thread::JoinHandle;
use std::time::{Duration, Instant};

use crossbeam_channel::{Receiver, Sender};
use hound::{SampleFormat, WavSpec, WavWriter};
use tauri::{AppHandle, Emitter};
use tracing::{info, warn};

use crate::audio::devices::{DeviceHotSwapWatcher, HotSwapSignal};
use crate::audio::resampler::AudioResampler;
use crate::audio::{
    AudioCaptureStatus, AudioChannel, AudioDeviceChangeEvent, AudioLevelsEvent, CaptureConfig,
    CaptureMode, RawAudioChunk, WavTestReport, TARGET_SAMPLE_RATE,
};
use crate::error::AppError;

const RAW_CHANNEL_CAPACITY: usize = 1_024;
const NOTICE_CHANNEL_CAPACITY: usize = 32;
const HOTSWAP_CHANNEL_CAPACITY: usize = 64;
/// Ten updates a second are smooth enough for a level bar.
const LEVELS_EMIT_INTERVAL: Duration = Duration::from_millis(100);
/// The echo check is a cross-correlation: twice a second is plenty for a warning.
const ECHO_EVAL_INTERVAL: Duration = Duration::from_millis(500);
/// Below this peak a channel counts as silent (about -54 dBFS: a live microphone's own
/// noise is above it, a wrong or disconnected device gives zeros).
const ACTIVITY_PEAK: f32 = 0.002;
/// No audio at all on any channel for this long at the start of a recording: most likely
/// the wrong devices were chosen, so it is said early, while it is cheap to fix.
pub const EARLY_SILENCE: Duration = Duration::from_secs(20);
/// Later on, meetings have pauses; only a long, complete silence is worth a warning.
pub const LATE_SILENCE: Duration = Duration::from_secs(120);
/// The start window in which the early threshold applies.
const EARLY_WINDOW: Duration = Duration::from_secs(90);

struct WavStats {
    mic_samples: usize,
    loopback_samples: usize,
    mic_peak: f32,
    loopback_peak: f32,
}

struct WavSinks {
    mic_writer: Option<WavWriter<BufWriter<File>>>,
    loopback_writer: Option<WavWriter<BufWriter<File>>>,
    stats: Arc<Mutex<WavStats>>,
}

#[derive(Debug, Clone)]
pub struct ResampledAudioChunk {
    pub channel: AudioChannel,
    pub samples_16k: Vec<f32>,
    pub timestamp_ms: u64,
}

#[derive(Debug, Clone)]
enum StreamNotice {
    HotSwapRecovered {
        channel: AudioChannel,
        message: String,
        device_id: Option<String>,
    },
    StreamError {
        channel: AudioChannel,
        message: String,
    },
}

struct ActiveSession {
    config: CaptureConfig,
    stop: Arc<AtomicBool>,
    hot_swap_count: Arc<AtomicU32>,
    cross_echo_detected: Arc<AtomicBool>,
    mic_label: Arc<Mutex<Option<String>>>,
    loopback_label: Arc<Mutex<Option<String>>>,
    _watcher: DeviceHotSwapWatcher,
    handles: Vec<JoinHandle<()>>,
}

/// Manages WASAPI capture threads, resampling, hot-swap recovery, and test WAV recording.
pub struct AudioManager {
    session: Mutex<Option<ActiveSession>>,
    /// The level bars are on screen. While off, levels are not computed nor sent.
    levels_on: Arc<AtomicBool>,
    /// Used for events of captures started without a handle (the live pipeline).
    app: Mutex<Option<AppHandle>>,
}

impl Default for AudioManager {
    fn default() -> Self {
        Self::new()
    }
}

impl AudioManager {
    pub fn new() -> Self {
        Self {
            session: Mutex::new(None),
            levels_on: Arc::new(AtomicBool::new(false)),
            app: Mutex::new(None),
        }
    }

    pub fn set_app_handle(&self, app: AppHandle) {
        if let Ok(mut g) = self.app.lock() {
            *g = Some(app);
        }
    }

    /// Turns the level bars on or off; takes effect within one block of audio.
    pub fn set_levels_enabled(&self, on: bool) {
        self.levels_on.store(on, Ordering::Release);
    }

    fn app_or_default(&self, app: Option<AppHandle>) -> Option<AppHandle> {
        app.or_else(|| self.app.lock().ok().and_then(|g| g.clone()))
    }

    pub fn start_monitoring(
        &self,
        config: CaptureConfig,
        app: Option<AppHandle>,
    ) -> Result<AudioCaptureStatus, AppError> {
        self.start_with_sink(config, app, None)
    }

    pub fn start_with_sink(
        &self,
        config: CaptureConfig,
        app: Option<AppHandle>,
        pcm_tx: Option<Sender<ResampledAudioChunk>>,
    ) -> Result<AudioCaptureStatus, AppError> {
        self.stop()?;
        let app = self.app_or_default(app);
        let session = spawn_capture_session(config, app, None, pcm_tx, Arc::clone(&self.levels_on))?;
        let status = session_to_status(&session);

        let mut guard = self.session.lock().map_err(|_| {
            AppError::Audio("No se pudo guardar el estado de captura de audio.".to_string())
        })?;
        *guard = Some(session);
        Ok(status)
    }

    pub fn stop(&self) -> Result<AudioCaptureStatus, AppError> {
        let existing = {
            let mut guard = self.session.lock().map_err(|_| {
                AppError::Audio("No se pudo acceder al estado de captura de audio.".to_string())
            })?;
            guard.take()
        };

        if let Some(mut session) = existing {
            session.stop.store(true, Ordering::Release);
            for handle in session.handles.drain(..) {
                let _ = handle.join();
            }
            return Ok(AudioCaptureStatus {
                active: false,
                mode: session.config.mode,
                mic_device_name: session.mic_label.lock().ok().and_then(|g| g.clone()),
                loopback_label: session.loopback_label.lock().ok().and_then(|g| g.clone()),
                hot_swap_count: session.hot_swap_count.load(Ordering::Acquire),
                cross_echo_detected: false,
            });
        }

        Ok(AudioCaptureStatus {
            active: false,
            mode: CaptureMode::Dual,
            mic_device_name: None,
            loopback_label: None,
            hot_swap_count: 0,
            cross_echo_detected: false,
        })
    }

    pub fn status(&self) -> AudioCaptureStatus {
        let Ok(guard) = self.session.lock() else {
            return AudioCaptureStatus {
                active: false,
                mode: CaptureMode::Dual,
                mic_device_name: None,
                loopback_label: None,
                hot_swap_count: 0,
                cross_echo_detected: false,
            };
        };

        match guard.as_ref() {
            Some(session) => session_to_status(session),
            None => AudioCaptureStatus {
                active: false,
                mode: CaptureMode::Dual,
                mic_device_name: None,
                loopback_label: None,
                hot_swap_count: 0,
                cross_echo_detected: false,
            },
        }
    }

    /// Captures real audio for `duration_secs` and writes 16 kHz mono WAV files per active channel.
    pub fn record_test_wavs(
        &self,
        config: CaptureConfig,
        output_dir: &Path,
        duration_secs: u64,
        app: Option<AppHandle>,
    ) -> Result<WavTestReport, AppError> {
        self.stop()?;
        std::fs::create_dir_all(output_dir)?;

        let (need_mic, need_loopback) = channels_for_config(&config);
        if !need_mic && !need_loopback {
            return Err(AppError::Audio(
                "La configuración seleccionada no tiene ningún canal de audio activo.".to_string(),
            ));
        }

        let spec = WavSpec {
            channels: 1,
            sample_rate: TARGET_SAMPLE_RATE,
            bits_per_sample: 16,
            sample_format: SampleFormat::Int,
        };

        let mic_path = need_mic.then(|| output_dir.join("mic_test.wav"));
        let loopback_path = need_loopback.then(|| output_dir.join("loopback_test.wav"));

        let mic_writer = match mic_path.as_ref() {
            Some(path) => Some(WavWriter::create(path, spec).map_err(|err| {
                AppError::Audio(format!("No se pudo crear {}: {err}", path.display()))
            })?),
            None => None,
        };

        let loopback_writer = match loopback_path.as_ref() {
            Some(path) => Some(WavWriter::create(path, spec).map_err(|err| {
                AppError::Audio(format!("No se pudo crear {}: {err}", path.display()))
            })?),
            None => None,
        };

        let stats = Arc::new(Mutex::new(WavStats {
            mic_samples: 0,
            loopback_samples: 0,
            mic_peak: 0.0,
            loopback_peak: 0.0,
        }));

        let sinks = WavSinks {
            mic_writer,
            loopback_writer,
            stats: Arc::clone(&stats),
        };

        // The test exists to look at the levels, so they are always on for it.
        let mut session = spawn_capture_session(config, app, Some(sinks), None, Arc::new(AtomicBool::new(true)))?;
        {
            let mut guard = self.session.lock().map_err(|_| {
                AppError::Audio("No se pudo almacenar la sesión de prueba WAV.".to_string())
            })?;
            // Wait inside this call instead of exposing a half-finished test session,
            // while still allowing `stop()` if needed.
            drop(guard.take());
        }

        let deadline = Instant::now() + Duration::from_secs(duration_secs.max(1));
        while Instant::now() < deadline && !session.stop.load(Ordering::Acquire) {
            std::thread::sleep(Duration::from_millis(50));
        }

        session.stop.store(true, Ordering::Release);
        for handle in session.handles.drain(..) {
            let _ = handle.join();
        }

        let final_stats = stats
            .lock()
            .map_err(|_| AppError::Audio("No se pudieron leer las estadísticas WAV.".to_string()))?;

        let mic_duration_ms = samples_to_duration_ms(final_stats.mic_samples);
        let loopback_duration_ms = samples_to_duration_ms(final_stats.loopback_samples);

        Ok(WavTestReport {
            mic_wav_path: mic_path.map(|p| p.to_string_lossy().into_owned()),
            loopback_wav_path: loopback_path.map(|p| p.to_string_lossy().into_owned()),
            mic_samples: final_stats.mic_samples,
            loopback_samples: final_stats.loopback_samples,
            mic_duration_ms,
            loopback_duration_ms,
            mic_peak: final_stats.mic_peak,
            loopback_peak: final_stats.loopback_peak,
            sample_rate: TARGET_SAMPLE_RATE,
        })
    }
}

fn samples_to_duration_ms(samples: usize) -> u64 {
    ((samples as u64) * 1_000) / u64::from(TARGET_SAMPLE_RATE)
}

fn session_to_status(session: &ActiveSession) -> AudioCaptureStatus {
    AudioCaptureStatus {
        active: !session.stop.load(Ordering::Acquire),
        mode: session.config.mode,
        mic_device_name: session.mic_label.lock().ok().and_then(|g| g.clone()),
        loopback_label: session.loopback_label.lock().ok().and_then(|g| g.clone()),
        hot_swap_count: session.hot_swap_count.load(Ordering::Acquire),
        cross_echo_detected: session.cross_echo_detected.load(Ordering::Acquire),
    }
}

fn channels_for_config(config: &CaptureConfig) -> (bool, bool) {
    match config.mode {
        CaptureMode::Dual => (true, true),
        CaptureMode::ProcessLoopback => (config.include_mic_with_process, true),
        CaptureMode::SystemLoopback => (false, true),
        CaptureMode::MicOnly => (true, false),
    }
}

fn spawn_capture_session(
    config: CaptureConfig,
    app: Option<AppHandle>,
    wav_sinks: Option<WavSinks>,
    pcm_tx: Option<Sender<ResampledAudioChunk>>,
    levels_on: Arc<AtomicBool>,
) -> Result<ActiveSession, AppError> {
    let (need_mic, need_loopback) = channels_for_config(&config);
    if config.mode == CaptureMode::ProcessLoopback && config.target_pid.unwrap_or(0) == 0 {
        return Err(AppError::Audio(
            "Selecciona una aplicación activa antes de iniciar Process Loopback.".to_string(),
        ));
    }

    let stop = Arc::new(AtomicBool::new(false));
    let hot_swap_count = Arc::new(AtomicU32::new(0));
    let cross_echo_detected = Arc::new(AtomicBool::new(false));
    let mic_reconnect_gen = Arc::new(AtomicU64::new(0));
    let loopback_reconnect_gen = Arc::new(AtomicU64::new(0));
    let mic_label = Arc::new(Mutex::new(None));
    let loopback_label = Arc::new(Mutex::new(None));

    let (raw_tx, raw_rx) = crossbeam_channel::bounded::<RawAudioChunk>(RAW_CHANNEL_CAPACITY);
    let (notice_tx, notice_rx) = crossbeam_channel::bounded::<StreamNotice>(NOTICE_CHANNEL_CAPACITY);
    let (hotswap_tx, hotswap_rx) =
        crossbeam_channel::bounded::<HotSwapSignal>(HOTSWAP_CHANNEL_CAPACITY);

    let watcher = DeviceHotSwapWatcher::start(hotswap_tx)?;
    let mut handles = Vec::new();

    if need_mic {
        let stop_c = Arc::clone(&stop);
        let raw_tx_c = raw_tx.clone();
        let notice_tx_c = notice_tx.clone();
        let reconnect_gen = Arc::clone(&mic_reconnect_gen);
        let hot_swap_c = Arc::clone(&hot_swap_count);
        let label_c = Arc::clone(&mic_label);
        let device_id = config.mic_device_id.clone();

        let (init_tx, init_rx) = crossbeam_channel::bounded::<Result<(), String>>(1);
        let handle = std::thread::Builder::new()
            .name("audio-capture-mic".to_string())
            .spawn(move || {
                run_capture_thread(CaptureThreadParams {
                    channel: AudioChannel::Mic,
                    mode: CaptureMode::MicOnly,
                    device_id,
                    target_pid: None,
                    stop: stop_c,
                    reconnect_gen,
                    hot_swap_count: hot_swap_c,
                    label: label_c,
                    raw_tx: raw_tx_c,
                    notice_tx: notice_tx_c,
                    init_tx: Some(init_tx),
                });
            })
            .map_err(|err| {
                AppError::Audio(format!("No se pudo lanzar el hilo de micrófono ({err})."))
            })?;

        match init_rx.recv() {
            Ok(Ok(())) => handles.push(handle),
            Ok(Err(msg)) => {
                stop.store(true, Ordering::Release);
                let _ = handle.join();
                return Err(AppError::Audio(msg));
            }
            Err(_) => {
                stop.store(true, Ordering::Release);
                let _ = handle.join();
                return Err(AppError::Audio(
                    "El hilo de captura de micrófono se detuvo al iniciar.".to_string(),
                ));
            }
        }
    }

    if need_loopback {
        let stop_c = Arc::clone(&stop);
        let raw_tx_c = raw_tx.clone();
        let notice_tx_c = notice_tx.clone();
        let reconnect_gen = Arc::clone(&loopback_reconnect_gen);
        let hot_swap_c = Arc::clone(&hot_swap_count);
        let label_c = Arc::clone(&loopback_label);
        let device_id = config.loopback_device_id.clone();
        let mode = config.mode;
        let target_pid = config.target_pid;

        let (init_tx, init_rx) = crossbeam_channel::bounded::<Result<(), String>>(1);
        let handle = std::thread::Builder::new()
            .name("audio-capture-loopback".to_string())
            .spawn(move || {
                run_capture_thread(CaptureThreadParams {
                    channel: AudioChannel::Loopback,
                    mode,
                    device_id,
                    target_pid,
                    stop: stop_c,
                    reconnect_gen,
                    hot_swap_count: hot_swap_c,
                    label: label_c,
                    raw_tx: raw_tx_c,
                    notice_tx: notice_tx_c,
                    init_tx: Some(init_tx),
                });
            })
            .map_err(|err| {
                stop.store(true, Ordering::Release);
                for h in handles.drain(..) {
                    let _ = h.join();
                }
                AppError::Audio(format!("No se pudo lanzar el hilo de loopback ({err})."))
            })?;

        match init_rx.recv() {
            Ok(Ok(())) => handles.push(handle),
            Ok(Err(msg)) => {
                stop.store(true, Ordering::Release);
                let _ = handle.join();
                for h in handles.drain(..) {
                    let _ = h.join();
                }
                return Err(AppError::Audio(msg));
            }
            Err(_) => {
                stop.store(true, Ordering::Release);
                let _ = handle.join();
                for h in handles.drain(..) {
                    let _ = h.join();
                }
                return Err(AppError::Audio(
                    "El hilo de captura de loopback se detuvo al iniciar.".to_string(),
                ));
            }
        }
    }

    // Drop unused sender ends so `raw_rx` disconnects cleanly once capture threads exit.
    drop(raw_tx);
    drop(notice_tx);

    let prep_stop = Arc::clone(&stop);
    let prep_echo = Arc::clone(&cross_echo_detected);
    let prep_config = config.clone();
    let prep_handle = std::thread::Builder::new()
        .name("audio-prep-resampler".to_string())
        .spawn(move || {
            run_prep_thread(
                prep_config,
                prep_stop,
                raw_rx,
                hotswap_rx,
                notice_rx,
                mic_reconnect_gen,
                loopback_reconnect_gen,
                prep_echo,
                app,
                wav_sinks,
                pcm_tx,
                levels_on,
            );
        })
        .map_err(|err| {
            stop.store(true, Ordering::Release);
            for h in handles.drain(..) {
                let _ = h.join();
            }
            AppError::Audio(format!(
                "No se pudo iniciar el hilo de procesamiento de audio ({err})."
            ))
        })?;

    handles.push(prep_handle);

    Ok(ActiveSession {
        config,
        stop,
        hot_swap_count,
        cross_echo_detected,
        mic_label,
        loopback_label,
        _watcher: watcher,
        handles,
    })
}

struct CaptureThreadParams {
    channel: AudioChannel,
    mode: CaptureMode,
    device_id: Option<String>,
    target_pid: Option<u32>,
    stop: Arc<AtomicBool>,
    reconnect_gen: Arc<AtomicU64>,
    hot_swap_count: Arc<AtomicU32>,
    label: Arc<Mutex<Option<String>>>,
    raw_tx: Sender<RawAudioChunk>,
    notice_tx: Sender<StreamNotice>,
    init_tx: Option<Sender<Result<(), String>>>,
}

#[cfg(target_os = "windows")]
fn run_capture_thread(mut params: CaptureThreadParams) {
    use windows::Win32::System::Threading::{
        GetCurrentThread, SetThreadPriority, THREAD_PRIORITY_ABOVE_NORMAL,
    };

    unsafe {
        let _ = SetThreadPriority(GetCurrentThread(), THREAD_PRIORITY_ABOVE_NORMAL);
    }

    let Ok(_com) = crate::audio::ComGuard::new() else {
        if let Some(tx) = params.init_tx.take() {
            let _ = tx.send(Err("No se pudo inicializar COM en el hilo de captura.".to_string()));
        }
        return;
    };

    let mut known_gen = params.reconnect_gen.load(Ordering::Acquire);
    let mut initial_signal = params.init_tx.take();

    while !params.stop.load(Ordering::Acquire) {
        let open_result = open_stream_for_channel(
            params.channel,
            params.mode,
            params.device_id.as_deref(),
            params.target_pid,
        );

        let stream = match open_result {
            Ok(stream) => {
                if let Ok(mut guard) = params.label.lock() {
                    *guard = Some(stream.label.clone());
                }
                if let Some(tx) = initial_signal.take() {
                    let _ = tx.send(Ok(()));
                }
                stream
            }
            Err(err) => {
                let msg = err.to_string();
                if let Some(tx) = initial_signal.take() {
                    let _ = tx.send(Err(msg));
                    return;
                }
                warn!(channel = ?params.channel, error = %msg, "Reintentando apertura tras fallo de dispositivo");
                let _ = params.notice_tx.try_send(StreamNotice::StreamError {
                    channel: params.channel,
                    message: msg,
                });
                std::thread::sleep(Duration::from_millis(250));
                continue;
            }
        };

        match pump_wasapi_stream(
            &stream,
            params.channel,
            &params.stop,
            &params.reconnect_gen,
            &mut known_gen,
            &params.raw_tx,
        ) {
            PumpExit::Stopped => break,
            PumpExit::ReconnectRequested(reason) => {
                params.hot_swap_count.fetch_add(1, Ordering::AcqRel);
                info!(channel = ?params.channel, reason = %reason, "Reenganchando flujo de audio (Hot-Swap)");
                let _ = params.notice_tx.try_send(StreamNotice::HotSwapRecovered {
                    channel: params.channel,
                    message: reason,
                    device_id: params.device_id.clone(),
                });
                // Brief stabilization pause before reopening the endpoint.
                std::thread::sleep(Duration::from_millis(150));
                known_gen = params.reconnect_gen.load(Ordering::Acquire);
            }
        }
    }
}

#[cfg(not(target_os = "windows"))]
fn run_capture_thread(mut params: CaptureThreadParams) {
    if let Some(tx) = params.init_tx.take() {
        let _ = tx.send(Err(
            "La captura WASAPI solo está soportada en Windows 11.".to_string(),
        ));
    }
}

#[cfg(target_os = "windows")]
struct KeepAliveRenderStream {
    client: windows::Win32::Media::Audio::IAudioClient,
    render_client: windows::Win32::Media::Audio::IAudioRenderClient,
    buffer_frames: u32,
}

#[cfg(target_os = "windows")]
impl KeepAliveRenderStream {
    fn start(device: &windows::Win32::Media::Audio::IMMDevice) -> Option<Self> {
        use windows::Win32::Media::Audio::{
            IAudioClient, IAudioRenderClient, AUDCLNT_BUFFERFLAGS_SILENT, AUDCLNT_SHAREMODE_SHARED,
        };
        use windows::Win32::System::Com::{CoTaskMemFree, CLSCTX_ALL};

        let client: IAudioClient = unsafe { device.Activate(CLSCTX_ALL, None) }.ok()?;
        let fmt_ptr = unsafe { client.GetMixFormat() }.ok()?;
        let init_res = unsafe {
            client.Initialize(AUDCLNT_SHAREMODE_SHARED, 0, 1_000_000, 0, fmt_ptr, None)
        };
        unsafe { CoTaskMemFree(Some(fmt_ptr as *const _)) };
        init_res.ok()?;

        let buffer_frames = unsafe { client.GetBufferSize() }.ok()?;
        let render_client: IAudioRenderClient = unsafe { client.GetService() }.ok()?;

        if buffer_frames > 0 {
            if let Ok(_buf) = unsafe { render_client.GetBuffer(buffer_frames) } {
                let _ = unsafe {
                    render_client.ReleaseBuffer(buffer_frames, AUDCLNT_BUFFERFLAGS_SILENT.0 as u32)
                };
            }
        }

        unsafe { client.Start() }.ok()?;

        Some(Self {
            client,
            render_client,
            buffer_frames,
        })
    }

    fn feed_silence(&self) {
        use windows::Win32::Media::Audio::AUDCLNT_BUFFERFLAGS_SILENT;

        let Ok(padding) = (unsafe { self.client.GetCurrentPadding() }) else {
            return;
        };
        let available = self.buffer_frames.saturating_sub(padding);
        if available > 0 {
            if let Ok(_buf) = unsafe { self.render_client.GetBuffer(available) } {
                let _ = unsafe {
                    self.render_client
                        .ReleaseBuffer(available, AUDCLNT_BUFFERFLAGS_SILENT.0 as u32)
                };
            }
        }
    }
}

#[cfg(target_os = "windows")]
impl Drop for KeepAliveRenderStream {
    fn drop(&mut self) {
        unsafe {
            let _ = self.client.Stop();
        }
    }
}

#[cfg(target_os = "windows")]
struct OpenedWasapiStream {
    client: windows::Win32::Media::Audio::IAudioClient,
    capture_client: windows::Win32::Media::Audio::IAudioCaptureClient,
    keepalive_render: Option<KeepAliveRenderStream>,
    sample_rate: u32,
    channels: u16,
    bits_per_sample: u16,
    is_float: bool,
    event: Option<windows::Win32::Foundation::HANDLE>,
    label: String,
}

#[cfg(target_os = "windows")]
impl Drop for OpenedWasapiStream {
    fn drop(&mut self) {
        unsafe {
            let _ = self.client.Stop();
            if let Some(handle) = self.event.take() {
                let _ = windows::Win32::Foundation::CloseHandle(handle);
            }
        }
    }
}

#[cfg(target_os = "windows")]
fn open_stream_for_channel(
    channel: AudioChannel,
    mode: CaptureMode,
    device_id: Option<&str>,
    target_pid: Option<u32>,
) -> Result<OpenedWasapiStream, AppError> {
    use windows::core::PCWSTR;
    use windows::Win32::Devices::FunctionDiscovery::PKEY_Device_FriendlyName;
    use windows::Win32::Media::Audio::{
        eCapture, eConsole, eRender, IAudioCaptureClient, IAudioClient, IMMDeviceEnumerator,
        MMDeviceEnumerator, AUDCLNT_SHAREMODE_SHARED, AUDCLNT_STREAMFLAGS_EVENTCALLBACK,
        AUDCLNT_STREAMFLAGS_LOOPBACK, WAVEFORMATEX, WAVEFORMATEXTENSIBLE,
    };
    use windows::Win32::System::Com::{CoCreateInstance, CoTaskMemFree, CLSCTX_ALL, STGM_READ};
    use windows::Win32::System::Threading::CreateEventW;

    use crate::audio::{
        KSDATAFORMAT_SUBTYPE_IEEE_FLOAT, WAVE_FORMAT_EXTENSIBLE, WAVE_FORMAT_IEEE_FLOAT,
    };

    if channel == AudioChannel::Loopback && mode == CaptureMode::ProcessLoopback {
        let pid = target_pid.unwrap_or(0);
        let (client, sample_rate, channels, bits_per_sample, is_float) =
            crate::audio::process_loopback::activate_process_loopback_client(pid)?;

        let event = unsafe { CreateEventW(None, false, false, None) }.map_err(|err| {
            AppError::Audio(format!("No se pudo crear evento de Process Loopback ({err})."))
        })?;
        unsafe { client.SetEventHandle(event) }.map_err(|err| {
            AppError::Audio(format!(
                "No se pudo asociar evento de Process Loopback ({err})."
            ))
        })?;
        let capture_client: IAudioCaptureClient =
            unsafe { client.GetService() }.map_err(|err| {
                AppError::Audio(format!("No se pudo obtener IAudioCaptureClient ({err})."))
            })?;
        unsafe { client.Start() }.map_err(|err| {
            AppError::Audio(format!("No se pudo iniciar Process Loopback ({err})."))
        })?;

        return Ok(OpenedWasapiStream {
            client,
            capture_client,
            keepalive_render: None,
            sample_rate,
            channels,
            bits_per_sample,
            is_float,
            event: Some(event),
            label: format!("Aplicación (PID {pid})"),
        });
    }

    let enumerator: IMMDeviceEnumerator =
        unsafe { CoCreateInstance(&MMDeviceEnumerator, None, CLSCTX_ALL) }.map_err(|err| {
            AppError::Audio(format!(
                "No se pudo acceder a IMMDeviceEnumerator ({err})."
            ))
        })?;

    let flow = match channel {
        AudioChannel::Mic => eCapture,
        AudioChannel::Loopback => eRender,
    };

    let device = match device_id.filter(|s| !s.trim().is_empty()) {
        Some(id) => {
            let mut wide: Vec<u16> = id.encode_utf16().collect();
            wide.push(0);
            match unsafe { enumerator.GetDevice(PCWSTR(wide.as_ptr())) } {
                Ok(dev) => dev,
                Err(_) => unsafe { enumerator.GetDefaultAudioEndpoint(flow, eConsole) }.map_err(
                    |err| {
                        AppError::Audio(format!(
                            "No se encontró el dispositivo de audio predeterminado ({err})."
                        ))
                    },
                )?,
            }
        }
        None => unsafe { enumerator.GetDefaultAudioEndpoint(flow, eConsole) }.map_err(|err| {
            AppError::Audio(format!(
                "No hay ningún dispositivo de {} activo ({err}).",
                if channel == AudioChannel::Mic {
                    "micrófono"
                } else {
                    "salida"
                }
            ))
        })?,
    };

    let label = unsafe { device.OpenPropertyStore(STGM_READ) }
        .ok()
        .and_then(|store| unsafe { store.GetValue(&PKEY_Device_FriendlyName) }.ok())
        .map(|prop| prop.to_string())
        .filter(|s| !s.trim().is_empty())
        .unwrap_or_else(|| {
            if channel == AudioChannel::Mic {
                "Micrófono predeterminado".to_string()
            } else {
                "Salida del sistema".to_string()
            }
        });

    let client: IAudioClient =
        unsafe { device.Activate(CLSCTX_ALL, None) }.map_err(|err| {
            AppError::Audio(format!(
                "No se pudo activar IAudioClient en '{label}' ({err})."
            ))
        })?;

    let fmt_ptr = unsafe { client.GetMixFormat() }.map_err(|err| {
        AppError::Audio(format!(
            "No se pudo obtener el formato de mezcla en '{label}' ({err})."
        ))
    })?;

    let fmt = unsafe { std::ptr::read_unaligned(fmt_ptr) };
    let is_float = if fmt.wFormatTag == WAVE_FORMAT_IEEE_FLOAT {
        true
    } else if fmt.wFormatTag == WAVE_FORMAT_EXTENSIBLE {
        let ext = unsafe { std::ptr::read_unaligned(fmt_ptr.cast::<WAVEFORMATEXTENSIBLE>()) };
        let subformat = ext.SubFormat;
        subformat == KSDATAFORMAT_SUBTYPE_IEEE_FLOAT
    } else {
        false
    };

    let sample_rate = fmt.nSamplesPerSec;
    let channels = fmt.nChannels;
    let bits_per_sample = fmt.wBitsPerSample;

    // 100 ms buffer in 100-ns units.
    let buffer_duration_hns = 1_000_000_i64;
    let use_event_callback = channel == AudioChannel::Mic;
    let stream_flags = match (channel, use_event_callback) {
        (AudioChannel::Mic, true) => AUDCLNT_STREAMFLAGS_EVENTCALLBACK,
        (AudioChannel::Loopback, _) => AUDCLNT_STREAMFLAGS_LOOPBACK,
        (AudioChannel::Mic, false) => 0,
    };

    let init_res = unsafe {
        client.Initialize(
            AUDCLNT_SHAREMODE_SHARED,
            stream_flags,
            buffer_duration_hns,
            0,
            fmt_ptr as *const WAVEFORMATEX,
            None,
        )
    };
    unsafe { CoTaskMemFree(Some(fmt_ptr as *const _)) };

    init_res.map_err(|err| {
        AppError::Audio(format!(
            "No se pudo inicializar el flujo WASAPI en '{label}' ({err})."
        ))
    })?;

    let event = if use_event_callback {
        let handle = unsafe { CreateEventW(None, false, false, None) }.map_err(|err| {
            AppError::Audio(format!("No se pudo crear evento WASAPI ({err})."))
        })?;
        unsafe { client.SetEventHandle(handle) }.map_err(|err| {
            let _ = unsafe { windows::Win32::Foundation::CloseHandle(handle) };
            AppError::Audio(format!("No se pudo asociar evento WASAPI ({err})."))
        })?;
        Some(handle)
    } else {
        None
    };

    let capture_client: IAudioCaptureClient =
        unsafe { client.GetService() }.map_err(|err| {
            AppError::Audio(format!("No se pudo obtener IAudioCaptureClient ({err})."))
        })?;

    let keepalive_render = if channel == AudioChannel::Loopback {
        KeepAliveRenderStream::start(&device)
    } else {
        None
    };

    unsafe { client.Start() }.map_err(|err| {
        AppError::Audio(format!("No se pudo iniciar la captura en '{label}' ({err})."))
    })?;

    Ok(OpenedWasapiStream {
        client,
        capture_client,
        keepalive_render,
        sample_rate,
        channels,
        bits_per_sample,
        is_float,
        event,
        label,
    })
}

#[cfg(target_os = "windows")]
enum PumpExit {
    Stopped,
    ReconnectRequested(String),
}

#[cfg(target_os = "windows")]
fn pump_wasapi_stream(
    stream: &OpenedWasapiStream,
    channel: AudioChannel,
    stop: &AtomicBool,
    reconnect_gen: &AtomicU64,
    known_gen: &mut u64,
    raw_tx: &Sender<RawAudioChunk>,
) -> PumpExit {
    use windows::Win32::Media::Audio::{
        AUDCLNT_BUFFERFLAGS_SILENT, AUDCLNT_E_DEVICE_INVALIDATED, AUDCLNT_E_SERVICE_NOT_RUNNING,
    };
    use windows::Win32::System::Threading::WaitForSingleObject;

    use crate::audio::decode_pcm_to_mono_f32;

    let bytes_per_frame =
        usize::from(stream.channels) * usize::from(stream.bits_per_sample / 8).max(1);

    loop {
        if stop.load(Ordering::Acquire) {
            return PumpExit::Stopped;
        }

        let current_gen = reconnect_gen.load(Ordering::Acquire);
        if current_gen != *known_gen {
            *known_gen = current_gen;
            return PumpExit::ReconnectRequested(
                "Cambio de dispositivo de audio detectado (Hot-Swap).".to_string(),
            );
        }

        if let Some(event) = stream.event {
            unsafe {
                let _ = WaitForSingleObject(event, 40);
            }
        } else {
            if let Some(keepalive) = stream.keepalive_render.as_ref() {
                keepalive.feed_silence();
            }
            std::thread::sleep(Duration::from_millis(10));
        }

        if stop.load(Ordering::Acquire) {
            return PumpExit::Stopped;
        }

        loop {
            let packet_len = match unsafe { stream.capture_client.GetNextPacketSize() } {
                Ok(len) => len,
                Err(err)
                    if err.code() == AUDCLNT_E_DEVICE_INVALIDATED
                        || err.code() == AUDCLNT_E_SERVICE_NOT_RUNNING =>
                {
                    return PumpExit::ReconnectRequested(
                        "Dispositivo desconectado o invalidado; reconectando automáticamente."
                            .to_string(),
                    );
                }
                Err(err) => {
                    return PumpExit::ReconnectRequested(format!(
                        "Error leyendo tamaño de paquete WASAPI ({err})."
                    ));
                }
            };

            if packet_len == 0 {
                break;
            }

            let mut data_ptr: *mut u8 = std::ptr::null_mut();
            let mut num_frames = 0_u32;
            let mut flags = 0_u32;

            if let Err(err) = unsafe {
                stream.capture_client.GetBuffer(
                    &mut data_ptr,
                    &mut num_frames,
                    &mut flags,
                    None,
                    None,
                )
            } {
                if err.code() == AUDCLNT_E_DEVICE_INVALIDATED
                    || err.code() == AUDCLNT_E_SERVICE_NOT_RUNNING
                {
                    return PumpExit::ReconnectRequested(
                        "Flujo de audio invalidado; reenganchando dispositivo.".to_string(),
                    );
                }
                return PumpExit::ReconnectRequested(format!(
                    "Error al obtener buffer WASAPI ({err})."
                ));
            }

            let samples_mono =
                if (flags & (AUDCLNT_BUFFERFLAGS_SILENT.0 as u32)) != 0 || data_ptr.is_null() {
                    vec![0.0_f32; num_frames as usize]
                } else {
                    let byte_len = (num_frames as usize) * bytes_per_frame;
                    let bytes = unsafe { std::slice::from_raw_parts(data_ptr, byte_len) };
                    decode_pcm_to_mono_f32(
                        bytes,
                        usize::from(stream.channels),
                        stream.bits_per_sample,
                        stream.is_float,
                    )
                };

            if let Err(err) = unsafe { stream.capture_client.ReleaseBuffer(num_frames) } {
                if err.code() == AUDCLNT_E_DEVICE_INVALIDATED
                    || err.code() == AUDCLNT_E_SERVICE_NOT_RUNNING
                {
                    return PumpExit::ReconnectRequested(
                        "Dispositivo invalidado al liberar buffer.".to_string(),
                    );
                }
            }

            if !samples_mono.is_empty()
                && raw_tx
                    .try_send(RawAudioChunk {
                        channel,
                        samples_mono,
                        sample_rate: stream.sample_rate,
                        captured_at: std::time::Instant::now(),
                    })
                    .is_err()
            {
                warn!(channel = ?channel, "Cola de captura llena: se descarta un paquete de audio");
            }
        }
    }
}

#[allow(clippy::too_many_arguments)]
fn run_prep_thread(
    config: CaptureConfig,
    stop: Arc<AtomicBool>,
    raw_rx: Receiver<RawAudioChunk>,
    hotswap_rx: Receiver<HotSwapSignal>,
    notice_rx: Receiver<StreamNotice>,
    mic_reconnect_gen: Arc<AtomicU64>,
    loopback_reconnect_gen: Arc<AtomicU64>,
    cross_echo_flag: Arc<AtomicBool>,
    app: Option<AppHandle>,
    mut wav_sinks: Option<WavSinks>,
    pcm_tx: Option<Sender<ResampledAudioChunk>>,
    levels_on: Arc<AtomicBool>,
) {
    let (need_mic, need_loopback) = channels_for_config(&config);
    let mut silence = SilenceWatch::new(need_mic, need_loopback, Instant::now());
    let mut last_echo_eval = Instant::now();
    let mut echo_now = false;
    let mut mic_resampler: Option<AudioResampler> = None;
    let mut loopback_resampler: Option<AudioResampler> = None;
    let mut echo_detector = CrossEchoDetector::default();

    let session_started = Instant::now();
    let mut dropped_chunks: u64 = 0;
    let mut mic_rms = 0.0_f32;
    let mut mic_peak = 0.0_f32;
    let mut loopback_rms = 0.0_f32;
    let mut loopback_peak = 0.0_f32;
    let mut last_levels_emit = Instant::now();

    loop {
        while let Ok(signal) = hotswap_rx.try_recv() {
            let (reconnect_mic, reconnect_loopback, event_payload) =
                evaluate_hotswap_signal(&config, &signal);

            if reconnect_mic {
                mic_reconnect_gen.fetch_add(1, Ordering::AcqRel);
            }
            if reconnect_loopback {
                loopback_reconnect_gen.fetch_add(1, Ordering::AcqRel);
            }
            if let Some(payload) = event_payload {
                if let Some(app_handle) = app.as_ref() {
                    let _ = app_handle.emit("audio:device-event", payload);
                }
            }
        }

        while let Ok(notice) = notice_rx.try_recv() {
            if let Some(app_handle) = app.as_ref() {
                let payload = match notice {
                    StreamNotice::HotSwapRecovered {
                        channel,
                        message,
                        device_id,
                    } => AudioDeviceChangeEvent {
                        kind: match channel {
                            AudioChannel::Mic => "mic_reconnected".to_string(),
                            AudioChannel::Loopback => "loopback_reconnected".to_string(),
                        },
                        message,
                        device_id,
                    },
                    StreamNotice::StreamError { channel, message } => AudioDeviceChangeEvent {
                        kind: match channel {
                            AudioChannel::Mic => "mic_error".to_string(),
                            AudioChannel::Loopback => "loopback_error".to_string(),
                        },
                        message,
                        device_id: None,
                    },
                };
                let _ = app_handle.emit("audio:device-event", payload);
            }
        }

        match raw_rx.recv_timeout(Duration::from_millis(20)) {
            Ok(chunk) => {
                let target_resampler = match chunk.channel {
                    AudioChannel::Mic => &mut mic_resampler,
                    AudioChannel::Loopback => &mut loopback_resampler,
                };

                let needs_new = target_resampler
                    .as_ref()
                    .map(|r| r.input_rate() != chunk.sample_rate)
                    .unwrap_or(true);
                if needs_new {
                    match AudioResampler::new(chunk.sample_rate) {
                        Ok(r) => *target_resampler = Some(r),
                        Err(err) => {
                            warn!(error = %err, "No se pudo crear el remuestreador");
                            continue;
                        }
                    }
                }

                let resampled = if let Some(resampler) = target_resampler.as_mut() {
                    match resampler.process_mono(&chunk.samples_mono) {
                        Ok(samples) => samples,
                        Err(err) => {
                            warn!(error = %err, "Error remuestreando bloque de audio");
                            continue;
                        }
                    }
                } else {
                    continue;
                };

                if resampled.is_empty() {
                    continue;
                }

                // Levels only while someone looks at them; the peak alone (one cheap pass)
                // is enough for the silence watch and the WAV test.
                let showing = levels_on.load(Ordering::Acquire);
                let peak = if showing {
                    let (rms, peak) = compute_rms_and_peak(&resampled);
                    match chunk.channel {
                        AudioChannel::Mic => {
                            mic_rms = rms;
                            mic_peak = mic_peak.max(peak);
                        }
                        AudioChannel::Loopback => {
                            loopback_rms = rms;
                            loopback_peak = loopback_peak.max(peak);
                        }
                    }
                    peak
                } else {
                    compute_peak(&resampled)
                };
                silence.heard(chunk.channel, peak, Instant::now());

                // Only dual capture can echo; the correlation runs at most twice a second.
                if need_mic && need_loopback {
                    echo_detector.push_block(chunk.channel, &resampled);
                    if last_echo_eval.elapsed() >= ECHO_EVAL_INTERVAL {
                        last_echo_eval = Instant::now();
                        let echo = echo_detector.evaluate_now();
                        cross_echo_flag.store(echo, Ordering::Release);
                        if echo != echo_now {
                            echo_now = echo;
                            if let Some(app_handle) = app.as_ref() {
                                let _ = app_handle.emit("audio:echo", echo);
                            }
                        }
                    }
                }

                if let Some(sinks) = wav_sinks.as_mut() {
                    write_wav_samples(sinks, chunk.channel, &resampled, peak);
                }

                if let Some(tx) = pcm_tx.as_ref() {
                    if tx
                        .try_send(ResampledAudioChunk {
                            channel: chunk.channel,
                            samples_16k: resampled,
                            // Capture time, not processing time (see RawAudioChunk).
                            timestamp_ms: chunk
                                .captured_at
                                .saturating_duration_since(session_started)
                                .as_millis() as u64,
                        })
                        .is_err()
                    {
                        // The pipeline also re-inserts the lost time as silence (it uses
                        // the capture clock), so later timestamps stay correct.
                        dropped_chunks += 1;
                        if dropped_chunks.is_power_of_two() {
                            warn!(dropped = dropped_chunks, "Cola de audio llena: se descartan fragmentos");
                        }
                    }
                }
            }
            Err(crossbeam_channel::RecvTimeoutError::Timeout) => {}
            Err(crossbeam_channel::RecvTimeoutError::Disconnected) => break,
        }

        if let Some(change) = silence.check(Instant::now()) {
            if let Some(app_handle) = app.as_ref() {
                let _ = app_handle.emit("audio:silence", change);
            }
        }

        if levels_on.load(Ordering::Acquire) && last_levels_emit.elapsed() >= LEVELS_EMIT_INTERVAL {
            if let Some(app_handle) = app.as_ref() {
                let _ = app_handle.emit(
                    "audio:levels",
                    AudioLevelsEvent {
                        mic_rms,
                        mic_peak,
                        loopback_rms,
                        loopback_peak,
                        cross_echo_detected: cross_echo_flag.load(Ordering::Acquire),
                    },
                );
            }
            mic_peak = 0.0;
            loopback_peak = 0.0;
            last_levels_emit = Instant::now();
        }

        if stop.load(Ordering::Acquire) && raw_rx.is_empty() {
            break;
        }
    }

    // Flush trailing resampled samples and finalize WAV files cleanly.
    if let Some(mut sinks) = wav_sinks.take() {
        if let Some(resampler) = mic_resampler.as_mut() {
            if let Ok(tail) = resampler.flush() {
                let (_, peak) = compute_rms_and_peak(&tail);
                write_wav_samples(&mut sinks, AudioChannel::Mic, &tail, peak);
            }
        }
        if let Some(resampler) = loopback_resampler.as_mut() {
            if let Ok(tail) = resampler.flush() {
                let (_, peak) = compute_rms_and_peak(&tail);
                write_wav_samples(&mut sinks, AudioChannel::Loopback, &tail, peak);
            }
        }
        if let Some(writer) = sinks.mic_writer.take() {
            let _ = writer.finalize();
        }
        if let Some(writer) = sinks.loopback_writer.take() {
            let _ = writer.finalize();
        }
    }

    if let Some(app_handle) = app.as_ref() {
        if silence.reported {
            let _ = app_handle.emit("audio:silence", SilenceEvent { silent: false, silent_ms: 0, early: false });
        }
        if echo_now {
            let _ = app_handle.emit("audio:echo", false);
        }
        let _ = app_handle.emit(
            "audio:levels",
            AudioLevelsEvent {
                mic_rms: 0.0,
                mic_peak: 0.0,
                loopback_rms: 0.0,
                loopback_peak: 0.0,
                cross_echo_detected: false,
            },
        );
    }
}

fn write_wav_samples(sinks: &mut WavSinks, channel: AudioChannel, samples: &[f32], peak: f32) {
    if samples.is_empty() {
        return;
    }

    let writer_opt = match channel {
        AudioChannel::Mic => sinks.mic_writer.as_mut(),
        AudioChannel::Loopback => sinks.loopback_writer.as_mut(),
    };

    if let Some(writer) = writer_opt {
        for &sample in samples {
            let pcm16 = (sample.clamp(-1.0, 1.0) * 32_767.0).round() as i16;
            if writer.write_sample(pcm16).is_err() {
                break;
            }
        }
        if let Ok(mut stats) = sinks.stats.lock() {
            match channel {
                AudioChannel::Mic => {
                    stats.mic_samples += samples.len();
                    stats.mic_peak = stats.mic_peak.max(peak);
                }
                AudioChannel::Loopback => {
                    stats.loopback_samples += samples.len();
                    stats.loopback_peak = stats.loopback_peak.max(peak);
                }
            }
        }
    }
}

fn compute_peak(samples: &[f32]) -> f32 {
    samples.iter().fold(0.0_f32, |m, s| m.max(s.abs())).clamp(0.0, 1.0)
}

/// Sent when a recording goes completely silent on every channel, and again when
/// sound comes back.
#[derive(Debug, Clone, PartialEq, serde::Serialize)]
#[serde(rename_all = "camelCase")]
pub struct SilenceEvent {
    pub silent: bool,
    pub silent_ms: u64,
    /// True in the first minute and a half: likely the wrong devices.
    pub early: bool,
}

/// Watches whether any channel carries sound. Costs one comparison per block and
/// emits only when the state changes.
pub struct SilenceWatch {
    channels: Vec<AudioChannel>,
    started: Instant,
    last_sound: Instant,
    pub reported: bool,
    last_check: Instant,
}

impl SilenceWatch {
    pub fn new(mic: bool, loopback: bool, now: Instant) -> Self {
        let mut channels = Vec::new();
        if mic {
            channels.push(AudioChannel::Mic);
        }
        if loopback {
            channels.push(AudioChannel::Loopback);
        }
        Self { channels, started: now, last_sound: now, reported: false, last_check: now }
    }

    pub fn heard(&mut self, channel: AudioChannel, peak: f32, now: Instant) {
        if peak >= ACTIVITY_PEAK && self.channels.contains(&channel) {
            self.last_sound = now;
        }
    }

    /// Checked about once a second; returns an event only on a change.
    pub fn check(&mut self, now: Instant) -> Option<SilenceEvent> {
        if now.saturating_duration_since(self.last_check) < Duration::from_secs(1) || self.channels.is_empty() {
            return None;
        }
        self.last_check = now;
        let quiet = now.saturating_duration_since(self.last_sound);
        // Nothing heard since the start: the early limit keeps applying (it would be
        // wrong to clear the warning at 90 s just because the window ended).
        let never_heard = self.last_sound == self.started;
        let early = never_heard && now.saturating_duration_since(self.started) <= EARLY_WINDOW;
        let limit = if never_heard { EARLY_SILENCE } else { LATE_SILENCE };
        let silent = quiet >= limit;
        if silent == self.reported {
            return None;
        }
        self.reported = silent;
        Some(SilenceEvent {
            silent,
            silent_ms: u64::try_from(quiet.as_millis()).unwrap_or(u64::MAX),
            early,
        })
    }
}

fn compute_rms_and_peak(samples: &[f32]) -> (f32, f32) {
    if samples.is_empty() {
        return (0.0, 0.0);
    }
    let mut sum_sq = 0.0_f64;
    let mut peak = 0.0_f32;
    for &s in samples {
        let abs = s.abs();
        if abs > peak {
            peak = abs;
        }
        sum_sq += f64::from(s) * f64::from(s);
    }
    let rms = (sum_sq / (samples.len() as f64)).sqrt() as f32;
    (rms.clamp(0.0, 1.0), peak.clamp(0.0, 1.0))
}

/// Evaluates an `IMMNotificationClient` signal against the active `CaptureConfig`.
pub fn evaluate_hotswap_signal(
    config: &CaptureConfig,
    signal: &HotSwapSignal,
) -> (bool, bool, Option<AudioDeviceChangeEvent>) {
    let (need_mic, need_loopback) = channels_for_config(config);

    match signal {
        HotSwapSignal::DefaultDeviceChanged {
            is_input,
            device_id,
        } => {
            let reconnect_mic = *is_input && need_mic && config.mic_device_id.is_none();
            let reconnect_loopback = !*is_input
                && need_loopback
                && config.mode != CaptureMode::ProcessLoopback
                && config.loopback_device_id.is_none();

            let event = if reconnect_mic || reconnect_loopback {
                Some(AudioDeviceChangeEvent {
                    kind: "default_device_changed".to_string(),
                    message: if *is_input {
                        "Cambió el micrófono predeterminado de Windows; reenganchando flujo."
                            .to_string()
                    } else {
                        "Cambió el dispositivo de salida predeterminado; reenganchando loopback."
                            .to_string()
                    },
                    device_id: device_id.clone(),
                })
            } else {
                None
            };

            (reconnect_mic, reconnect_loopback, event)
        }
        HotSwapSignal::DeviceStateChanged { device_id, state } => {
            // DEVICE_STATE_ACTIVE == 1
            let became_inactive = *state != 1;
            let reconnect_mic = became_inactive
                && need_mic
                && config.mic_device_id.as_deref() == Some(device_id.as_str());
            let reconnect_loopback = became_inactive
                && need_loopback
                && config.mode != CaptureMode::ProcessLoopback
                && config.loopback_device_id.as_deref() == Some(device_id.as_str());

            let event = if reconnect_mic || reconnect_loopback {
                Some(AudioDeviceChangeEvent {
                    kind: "device_state_changed".to_string(),
                    message: "El dispositivo seleccionado dejó de estar activo; cambiando al predeterminado.".to_string(),
                    device_id: Some(device_id.clone()),
                })
            } else {
                None
            };

            (reconnect_mic, reconnect_loopback, event)
        }
        HotSwapSignal::DeviceRemoved { device_id } => {
            let reconnect_mic =
                need_mic && config.mic_device_id.as_deref() == Some(device_id.as_str());
            let reconnect_loopback = need_loopback
                && config.mode != CaptureMode::ProcessLoopback
                && config.loopback_device_id.as_deref() == Some(device_id.as_str());

            let event = if reconnect_mic || reconnect_loopback {
                Some(AudioDeviceChangeEvent {
                    kind: "device_removed".to_string(),
                    message: "Dispositivo desconectado; reenganchando al dispositivo predeterminado."
                        .to_string(),
                    device_id: Some(device_id.clone()),
                })
            } else {
                None
            };

            (reconnect_mic, reconnect_loopback, event)
        }
        HotSwapSignal::DeviceAdded { .. } => (false, false, None),
    }
}

/// Sliding-window normalized cross-correlation detector for speaker-to-mic acoustic echo.
pub struct CrossEchoDetector {
    mic_window: VecDeque<f32>,
    loopback_window: VecDeque<f32>,
    max_samples: usize,
    detected: bool,
}

impl Default for CrossEchoDetector {
    fn default() -> Self {
        Self {
            mic_window: VecDeque::with_capacity(2_048),
            loopback_window: VecDeque::with_capacity(2_048),
            max_samples: 1_600, // 100 ms at 16 kHz
            detected: false,
        }
    }
}

impl CrossEchoDetector {
    pub fn push_block(&mut self, channel: AudioChannel, samples: &[f32]) {
        let target = match channel {
            AudioChannel::Mic => &mut self.mic_window,
            AudioChannel::Loopback => &mut self.loopback_window,
        };

        for &s in samples {
            if target.len() >= self.max_samples {
                target.pop_front();
            }
            target.push_back(s);
        }

    }

    pub fn is_echo_detected(&self) -> bool {
        self.detected
    }

    /// Evaluates the windows now (the caller decides how often).
    pub fn evaluate_now(&mut self) -> bool {
        self.detected = self.mic_window.len() >= 640 && self.loopback_window.len() >= 640 && self.evaluate();
        self.detected
    }

    fn evaluate(&self) -> bool {
        let len = self.mic_window.len().min(self.loopback_window.len());
        if len < 640 {
            return false;
        }

        let mic: Vec<f32> = self.mic_window.iter().rev().take(len).copied().collect();
        let lb: Vec<f32> = self
            .loopback_window
            .iter()
            .rev()
            .take(len)
            .copied()
            .collect();

        let (mic_rms, _) = compute_rms_and_peak(&mic);
        let (lb_rms, _) = compute_rms_and_peak(&lb);

        if mic_rms < 0.015 || lb_rms < 0.02 {
            return false;
        }

        let max_lag = 320.min(len / 3);
        let overlap = len - max_lag;
        if overlap < 256 {
            return false;
        }

        let mut best_corr = 0.0_f64;
        for lag in (0..=max_lag).step_by(2) {
            let mut dot = 0.0_f64;
            let mut norm_m = 0.0_f64;
            let mut norm_l = 0.0_f64;

            for i in 0..overlap {
                let m = f64::from(mic[i]);
                let l = f64::from(lb[i + lag]);
                dot += m * l;
                norm_m += m * m;
                norm_l += l * l;
            }

            let denom = (norm_m * norm_l).sqrt();
            if denom > 1e-9 {
                let corr = (dot / denom).abs();
                if corr > best_corr {
                    best_corr = corr;
                }
            }
        }

        best_corr >= 0.45
    }
}

#[cfg(test)]
mod tests {
    use std::f64::consts::TAU;

    use hound::WavReader;

    use super::*;

    #[test]
    fn cross_echo_detector_flags_correlated_leakage_and_ignores_independent_speech() {
        let mut detector = CrossEchoDetector::default();
        let n = 1_600usize;
        let loopback: Vec<f32> = (0..n)
            .map(|i| 0.35 * ((TAU * 440.0 * (i as f64) / 16_000.0).sin() as f32))
            .collect();

        // Delayed attenuated version of loopback on mic (simulating speakers -> mic).
        let mut mic_echo = vec![0.0_f32; 40];
        mic_echo.extend(loopback[..n - 40].iter().map(|&s| s * 0.35));

        detector.push_block(AudioChannel::Loopback, &loopback);
        detector.push_block(AudioChannel::Mic, &mic_echo);
        assert!(detector.evaluate_now(), "correlated echo must trigger");

        // Independent frequency (730 Hz) on mic must not trigger false echo.
        let mut detector_clean = CrossEchoDetector::default();
        let mic_independent: Vec<f32> = (0..n)
            .map(|i| 0.35 * ((TAU * 730.0 * (i as f64) / 16_000.0).sin() as f32))
            .collect();
        detector_clean.push_block(AudioChannel::Loopback, &loopback);
        detector_clean.push_block(AudioChannel::Mic, &mic_independent);
        assert!(
            !detector_clean.evaluate_now(),
            "independent signals must not trigger echo"
        );
    }

    #[test]
    fn silence_is_reported_early_at_the_start_and_late_afterwards() {
        let t0 = Instant::now();
        let mut w = SilenceWatch::new(true, true, t0);
        // Nothing heard since the start: warned after 20 s, not before.
        assert_eq!(w.check(t0 + Duration::from_secs(10)), None);
        let ev = w.check(t0 + Duration::from_secs(21)).expect("early warning");
        assert!(ev.silent && ev.early);
        // Repeated checks do not repeat the event.
        assert_eq!(w.check(t0 + Duration::from_secs(25)), None);
        // Sound comes back on one channel: the warning is cleared.
        w.heard(AudioChannel::Loopback, 0.1, t0 + Duration::from_secs(26));
        let ev = w.check(t0 + Duration::from_secs(27)).expect("cleared");
        assert!(!ev.silent);
        // Never heard anything: the warning stays after the early window too.
        let mut w2 = SilenceWatch::new(true, false, t0);
        assert!(w2.check(t0 + Duration::from_secs(21)).is_some_and(|e| e.silent));
        assert_eq!(w2.check(t0 + Duration::from_secs(95)), None, "no flicker at 90 s");
        // Once sound was heard, a pause of a minute is normal; two minutes is not.
        assert_eq!(w.check(t0 + Duration::from_secs(90)), None);
        let ev = w.check(t0 + Duration::from_secs(147)).expect("late warning");
        assert!(ev.silent && !ev.early);
    }

    #[test]
    fn noise_on_an_unused_channel_does_not_count_as_sound() {
        let t0 = Instant::now();
        let mut w = SilenceWatch::new(true, false, t0);
        w.heard(AudioChannel::Loopback, 0.5, t0 + Duration::from_secs(5));
        w.heard(AudioChannel::Mic, 0.0005, t0 + Duration::from_secs(6));
        assert!(w.check(t0 + Duration::from_secs(21)).is_some_and(|e| e.silent));
    }

    #[test]
    fn hotswap_signal_targets_only_matching_default_channel() {
        let cfg = CaptureConfig {
            mode: CaptureMode::Dual,
            mic_device_id: None,
            loopback_device_id: Some("explicit-out".to_string()),
            target_pid: None,
            include_mic_with_process: true,
        };

        let (mic, lb, ev) = evaluate_hotswap_signal(
            &cfg,
            &HotSwapSignal::DefaultDeviceChanged {
                is_input: true,
                device_id: Some("new-mic".to_string()),
            },
        );
        assert!(mic);
        assert!(!lb);
        assert!(ev.is_some());

        // Default output changed, but config pinned an explicit output ID -> do not reconnect loopback.
        let (mic2, lb2, ev2) = evaluate_hotswap_signal(
            &cfg,
            &HotSwapSignal::DefaultDeviceChanged {
                is_input: false,
                device_id: Some("new-out".to_string()),
            },
        );
        assert!(!mic2);
        assert!(!lb2);
        assert!(ev2.is_none());
    }

    #[test]
    fn real_dual_capture_writes_valid_16khz_mono_wavs() {
        let snapshot = crate::audio::devices::list_audio_sources().expect("enumerate sources");
        let has_mic = !snapshot.inputs.is_empty();
        let has_out = !snapshot.outputs.is_empty();
        if !has_mic && !has_out {
            // Nothing to capture on a completely headless environment without audio devices.
            return;
        }

        let mode = match (has_mic, has_out) {
            (true, true) => CaptureMode::Dual,
            (true, false) => CaptureMode::MicOnly,
            (false, true) => CaptureMode::SystemLoopback,
            (false, false) => unreachable!(),
        };

        let out_dir = std::env::temp_dir().join(format!(
            "transcriptor_wav_test_{}_{}",
            std::process::id(),
            chrono::Utc::now().timestamp_nanos_opt().unwrap_or_default()
        ));

        let manager = AudioManager::new();
        let report = manager
            .record_test_wavs(
                CaptureConfig {
                    mode,
                    ..CaptureConfig::default()
                },
                &out_dir,
                5,
                None,
            )
            .expect("5-second real WAV test capture succeeds");

        assert_eq!(report.sample_rate, 16_000);

        if has_mic {
            let path = report.mic_wav_path.expect("mic_test.wav path returned");
            let reader = WavReader::open(&path).expect("mic_test.wav readable");
            let spec = reader.spec();
            assert_eq!(spec.channels, 1);
            assert_eq!(spec.sample_rate, 16_000);
            assert_eq!(spec.bits_per_sample, 16);
            let sample_count = reader.into_samples::<i16>().count();
            assert!(
                sample_count >= 40_000,
                "expected at least ~2.5s+ of mic PCM samples over 5s capture, got {sample_count}"
            );
        }

        if has_out {
            let path = report
                .loopback_wav_path
                .expect("loopback_test.wav path returned");
            let reader = WavReader::open(&path).expect("loopback_test.wav readable");
            let spec = reader.spec();
            assert_eq!(spec.channels, 1);
            assert_eq!(spec.sample_rate, 16_000);
            assert_eq!(spec.bits_per_sample, 16);
            let sample_count = reader.into_samples::<i16>().count();
            assert!(
                sample_count >= 40_000,
                "expected at least ~2.5s+ of loopback PCM samples over 5s capture, got {sample_count}"
            );
        }

        let _ = std::fs::remove_dir_all(&out_dir);
    }
}
