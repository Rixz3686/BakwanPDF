use fast_image_resize::FilterType;
use image::{imageops, DynamicImage, GenericImageView, Rgb, RgbImage};

use crate::vision::simd::simd_resize_dynamic;

fn fit_within_dims(w: u32, h: u32, max_w: u32, max_h: u32) -> (u32, u32) {
    if w == 0 || h == 0 {
        return (max_w.max(1), max_h.max(1));
    }
    let scale = (max_w as f32 / w as f32).min(max_h as f32 / h as f32);
    (
        ((w as f32) * scale).round().max(1.0) as u32,
        ((h as f32) * scale).round().max(1.0) as u32,
    )
}

/// Splits a two-page book spread along the brightest central vertical gutter.
pub fn split_book_scan(img: &DynamicImage) -> (DynamicImage, DynamicImage) {
    let (w, h) = img.dimensions();
    if w < 4 || h < 2 {
        return (img.clone(), img.clone());
    }
    let gray = img.to_luma8();
    let x_start = (w * 40 / 100).max(1);
    let x_end = (w * 60 / 100).min(w - 1);

    let mut best_x = w / 2;
    let mut best_score = f32::MIN;
    let step_y = (h / 120).max(1);

    for x in x_start..=x_end {
        let mut sum = 0u64;
        let mut count = 0u64;
        for y in (0..h).step_by(step_y as usize) {
            sum += gray.get_pixel(x, y)[0] as u64;
            count += 1;
        }
        let avg = sum as f32 / count.max(1) as f32;
        let center_bias = 1.0 - ((x as f32 - (w as f32 / 2.0)).abs() / (w as f32 * 0.2));
        let score = avg + center_bias * 12.0;
        if score > best_score {
            best_score = score;
            best_x = x;
        }
    }

    let left = img.crop_imm(0, 0, best_x, h);
    let right = img.crop_imm(best_x, 0, w - best_x, h);
    (left, right)
}

/// Combines front and back ID card scans onto a single portrait A4 canvas (150 DPI).
pub fn merge_id_card(front: &DynamicImage, back: &DynamicImage) -> DynamicImage {
    let canvas_w = 1240u32;
    let canvas_h = 1754u32;
    let mut canvas = RgbImage::from_pixel(canvas_w, canvas_h, Rgb([255, 255, 255]));

    let target_w = 860u32;
    let target_h = 540u32;
    let (fw, fh) = fit_within_dims(front.width(), front.height(), target_w, target_h);
    let (bw, bh) = fit_within_dims(back.width(), back.height(), target_w, target_h);
    let front_scaled = simd_resize_dynamic(front, fw, fh, FilterType::CatmullRom).to_rgb8();
    let back_scaled = simd_resize_dynamic(back, bw, bh, FilterType::CatmullRom).to_rgb8();

    let fx = (canvas_w - front_scaled.width()) / 2;
    let fy = 220u32;
    imageops::overlay(&mut canvas, &front_scaled, fx as i64, fy as i64);

    let bx = (canvas_w - back_scaled.width()) / 2;
    let by = canvas_h / 2 + 100;
    imageops::overlay(&mut canvas, &back_scaled, bx as i64, by as i64);

    DynamicImage::ImageRgb8(canvas)
}

/// Fits a scanned image edge-to-edge onto a portrait HVS A4 (210 x 297 mm) canvas with no empty space.
pub fn fit_to_hvs_a4(img: &DynamicImage) -> DynamicImage {
    let (w, h) = img.dimensions();
    if w == 0 || h == 0 {
        return img.clone();
    }
    let canvas_w = w.max(h * 210 / 297).clamp(1240, 2480);
    let canvas_h = ((canvas_w as f32) * (297.0 / 210.0)).round() as u32;
    let fitted = simd_resize_dynamic(img, canvas_w, canvas_h, FilterType::CatmullRom).to_rgb8();
    DynamicImage::ImageRgb8(fitted)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn fit_to_hvs_a4_fills_a4_canvas_without_empty_margins() {
        let src = DynamicImage::ImageRgb8(RgbImage::from_pixel(800, 600, Rgb([40, 80, 120])));
        let out = fit_to_hvs_a4(&src);
        let (ow, oh) = out.dimensions();
        let ratio = ow as f32 / oh as f32;
        assert!((ratio - (210.0 / 297.0)).abs() < 0.01);
        let rgb = out.to_rgb8();
        assert_eq!(rgb.get_pixel(0, 0).0, [40, 80, 120]);
        assert_eq!(rgb.get_pixel(ow - 1, oh - 1).0, [40, 80, 120]);
    }

    #[test]
    fn split_book_scan_divides_into_two_halves() {
        let mut img = RgbImage::from_pixel(200, 100, Rgb([40, 40, 40]));
        for y in 0..100 {
            for x in 98..103 {
                img.put_pixel(x, y, Rgb([250, 250, 250]));
            }
        }
        let (left, right) = split_book_scan(&DynamicImage::ImageRgb8(img));
        assert!(left.width() >= 95 && left.width() <= 105);
        assert_eq!(left.width() + right.width(), 200);
    }

    #[test]
    fn merge_id_card_produces_a4_canvas() {
        let front = DynamicImage::ImageRgb8(RgbImage::from_pixel(400, 250, Rgb([200, 50, 50])));
        let back = DynamicImage::ImageRgb8(RgbImage::from_pixel(400, 250, Rgb([50, 50, 200])));
        let merged = merge_id_card(&front, &back);
        assert_eq!(merged.dimensions(), (1240, 1754));
    }
}
