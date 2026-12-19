pub mod commands;
pub mod protocol;
pub mod security;
pub mod state;
pub mod store;

use state::BackendState;
use tauri::Manager;

#[cfg_attr(mobile, tauri::mobile_entry_point)]
pub fn run() {
    let _ = rayon::ThreadPoolBuilder::new()
        .stack_size(8 * 1024 * 1024)
        .build_global();
    if let Ok(rt) = tokio::runtime::Builder::new_multi_thread()
        .enable_time()
        .thread_stack_size(8 * 1024 * 1024)
        .build()
    {
        tauri::async_runtime::set(rt.handle().clone());
        std::mem::forget(rt);
    }

    let backend = BackendState::new();
    let cli_files: Vec<String> = std::env::args()
        .skip(1)
        .filter(|arg| {
            let lower = arg.to_ascii_lowercase();
            (lower.ends_with(".pdf")
                || lower.ends_with(".jpg")
                || lower.ends_with(".jpeg")
                || lower.ends_with(".png")
                || lower.ends_with(".webp"))
                && std::path::Path::new(arg).is_file()
        })
        .collect();
    if let Ok(mut startup) = backend.startup_files.lock() {
        *startup = cli_files;
    }

    tauri::Builder::default()
        .plugin(tauri_plugin_dialog::init())
        .register_asynchronous_uri_scheme_protocol("bakwan", |ctx, request, responder| {
            protocol::handle_bakwan_protocol(ctx.app_handle(), request, responder);
        })
        .manage(backend)
        .setup(|app| {
            if let Some(win) = app.get_webview_window("main") {
                let _ = win.set_title(&format!("BakwanPDF v{}", app.package_info().version));
            }
            if let Some(backend) = app.try_state::<BackendState>() {
                if let Ok(data_dir) = app.path().app_data_dir()
                    && let Ok(mut store) = backend.store.lock()
                {
                    store.set_base_dir(data_dir);
                }
                if let Ok(cache_dir) = app.path().app_cache_dir() {
                    let _ = std::fs::remove_dir_all(cache_dir.join("scanner_cache"));
                    if let Ok(mut slot) = backend.cache_dir.lock() {
                        *slot = Some(cache_dir);
                    }
                }
                if let Ok(entries) = std::fs::read_dir(std::env::temp_dir()) {
                    for entry in entries.flatten() {
                        let name = entry.file_name();
                        let s = name.to_string_lossy();
                        if (s.starts_with("bakwan_scan_insert_")
                            || s.starts_with("bakwan_split_src_")
                            || s.starts_with("bakwan_booklet_pad_"))
                            && s.ends_with(".pdf")
                        {
                            let _ = std::fs::remove_file(entry.path());
                        }
                    }
                }
            }
            Ok(())
        })
        .on_window_event(|window, event| {
            if let tauri::WindowEvent::Destroyed = event
                && let Some(backend) = window.try_state::<BackendState>()
            {
                backend.pdfium.clear_documents();
                backend.cleanup_scanner_cache();
                if let Ok(generated) = backend.generated_pdf_sources.lock() {
                    for path in generated.values() {
                        let _ = std::fs::remove_file(path);
                    }
                }
            }
        })
        .invoke_handler(tauri::generate_handler![
            commands::system::get_engine_status,
            commands::system::save_text_file,
            commands::pdf::toolkit_get_state,
            commands::pdf::toolkit_clear,
            commands::pdf::toolkit_import_pdfs,
            commands::pdf::toolkit_get_metadata,
            commands::pdf::toolkit_render_page,
            commands::pdf::toolkit_cancel_renders,
            commands::pdf::toolkit_prefetch_pages,
            commands::pdf::toolkit_select_preset,
            commands::pdf::toolkit_toggle_page,
            commands::pdf::toolkit_rotate_selected,
            commands::pdf::toolkit_duplicate_selected,
            commands::pdf::toolkit_delete_selected,
            commands::pdf::toolkit_reorder_page,
            commands::pdf::toolkit_undo,
            commands::pdf::toolkit_redo,
            commands::pdf::toolkit_export_pdf,
            commands::pdf::toolkit_split_pdf,
            commands::pdf::viewer_get_page_text,
            commands::pdf::viewer_search_text,
            commands::pdf::toolkit_crop_pages,
            commands::pdf::toolkit_resize_pages,
            commands::pdf::toolkit_add_blank_page,
            commands::pdf::toolkit_replace_page,
            commands::pdf::toolkit_update_metadata,
            commands::scanner::scanner_get_state,
            commands::scanner::scanner_clear,
            commands::scanner::scanner_import_images,
            commands::scanner::scanner_select_page,
            commands::scanner::scanner_get_image,
            commands::scanner::scanner_set_corners,
            commands::scanner::scanner_auto_detect_corners,
            commands::scanner::scanner_run_scan,
            commands::scanner::scanner_run_batch_scan,
            commands::scanner::scanner_update_enhance,
            commands::scanner::scanner_rotate_page,
            commands::scanner::scanner_set_view_mode,
            commands::scanner::scanner_set_export_config,
            commands::scanner::scanner_remove_page,
            commands::scanner::scanner_export_pdf,
            commands::scanner::scanner_export_images,
            commands::scanner::scanner_send_to_toolkit,
            commands::scanner::scanner_import_bytes,
            commands::scanner::scanner_reorder_page,
            commands::scanner::scanner_book_split,
            commands::scanner::scanner_merge_id_card,
            commands::scanner::scanner_reset_enhance,
            commands::ocr::ocr_status,
            commands::ocr::ocr_extract_pdf_batch,
            commands::ocr::ocr_extract_detailed,
            commands::ocr::ocr_export_docx,
            commands::ocr::ocr_export_searchable_pdf,
            commands::ocr::cancel_job,
            commands::workspace::get_startup_files,
            commands::workspace::workspace_get_state,
            commands::workspace::workspace_add_recent,
            commands::workspace::workspace_toggle_favorite,
            commands::workspace::workspace_set_tags,
            commands::workspace::workspace_rename_file,
            commands::workspace::workspace_delete_file,
            commands::workspace::workspace_find_duplicates,
            commands::workspace::workspace_clear_history,
            commands::workspace::settings_get,
            commands::workspace::settings_update,
            commands::workspace::presets_save,
            commands::workspace::presets_delete,
            commands::compress_convert::pdf_compress,
            commands::compress_convert::pdf_convert_to_images,
            commands::compress_convert::pdf_convert_to_text,
            commands::compress_convert::pdf_convert_to_html,
            commands::compress_convert::pdf_convert_to_docx,
            commands::annotate_security::pdf_apply_watermark,
            commands::annotate_security::pdf_apply_page_numbers,
            commands::annotate_security::pdf_apply_header_footer,
            commands::annotate_security::pdf_apply_annotations,
            commands::annotate_security::pdf_remove_metadata,
            commands::annotate_security::pdf_redact,
            commands::annotate_security::pdf_encrypt,
            commands::annotate_security::pdf_decrypt,
            commands::annotate_security::pdf_inspect_security,
            commands::tools::tools_scan_qr,
            commands::tools::tools_classify_document,
            commands::tools::tools_contact_sheet,
            commands::tools::tools_compare_pdfs,
            commands::tools::tools_impose_booklet,
            commands::batch::batch_run,
        ])
        .run(tauri::generate_context!())
        .expect("error while running BakwanPDF Tauri application");
}
