use std::sync::atomic::{AtomicBool, Ordering};

use serde::Serialize;
use tauri::image::Image;
use tauri::menu::{Menu, MenuItem, PredefinedMenuItem};
use tauri::tray::{MouseButton, MouseButtonState, TrayIconBuilder, TrayIconEvent};
use tauri::{AppHandle, Emitter, Manager, WebviewUrl, WebviewWindowBuilder};
use tauri_plugin_global_shortcut::{GlobalShortcutExt, Shortcut, ShortcutState};
use tracing::warn;

use crate::commands::system::AppState;
use crate::db::settings::AppSettingsRecord;
use crate::error::AppError;

pub const MAIN_WINDOW_LABEL: &str = "main";
pub const OVERLAY_WINDOW_LABEL: &str = "overlay";
pub const TRAY_ID: &str = "transcriptor-tray";
/// Passed by the Windows login entry, so "start minimized" only applies to autostart.
pub const AUTOSTART_ARG: &str = "--autostart";

/// Hides the main window at launch when the app was started with Windows and the
/// user asked to start in the tray.
pub fn apply_startup_visibility(app: &AppHandle, settings: &AppSettingsRecord) {
    let from_login = std::env::args().any(|a| a == AUTOSTART_ARG);
    if settings.start_minimized && from_login {
        if let Some(win) = app.get_webview_window(MAIN_WINDOW_LABEL) {
            let _ = win.hide();
        }
    }
}

/// Registers or removes the Windows login entry to match the setting.
pub fn sync_autostart(app: &AppHandle, enabled: bool) -> Result<(), AppError> {
    use tauri_plugin_autostart::ManagerExt;
    let launcher = app.autolaunch();
    let current = launcher.is_enabled().unwrap_or(false);
    if enabled && !current {
        launcher
            .enable()
            .map_err(|err| AppError::Internal(format!("No se pudo activar el inicio con Windows ({err}).")))?;
    } else if !enabled && current {
        launcher
            .disable()
            .map_err(|err| AppError::Internal(format!("No se pudo desactivar el inicio con Windows ({err}).")))?;
    }
    Ok(())
}

const TRAY_ICON_PNG_BYTES: &[u8] = include_bytes!("../icons/32x32.png");

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct AppShortcutEvent {
    pub action: String,
    pub paused: Option<bool>,
    pub mic_muted: Option<bool>,
    pub timestamp_ms: Option<u64>,
}

/// Builds the normal tray icon and a variant with a red recording indicator dot.
pub fn build_tray_icons() -> Result<(Image<'static>, Image<'static>), AppError> {
    let base = Image::from_bytes(TRAY_ICON_PNG_BYTES).map_err(|err| {
        AppError::Internal(format!("No se pudo decodificar el icono de bandeja ({err})."))
    })?;

    let width = base.width();
    let height = base.height();
    let base_rgba = base.rgba().to_vec();
    let normal = Image::new_owned(base_rgba.clone(), width, height);

    let mut rec_rgba = base_rgba;
    let cx = (width as f32) - 7.5;
    let cy = 7.5_f32;
    let outer_r_sq = 6.2_f32 * 6.2_f32;
    let inner_r_sq = 4.6_f32 * 4.6_f32;

    for y in 0..height {
        for x in 0..width {
            let dx = (x as f32) - cx;
            let dy = (y as f32) - cy;
            let dist_sq = dx * dx + dy * dy;
            let idx = ((y * width + x) * 4) as usize;
            if dist_sq <= inner_r_sq {
                rec_rgba[idx] = 239;
                rec_rgba[idx + 1] = 45;
                rec_rgba[idx + 2] = 56;
                rec_rgba[idx + 3] = 255;
            } else if dist_sq <= outer_r_sq {
                rec_rgba[idx] = 255;
                rec_rgba[idx + 1] = 255;
                rec_rgba[idx + 2] = 255;
                rec_rgba[idx + 3] = 255;
            }
        }
    }

    let recording = Image::new_owned(rec_rgba, width, height);
    Ok((normal, recording))
}

pub fn show_main_window(app: &AppHandle) -> Result<(), AppError> {
    if let Some(win) = app.get_webview_window(MAIN_WINDOW_LABEL) {
        let _ = win.unminimize();
        let _ = win.show();
        let _ = win.set_focus();
    }
    Ok(())
}

/// Shows, hides or lazily creates the always-on-top subtitles overlay.
///
/// IMPORTANT (Windows / WebView2): creating a webview window from a synchronous
/// command or from a tray/menu event handler deadlocks the event loop, leaving a
/// blank window that cannot be closed. Callers must invoke this from an async
/// command or a background thread (see `toggle_overlay_window_detached`).
static OVERLAY_CREATING: AtomicBool = AtomicBool::new(false);

pub fn toggle_overlay_window(app: &AppHandle) -> Result<bool, AppError> {
    if let Some(win) = app.get_webview_window(OVERLAY_WINDOW_LABEL) {
        let visible = win.is_visible().unwrap_or(false);
        if visible {
            let _ = win.hide();
            return Ok(false);
        }
        let _ = win.show();
        let _ = win.set_focus();
        return Ok(true);
    }

    // Two quick clicks would otherwise race and fail with "label already exists".
    if OVERLAY_CREATING.swap(true, Ordering::AcqRel) {
        return Ok(true);
    }

    let builder = WebviewWindowBuilder::new(
        app,
        OVERLAY_WINDOW_LABEL,
        WebviewUrl::App("index.html?mode=overlay".into()),
    )
    .title("Transcriptor · Subtítulos en vivo")
    .inner_size(560.0, 150.0)
    .min_inner_size(320.0, 96.0)
    .resizable(true)
    .decorations(false)
    .shadow(true)
    .always_on_top(true)
    .skip_taskbar(true)
    .focused(false)
    .center();

    let result = builder.build();
    OVERLAY_CREATING.store(false, Ordering::Release);
    result.map_err(|err| {
        AppError::Internal(format!(
            "No se pudo crear la mini-ventana flotante de subtítulos ({err})."
        ))
    })?;

    Ok(true)
}

/// Finalizes any live session (joining the STT thread can take seconds while it
/// drains queued audio) on a worker thread, then exits. Never blocks the UI thread.
pub fn shutdown_app(app: &AppHandle) {
    hide_overlay_window(app);
    if let Some(win) = app.get_webview_window(MAIN_WINDOW_LABEL) {
        let _ = win.hide();
    }
    let handle = app.clone();
    std::thread::spawn(move || {
        let state = handle.state::<AppState>();
        if let Err(err) = state.live_pipeline.stop() {
            warn!(error = %err, "No se pudo finalizar la sesión en vivo al salir");
        }
        // The transcription of what was said just before quitting is still being saved
        // by a background thread: let it finish before the process ends.
        state.live_pipeline.wait_for_drains();
        // The activity queue: nothing new starts, the running task stops at its next
        // fragment (its result is not saved, so it is queued again on the next start).
        state.activity_stop.store(true, std::sync::atomic::Ordering::Release);
        state.queue.notify();
        for _ in 0..40 {
            if state.queue.running().is_none() {
                break;
            }
            std::thread::sleep(std::time::Duration::from_millis(250));
        }
        state.local_llm.stop();
        handle.exit(0);
    });
}

/// Size of the floating window with the subtitles, to restore it after the compact bar.
static OVERLAY_FULL_SIZE: std::sync::Mutex<Option<(f64, f64)>> = std::sync::Mutex::new(None);
const OVERLAY_COMPACT: (f64, f64) = (348.0, 52.0);
const OVERLAY_FULL_DEFAULT: (f64, f64) = (560.0, 150.0);

/// Two layouts for the floating window: a small bar of controls when the live text is
/// hidden, the full subtitles window when it is shown. The full size the user chose
/// is remembered.
pub fn set_overlay_compact(app: &AppHandle, compact: bool) -> Result<(), AppError> {
    let Some(win) = app.get_webview_window(OVERLAY_WINDOW_LABEL) else {
        return Ok(());
    };
    let scale = win.scale_factor().unwrap_or(1.0);
    let current = win.inner_size().ok().map(|s| (f64::from(s.width) / scale, f64::from(s.height) / scale));
    let map_err = |e: tauri::Error| AppError::Internal(format!("No se pudo cambiar el tamaño de la ventana flotante ({e})."));
    if compact {
        // Remember the full size only when it really is the full layout.
        if let (Some((w, h)), Ok(mut saved)) = (current, OVERLAY_FULL_SIZE.lock()) {
            if h > OVERLAY_COMPACT.1 + 20.0 {
                *saved = Some((w, h));
            }
        }
        win.set_min_size(Some(tauri::LogicalSize::new(OVERLAY_COMPACT.0, OVERLAY_COMPACT.1))).map_err(map_err)?;
        win.set_size(tauri::LogicalSize::new(OVERLAY_COMPACT.0, OVERLAY_COMPACT.1)).map_err(map_err)?;
        win.set_resizable(false).map_err(map_err)?;
    } else {
        let (w, h) = OVERLAY_FULL_SIZE.lock().ok().and_then(|g| *g).unwrap_or(OVERLAY_FULL_DEFAULT);
        win.set_resizable(true).map_err(map_err)?;
        win.set_min_size(Some(tauri::LogicalSize::new(320.0, 96.0))).map_err(map_err)?;
        win.set_size(tauri::LogicalSize::new(w, h)).map_err(map_err)?;
    }
    Ok(())
}

/// Floating mode: the subtitles window with the controls, the main window out of the
/// way in the tray. Must run off the UI thread (it may create the overlay).
pub fn enter_overlay_mode(app: &AppHandle) -> Result<(), AppError> {
    match app.get_webview_window(OVERLAY_WINDOW_LABEL) {
        Some(win) => {
            let _ = win.show();
        }
        None => {
            toggle_overlay_window(app)?;
        }
    }
    if let Some(win) = app.get_webview_window(MAIN_WINDOW_LABEL) {
        let _ = win.hide();
    }
    Ok(())
}

/// Back to the normal window: the main window in front, the overlay closed.
pub fn enter_main_mode(app: &AppHandle) -> Result<(), AppError> {
    show_main_window(app)?;
    hide_overlay_window(app);
    Ok(())
}

/// Hides the overlay if it exists (never creates it).
pub fn hide_overlay_window(app: &AppHandle) {
    if let Some(win) = app.get_webview_window(OVERLAY_WINDOW_LABEL) {
        let _ = win.hide();
    }
}

/// Toggles the overlay from a context where window creation would deadlock
/// (tray menu handlers, global shortcut callbacks).
pub fn toggle_overlay_window_detached(app: &AppHandle) {
    let handle = app.clone();
    std::thread::spawn(move || {
        if let Err(err) = toggle_overlay_window(&handle) {
            warn!(error = %err, "No se pudo alternar la mini-ventana de subtítulos");
        }
    });
}

pub fn setup_system_tray(app: &tauri::App) -> Result<(), AppError> {
    let (normal_icon, _rec_icon) = build_tray_icons()?;

    let open_item = MenuItem::with_id(app, "tray_open", "Abrir Transcriptor", true, None::<&str>)
        .map_err(|err| AppError::Internal(format!("Error creando menú tray ({err}).")))?;
    let overlay_item = MenuItem::with_id(
        app,
        "tray_overlay",
        "Mini-ventana de subtítulos (Overlay)",
        true,
        None::<&str>,
    )
    .map_err(|err| AppError::Internal(format!("Error creando menú tray ({err}).")))?;
    let mode_item = MenuItem::with_id(
        app,
        "tray_switch_mode",
        "Cambiar entre ventana principal y flotante",
        true,
        None::<&str>,
    )
    .map_err(|err| AppError::Internal(format!("Error creando menú tray ({err}).")))?;
    let toggle_rec_item = MenuItem::with_id(
        app,
        "tray_toggle_recording",
        "Iniciar / Detener grabación",
        true,
        None::<&str>,
    )
    .map_err(|err| AppError::Internal(format!("Error creando menú tray ({err}).")))?;
    let sep = PredefinedMenuItem::separator(app)
        .map_err(|err| AppError::Internal(format!("Error creando menú tray ({err}).")))?;
    let quit_item = MenuItem::with_id(app, "tray_quit", "Salir", true, None::<&str>)
        .map_err(|err| AppError::Internal(format!("Error creando menú tray ({err}).")))?;

    let menu = Menu::with_items(
        app,
        &[&open_item, &overlay_item, &mode_item, &toggle_rec_item, &sep, &quit_item],
    )
    .map_err(|err| AppError::Internal(format!("Error ensamblando menú tray ({err}).")))?;

    TrayIconBuilder::with_id(TRAY_ID)
        .icon(normal_icon)
        .tooltip("Transcriptor — Listo")
        .menu(&menu)
        .show_menu_on_left_click(false)
        .on_menu_event(|app, event| match event.id().as_ref() {
            "tray_open" => {
                let _ = enter_main_mode(app);
            }
            "tray_overlay" => {
                toggle_overlay_window_detached(app);
            }
            "tray_switch_mode" => {
                let handle = app.clone();
                std::thread::spawn(move || {
                    let main_visible = handle
                        .get_webview_window(MAIN_WINDOW_LABEL)
                        .and_then(|w| w.is_visible().ok())
                        .unwrap_or(false);
                    let result = if main_visible { enter_overlay_mode(&handle) } else { enter_main_mode(&handle) };
                    if let Err(err) = result {
                        warn!(error = %err, "No se pudo cambiar de ventana");
                    }
                });
            }
            "tray_toggle_recording" => {
                let _ = app.emit(
                    "app:shortcut",
                    AppShortcutEvent {
                        action: "toggleRecording".to_string(),
                        paused: None,
                        mic_muted: None,
                        timestamp_ms: None,
                    },
                );
            }
            "tray_quit" => {
                shutdown_app(app);
            }
            _ => {}
        })
        .on_tray_icon_event(|tray, event| {
            if let TrayIconEvent::Click {
                button: MouseButton::Left,
                button_state: MouseButtonState::Up,
                ..
            } = event
            {
                // Back to the normal window; the floating one closes (switching modes).
                let _ = enter_main_mode(tray.app_handle());
            }
        })
        .build(app)
        .map_err(|err| AppError::Internal(format!("Error creando System Tray ({err}).")))?;

    Ok(())
}

pub fn update_tray_recording_state(app: &AppHandle, is_recording: bool) {
    let Some(tray) = app.tray_by_id(TRAY_ID) else {
        return;
    };
    if let Ok((normal, recording)) = build_tray_icons() {
        let icon = if is_recording { recording } else { normal };
        let _ = tray.set_icon(Some(icon));
    }
    let tooltip = if is_recording {
        "Transcriptor — Grabando y transcribiendo en vivo"
    } else {
        "Transcriptor — Listo"
    };
    let _ = tray.set_tooltip(Some(tooltip));
}

pub fn register_app_shortcuts(
    app: &AppHandle,
    settings: &AppSettingsRecord,
) -> Result<(), AppError> {
    let gs = app.global_shortcut();
    let _ = gs.unregister_all();

    // Every shortcut is tried: one that another program already owns must not leave
    // the others unregistered. The failures are reported together at the end.
    let mut failures: Vec<String> = Vec::new();
    for (key, action) in [
        (&settings.hotkey_toggle_recording, "toggleRecording"),
        (&settings.hotkey_toggle_pause, "togglePause"),
        (&settings.hotkey_toggle_mute, "toggleMute"),
        (&settings.hotkey_quick_bookmark, "quickBookmark"),
        (&settings.hotkey_toggle_overlay, "toggleOverlay"),
    ] {
        if let Err(err) = bind_shortcut(app, key, action) {
            failures.push(err.to_string());
        }
    }
    if failures.is_empty() {
        Ok(())
    } else {
        Err(AppError::Internal(format!(
            "Algunos atajos no se pudieron activar (puede que otro programa los esté usando): {}",
            failures.join(" · ")
        )))
    }
}

fn bind_shortcut(
    app: &AppHandle,
    raw_shortcut: &str,
    action: &'static str,
) -> Result<(), AppError> {
    let clean = raw_shortcut.trim();
    if clean.is_empty() {
        return Ok(());
    }

    let shortcut: Shortcut = clean.parse().map_err(|err| {
        AppError::Internal(format!(
            "Atajo global inválido «{clean}»: {err}. Usa un formato como Ctrl+Shift+R."
        ))
    })?;

    app.global_shortcut()
        .on_shortcut(shortcut, move |app_handle, _sc, event| {
            if event.state() != ShortcutState::Pressed {
                return;
            }
            handle_shortcut_action(app_handle, action);
        })
        .map_err(|err| {
            AppError::Internal(format!(
                "No se pudo registrar el atajo global «{clean}» (puede estar ocupado por otra app): {err}"
            ))
        })?;

    Ok(())
}

fn handle_shortcut_action(app: &AppHandle, action: &'static str) {
    let state = app.state::<AppState>();
    match action {
        "toggleRecording" => {
            let _ = app.emit(
                "app:shortcut",
                AppShortcutEvent {
                    action: "toggleRecording".to_string(),
                    paused: None,
                    mic_muted: None,
                    timestamp_ms: None,
                },
            );
        }
        "togglePause" => {
            if let Ok(status) = state.live_pipeline.toggle_paused() {
                let _ = app.emit(
                    "app:shortcut",
                    AppShortcutEvent {
                        action: "togglePause".to_string(),
                        paused: Some(status.paused),
                        mic_muted: Some(status.mic_muted),
                        timestamp_ms: None,
                    },
                );
            }
        }
        "toggleMute" => {
            if let Ok(status) = state.live_pipeline.toggle_mic_muted() {
                let _ = app.emit(
                    "app:shortcut",
                    AppShortcutEvent {
                        action: "toggleMute".to_string(),
                        paused: Some(status.paused),
                        mic_muted: Some(status.mic_muted),
                        timestamp_ms: None,
                    },
                );
            }
        }
        "toggleOverlay" => {
            toggle_overlay_window_detached(app);
        }
        "quickBookmark" => {
            let status = state.live_pipeline.status();
            if status.active {
                if let Some(sid) = status.session_id.as_deref() {
                    if let Ok(db) = state.db.lock() {
                        if let Err(err) = db.create_note(
                            sid,
                            status.elapsed_ms,
                            "Marcador rápido (atajo global)",
                        ) {
                            warn!(error = %err, "No se pudo guardar marcador rápido global");
                        }
                    }
                    let _ = app.emit(
                        "app:shortcut",
                        AppShortcutEvent {
                            action: "quickBookmark".to_string(),
                            paused: Some(status.paused),
                            mic_muted: Some(status.mic_muted),
                            timestamp_ms: Some(status.elapsed_ms),
                        },
                    );
                }
            }
        }
        _ => {}
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn tray_icons_build_normal_and_recording_dot_images() {
        let (normal, recording) = build_tray_icons().expect("build tray icons");
        assert_eq!(normal.width(), recording.width());
        assert_eq!(normal.height(), recording.height());
        assert!(normal.width() >= 16);
        assert_ne!(normal.rgba(), recording.rgba());

        let has_red_dot = recording
            .rgba()
            .as_chunks::<4>()
            .0
            .iter()
            .any(|px| px[0] >= 220 && px[1] <= 60 && px[2] <= 70 && px[3] == 255);
        assert!(has_red_dot, "recording icon must draw bright red indicator dot");
    }
}
