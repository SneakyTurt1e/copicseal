mod comark;
mod compress;
mod config;
mod db;
mod exif;
mod exiftool;
mod font;
mod fs;
mod jpeg_segments;
mod logo;
mod plugin;
mod rename;
mod system;
mod update;
mod window;

use tauri::Manager;

#[cfg_attr(mobile, tauri::mobile_entry_point)]
pub fn run() {
    let thumbnail_scheduler = fs::create_thumbnail_scheduler();

    tauri::Builder::default()
        .manage(thumbnail_scheduler)
        .manage(compress::CompressState::default())
        .manage(update::UpdateState::default())
        .plugin(
            tauri_plugin_sql::Builder::default()
                .add_migrations(db::DATABASE_URL, db::migrations())
                .build(),
        )
        .setup(|app| {
            let config = config::get_config(app.handle().clone()).unwrap_or_default();
            if config.cache.auto_cleanup_on_startup {
                let _ = fs::auto_cleanup_cache(&config.cache.directory, config.cache.max_age_days);
            }
            // 导出目录可能还没被创建过（默认目录是新建的，或者用户刚改过），
            // 先建出来，这样「打开」按钮和导出完成提示里的目录链接立刻可用
            let _ = std::fs::create_dir_all(&config.output.default_path);

            // 资源协议（`asset://`）的访问范围：配置里已收成空表，这里只放行真正需要
            // 预览的两个目录。以前配置是 `scope: ["**"]`——渲染进程能读整块磁盘。
            let scope = app.asset_protocol_scope();
            let _ = scope.allow_directory(&config.cache.directory, true);
            // 导出目录、保存目录（自定义 Logo 与字体都放在 save_directory 下）以及
            // 应用配置目录（Comark 模板素材）：这些都是应用自己的位置，预览要靠 asset://
            for directory in [
                config.output.default_path.as_str(),
                config.save_directory.as_str(),
            ] {
                if !directory.trim().is_empty() {
                    let _ = scope.allow_directory(directory, true);
                }
            }
            if let Ok(config_dir) = app.path().app_config_dir() {
                let _ = scope.allow_directory(&config_dir, true);
            }
            // window::apply_main_window_frame_mode(app.handle(), &config.window_frame_mode)?;

            Ok(())
        })
        .plugin(tauri_plugin_opener::init())
        .plugin(tauri_plugin_dialog::init())
        .plugin(tauri_plugin_updater::Builder::new().build())
        .invoke_handler(tauri::generate_handler![
            fs::read_image_file,
            fs::list_image_files_in_directory,
            fs::write_file,
            fs::save_export_file,
            fs::convert_heic_to_jpeg,
            fs::import_image_to_cache,
            fs::import_image_bytes_to_cache,
            fs::get_cache_overview,
            fs::clear_cache,
            fs::cleanup_cache,
            fs::path_exists,
            fs::open_directory,
            fs::stage_dropped_file,
            rename::read_directory_entries,
            rename::apply_batch_rename,
            rename::undo_batch_rename,
            rename::copy_batch_rename,
            rename::undo_copy_batch,
            compress::list_images,
            compress::probe_images,
            compress::create_image_preview,
            compress::compress_images,
            compress::cancel_compress,
            config::get_config,
            config::update_config,
            config::get_device_id,
            window::apply_window_frame_mode,
            window::open_devtools,
            plugin::list_plugins,
            plugin::fetch_plugin_manifest,
            plugin::install_plugin,
            plugin::remove_plugin,
            exiftool::read_exiftool_metadata,
            logo::import_logo_file,
            logo::read_logo_svg,
            logo::remove_logo_file,
            comark::list_comark_templates,
            comark::upsert_comark_template,
            comark::remove_comark_template,
            comark::set_comark_template_enabled,
            exif::read_exif,
            exif::extract_jpeg_exif,
            exif::insert_jpeg_exif,
            font::list_system_fonts,
            font::inline_system_font,
            font::import_font_file,
            font::import_font_bytes,
            font::remove_font_file,
            font::inline_imported_font,
            system::get_app_info,
            system::open_external,
            update::check_update,
            update::download_and_install_update,
        ])
        .run(tauri::generate_context!())
        .expect("error while running tauri application");
}
