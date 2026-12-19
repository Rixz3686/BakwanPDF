use std::collections::BTreeMap;
use std::path::Path;

use image::{DynamicImage, Rgba};
use lopdf::{Document, EncryptionState, EncryptionVersion, Object, Permissions};
use serde::{Deserialize, Serialize};

use crate::pdf::builder::build_pdf_from_images;
use crate::pdf::manipulator::export_assembled_pdf;
use crate::pdf::renderer::PdfiumWorker;
use crate::pdf::PdfSourceData;
use crate::state::{ExportConfig, PageSize, ToolkitPage};

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct RedactionRect {
    pub page_index: usize,
    pub x_norm: f32,
    pub y_norm: f32,
    pub w_norm: f32,
    pub h_norm: f32,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PdfSecurityInfo {
    pub is_encrypted: bool,
    pub has_signature_fields: bool,
    pub page_count: usize,
    pub pdf_version: String,
    pub title: Option<String>,
    pub author: Option<String>,
}

/// Strips `/Info` and XMP `/Metadata` from a PDF.
pub fn remove_metadata(input_path: &Path, output_path: &Path) -> Result<(), String> {
    let mut doc = Document::load(input_path).map_err(|e| format!("Failed to load PDF: {e}"))?;
    doc.trailer.remove(b"Info");
    if let Ok(cat_id) = doc.trailer.get(b"Root").and_then(|o| o.as_reference())
        && let Ok(cat) = doc.get_dictionary_mut(cat_id)
    {
        cat.remove(b"Metadata");
    }
    doc.prune_objects();
    doc.save(output_path)
        .map_err(|e| format!("Failed to save metadata-stripped PDF: {e}"))?;
    Ok(())
}

/// Irreversibly redacts regions by rendering targeted pages at 200 DPI, burning solid black boxes,
/// and replacing those pages in the output PDF so underlying text/vectors are destroyed.
pub fn redact_pdf(
    pdfium: &PdfiumWorker,
    input_path: &Path,
    output_path: &Path,
    redactions: &[RedactionRect],
) -> Result<(), String> {
    if redactions.is_empty() {
        return Err("No redaction regions specified".to_string());
    }

    let orig_doc = Document::load(input_path).map_err(|e| format!("Failed to load PDF: {e}"))?;
    let total = orig_doc.get_pages().len();

    let mut by_page: BTreeMap<usize, Vec<&RedactionRect>> = BTreeMap::new();
    for r in redactions {
        if r.page_index < total {
            by_page.entry(r.page_index).or_default().push(r);
        }
    }
    if by_page.is_empty() {
        return Err("Redaction page indices out of bounds".to_string());
    }

    let mut sources: Vec<(u64, PdfSourceData)> =
        vec![(1, PdfSourceData::Document(Box::new(orig_doc)))];
    let mut replacement_map: BTreeMap<usize, u64> = BTreeMap::new();

    for (next_src_id, (page_idx, rects)) in (2u64..).zip(by_page) {
        let mut rgba = pdfium
            .render_page(0, input_path.to_path_buf(), page_idx, 1800)
            .ok_or_else(|| format!("Failed to render page {} for redaction", page_idx + 1))?;
        let (w, h) = rgba.dimensions();
        for rect in rects {
            let x0 = ((rect.x_norm.clamp(0.0, 1.0) * w as f32).floor() as u32).min(w);
            let y0 = ((rect.y_norm.clamp(0.0, 1.0) * h as f32).floor() as u32).min(h);
            let x1 = (((rect.x_norm + rect.w_norm).clamp(0.0, 1.0) * w as f32).ceil() as u32).min(w);
            let y1 = (((rect.y_norm + rect.h_norm).clamp(0.0, 1.0) * h as f32).ceil() as u32).min(h);
            for y in y0..y1 {
                for x in x0..x1 {
                    rgba.put_pixel(x, y, Rgba([0, 0, 0, 255]));
                }
            }
        }

        let dyn_img = DynamicImage::ImageRgba8(rgba);
        let single_pdf_bytes = build_pdf_from_images(
            &[dyn_img],
            &ExportConfig {
                page_size: PageSize::FitToImage,
                jpeg_quality: 92,
            },
        )?;
        sources.push((next_src_id, PdfSourceData::Bytes(single_pdf_bytes)));
        replacement_map.insert(page_idx, next_src_id);
    }

    let mut assembled = Vec::with_capacity(total);
    for idx in 0..total {
        if let Some(&src_id) = replacement_map.get(&idx) {
            assembled.push(ToolkitPage {
                uid: (idx + 1) as u64,
                source_id: src_id,
                source_page_index: 0,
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

    export_assembled_pdf(&sources, &assembled, output_path)
}

/// Encrypts a PDF with user/owner passwords (RC4 128-bit) and permission flags.
pub fn encrypt_pdf(
    input_path: &Path,
    output_path: &Path,
    user_password: &str,
    owner_password: &str,
    allow_print: bool,
    allow_copy: bool,
    allow_modify: bool,
) -> Result<(), String> {
    let mut doc = Document::load(input_path).map_err(|e| format!("Failed to load PDF: {e}"))?;
    let mut perms = Permissions::empty();
    if allow_print {
        perms |= Permissions::PRINTABLE | Permissions::PRINTABLE_IN_HIGH_QUALITY;
    }
    if allow_copy {
        perms |= Permissions::COPYABLE | Permissions::COPYABLE_FOR_ACCESSIBILITY;
    }
    if allow_modify {
        perms |= Permissions::MODIFIABLE | Permissions::ANNOTABLE | Permissions::FILLABLE;
    }
    let owner = if owner_password.is_empty() {
        user_password
    } else {
        owner_password
    };
    if doc.trailer.get(b"ID").is_err() {
        let id_bytes = b"BakwanPDFDocID16".to_vec();
        doc.trailer.set(
            "ID",
            Object::Array(vec![
                Object::String(id_bytes.clone(), lopdf::StringFormat::Hexadecimal),
                Object::String(id_bytes, lopdf::StringFormat::Hexadecimal),
            ]),
        );
    }
    let state = EncryptionState::try_from(EncryptionVersion::V2 {
        document: &doc,
        owner_password: owner,
        user_password,
        key_length: 128,
        permissions: perms,
    })
    .map_err(|e| format!("Failed to build encryption state: {e}"))?;

    doc.encrypt(&state)
        .map_err(|e| format!("Failed to encrypt PDF: {e}"))?;
    doc.save(output_path)
        .map_err(|e| format!("Failed to save encrypted PDF: {e}"))?;
    Ok(())
}

/// Decrypts an encrypted PDF using the provided password.
pub fn decrypt_pdf(
    input_path: &Path,
    output_path: &Path,
    password: &str,
) -> Result<(), String> {
    let mut doc = Document::load_with_password(input_path, password)
        .map_err(|e| format!("Failed to unlock PDF (check password): {e}"))?;
    if doc.is_encrypted() {
        doc.decrypt(password)
            .map_err(|e| format!("Failed to decrypt PDF: {e}"))?;
    }
    doc.save(output_path)
        .map_err(|e| format!("Failed to save decrypted PDF: {e}"))?;
    Ok(())
}

/// Inspects encryption, signature fields, and basic metadata of a PDF.
pub fn inspect_security(input_path: &Path) -> Result<PdfSecurityInfo, String> {
    let doc = match Document::load(input_path) {
        Ok(d) => d,
        Err(lopdf::Error::Decryption(_)) => {
            return Ok(PdfSecurityInfo {
                is_encrypted: true,
                has_signature_fields: false,
                page_count: 0,
                pdf_version: "encrypted".to_string(),
                title: None,
                author: None,
            });
        }
        Err(e) => return Err(format!("Failed to inspect PDF: {e}")),
    };

    let is_encrypted = doc.is_encrypted() || doc.trailer.get(b"Encrypt").is_ok();
    let has_signature_fields = doc.objects.values().any(|obj| {
        let Ok(dict) = obj.as_dict() else {
            return false;
        };
        dict.get(b"FT").ok().and_then(|o| o.as_name().ok()) == Some(b"Sig".as_slice())
            || dict.get(b"Type").ok().and_then(|o| o.as_name().ok()) == Some(b"Sig".as_slice())
    });

    let mut title = None;
    let mut author = None;
    if let Ok(Object::Reference(info_id)) = doc.trailer.get(b"Info")
        && let Ok(info) = doc.get_dictionary(*info_id)
    {
        if let Ok(Object::String(b, _)) = info.get(b"Title") {
            let s = String::from_utf8_lossy(b).trim().to_string();
            if !s.is_empty() {
                title = Some(s);
            }
        }
        if let Ok(Object::String(b, _)) = info.get(b"Author") {
            let s = String::from_utf8_lossy(b).trim().to_string();
            if !s.is_empty() {
                author = Some(s);
            }
        }
    }

    Ok(PdfSecurityInfo {
        is_encrypted,
        has_signature_fields,
        page_count: doc.get_pages().len(),
        pdf_version: doc.version.clone(),
        title,
        author,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::pdf::builder::build_pdf_from_images;
    use crate::pdf::renderer::shared_test_pdfium;
    use image::RgbImage;

    #[test]
    fn encrypt_decrypt_and_inspect_roundtrip() {
        let img = DynamicImage::ImageRgb8(RgbImage::from_pixel(80, 80, image::Rgb([100, 150, 200])));
        let bytes = build_pdf_from_images(
            &[img],
            &ExportConfig {
                page_size: PageSize::A4,
                jpeg_quality: 80,
            },
        )
        .unwrap();
        let dir = std::env::temp_dir();
        let plain = dir.join("bakwan_sec_plain.pdf");
        let enc = dir.join("bakwan_sec_enc.pdf");
        let dec = dir.join("bakwan_sec_dec.pdf");
        let red = dir.join("bakwan_sec_red.pdf");
        std::fs::write(&plain, bytes).unwrap();

        encrypt_pdf(&plain, &enc, "secret123", "owner123", true, false, false).unwrap();
        let info_enc = inspect_security(&enc).unwrap();
        assert!(info_enc.is_encrypted);

        decrypt_pdf(&enc, &dec, "secret123").unwrap();
        let info_dec = inspect_security(&dec).unwrap();
        assert!(!info_dec.is_encrypted);
        assert_eq!(info_dec.page_count, 1);

        let manifest_dll = std::path::PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../libs/pdfium.dll");
        if manifest_dll.exists() {
            let pdfium = shared_test_pdfium();
            redact_pdf(
                pdfium,
                &plain,
                &red,
                &[RedactionRect {
                    page_index: 0,
                    x_norm: 0.1,
                    y_norm: 0.1,
                    w_norm: 0.4,
                    h_norm: 0.2,
                }],
            )
            .unwrap();
            assert!(red.exists());
        }

        for p in [plain, enc, dec, red] {
            let _ = std::fs::remove_file(p);
        }
    }

    #[test]
    fn wrong_password_and_invalid_bytes_return_err() {
        let img = DynamicImage::ImageRgb8(RgbImage::from_pixel(40, 40, image::Rgb([1, 2, 3])));
        let bytes = build_pdf_from_images(
            &[img],
            &ExportConfig {
                page_size: PageSize::A4,
                jpeg_quality: 80,
            },
        )
        .unwrap();
        let dir = std::env::temp_dir();
        let plain = dir.join("bakwan_sec2_plain.pdf");
        let enc = dir.join("bakwan_sec2_enc.pdf");
        let dec = dir.join("bakwan_sec2_dec.pdf");
        let bad = dir.join("bakwan_sec2_bad.pdf");
        let bad_out = dir.join("bakwan_sec2_bad_out.pdf");
        std::fs::write(&plain, bytes).unwrap();
        std::fs::write(&bad, b"this is not a pdf").unwrap();

        encrypt_pdf(&plain, &enc, "right", "owner", true, false, false).unwrap();
        assert!(decrypt_pdf(&enc, &dec, "wrong").is_err());
        assert!(encrypt_pdf(&bad, &bad_out, "a", "b", true, true, true).is_err());

        let manifest_dll =
            std::path::PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../libs/pdfium.dll");
        if manifest_dll.exists() {
            let pdfium = shared_test_pdfium();
            let rect = RedactionRect {
                page_index: 0,
                x_norm: 0.1,
                y_norm: 0.1,
                w_norm: 0.2,
                h_norm: 0.2,
            };
            assert!(redact_pdf(pdfium, &bad, &bad_out, &[rect]).is_err());
        }
        for p in [plain, enc, dec, bad, bad_out] {
            let _ = std::fs::remove_file(p);
        }
    }}
