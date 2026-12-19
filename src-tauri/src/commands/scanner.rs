use std::path::PathBuf;

use bakwan_core::pdf::{build_pdf_from_jpegs, load_pdf_page_count, PdfSourceData};
use bakwan_core::state::{EnhanceParams, ExportConfig, PageSize, PdfSource, ScannedPage, ToolkitPage};
use bakwan_core::vision::{
    detect_document_corners, enhance_image, fit_to_hvs_a4, load_image_oriented, make_proxy,
    process_page_full, warp_and_orient_image,
};
use image::codecs::jpeg::JpegEncoder;
use image::{DynamicImage, GenericImageView, ImageFormat};
use rayon::prelude::*;
use serde::Serialize;
use tauri::ipc::Response;
use tauri::{AppHandle, Emitter, State};

use crate::security::{
    MAX_INPUT_FILE_BYTES, validate_input_file, validate_output_dir, validate_output_path,
};
use crate::state::{
    BackendState, MAX_ACTIVE_WARPED_PAGES, ScannerBuffers, encode_dynamic_jpeg,
    evict_inactive_warped, save_dynamic_jpeg,
};

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ScannedPageDto {
    pub id: u64,
    pub name: String,
    pub raw_dims: (u32, u32),
    pub corners: [[f32; 2]; 4],
    pub rotation_deg: u16,
    pub params: EnhanceParams,
    pub scanned: bool,
    pub preview_dirty: bool,
    pub file_size_bytes: Option<u64>,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ScannerStateDto {
    pub pages: Vec<ScannedPageDto>,
    pub selected: Option<usize>,
    pub show_enhanced: bool,
    pub export: ExportConfig,
}

const SCANNER_PROGRESS_EVENT: &str = "scanner-scan-progress";

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ScannerProgressEvent {
    pub current: usize,
    pub total: usize,
    pub page_id: u64,
    pub page_name: String,
    pub stage: String,
    pub percent: u8,
}

fn emit_scan_progress(
    app_handle: Option<&AppHandle>,
    current: usize,
    total: usize,
    page_id: u64,
    page_name: &str,
    stage: &str,
    percent: u8,
) {
    if let Some(handle) = app_handle {
        let _ = handle.emit(
            SCANNER_PROGRESS_EVENT,
            ScannerProgressEvent {
                current,
                total,
                page_id,
                page_name: page_name.to_string(),
                stage: stage.to_string(),
                percent,
            },
        );
    }
}

fn resolve_batch_page_ids(pages: &[ScannedPage], requested_ids: &[u64]) -> Vec<u64> {
    let mut resolved = Vec::new();
    for &id in requested_ids {
        if pages.iter().any(|p| p.id == id && !p.scanned) && !resolved.contains(&id) {
            resolved.push(id);
        }
    }
    resolved
}

fn normalize_corners(corners: [[f32; 2]; 4], dims: (u32, u32)) -> [[f32; 2]; 4] {
    let w = dims.0.max(1) as f32;
    let h = dims.1.max(1) as f32;
    corners.map(|c| [(c[0] / w).clamp(0.0, 1.0), (c[1] / h).clamp(0.0, 1.0)])
}

fn denormalize_corners(corners: [[f32; 2]; 4], dims: (u32, u32)) -> [[f32; 2]; 4] {
    let w = dims.0.max(1) as f32;
    let h = dims.1.max(1) as f32;
    corners.map(|c| [c[0].clamp(0.0, 1.0) * w, c[1].clamp(0.0, 1.0) * h])
}

fn to_dto(page: &ScannedPage) -> ScannedPageDto {
    ScannedPageDto {
        id: page.id,
        name: page.name.clone(),
        raw_dims: page.raw_dims,
        corners: normalize_corners(page.corners, page.raw_dims),
        rotation_deg: page.rotation_deg,
        params: page.params,
        scanned: page.scanned,
        preview_dirty: page.preview_dirty,
        file_size_bytes: page.file_size_bytes,
    }
}

fn build_scanner_dto(state: &bakwan_core::state::ScannerState) -> ScannerStateDto {
    ScannerStateDto {
        pages: state.pages.iter().map(to_dto).collect(),
        selected: state.selected,
        show_enhanced: state.show_enhanced,
        export: state.export,
    }
}

#[tauri::command]
pub fn scanner_get_state(state: State<'_, BackendState>) -> Result<ScannerStateDto, String> {
    let app = state.app.lock().map_err(|_| "State lock failed".to_string())?;
    Ok(build_scanner_dto(&app.scanner))
}

#[tauri::command]
pub async fn scanner_import_images(
    paths: Vec<String>,
    state: State<'_, BackendState>,
) -> Result<ScannerStateDto, String> {
    if paths.is_empty() {
        return Err("Tidak ada gambar yang dipilih".to_string());
    }

    let mut validated = Vec::with_capacity(paths.len());
    for raw in &paths {
        let path = validate_input_file(
            raw,
            &["jpg", "jpeg", "png", "webp"],
            MAX_INPUT_FILE_BYTES,
        )
        .map_err(|e| e.public_message())?;
        validated.push(path);
    }

    let chunk_size = rayon::current_num_threads().clamp(2, 4);
    let decoded = tokio::task::spawn_blocking(move || {
        let mut all = Vec::with_capacity(validated.len());
        for chunk in validated.chunks(chunk_size) {
            let mut part = chunk
                .par_iter()
                .map(|path| {
                    let img = load_image_oriented(path)?;
                    let dims = (img.width(), img.height());
                    let corners = detect_document_corners(&img);
                    let proxy = make_proxy(&img, 1400);
                    drop(img);
                    let proxy_bytes = encode_dynamic_jpeg(&proxy, 88)?;
                    Ok::<_, String>((path.clone(), dims, corners, proxy_bytes))
                })
                .collect::<Result<Vec<_>, _>>()?;
            all.append(&mut part);
        }
        Ok::<_, String>(all)
    })
    .await
    .map_err(|e| format!("Import gambar gagal: {e}"))??;

    let mut app = state.app.lock().map_err(|_| "State lock failed".to_string())?;
    let mut buffers = state
        .scanner_images
        .lock()
        .map_err(|_| "Buffer lock failed".to_string())?;

    for (path, dims, corners, raw_proxy_bytes) in decoded {
        let id = app.scanner.alloc_id();
        app.scanner
            .pages
            .push(ScannedPage::new(id, path, dims, corners));
        buffers.insert(id, ScannerBuffers::new_proxy(raw_proxy_bytes, None));
        if app.scanner.selected.is_none() {
            app.scanner.selected = Some(0);
        }
    }

    Ok(build_scanner_dto(&app.scanner))
}

#[tauri::command]
pub fn scanner_select_page(
    index: usize,
    state: State<'_, BackendState>,
) -> Result<ScannerStateDto, String> {
    let mut app = state.app.lock().map_err(|_| "State lock failed".to_string())?;
    if index >= app.scanner.pages.len() {
        return Err("Indeks halaman scanner di luar batas".to_string());
    }
    app.scanner.selected = Some(index);
    Ok(build_scanner_dto(&app.scanner))
}

#[tauri::command]
pub fn scanner_get_image(
    page_id: u64,
    kind: String,
    state: State<'_, BackendState>,
) -> Result<Response, String> {
    let buffers = state
        .scanner_images
        .lock()
        .map_err(|_| "Buffer lock failed".to_string())?;
    let entry = buffers
        .get(&page_id)
        .ok_or_else(|| "Buffer gambar tidak ditemukan".to_string())?;

    let bytes = match kind.as_str() {
        "preview" => entry
            .preview_bytes
            .as_ref()
            .unwrap_or(&entry.raw_proxy_bytes)
            .clone(),
        "warped" => entry
            .warped_proxy_bytes
            .as_ref()
            .unwrap_or(&entry.raw_proxy_bytes)
            .clone(),
        _ => entry.raw_proxy_bytes.clone(),
    };
    Ok(Response::new(bytes))
}

#[tauri::command]
pub fn scanner_set_corners(
    page_id: u64,
    corners: [[f32; 2]; 4],
    state: State<'_, BackendState>,
) -> Result<ScannerStateDto, String> {
    let mut app = state.app.lock().map_err(|_| "State lock failed".to_string())?;
    let page = app
        .scanner
        .pages
        .iter_mut()
        .find(|p| p.id == page_id)
        .ok_or_else(|| "Halaman scanner tidak ditemukan".to_string())?;
    for c in corners {
        if !c[0].is_finite() || !c[1].is_finite() {
            return Err("Koordinat sudut tidak valid".to_string());
        }
    }
    page.corners = denormalize_corners(corners, page.raw_dims);
    page.preview_dirty = true;
    if let Ok(mut buffers) = state.scanner_images.lock()
        && let Some(buf) = buffers.get_mut(&page_id)
    {
        buf.clear_warped();
        buf.set_scanned_cache_path(None);
    }
    Ok(build_scanner_dto(&app.scanner))
}

#[tauri::command]
pub async fn scanner_auto_detect_corners(
    page_id: u64,
    state: State<'_, BackendState>,
) -> Result<ScannerStateDto, String> {
    let path = {
        let app = state.app.lock().map_err(|_| "State lock failed".to_string())?;
        app.scanner
            .pages
            .iter()
            .find(|p| p.id == page_id)
            .map(|p| p.path.clone())
            .ok_or_else(|| "Halaman scanner tidak ditemukan".to_string())?
    };

    let corners = tokio::task::spawn_blocking(move || {
        let raw = load_image_oriented(&path)?;
        Ok::<_, String>(detect_document_corners(&raw))
    })
    .await
    .map_err(|e| format!("Auto-detect gagal: {e}"))??;

    let mut app = state.app.lock().map_err(|_| "State lock failed".to_string())?;
    let page = app
        .scanner
        .pages
        .iter_mut()
        .find(|p| p.id == page_id)
        .ok_or_else(|| "Halaman scanner tidak ditemukan".to_string())?;
    page.corners = corners;
    page.preview_dirty = true;
    if let Ok(mut buffers) = state.scanner_images.lock()
        && let Some(buf) = buffers.get_mut(&page_id)
    {
        buf.clear_warped();
        buf.set_scanned_cache_path(None);
    }
    Ok(build_scanner_dto(&app.scanner))
}

fn apply_page_size_canvas(img: DynamicImage, page_size: PageSize) -> DynamicImage {
    match page_size {
        PageSize::A4 => fit_to_hvs_a4(&img),
        _ => img,
    }
}

async fn run_single_scan_inner(
    page_id: u64,
    force_rewarp: bool,
    app_handle: Option<&AppHandle>,
    state: &State<'_, BackendState>,
) -> Result<ScannerStateDto, String> {
    let (page_snapshot, page_size) = {
        let app = state.app.lock().map_err(|_| "State lock failed".to_string())?;
        let page = app
            .scanner
            .pages
            .iter()
            .find(|p| p.id == page_id)
            .cloned()
            .ok_or_else(|| "Halaman scanner tidak ditemukan".to_string())?;
        (page, app.scanner.export.page_size)
    };

    let cached_warped = if force_rewarp {
        None
    } else {
        let buffers = state
            .scanner_images
            .lock()
            .map_err(|_| "Buffer lock failed".to_string())?;
        buffers.get(&page_id).and_then(|b| b.warped_full.clone())
    };
    let cache_dir = state.scanner_cache_dir();

    emit_scan_progress(
        app_handle,
        1,
        1,
        page_snapshot.id,
        &page_snapshot.name,
        "Meluruskan perspektif & meningkatkan warna...",
        15,
    );

    let (warped_full, warped_proxy_rgba, warped_proxy_bytes, cache_path, preview_bytes) =
        tokio::task::spawn_blocking(move || {
            let (warped_opt, warped_rgba_opt, warped_jpeg_opt, enhanced) =
                if let Some(warped) = cached_warped {
                    let enh = enhance_image(&warped, &page_snapshot.params);
                    (None, None, None, enh)
                } else {
                    let raw = load_image_oriented(&page_snapshot.path)?;
                    let warped = warp_and_orient_image(&raw, &page_snapshot);
                    drop(raw);
                    let warped_proxy = make_proxy(&warped, 1400);
                    let warped_rgba = warped_proxy.to_rgba8();
                    let w_rgba_tuple = (
                        warped_rgba.width(),
                        warped_rgba.height(),
                        warped_rgba.into_raw(),
                    );
                    let warped_jpeg = encode_dynamic_jpeg(&warped_proxy, 88)?;
                    let enh = enhance_image(&warped, &page_snapshot.params);
                    (Some(warped), Some(w_rgba_tuple), Some(warped_jpeg), enh)
                };
            let processed = apply_page_size_canvas(enhanced, page_size);
            let cache_path = cache_dir.join(format!(
                "scan_{}_{}.jpg",
                page_snapshot.id,
                uuid::Uuid::new_v4()
            ));
            save_dynamic_jpeg(&processed, &cache_path, 92)?;
            let proxy = make_proxy(&processed, 1400);
            drop(processed);
            let preview_bytes = encode_dynamic_jpeg(&proxy, 88)?;
            Ok::<_, String>((
                warped_opt,
                warped_rgba_opt,
                warped_jpeg_opt,
                cache_path,
                preview_bytes,
            ))
        })
        .await
        .map_err(|e| format!("Scan gagal: {e}"))??;

    emit_scan_progress(
        app_handle,
        1,
        1,
        page_id,
        "",
        "Menyusun kanvas HVS A4 & pratinjau...",
        75,
    );

    {
        let mut buffers = state
            .scanner_images
            .lock()
            .map_err(|_| "Buffer lock failed".to_string())?;
        if let Some(buf) = buffers.get_mut(&page_id) {
            if let Some(warped) = warped_full {
                buf.warped_full = Some(warped);
            }
            if let Some(rgba) = warped_proxy_rgba {
                buf.warped_proxy_rgba = Some(rgba);
            }
            if let Some(w_jpeg) = warped_proxy_bytes {
                buf.warped_proxy_bytes = Some(w_jpeg);
            }
            buf.set_scanned_cache_path(Some(cache_path));
            buf.preview_bytes = Some(preview_bytes);
            buf.last_used_seq = state.next_scanner_seq();
        } else {
            let _ = std::fs::remove_file(cache_path);
        }
        evict_inactive_warped(&mut buffers, MAX_ACTIVE_WARPED_PAGES);
    }

    let mut app = state.app.lock().map_err(|_| "State lock failed".to_string())?;
    let mut page_name = String::new();
    if let Some(page) = app.scanner.pages.iter_mut().find(|p| p.id == page_id) {
        page.scanned = true;
        page.preview_dirty = false;
        page_name = page.name.clone();
    }
    app.scanner.show_enhanced = true;

    emit_scan_progress(app_handle, 1, 1, page_id, &page_name, "Selesai", 100);
    Ok(build_scanner_dto(&app.scanner))
}

#[tauri::command]
pub async fn scanner_run_scan(
    page_id: u64,
    app_handle: AppHandle,
    state: State<'_, BackendState>,
) -> Result<ScannerStateDto, String> {
    run_single_scan_inner(page_id, true, Some(&app_handle), &state).await
}

#[tauri::command]
pub async fn scanner_run_batch_scan(
    page_ids: Vec<u64>,
    app_handle: AppHandle,
    state: State<'_, BackendState>,
) -> Result<ScannerStateDto, String> {
    let (snapshots, page_size) = {
        let app = state.app.lock().map_err(|_| "State lock failed".to_string())?;
        let target_ids = resolve_batch_page_ids(&app.scanner.pages, &page_ids);
        if target_ids.is_empty() {
            return Err("Tidak ada halaman belum di-scan yang dipilih".to_string());
        }
        let mut items = Vec::with_capacity(target_ids.len());
        for id in target_ids {
            if let Some(page) = app.scanner.pages.iter().find(|p| p.id == id) {
                items.push(page.clone());
            }
        }
        (items, app.scanner.export.page_size)
    };

    let total = snapshots.len();
    let chunk_size = rayon::current_num_threads().clamp(2, 4);
    let cache_dir = state.scanner_cache_dir();
    let mut completed = 0usize;

    for chunk in snapshots.chunks(chunk_size) {
        let batch_inputs: Vec<ScannedPage> = chunk.to_vec();

        if let Some(first) = batch_inputs.first() {
            let start_pct = ((completed * 100) / total) as u8;
            emit_scan_progress(
                Some(&app_handle),
                completed + 1,
                total,
                first.id,
                &first.name,
                "Memproses paralel perspektif & warna...",
                start_pct,
            );
        }

        let chunk_cache_dir = cache_dir.clone();
        let results = tokio::task::spawn_blocking(move || {
            batch_inputs
                .into_par_iter()
                .map(|page| {
                    let raw = load_image_oriented(&page.path)?;
                    let warped = warp_and_orient_image(&raw, &page);
                    drop(raw);
                    let enhanced = enhance_image(&warped, &page.params);
                    drop(warped);
                    let processed = apply_page_size_canvas(enhanced, page_size);
                    let cache_path = chunk_cache_dir.join(format!(
                        "scan_{}_{}.jpg",
                        page.id,
                        uuid::Uuid::new_v4()
                    ));
                    save_dynamic_jpeg(&processed, &cache_path, 92)?;
                    let proxy = make_proxy(&processed, 1400);
                    drop(processed);
                    let preview_bytes = encode_dynamic_jpeg(&proxy, 88)?;
                    Ok::<_, String>((page.id, page.name, cache_path, preview_bytes))
                })
                .collect::<Result<Vec<_>, _>>()
        })
        .await
        .map_err(|e| format!("Batch scan gagal: {e}"))??;

        for (pid, pname, cache_path, preview_bytes) in results {
            completed += 1;
            {
                let mut buffers = state
                    .scanner_images
                    .lock()
                    .map_err(|_| "Buffer lock failed".to_string())?;
                if let Some(buf) = buffers.get_mut(&pid) {
                    buf.clear_warped();
                    buf.set_scanned_cache_path(Some(cache_path));
                    buf.preview_bytes = Some(preview_bytes);
                } else {
                    let _ = std::fs::remove_file(cache_path);
                }
            }
            {
                let mut app = state.app.lock().map_err(|_| "State lock failed".to_string())?;
                if let Some(page) = app.scanner.pages.iter_mut().find(|p| p.id == pid) {
                    page.scanned = true;
                    page.preview_dirty = false;
                }
            }
            let done_pct = ((completed * 100) / total) as u8;
            emit_scan_progress(
                Some(&app_handle),
                completed,
                total,
                pid,
                &pname,
                "Selesai",
                done_pct,
            );
        }
    }

    let mut app = state.app.lock().map_err(|_| "State lock failed".to_string())?;
    app.scanner.show_enhanced = true;
    Ok(build_scanner_dto(&app.scanner))
}

#[tauri::command]
pub async fn scanner_update_enhance(
    page_id: u64,
    params: EnhanceParams,
    state: State<'_, BackendState>,
) -> Result<ScannerStateDto, String> {
    let was_scanned = {
        let mut app = state.app.lock().map_err(|_| "State lock failed".to_string())?;
        let page = app
            .scanner
            .pages
            .iter_mut()
            .find(|p| p.id == page_id)
            .ok_or_else(|| "Halaman scanner tidak ditemukan".to_string())?;
        page.params = params;
        page.preview_dirty = true;
        page.scanned
    };

    if was_scanned {
        return run_single_scan_inner(page_id, false, None, &state).await;
    }
    scanner_get_state(state)
}

#[tauri::command]
pub async fn scanner_rotate_page(
    page_id: u64,
    delta_deg: i16,
    state: State<'_, BackendState>,
) -> Result<ScannerStateDto, String> {
    let was_scanned = {
        let mut app = state.app.lock().map_err(|_| "State lock failed".to_string())?;
        let page = app
            .scanner
            .pages
            .iter_mut()
            .find(|p| p.id == page_id)
            .ok_or_else(|| "Halaman scanner tidak ditemukan".to_string())?;
        let cur = page.rotation_deg as i16;
        page.rotation_deg = ((cur + delta_deg).rem_euclid(360)) as u16;
        page.preview_dirty = true;
        if let Ok(mut buffers) = state.scanner_images.lock()
            && let Some(buf) = buffers.get_mut(&page_id)
        {
            buf.clear_warped();
            buf.set_scanned_cache_path(None);
        }
        page.scanned
    };

    if was_scanned {
        return run_single_scan_inner(page_id, false, None, &state).await;
    }
    scanner_get_state(state)
}

#[tauri::command]
pub fn scanner_set_view_mode(
    show_enhanced: bool,
    state: State<'_, BackendState>,
) -> Result<ScannerStateDto, String> {
    let mut app = state.app.lock().map_err(|_| "State lock failed".to_string())?;
    app.scanner.show_enhanced = show_enhanced;
    Ok(build_scanner_dto(&app.scanner))
}

#[tauri::command]
pub fn scanner_clear(state: State<'_, BackendState>) -> Result<ScannerStateDto, String> {
    let mut app = state.app.lock().map_err(|_| "State lock failed".to_string())?;
    app.scanner.pages.clear();
    app.scanner.selected = None;
    app.scanner.show_enhanced = false;
    let dto = build_scanner_dto(&app.scanner);
    drop(app);

    if let Ok(mut buffers) = state.scanner_images.lock() {
        buffers.clear();
    }
    Ok(dto)
}

#[tauri::command]
pub async fn scanner_set_export_config(
    export: ExportConfig,
    state: State<'_, BackendState>,
) -> Result<ScannerStateDto, String> {
    let selected_scanned_id = {
        let mut app = state.app.lock().map_err(|_| "State lock failed".to_string())?;
        let page_size_changed = app.scanner.export.page_size != export.page_size;
        app.scanner.export = ExportConfig {
            page_size: export.page_size,
            jpeg_quality: export.jpeg_quality.clamp(10, 100),
        };
        if page_size_changed {
            for p in &mut app.scanner.pages {
                if p.scanned {
                    p.preview_dirty = true;
                }
            }
            if let Ok(mut buffers) = state.scanner_images.lock() {
                for buf in buffers.values_mut() {
                    buf.set_scanned_cache_path(None);
                }
            }
            app.scanner
                .selected
                .and_then(|idx| app.scanner.pages.get(idx))
                .filter(|p| p.scanned)
                .map(|p| p.id)
        } else {
            None
        }
    };
    if let Some(pid) = selected_scanned_id {
        return run_single_scan_inner(pid, false, None, &state).await;
    }
    scanner_get_state(state)
}

#[tauri::command]
pub fn scanner_remove_page(
    page_id: u64,
    state: State<'_, BackendState>,
) -> Result<ScannerStateDto, String> {
    let mut app = state.app.lock().map_err(|_| "State lock failed".to_string())?;
    let Some(pos) = app.scanner.pages.iter().position(|p| p.id == page_id) else {
        return Err("Halaman scanner tidak ditemukan".to_string());
    };
    app.scanner.pages.remove(pos);
    if app.scanner.pages.is_empty() {
        app.scanner.selected = None;
    } else {
        app.scanner.selected = Some(pos.min(app.scanner.pages.len() - 1));
    }
    if let Ok(mut buffers) = state.scanner_images.lock() {
        buffers.remove(&page_id);
    }
    Ok(build_scanner_dto(&app.scanner))
}

fn filter_export_pages(
    pages: &[ScannedPage],
    page_ids: Option<&[u64]>,
) -> Result<Vec<ScannedPage>, String> {
    if pages.is_empty() {
        return Err("Belum ada halaman scanner".to_string());
    }
    if let Some(ids) = page_ids
        && !ids.is_empty()
    {
        let filtered: Vec<ScannedPage> = pages
            .iter()
            .filter(|p| ids.contains(&p.id))
            .cloned()
            .collect();
        if filtered.is_empty() {
            return Err("Halaman yang dipilih tidak ditemukan".to_string());
        }
        return Ok(filtered);
    }
    Ok(pages.to_vec())
}

enum ExportSourceImage {
    CachedScanned(PathBuf),
    FromDisk,
}

fn collect_scanner_job_inputs(
    state: &BackendState,
    page_ids: Option<&[u64]>,
) -> Result<(Vec<(ScannedPage, ExportSourceImage)>, ExportConfig), String> {
    let (pages, export_cfg) = {
        let app = state.app.lock().map_err(|_| "State lock failed".to_string())?;
        (
            filter_export_pages(&app.scanner.pages, page_ids)?,
            app.scanner.export,
        )
    };

    let buffers = state
        .scanner_images
        .lock()
        .map_err(|_| "Buffer lock failed".to_string())?;

    let inputs = pages
        .into_iter()
        .map(|page| {
            let src = if page.scanned && !page.preview_dirty
                && let Some(buf) = buffers.get(&page.id)
                && let Some(ref path) = buf.scanned_cache_path
                && path.is_file()
            {
                ExportSourceImage::CachedScanned(path.clone())
            } else {
                ExportSourceImage::FromDisk
            };
            (page, src)
        })
        .collect();

    Ok((inputs, export_cfg))
}

fn resolve_single_export_image(
    page: &ScannedPage,
    src: ExportSourceImage,
    page_size: PageSize,
) -> Result<DynamicImage, String> {
    match src {
        ExportSourceImage::CachedScanned(path) => {
            image::open(&path).map_err(|e| format!("Gagal membaca cache scan: {e}"))
        }
        ExportSourceImage::FromDisk => {
            Ok(apply_page_size_canvas(process_page_full(page)?, page_size))
        }
    }
}

fn resolve_export_jpegs_chunked(
    items: Vec<(ScannedPage, ExportSourceImage)>,
    config: &ExportConfig,
) -> Result<Vec<(Vec<u8>, u32, u32)>, String> {
    let chunk_size = rayon::current_num_threads().clamp(2, 4);
    let mut encoded = Vec::with_capacity(items.len());
    let mut iter = items.into_iter();
    loop {
        let chunk: Vec<_> = iter.by_ref().take(chunk_size).collect();
        if chunk.is_empty() {
            break;
        }
        let mut part = chunk
            .into_par_iter()
            .map(|(page, src)| {
                let img = resolve_single_export_image(&page, src, config.page_size)?;
                let (w, h) = img.dimensions();
                let jpeg = encode_dynamic_jpeg(&img, config.jpeg_quality)?;
                drop(img);
                Ok::<_, String>((jpeg, w, h))
            })
            .collect::<Result<Vec<_>, _>>()?;
        encoded.append(&mut part);
    }
    Ok(encoded)
}

#[tauri::command]
pub async fn scanner_export_pdf(
    out_path: String,
    page_ids: Option<Vec<u64>>,
    state: State<'_, BackendState>,
) -> Result<String, String> {
    let dest = validate_output_path(&out_path, &["pdf"]).map_err(|e| e.public_message())?;
    let (items, export_cfg) = collect_scanner_job_inputs(&state, page_ids.as_deref())?;
    let count = items.len();

    tokio::task::spawn_blocking(move || {
        let jpegs = resolve_export_jpegs_chunked(items, &export_cfg)?;
        let pdf_bytes = build_pdf_from_jpegs(jpegs, &export_cfg)?;
        std::fs::write(&dest, pdf_bytes).map_err(|e| format!("Gagal menyimpan PDF: {e}"))?;
        Ok::<_, String>(())
    })
    .await
    .map_err(|e| format!("Ekspor PDF gagal: {e}"))??;

    Ok(format!("Berhasil mengekspor {count} halaman scan ke PDF"))
}

#[tauri::command]
pub async fn scanner_export_images(
    out_dir: String,
    format: String,
    page_ids: Option<Vec<u64>>,
    state: State<'_, BackendState>,
) -> Result<Vec<String>, String> {
    let dir = validate_output_dir(&out_dir).map_err(|e| e.public_message())?;
    let (ext, img_fmt) = match format.to_ascii_lowercase().as_str() {
        "jpg" | "jpeg" => ("jpg", ImageFormat::Jpeg),
        _ => ("png", ImageFormat::Png),
    };
    let (items, export_cfg) = collect_scanner_job_inputs(&state, page_ids.as_deref())?;

    let paths: Vec<PathBuf> = tokio::task::spawn_blocking(move || {
        let chunk_size = rayon::current_num_threads().clamp(2, 4);
        let mut all_paths = Vec::with_capacity(items.len());
        let mut base_idx = 0usize;
        let mut iter = items.into_iter();
        loop {
            let chunk: Vec<_> = iter.by_ref().take(chunk_size).collect();
            if chunk.is_empty() {
                break;
            }
            let mut part = chunk
                .into_par_iter()
                .enumerate()
                .map(|(offset, (page, src))| {
                    let img = resolve_single_export_image(&page, src, export_cfg.page_size)?;
                    let p = dir.join(format!("bakwan_scan_{:03}.{ext}", base_idx + offset + 1));
                    if img_fmt == ImageFormat::Jpeg {
                        let rgb = img.to_rgb8();
                        let mut bytes = Vec::new();
                        let encoder = JpegEncoder::new_with_quality(
                            &mut bytes,
                            export_cfg.jpeg_quality.clamp(1, 100),
                        );
                        rgb.write_with_encoder(encoder)
                            .map_err(|e| format!("Gagal encode JPEG: {e}"))?;
                        std::fs::write(&p, bytes)
                            .map_err(|e| format!("Gagal menyimpan gambar: {e}"))?;
                    } else {
                        img.save_with_format(&p, img_fmt)
                            .map_err(|e| format!("Gagal menyimpan gambar: {e}"))?;
                    }
                    drop(img);
                    Ok(p)
                })
                .collect::<Result<Vec<_>, String>>()?;
            base_idx += part.len();
            all_paths.append(&mut part);
        }
        Ok::<_, String>(all_paths)
    })
    .await
    .map_err(|e| format!("Ekspor gambar gagal: {e}"))??;

    Ok(paths
        .into_iter()
        .map(|p| p.to_string_lossy().to_string())
        .collect())
}

#[tauri::command]
pub async fn scanner_send_to_toolkit(
    page_ids: Option<Vec<u64>>,
    state: State<'_, BackendState>,
) -> Result<usize, String> {
    let (items, export_cfg) = collect_scanner_job_inputs(&state, page_ids.as_deref())?;
    let count = items.len();

    let tmp_pdf = tokio::task::spawn_blocking(move || {
        let jpegs = resolve_export_jpegs_chunked(items, &export_cfg)?;
        let pdf_bytes = build_pdf_from_jpegs(jpegs, &export_cfg)?;
        let tmp_path = std::env::temp_dir().join(format!(
            "bakwan_scan_insert_{}.pdf",
            uuid::Uuid::new_v4()
        ));
        std::fs::write(&tmp_path, pdf_bytes)
            .map_err(|e| format!("Gagal menulis PDF sementara: {e}"))?;
        match load_pdf_page_count(&PdfSourceData::Path(tmp_path.clone())) {
            Ok(pages_len) => Ok::<_, String>((tmp_path, pages_len)),
            Err(e) => {
                let _ = std::fs::remove_file(&tmp_path);
                Err(e)
            }
        }
    })
    .await
    .map_err(|e| format!("Konversi ke Toolkit gagal: {e}"))??;

    let (path, page_count) = tmp_pdf;
    let mut app = state.app.lock().map_err(|_| "State lock failed".to_string())?;
    let snap = app.toolkit.snapshot();
    app.toolkit.undo_stack.push(snap);

    let source_id = app.toolkit.alloc_source_id();
    let file_size_bytes = std::fs::metadata(&path).ok().map(|m| m.len());
    app.toolkit.sources.push(PdfSource {
        id: source_id,
        path: path.clone(),
        name: format!("Hasil Scan ({count} hal)"),
        page_count,
        is_image_source: true,
        file_size_bytes,
    });
    for page_idx in 0..page_count {
        let uid = app.toolkit.alloc_page_uid();
        app.toolkit.pages.push(ToolkitPage {
            uid,
            source_id,
            source_page_index: page_idx,
            rotation_deg: 0,
        });
    }
    if let Ok(mut generated) = state.generated_pdf_sources.lock() {
        generated.insert(source_id, path);
    }

    Ok(page_count)
}

#[tauri::command]
pub async fn scanner_import_bytes(
    name: String,
    bytes: Vec<u8>,
    state: State<'_, BackendState>,
) -> Result<ScannerStateDto, String> {
    if bytes.is_empty() {
        return Err("Data gambar kamera kosong".to_string());
    }
    if bytes.len() as u64 > MAX_INPUT_FILE_BYTES {
        return Err("Ukuran gambar kamera melebihi batas maksimum".to_string());
    }
    let ext = std::path::Path::new(&name)
        .extension()
        .and_then(|e| e.to_str())
        .map(|e| e.to_ascii_lowercase())
        .filter(|e| matches!(e.as_str(), "png" | "jpg" | "jpeg" | "webp"))
        .unwrap_or_else(|| "png".to_string());
    let stem: String = std::path::Path::new(&name)
        .file_stem()
        .and_then(|s| s.to_str())
        .unwrap_or("webcam")
        .chars()
        .filter(|c| c.is_ascii_alphanumeric() || *c == '_' || *c == '-')
        .take(40)
        .collect();
    let file_name = if stem.is_empty() {
        format!("webcam_{}.{ext}", uuid::Uuid::new_v4())
    } else {
        format!("{stem}.{ext}")
    };
    let tmp_path = state
        .scanner_cache_dir()
        .join(format!("bakwan_cam_{}_{}", uuid::Uuid::new_v4(), file_name));
    let tmp_path_clone = tmp_path.clone();
    let (proxy_bytes, corners, dims) = tokio::task::spawn_blocking(move || {
        let img = image::load_from_memory(&bytes)
            .map_err(|e| format!("Gagal decode gambar kamera: {e}"))?;
        img.save(&tmp_path_clone)
            .map_err(|e| format!("Gagal menyimpan frame kamera: {e}"))?;
        let dims = img.dimensions();
        let corners = detect_document_corners(&img);
        let proxy = make_proxy(&img, 1400);
        drop(img);
        let proxy_bytes = encode_dynamic_jpeg(&proxy, 88)?;
        Ok::<_, String>((proxy_bytes, corners, dims))
    })
    .await
    .map_err(|e| format!("Import kamera gagal: {e}"))??;

    let mut app = state.app.lock().map_err(|_| "State lock failed".to_string())?;
    let mut imgs = state
        .scanner_images
        .lock()
        .map_err(|_| "Image cache lock failed".to_string())?;

    let id = app.scanner.alloc_id();
    let page = ScannedPage::new(id, tmp_path.clone(), dims, corners);
    app.scanner.pages.push(page);
    app.scanner.selected = Some(app.scanner.pages.len() - 1);
    imgs.insert(id, ScannerBuffers::new_proxy(proxy_bytes, Some(tmp_path)));

    Ok(build_scanner_dto(&app.scanner))
}

#[tauri::command]
pub fn scanner_reorder_page(
    from_index: usize,
    to_index: usize,
    state: State<'_, BackendState>,
) -> Result<ScannerStateDto, String> {
    let mut app = state.app.lock().map_err(|_| "State lock failed".to_string())?;
    let len = app.scanner.pages.len();
    if from_index < len && to_index < len && from_index != to_index {
        let item = app.scanner.pages.remove(from_index);
        app.scanner.pages.insert(to_index, item);
        app.scanner.selected = Some(to_index);
    }
    Ok(build_scanner_dto(&app.scanner))
}

#[tauri::command]
pub async fn scanner_book_split(
    page_id: u64,
    state: State<'_, BackendState>,
) -> Result<ScannerStateDto, String> {
    let (src_path, is_cached_scan, base_name) = {
        let app = state.app.lock().map_err(|_| "State lock failed".to_string())?;
        let page = app
            .scanner
            .pages
            .iter()
            .find(|p| p.id == page_id)
            .ok_or_else(|| "Halaman scanner tidak ditemukan".to_string())?;
        let imgs = state
            .scanner_images
            .lock()
            .map_err(|_| "Image cache lock failed".to_string())?;
        let buf = imgs
            .get(&page_id)
            .ok_or_else(|| "Buffer gambar tidak ditemukan".to_string())?;
        if let Some(ref cp) = buf.scanned_cache_path
            && cp.is_file()
        {
            (cp.clone(), true, page.name.clone())
        } else {
            (page.path.clone(), false, page.name.clone())
        }
    };
    let cache_dir = state.scanner_cache_dir();

    let (left_dims, left_bytes, left_c, left_p, right_dims, right_bytes, right_c, right_p) =
        tokio::task::spawn_blocking(move || {
            let raw_img = if is_cached_scan {
                image::open(&src_path).map_err(|e| format!("Gagal membaca cache scan: {e}"))?
            } else {
                load_image_oriented(&src_path)?
            };
            let (l, r) = bakwan_core::vision::split_book_scan(&raw_img);
            drop(raw_img);
            let lp = cache_dir.join(format!("bakwan_book_L_{}.png", uuid::Uuid::new_v4()));
            let rp = cache_dir.join(format!("bakwan_book_R_{}.png", uuid::Uuid::new_v4()));
            l.save(&lp).map_err(|e| format!("Save left failed: {e}"))?;
            r.save(&rp).map_err(|e| format!("Save right failed: {e}"))?;
            let l_bytes = encode_dynamic_jpeg(&make_proxy(&l, 1400), 88)?;
            let r_bytes = encode_dynamic_jpeg(&make_proxy(&r, 1400), 88)?;
            let lc = detect_document_corners(&l);
            let rc = detect_document_corners(&r);
            let l_dims = l.dimensions();
            let r_dims = r.dimensions();
            Ok::<_, String>((l_dims, l_bytes, lc, lp, r_dims, r_bytes, rc, rp))
        })
        .await
        .map_err(|e| format!("Book split gagal: {e}"))??;

    let mut app = state.app.lock().map_err(|_| "State lock failed".to_string())?;
    let mut imgs = state
        .scanner_images
        .lock()
        .map_err(|_| "Image cache lock failed".to_string())?;

    let id_l = app.scanner.alloc_id();
    let mut page_l = ScannedPage::new(id_l, left_p.clone(), left_dims, left_c);
    page_l.name = format!("{base_name}_L");

    let id_r = app.scanner.alloc_id();
    let mut page_r = ScannedPage::new(id_r, right_p.clone(), right_dims, right_c);
    page_r.name = format!("{base_name}_R");

    app.scanner.pages.push(page_l);
    app.scanner.pages.push(page_r);
    app.scanner.selected = Some(app.scanner.pages.len() - 2);
    imgs.insert(id_l, ScannerBuffers::new_proxy(left_bytes, Some(left_p)));
    imgs.insert(id_r, ScannerBuffers::new_proxy(right_bytes, Some(right_p)));

    Ok(build_scanner_dto(&app.scanner))
}

#[tauri::command]
pub async fn scanner_merge_id_card(
    front_id: u64,
    back_id: u64,
    state: State<'_, BackendState>,
) -> Result<ScannerStateDto, String> {
    let (front_src, front_cached, back_src, back_cached) = {
        let app = state.app.lock().map_err(|_| "State lock failed".to_string())?;
        let front_page = app
            .scanner
            .pages
            .iter()
            .find(|p| p.id == front_id)
            .ok_or_else(|| "Gambar depan tidak ditemukan".to_string())?;
        let back_page = app
            .scanner
            .pages
            .iter()
            .find(|p| p.id == back_id)
            .ok_or_else(|| "Gambar belakang tidak ditemukan".to_string())?;
        let imgs = state
            .scanner_images
            .lock()
            .map_err(|_| "Image cache lock failed".to_string())?;
        let f = imgs
            .get(&front_id)
            .ok_or_else(|| "Gambar depan tidak ditemukan".to_string())?;
        let b = imgs
            .get(&back_id)
            .ok_or_else(|| "Gambar belakang tidak ditemukan".to_string())?;
        let (fs, fc) = if let Some(ref cp) = f.scanned_cache_path
            && cp.is_file()
        {
            (cp.clone(), true)
        } else {
            (front_page.path.clone(), false)
        };
        let (bs, bc) = if let Some(ref cp) = b.scanned_cache_path
            && cp.is_file()
        {
            (cp.clone(), true)
        } else {
            (back_page.path.clone(), false)
        };
        (fs, fc, bs, bc)
    };
    let cache_dir = state.scanner_cache_dir();

    let (merged_dims, merged_bytes, merged_path) = tokio::task::spawn_blocking(move || {
        let front_img = if front_cached {
            image::open(&front_src).map_err(|e| format!("Gagal membaca cache depan: {e}"))?
        } else {
            load_image_oriented(&front_src)?
        };
        let back_img = if back_cached {
            image::open(&back_src).map_err(|e| format!("Gagal membaca cache belakang: {e}"))?
        } else {
            load_image_oriented(&back_src)?
        };
        let merged = bakwan_core::vision::merge_id_card(&front_img, &back_img);
        drop(front_img);
        drop(back_img);
        let mp = cache_dir.join(format!("bakwan_id_{}.png", uuid::Uuid::new_v4()));
        merged.save(&mp).map_err(|e| format!("Save ID card failed: {e}"))?;
        let dims = merged.dimensions();
        let bytes = encode_dynamic_jpeg(&make_proxy(&merged, 1400), 88)?;
        Ok::<_, String>((dims, bytes, mp))
    })
    .await
    .map_err(|e| format!("Merge ID card gagal: {e}"))??;

    let mut app = state.app.lock().map_err(|_| "State lock failed".to_string())?;
    let mut imgs = state
        .scanner_images
        .lock()
        .map_err(|_| "Image cache lock failed".to_string())?;
    let id = app.scanner.alloc_id();
    let (mw, mh) = merged_dims;
    let corners = [
        [0.0, 0.0],
        [mw as f32, 0.0],
        [mw as f32, mh as f32],
        [0.0, mh as f32],
    ];
    let mut page = ScannedPage::new(id, merged_path.clone(), (mw, mh), corners);
    page.name = "ID_Card_A4.png".to_string();
    app.scanner.pages.push(page);
    app.scanner.selected = Some(app.scanner.pages.len() - 1);
    imgs.insert(
        id,
        ScannerBuffers::new_proxy(merged_bytes, Some(merged_path)),
    );

    Ok(build_scanner_dto(&app.scanner))
}

#[tauri::command]
pub async fn scanner_reset_enhance(
    page_id: u64,
    state: State<'_, BackendState>,
) -> Result<ScannerStateDto, String> {
    scanner_update_enhance(page_id, bakwan_core::state::EnhanceParams::default(), state).await
}

#[cfg(test)]
mod tests {
    use super::{
        ExportSourceImage, denormalize_corners, filter_export_pages, normalize_corners,
        resolve_batch_page_ids, resolve_single_export_image,
    };
    use crate::state::{
        ScannerBuffers, encode_dynamic_jpeg, encode_dynamic_png, encode_rgba_png,
        evict_inactive_warped, save_dynamic_jpeg,
    };
    use bakwan_core::state::{PageSize, ScannedPage};
    use image::{DynamicImage, Rgb, RgbImage, Rgba, RgbaImage};
    use std::collections::HashMap;
    use std::path::PathBuf;

    #[test]
    fn corners_round_trip_between_normalized_and_pixel_coords() {
        let dims = (1000, 2000);
        let norm = [[0.1, 0.2], [0.9, 0.2], [0.9, 0.8], [0.1, 0.8]];
        let px = denormalize_corners(norm, dims);
        assert_eq!(
            px,
            [[100.0, 400.0], [900.0, 400.0], [900.0, 1600.0], [100.0, 1600.0]]
        );
        let back = normalize_corners(px, dims);
        for (a, b) in back.iter().zip(norm.iter()) {
            assert!((a[0] - b[0]).abs() < 1e-6);
            assert!((a[1] - b[1]).abs() < 1e-6);
        }
    }

    #[test]
    fn resolve_batch_page_ids_skips_scanned_deduplicates_and_preserves_order() {
        let c = [[0.0, 0.0], [100.0, 0.0], [100.0, 100.0], [0.0, 100.0]];
        let mut p1 = ScannedPage::new(10, PathBuf::from("a.png"), (100, 100), c);
        p1.scanned = true;
        let p2 = ScannedPage::new(20, PathBuf::from("b.png"), (100, 100), c);
        let p3 = ScannedPage::new(30, PathBuf::from("c.png"), (100, 100), c);
        let pages = vec![p1, p2, p3];
        let resolved = resolve_batch_page_ids(&pages, &[30, 999, 10, 30, 20, 10]);
        assert_eq!(resolved, vec![30, 20]);
    }

    #[test]
    fn filter_export_pages_syncs_with_selected_ids_or_falls_back_to_all() {
        let c = [[0.0, 0.0], [100.0, 0.0], [100.0, 100.0], [0.0, 100.0]];
        let pages = vec![
            ScannedPage::new(1, PathBuf::from("1.png"), (100, 100), c),
            ScannedPage::new(2, PathBuf::from("2.png"), (100, 100), c),
            ScannedPage::new(3, PathBuf::from("3.png"), (100, 100), c),
        ];
        let subset = filter_export_pages(&pages, Some(&[3, 1])).unwrap();
        assert_eq!(subset.iter().map(|p| p.id).collect::<Vec<_>>(), vec![1, 3]);

        let all_none = filter_export_pages(&pages, None).unwrap();
        assert_eq!(all_none.len(), 3);

        let all_empty = filter_export_pages(&pages, Some(&[])).unwrap();
        assert_eq!(all_empty.len(), 3);
    }

    #[test]
    fn resolve_single_export_image_uses_cached_scanned_file_without_source_read() {
        let c = [[0.0, 0.0], [100.0, 0.0], [100.0, 100.0], [0.0, 100.0]];
        let mut page = ScannedPage::new(1, PathBuf::from("non_existent_source.png"), (100, 100), c);
        page.scanned = true;
        page.preview_dirty = false;
        let tmp_cache = std::env::temp_dir().join(format!(
            "bakwan_test_cached_scan_{}.jpg",
            uuid::Uuid::new_v4()
        ));
        let ready = DynamicImage::ImageRgb8(RgbImage::from_pixel(12, 16, Rgb([10, 20, 30])));
        save_dynamic_jpeg(&ready, &tmp_cache, 92).unwrap();

        let out = resolve_single_export_image(
            &page,
            ExportSourceImage::CachedScanned(tmp_cache.clone()),
            PageSize::A4,
        )
        .unwrap();
        let _ = std::fs::remove_file(&tmp_cache);
        assert_eq!(out.width(), 12);
        assert_eq!(out.height(), 16);
    }

    #[test]
    fn evict_inactive_warped_keeps_only_most_recent_pages() {
        let mut map = HashMap::new();
        for (id, seq) in [(1u64, 10u64), (2, 30), (3, 20)] {
            let mut buf = ScannerBuffers::new_proxy(vec![1, 2, 3], None);
            buf.warped_full = Some(DynamicImage::ImageRgb8(RgbImage::from_pixel(
                4,
                4,
                Rgb([0, 0, 0]),
            )));
            buf.warped_proxy_rgba = Some((2, 2, vec![0; 16]));
            buf.warped_proxy_bytes = Some(vec![0xFF, 0xD8]);
            buf.last_used_seq = seq;
            map.insert(id, buf);
        }
        evict_inactive_warped(&mut map, 2);
        assert!(map.get(&1).unwrap().warped_full.is_none());
        assert!(map.get(&1).unwrap().warped_proxy_rgba.is_none());
        assert!(map.get(&1).unwrap().warped_proxy_bytes.is_none());
        assert!(map.get(&2).unwrap().warped_full.is_some());
        assert!(map.get(&3).unwrap().warped_full.is_some());
    }

    #[test]
    fn scanner_buffers_drop_and_replace_cleanup_temp_files() {
        let p1 = std::env::temp_dir().join(format!("bakwan_buf_p1_{}.jpg", uuid::Uuid::new_v4()));
        let p2 = std::env::temp_dir().join(format!("bakwan_buf_p2_{}.jpg", uuid::Uuid::new_v4()));
        let src = std::env::temp_dir().join(format!("bakwan_buf_src_{}.png", uuid::Uuid::new_v4()));
        std::fs::write(&p1, b"a").unwrap();
        std::fs::write(&p2, b"b").unwrap();
        std::fs::write(&src, b"c").unwrap();

        {
            let mut buf = ScannerBuffers::new_proxy(vec![], Some(src.clone()));
            buf.set_scanned_cache_path(Some(p1.clone()));
            assert!(p1.exists());
            buf.set_scanned_cache_path(Some(p2.clone()));
            assert!(!p1.exists());
            assert!(p2.exists());
        }
        assert!(!p2.exists());
        assert!(!src.exists());
    }

    #[test]
    fn fast_image_encoders_produce_valid_headers() {
        let rgb = DynamicImage::ImageRgb8(RgbImage::from_pixel(16, 16, Rgb([200, 150, 50])));
        let png = encode_dynamic_png(&rgb).unwrap();
        assert_eq!(&png[..8], b"\x89PNG\r\n\x1a\n");

        let jpeg = encode_dynamic_jpeg(&rgb, 88).unwrap();
        assert_eq!(&jpeg[..2], &[0xFF, 0xD8]);

        let rgba = RgbaImage::from_pixel(16, 16, Rgba([10, 20, 30, 255]));
        let rgba_png = encode_rgba_png(&rgba).unwrap();
        assert_eq!(&rgba_png[..8], b"\x89PNG\r\n\x1a\n");
    }
}
