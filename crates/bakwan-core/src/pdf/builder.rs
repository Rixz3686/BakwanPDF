use image::codecs::jpeg::JpegEncoder;
use image::DynamicImage;
use lopdf::{dictionary, Document, Object, Stream};
use rayon::prelude::*;

use crate::state::{ExportConfig, PageSize};

fn encode_rgb_jpeg(image: &DynamicImage, quality: u8) -> Result<(Vec<u8>, u32, u32), String> {
    let rgb = image.to_rgb8();
    let (w, h) = rgb.dimensions();
    if w == 0 || h == 0 {
        return Err("image has zero dimension".to_string());
    }
    let mut bytes = Vec::new();
    let encoder = JpegEncoder::new_with_quality(&mut bytes, quality.clamp(1, 100));
    rgb.write_with_encoder(encoder)
        .map_err(|e| format!("JPEG encode failed: {e}"))?;
    Ok((bytes, w, h))
}

fn page_dimensions_pt(page_size: PageSize, img_w: u32, img_h: u32) -> (f32, f32) {
    match page_size {
        PageSize::A4 => (595.28, 841.89),
        PageSize::Letter => (612.0, 792.0),
        PageSize::FitToImage => (img_w as f32, img_h as f32),
        PageSize::Custom {
            width_mm,
            height_mm,
        } => {
            let w = if width_mm.is_finite() { width_mm } else { 210.0 };
            let h = if height_mm.is_finite() { height_mm } else { 297.0 };
            (
                w.clamp(20.0, 2000.0) * 72.0 / 25.4,
                h.clamp(20.0, 2000.0) * 72.0 / 25.4,
            )
        }
    }
}

pub fn build_pdf_from_images(
    images: &[DynamicImage],
    config: &ExportConfig,
) -> Result<Vec<u8>, String> {
    if images.is_empty() {
        return Err("no images to export".to_string());
    }

    let encoded: Vec<(Vec<u8>, u32, u32)> = images
        .par_iter()
        .map(|img| encode_rgb_jpeg(img, config.jpeg_quality))
        .collect::<Result<Vec<_>, _>>()?;

    build_pdf_from_jpegs(encoded, config)
}

pub fn build_pdf_from_jpegs(
    encoded: Vec<(Vec<u8>, u32, u32)>,
    config: &ExportConfig,
) -> Result<Vec<u8>, String> {
    if encoded.is_empty() {
        return Err("no images to export".to_string());
    }

    let mut doc = Document::with_version("1.5");
    let pages_id = doc.new_object_id();
    let mut page_ids = Vec::with_capacity(encoded.len());

    for (jpeg_bytes, img_w, img_h) in encoded {
        if img_w == 0 || img_h == 0 {
            return Err("invalid image dimensions (0)".to_string());
        }
        let (page_w, page_h) = page_dimensions_pt(config.page_size, img_w, img_h);

        let (draw_w, draw_h, x, y) = if matches!(config.page_size, PageSize::FitToImage | PageSize::A4) {
            (page_w, page_h, 0.0, 0.0)
        } else {
            let scale = (page_w / img_w as f32).min(page_h / img_h as f32);
            let dw = img_w as f32 * scale;
            let dh = img_h as f32 * scale;
            (dw, dh, (page_w - dw) * 0.5, (page_h - dh) * 0.5)
        };

        let img_dict = dictionary! {
            "Type" => "XObject",
            "Subtype" => "Image",
            "Width" => img_w as i64,
            "Height" => img_h as i64,
            "ColorSpace" => "DeviceRGB",
            "BitsPerComponent" => 8,
            "Filter" => "DCTDecode",
            "Length" => jpeg_bytes.len() as i64,
        };
        let img_id = doc.add_object(Stream::new(img_dict, jpeg_bytes));

        let content = format!("q\n{draw_w:.3} 0 0 {draw_h:.3} {x:.3} {y:.3} cm\n/Im0 Do\nQ\n");
        let content_id = doc.add_object(Stream::new(dictionary! {}, content.into_bytes()));

        let resources = dictionary! {
            "XObject" => dictionary! {
                "Im0" => img_id,
            },
        };
        let media_box = vec![
            Object::Real(0.0),
            Object::Real(0.0),
            Object::Real(page_w as f64),
            Object::Real(page_h as f64),
        ];
        let page_dict = dictionary! {
            "Type" => "Page",
            "Parent" => pages_id,
            "MediaBox" => media_box,
            "Resources" => resources,
            "Contents" => content_id,
        };
        page_ids.push(doc.add_object(page_dict));
    }

    let kids: Vec<Object> = page_ids.iter().copied().map(Object::Reference).collect();
    let pages_dict = dictionary! {
        "Type" => "Pages",
        "Count" => page_ids.len() as i64,
        "Kids" => kids,
    };
    doc.objects.insert(pages_id, Object::Dictionary(pages_dict));

    let catalog_id = doc.add_object(dictionary! {
        "Type" => "Catalog",
        "Pages" => pages_id,
    });
    doc.trailer.set("Root", catalog_id);

    let mut out = Vec::new();
    doc.save_to(&mut out)
        .map_err(|e| format!("failed to serialize PDF: {e}"))?;
    Ok(out)
}

pub fn image_to_single_page_pdf(
    image: &DynamicImage,
    jpeg_quality: u8,
) -> Result<Vec<u8>, String> {
    let config = ExportConfig {
        page_size: PageSize::FitToImage,
        jpeg_quality,
    };
    build_pdf_from_images(std::slice::from_ref(image), &config)
}

#[cfg(test)]
mod tests {
    use super::*;
    use image::{Rgb, RgbImage};

    fn dummy_image(w: u32, h: u32) -> DynamicImage {
        let img = RgbImage::from_pixel(w, h, Rgb([200, 120, 60]));
        DynamicImage::ImageRgb8(img)
    }

    fn read_media_box(doc: &Document, page_id: lopdf::ObjectId) -> [f32; 4] {
        let page = doc.get_dictionary(page_id).unwrap();
        let arr = page.get(b"MediaBox").unwrap().as_array().unwrap();
        let to_f32 = |o: &Object| match o {
            Object::Real(v) => *v as f32,
            Object::Integer(v) => *v as f32,
            _ => panic!("unexpected MediaBox element"),
        };
        [
            to_f32(&arr[0]),
            to_f32(&arr[1]),
            to_f32(&arr[2]),
            to_f32(&arr[3]),
        ]
    }

    #[test]
    fn builds_multipage_pdf_for_all_page_sizes() {
        let imgs = vec![dummy_image(400, 200), dummy_image(300, 600)];
        let cases = [
            (PageSize::A4, [0.0, 0.0, 595.28, 841.89]),
            (PageSize::Letter, [0.0, 0.0, 612.0, 792.0]),
            (PageSize::FitToImage, [0.0, 0.0, 400.0, 200.0]),
        ];

        for (page_size, expected_first_box) in cases {
            let cfg = ExportConfig {
                page_size,
                jpeg_quality: 80,
            };
            let bytes = build_pdf_from_images(&imgs, &cfg).unwrap();
            let doc = Document::load_mem(&bytes).unwrap();
            let pages = doc.get_pages();
            assert_eq!(pages.len(), 2);
            let first_id = *pages.values().next().unwrap();
            let mb = read_media_box(&doc, first_id);
            for (a, b) in mb.iter().zip(expected_first_box.iter()) {
                assert!((a - b).abs() < 0.05, "expected {b}, got {a}");
            }
        }
    }

    #[test]
    fn single_page_helper_and_empty_error() {
        assert!(build_pdf_from_images(&[], &ExportConfig::default()).is_err());
        let bytes = image_to_single_page_pdf(&dummy_image(120, 80), 90).unwrap();
        let doc = Document::load_mem(&bytes).unwrap();
        assert_eq!(doc.get_pages().len(), 1);
    }

    #[test]
    fn a4_pdf_draws_image_edge_to_edge_without_whitespace() {
        let cfg = ExportConfig {
            page_size: PageSize::A4,
            jpeg_quality: 85,
        };
        let bytes = build_pdf_from_images(&[dummy_image(800, 600)], &cfg).unwrap();
        let doc = Document::load_mem(&bytes).unwrap();
        let page_id = *doc.get_pages().values().next().unwrap();
        let content_bytes = doc.get_page_content(page_id);
        let content_str = String::from_utf8_lossy(&content_bytes);
        assert!(
            content_str.contains("595.280 0 0 841.890 0.000 0.000 cm"),
            "expected edge-to-edge A4 placement, got: {content_str}"
        );
    }

    #[test]
    fn build_pdf_from_jpegs_rejects_zero_dims_and_sanitizes_nan_custom_size() {
        let cfg_zero = ExportConfig::default();
        assert!(build_pdf_from_jpegs(vec![(vec![0xFF, 0xD8, 0xFF, 0xD9], 0, 100)], &cfg_zero).is_err());
        assert!(build_pdf_from_jpegs(vec![(vec![0xFF, 0xD8, 0xFF, 0xD9], 100, 0)], &cfg_zero).is_err());

        let cfg_nan = ExportConfig {
            page_size: PageSize::Custom {
                width_mm: f32::NAN,
                height_mm: f32::INFINITY,
            },
            jpeg_quality: 85,
        };
        let bytes = build_pdf_from_images(&[dummy_image(100, 100)], &cfg_nan).unwrap();
        let doc = Document::load_mem(&bytes).unwrap();
        let page_id = *doc.get_pages().values().next().unwrap();
        let mb = read_media_box(&doc, page_id);
        assert!(mb.iter().all(|v| v.is_finite() && *v >= 0.0));
    }
}
