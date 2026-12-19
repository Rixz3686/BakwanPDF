use std::path::PathBuf;

use bakwan_core::jobs::{CancellationToken, JobProgress};
use bakwan_core::pdf::{
    apply_watermark, compress_pdf, export_pdf_to_docx, export_pdf_to_images, export_pdf_to_text,
    CompressOptions, CompressPreset, ImageExportFormat, WatermarkConfig,
};
use bakwan_core::state::EnhanceParams;
use bakwan_core::vision::enhance_image;
use rayon::prelude::*;
use serde::{Deserialize, Serialize};
use tauri::{AppHandle, Emitter, State};
use uuid::Uuid;

use crate::security::{validate_input_file, validate_output_dir, MAX_INPUT_FILE_BYTES};
use crate::state::BackendState;

#[derive(Debug, Clone, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct BatchTaskInput {
    pub operation: String,
    pub paths: Vec<String>,
    pub out_dir: String,
    pub param_text: Option<String>,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct BatchItemResult {
    pub input_path: String,
    pub output_path: Option<String>,
    pub ok: bool,
    pub error: Option<String>,
}

struct JobGuard<'a> {
    jobs: &'a std::sync::Mutex<std::collections::HashMap<String, CancellationToken>>,
    job_id: String,
}

impl Drop for JobGuard<'_> {
    fn drop(&mut self) {
        if let Ok(mut jobs) = self.jobs.lock() {
            jobs.remove(&self.job_id);
        }
    }
}

#[tauri::command]
pub async fn batch_run(
    input: BatchTaskInput,
    app_handle: AppHandle,
    state: State<'_, BackendState>,
) -> Result<Vec<BatchItemResult>, String> {
    let out_dir = validate_output_dir(&input.out_dir).map_err(|e| e.public_message())?;
    let job_id = Uuid::new_v4().to_string();
    let token = CancellationToken::new();
    {
        let mut jobs = state.jobs.lock().map_err(|_| "Job lock failed".to_string())?;
        jobs.insert(job_id.clone(), token.clone());
    }
    let _job_guard = JobGuard {
        jobs: &state.jobs,
        job_id: job_id.clone(),
    };

    let total = input.paths.len();
    let pdfium = state.pdfium.clone();
    let op_name = input.operation.clone();
    let param_shared = input.param_text.clone().unwrap_or_default();
    let allowed: &'static [&'static str] = if op_name == "enhance" {
        &["jpg", "jpeg", "png", "webp"]
    } else {
        &["pdf"]
    };

    let (chunk_size, ocr_lang) = state
        .store
        .lock()
        .map(|s| {
            (
                s.settings.max_concurrency.clamp(1, 8),
                s.settings.ocr_lang.clone(),
            )
        })
        .unwrap_or_else(|_| (rayon::current_num_threads().clamp(2, 4), "eng".to_string()));
    let mut results = Vec::with_capacity(total);
    let mut processed = 0usize;

    for chunk in input.paths.chunks(chunk_size) {
        if token.is_cancelled() {
            let _ = app_handle.emit(
                "bakwan://job-progress",
                JobProgress {
                    job_id: job_id.clone(),
                    stage: format!("batch:{op_name}"),
                    current: total,
                    total,
                    message: "Batch processing dibatalkan".to_string(),
                },
            );
            if let Ok(mut jobs) = state.jobs.lock() {
                jobs.remove(&job_id);
            }
            return Err("Batch processing dibatalkan".to_string());
        }

        let indexed_chunk: Vec<(usize, String)> = chunk
            .iter()
            .enumerate()
            .map(|(offset, p)| (processed + offset, p.clone()))
            .collect();
        let _ = app_handle.emit(
            "bakwan://job-progress",
            JobProgress {
                job_id: job_id.clone(),
                stage: format!("batch:{op_name}"),
                current: (processed + 1).min(total),
                total,
                message: format!("Batch {op_name} ({}/{total})", (processed + 1).min(total)),
            },
        );

        let out_dir_c = out_dir.clone();
        let op_c = op_name.clone();
        let param_c = param_shared.clone();
        let pdfium_c = pdfium.clone();
        let ocr_lang_c = ocr_lang.clone();

        let chunk_results = tokio::task::spawn_blocking(move || {
            indexed_chunk
                .into_par_iter()
                .map(|(idx, raw_path)| {
                    let valid = match validate_input_file(&raw_path, allowed, MAX_INPUT_FILE_BYTES) {
                        Ok(p) => p,
                        Err(e) => {
                            return BatchItemResult {
                                input_path: raw_path,
                                output_path: None,
                                ok: false,
                                error: Some(e.public_message()),
                            };
                        }
                    };

                    let stem = valid
                        .file_stem()
                        .and_then(|s| s.to_str())
                        .unwrap_or("doc")
                        .to_string();

                    let item_res: Result<PathBuf, String> = (|| match op_c.as_str() {
                        "compress" => {
                            let out = out_dir_c.join(format!("{stem}_compressed.pdf"));
                            compress_pdf(
                                &valid,
                                &out,
                                CompressOptions {
                                    preset: CompressPreset::Ebook,
                                    ..Default::default()
                                },
                            )?;
                            Ok(out)
                        }
                        "convert_images" => {
                            let imgs = export_pdf_to_images(
                                &pdfium_c,
                                &valid,
                                &out_dir_c,
                                ImageExportFormat::Png,
                                150,
                                None,
                            )?;
                            Ok(imgs.into_iter().next().unwrap_or_else(|| out_dir_c.clone()))
                        }
                        "convert_txt" => {
                            let out = out_dir_c.join(format!("{stem}.txt"));
                            export_pdf_to_text(&pdfium_c, &valid, &out)
                        }
                        "convert_docx" => {
                            let out = out_dir_c.join(format!("{stem}.docx"));
                            export_pdf_to_docx(&pdfium_c, &valid, &out)
                        }
                        "watermark" => {
                            let out = out_dir_c.join(format!("{stem}_watermarked.pdf"));
                            let wm_text = if param_c.trim().is_empty() {
                                "CONFIDENTIAL".to_string()
                            } else {
                                param_c.clone()
                            };
                            apply_watermark(
                                &valid,
                                &out,
                                &WatermarkConfig {
                                    text: wm_text,
                                    opacity: 0.3,
                                    angle_deg: 45.0,
                                    font_size: 48.0,
                                    color_rgb: [0.8, 0.1, 0.1],
                                    pages: None,
                                },
                            )?;
                            Ok(out)
                        }
                        "rename" => {
                            let safe_prefix: String = param_c
                                .trim()
                                .chars()
                                .filter(|c| c.is_ascii_alphanumeric() || *c == '_' || *c == '-')
                                .take(48)
                                .collect();
                            let prefix = if safe_prefix.is_empty() {
                                "bakwan"
                            } else {
                                safe_prefix.as_str()
                            };
                            let out = out_dir_c.join(format!("{prefix}_{:03}_{stem}.pdf", idx + 1));
                            std::fs::copy(&valid, &out).map_err(|e| format!("Copy failed: {e}"))?;
                            Ok(out)
                        }
                        "enhance" => {
                            let img = image::open(&valid).map_err(|e| format!("Open image failed: {e}"))?;
                            let enhanced = enhance_image(&img, &EnhanceParams::default());
                            let out = out_dir_c.join(format!("{stem}_enhanced.png"));
                            enhanced
                                .save(&out)
                                .map_err(|e| format!("Save enhanced failed: {e}"))?;
                            Ok(out)
                        }
                        "ocr" => {
                            let meta = pdfium_c
                                .get_metadata(valid.clone())
                                .map_err(|e| e.public_message())?;
                            let mut sections = Vec::with_capacity(meta.page_count);
                            let mut ocr_errors = 0usize;
                            let mut ocr_attempts = 0usize;
                            for i in 0..meta.page_count {
                                let mut txt = pdfium_c
                                    .extract_page_text(valid.clone(), i)
                                    .unwrap_or_default();
                                if txt.trim().is_empty() {
                                    ocr_attempts += 1;
                                    if let Some(rgba) =
                                        pdfium_c.render_page(0, valid.clone(), i, 2000)
                                    {
                                        match bakwan_core::ocr::run_image_ocr(
                                            &image::DynamicImage::ImageRgba8(rgba),
                                            &ocr_lang_c,
                                            "auto",
                                        ) {
                                            Ok((ocr_txt, _)) => txt = ocr_txt,
                                            Err(_) => ocr_errors += 1,
                                        }
                                    } else {
                                        ocr_errors += 1;
                                    }
                                }
                                sections.push(format!("--- Page {} ---\n{}", i + 1, txt.trim()));
                            }
                            if ocr_attempts > 0 && ocr_errors == ocr_attempts && meta.page_count > 0 {
                                return Err("OCR gambar gagal pada semua halaman".to_string());
                            }
                            let out = out_dir_c.join(format!("{stem}_ocr.txt"));
                            std::fs::write(&out, sections.join("\n\n"))
                                .map_err(|e| format!("Failed to write OCR TXT: {e}"))?;
                            Ok(out)
                        }
                        _ => Err("Operasi batch tidak dikenal".to_string()),
                    })();

                    match item_res {
                        Ok(out_p) => BatchItemResult {
                            input_path: raw_path,
                            output_path: Some(out_p.to_string_lossy().to_string()),
                            ok: true,
                            error: None,
                        },
                        Err(err) => BatchItemResult {
                            input_path: raw_path,
                            output_path: None,
                            ok: false,
                            error: Some(err),
                        },
                    }
                })
                .collect::<Vec<_>>()
        })
        .await
        .map_err(|e| format!("Batch task gagal: {e}"))?;

        processed += chunk_results.len();
        results.extend(chunk_results);

        let _ = app_handle.emit(
            "bakwan://job-progress",
            JobProgress {
                job_id: job_id.clone(),
                stage: format!("batch:{op_name}"),
                current: processed.min(total),
                total,
                message: if processed >= total {
                    format!("Batch {op_name} selesai ({total}/{total})")
                } else {
                    format!("Batch {op_name} ({processed}/{total})")
                },
            },
        );
    }

    if let Ok(mut store) = state.store.lock() {
        let ok_count = results.iter().filter(|r| r.ok).count();
        store.push_history(
            "batch",
            &format!("Batch {}", input.operation),
            if ok_count == results.len() {
                "success"
            } else {
                "partial"
            },
            None,
            Some(format!("{ok_count}/{} berhasil", results.len())),
        );
    }

    Ok(results)
}
