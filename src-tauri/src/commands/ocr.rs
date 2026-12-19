use std::collections::HashMap;
use std::sync::Mutex;

use bakwan_core::jobs::{CancellationToken, JobProgress};
use bakwan_core::ocr::{
    OcrEngineStatus, detect_ocr_status, run_image_ocr, run_image_ocr_detailed,
};
use image::DynamicImage;
use rayon::prelude::*;
use serde::Serialize;
use tauri::{AppHandle, Emitter, State};
use uuid::Uuid;

use crate::state::BackendState;

struct JobGuard<'a> {
    jobs: &'a Mutex<HashMap<String, CancellationToken>>,
    job_id: String,
}

impl Drop for JobGuard<'_> {
    fn drop(&mut self) {
        if let Ok(mut map) = self.jobs.lock() {
            map.remove(&self.job_id);
        }
    }
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct OcrPageResultDto {
    pub page_index: usize,
    pub engine_used: String,
    pub text: String,
}

#[tauri::command]
pub fn ocr_status(state: State<'_, BackendState>) -> OcrEngineStatus {
    detect_ocr_status(state.pdfium.is_available())
}

#[tauri::command]
pub async fn ocr_extract_pdf_batch(
    source_id: u64,
    page_indices: Vec<usize>,
    mode: String,
    lang: Option<String>,
    app_handle: AppHandle,
    state: State<'_, BackendState>,
) -> Result<Vec<OcrPageResultDto>, String> {
    let path = {
        let app = state.app.lock().map_err(|_| "State lock failed".to_string())?;
        app.toolkit
            .sources
            .iter()
            .find(|s| s.id == source_id)
            .map(|s| s.path.clone())
            .ok_or_else(|| "Sumber PDF tidak ditemukan".to_string())?
    };

    let job_id = Uuid::new_v4().to_string();
    let token = CancellationToken::new();
    {
        let mut jobs = state.jobs.lock().map_err(|_| "Job lock failed".to_string())?;
        jobs.insert(job_id.clone(), token.clone());
    }
    let _guard = JobGuard {
        jobs: &state.jobs,
        job_id: job_id.clone(),
    };

    let total = page_indices.len();
    let ocr_lang = lang.unwrap_or_else(|| "eng".to_string());
    let mut results = Vec::with_capacity(total);
    let pdfium = state.pdfium.clone();
    let chunk_size = rayon::current_num_threads().clamp(2, 4);
    let mut done = 0usize;

    for chunk in page_indices.chunks(chunk_size) {
        if token.is_cancelled() {
            let _ = app_handle.emit(
                "bakwan://job-progress",
                JobProgress {
                    job_id: job_id.clone(),
                    stage: "ocr".to_string(),
                    current: total,
                    total,
                    message: "Proses OCR dibatalkan".to_string(),
                },
            );
            return Err("Proses OCR dibatalkan".to_string());
        }

        let _ = app_handle.emit(
            "bakwan://job-progress",
            JobProgress {
                job_id: job_id.clone(),
                stage: "ocr".to_string(),
                current: (done + 1).min(total),
                total,
                message: format!("Memproses teks halaman ({}/{total})", (done + 1).min(total)),
            },
        );

        let chunk_vec = chunk.to_vec();
        let pdfium_c = pdfium.clone();
        let path_c = path.clone();
        let mode_c = mode.clone();
        let lang_c = ocr_lang.clone();

        let chunk_out = tokio::task::spawn_blocking(move || {
            let mut staged = Vec::with_capacity(chunk_vec.len());
            for page_index in chunk_vec {
                let text = if mode_c == "auto" || mode_c == "pdfium" {
                    pdfium_c
                        .extract_page_text(path_c.clone(), page_index)
                        .map_err(|e| e.public_message())?
                } else {
                    String::new()
                };

                if mode_c == "tesseract"
                    || mode_c == "windows_ocr"
                    || (mode_c == "auto" && text.trim().is_empty())
                {
                    let rendered = pdfium_c
                        .render_page(source_id, path_c.clone(), page_index, 2000)
                        .ok_or_else(|| "Gagal merender halaman untuk OCR".to_string())?;
                    staged.push((page_index, None, Some(DynamicImage::ImageRgba8(rendered))));
                } else {
                    staged.push((page_index, Some(text), None));
                }
            }

            staged
                .into_par_iter()
                .map(|(page_index, pdf_text, img_opt)| {
                    if let Some(img) = img_opt {
                        let (ocr_text, used) =
                            run_image_ocr(&img, &lang_c, &mode_c).map_err(|e| e.public_message())?;
                        Ok::<_, String>(OcrPageResultDto {
                            page_index,
                            engine_used: used.to_string(),
                            text: ocr_text,
                        })
                    } else {
                        Ok(OcrPageResultDto {
                            page_index,
                            engine_used: "pdfium".to_string(),
                            text: pdf_text.unwrap_or_default(),
                        })
                    }
                })
                .collect::<Result<Vec<_>, _>>()
        })
        .await
        .map_err(|e| format!("OCR task gagal: {e}"))??;

        done += chunk_out.len();
        results.extend(chunk_out);

        let _ = app_handle.emit(
            "bakwan://job-progress",
            JobProgress {
                job_id: job_id.clone(),
                stage: "ocr".to_string(),
                current: done.min(total),
                total,
                message: if done >= total {
                    format!("Ekstraksi OCR selesai ({total}/{total})")
                } else {
                    format!("Memproses teks halaman ({done}/{total})")
                },
            },
        );
    }

    Ok(results)
}

#[tauri::command]
pub fn cancel_job(job_id: String, state: State<'_, BackendState>) -> Result<bool, String> {
    let jobs = state.jobs.lock().map_err(|_| "Job lock failed".to_string())?;
    if let Some(token) = jobs.get(&job_id) {
        token.cancel();
        return Ok(true);
    }
    Ok(false)
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct OcrDetailedDto {
    pub page_index: usize,
    pub engine_used: String,
    pub text: String,
    pub confidence: Option<f32>,
    pub tables: Vec<Vec<Vec<String>>>,
    pub detected_lang: String,
}

#[tauri::command]
pub async fn ocr_extract_detailed(
    source_id: u64,
    page_index: usize,
    mode: String,
    lang: Option<String>,
    extract_tables: bool,
    state: State<'_, BackendState>,
) -> Result<OcrDetailedDto, String> {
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
    if mode == "auto" || mode == "pdfium" {
        let pdfium_c = pdfium.clone();
        let path_c = path.clone();
        let text = tokio::task::spawn_blocking(move || pdfium_c.extract_page_text(path_c, page_index))
            .await
            .map_err(|e| format!("OCR task gagal: {e}"))?
            .map_err(|e| e.public_message())?;
        if !text.trim().is_empty() || mode == "pdfium" {
            let detected_lang = bakwan_core::ocr::detect_ocr_language_hint(&text).to_string();
            return Ok(OcrDetailedDto {
                page_index,
                engine_used: "pdfium".to_string(),
                text,
                confidence: None,
                tables: Vec::new(),
                detected_lang,
            });
        }
    }

    let rendered = tokio::task::spawn_blocking(move || pdfium.render_page(source_id, path, page_index, 2000))
        .await
        .map_err(|e| format!("Render task gagal: {e}"))?
        .ok_or_else(|| "Gagal merender halaman untuk OCR".to_string())?;
    let ocr_lang = lang.unwrap_or_else(|| "eng".to_string());
    let mode_clone = mode.clone();

    let (detail, engine_used) = tokio::task::spawn_blocking(move || {
        let dyn_img = DynamicImage::ImageRgba8(rendered);
        run_image_ocr_detailed(&dyn_img, &ocr_lang, &mode_clone, extract_tables)
            .map_err(|e| e.public_message())
    })
    .await
    .map_err(|e| format!("OCR task gagal: {e}"))??;
    let detected_lang = bakwan_core::ocr::detect_ocr_language_hint(&detail.text).to_string();

    Ok(OcrDetailedDto {
        page_index,
        engine_used: engine_used.to_string(),
        text: detail.text,
        confidence: detail.confidence,
        tables: detail.tables,
        detected_lang,
    })
}

#[tauri::command]
pub async fn ocr_export_docx(pages_text: Vec<String>, out_path: String) -> Result<String, String> {
    let out = crate::security::validate_output_path(&out_path, &["docx"])
        .map_err(|e| e.public_message())?;
    let out_s = out.to_string_lossy().to_string();
    tokio::task::spawn_blocking(move || bakwan_core::pdf::export_text_to_docx(&pages_text, &out))
        .await
        .map_err(|e| format!("Export DOCX gagal: {e}"))??;
    Ok(out_s)
}

#[tauri::command]
pub async fn ocr_export_searchable_pdf(
    source_id: u64,
    pages_text: Vec<String>,
    out_path: String,
    state: State<'_, BackendState>,
) -> Result<String, String> {
    let out = crate::security::validate_output_path(&out_path, &["pdf"])
        .map_err(|e| e.public_message())?;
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
        bakwan_core::ocr::export_searchable_pdf(&path, &out, &pages_text)
            .map_err(|e| e.public_message())
    })
    .await
    .map_err(|e| format!("Export Searchable PDF gagal: {e}"))??;
    Ok(out_s)
}
