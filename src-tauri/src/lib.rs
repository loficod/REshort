pub mod editor;
pub mod hash;
pub mod ingest;
pub mod models;
pub mod ranker;
pub mod signals;
pub mod subtitles;
pub mod transcribe;

#[cfg_attr(mobile, tauri::mobile_entry_point)]
pub fn run() {
    tauri::Builder::default()
        .run(tauri::generate_context!())
        .expect("error while running ClipForge-RS (REshort)");
}
