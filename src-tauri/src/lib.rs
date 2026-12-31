pub mod ai_provider;
pub mod commands;
pub mod editor;
pub mod hash;
pub mod ingest;
pub mod jobs;
pub mod models;
pub mod preview;
pub mod proc_util;
pub mod ranker;
pub mod signals;
pub mod subtitles;
pub mod timeline;
pub mod transcribe;

use commands::{resolve_app_dirs, AppState};
use jobs::JobManager;
use preview::PreviewServer;

#[cfg_attr(mobile, tauri::mobile_entry_point)]
pub fn run() {
    let preview_server = tauri::async_runtime::block_on(PreviewServer::start())
        .expect("failed to start local HTTP Range preview server");
    let (data_root, profiles_root, providers_config_path) = resolve_app_dirs();

    let state = AppState {
        jobs: JobManager::new(),
        preview_server,
        data_root,
        profiles_root,
        providers_config_path,
    };

    tauri::Builder::default()
        .manage(state)
        .invoke_handler(tauri::generate_handler![
            commands::analyze_vod,
            commands::export_clips,
            commands::cancel_job,
            commands::get_cache,
            commands::inspect_vod,
            commands::extract_preview_frame,
            commands::enhance_clip_subtitles,
            commands::list_ai_providers,
            commands::save_ai_provider,
            commands::delete_ai_provider,
            commands::test_ai_provider,
            commands::get_vod_usage,
            commands::plan_long_video,
            commands::recompile_long_video_plan,
            commands::export_long_video,
            commands::export_long_video_edl,
            commands::prepare_preview,
            commands::list_profiles,
            commands::save_profile,
            commands::pick_file_dialog,
            commands::pick_folder_dialog,
        ])
        .run(tauri::generate_context!())
        .expect("error while running ClipForge-RS (REshort)");
}
