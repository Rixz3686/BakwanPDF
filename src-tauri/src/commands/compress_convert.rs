use bakwan_core::pdf::{
    compress_pdf, export_pdf_to_docx, export_pdf_to_html, export_pdf_to_images,
    export_pdf_to_text, CompressOptions, CompressReport, ImageExportFormat,
};
use tauri::State;

use crate::security::{
    validate_input_file, validate_output_dir, validate_output_path, MAX_INPUT_FILE_BYTES,
};
use crate::state::BackendState;

#[tauri::command]
pub async fn pdf_compress(
    input_path: String,
    output_path: String,
    options: CompressOptions,
    state: State<'_, BackendState>,
) -> Result<CompressReport, String> {
    let inp = validate_input_file(&input_path, &["pdf"], MAX_INPUT_FILE_BYTES)
        .map_err(|e| e.public_message())?;
    let out = validate_output_path(&output_path, &["pdf"]).map_err(|e| e.public_message())?;
    let report = tokio::task::spawn_blocking(move || compress_pdf(&inp, &out, options))
        .await
        .map_err(|e| format!("Compress task gagal: {e}"))??;

    if let Ok(mut store) = state.store.lock() {
        store.push_history(
            "compress",
            "Kompresi PDF",
            "success",
            Some(report.output_path.clone()),
            Some(format!("Hemat {:.1}%", report.saved_percent)),
        );
    }
    Ok(report)
}

#[tauri::command]
pub async fn pdf_convert_to_images(
    input_path: String,
    out_dir: String,
    format: ImageExportFormat,
    dpi: u32,
    pages: Option<Vec<usize>>,
    state: State<'_, BackendState>,
) -> Result<Vec<String>, String> {
    let inp = validate_input_file(&input_path, &["pdf"], MAX_INPUT_FILE_BYTES)
        .map_err(|e| e.public_message())?;
    let dir = validate_output_dir(&out_dir).map_err(|e| e.public_message())?;
    let pdfium = state.pdfium.clone();
    let files = tokio::task::spawn_blocking(move || {
        export_pdf_to_images(&pdfium, &inp, &dir, format, dpi, pages)
    })
    .await
    .map_err(|e| format!("Convert task gagal: {e}"))??;

    let out_strings: Vec<String> = files
        .into_iter()
        .map(|p| p.to_string_lossy().to_string())
        .collect();
    if let Ok(mut store) = state.store.lock() {
        store.push_history(
            "convert",
            "PDF ke Gambar",
            "success",
            out_strings.first().cloned(),
            Some(format!("{} file gambar", out_strings.len())),
        );
    }
    Ok(out_strings)
}

#[tauri::command]
pub async fn pdf_convert_to_text(
    input_path: String,
    output_path: String,
    state: State<'_, BackendState>,
) -> Result<String, String> {
    let inp = validate_input_file(&input_path, &["pdf"], MAX_INPUT_FILE_BYTES)
        .map_err(|e| e.public_message())?;
    let out = validate_output_path(&output_path, &["txt"]).map_err(|e| e.public_message())?;
    let pdfium = state.pdfium.clone();
    let res = tokio::task::spawn_blocking(move || export_pdf_to_text(&pdfium, &inp, &out))
        .await
        .map_err(|e| format!("Convert TXT gagal: {e}"))??;
    Ok(res.to_string_lossy().to_string())
}

#[tauri::command]
pub async fn pdf_convert_to_html(
    input_path: String,
    output_path: String,
    state: State<'_, BackendState>,
) -> Result<String, String> {
    let inp = validate_input_file(&input_path, &["pdf"], MAX_INPUT_FILE_BYTES)
        .map_err(|e| e.public_message())?;
    let out = validate_output_path(&output_path, &["html"]).map_err(|e| e.public_message())?;
    let pdfium = state.pdfium.clone();
    let res = tokio::task::spawn_blocking(move || export_pdf_to_html(&pdfium, &inp, &out))
        .await
        .map_err(|e| format!("Convert HTML gagal: {e}"))??;
    Ok(res.to_string_lossy().to_string())
}

#[tauri::command]
pub async fn pdf_convert_to_docx(
    input_path: String,
    output_path: String,
    state: State<'_, BackendState>,
) -> Result<String, String> {
    let inp = validate_input_file(&input_path, &["pdf"], MAX_INPUT_FILE_BYTES)
        .map_err(|e| e.public_message())?;
    let out = validate_output_path(&output_path, &["docx"]).map_err(|e| e.public_message())?;
    let pdfium = state.pdfium.clone();
    let res = tokio::task::spawn_blocking(move || export_pdf_to_docx(&pdfium, &inp, &out))
        .await
        .map_err(|e| format!("Convert DOCX gagal: {e}"))??;
    Ok(res.to_string_lossy().to_string())
}
