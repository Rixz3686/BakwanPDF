use std::path::PathBuf;

use bakwan_core::tools::{
    classify_and_suggest_name, compare_pdfs, generate_contact_sheet, impose_booklet,
    scan_qr_codes, DocumentClassification, PdfCompareResult,
};
use tauri::State;

use crate::security::{validate_input_file, validate_output_path, MAX_INPUT_FILE_BYTES};
use crate::state::BackendState;

#[tauri::command]
pub async fn tools_scan_qr(
    path: String,
    page_index: Option<usize>,
    state: State<'_, BackendState>,
) -> Result<Vec<String>, String> {
    let inp = validate_input_file(&path, &["pdf", "jpg", "jpeg", "png", "webp"], MAX_INPUT_FILE_BYTES)
        .map_err(|e| e.public_message())?;
    let ext = inp
        .extension()
        .and_then(|e| e.to_str())
        .map(str::to_ascii_lowercase)
        .unwrap_or_default();
    let pdfium = state.pdfium.clone();

    tokio::task::spawn_blocking(move || {
        let img = if ext == "pdf" {
            let rgba = pdfium
                .render_page(0, inp, page_index.unwrap_or(0), 1600)
                .ok_or_else(|| "Gagal merender halaman PDF".to_string())?;
            image::DynamicImage::ImageRgba8(rgba)
        } else {
            image::open(&inp).map_err(|e| format!("Gagal membaca gambar: {e}"))?
        };
        Ok::<_, String>(scan_qr_codes(&img))
    })
    .await
    .map_err(|e| format!("QR scan gagal: {e}"))?
}

#[tauri::command]
pub async fn tools_classify_document(
    path: String,
    state: State<'_, BackendState>,
) -> Result<DocumentClassification, String> {
    let inp = validate_input_file(&path, &["pdf"], MAX_INPUT_FILE_BYTES)
        .map_err(|e| e.public_message())?;
    let pdfium = state.pdfium.clone();
    tokio::task::spawn_blocking(move || {
        let txt = pdfium.extract_page_text(inp, 0).unwrap_or_default();
        classify_and_suggest_name(&txt)
    })
    .await
    .map_err(|e| format!("Klasifikasi gagal: {e}"))
}

#[tauri::command]
pub async fn tools_contact_sheet(
    image_paths: Vec<String>,
    cols: u32,
    rows: u32,
    output_path: String,
) -> Result<String, String> {
    let had_inputs = !image_paths.is_empty();
    let mut valid_paths: Vec<PathBuf> = Vec::new();
    for p in image_paths {
        if let Ok(v) = validate_input_file(&p, &["jpg", "jpeg", "png", "webp"], MAX_INPUT_FILE_BYTES) {
            valid_paths.push(v);
        }
    }
    if had_inputs && valid_paths.is_empty() {
        return Err("Tidak ada gambar input yang valid".to_string());
    }
    let out = validate_output_path(&output_path, &["png", "jpg"]).map_err(|e| e.public_message())?;
    tokio::task::spawn_blocking(move || generate_contact_sheet(&valid_paths, cols, rows, &out))
        .await
        .map_err(|e| format!("Contact sheet gagal: {e}"))?
        .map(|p| p.to_string_lossy().to_string())
}

#[tauri::command]
pub async fn tools_compare_pdfs(
    path_a: String,
    path_b: String,
    page_index: usize,
    state: State<'_, BackendState>,
) -> Result<PdfCompareResult, String> {
    let a = validate_input_file(&path_a, &["pdf"], MAX_INPUT_FILE_BYTES)
        .map_err(|e| e.public_message())?;
    let b = validate_input_file(&path_b, &["pdf"], MAX_INPUT_FILE_BYTES)
        .map_err(|e| e.public_message())?;
    let pdfium = state.pdfium.clone();
    tokio::task::spawn_blocking(move || compare_pdfs(&pdfium, &a, &b, page_index, 900))
        .await
        .map_err(|e| format!("Compare PDF gagal: {e}"))?
}

#[tauri::command]
pub async fn tools_impose_booklet(
    input_path: String,
    output_path: String,
) -> Result<String, String> {
    let inp = validate_input_file(&input_path, &["pdf"], MAX_INPUT_FILE_BYTES)
        .map_err(|e| e.public_message())?;
    let out = validate_output_path(&output_path, &["pdf"]).map_err(|e| e.public_message())?;
    tokio::task::spawn_blocking(move || impose_booklet(&inp, &out))
        .await
        .map_err(|e| format!("Booklet imposition gagal: {e}"))?
        .map(|p| p.to_string_lossy().to_string())
}
