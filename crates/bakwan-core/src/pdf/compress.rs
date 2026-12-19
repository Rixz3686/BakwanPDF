use std::path::Path;

use image::codecs::jpeg::JpegEncoder;
use image::{DynamicImage, ImageBuffer, Luma, Rgb};
use lopdf::{Document, Object, ObjectId};
use rayon::prelude::*;
use serde::{Deserialize, Serialize};

use crate::vision::simd::resize_fit_max;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum CompressPreset {
    Screen,
    Ebook,
    Printer,
    Custom,
}

#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct CompressOptions {
    pub preset: CompressPreset,
    pub target_dpi: u32,
    pub jpeg_quality: u8,
    pub grayscale: bool,
    pub remove_metadata: bool,
    pub lossless_streams: bool,
}

impl Default for CompressOptions {
    fn default() -> Self {
        Self {
            preset: CompressPreset::Ebook,
            target_dpi: 150,
            jpeg_quality: 75,
            grayscale: false,
            remove_metadata: false,
            lossless_streams: true,
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct CompressReport {
    pub original_bytes: u64,
    pub compressed_bytes: u64,
    pub saved_percent: f32,
    pub images_recompressed: usize,
    pub output_path: String,
}

fn effective_options(opts: CompressOptions) -> (u32, u8) {
    match opts.preset {
        CompressPreset::Screen => (72, 55),
        CompressPreset::Ebook => (150, 75),
        CompressPreset::Printer => (300, 88),
        CompressPreset::Custom => (opts.target_dpi.clamp(50, 600), opts.jpeg_quality.clamp(15, 98)),
    }
}

fn reencode_jpeg_bytes(img: DynamicImage, max_dim: u32, quality: u8, grayscale: bool) -> Option<(Vec<u8>, u32, u32, bool)> {
    let resized = resize_fit_max(&img, max_dim);

    let mut out = Vec::new();
    let enc = JpegEncoder::new_with_quality(&mut out, quality);
    if grayscale {
        let g = resized.to_luma8();
        let (w, h) = g.dimensions();
        g.write_with_encoder(enc).ok()?;
        Some((out, w, h, true))
    } else {
        let rgb = resized.to_rgb8();
        let (w, h) = rgb.dimensions();
        rgb.write_with_encoder(enc).ok()?;
        Some((out, w, h, false))
    }
}

/// Compresses embedded images and streams in a PDF and writes the optimized file.
pub fn compress_pdf(
    input_path: &Path,
    output_path: &Path,
    options: CompressOptions,
) -> Result<CompressReport, String> {
    let original_bytes = std::fs::metadata(input_path)
        .map_err(|e| format!("Failed to read input PDF metadata: {e}"))?
        .len();

    let mut doc = Document::load(input_path)
        .map_err(|e| format!("Failed to load PDF for compression: {e}"))?;

    let (target_dpi, quality) = effective_options(options);
    // Max pixel dimension scaled relative to A4 (~11.7in * dpi)
    let max_dim = ((target_dpi as f32) * 11.7).round().clamp(400.0, 4800.0) as u32;

    let image_ids: Vec<ObjectId> = doc
        .objects
        .iter()
        .filter_map(|(id, obj)| {
            let Object::Stream(stream) = obj else {
                return None;
            };
            let is_image = stream
                .dict
                .get(b"Subtype")
                .ok()
                .and_then(|o| o.as_name().ok())
                == Some(b"Image".as_slice());
            if !is_image {
                return None;
            }
            // Skip alpha soft-mask images to preserve transparency.
            let has_smask = stream.dict.get(b"SMask").is_ok() || stream.dict.get(b"Mask").is_ok();
            if has_smask {
                return None;
            }
            Some(*id)
        })
        .collect();

    enum RawPdfImagePayload {
        Jpeg(Vec<u8>),
        Flate {
            raw: Vec<u8>,
            w: u32,
            h: u32,
            is_rgb: bool,
        },
    }

    struct CandidateImage {
        id: ObjectId,
        orig_len: usize,
        orig_w: u32,
        payload: RawPdfImagePayload,
    }

    let mut candidates = Vec::with_capacity(image_ids.len());
    for id in image_ids {
        let Some(Object::Stream(stream)) = doc.objects.get_mut(&id) else {
            continue;
        };
        let filter_name = stream
            .dict
            .get(b"Filter")
            .ok()
            .and_then(|o| o.as_name().ok())
            .map(|b| b.to_vec());
        let orig_w = stream
            .dict
            .get(b"Width")
            .ok()
            .and_then(|o| o.as_i64().ok())
            .unwrap_or(0) as u32;
        let orig_len = stream.content.len();

        let payload = if filter_name.as_deref() == Some(b"DCTDecode") {
            Some(RawPdfImagePayload::Jpeg(stream.content.clone()))
        } else if filter_name.as_deref() == Some(b"FlateDecode") {
            let h = stream
                .dict
                .get(b"Height")
                .ok()
                .and_then(|o| o.as_i64().ok())
                .unwrap_or(0) as u32;
            let bpc = stream
                .dict
                .get(b"BitsPerComponent")
                .ok()
                .and_then(|o| o.as_i64().ok())
                .unwrap_or(8);
            let cs = stream
                .dict
                .get(b"ColorSpace")
                .ok()
                .and_then(|o| o.as_name().ok());
            if orig_w > 0 && h > 0 && bpc == 8 {
                if let Ok(raw) = stream.decompressed_content() {
                    let expected_rgb = (orig_w as usize)
                        .checked_mul(h as usize)
                        .and_then(|px| px.checked_mul(3));
                    let expected_gray = (orig_w as usize).checked_mul(h as usize);
                    if cs == Some(b"DeviceRGB".as_slice()) && expected_rgb == Some(raw.len()) {
                        Some(RawPdfImagePayload::Flate {
                            raw,
                            w: orig_w,
                            h,
                            is_rgb: true,
                        })
                    } else if cs == Some(b"DeviceGray".as_slice()) && expected_gray == Some(raw.len()) {
                        Some(RawPdfImagePayload::Flate {
                            raw,
                            w: orig_w,
                            h,
                            is_rgb: false,
                        })
                    } else {
                        None
                    }
                } else {
                    None
                }
            } else {
                None
            }
        } else {
            None
        };

        if let Some(payload) = payload {
            candidates.push(CandidateImage {
                id,
                orig_len,
                orig_w,
                payload,
            });
        }
    }

    let reencoded: Vec<(ObjectId, Vec<u8>, u32, u32, bool)> = candidates
        .into_par_iter()
        .filter_map(|cand| {
            let decoded_img = match cand.payload {
                RawPdfImagePayload::Jpeg(bytes) => {
                    image::load_from_memory_with_format(&bytes, image::ImageFormat::Jpeg).ok()?
                }
                RawPdfImagePayload::Flate { raw, w, h, is_rgb } => {
                    if is_rgb {
                        ImageBuffer::<Rgb<u8>, Vec<u8>>::from_raw(w, h, raw)
                            .map(DynamicImage::ImageRgb8)?
                    } else {
                        ImageBuffer::<Luma<u8>, Vec<u8>>::from_raw(w, h, raw)
                            .map(DynamicImage::ImageLuma8)?
                    }
                }
            };
            let (jpeg, new_w, new_h, is_gray) =
                reencode_jpeg_bytes(decoded_img, max_dim, quality, options.grayscale)?;
            if jpeg.len() < cand.orig_len || options.grayscale || new_w < cand.orig_w {
                Some((cand.id, jpeg, new_w, new_h, is_gray))
            } else {
                None
            }
        })
        .collect();

    let mut images_recompressed = 0usize;
    for (id, jpeg, new_w, new_h, is_gray) in reencoded {
        if let Some(Object::Stream(stream)) = doc.objects.get_mut(&id) {
            stream.set_content(jpeg);
            stream.dict.set("Filter", "DCTDecode");
            stream.dict.set("Width", new_w as i64);
            stream.dict.set("Height", new_h as i64);
            stream.dict.set("BitsPerComponent", 8);
            stream.dict.set(
                "ColorSpace",
                if is_gray { "DeviceGray" } else { "DeviceRGB" },
            );
            stream.dict.remove(b"DecodeParms");
            images_recompressed += 1;
        }
    }

    if options.remove_metadata {
        doc.trailer.remove(b"Info");
        if let Ok(cat_id) = doc.trailer.get(b"Root").and_then(|o| o.as_reference())
            && let Ok(cat) = doc.get_dictionary_mut(cat_id)
        {
            cat.remove(b"Metadata");
        }
    }

    doc.prune_objects();
    if options.lossless_streams {
        doc.compress();
    }

    doc.save(output_path)
        .map_err(|e| format!("Failed to save compressed PDF: {e}"))?;

    let compressed_bytes = std::fs::metadata(output_path)
        .map(|m| m.len())
        .unwrap_or(original_bytes);
    let saved_percent = if original_bytes > 0 {
        ((original_bytes as f64 - compressed_bytes as f64) / original_bytes as f64 * 100.0) as f32
    } else {
        0.0
    };

    Ok(CompressReport {
        original_bytes,
        compressed_bytes,
        saved_percent,
        images_recompressed,
        output_path: output_path.to_string_lossy().to_string(),
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::pdf::builder::build_pdf_from_images;
    use crate::state::{ExportConfig, PageSize};

    #[test]
    fn compress_pdf_reduces_large_image_pdf() {
        let mut rgb = image::RgbImage::new(1600, 1600);
        for (x, y, px) in rgb.enumerate_pixels_mut() {
            *px = Rgb([((x * 3) % 255) as u8, ((y * 5) % 255) as u8, ((x + y) % 255) as u8]);
        }
        let cfg = ExportConfig {
            page_size: PageSize::A4,
            jpeg_quality: 98,
        };
        let bytes = build_pdf_from_images(&[DynamicImage::ImageRgb8(rgb)], &cfg).unwrap();
        let dir = std::env::temp_dir();
        let inp = dir.join("bakwan_comp_in.pdf");
        let out = dir.join("bakwan_comp_out.pdf");
        std::fs::write(&inp, bytes).unwrap();

        let report = compress_pdf(
            &inp,
            &out,
            CompressOptions {
                preset: CompressPreset::Screen,
                grayscale: true,
                remove_metadata: true,
                ..Default::default()
            },
        )
        .unwrap();

        assert!(report.images_recompressed >= 1);
        assert!(report.compressed_bytes < report.original_bytes);

        let _ = std::fs::remove_file(inp);
        let _ = std::fs::remove_file(out);
    }

    #[test]
    fn compress_pdf_invalid_bytes_returns_err() {
        let dir = std::env::temp_dir();
        let inp = dir.join("bakwan_cmp_bad.pdf");
        let out = dir.join("bakwan_cmp_bad_out.pdf");
        std::fs::write(&inp, b"garbage \x00\xff not a pdf").unwrap();
        let r = compress_pdf(&inp, &out, CompressOptions::default());
        assert!(r.is_err());
        let _ = std::fs::remove_file(inp);
        let _ = std::fs::remove_file(out);
    }}
