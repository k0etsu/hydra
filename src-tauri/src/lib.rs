mod commands;
mod compositor_poc;
mod mpv;
mod mpv_gpu;
mod overlay;
mod streamlink;

use commands::AppState;

#[cfg_attr(mobile, tauri::mobile_entry_point)]
pub fn run() {
    tauri::Builder::default()
        .plugin(tauri_plugin_opener::init())
        .plugin(tauri_plugin_store::Builder::new().build())
        .manage(AppState::new())
        .invoke_handler(tauri::generate_handler![
            commands::add_stream,
            commands::remove_stream,
            commands::reload_stream,
            commands::resize_tile,
            commands::frame_consumed,
            commands::set_mute,
            commands::set_volume,
            commands::set_focus,
            commands::toggle_pause,
            commands::add_gpu_stream,
            commands::remove_gpu_stream,
            commands::set_gpu_bounds,
            commands::set_gpu_mute,
            commands::debug_log,
            compositor_poc::spawn_composition_poc,
        ])
        .run(tauri::generate_context!())
        .expect("error while running tauri application");
}
