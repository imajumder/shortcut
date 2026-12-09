mod automation;
mod automation_center;
mod capabilities;
mod captions;
mod commands;
mod database;
mod error;
mod filesystem;
mod hardware;
mod jobs;
mod media;
mod models;
mod ollama;
mod paths;
mod pipelines;
mod process;
mod render;
mod state;
mod time;

use std::sync::Arc;

use tauri::menu::{CheckMenuItem, Menu, MenuItem};
use tauri::tray::{TrayIconBuilder, TrayIconEvent};
use tauri::{AppHandle, Manager, RunEvent, WindowEvent};
use tauri_plugin_log::{Target, TargetKind};

use crate::automation_center::{
    AutomationCenter, AutomationCenterSettings,
};
use crate::models::ModelManager;
use crate::paths::AppPaths;
use database::Database;
use pipelines::PipelineManager;
use process::BackendManager;
use render::ExportManager;
use state::AppState;

/// The tray menu checkbox kept in sync with the background setting.
pub struct TrayHandle {
    pub background: CheckMenuItem<tauri::Wry>,
}

fn show_main_window(app: &AppHandle) {
    if let Some(window) = app.get_webview_window("main") {
        let _ = window.show();
        let _ = window.set_focus();
    }
}

fn set_background_mode(app: &AppHandle, enabled: bool) {
    let Some(state) = app.try_state::<AppState>() else {
        return;
    };
    let Ok(settings) = state
        .db
        .with_connection(AutomationCenterSettings::load)
    else {
        return;
    };
    let next = AutomationCenterSettings {
        background_enabled: enabled,
        ..settings
    };
    let now = crate::time::now_rfc3339();
    match state.db.with_connection(|connection| next.save(connection, &now)) {
        Ok(()) => {
            if let Some(tray) = app.try_state::<TrayHandle>() {
                let _ = tray.background.set_checked(enabled);
            }
        }
        Err(error) => {
            log::warn!("Could not change the background mode: {error}");
            // Keep the tray checkbox truthful: the setting did not change.
            if let Some(tray) = app.try_state::<TrayHandle>() {
                let _ = tray.background.set_checked(!enabled);
            }
        }
    }
}

/// Build the tray icon. It stays visible in the notification area, which is
/// what lets background mode keep running with the window closed.
fn setup_tray(app: &tauri::App) -> tauri::Result<()> {
    let enabled = app
        .try_state::<AppState>()
        .map(|state| state.automation.background_enabled())
        .unwrap_or(false);

    let show = MenuItem::with_id(app, "show", "Open Shortcut", true, None::<&str>)?;
    let background = CheckMenuItem::with_id(
        app,
        "background",
        "Run in background",
        true,
        enabled,
        None::<&str>,
    )?;
    let quit = MenuItem::with_id(app, "quit", "Quit", true, None::<&str>)?;
    let menu = Menu::with_items(app, &[&show, &background, &quit])?;

    let mut builder = TrayIconBuilder::with_id("shortcut")
        .tooltip("Shortcut")
        .menu(&menu)
        .show_menu_on_left_click(false)
        .on_menu_event(|app, event| match event.id.as_ref() {
            "show" => show_main_window(app),
            "background" => {
                let current = app
                    .try_state::<AppState>()
                    .map(|state| state.automation.background_enabled())
                    .unwrap_or(false);
                set_background_mode(app, !current);
            }
            "quit" => app.exit(0),
            _ => {}
        })
        .on_tray_icon_event(|tray, event| {
            if let TrayIconEvent::DoubleClick { .. } = event {
                show_main_window(tray.app_handle());
            }
        });

    if let Some(icon) = app.default_window_icon() {
        builder = builder.icon(icon.clone());
    }
    builder.build(app)?;
    app.manage(TrayHandle { background });
    Ok(())
}

/// Closing the window hides it while background mode is on, so scheduled
/// processing keeps running. Otherwise the app exits normally.
fn setup_close_to_tray(app: &tauri::App) {
    let Some(window) = app.get_webview_window("main") else {
        return;
    };
    let handle = app.handle().clone();
    window.on_window_event(move |event| {
        if let WindowEvent::CloseRequested { api, .. } = event {
            let enabled = handle
                .try_state::<AppState>()
                .map(|state| state.automation.background_enabled())
                .unwrap_or(false);
            if enabled {
                api.prevent_close();
                if let Some(window) = handle.get_webview_window("main") {
                    let _ = window.hide();
                }
            }
        }
    });
}

/// Keep the window inside the screen. A 1440x900 window is larger than a
/// 1920x1200 desktop at 150% scaling, and the OS does not shrink it for us, so
/// the right and bottom edges would sit off-screen. The configured size is an
/// upper bound, not a promise.
fn fit_window_to_screen(app: &tauri::AppHandle) {
    let Some(window) = app.get_webview_window("main") else {
        return;
    };
    // The window opens maximized; resizing it here would restore it to a
    // floating size, so the clamp only applies to non-maximized windows.
    if window.is_maximized().unwrap_or(false) || window.is_fullscreen().unwrap_or(false) {
        return;
    }
    let Ok(Some(monitor)) = window.current_monitor() else {
        return;
    };
    let (Ok(outer), Ok(inner)) = (window.outer_size(), window.inner_size()) else {
        return;
    };
    if outer.width == 0 || outer.height == 0 {
        return;
    }

    let scale = monitor.scale_factor().max(1.0);
    let area = monitor.work_area().size;
    // Leave a margin so the frame never touches the edge of the desktop.
    let max_outer_width = f64::from(area.width) * 0.92;
    let max_outer_height = f64::from(area.height) * 0.92;

    // "set_size" sets the client area, so account for the title bar and borders.
    let frame_width = f64::from(outer.width.saturating_sub(inner.width));
    let frame_height = f64::from(outer.height.saturating_sub(inner.height));
    let outer_width = f64::from(outer.width);
    let outer_height = f64::from(outer.height);

    let width = ((outer_width.min(max_outer_width) - frame_width) / scale).max(880.0);
    let height = ((outer_height.min(max_outer_height) - frame_height) / scale).max(600.0);
    let fits = (width * scale + frame_width - outer_width).abs() < 2.0
        && (height * scale + frame_height - outer_height).abs() < 2.0;
    if fits {
        return;
    }

    if window
        .set_size(tauri::LogicalSize::new(width, height))
        .is_ok()
    {
        let _ = window.center();
    }
}

pub fn run() {
    let paths = AppPaths::resolve().unwrap_or_else(|error| {
        panic!("Shortcut could not initialise application storage: {error}")
    });

    let database = Database::open(&paths.database_path).unwrap_or_else(|error| {
        panic!(
            "Shortcut could not open its project database at {}: {error}",
            paths.database_path.display()
        )
    });

    let log_targets = vec![
        Target::new(TargetKind::Stdout),
        Target::new(TargetKind::Folder {
            path: paths.logs_dir.clone(),
            file_name: Some("clipforge".to_string()),
        }),
    ];

    let builder = tauri::Builder::default()
        .plugin(
            tauri_plugin_log::Builder::new()
                .targets(log_targets)
                .level(log::LevelFilter::Info)
                .build(),
        )
        .plugin(tauri_plugin_dialog::init())
        .plugin(tauri_plugin_opener::init())
        .setup(move |app| {
            fit_window_to_screen(app.handle());

            let backend = Arc::new(BackendManager::new(app.handle().clone()));
            if let Err(error) = backend.start() {
                log::warn!("The AI engine could not be started at launch: {error}");
            }

            // The job manager shares the database and the engine handle. Its
            // hook is weak, so neither side keeps the other alive forever.
            let jobs = jobs::JobManager::new(
                app.handle().clone(),
                database.clone(),
                Arc::clone(&backend),
                paths.clone(),
            );
            jobs.install_hook();
            match jobs.recover_interrupted() {
                Ok(0) => {}
                Ok(count) => log::warn!("Marked {count} interrupted job(s) as failed."),
                Err(error) => log::warn!("Could not recover interrupted jobs: {error}"),
            }

            let exports = ExportManager::new(app.handle().clone(), database.clone());
            match exports.recover_interrupted() {
                Ok(0) => {}
                Ok(count) => log::warn!("Marked {count} interrupted export(s) as failed."),
                Err(error) => log::warn!("Could not recover interrupted exports: {error}"),
            }

            let models = ModelManager::new(app.handle().clone(), paths.models_dir.clone());

            // The pipeline listens to terminal job/export events. Hooks are
            // installed before any run can start.
            let pipelines = PipelineManager::new(
                app.handle().clone(),
                database.clone(),
                Arc::clone(&jobs),
                Arc::clone(&exports),
            );
            pipelines.install_hooks();
            match pipelines.recover_interrupted() {
                Ok(0) => {}
                Ok(count) => log::warn!("Marked {count} interrupted pipeline run(s) as failed."),
                Err(error) => log::warn!("Could not recover interrupted pipeline runs: {error}"),
            }

            // Verify the JSONL handshake in the background so a broken engine
            // is surfaced in the logs and status without blocking the window.
            let handshake_backend = Arc::clone(&backend);
            std::thread::Builder::new()
                .name("clipforge-engine-handshake".to_string())
                .spawn(move || match handshake_backend.ping() {
                    Ok(value) => log::info!(
                        "AI engine handshake succeeded (engine {}).",
                        value
                            .get("engineVersion")
                            .and_then(|version| version.as_str())
                            .unwrap_or("unknown")
                    ),
                    Err(error) => log::warn!("AI engine handshake failed: {error}"),
                })?;

            // The watcher shares the pipeline manager; it only acts when the
            // user enabled background mode in Automate.
            let automation = AutomationCenter::start(
                app.handle().clone(),
                database.clone(),
                Arc::clone(&pipelines),
                paths.projects_root.clone(),
            );

            app.manage(AppState {
                app_handle: app.handle().clone(),
                paths,
                db: database,
                backend,
                jobs,
                exports,
                models,
                pipelines,
                automation,
            });

            setup_tray(app)?;
            setup_close_to_tray(app);

            log::info!("Shortcut {} started.", env!("CARGO_PKG_VERSION"));
            Ok(())
        })
        .invoke_handler(tauri::generate_handler![
            commands::app_info::get_app_info,
            commands::system::get_system_capabilities,
            commands::system::get_backend_status,
            commands::system::ping_backend,
            commands::system::open_project_repository,
            commands::system::open_release_url,
            commands::system::check_for_updates,
            commands::projects::create_project,
            commands::projects::delete_project,
            commands::projects::list_projects,
            commands::projects::reveal_project,
            commands::projects::reveal_app_path,
            commands::media::get_media_capabilities,
            commands::media::list_media,
            commands::media::import_media,
            commands::media::remove_media,
            commands::media::create_preview,
            commands::media::get_waveform,
            commands::jobs::list_jobs,
            commands::jobs::start_job,
            commands::jobs::cancel_job,
            commands::transcripts::get_transcript,
            commands::transcripts::get_transcription_status,
            commands::scenes::list_scenes,
            commands::scenes::merge_scenes,
            commands::scenes::split_scene,
            commands::highlights::list_highlights,
            commands::highlights::set_highlight_feedback,
            commands::highlights::get_highlight_feedback,
            commands::clips::get_clip_options,
            commands::clips::plan_clip_reframe,
            commands::clips::create_clip,
            commands::clips::list_clips,
            commands::clips::get_clip,
            commands::clips::update_clip,
            commands::clips::delete_clip,
            commands::exports::list_exports,
            commands::exports::start_export,
            commands::exports::cancel_export,
            commands::exports::reveal_export,
            commands::models::list_models,
            commands::models::install_model,
            commands::models::cancel_model_install,
            commands::models::remove_model,
            commands::models::get_model_preferences,
            commands::models::set_speech_model,
            commands::models::set_ranker_model,
            commands::models::set_use_gpu,
            commands::models::get_hardware_profile,
            commands::models::list_ollama_models,
            commands::subtitles::get_clip_captions,
            commands::subtitles::generate_clip_captions,
            commands::subtitles::save_clip_captions,
            commands::subtitles::delete_clip_captions,
            commands::subtitles::set_clip_caption_style,
            commands::ranking::get_llm_status,
            commands::ranking::set_llm_ranking_enabled,
            commands::pipelines::list_pipelines,
            commands::pipelines::start_pipeline,
            commands::pipelines::cancel_pipeline,
            commands::pipelines::get_automation_settings,
            commands::pipelines::set_automation_settings,
            commands::automation_center::get_automation_center_settings,
            commands::automation_center::set_automation_center_settings,
            commands::automation_center::list_watched_files,
            commands::automation_center::scan_watch_folder_now,
            commands::automation_center::get_youtube_status,
            commands::automation_center::save_youtube_credentials,
            commands::automation_center::clear_youtube_credentials,
            commands::automation_center::verify_youtube,
        ]);

    let app = builder
        .build(tauri::generate_context!())
        .expect("Shortcut failed to build the desktop application");

    app.run(|app_handle, event| {
        if matches!(event, RunEvent::Exit) {
            if let Some(state) = app_handle.try_state::<AppState>() {
                state.backend.shutdown();
            }
        }
    });
}
