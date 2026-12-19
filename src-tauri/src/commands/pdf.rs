use std::collections::BTreeSet;
use std::path::PathBuf;

use bakwan_core::pdf::{
    PdfMetadata, PdfSourceData, RenderPriority, explode_pages, export_assembled_pdf,
    format_page_ranges, load_pdf_page_count, parse_page_ranges, split_by_ranges, split_every_n,
};
use bakwan_core::state::{PdfSource, SplitMode, ToolkitPage, ToolkitState};
use rayon::prelude::*;
use serde::Serialize;
use tauri::State;
use tauri::ipc::Response;

use crate::security::{
    MAX_INPUT_FILE_BYTES, validate_input_file, validate_output_dir, validate_output_path,
};
use crate::state::{BackendState, encode_rgba_png};

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ToolkitSourceDto {
    pub id: u64,
    pub name: String,
    pub path: String,
    pub page_count: usize,
    pub is_image_source: bool,
    pub file_size_bytes: Option<u64>,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ToolkitPageDto {
    pub uid: u64,
    pub source_id: u64,
    pub source_page_index: usize,
    pub rotation_deg: u16,
    pub source_name: String,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ToolkitStateDto {
    pub sources: Vec<ToolkitSourceDto>,
    pub pages: Vec<ToolkitPageDto>,
    pub selected: Vec<usize>,
    pub range_input: String,
    pub can_undo: bool,
    pub can_redo: bool,
}

fn build_toolkit_dto(tk: &ToolkitState) -> ToolkitStateDto {
    let sources = tk
        .sources
        .iter()
        .map(|s| ToolkitSourceDto {
            id: s.id,
            name: s.name.clone(),
            path: s.path.to_string_lossy().to_string(),
            page_count: s.page_count,
            is_image_source: s.is_image_source,
            file_size_bytes: s.file_size_bytes,
        })
        .collect();

    let pages = tk
        .pages
        .iter()
        .map(|p| {
            let source_name = tk
                .sources
                .iter()
                .find(|s| s.id == p.source_id)
                .map(|s| s.name.clone())
                .unwrap_or_else(|| "PDF".to_string());
            ToolkitPageDto {
                uid: p.uid,
                source_id: p.source_id,
                source_page_index: p.source_page_index,
                rotation_deg: p.rotation_deg,
                source_name,
            }
        })
        .collect();

    ToolkitStateDto {
        sources,
        pages,
        selected: tk.selected.iter().copied().collect(),
        range_input: tk.range_input.clone(),
        can_undo: tk.undo_stack.can_undo(),
        can_redo: tk.undo_stack.can_redo(),
    }
}

fn sync_range_input(tk: &mut ToolkitState) {
    let indices: Vec<usize> = tk.selected.iter().copied().collect();
    tk.range_input = format_page_ranges(&indices);
}

#[tauri::command]
pub fn toolkit_get_state(state: State<'_, BackendState>) -> Result<ToolkitStateDto, String> {
    let app = state.app.lock().map_err(|_| "State lock failed".to_string())?;
    Ok(build_toolkit_dto(&app.toolkit))
}

#[tauri::command]
pub fn toolkit_clear(state: State<'_, BackendState>) -> Result<ToolkitStateDto, String> {
    let mut app = state.app.lock().map_err(|_| "State lock failed".to_string())?;
    app.toolkit.sources.clear();
    app.toolkit.pages.clear();
    app.toolkit.selected.clear();
    app.toolkit.range_input.clear();
    app.toolkit.undo_stack = Default::default();
    drop(app);

    state.pdfium.clear_documents();
    if let Ok(mut cache) = state.pdf_png_cache.lock() {
        cache.clear();
    }
    if let Ok(mut generated) = state.generated_pdf_sources.lock() {
        for path in generated.values() {
            let _ = std::fs::remove_file(path);
        }
        generated.clear();
    }

    let app = state.app.lock().map_err(|_| "State lock failed".to_string())?;
    Ok(build_toolkit_dto(&app.toolkit))
}

#[tauri::command]
pub async fn toolkit_import_pdfs(
    paths: Vec<String>,
    state: State<'_, BackendState>,
) -> Result<ToolkitStateDto, String> {
    if paths.is_empty() {
        return Err("Tidak ada file PDF yang dipilih".to_string());
    }

    let mut validated = Vec::with_capacity(paths.len());
    for raw in &paths {
        let path = validate_input_file(raw, &["pdf"], MAX_INPUT_FILE_BYTES)
            .map_err(|e| e.public_message())?;
        validated.push(path);
    }

    let loaded = tokio::task::spawn_blocking(move || {
        validated
            .into_par_iter()
            .map(|path| {
                let count = load_pdf_page_count(&PdfSourceData::Path(path.clone()))?;
                let size = std::fs::metadata(&path).ok().map(|m| m.len());
                let name = path
                    .file_name()
                    .and_then(|n| n.to_str())
                    .unwrap_or("document.pdf")
                    .to_string();
                Ok::<_, String>((path, name, count, size))
            })
            .collect::<Result<Vec<_>, _>>()
    })
    .await
    .map_err(|e| format!("Import task gagal: {e}"))??;

    let mut app = state.app.lock().map_err(|_| "State lock failed".to_string())?;
    let snap = app.toolkit.snapshot();
    app.toolkit.undo_stack.push(snap);

    for (path, name, count, size) in loaded {
        let source_id = app.toolkit.alloc_source_id();
        app.toolkit.sources.push(PdfSource {
            id: source_id,
            path,
            name,
            page_count: count,
            is_image_source: false,
            file_size_bytes: size,
        });
        for page_idx in 0..count {
            let uid = app.toolkit.alloc_page_uid();
            app.toolkit.pages.push(ToolkitPage {
                uid,
                source_id,
                source_page_index: page_idx,
                rotation_deg: 0,
            });
        }
    }

    Ok(build_toolkit_dto(&app.toolkit))
}

#[tauri::command]
pub async fn toolkit_get_metadata(
    source_id: u64,
    state: State<'_, BackendState>,
) -> Result<PdfMetadata, String> {
    let path = {
        let app = state.app.lock().map_err(|_| "State lock failed".to_string())?;
        app.toolkit
            .sources
            .iter()
            .find(|s| s.id == source_id)
            .map(|s| s.path.clone())
            .ok_or_else(|| "Sumber PDF tidak ditemukan".to_string())?
    };
    let pdfium = state.pdfium.clone();
    tokio::task::spawn_blocking(move || pdfium.get_metadata(path).map_err(|e| e.public_message()))
        .await
        .map_err(|e| format!("Metadata task gagal: {e}"))?
}

#[tauri::command]
pub async fn toolkit_render_page(
    source_id: u64,
    page_index: usize,
    max_dim: u32,
    state: State<'_, BackendState>,
) -> Result<Response, String> {
    let path = {
        let app = state.app.lock().map_err(|_| "State lock failed".to_string())?;
        app.toolkit
            .sources
            .iter()
            .find(|s| s.id == source_id)
            .map(|s| s.path.clone())
            .ok_or_else(|| "Sumber PDF tidak ditemukan".to_string())?
    };
    let clamped_dim = max_dim.clamp(64, 1800);
    let cache_key = (source_id, page_index, clamped_dim);
    if let Ok(mut cache) = state.pdf_png_cache.lock()
        && let Some(cached) = cache.get(&cache_key)
    {
        return Ok(Response::new(cached.clone()));
    }

    let pdfium = state.pdfium.clone();
    let bytes = tokio::task::spawn_blocking(move || {
        let img = pdfium
            .render_page_with_priority(
                source_id,
                path,
                page_index,
                clamped_dim,
                RenderPriority::High,
                None,
            )
            .ok_or_else(|| "Gagal merender halaman PDF".to_string())?;
        encode_rgba_png(&img)
    })
    .await
    .map_err(|e| format!("Render task gagal: {e}"))??;

    if let Ok(mut cache) = state.pdf_png_cache.lock() {
        let size = bytes.len();
        cache.put(cache_key, bytes.clone(), size);
    }
    Ok(Response::new(bytes))
}

#[tauri::command]
pub fn toolkit_cancel_renders(scope: String, state: State<'_, BackendState>) {
    let _ = state.reset_render_token(&scope);
}

#[tauri::command]
pub async fn toolkit_prefetch_pages(
    source_id: u64,
    page_indices: Vec<usize>,
    max_dim: u32,
    state: State<'_, BackendState>,
) -> Result<(), String> {
    let (path, page_count) = {
        let app = state.app.lock().map_err(|_| "State lock failed".to_string())?;
        app.toolkit
            .sources
            .iter()
            .find(|s| s.id == source_id)
            .map(|s| (s.path.clone(), s.page_count))
            .ok_or_else(|| "Sumber PDF tidak ditemukan".to_string())?
    };
    let clamped_dim = max_dim.clamp(64, 1800);
    let targets: Vec<usize> = page_indices
        .into_iter()
        .filter(|&idx| idx < page_count)
        .take(4)
        .collect();
    if targets.is_empty() {
        return Ok(());
    }

    let cancel = state.current_render_token("viewer-prefetch");
    for idx in targets {
        if cancel.is_cancelled() {
            break;
        }
        let cache_key = (source_id, idx, clamped_dim);
        let already_cached = state
            .pdf_png_cache
            .lock()
            .map(|mut c| c.get(&cache_key).is_some())
            .unwrap_or(false);
        if already_cached {
            continue;
        }
        let pdfium = state.pdfium.clone();
        let path_clone = path.clone();
        let token_clone = cancel.clone();
        if let Ok(Ok(bytes)) = tokio::task::spawn_blocking(move || {
            let img = pdfium
                .render_page_with_priority(
                    source_id,
                    path_clone,
                    idx,
                    clamped_dim,
                    RenderPriority::Low,
                    Some(token_clone),
                )
                .ok_or_else(|| "Prefetch skipped".to_string())?;
            encode_rgba_png(&img)
        })
        .await
            && let Ok(mut cache) = state.pdf_png_cache.lock()
        {
            let size = bytes.len();
            cache.put(cache_key, bytes, size);
        }
    }
    Ok(())
}

#[tauri::command]
pub fn toolkit_select_preset(
    preset: String,
    range_expr: Option<String>,
    state: State<'_, BackendState>,
) -> Result<ToolkitStateDto, String> {
    let mut app = state.app.lock().map_err(|_| "State lock failed".to_string())?;
    let total = app.toolkit.pages.len();
    match preset.as_str() {
        "all" => {
            app.toolkit.selected = (0..total).collect();
        }
        "none" => {
            app.toolkit.selected.clear();
        }
        "invert" => {
            let next: BTreeSet<usize> = (0..total)
                .filter(|i| !app.toolkit.selected.contains(i))
                .collect();
            app.toolkit.selected = next;
        }
        "odd" => {
            app.toolkit.selected = (0..total).filter(|i| i % 2 == 0).collect();
        }
        "even" => {
            app.toolkit.selected = (0..total).filter(|i| i % 2 == 1).collect();
        }
        "range" => {
            let expr = range_expr.unwrap_or_default();
            if total == 0 {
                app.toolkit.selected.clear();
            } else {
                let parsed = parse_page_ranges(&expr, total)?;
                app.toolkit.selected = parsed.into_iter().collect();
            }
            app.toolkit.range_input = expr;
            return Ok(build_toolkit_dto(&app.toolkit));
        }
        _ => return Err("Preset seleksi tidak dikenal".to_string()),
    }
    sync_range_input(&mut app.toolkit);
    Ok(build_toolkit_dto(&app.toolkit))
}

#[tauri::command]
pub fn toolkit_toggle_page(
    index: usize,
    multi: bool,
    state: State<'_, BackendState>,
) -> Result<ToolkitStateDto, String> {
    let mut app = state.app.lock().map_err(|_| "State lock failed".to_string())?;
    if index >= app.toolkit.pages.len() {
        return Err("Indeks halaman di luar batas".to_string());
    }
    if multi {
        if !app.toolkit.selected.remove(&index) {
            app.toolkit.selected.insert(index);
        }
    } else if app.toolkit.selected.len() == 1 && app.toolkit.selected.contains(&index) {
        app.toolkit.selected.clear();
    } else {
        app.toolkit.selected.clear();
        app.toolkit.selected.insert(index);
    }
    sync_range_input(&mut app.toolkit);
    Ok(build_toolkit_dto(&app.toolkit))
}

#[tauri::command]
pub fn toolkit_rotate_selected(
    delta_deg: i16,
    state: State<'_, BackendState>,
) -> Result<ToolkitStateDto, String> {
    let mut app = state.app.lock().map_err(|_| "State lock failed".to_string())?;
    if app.toolkit.selected.is_empty() {
        return Err("Pilih minimal 1 halaman".to_string());
    }
    let snap = app.toolkit.snapshot();
    app.toolkit.undo_stack.push(snap);
    let selected: Vec<usize> = app.toolkit.selected.iter().copied().collect();
    for idx in selected {
        if let Some(page) = app.toolkit.pages.get_mut(idx) {
            let cur = page.rotation_deg as i16;
            page.rotation_deg = ((cur + delta_deg).rem_euclid(360)) as u16;
        }
    }
    Ok(build_toolkit_dto(&app.toolkit))
}

#[tauri::command]
pub fn toolkit_duplicate_selected(state: State<'_, BackendState>) -> Result<ToolkitStateDto, String> {
    let mut app = state.app.lock().map_err(|_| "State lock failed".to_string())?;
    if app.toolkit.selected.is_empty() {
        return Err("Pilih minimal 1 halaman".to_string());
    }
    let snap = app.toolkit.snapshot();
    app.toolkit.undo_stack.push(snap);

    let mut next_pages = Vec::with_capacity(app.toolkit.pages.len() + app.toolkit.selected.len());
    let mut next_selected = BTreeSet::new();
    let old_pages = std::mem::take(&mut app.toolkit.pages);
    let old_selected = std::mem::take(&mut app.toolkit.selected);

    for (idx, page) in old_pages.into_iter().enumerate() {
        let is_sel = old_selected.contains(&idx);
        next_pages.push(page.clone());
        if is_sel {
            let dup_uid = app.toolkit.alloc_page_uid();
            next_selected.insert(next_pages.len());
            next_pages.push(ToolkitPage {
                uid: dup_uid,
                ..page
            });
        }
    }
    app.toolkit.pages = next_pages;
    app.toolkit.selected = next_selected;
    sync_range_input(&mut app.toolkit);
    Ok(build_toolkit_dto(&app.toolkit))
}

#[tauri::command]
pub fn toolkit_delete_selected(state: State<'_, BackendState>) -> Result<ToolkitStateDto, String> {
    let mut app = state.app.lock().map_err(|_| "State lock failed".to_string())?;
    if app.toolkit.selected.is_empty() {
        return Err("Pilih minimal 1 halaman".to_string());
    }
    let snap = app.toolkit.snapshot();
    app.toolkit.undo_stack.push(snap);

    let selected = std::mem::take(&mut app.toolkit.selected);
    let mut idx = 0usize;
    app.toolkit.pages.retain(|_| {
        let keep = !selected.contains(&idx);
        idx += 1;
        keep
    });
    sync_range_input(&mut app.toolkit);
    Ok(build_toolkit_dto(&app.toolkit))
}

#[tauri::command]
pub fn toolkit_reorder_page(
    from_index: usize,
    to_index: usize,
    state: State<'_, BackendState>,
) -> Result<ToolkitStateDto, String> {
    let mut app = state.app.lock().map_err(|_| "State lock failed".to_string())?;
    let len = app.toolkit.pages.len();
    if from_index >= len || to_index >= len {
        return Err("Indeks reorder di luar batas".to_string());
    }
    if from_index == to_index {
        return Ok(build_toolkit_dto(&app.toolkit));
    }
    let snap = app.toolkit.snapshot();
    app.toolkit.undo_stack.push(snap);
    let item = app.toolkit.pages.remove(from_index);
    app.toolkit.pages.insert(to_index, item);
    app.toolkit.selected.clear();
    app.toolkit.selected.insert(to_index);
    sync_range_input(&mut app.toolkit);
    Ok(build_toolkit_dto(&app.toolkit))
}

#[tauri::command]
pub fn toolkit_undo(state: State<'_, BackendState>) -> Result<ToolkitStateDto, String> {
    let mut app = state.app.lock().map_err(|_| "State lock failed".to_string())?;
    let cur = app.toolkit.snapshot();
    if let Some(prev) = app.toolkit.undo_stack.undo(cur) {
        app.toolkit.restore(prev);
        sync_range_input(&mut app.toolkit);
    }
    Ok(build_toolkit_dto(&app.toolkit))
}

#[tauri::command]
pub fn toolkit_redo(state: State<'_, BackendState>) -> Result<ToolkitStateDto, String> {
    let mut app = state.app.lock().map_err(|_| "State lock failed".to_string())?;
    let cur = app.toolkit.snapshot();
    if let Some(next) = app.toolkit.undo_stack.redo(cur) {
        app.toolkit.restore(next);
        sync_range_input(&mut app.toolkit);
    }
    Ok(build_toolkit_dto(&app.toolkit))
}

#[tauri::command]
pub async fn toolkit_export_pdf(
    out_path: String,
    only_selected: bool,
    state: State<'_, BackendState>,
) -> Result<String, String> {
    let dest = validate_output_path(&out_path, &["pdf"]).map_err(|e| e.public_message())?;

    let (sources, pages_to_export): (Vec<(u64, PdfSourceData)>, Vec<ToolkitPage>) = {
        let app = state.app.lock().map_err(|_| "State lock failed".to_string())?;
        if app.toolkit.pages.is_empty() {
            return Err("Tidak ada halaman untuk diekspor".to_string());
        }
        let pages: Vec<ToolkitPage> = if only_selected {
            if app.toolkit.selected.is_empty() {
                return Err("Pilih minimal 1 halaman untuk diekstrak".to_string());
            }
            app.toolkit
                .selected
                .iter()
                .filter_map(|&i| app.toolkit.pages.get(i).cloned())
                .collect()
        } else {
            app.toolkit.pages.clone()
        };
        let srcs = app
            .toolkit
            .sources
            .iter()
            .map(|s| (s.id, PdfSourceData::Path(s.path.clone())))
            .collect();
        (srcs, pages)
    };

    let count = pages_to_export.len();
    tokio::task::spawn_blocking(move || export_assembled_pdf(&sources, &pages_to_export, &dest))
        .await
        .map_err(|e| format!("Export task gagal: {e}"))??;

    Ok(format!("Berhasil mengekspor {count} halaman PDF"))
}

#[tauri::command]
pub async fn toolkit_split_pdf(
    out_dir: String,
    mode: SplitMode,
    base_name: Option<String>,
    state: State<'_, BackendState>,
) -> Result<Vec<String>, String> {
    let dir = validate_output_dir(&out_dir).map_err(|e| e.public_message())?;
    let clean_base = base_name
        .unwrap_or_else(|| "bakwan_split".to_string())
        .chars()
        .filter(|c| c.is_ascii_alphanumeric() || *c == '_' || *c == '-')
        .collect::<String>();
    let base = if clean_base.is_empty() {
        "bakwan_split".to_string()
    } else {
        clean_base
    };

    let (sources, pages) = {
        let app = state.app.lock().map_err(|_| "State lock failed".to_string())?;
        if app.toolkit.pages.is_empty() {
            return Err("Tidak ada halaman untuk dipotong".to_string());
        }
        let srcs: Vec<(u64, PdfSourceData)> = app
            .toolkit
            .sources
            .iter()
            .map(|s| (s.id, PdfSourceData::Path(s.path.clone())))
            .collect();
        (srcs, app.toolkit.pages.clone())
    };

    let outputs: Vec<PathBuf> = tokio::task::spawn_blocking(move || {
        let tmp_assembled = std::env::temp_dir().join(format!(
            "bakwan_split_src_{}.pdf",
            uuid::Uuid::new_v4()
        ));
        let res = (|| {
            export_assembled_pdf(&sources, &pages, &tmp_assembled)?;
            let src = PdfSourceData::Path(tmp_assembled.clone());
            match mode {
                SplitMode::EveryN(n) => split_every_n(&src, n.max(1), &dir, &base),
                SplitMode::CustomRanges(expr) => {
                    let parts: Vec<String> = expr
                        .split(';')
                        .map(str::trim)
                        .filter(|s| !s.is_empty())
                        .map(ToOwned::to_owned)
                        .collect();
                    split_by_ranges(&src, &parts, &dir, &base)
                }
                SplitMode::ExplodeAll => explode_pages(&src, &dir, &base),
            }
        })();
        let _ = std::fs::remove_file(&tmp_assembled);
        res
    })
    .await
    .map_err(|e| format!("Split task gagal: {e}"))??;

    Ok(outputs
        .into_iter()
        .map(|p| p.to_string_lossy().to_string())
        .collect())
}

#[derive(Debug, Clone, serde::Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ViewerSearchMatch {
    pub page_index: usize,
    pub snippet: String,
}

#[tauri::command]
pub async fn viewer_get_page_text(
    source_id: u64,
    page_index: usize,
    state: State<'_, BackendState>,
) -> Result<String, String> {
    let path = {
        let app = state.app.lock().map_err(|_| "State lock failed".to_string())?;
        app.toolkit
            .sources
            .iter()
            .find(|s| s.id == source_id)
            .map(|s| s.path.clone())
            .ok_or_else(|| "Sumber PDF tidak ditemukan".to_string())?
    };
    let pdfium = state.pdfium.clone();
    tokio::task::spawn_blocking(move || pdfium.extract_page_text(path, page_index))
        .await
        .map_err(|e| format!("Extract text gagal: {e}"))?
        .map_err(|e| e.public_message())
}

#[tauri::command]
pub async fn viewer_search_text(
    source_id: u64,
    query: String,
    state: State<'_, BackendState>,
) -> Result<Vec<ViewerSearchMatch>, String> {
    let needle = query.trim().to_lowercase();
    if needle.is_empty() {
        return Ok(Vec::new());
    }
    let (path, page_count) = {
        let app = state.app.lock().map_err(|_| "State lock failed".to_string())?;
        let src = app
            .toolkit
            .sources
            .iter()
            .find(|s| s.id == source_id)
            .ok_or_else(|| "Sumber PDF tidak ditemukan".to_string())?;
        (src.path.clone(), src.page_count)
    };
    let pdfium = state.pdfium.clone();
    tokio::task::spawn_blocking(move || {
        let mut matches = Vec::new();
        for idx in 0..page_count {
            if let Ok(txt) = pdfium.extract_page_text(path.clone(), idx) {
                let lower = txt.to_lowercase();
                if let Some(pos) = lower.find(&needle) {
                    let mut start = pos.saturating_sub(30);
                    while start > 0 && !lower.is_char_boundary(start) {
                        start -= 1;
                    }
                    let mut end = (pos + needle.len() + 50).min(lower.len());
                    while end < lower.len() && !lower.is_char_boundary(end) {
                        end += 1;
                    }
                    let start_c = lower[..start].chars().count();
                    let len_c = lower[start..end].chars().count();
                    let snippet: String = lower.chars().skip(start_c).take(len_c).collect();
                    let orig_snippet = txt
                        .chars()
                        .skip(start_c)
                        .take(len_c)
                        .collect::<String>();
                    let display = if orig_snippet.trim().is_empty() {
                        snippet
                    } else {
                        orig_snippet
                    };
                    matches.push(ViewerSearchMatch {
                        page_index: idx,
                        snippet: display.replace('\n', " "),
                    });
                }
            }
        }
        matches
    })
    .await
    .map_err(|e| format!("Pencarian teks gagal: {e}"))
}

#[tauri::command]
pub async fn toolkit_crop_pages(
    source_id: u64,
    page_indices: Vec<usize>,
    margins_pt: [f32; 4],
    out_path: String,
    state: State<'_, BackendState>,
) -> Result<String, String> {
    let out = validate_output_path(&out_path, &["pdf"]).map_err(|e| e.public_message())?;
    let path = {
        let app = state.app.lock().map_err(|_| "State lock failed".to_string())?;
        app.toolkit
            .sources
            .iter()
            .find(|s| s.id == source_id)
            .map(|s| s.path.clone())
            .ok_or_else(|| "Sumber PDF tidak ditemukan".to_string())?
    };
    let out_s = out.to_string_lossy().to_string();
    tokio::task::spawn_blocking(move || {
        bakwan_core::pdf::crop_pages(&PdfSourceData::Path(path), &page_indices, margins_pt, &out)
    })
    .await
    .map_err(|e| format!("Crop gagal: {e}"))??;
    Ok(out_s)
}

#[tauri::command]
pub async fn toolkit_resize_pages(
    source_id: u64,
    page_indices: Vec<usize>,
    width_pt: f32,
    height_pt: f32,
    out_path: String,
    state: State<'_, BackendState>,
) -> Result<String, String> {
    let out = validate_output_path(&out_path, &["pdf"]).map_err(|e| e.public_message())?;
    let path = {
        let app = state.app.lock().map_err(|_| "State lock failed".to_string())?;
        app.toolkit
            .sources
            .iter()
            .find(|s| s.id == source_id)
            .map(|s| s.path.clone())
            .ok_or_else(|| "Sumber PDF tidak ditemukan".to_string())?
    };
    let out_s = out.to_string_lossy().to_string();
    tokio::task::spawn_blocking(move || {
        bakwan_core::pdf::resize_pages(
            &PdfSourceData::Path(path),
            &page_indices,
            width_pt,
            height_pt,
            &out,
        )
    })
    .await
    .map_err(|e| format!("Resize gagal: {e}"))??;
    Ok(out_s)
}

#[tauri::command]
pub async fn toolkit_add_blank_page(
    source_id: u64,
    insert_at: usize,
    width_pt: f32,
    height_pt: f32,
    out_path: String,
    state: State<'_, BackendState>,
) -> Result<String, String> {
    let out = validate_output_path(&out_path, &["pdf"]).map_err(|e| e.public_message())?;
    let path = {
        let app = state.app.lock().map_err(|_| "State lock failed".to_string())?;
        app.toolkit
            .sources
            .iter()
            .find(|s| s.id == source_id)
            .map(|s| s.path.clone())
            .ok_or_else(|| "Sumber PDF tidak ditemukan".to_string())?
    };
    let out_s = out.to_string_lossy().to_string();
    tokio::task::spawn_blocking(move || {
        bakwan_core::pdf::add_blank_page(
            &PdfSourceData::Path(path),
            insert_at,
            width_pt,
            height_pt,
            &out,
        )
    })
    .await
    .map_err(|e| format!("Tambah halaman kosong gagal: {e}"))??;
    Ok(out_s)
}

#[tauri::command]
pub async fn toolkit_replace_page(
    source_id: u64,
    target_idx: usize,
    replacement_path: String,
    repl_idx: usize,
    out_path: String,
    state: State<'_, BackendState>,
) -> Result<String, String> {
    let repl = validate_input_file(&replacement_path, &["pdf"], MAX_INPUT_FILE_BYTES)
        .map_err(|e| e.public_message())?;
    let out = validate_output_path(&out_path, &["pdf"]).map_err(|e| e.public_message())?;
    let path = {
        let app = state.app.lock().map_err(|_| "State lock failed".to_string())?;
        app.toolkit
            .sources
            .iter()
            .find(|s| s.id == source_id)
            .map(|s| s.path.clone())
            .ok_or_else(|| "Sumber PDF tidak ditemukan".to_string())?
    };
    let out_s = out.to_string_lossy().to_string();
    tokio::task::spawn_blocking(move || {
        bakwan_core::pdf::replace_page(
            &PdfSourceData::Path(path),
            target_idx,
            &PdfSourceData::Path(repl),
            repl_idx,
            &out,
        )
    })
    .await
    .map_err(|e| format!("Ganti halaman gagal: {e}"))??;
    Ok(out_s)
}

#[tauri::command]
pub async fn toolkit_update_metadata(
    input_path: String,
    out_path: String,
    title: Option<String>,
    author: Option<String>,
    subject: Option<String>,
    keywords: Option<String>,
) -> Result<String, String> {
    let inp = validate_input_file(&input_path, &["pdf"], MAX_INPUT_FILE_BYTES)
        .map_err(|e| e.public_message())?;
    let out = validate_output_path(&out_path, &["pdf"]).map_err(|e| e.public_message())?;
    let out_s = out.to_string_lossy().to_string();
    tokio::task::spawn_blocking(move || {
        bakwan_core::pdf::update_pdf_metadata(
            &PdfSourceData::Path(inp),
            &out,
            title.as_deref(),
            author.as_deref(),
            subject.as_deref(),
            keywords.as_deref(),
        )
    })
    .await
    .map_err(|e| format!("Update metadata gagal: {e}"))??;
    Ok(out_s)
}
