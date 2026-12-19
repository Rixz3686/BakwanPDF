use std::path::PathBuf;

use bakwan_core::pdf::{PdfSourceData, RenderPriority, load_pdf_page_count};
use bakwan_core::state::EnhanceParams;
use bakwan_core::tools::{DuplicateGroup, find_duplicates};
use bakwan_core::vision::{load_image_oriented, make_proxy};
use tauri::State;

use crate::security::{MAX_INPUT_FILE_BYTES, validate_input_file, validate_output_path};
use crate::state::{BackendState, encode_dynamic_png, encode_rgba_png};
use crate::store::{AppSettings, CustomFilterPreset, WorkspaceData, save_thumb_if_missing};

#[tauri::command]
pub fn get_startup_files(state: State<'_, BackendState>) -> Vec<String> {
    state
        .startup_files
        .lock()
        .map(|mut files| std::mem::take(&mut *files))
        .unwrap_or_default()
}

#[tauri::command]
pub fn workspace_get_state(state: State<'_, BackendState>) -> Result<WorkspaceData, String> {
    let store = state.store.lock().map_err(|_| "Store lock failed".to_string())?;
    Ok(store.workspace.clone())
}

#[tauri::command]
pub async fn workspace_add_recent(
    path: String,
    category: Option<String>,
    state: State<'_, BackendState>,
) -> Result<WorkspaceData, String> {
    let valid = validate_input_file(&path, &["pdf", "jpg", "jpeg", "png", "webp"], MAX_INPUT_FILE_BYTES)
        .map_err(|e| e.public_message())?;
    let valid_clone = valid.clone();
    let pages = tokio::task::spawn_blocking(move || {
        let ext = valid_clone
            .extension()
            .and_then(|e| e.to_str())
            .map(str::to_ascii_lowercase)
            .unwrap_or_default();
        if ext == "pdf" {
            load_pdf_page_count(&PdfSourceData::Path(valid_clone)).unwrap_or(0)
        } else {
            1
        }
    })
    .await
    .unwrap_or(0);

    let mut store = state.store.lock().map_err(|_| "Store lock failed".to_string())?;
    store.add_recent(&valid, pages, category);
    let workspace = store.workspace.clone();
    let thumb_key = workspace.recents.first().and_then(|r| r.thumb_key.clone());
    drop(store);

    if let Some(key) = thumb_key
        && let Ok(dir_guard) = state.cache_dir.lock()
        && let Some(cache_dir) = dir_guard.clone()
    {
        let thumb_file = cache_dir.join("thumbs").join(format!("{key}.png"));
        if !thumb_file.exists() {
            let pdfium = state.pdfium.clone();
            let src_path = valid.clone();
            tokio::task::spawn_blocking(move || {
                let ext = src_path
                    .extension()
                    .and_then(|e| e.to_str())
                    .map(str::to_ascii_lowercase)
                    .unwrap_or_default();
                let png = if ext == "pdf" {
                    let img = pdfium.render_page_with_priority(
                        0,
                        src_path,
                        0,
                        220,
                        RenderPriority::Low,
                        None,
                    )?;
                    encode_rgba_png(&img).ok()?
                } else {
                    let img = load_image_oriented(&src_path).ok()?;
                    let proxy = make_proxy(&img, 220);
                    encode_dynamic_png(&proxy).ok()?
                };
                save_thumb_if_missing(&cache_dir, &key, &png);
                Some(())
            });
        }
    }

    Ok(workspace)
}

#[tauri::command]
pub fn workspace_toggle_favorite(
    path: String,
    state: State<'_, BackendState>,
) -> Result<WorkspaceData, String> {
    let mut store = state.store.lock().map_err(|_| "Store lock failed".to_string())?;
    if let Some(entry) = store
        .workspace
        .recents
        .iter_mut()
        .find(|r| r.path.eq_ignore_ascii_case(&path))
    {
        entry.favorite = !entry.favorite;
        let _ = store.save_workspace();
    }
    Ok(store.workspace.clone())
}

#[tauri::command]
pub fn workspace_set_tags(
    path: String,
    tags: Vec<String>,
    category: Option<String>,
    state: State<'_, BackendState>,
) -> Result<WorkspaceData, String> {
    let mut store = state.store.lock().map_err(|_| "Store lock failed".to_string())?;
    if let Some(entry) = store
        .workspace
        .recents
        .iter_mut()
        .find(|r| r.path.eq_ignore_ascii_case(&path))
    {
        entry.tags = tags
            .into_iter()
            .map(|t| t.trim().to_string())
            .filter(|t| !t.is_empty())
            .collect();
        if let Some(cat) = category.filter(|c| !c.trim().is_empty()) {
            entry.category = cat;
        }
        let _ = store.save_workspace();
    }
    Ok(store.workspace.clone())
}

#[tauri::command]
pub fn workspace_rename_file(
    old_path: String,
    new_path: String,
    state: State<'_, BackendState>,
) -> Result<WorkspaceData, String> {
    let src = validate_input_file(&old_path, &["pdf", "jpg", "jpeg", "png", "webp"], MAX_INPUT_FILE_BYTES)
        .map_err(|e| e.public_message())?;
    let dst = validate_output_path(&new_path, &["pdf", "jpg", "jpeg", "png", "webp"])
        .map_err(|e| e.public_message())?;
    state.pdfium.evict_path(src.clone());
    std::fs::rename(&src, &dst).map_err(|e| format!("Gagal mengganti nama file: {e}"))?;

    let mut store = state.store.lock().map_err(|_| "Store lock failed".to_string())?;
    let old_s = src.to_string_lossy().to_string();
    let new_s = dst.to_string_lossy().to_string();
    let new_name = dst
        .file_name()
        .and_then(|n| n.to_str())
        .unwrap_or("Document")
        .to_string();
    for entry in &mut store.workspace.recents {
        if entry.path.eq_ignore_ascii_case(&old_s) {
            entry.path = new_s.clone();
            entry.name = new_name.clone();
        }
    }
    let _ = store.save_workspace();
    Ok(store.workspace.clone())
}

#[tauri::command]
pub fn workspace_delete_file(
    path: String,
    confirmed: bool,
    state: State<'_, BackendState>,
) -> Result<WorkspaceData, String> {
    if !confirmed {
        return Err("Penghapusan file memerlukan konfirmasi".to_string());
    }
    let target = validate_input_file(&path, &["pdf", "jpg", "jpeg", "png", "webp"], MAX_INPUT_FILE_BYTES)
        .map_err(|e| e.public_message())?;
    state.pdfium.evict_path(target.clone());
    std::fs::remove_file(&target).map_err(|e| format!("Gagal menghapus file: {e}"))?;

    let mut store = state.store.lock().map_err(|_| "Store lock failed".to_string())?;
    store
        .workspace
        .recents
        .retain(|r| !r.path.eq_ignore_ascii_case(&path));
    let _ = store.save_workspace();
    Ok(store.workspace.clone())
}

#[tauri::command]
pub async fn workspace_find_duplicates(
    paths: Vec<String>,
) -> Result<Vec<DuplicateGroup>, String> {
    if paths.len() > 5000 {
        return Err("Terlalu banyak file (maksimal 5000)".to_string());
    }
    let mut valid_paths: Vec<PathBuf> = Vec::new();
    for p in paths {
        if let Ok(v) = validate_input_file(&p, &["pdf", "jpg", "jpeg", "png", "webp"], MAX_INPUT_FILE_BYTES) {
            valid_paths.push(v);
        }
    }
    tokio::task::spawn_blocking(move || find_duplicates(&valid_paths))
        .await
        .map_err(|e| format!("Duplicate scan gagal: {e}"))
}

#[tauri::command]
pub fn workspace_clear_history(state: State<'_, BackendState>) -> Result<WorkspaceData, String> {
    let mut store = state.store.lock().map_err(|_| "Store lock failed".to_string())?;
    store.workspace.history.clear();
    store.workspace.recents.clear();
    let _ = store.save_workspace();
    Ok(store.workspace.clone())
}

#[tauri::command]
pub fn settings_get(state: State<'_, BackendState>) -> Result<AppSettings, String> {
    let store = state.store.lock().map_err(|_| "Store lock failed".to_string())?;
    Ok(store.settings.clone())
}

#[tauri::command]
pub fn settings_update(
    settings: AppSettings,
    state: State<'_, BackendState>,
) -> Result<AppSettings, String> {
    let mut store = state.store.lock().map_err(|_| "Store lock failed".to_string())?;
    store.settings = settings;
    store.save_settings()?;
    Ok(store.settings.clone())
}

#[tauri::command]
pub fn presets_save(
    name: String,
    params: EnhanceParams,
    state: State<'_, BackendState>,
) -> Result<Vec<CustomFilterPreset>, String> {
    let clean = name.trim();
    if clean.is_empty() {
        return Err("Nama preset tidak boleh kosong".to_string());
    }
    let mut store = state.store.lock().map_err(|_| "Store lock failed".to_string())?;
    store.workspace.custom_presets.push(CustomFilterPreset {
        id: uuid::Uuid::new_v4().to_string(),
        name: clean.to_string(),
        params,
    });
    let _ = store.save_workspace();
    Ok(store.workspace.custom_presets.clone())
}

#[tauri::command]
pub fn presets_delete(
    id: String,
    state: State<'_, BackendState>,
) -> Result<Vec<CustomFilterPreset>, String> {
    let mut store = state.store.lock().map_err(|_| "Store lock failed".to_string())?;
    store.workspace.custom_presets.retain(|p| p.id != id);
    let _ = store.save_workspace();
    Ok(store.workspace.custom_presets.clone())
}
