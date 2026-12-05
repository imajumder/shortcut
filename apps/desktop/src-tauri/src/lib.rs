mod capabilities;
mod commands;
mod database;
mod error;
mod filesystem;
mod jobs;
mod media;
mod paths;
mod process;
mod render;
mod state;
mod time;

use std::sync::Arc;

use tauri::{Manager, RunEvent};
use tauri_plugin_log::{Target, TargetKind};

use database::Database;
use paths::AppPaths;
use process::BackendManager;
use render::ExportManager;
use state::AppState;

pub fn run() {
    let paths = AppPaths::resolve().unwrap_or_else(|error| {
        panic!("ClipForge could not initialise application storage: {error}")
    });

    let database = Database::open(&paths.database_path).unwrap_or_else(|error| {
        panic!(
            "ClipForge could not open its project database at {}: {error}",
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

            app.manage(AppState {
                paths,
                db: database,
                backend,
                jobs,
                exports,
            });

            log::info!("ClipForge AI {} started.", env!("CARGO_PKG_VERSION"));
            Ok(())
        })
        .invoke_handler(tauri::generate_handler![
            commands::app_info::get_app_info,
            commands::system::get_system_capabilities,
            commands::system::get_backend_status,
            commands::system::ping_backend,
            commands::projects::create_project,
            commands::projects::list_projects,
            commands::projects::reveal_project,
            commands::projects::reveal_app_path,
            commands::media::get_media_capabilities,
            commands::media::list_media,
            commands::media::import_media,
            commands::media::remove_media,
            commands::jobs::list_jobs,
            commands::jobs::start_job,
            commands::jobs::cancel_job,
            commands::transcripts::get_transcript,
            commands::transcripts::get_transcription_status,
            commands::scenes::list_scenes,
            commands::highlights::list_highlights,
            commands::clips::get_clip_options,
            commands::clips::create_clip,
            commands::clips::list_clips,
            commands::clips::get_clip,
            commands::clips::update_clip,
            commands::clips::delete_clip,
            commands::exports::list_exports,
            commands::exports::start_export,
            commands::exports::cancel_export,
            commands::exports::reveal_export,
        ]);

    let app = builder
        .build(tauri::generate_context!())
        .expect("ClipForge failed to build the desktop application");

    app.run(|app_handle, event| {
        if matches!(event, RunEvent::Exit) {
            if let Some(state) = app_handle.try_state::<AppState>() {
                state.backend.shutdown();
            }
        }
    });
}
