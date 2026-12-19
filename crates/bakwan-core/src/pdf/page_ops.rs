use std::collections::BTreeSet;
use std::path::Path;

use lopdf::{dictionary, Document, Object, Stream};

use crate::pdf::manipulator::export_assembled_pdf;
use crate::pdf::PdfSourceData;
use crate::state::ToolkitPage;

fn read_media_box_arr(doc: &Document, page_id: lopdf::ObjectId) -> [f32; 4] {
    let mut cur = Some(page_id);
    while let Some(id) = cur {
        if let Ok(dict) = doc.get_dictionary(id) {
            if let Ok(Object::Array(arr)) = dict.get(b"MediaBox")
                && arr.len() >= 4
            {
                let to_f = |o: &Object| match o {
                    Object::Real(v) => *v as f32,
                    Object::Integer(v) => *v as f32,
                    _ => 0.0,
                };
                return [
                    to_f(&arr[0]),
                    to_f(&arr[1]),
                    to_f(&arr[2]),
                    to_f(&arr[3]),
                ];
            }
            cur = dict.get(b"Parent").ok().and_then(|o| o.as_reference().ok());
        } else {
            break;
        }
    }
    [0.0, 0.0, 595.28, 841.89]
}

/// Crops specified pages (or all pages if `page_indices` is empty) by `[left, bottom, right, top]` pt margins.
pub fn crop_pages(
    src: &PdfSourceData,
    page_indices: &[usize],
    margins_pt: [f32; 4],
    out_path: &Path,
) -> Result<(), String> {
    let mut doc = src.load_document()?;
    let pages = doc.get_pages();
    let targets: BTreeSet<usize> = if page_indices.is_empty() {
        (0..pages.len()).collect()
    } else {
        page_indices.iter().copied().collect()
    };

    if !page_indices.is_empty() && !targets.iter().any(|&i| i < pages.len()) {
        return Err("No requested page index is within the document".to_string());
    }
    let margins_pt = margins_pt.map(|m| if m.is_finite() { m.max(0.0) } else { 0.0 });

    for (idx, (_, page_id)) in pages.into_iter().enumerate() {
        if !targets.contains(&idx) {
            continue;
        }
        let mb = read_media_box_arr(&doc, page_id);
        let x0 = mb[0] + margins_pt[0];
        let y0 = mb[1] + margins_pt[1];
        let x1 = (mb[2] - margins_pt[2]).max(x0 + 16.0);
        let y1 = (mb[3] - margins_pt[3]).max(y0 + 16.0);
        let crop_arr = Object::Array(vec![
            Object::Real(x0 as f64),
            Object::Real(y0 as f64),
            Object::Real(x1 as f64),
            Object::Real(y1 as f64),
        ]);
        if let Ok(dict) = doc.get_dictionary_mut(page_id) {
            dict.set("CropBox", crop_arr);
        }
    }

    doc.save(out_path)
        .map_err(|e| format!("Failed to save cropped PDF: {e}"))?;
    Ok(())
}

/// Resizes specified pages (or all if empty) to `(width_pt, height_pt)` scaling page contents proportionally.
pub fn resize_pages(
    src: &PdfSourceData,
    page_indices: &[usize],
    width_pt: f32,
    height_pt: f32,
    out_path: &Path,
) -> Result<(), String> {
    let target_w = if width_pt.is_finite() { width_pt } else { 595.28 }.clamp(36.0, 14400.0);
    let target_h = if height_pt.is_finite() { height_pt } else { 841.89 }.clamp(36.0, 14400.0);
    let mut doc = src.load_document()?;
    let pages = doc.get_pages();
    let targets: BTreeSet<usize> = if page_indices.is_empty() {
        (0..pages.len()).collect()
    } else {
        page_indices.iter().copied().collect()
    };
    if !page_indices.is_empty() && !targets.iter().any(|&i| i < pages.len()) {
        return Err("No requested page index is within the document".to_string());
    }

    for (idx, (_, page_id)) in pages.into_iter().enumerate() {
        if !targets.contains(&idx) {
            continue;
        }
        let mb = read_media_box_arr(&doc, page_id);
        let cur_w = (mb[2] - mb[0]).abs().max(1.0);
        let cur_h = (mb[3] - mb[1]).abs().max(1.0);
        let sx = target_w / cur_w;
        let sy = target_h / cur_h;

        let prefix = format!("q {sx:.6} 0 0 {sy:.6} 0 0 cm\n");
        let suffix = b"\nQ\n";
        let prefix_id = doc.add_object(Stream::new(dictionary! {}, prefix.into_bytes()));
        let suffix_id = doc.add_object(Stream::new(dictionary! {}, suffix.to_vec()));

        let existing_contents = doc
            .get_dictionary(page_id)
            .ok()
            .and_then(|d| d.get(b"Contents").ok().cloned());
        let mut content_refs = vec![Object::Reference(prefix_id)];
        match existing_contents {
            Some(Object::Reference(r)) => content_refs.push(Object::Reference(r)),
            Some(Object::Array(arr)) => content_refs.extend(arr),
            _ => {}
        }
        content_refs.push(Object::Reference(suffix_id));

        if let Ok(dict) = doc.get_dictionary_mut(page_id) {
            dict.set(
                "MediaBox",
                Object::Array(vec![
                    Object::Real(0.0),
                    Object::Real(0.0),
                    Object::Real(target_w as f64),
                    Object::Real(target_h as f64),
                ]),
            );
            dict.remove(b"CropBox");
            dict.set("Contents", Object::Array(content_refs));
        }
    }

    doc.save(out_path)
        .map_err(|e| format!("Failed to save resized PDF: {e}"))?;
    Ok(())
}

/// Inserts a blank page at `insert_at` (0-based; clamped to `0..=page_count`).
pub fn add_blank_page(
    src: &PdfSourceData,
    insert_at: usize,
    width_pt: f32,
    height_pt: f32,
    out_path: &Path,
) -> Result<(), String> {
    let w = if width_pt.is_finite() { width_pt } else { 595.28 }.clamp(36.0, 14400.0);
    let h = if height_pt.is_finite() { height_pt } else { 841.89 }.clamp(36.0, 14400.0);
    let mut doc = src.load_document()?;
    let pages_id = doc
        .catalog()
        .and_then(|c| c.get(b"Pages"))
        .and_then(|o| o.as_reference())
        .map_err(|e| format!("Missing Pages tree: {e}"))?;

    let content_id = doc.add_object(Stream::new(dictionary! {}, Vec::new()));
    let page_id = doc.add_object(dictionary! {
        "Type" => "Page",
        "Parent" => pages_id,
        "MediaBox" => vec![0.into(), 0.into(), Object::Real(w as f64), Object::Real(h as f64)],
        "Resources" => dictionary! {},
        "Contents" => content_id,
    });

    if let Ok(pages_dict) = doc.get_dictionary_mut(pages_id) {
        let mut kids = pages_dict
            .get(b"Kids")
            .ok()
            .and_then(|o| o.as_array().ok())
            .cloned()
            .unwrap_or_default();
        let pos = insert_at.min(kids.len());
        kids.insert(pos, Object::Reference(page_id));
        let count = kids.len() as i64;
        pages_dict.set("Kids", Object::Array(kids));
        pages_dict.set("Count", Object::Integer(count));
    }

    doc.save(out_path)
        .map_err(|e| format!("Failed to save PDF with blank page: {e}"))?;
    Ok(())
}

/// Replaces page `target_idx` in `target` with `repl_idx` from `replacement`.
pub fn replace_page(
    target: &PdfSourceData,
    target_idx: usize,
    replacement: &PdfSourceData,
    repl_idx: usize,
    out_path: &Path,
) -> Result<(), String> {
    let target_doc = target.load_document()?;
    let repl_doc = replacement.load_document()?;
    let target_count = target_doc.get_pages().len();
    let repl_count = repl_doc.get_pages().len();
    if target_idx >= target_count {
        return Err("Target page index out of bounds".to_string());
    }
    if repl_idx >= repl_count {
        return Err("Replacement page index out of bounds".to_string());
    }

    let sources = vec![
        (1u64, PdfSourceData::Document(Box::new(target_doc))),
        (2u64, PdfSourceData::Document(Box::new(repl_doc))),
    ];
    let mut assembled = Vec::with_capacity(target_count);
    for idx in 0..target_count {
        if idx == target_idx {
            assembled.push(ToolkitPage {
                uid: (idx + 1) as u64,
                source_id: 2,
                source_page_index: repl_idx,
                rotation_deg: 0,
            });
        } else {
            assembled.push(ToolkitPage {
                uid: (idx + 1) as u64,
                source_id: 1,
                source_page_index: idx,
                rotation_deg: 0,
            });
        }
    }
    export_assembled_pdf(&sources, &assembled, out_path)
}

/// Updates PDF document `/Info` metadata dictionary.
pub fn update_pdf_metadata(
    src: &PdfSourceData,
    out_path: &Path,
    title: Option<&str>,
    author: Option<&str>,
    subject: Option<&str>,
    keywords: Option<&str>,
) -> Result<(), String> {
    let mut doc = src.load_document()?;
    let info_id = if let Ok(Object::Reference(id)) = doc.trailer.get(b"Info") {
        *id
    } else {
        let id = doc.add_object(dictionary! {});
        doc.trailer.set("Info", id);
        id
    };

    if let Ok(info) = doc.get_dictionary_mut(info_id) {
        let mut set_or_remove = |key: &str, val: Option<&str>| {
            if let Some(v) = val.map(str::trim).filter(|s| !s.is_empty()) {
                info.set(key, Object::string_literal(v));
            } else {
                info.remove(key.as_bytes());
            }
        };
        set_or_remove("Title", title);
        set_or_remove("Author", author);
        set_or_remove("Subject", subject);
        set_or_remove("Keywords", keywords);
    }

    doc.save(out_path)
        .map_err(|e| format!("Failed to save PDF metadata: {e}"))?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::pdf::builder::build_pdf_from_images;
    use crate::state::{ExportConfig, PageSize};
    use image::{DynamicImage, Rgb, RgbImage};

    fn sample_pdf_bytes(pages: usize) -> Vec<u8> {
        let imgs: Vec<DynamicImage> = (0..pages)
            .map(|_| DynamicImage::ImageRgb8(RgbImage::from_pixel(100, 120, Rgb([180, 90, 40]))))
            .collect();
        let cfg = ExportConfig {
            page_size: PageSize::A4,
            jpeg_quality: 80,
        };
        build_pdf_from_images(&imgs, &cfg).unwrap()
    }

    #[test]
    fn crop_resize_blank_replace_and_metadata_work() {
        let bytes = sample_pdf_bytes(2);
        let src = PdfSourceData::Bytes(bytes);
        let dir = std::env::temp_dir();

        let cropped = dir.join("bakwan_test_crop.pdf");
        crop_pages(&src, &[0], [10.0, 10.0, 10.0, 10.0], &cropped).unwrap();
        let doc = Document::load(&cropped).unwrap();
        let p0 = doc.get_pages()[&1];
        assert!(doc.get_dictionary(p0).unwrap().get(b"CropBox").is_ok());

        let resized = dir.join("bakwan_test_resize.pdf");
        resize_pages(&src, &[], 400.0, 600.0, &resized).unwrap();
        let doc_r = Document::load(&resized).unwrap();
        let p0_r = doc_r.get_pages()[&1];
        assert_eq!(read_media_box_arr(&doc_r, p0_r), [0.0, 0.0, 400.0, 600.0]);

        let blanked = dir.join("bakwan_test_blank.pdf");
        add_blank_page(&src, 1, 595.28, 841.89, &blanked).unwrap();
        assert_eq!(Document::load(&blanked).unwrap().get_pages().len(), 3);

        let repl_src = PdfSourceData::Bytes(sample_pdf_bytes(1));
        let replaced = dir.join("bakwan_test_replace.pdf");
        replace_page(&src, 1, &repl_src, 0, &replaced).unwrap();
        assert_eq!(Document::load(&replaced).unwrap().get_pages().len(), 2);

        let meta_out = dir.join("bakwan_test_meta.pdf");
        update_pdf_metadata(&src, &meta_out, Some("My Doc"), Some("Bakwan"), None, None).unwrap();
        let doc_m = Document::load(&meta_out).unwrap();
        let info_id = doc_m.trailer.get(b"Info").unwrap().as_reference().unwrap();
        let info = doc_m.get_dictionary(info_id).unwrap();
        assert!(info.get(b"Title").is_ok());

        for p in [cropped, resized, blanked, replaced, meta_out] {
            let _ = std::fs::remove_file(p);
        }
    }

    #[test]
    fn non_finite_dimensions_fall_back_to_a4() {
        let src = PdfSourceData::Bytes(sample_pdf_bytes(1));
        let dir = std::env::temp_dir();
        let r = dir.join("bakwan_nan_resize.pdf");
        resize_pages(&src, &[], f32::NAN, f32::INFINITY, &r).unwrap();
        let d = Document::load(&r).unwrap();
        let p = d.get_pages()[&1];
        let mb = read_media_box_arr(&d, p);
        assert!((mb[2] - 595.28).abs() < 0.01 && (mb[3] - 841.89).abs() < 0.01);

        let b = dir.join("bakwan_nan_blank.pdf");
        add_blank_page(&src, 0, f32::NEG_INFINITY, f32::NAN, &b).unwrap();
        let d = Document::load(&b).unwrap();
        assert_eq!(d.get_pages().len(), 2);
        let p = d.get_pages()[&1];
        let mb = read_media_box_arr(&d, p);
        assert!((mb[2] - 595.28).abs() < 0.01 && (mb[3] - 841.89).abs() < 0.01);
        for p in [r, b] {
            let _ = std::fs::remove_file(p);
        }
    }

    #[test]
    fn out_of_bounds_indices_error() {
        let src = PdfSourceData::Bytes(sample_pdf_bytes(2));
        let out = std::env::temp_dir().join("bakwan_oob.pdf");
        assert!(crop_pages(&src, &[5, 9], [1.0; 4], &out).is_err());
        assert!(resize_pages(&src, &[2], 400.0, 600.0, &out).is_err());
        assert!(crop_pages(&src, &[0], [f32::NAN, -5.0, f32::INFINITY, 1.0], &out).is_ok());
        let _ = std::fs::remove_file(out);
    }
}
