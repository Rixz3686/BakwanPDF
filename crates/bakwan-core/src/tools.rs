use std::collections::HashMap;
use std::io::Read;
use std::path::{Path, PathBuf};

use image::imageops;
use image::{DynamicImage, Rgba, RgbaImage};
use lopdf::Document;
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};

use crate::pdf::manipulator::export_assembled_pdf;
use crate::pdf::page_ops::add_blank_page;
use crate::pdf::renderer::PdfiumWorker;
use crate::pdf::PdfSourceData;
use crate::state::ToolkitPage;

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct DocumentClassification {
    pub category: String,
    pub suggested_filename: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct DuplicateGroup {
    pub sha256: String,
    pub paths: Vec<String>,
    pub size_bytes: u64,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PdfCompareResult {
    pub page_index: usize,
    pub text_diff: Vec<String>,
    pub pixel_diff_percent: f32,
    pub diff_png_bytes: Vec<u8>,
}

/// Decodes QR codes found in an image using `rqrr`.
pub fn scan_qr_codes(img: &DynamicImage) -> Vec<String> {
    let gray = img.to_luma8();
    let mut prepared = rqrr::PreparedImage::prepare(gray);
    let grids = prepared.detect_grids();
    let mut out = Vec::new();
    for grid in grids {
        if let Ok((_meta, content)) = grid.decode() {
            out.push(content);
        }
    }
    out
}

/// Classifies document text into a category and suggests a clean filename.
pub fn classify_and_suggest_name(text: &str) -> DocumentClassification {
    let lower = text.to_ascii_lowercase();
    let category = if lower.contains("invoice") || lower.contains("faktur") || lower.contains("tagihan") {
        "Invoice"
    } else if lower.contains("receipt") || lower.contains("kwitansi") || lower.contains("struk") {
        "Receipt"
    } else if lower.contains("nik") || lower.contains("kartu tanda penduduk") || lower.contains("passport") {
        "Identity"
    } else if lower.contains("agreement") || lower.contains("kontrak") || lower.contains("perjanjian") {
        "Contract"
    } else if lower.contains("universitas") || lower.contains("ujian") || lower.contains("skripsi") {
        "Academic"
    } else {
        "Document"
    };

    let first_words: String = text
        .lines()
        .map(str::trim)
        .find(|l| l.len() >= 4)
        .unwrap_or(category)
        .chars()
        .filter(|c| c.is_ascii_alphanumeric() || *c == ' ' || *c == '-' || *c == '_')
        .take(36)
        .collect::<String>()
        .trim()
        .replace(' ', "_");

    let base = if first_words.is_empty() {
        category.to_string()
    } else {
        format!("{category}_{first_words}")
    };

    DocumentClassification {
        category: category.to_string(),
        suggested_filename: format!("{base}.pdf"),
    }
}

/// Computes SHA-256 hashes of files and returns groups with 2+ identical files.
pub fn find_duplicates(paths: &[PathBuf]) -> Vec<DuplicateGroup> {
    let mut by_hash: HashMap<String, (u64, Vec<String>)> = HashMap::new();
    for path in paths {
        let Ok(mut file) = std::fs::File::open(path) else {
            continue;
        };
        let size = file.metadata().map(|m| m.len()).unwrap_or(0);
        let mut hasher = Sha256::new();
        let mut buf = [0u8; 8192];
        let mut ok = true;
        loop {
            match file.read(&mut buf) {
                Ok(0) => break,
                Ok(n) => hasher.update(&buf[..n]),
                Err(_) => {
                    ok = false;
                    break;
                }
            }
        }
        if !ok {
            continue;
        }
        let hex = format!("{:x}", hasher.finalize());
        by_hash
            .entry(hex)
            .or_insert_with(|| (size, Vec::new()))
            .1
            .push(path.to_string_lossy().to_string());
    }

    by_hash
        .into_iter()
        .filter(|(_, (_, list))| list.len() >= 2)
        .map(|(sha256, (size_bytes, paths))| DuplicateGroup {
            sha256,
            paths,
            size_bytes,
        })
        .collect()
}

/// Builds an N-up contact sheet PNG from image paths.
pub fn generate_contact_sheet(
    image_paths: &[PathBuf],
    cols: u32,
    rows: u32,
    out_path: &Path,
) -> Result<PathBuf, String> {
    if image_paths.is_empty() {
        return Err("No images provided for contact sheet".to_string());
    }
    let cols = cols.clamp(1, 8);
    let rows = rows.clamp(1, 10);
    let cell_w = 320u32;
    let cell_h = 420u32;
    let pad = 20u32;
    let canvas_w = cols * cell_w + (cols + 1) * pad;
    let canvas_h = rows * cell_h + (rows + 1) * pad;
    let mut canvas = RgbaImage::from_pixel(canvas_w, canvas_h, Rgba([248, 250, 252, 255]));

    for (idx, path) in image_paths.iter().take((cols * rows) as usize).enumerate() {
        let Ok(img) = image::open(path) else {
            continue;
        };
        let thumb = img
            .resize(cell_w, cell_h, imageops::FilterType::Triangle)
            .to_rgba8();
        let c = (idx as u32) % cols;
        let r = (idx as u32) / cols;
        let x = pad + c * (cell_w + pad) + (cell_w - thumb.width()) / 2;
        let y = pad + r * (cell_h + pad) + (cell_h - thumb.height()) / 2;
        imageops::overlay(&mut canvas, &thumb, x as i64, y as i64);
    }

    DynamicImage::ImageRgba8(canvas)
        .save(out_path)
        .map_err(|e| format!("Failed to save contact sheet: {e}"))?;
    Ok(out_path.to_path_buf())
}

/// Compares a page between two PDFs visually and by extracted text.
pub fn compare_pdfs(
    pdfium: &PdfiumWorker,
    path_a: &Path,
    path_b: &Path,
    page_index: usize,
    max_dim: u32,
) -> Result<PdfCompareResult, String> {
    let img_a = pdfium
        .render_page(0, path_a.to_path_buf(), page_index, max_dim.clamp(200, 1200))
        .ok_or_else(|| "Failed to render page from PDF A".to_string())?;
    let img_b = pdfium
        .render_page(0, path_b.to_path_buf(), page_index, max_dim.clamp(200, 1200))
        .ok_or_else(|| "Failed to render page from PDF B".to_string())?;

    let w = img_a.width().max(img_b.width());
    let h = img_a.height().max(img_b.height());
    let mut diff_img = RgbaImage::from_pixel(w, h, Rgba([255, 255, 255, 255]));
    let mut diff_pixels = 0u64;
    let total_pixels = (w as u64 * h as u64).max(1);

    for y in 0..h {
        for x in 0..w {
            let pa = if x < img_a.width() && y < img_a.height() {
                *img_a.get_pixel(x, y)
            } else {
                Rgba([255, 255, 255, 255])
            };
            let pb = if x < img_b.width() && y < img_b.height() {
                *img_b.get_pixel(x, y)
            } else {
                Rgba([255, 255, 255, 255])
            };
            let delta = (pa[0] as i32 - pb[0] as i32).abs()
                + (pa[1] as i32 - pb[1] as i32).abs()
                + (pa[2] as i32 - pb[2] as i32).abs();
            if delta > 30 {
                diff_pixels += 1;
                diff_img.put_pixel(x, y, Rgba([239, 68, 68, 255]));
            } else {
                diff_img.put_pixel(x, y, Rgba([pa[0], pa[1], pa[2], 140]));
            }
        }
    }

    let mut png_bytes = Vec::new();
    DynamicImage::ImageRgba8(diff_img)
        .write_to(&mut std::io::Cursor::new(&mut png_bytes), image::ImageFormat::Png)
        .map_err(|e| format!("Failed to encode diff PNG: {e}"))?;

    let txt_a = pdfium
        .extract_page_text(path_a.to_path_buf(), page_index)
        .unwrap_or_default();
    let txt_b = pdfium
        .extract_page_text(path_b.to_path_buf(), page_index)
        .unwrap_or_default();

    let lines_a: Vec<&str> = txt_a.lines().collect();
    let lines_b: Vec<&str> = txt_b.lines().collect();
    let mut text_diff = Vec::new();
    let max_lines = lines_a.len().max(lines_b.len());
    for i in 0..max_lines {
        let la = lines_a.get(i).copied().unwrap_or("");
        let lb = lines_b.get(i).copied().unwrap_or("");
        if la != lb {
            if !la.is_empty() {
                text_diff.push(format!("- L{}: {la}", i + 1));
            }
            if !lb.is_empty() {
                text_diff.push(format!("+ L{}: {lb}", i + 1));
            }
        }
    }

    Ok(PdfCompareResult {
        page_index,
        text_diff,
        pixel_diff_percent: (diff_pixels as f32 / total_pixels as f32) * 100.0,
        diff_png_bytes: png_bytes,
    })
}

/// Reorders pages into saddle-stitch booklet imposition order (padding to a multiple of 4).
pub fn impose_booklet(pdf_path: &Path, out_path: &Path) -> Result<PathBuf, String> {
    let doc = Document::load(pdf_path).map_err(|e| format!("Failed to load PDF: {e}"))?;
    let mut count = doc.get_pages().len();
    if count == 0 {
        return Err("PDF has no pages".to_string());
    }

    static BOOKLET_TMP_SEQ: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);
    let seq = BOOKLET_TMP_SEQ.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
    let padded = count.div_ceil(4) * 4;
    let tmp_padded = std::env::temp_dir().join(format!(
        "bakwan_booklet_pad_{}_{}.pdf",
        std::process::id(),
        seq
    ));
    let working_path = if padded > count {
        let mut cur_src = PdfSourceData::Document(Box::new(doc));
        while count < padded {
            if let Err(e) = add_blank_page(&cur_src, count, 595.28, 841.89, &tmp_padded) {
                let _ = std::fs::remove_file(&tmp_padded);
                return Err(e);
            }
            cur_src = PdfSourceData::Path(tmp_padded.clone());
            count += 1;
        }
        tmp_padded.clone()
    } else {
        pdf_path.to_path_buf()
    };

    let mut order = Vec::with_capacity(padded);
    let mut left = 0usize;
    let mut right = padded - 1;
    let mut front = true;
    while left < right {
        if front {
            order.push(right);
            order.push(left);
        } else {
            order.push(left + 1);
            order.push(right - 1);
            left += 2;
            right -= 2;
            front = true;
            continue;
        }
        front = false;
    }

    let assembled: Vec<ToolkitPage> = order
        .into_iter()
        .enumerate()
        .map(|(uid, idx)| ToolkitPage {
            uid: (uid + 1) as u64,
            source_id: 1,
            source_page_index: idx,
            rotation_deg: 0,
        })
        .collect();

    let res = export_assembled_pdf(&[(1, PdfSourceData::Path(working_path))], &assembled, out_path);
    let _ = std::fs::remove_file(&tmp_padded);
    res?;
    Ok(out_path.to_path_buf())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::pdf::builder::build_pdf_from_images;
    use crate::state::{ExportConfig, PageSize};
    use image::RgbImage;

    #[test]
    fn classify_and_duplicates_work() {
        let c = classify_and_suggest_name("INVOICE #1024\nTotal Rp 500.000");
        assert_eq!(c.category, "Invoice");
        assert!(c.suggested_filename.ends_with(".pdf"));

        let dir = std::env::temp_dir();
        let f1 = dir.join("bakwan_dup_1.bin");
        let f2 = dir.join("bakwan_dup_2.bin");
        std::fs::write(&f1, b"same-content-123").unwrap();
        std::fs::write(&f2, b"same-content-123").unwrap();
        let dups = find_duplicates(&[f1.clone(), f2.clone()]);
        assert_eq!(dups.len(), 1);
        assert_eq!(dups[0].paths.len(), 2);
        let _ = std::fs::remove_file(f1);
        let _ = std::fs::remove_file(f2);
    }

    #[test]
    fn booklet_imposition_pads_to_multiple_of_four() {
        let imgs: Vec<DynamicImage> = (0..3)
            .map(|_| DynamicImage::ImageRgb8(RgbImage::from_pixel(60, 80, image::Rgb([100, 100, 100]))))
            .collect();
        let bytes = build_pdf_from_images(
            &imgs,
            &ExportConfig {
                page_size: PageSize::A4,
                jpeg_quality: 80,
            },
        )
        .unwrap();
        let dir = std::env::temp_dir();
        let inp = dir.join("bakwan_bk_in.pdf");
        let out = dir.join("bakwan_bk_out.pdf");
        std::fs::write(&inp, bytes).unwrap();

        impose_booklet(&inp, &out).unwrap();
        let doc = Document::load(&out).unwrap();
        assert_eq!(doc.get_pages().len(), 4);

        let _ = std::fs::remove_file(inp);
        let _ = std::fs::remove_file(out);
    }

    #[test]
    fn booklet_single_page_and_concurrent_calls() {
        let bytes = build_pdf_from_images(
            &[DynamicImage::ImageRgb8(RgbImage::from_pixel(60, 80, image::Rgb([9, 9, 9])))],
            &ExportConfig {
                page_size: PageSize::A4,
                jpeg_quality: 80,
            },
        )
        .unwrap();
        let dir = std::env::temp_dir();
        let inp = dir.join("bakwan_bk1_in.pdf");
        std::fs::write(&inp, bytes).unwrap();
        let handles: Vec<_> = (0..2)
            .map(|i| {
                let inp = inp.clone();
                let out = dir.join(format!("bakwan_bk1_out_{i}.pdf"));
                std::thread::spawn(move || {
                    impose_booklet(&inp, &out).unwrap();
                    let n = Document::load(&out).unwrap().get_pages().len();
                    let _ = std::fs::remove_file(out);
                    n
                })
            })
            .collect();
        for h in handles {
            assert_eq!(h.join().unwrap(), 4);
        }
        let _ = std::fs::remove_file(inp);
    }
    #[test]
    fn compare_pdfs_distinguishes_two_different_files_with_source_id_zero() {
        let manifest_dll =
            std::path::PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../libs/pdfium.dll");
        if !manifest_dll.exists() {
            return;
        }
        let cfg = ExportConfig {
            page_size: PageSize::A4,
            jpeg_quality: 85,
        };
        let red = DynamicImage::ImageRgb8(RgbImage::from_pixel(120, 120, image::Rgb([255, 0, 0])));
        let blue = DynamicImage::ImageRgb8(RgbImage::from_pixel(120, 120, image::Rgb([0, 0, 255])));
        let dir = std::env::temp_dir();
        let pdf_a = dir.join("bakwan_cmp_a.pdf");
        let pdf_b = dir.join("bakwan_cmp_b.pdf");
        std::fs::write(&pdf_a, build_pdf_from_images(&[red], &cfg).unwrap()).unwrap();
        std::fs::write(&pdf_b, build_pdf_from_images(&[blue], &cfg).unwrap()).unwrap();

        let pdfium = crate::pdf::renderer::shared_test_pdfium();
        let res = compare_pdfs(pdfium, &pdf_a, &pdf_b, 0, 400).unwrap();
        assert!(
            res.pixel_diff_percent > 50.0,
            "expected >50% diff between red and blue PDFs, got {}%",
            res.pixel_diff_percent
        );

        let _ = std::fs::remove_file(pdf_a);
        let _ = std::fs::remove_file(pdf_b);
    }
}
