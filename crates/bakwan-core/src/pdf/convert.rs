use std::io::Write;
use std::path::{Path, PathBuf};

use image::codecs::jpeg::JpegEncoder;
use image::DynamicImage;
use rayon::prelude::*;
use serde::{Deserialize, Serialize};
use zip::write::SimpleFileOptions;
use zip::ZipWriter;

use crate::pdf::renderer::PdfiumWorker;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum ImageExportFormat {
    Jpg,
    Png,
    Tiff,
}

/// Renders selected (or all) PDF pages to JPG, PNG, or TIFF at the specified DPI.
pub fn export_pdf_to_images(
    pdfium: &PdfiumWorker,
    pdf_path: &Path,
    out_dir: &Path,
    format: ImageExportFormat,
    dpi: u32,
    pages: Option<Vec<usize>>,
) -> Result<Vec<PathBuf>, String> {
    let meta = pdfium
        .get_metadata(pdf_path.to_path_buf())
        .map_err(|e| e.public_message())?;
    let total = meta.page_count;
    if total == 0 {
        return Err("PDF has no pages".to_string());
    }
    let indices: Vec<usize> = match pages {
        Some(list) if !list.is_empty() => list.into_iter().filter(|&i| i < total).collect(),
        _ => (0..total).collect(),
    };
    if indices.is_empty() {
        return Err("No valid page indices selected".to_string());
    }

    let clamped_dpi = dpi.clamp(72, 600);
    // Approximate longest edge in pixels for standard A4/Letter page at `dpi`
    let max_dim = ((meta.page_width_pt.max(meta.page_height_pt) / 72.0) * clamped_dpi as f32)
        .round()
        .clamp(256.0, 5000.0) as u32;

    let stem = pdf_path
        .file_stem()
        .and_then(|s| s.to_str())
        .unwrap_or("page");
    let ext = match format {
        ImageExportFormat::Jpg => "jpg",
        ImageExportFormat::Png => "png",
        ImageExportFormat::Tiff => "tiff",
    };

    let mut written = Vec::with_capacity(indices.len());
    for chunk in indices.chunks(4) {
        let mut rendered_chunk = Vec::with_capacity(chunk.len());
        for &page_idx in chunk {
            let rgba = pdfium
                .render_page(0, pdf_path.to_path_buf(), page_idx, max_dim)
                .ok_or_else(|| format!("Failed to render page {}", page_idx + 1))?;
            rendered_chunk.push((page_idx, DynamicImage::ImageRgba8(rgba)));
        }

        let chunk_paths = rendered_chunk
            .into_par_iter()
            .map(|(page_idx, dyn_img)| {
                let out_path = out_dir.join(format!("{stem}_p{:03}.{ext}", page_idx + 1));
                match format {
                    ImageExportFormat::Jpg => {
                        let rgb = dyn_img.to_rgb8();
                        let mut file = std::fs::File::create(&out_path)
                            .map_err(|e| format!("Failed to create image file: {e}"))?;
                        let enc = JpegEncoder::new_with_quality(&mut file, 90);
                        rgb.write_with_encoder(enc)
                            .map_err(|e| format!("JPEG write failed: {e}"))?;
                    }
                    ImageExportFormat::Png => {
                        dyn_img
                            .save_with_format(&out_path, image::ImageFormat::Png)
                            .map_err(|e| format!("PNG write failed: {e}"))?;
                    }
                    ImageExportFormat::Tiff => {
                        dyn_img
                            .save_with_format(&out_path, image::ImageFormat::Tiff)
                            .map_err(|e| format!("TIFF write failed: {e}"))?;
                    }
                }
                Ok::<_, String>(out_path)
            })
            .collect::<Result<Vec<_>, _>>()?;
        written.extend(chunk_paths);
    }

    Ok(written)
}

/// Extracts all PDF pages' text into a UTF-8 `.txt` file.
pub fn export_pdf_to_text(
    pdfium: &PdfiumWorker,
    pdf_path: &Path,
    out_path: &Path,
) -> Result<PathBuf, String> {
    let meta = pdfium
        .get_metadata(pdf_path.to_path_buf())
        .map_err(|e| e.public_message())?;
    let mut sections = Vec::with_capacity(meta.page_count);
    for i in 0..meta.page_count {
        let txt = pdfium
            .extract_page_text(pdf_path.to_path_buf(), i)
            .map_err(|e| e.public_message())?;
        sections.push(format!("--- Page {} ---\n{}", i + 1, txt.trim()));
    }
    std::fs::write(out_path, sections.join("\n\n"))
        .map_err(|e| format!("Failed to write TXT: {e}"))?;
    Ok(out_path.to_path_buf())
}

fn escape_xml(input: &str) -> String {
    input
        .replace('&', "&amp;")
        .replace('<', "&lt;")
        .replace('>', "&gt;")
        .replace('"', "&quot;")
        .replace('\'', "&apos;")
}

/// Exports PDF text into a clean standalone `.html` document.
pub fn export_pdf_to_html(
    pdfium: &PdfiumWorker,
    pdf_path: &Path,
    out_path: &Path,
) -> Result<PathBuf, String> {
    let meta = pdfium
        .get_metadata(pdf_path.to_path_buf())
        .map_err(|e| e.public_message())?;
    let title = meta
        .title
        .unwrap_or_else(|| pdf_path.file_name().and_then(|n| n.to_str()).unwrap_or("Document").to_string());

    let mut body = String::new();
    for i in 0..meta.page_count {
        let txt = pdfium
            .extract_page_text(pdf_path.to_path_buf(), i)
            .map_err(|e| e.public_message())?;
        body.push_str(&format!("<section class=\"page\"><h2>Page {}</h2>", i + 1));
        for line in txt.lines() {
            let trimmed = line.trim();
            if trimmed.is_empty() {
                continue;
            }
            body.push_str(&format!("<p>{}</p>", escape_xml(trimmed)));
        }
        body.push_str("</section>\n");
    }

    let html = format!(
        "<!DOCTYPE html><html lang=\"en\"><head><meta charset=\"utf-8\"><title>{}</title>\
         <style>body{{font-family:system-ui,sans-serif;max-width:840px;margin:2rem auto;line-height:1.6;color:#1e293b}}\
         .page{{padding:1.5rem;margin-bottom:1.5rem;border:1px solid #cbd5e1;border-radius:8px}}</style>\
         </head><body><h1>{}</h1>{}</body></html>",
        escape_xml(&title),
        escape_xml(&title),
        body
    );

    std::fs::write(out_path, html).map_err(|e| format!("Failed to write HTML: {e}"))?;
    Ok(out_path.to_path_buf())
}

/// Writes page text blocks into a valid minimal OOXML `.docx` archive.
pub fn export_text_to_docx(pages_text: &[String], out_path: &Path) -> Result<PathBuf, String> {
    let file =
        std::fs::File::create(out_path).map_err(|e| format!("Failed to create DOCX: {e}"))?;
    let mut zip = ZipWriter::new(file);
    let opts = SimpleFileOptions::default().compression_method(zip::CompressionMethod::Deflated);

    let content_types = r#"<?xml version="1.0" encoding="UTF-8" standalone="yes"?>
<Types xmlns="http://schemas.openxmlformats.org/package/2006/content-types">
  <Default Extension="rels" ContentType="application/vnd.openxmlformats-package.relationships+xml"/>
  <Default Extension="xml" ContentType="application/xml"/>
  <Override PartName="/word/document.xml" ContentType="application/vnd.openxmlformats-officedocument.wordprocessingml.document.main+xml"/>
</Types>"#;

    let rels = r#"<?xml version="1.0" encoding="UTF-8" standalone="yes"?>
<Relationships xmlns="http://schemas.openxmlformats.org/package/2006/relationships">
  <Relationship Id="rId1" Type="http://schemas.openxmlformats.org/officeDocument/2006/relationships/officeDocument" Target="word/document.xml"/>
</Relationships>"#;

    let mut body_xml = String::new();
    for (idx, page) in pages_text.iter().enumerate() {
        if idx > 0 {
            body_xml.push_str("<w:p><w:r><w:br w:type=\"page\"/></w:r></w:p>");
        }
        for line in page.lines() {
            body_xml.push_str("<w:p><w:r><w:t xml:space=\"preserve\">");
            body_xml.push_str(&escape_xml(line));
            body_xml.push_str("</w:t></w:r></w:p>");
        }
    }
    if body_xml.is_empty() {
        body_xml.push_str("<w:p><w:r><w:t></w:t></w:r></w:p>");
    }

    let document_xml = format!(
        r#"<?xml version="1.0" encoding="UTF-8" standalone="yes"?>
<w:document xmlns:w="http://schemas.openxmlformats.org/wordprocessingml/2006/main">
  <w:body>{body_xml}<w:sectPr/></w:body>
</w:document>"#
    );

    zip.start_file("[Content_Types].xml", opts)
        .map_err(|e| format!("DOCX zip error: {e}"))?;
    zip.write_all(content_types.as_bytes())
        .map_err(|e| format!("DOCX write error: {e}"))?;
    zip.start_file("_rels/.rels", opts)
        .map_err(|e| format!("DOCX zip error: {e}"))?;
    zip.write_all(rels.as_bytes())
        .map_err(|e| format!("DOCX write error: {e}"))?;
    zip.start_file("word/document.xml", opts)
        .map_err(|e| format!("DOCX zip error: {e}"))?;
    zip.write_all(document_xml.as_bytes())
        .map_err(|e| format!("DOCX write error: {e}"))?;
    zip.finish().map_err(|e| format!("DOCX finish error: {e}"))?;

    Ok(out_path.to_path_buf())
}

/// Extracts PDF text and writes it to a `.docx` file.
pub fn export_pdf_to_docx(
    pdfium: &PdfiumWorker,
    pdf_path: &Path,
    out_path: &Path,
) -> Result<PathBuf, String> {
    let meta = pdfium
        .get_metadata(pdf_path.to_path_buf())
        .map_err(|e| e.public_message())?;
    let mut pages = Vec::with_capacity(meta.page_count);
    for i in 0..meta.page_count {
        let txt = pdfium
            .extract_page_text(pdf_path.to_path_buf(), i)
            .map_err(|e| e.public_message())?;
        pages.push(txt);
    }
    export_text_to_docx(&pages, out_path)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::pdf::builder::build_pdf_from_images;
    use crate::pdf::renderer::shared_test_pdfium;
    use crate::state::{ExportConfig, PageSize};
    use image::{Rgb, RgbImage};

    #[test]
    fn docx_writer_creates_valid_zip_archive() {
        let out = std::env::temp_dir().join("bakwan_test_out.docx");
        export_text_to_docx(&["Hello <World> & PDF".to_string()], &out).unwrap();
        let file = std::fs::File::open(&out).unwrap();
        let mut archive = zip::ZipArchive::new(file).unwrap();
        assert!(archive.by_name("word/document.xml").is_ok());
        let _ = std::fs::remove_file(out);
    }

    #[test]
    fn pdf_to_images_exports_png_and_tiff() {
        let manifest_dll = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../libs/pdfium.dll");
        if !manifest_dll.exists() {
            return;
        }
        let pdfium = shared_test_pdfium();
        let img = DynamicImage::ImageRgb8(RgbImage::from_pixel(120, 160, Rgb([40, 120, 200])));
        let cfg = ExportConfig {
            page_size: PageSize::A4,
            jpeg_quality: 85,
        };
        let bytes = build_pdf_from_images(&[img], &cfg).unwrap();
        let dir = std::env::temp_dir();
        let pdf = dir.join("bakwan_conv_test.pdf");
        std::fs::write(&pdf, bytes).unwrap();

        let pngs = export_pdf_to_images(pdfium, &pdf, &dir, ImageExportFormat::Png, 96, None).unwrap();
        assert_eq!(pngs.len(), 1);
        assert!(pngs[0].exists());

        let tiffs = export_pdf_to_images(pdfium, &pdf, &dir, ImageExportFormat::Tiff, 96, None).unwrap();
        assert_eq!(tiffs.len(), 1);
        assert!(tiffs[0].exists());

        let _ = std::fs::remove_file(pdf);
        for p in pngs.into_iter().chain(tiffs) {
            let _ = std::fs::remove_file(p);
        }
    }
}
