#![cfg_attr(not(test), deny(clippy::unwrap_used, clippy::expect_used))]

pub mod activity;
pub mod ai;
pub mod audio;
pub mod commands;
pub mod db;
pub mod desktop;
pub mod error;
pub mod export;
pub mod jobs;
pub mod memory;
pub mod models;
mod jobobject;
pub mod paths;
pub mod security;
pub mod stt;
pub mod transcripts;
pub mod updates;

use std::sync::{Arc, Mutex};

use tauri::{Manager, WindowEvent};
use tracing::{error, info, warn};

use crate::ai::AiStreamRegistry;
use crate::audio::capture::AudioManager;
use crate::commands::ai::{
    cancel_ai_stream, clear_session_chat, delete_ai_profile, delete_prompt_template,
    delete_session_ai_output, get_local_llm_status, get_session_ai_state, list_ai_profiles,
    list_prompt_templates, stop_local_llm, translate_session, use_local_llm_model,
    reset_builtin_templates, run_prompt_template, save_ai_profile, save_prompt_template,
    stream_session_chat, test_ai_profile_connection, probe_ai_model,
};
use crate::commands::audio::{
    get_audio_status, set_audio_levels_enabled, list_audio_sources, record_audio_test, start_audio_capture,
    stop_audio_capture,
};
use crate::commands::library::{
    create_folder, create_note, create_session, create_tag, delete_folder, delete_note,
    delete_segment, delete_segments, delete_session, delete_tag, export_session_content, export_session_to_file,
    get_session_detail, list_folders, list_sessions, list_tags, merge_segments, rename_speaker,
    search_transcripts, set_session_tags, split_segment, update_folder, update_note,
    update_segment, update_session, archive_sessions, delete_sessions_audio,
    compress_sessions_audio, delete_sessions_permanently, empty_trash, export_ai_output, finalize_stuck_session,
    get_maintenance_report, move_sessions_to_folder, restore_sessions, reveal_session_audio,
    run_library_maintenance, search_documents, set_tags_on_sessions, tag_sessions, trash_sessions,
};
use crate::commands::models::{
    add_hub_model, cancel_model_download, delete_model, download_model, import_local_model,
    list_hub_files, list_model_catalog, search_hub_models,
    pause_model_download, transcribe_wav_offline,
};
use crate::commands::rag::{
    clear_global_rag_chat, create_library_conversation, delete_library_conversation, export_library_conversation, save_library_conversation, save_chat_export, list_library_conversations, update_library_conversation, get_embedding_settings, get_rag_index_stats, index_single_session,
    list_global_rag_messages, reindex_all_sessions, save_embedding_settings, search_hybrid_rag,
    stream_global_rag_chat,
};
use crate::commands::updates::{check_for_updates, download_update, install_update};
use crate::commands::settings::{
    change_storage_location, get_app_settings, get_audio_storage_stats, get_storage_locations,
    hide_overlay_window, enter_overlay_mode, enter_main_mode, set_overlay_compact, restart_app, run_audio_retention_now, save_app_settings,
    show_main_window, toggle_overlay_window,
};
use crate::commands::stt::{
    add_live_quick_bookmark, set_live_preview, get_live_segments, get_live_status, import_and_transcribe_media,
    retranscribe_session,
    set_live_mic_muted, set_live_paused, set_live_transcription_paused, resume_live_transcription, import_audio_only, forecast_imports, forecast_retranscribe, cancel_job, transcribe_pending_gaps, forecast_gaps, start_live_transcription, stop_live_transcription,
};
use crate::commands::audio_files::{
    adopt_orphan_audio, convert_session_audio, delete_orphan_audio, export_session_audio,
    get_conversion_advice, get_session_audio_info, remove_sessions_audio_to_trash, scan_audio_folder,
};
use crate::commands::transcripts::{
    add_session_transcript, apply_transcript_merge, compare_session_transcript, create_manual_session,
    delete_session_transcript, get_session_transcript, list_session_transcripts, preview_transcript_file,
    preview_transcript_text, promote_session_transcript, review_transcript_differences, update_session_transcript,
};
use crate::commands::activity::{
    cancel_activity, clear_activity_history, enqueue_import, enqueue_gaps, enqueue_retranscribe, list_activity, move_activity, set_queue_paused,
};
use crate::commands::setup::{get_setup_completed, plan_setup, set_setup_completed};
use crate::commands::system::{get_system_status, refresh_hardware_report, AppState};
use crate::db::Database;
use crate::error::AppError;
use crate::models::downloader::ModelDownloader;
use crate::stt::hardware::detect_hardware;
use crate::stt::pipeline::LivePipelineManager;
use crate::ai::local_llm::LocalLlmServer;
use crate::stt::whisper_engine::WhisperEngine;

fn init_tracing() {
    let filter = tracing_subscriber::EnvFilter::try_from_default_env()
        .unwrap_or_else(|_| tracing_subscriber::EnvFilter::new("info"));
    let _ = tracing_subscriber::fmt().with_env_filter(filter).try_init();
}

fn initialize_app_state(app: &tauri::App) -> Result<AppState, AppError> {
    let default_data_dir = app.path().app_local_data_dir().map_err(|err| {
        AppError::Io(format!(
            "No se pudo resolver la carpeta local de datos ({err})."
        ))
    })?;
    std::fs::create_dir_all(&default_data_dir)?;

    let resolved = paths::resolve(&default_data_dir);
    let paths::ResolvedPaths {
        data_dir: app_data_dir,
        models_dir,
        audio_dir,
        registry_path,
        db_path,
        ..
    } = resolved;

    std::fs::create_dir_all(&app_data_dir)?;
    std::fs::create_dir_all(&models_dir)?;
    std::fs::create_dir_all(&audio_dir)?;

    // Audio playback goes through the asset protocol; allow the (possibly custom) audio folder.
    let _ = app.asset_protocol_scope().allow_directory(&audio_dir, true);

    let mut db = Database::open(&db_path)?;
    clean_partial_conversions(&audio_dir);
    recover_stuck_sessions(&db, &audio_dir);
    // A task that was running when the app closed goes back to the queue, which starts
    // paused: the user decides whether to continue, keep it paused, or cancel it.
    let interrupted = db.requeue_interrupted_activity().unwrap_or(0);
    if interrupted > 0 {
        info!(tasks = interrupted, "Actividades interrumpidas devueltas a la cola");
    }
    purge_expired_trash(&mut db, &audio_dir);
    if let Ok(retention) = db.apply_audio_retention(&audio_dir) {
        if retention.files_removed > 0 {
            info!(
                removed = retention.files_removed,
                bytes_freed = retention.bytes_freed,
                "Política de retención de audio aplicada al arrancar"
            );
        }
    }
    let hardware = detect_hardware();
    crate::stt::whisper_server::set_models_dir(&models_dir);
    crate::stt::whisper_server::set_gpu_preference(crate::stt::whisper_server::preferred_backends(&hardware));
    if let Ok(settings) = db.get_app_settings() {
        crate::stt::whisper_server::set_gpu_allowed(settings.acceleration != "cpu");
    }

    info!(
        data_dir = %app_data_dir.display(),
        models_dir = %models_dir.display(),
        backend = ?hardware.recommended_backend,
        gpus = hardware.gpus.len(),
        "Transcriptor inicializado correctamente"
    );

    Ok(AppState {
        db: Arc::new(Mutex::new(db)),
        hardware: Mutex::new(hardware),
        audio: Arc::new(AudioManager::new()),
        downloader: Arc::new(ModelDownloader::new()),
        whisper: Arc::new(Mutex::new(WhisperEngine::new())),
        live_pipeline: Arc::new(LivePipelineManager::new()),
        ai_streams: Arc::new(AiStreamRegistry::new()),
        jobs: Arc::new(jobs::JobRegistry::default()),
        engine_cache: Arc::new(stt::engine_cache::EngineCache::default()),
        queue: Arc::new(activity::QueueControl::default()),
        activity_stop: Arc::new(std::sync::atomic::AtomicBool::new(false)),
        local_llm: Arc::new(LocalLlmServer::new()),
        default_data_dir,
        app_data_dir,
        models_dir,
        audio_dir,
        registry_path,
    })
}

/// At startup nothing can be recording, so any session still "in progress" was
/// interrupted (crash, forced exit). Close it, keeping whatever audio was saved.
/// Closes sessions a crash left "in progress". Live recordings link their audio only
/// when they stop, so the file is looked up by session id and linked here: the audio
/// is the most important part of a session and must survive a crash.
/// Removes `<id>.partial.flac` files left by a crash during a FLAC conversion: the WAV
/// they were made from is the real recording and is kept (and linked on recovery).
fn clean_partial_conversions(audio_dir: &std::path::Path) {
    let Ok(entries) = std::fs::read_dir(audio_dir) else { return };
    for entry in entries.flatten() {
        let path = entry.path();
        let name = path.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
        if name.contains(".partial.") && path.is_file() {
            let _ = std::fs::remove_file(&path);
        }
    }
}

pub(crate) fn recover_stuck_sessions(db: &Database, audio_dir: &std::path::Path) {
    let Ok(stuck) = db.unfinished_sessions(&[]) else {
        return;
    };
    for (id, audio_path) in stuck {
        let audio_path = audio_path.or_else(|| crate::commands::library::find_unlinked_audio(audio_dir, &id));
        let audio_ms = audio_path
            .as_deref()
            .and_then(crate::commands::library::wav_duration_ms);
        if let Err(err) = db.finalize_session_now(&id, audio_ms, audio_path.as_deref()) {
            warn!(error = %err, session_id = %id, "No se pudo cerrar una sesión interrumpida");
        } else {
            info!(session_id = %id, "Sesión interrumpida cerrada al arrancar");
        }
    }
}

fn purge_expired_trash(db: &mut Database, audio_dir: &std::path::Path) {
    let days = db.get_app_settings().map(|s| s.trash_retention_days).unwrap_or(30);
    let Ok(ids) = db.expired_trash_ids(days) else {
        return;
    };
    if ids.is_empty() {
        return;
    }
    match db.delete_sessions_permanently(&ids) {
        Ok(audio) => {
            for path in audio {
                // Only files inside the audio folder, and to the Recycle Bin.
                let p = std::path::Path::new(&path);
                if p.is_file() && crate::paths::is_within(p, audio_dir) && trash::delete(p).is_err() {
                    let _ = std::fs::remove_file(p);
                }
            }
            info!(count = ids.len(), "Papelera vaciada (sesiones caducadas)");
        }
        Err(err) => warn!(error = %err, "No se pudo vaciar la papelera"),
    }
}

#[cfg_attr(mobile, tauri::mobile_entry_point)]
pub fn run() {
    init_tracing();

    let builder = tauri::Builder::default()
        // Must be the first plugin. A second copy of the app (relaunched from the Start
        // menu while the first sits in the tray) would open the same database, close
        // the live session as "stuck" and let its audio be deleted: instead it just
        // brings the running window to the front and exits.
        .plugin(tauri_plugin_single_instance::init(|app, _args, _cwd| {
            let _ = desktop::show_main_window(app);
        }))
        .plugin(tauri_plugin_global_shortcut::Builder::new().build())
        .plugin(tauri_plugin_dialog::init())
        .plugin(
            tauri_plugin_autostart::Builder::new()
                .args([desktop::AUTOSTART_ARG])
                .build(),
        )
        .setup(|app| {
            let state = initialize_app_state(app).inspect_err(|err| {
                error!(error = %err, "Error crítico durante el arranque");
            })?;
            let settings = state
                .db
                .lock()
                .map_err(|_| AppError::Database("No se pudo leer ajustes iniciales.".to_string()))?
                .get_app_settings()?;
            app.manage(state);
            desktop::setup_system_tray(app)?;
            // A queue left over from the last run waits for the user (paused), not started.
            let leftover = app.state::<AppState>().db.lock().ok().and_then(|db| db.list_open_activity().ok()).map(|l| !l.is_empty()).unwrap_or(false);
            if leftover {
                app.state::<AppState>().queue.set_paused(true);
            }
            crate::activity::worker::spawn(
                app.handle().clone(),
                app.state::<AppState>().queue.clone(),
                app.state::<AppState>().activity_stop.clone(),
            );
            app.state::<AppState>().audio.set_app_handle(app.handle().clone());
            desktop::apply_startup_visibility(app.handle(), &settings);
            if let Err(err) = desktop::register_app_shortcuts(app.handle(), &settings) {
                warn!(error = %err, "No se pudieron registrar todos los atajos globales al iniciar");
            }
            // Library search works out of the box: fetch its small offline model in the
            // background the first time (only when the settings use it).
            let handle = app.handle().clone();
            tauri::async_runtime::spawn(async move {
                let state = handle.state::<AppState>();
                if let Err(err) = crate::commands::rag::ensure_local_embedding_model(Some(&handle), &state).await {
                    warn!(error = %err, "No se pudo descargar el modelo de búsqueda por significado");
                }
            });
            Ok(())
        })
        .on_window_event(|window, event| {
            if let WindowEvent::CloseRequested { api, .. } = event {
                if window.label() == desktop::MAIN_WINDOW_LABEL {
                    let minimize = window
                        .app_handle()
                        .state::<AppState>()
                        .db
                        .lock()
                        .ok()
                        .and_then(|db| db.get_app_settings().ok())
                        .map(|s| s.minimize_to_tray)
                        .unwrap_or(true);
                    api.prevent_close();
                    // A recording in progress is never ended by a stray click on the X: the
                    // window goes to the tray and the recording carries on. Quit from the tray
                    // menu (or stop the recording first) to close the app for real.
                    let recording = window.app_handle().state::<AppState>().live_pipeline.status().active;
                    if minimize || recording {
                        let _ = window.hide();
                        if !recording {
                            desktop::hide_overlay_window(window.app_handle());
                        }
                    } else {
                        // The overlay window intercepts its own close, so letting only the
                        // main window close would leave an orphan process. Exit explicitly.
                        desktop::shutdown_app(window.app_handle());
                    }
                } else if window.label() == desktop::OVERLAY_WINDOW_LABEL {
                    api.prevent_close();
                    let _ = window.hide();
                }
            }
        })
        .invoke_handler(tauri::generate_handler![
            get_system_status,
            refresh_hardware_report,
            list_audio_sources,
            start_audio_capture,
            stop_audio_capture,
            get_audio_status,
            set_audio_levels_enabled,
            record_audio_test,
            list_model_catalog,
            download_model,
            pause_model_download,
            cancel_model_download,
            delete_model,
            import_local_model,
            transcribe_wav_offline,
            start_live_transcription,
            stop_live_transcription,
            set_live_paused,
            set_live_transcription_paused,
            resume_live_transcription,
            import_audio_only,
            forecast_imports,
            forecast_retranscribe,
            cancel_job,
            compress_sessions_audio,
            get_session_audio_info,
            get_conversion_advice,
            convert_session_audio,
            export_session_audio,
            scan_audio_folder,
            delete_orphan_audio,
            adopt_orphan_audio,
            remove_sessions_audio_to_trash,
            transcribe_pending_gaps,
            forecast_gaps,
            preview_transcript_file,
            preview_transcript_text,
            add_session_transcript,
            create_manual_session,
            list_session_transcripts,
            get_session_transcript,
            update_session_transcript,
            delete_session_transcript,
            promote_session_transcript,
            compare_session_transcript,
            review_transcript_differences,
            apply_transcript_merge,
            set_live_mic_muted,
            add_live_quick_bookmark,
            set_live_preview,
            list_activity,
            crate::commands::memory::loaded_models,
            crate::commands::memory::check_unload_transcription,
            crate::commands::memory::unload_transcription_model,
            crate::commands::memory::unload_local_ai_model,
            crate::commands::activity_check::activity_load,
            set_queue_paused,
            move_activity,
            cancel_activity,
            clear_activity_history,
            enqueue_import,
            enqueue_retranscribe,
            enqueue_gaps,
            get_live_status,
            get_live_segments,
            import_and_transcribe_media,
            list_folders,
            create_folder,
            update_folder,
            delete_folder,
            list_tags,
            create_tag,
            delete_tag,
            set_session_tags,
            list_sessions,
            get_session_detail,
            create_session,
            update_session,
            delete_session,
            update_segment,
            delete_segment,
            delete_segments,
            rename_speaker,
            merge_segments,
            split_segment,
            create_note,
            update_note,
            delete_note,
            search_transcripts,
            export_session_content,
            export_session_to_file,
            list_ai_profiles,
            save_ai_profile,
            delete_ai_profile,
            test_ai_profile_connection,
            probe_ai_model,
            plan_setup,
            get_setup_completed,
            set_setup_completed,
            list_prompt_templates,
            save_prompt_template,
            delete_prompt_template,
            reset_builtin_templates,
            get_session_ai_state,
            stream_session_chat,
            run_prompt_template,
            cancel_ai_stream,
            delete_session_ai_output,
            clear_session_chat,
            get_embedding_settings,
            save_embedding_settings,
            get_rag_index_stats,
            index_single_session,
            reindex_all_sessions,
            search_hybrid_rag,
            list_global_rag_messages,
            clear_global_rag_chat,
            list_library_conversations,
            create_library_conversation,
            update_library_conversation,
            delete_library_conversation,
            export_library_conversation,
            save_library_conversation,
            save_chat_export,
            stream_global_rag_chat,
            get_app_settings,
            save_app_settings,
            run_audio_retention_now,
            get_audio_storage_stats,
            toggle_overlay_window,
            hide_overlay_window,
            enter_overlay_mode,
            check_for_updates,
            download_update,
            install_update,
            enter_main_mode,
            set_overlay_compact,
            show_main_window,
            get_storage_locations,
            change_storage_location,
            restart_app,
            trash_sessions,
            restore_sessions,
            archive_sessions,
            delete_sessions_permanently,
            empty_trash,
            delete_sessions_audio,
            move_sessions_to_folder,
            tag_sessions,
            set_tags_on_sessions,
            finalize_stuck_session,
            get_maintenance_report,
            run_library_maintenance,
            reveal_session_audio,
            search_documents,
            export_ai_output,
            retranscribe_session,
            get_local_llm_status,
            stop_local_llm,
            use_local_llm_model,
            translate_session,
            search_hub_models,
            list_hub_files,
            add_hub_model
        ]);

    if let Err(err) = builder.run(tauri::generate_context!()) {
        error!(error = %err, "Error ejecutando el ciclo principal de Tauri");
    }
}
