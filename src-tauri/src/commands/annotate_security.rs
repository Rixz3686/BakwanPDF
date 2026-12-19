use bakwan_core::pdf::{
    apply_annotations, apply_header_footer, apply_page_numbers, apply_watermark, decrypt_pdf,
    encrypt_pdf, inspect_security, redact_pdf, remove_metadata, AnnotationItem, HeaderFooterConfig,
    PageNumberConfig, PdfSecurityInfo, RedactionRect, WatermarkConfig,
};
use tauri::State;

use crate::security::{validate_input_file, validate_output_path, MAX_INPUT_FILE_BYTES};
use crate::state::BackendState;

#[tauri::command]
pub async fn pdf_apply_watermark(
    input_path: String,
    output_path: String,
    config: WatermarkConfig,
) -> Result<String, String> {
    let inp = validate_input_file(&input_path, &["pdf"], MAX_INPUT_FILE_BYTES)
        .map_err(|e| e.public_message())?;
    let out = validate_output_path(&output_path, &["pdf"]).map_err(|e| e.public_message())?;
    let out_s = out.to_string_lossy().to_string();
    tokio::task::spawn_blocking(move || apply_watermark(&inp, &out, &config))
        .await
        .map_err(|e| format!("Watermark task gagal: {e}"))??;
    Ok(out_s)
}

#[tauri::command]
pub async fn pdf_apply_page_numbers(
    input_path: String,
    output_path: String,
    config: PageNumberConfig,
) -> Result<String, String> {
    let inp = validate_input_file(&input_path, &["pdf"], MAX_INPUT_FILE_BYTES)
        .map_err(|e| e.public_message())?;
    let out = validate_output_path(&output_path, &["pdf"]).map_err(|e| e.public_message())?;
    let out_s = out.to_string_lossy().to_string();
    tokio::task::spawn_blocking(move || apply_page_numbers(&inp, &out, &config))
        .await
        .map_err(|e| format!("Page number task gagal: {e}"))??;
    Ok(out_s)
}

#[tauri::command]
pub async fn pdf_apply_header_footer(
    input_path: String,
    output_path: String,
    config: HeaderFooterConfig,
) -> Result<String, String> {
    let inp = validate_input_file(&input_path, &["pdf"], MAX_INPUT_FILE_BYTES)
        .map_err(|e| e.public_message())?;
    let out = validate_output_path(&output_path, &["pdf"]).map_err(|e| e.public_message())?;
    let out_s = out.to_string_lossy().to_string();
    tokio::task::spawn_blocking(move || apply_header_footer(&inp, &out, &config))
        .await
        .map_err(|e| format!("Header/Footer task gagal: {e}"))??;
    Ok(out_s)
}

#[tauri::command]
pub async fn pdf_apply_annotations(
    input_path: String,
    output_path: String,
    items: Vec<AnnotationItem>,
) -> Result<String, String> {
    let inp = validate_input_file(&input_path, &["pdf"], MAX_INPUT_FILE_BYTES)
        .map_err(|e| e.public_message())?;
    let out = validate_output_path(&output_path, &["pdf"]).map_err(|e| e.public_message())?;
    let out_s = out.to_string_lossy().to_string();
    tokio::task::spawn_blocking(move || apply_annotations(&inp, &out, &items))
        .await
        .map_err(|e| format!("Annotate task gagal: {e}"))??;
    Ok(out_s)
}

#[tauri::command]
pub async fn pdf_remove_metadata(
    input_path: String,
    output_path: String,
) -> Result<String, String> {
    let inp = validate_input_file(&input_path, &["pdf"], MAX_INPUT_FILE_BYTES)
        .map_err(|e| e.public_message())?;
    let out = validate_output_path(&output_path, &["pdf"]).map_err(|e| e.public_message())?;
    let out_s = out.to_string_lossy().to_string();
    tokio::task::spawn_blocking(move || remove_metadata(&inp, &out))
        .await
        .map_err(|e| format!("Remove metadata gagal: {e}"))??;
    Ok(out_s)
}

#[tauri::command]
pub async fn pdf_redact(
    input_path: String,
    output_path: String,
    redactions: Vec<RedactionRect>,
    state: State<'_, BackendState>,
) -> Result<String, String> {
    let inp = validate_input_file(&input_path, &["pdf"], MAX_INPUT_FILE_BYTES)
        .map_err(|e| e.public_message())?;
    let out = validate_output_path(&output_path, &["pdf"]).map_err(|e| e.public_message())?;
    let out_s = out.to_string_lossy().to_string();
    let pdfium = state.pdfium.clone();
    tokio::task::spawn_blocking(move || redact_pdf(&pdfium, &inp, &out, &redactions))
        .await
        .map_err(|e| format!("Redact task gagal: {e}"))??;
    Ok(out_s)
}

#[tauri::command]
pub async fn pdf_encrypt(
    input_path: String,
    output_path: String,
    user_password: String,
    owner_password: String,
    allow_print: bool,
    allow_copy: bool,
    allow_modify: bool,
) -> Result<String, String> {
    let inp = validate_input_file(&input_path, &["pdf"], MAX_INPUT_FILE_BYTES)
        .map_err(|e| e.public_message())?;
    let out = validate_output_path(&output_path, &["pdf"]).map_err(|e| e.public_message())?;
    let out_s = out.to_string_lossy().to_string();
    tokio::task::spawn_blocking(move || {
        encrypt_pdf(
            &inp,
            &out,
            &user_password,
            &owner_password,
            allow_print,
            allow_copy,
            allow_modify,
        )
    })
    .await
    .map_err(|e| format!("Encrypt task gagal: {e}"))??;
    Ok(out_s)
}

#[tauri::command]
pub async fn pdf_decrypt(
    input_path: String,
    output_path: String,
    password: String,
) -> Result<String, String> {
    let inp = validate_input_file(&input_path, &["pdf"], MAX_INPUT_FILE_BYTES)
        .map_err(|e| e.public_message())?;
    let out = validate_output_path(&output_path, &["pdf"]).map_err(|e| e.public_message())?;
    let out_s = out.to_string_lossy().to_string();
    tokio::task::spawn_blocking(move || decrypt_pdf(&inp, &out, &password))
        .await
        .map_err(|e| format!("Decrypt task gagal: {e}"))??;
    Ok(out_s)
}

#[tauri::command]
pub async fn pdf_inspect_security(input_path: String) -> Result<PdfSecurityInfo, String> {
    let inp = validate_input_file(&input_path, &["pdf"], MAX_INPUT_FILE_BYTES)
        .map_err(|e| e.public_message())?;
    tokio::task::spawn_blocking(move || inspect_security(&inp))
        .await
        .map_err(|e| format!("Inspect security gagal: {e}"))?
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn annotation_item_deserializes_camel_case_variants() {
        let json = r#"[
            {"type":"text","pageIndex":0,"xNorm":0.1,"yNorm":0.2,"text":"Halo","fontSize":12.0,"colorRgb":[0.0,0.0,0.0],"opacity":1.0},
            {"type":"highlight","pageIndex":0,"xNorm":0.1,"yNorm":0.2,"wNorm":0.3,"hNorm":0.05,"colorRgb":[1.0,1.0,0.0],"opacity":0.4},
            {"type":"underline","pageIndex":1,"xNorm":0.1,"yNorm":0.2,"wNorm":0.3,"colorRgb":[0.0,0.0,1.0]},
            {"type":"strikethrough","pageIndex":1,"xNorm":0.1,"yNorm":0.2,"wNorm":0.3,"colorRgb":[1.0,0.0,0.0]},
            {"type":"rect","pageIndex":0,"xNorm":0.1,"yNorm":0.2,"wNorm":0.3,"hNorm":0.4,"colorRgb":[1.0,0.0,0.0],"strokeWidth":2.0,"opacity":0.8},
            {"type":"circle","pageIndex":0,"xNorm":0.1,"yNorm":0.2,"wNorm":0.3,"hNorm":0.3,"colorRgb":[0.0,1.0,0.0],"strokeWidth":1.5,"opacity":0.9},
            {"type":"line","pageIndex":0,"x1Norm":0.1,"y1Norm":0.2,"x2Norm":0.5,"y2Norm":0.6,"colorRgb":[0.0,0.0,0.0],"strokeWidth":1.0},
            {"type":"arrow","pageIndex":0,"x1Norm":0.1,"y1Norm":0.2,"x2Norm":0.5,"y2Norm":0.6,"colorRgb":[0.0,0.0,0.0],"strokeWidth":1.5},
            {"type":"freehand","pageIndex":2,"points":[[0.1,0.1],[0.2,0.3]],"colorRgb":[0.2,0.2,0.2],"strokeWidth":2.0,"opacity":1.0},
            {"type":"stickyNote","pageIndex":0,"xNorm":0.5,"yNorm":0.5,"text":"Catatan"},
            {"type":"imageStamp","pageIndex":0,"xNorm":0.1,"yNorm":0.1,"wNorm":0.2,"hNorm":0.15,"pngBytes":[137,80,78,71]},
            {"type":"signatureStamp","pageIndex":0,"xNorm":0.6,"yNorm":0.75,"wNorm":0.25,"hNorm":0.1,"pngBytes":[137,80,78,71]},
            {"type":"redactionBox","pageIndex":0,"xNorm":0.1,"yNorm":0.1,"wNorm":0.2,"hNorm":0.05}
        ]"#;

        let items: Vec<AnnotationItem> =
            serde_json::from_str(json).expect("camelCase AnnotationItem payloads must deserialize");
        assert_eq!(items.len(), 13);

        match &items[0] {
            AnnotationItem::Text { page_index, x_norm, y_norm, text, font_size, .. } => {
                assert_eq!(*page_index, 0);
                assert_eq!(*x_norm, 0.1);
                assert_eq!(*y_norm, 0.2);
                assert_eq!(text, "Halo");
                assert_eq!(*font_size, 12.0);
            }
            other => panic!("expected Text, got {other:?}"),
        }
        match &items[11] {
            AnnotationItem::SignatureStamp { page_index, w_norm, h_norm, png_bytes, .. } => {
                assert_eq!(*page_index, 0);
                assert_eq!(*w_norm, 0.25);
                assert_eq!(*h_norm, 0.1);
                assert_eq!(png_bytes, &[137, 80, 78, 71]);
            }
            other => panic!("expected SignatureStamp, got {other:?}"),
        }
    }
}
