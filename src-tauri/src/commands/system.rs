use bakwan_core::ocr::{OcrEngineStatus, detect_ocr_status};
use serde::Serialize;
use tauri::State;

use crate::security::validate_output_path;
use crate::state::BackendState;

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct EngineStatusDto {
    pub pdfium_available: bool,
    pub ocr: OcrEngineStatus,
}

#[tauri::command]
pub fn get_engine_status(state: State<'_, BackendState>) -> Result<EngineStatusDto, String> {
    let pdfium_available = state.pdfium.is_available();
    if let Ok(mut app) = state.app.lock() {
        app.pdfium_available = pdfium_available;
    }
    let ocr = detect_ocr_status(pdfium_available);
    Ok(EngineStatusDto {
        pdfium_available,
        ocr,
    })
}

#[tauri::command]
pub fn save_text_file(path: String, content: String) -> Result<String, String> {
    let valid_path = validate_output_path(&path, &["txt", "html", "md", "json"])
        .map_err(|e| e.public_message())?;
    std::fs::write(&valid_path, content.as_bytes())
        .map_err(|e| format!("Gagal menyimpan file teks: {e}"))?;
    Ok(valid_path.to_string_lossy().to_string())
}
