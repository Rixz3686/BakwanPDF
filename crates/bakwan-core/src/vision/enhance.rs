use fast_image_resize::FilterType;
use image::{DynamicImage, GrayImage, ImageBuffer, Luma, Rgb, RgbImage};
use rayon::prelude::*;

use crate::state::{EnhanceParams, EnhancePreset, ScannedPage};
use crate::vision::geometry::{deskew_image, load_image_oriented, warp_perspective};
use crate::vision::simd::{resize_fit_max, simd_resize_luma, simd_resize_rgb};

/// Applies the configured enhancement preset and fine-tuning sliders to an image.
pub fn enhance_image(img: &DynamicImage, params: &EnhanceParams) -> DynamicImage {
    if img.width() == 0 || img.height() == 0 {
        return img.clone();
    }

    let has_extra = params.auto_enhance
        || params.document_filter
        || params.saturation.abs() >= 1e-4
        || params.exposure.abs() >= 1e-4
        || params.white_balance.abs() >= 1e-4
        || params.noise_reduction >= 1e-4
        || params.shadow_removal
        || params.background_removal;

    let mut working = match params.preset {
        EnhancePreset::Original => {
            let is_default_sliders = !has_extra
                && params.brightness.abs() < 1e-4
                && (params.contrast - 1.0).abs() < 1e-4
                && params.sharpness <= 1e-4;
            if is_default_sliders {
                return img.clone();
            }
            img.to_rgb8()
        }
        EnhancePreset::MagicColor => magic_color(&img.to_rgb8()),
        EnhancePreset::GrayscaleCrisp => {
            let mut gray = grayscale_crisp(&img.to_luma8());
            apply_bc_gray(&mut gray, params.brightness, params.contrast);
            if params.sharpness > 1e-4 {
                gray = unsharp_mask_gray(&gray, params.sharpness);
            }
            if !has_extra {
                return DynamicImage::ImageLuma8(gray);
            }
            DynamicImage::ImageLuma8(gray).to_rgb8()
        }
        EnhancePreset::BwAdaptive => {
            let mut gray = img.to_luma8();
            if params.brightness.abs() >= 1e-4 || (params.contrast - 1.0).abs() >= 1e-4 {
                apply_bc_gray(&mut gray, params.brightness, params.contrast);
            }
            let bw = bradley_roth_threshold(&gray);
            if !has_extra {
                return DynamicImage::ImageLuma8(bw);
            }
            DynamicImage::ImageLuma8(bw).to_rgb8()
        }
    };

    if params.noise_reduction > 1e-4 {
        working = denoise_rgb(&working, params.noise_reduction);
    }
    if params.shadow_removal {
        apply_shadow_removal(&mut working, params.shadow_strength);
    }
    if params.background_removal {
        apply_background_removal(&mut working);
    }
    if params.document_filter {
        working = magic_color(&working);
    }
    if params.auto_enhance {
        apply_auto_levels_rgb(&mut working);
    }
    if params.exposure.abs() >= 1e-4 {
        let factor = 2.0f32.powf(params.exposure.clamp(-1.5, 1.5));
        let mut lut = [0u8; 256];
        for (i, slot) in lut.iter_mut().enumerate() {
            *slot = ((i as f32) * factor).round().clamp(0.0, 255.0) as u8;
        }
        working.as_mut().par_chunks_mut(16384).for_each(|chunk| {
            for v in chunk {
                *v = lut[*v as usize];
            }
        });
    }
    if params.white_balance.abs() >= 1e-4 {
        let wb = params.white_balance.clamp(-1.0, 1.0);
        let r_gain = 1.0 + wb * 0.18;
        let b_gain = 1.0 - wb * 0.18;
        let mut r_lut = [0u8; 256];
        let mut b_lut = [0u8; 256];
        for i in 0..256 {
            r_lut[i] = ((i as f32) * r_gain).round().clamp(0.0, 255.0) as u8;
            b_lut[i] = ((i as f32) * b_gain).round().clamp(0.0, 255.0) as u8;
        }
        working.as_mut().par_chunks_mut(3 * 4096).for_each(|chunk| {
            for px in chunk.as_chunks_mut::<3>().0 {
                px[0] = r_lut[px[0] as usize];
                px[2] = b_lut[px[2] as usize];
            }
        });
    }
    if params.saturation.abs() >= 1e-4 {
        let sat = (1.0 + params.saturation).clamp(0.0, 2.5);
        working.as_mut().par_chunks_mut(3 * 4096).for_each(|chunk| {
            for px in chunk.as_chunks_mut::<3>().0 {
                let r = px[0] as f32;
                let g = px[1] as f32;
                let b = px[2] as f32;
                let luma = 0.299 * r + 0.587 * g + 0.114 * b;
                px[0] = (luma + (r - luma) * sat).round().clamp(0.0, 255.0) as u8;
                px[1] = (luma + (g - luma) * sat).round().clamp(0.0, 255.0) as u8;
                px[2] = (luma + (b - luma) * sat).round().clamp(0.0, 255.0) as u8;
            }
        });
    }

    if matches!(params.preset, EnhancePreset::Original | EnhancePreset::MagicColor) {
        apply_bc_rgb(&mut working, params.brightness, params.contrast);
        if params.sharpness > 1e-4 {
            working = unsharp_mask_rgb(&working, params.sharpness);
        }
    }

    DynamicImage::ImageRgb8(working)
}

/// Creates a downscaled proxy image with its longest dimension capped at `max_dim`.
pub fn make_proxy(img: &DynamicImage, max_dim: u32) -> DynamicImage {
    resize_fit_max(img, max_dim)
}

/// Warps, deskews, and rotates an in-memory image without running color enhancement.
pub fn warp_and_orient_image(img: &DynamicImage, page: &ScannedPage) -> DynamicImage {
    let warped = warp_perspective(img, page.corners);
    let deskewed = deskew_image(&warped);
    match page.rotation_deg % 360 {
        90 => deskewed.rotate90(),
        180 => deskewed.rotate180(),
        270 => deskewed.rotate270(),
        _ => deskewed,
    }
}

/// Warps, deskews, rotates, and enhances an already-decoded image without disk I/O.
pub fn process_page_from_image(img: &DynamicImage, page: &ScannedPage) -> DynamicImage {
    let oriented = warp_and_orient_image(img, page);
    enhance_image(&oriented, &page.params)
}

/// Loads, warps, deskews, rotates, and enhances a single scanned page at full resolution.
pub fn process_page_full(page: &ScannedPage) -> Result<DynamicImage, String> {
    let img = load_image_oriented(&page.path)?;
    Ok(process_page_from_image(&img, page))
}

fn morph_rgb(img: &RgbImage, radius: i32, dilate: bool) -> RgbImage {
    let (w, h) = img.dimensions();
    let wi = w as i32;
    let hi = h as i32;
    let src = img.as_raw();
    let mut horiz = vec![0u8; src.len()];
    let mut out = vec![0u8; src.len()];
    let init = if dilate { 0u8 } else { 255u8 };

    for y in 0..hi {
        let row_off = (y * wi) as usize * 3;
        for x in 0..wi {
            let x0 = (x - radius).max(0);
            let x1 = (x + radius).min(wi - 1);
            let mut acc = [init; 3];
            for nx in x0..=x1 {
                let idx = row_off + (nx as usize) * 3;
                for c in 0..3 {
                    acc[c] = if dilate {
                        acc[c].max(src[idx + c])
                    } else {
                        acc[c].min(src[idx + c])
                    };
                }
            }
            let dst_idx = row_off + (x as usize) * 3;
            horiz[dst_idx..dst_idx + 3].copy_from_slice(&acc);
        }
    }

    for y in 0..hi {
        let y0 = (y - radius).max(0);
        let y1 = (y + radius).min(hi - 1);
        for x in 0..wi {
            let mut acc = [init; 3];
            for ny in y0..=y1 {
                let idx = ((ny * wi + x) as usize) * 3;
                for c in 0..3 {
                    acc[c] = if dilate {
                        acc[c].max(horiz[idx + c])
                    } else {
                        acc[c].min(horiz[idx + c])
                    };
                }
            }
            let dst_idx = ((y * wi + x) as usize) * 3;
            out[dst_idx..dst_idx + 3].copy_from_slice(&acc);
        }
    }
    ImageBuffer::from_raw(w, h, out).expect("morph_rgb buffer size mismatch")
}

fn morph_gray(img: &GrayImage, radius: i32, dilate: bool) -> GrayImage {
    let (w, h) = img.dimensions();
    let wi = w as i32;
    let hi = h as i32;
    let src = img.as_raw();
    let mut horiz = vec![0u8; src.len()];
    let mut out = vec![0u8; src.len()];
    let init = if dilate { 0u8 } else { 255u8 };

    for y in 0..hi {
        let row_off = (y * wi) as usize;
        for x in 0..wi {
            let x0 = (x - radius).max(0);
            let x1 = (x + radius).min(wi - 1);
            let mut acc = init;
            for nx in x0..=x1 {
                let v = src[row_off + nx as usize];
                acc = if dilate { acc.max(v) } else { acc.min(v) };
            }
            horiz[row_off + x as usize] = acc;
        }
    }

    for y in 0..hi {
        let y0 = (y - radius).max(0);
        let y1 = (y + radius).min(hi - 1);
        for x in 0..wi {
            let mut acc = init;
            for ny in y0..=y1 {
                let v = horiz[(ny * wi + x) as usize];
                acc = if dilate { acc.max(v) } else { acc.min(v) };
            }
            out[(y * wi + x) as usize] = acc;
        }
    }
    ImageBuffer::from_raw(w, h, out).expect("morph_gray buffer size mismatch")
}

fn dilate_max_rgb(img: &RgbImage, radius: i32) -> RgbImage {
    morph_rgb(img, radius, true)
}

fn erode_min_rgb(img: &RgbImage, radius: i32) -> RgbImage {
    morph_rgb(img, radius, false)
}

fn dilate_max_gray(img: &GrayImage, radius: i32) -> GrayImage {
    morph_gray(img, radius, true)
}

fn erode_min_gray(img: &GrayImage, radius: i32) -> GrayImage {
    morph_gray(img, radius, false)
}

fn fit_256_dims(w: u32, h: u32) -> (u32, u32) {
    let scale = (256.0 / w.max(1) as f32).min(256.0 / h.max(1) as f32);
    (
        ((w as f32) * scale).round().max(1.0) as u32,
        ((h as f32) * scale).round().max(1.0) as u32,
    )
}

fn estimate_background_rgb(img: &RgbImage) -> RgbImage {
    let (w, h) = img.dimensions();
    let needs_resize = w > 256 || h > 256;
    let small = if needs_resize {
        let (sw, sh) = fit_256_dims(w, h);
        simd_resize_rgb(img, sw, sh, FilterType::Bilinear)
    } else {
        img.clone()
    };
    // Morphological closing prevents bright center from bleeding into shadowed corners.
    let dilated = dilate_max_rgb(&small, 4);
    let closed = erode_min_rgb(&dilated, 3);
    let blurred = image::imageops::blur(&closed, 4.5);
    if needs_resize {
        simd_resize_rgb(&blurred, w, h, FilterType::Bilinear)
    } else {
        blurred
    }
}

fn estimate_background_gray(img: &GrayImage) -> GrayImage {
    let (w, h) = img.dimensions();
    let needs_resize = w > 256 || h > 256;
    let small = if needs_resize {
        let (sw, sh) = fit_256_dims(w, h);
        simd_resize_luma(img, sw, sh, FilterType::Bilinear)
    } else {
        img.clone()
    };
    // Morphological closing prevents bright center from bleeding into shadowed corners.
    let dilated = dilate_max_gray(&small, 4);
    let closed = erode_min_gray(&dilated, 3);
    let blurred = image::imageops::blur(&closed, 4.5);
    if needs_resize {
        simd_resize_luma(&blurred, w, h, FilterType::Bilinear)
    } else {
        blurred
    }
}

fn percentile_from_hist(hist: &[u32; 256], total: u32, pct: f32) -> u8 {
    let target = ((total as f32) * pct).round().max(1.0) as u32;
    let mut acc = 0u32;
    for (val, &count) in hist.iter().enumerate() {
        acc += count;
        if acc >= target {
            return val as u8;
        }
    }
    255
}

fn magic_color(img: &RgbImage) -> RgbImage {
    let (w, h) = img.dimensions();
    let bg = estimate_background_rgb(img);
    let src = img.as_raw();
    let bg_raw = bg.as_raw();
    let mut norm = vec![0u8; src.len()];

    let hists = norm
        .par_chunks_mut(3 * 4096)
        .enumerate()
        .fold(
            || [[0u32; 256]; 3],
            |mut acc, (chunk_idx, out_chunk)| {
                let offset = chunk_idx * 3 * 4096;
                let src_slice = &src[offset..offset + out_chunk.len()];
                let bg_slice = &bg_raw[offset..offset + out_chunk.len()];
                for ((out_px, src_px), bg_px) in out_chunk
                    .as_chunks_mut::<3>()
                    .0
                    .iter_mut()
                    .zip(src_slice.as_chunks::<3>().0.iter())
                    .zip(bg_slice.as_chunks::<3>().0.iter())
                {
                    for c in 0..3 {
                        let b = bg_px[c].max(1) as f32;
                        let v = ((src_px[c] as f32 / b) * 255.0).round().clamp(0.0, 255.0) as u8;
                        out_px[c] = v;
                        acc[c][v as usize] += 1;
                    }
                }
                acc
            },
        )
        .reduce(
            || [[0u32; 256]; 3],
            |mut a, b| {
                for c in 0..3 {
                    for i in 0..256 {
                        a[c][i] += b[c][i];
                    }
                }
                a
            },
        );

    let total = w * h;
    let wp = [
        (percentile_from_hist(&hists[0], total, 0.90) as f32).clamp(215.0, 236.0),
        (percentile_from_hist(&hists[1], total, 0.90) as f32).clamp(215.0, 236.0),
        (percentile_from_hist(&hists[2], total, 0.90) as f32).clamp(215.0, 236.0),
    ];
    let black_point = 16.0f32;
    let sat = 1.15f32;

    let mut lut = [[0.0f32; 256]; 3];
    for c in 0..3 {
        let span = (wp[c] - black_point).max(1.0);
        for (v, slot) in lut[c].iter_mut().enumerate() {
            *slot = (((v as f32 - black_point) / span).clamp(0.0, 1.0)).powf(1.15) * 255.0;
        }
    }

    norm.par_chunks_mut(3 * 4096).for_each(|chunk| {
        for px in chunk.as_chunks_mut::<3>().0 {
            let r = lut[0][px[0] as usize];
            let g = lut[1][px[1] as usize];
            let b = lut[2][px[2] as usize];

            let luma = 0.299 * r + 0.587 * g + 0.114 * b;
            let chroma = r.max(g).max(b) - r.min(g).min(b);

            if luma > 235.0 && chroma < 28.0 {
                px[0] = 255;
                px[1] = 255;
                px[2] = 255;
            } else {
                px[0] = (luma + sat * (r - luma)).round().clamp(0.0, 255.0) as u8;
                px[1] = (luma + sat * (g - luma)).round().clamp(0.0, 255.0) as u8;
                px[2] = (luma + sat * (b - luma)).round().clamp(0.0, 255.0) as u8;
            }
        }
    });

    ImageBuffer::<Rgb<u8>, Vec<u8>>::from_raw(w, h, norm).expect("magic_color buffer size mismatch")
}

fn grayscale_crisp(img: &GrayImage) -> GrayImage {
    let (w, h) = img.dimensions();
    let bg = estimate_background_gray(img);
    let src = img.as_raw();
    let bg_raw = bg.as_raw();
    let mut norm = vec![0u8; src.len()];
    let hist = norm
        .par_chunks_mut(16384)
        .enumerate()
        .fold(
            || [0u32; 256],
            |mut acc, (chunk_idx, out_chunk)| {
                let offset = chunk_idx * 16384;
                let src_slice = &src[offset..offset + out_chunk.len()];
                let bg_slice = &bg_raw[offset..offset + out_chunk.len()];
                for ((out_v, &s), &b) in out_chunk.iter_mut().zip(src_slice).zip(bg_slice) {
                    let v = ((s as f32 / b.max(1) as f32) * 255.0)
                        .round()
                        .clamp(0.0, 255.0) as u8;
                    *out_v = v;
                    acc[v as usize] += 1;
                }
                acc
            },
        )
        .reduce(
            || [0u32; 256],
            |mut a, b| {
                for i in 0..256 {
                    a[i] += b[i];
                }
                a
            },
        );

    let total = w * h;
    let p_low = (percentile_from_hist(&hist, total, 0.02) as f32).min(40.0);
    let white_point = (percentile_from_hist(&hist, total, 0.90) as f32).clamp(215.0, 236.0);
    let span = (white_point - p_low).max(1.0);

    let mut lut = [0u8; 256];
    for (i, slot) in lut.iter_mut().enumerate() {
        let t = ((i as f32 - p_low) / span).clamp(0.0, 1.0);
        *slot = (t.powf(1.12) * 255.0).round().clamp(0.0, 255.0) as u8;
    }

    norm.par_chunks_mut(16384).for_each(|chunk| {
        for v in chunk {
            *v = lut[*v as usize];
        }
    });

    ImageBuffer::<Luma<u8>, Vec<u8>>::from_raw(w, h, norm)
        .expect("grayscale_crisp buffer size mismatch")
}

/// Bradley-Roth local adaptive thresholding using an O(W*H) integral image.
fn bradley_roth_threshold(img: &GrayImage) -> GrayImage {
    let (w, h) = img.dimensions();
    let wu = w as usize;
    let hu = h as usize;
    let src = img.as_raw();

    let stride = wu + 1;
    let mut integral = vec![0u64; (hu + 1) * stride];
    for y in 0..hu {
        let mut row_sum = 0u64;
        let row_off = y * wu;
        let int_prev = y * stride;
        let int_curr = (y + 1) * stride;
        for x in 0..wu {
            row_sum += src[row_off + x] as u64;
            integral[int_curr + x + 1] = integral[int_prev + x + 1] + row_sum;
        }
    }

    let win = ((wu.min(hu) / 16) | 1).clamp(15, 65);
    let r = (win / 2) as isize;
    let t = 0.15f64;
    let factor = 1.0 - t;
    let mut out = vec![255u8; wu * hu];

    out.par_chunks_mut(wu).enumerate().for_each(|(y, out_row)| {
        let y0 = (y as isize - r).max(0) as usize;
        let y1 = (y as isize + r).min(hu as isize - 1) as usize;
        let row_src = &src[y * wu..(y + 1) * wu];
        let y0_off = y0 * stride;
        let y1_off = (y1 + 1) * stride;
        let row_h = (y1 - y0 + 1) as f64;
        for (x, dst) in out_row.iter_mut().enumerate() {
            let x0 = (x as isize - r).max(0) as usize;
            let x1 = (x as isize + r).min(wu as isize - 1) as usize;

            let count = ((x1 - x0 + 1) as f64) * row_h;
            let sum = integral[y1_off + (x1 + 1)]
                + integral[y0_off + x0]
                - integral[y0_off + (x1 + 1)]
                - integral[y1_off + x0];

            let px = row_src[x] as f64;
            *dst = if px * count < (sum as f64) * factor {
                0
            } else {
                255
            };
        }
    });

    ImageBuffer::<Luma<u8>, Vec<u8>>::from_raw(w, h, out)
        .expect("bradley_roth buffer size mismatch")
}

fn build_bc_lut(brightness: f32, contrast: f32) -> [u8; 256] {
    let b_off = brightness * 255.0;
    let mut lut = [0u8; 256];
    for (i, slot) in lut.iter_mut().enumerate() {
        *slot = (((i as f32 - 128.0) * contrast + 128.0 + b_off)
            .round()
            .clamp(0.0, 255.0)) as u8;
    }
    lut
}

fn apply_bc_rgb(img: &mut RgbImage, brightness: f32, contrast: f32) {
    if brightness.abs() < 1e-4 && (contrast - 1.0).abs() < 1e-4 {
        return;
    }
    let lut = build_bc_lut(brightness, contrast);
    img.as_mut().par_chunks_mut(16384).for_each(|chunk| {
        for v in chunk {
            *v = lut[*v as usize];
        }
    });
}

fn apply_bc_gray(img: &mut GrayImage, brightness: f32, contrast: f32) {
    if brightness.abs() < 1e-4 && (contrast - 1.0).abs() < 1e-4 {
        return;
    }
    let lut = build_bc_lut(brightness, contrast);
    img.as_mut().par_chunks_mut(16384).for_each(|chunk| {
        for v in chunk {
            *v = lut[*v as usize];
        }
    });
}

fn unsharp_mask_rgb(img: &RgbImage, amount: f32) -> RgbImage {
    let blurred = image::imageops::blur(img, 1.2);
    let src = img.as_raw();
    let blur_raw = blurred.as_raw();
    let mut out = vec![0u8; src.len()];
    out.par_chunks_mut(16384).enumerate().for_each(|(idx, chunk)| {
        let offset = idx * 16384;
        let s_slice = &src[offset..offset + chunk.len()];
        let b_slice = &blur_raw[offset..offset + chunk.len()];
        for ((dst, &s), &b) in chunk.iter_mut().zip(s_slice).zip(b_slice) {
            let sf = s as f32;
            let bf = b as f32;
            *dst = (sf + amount * (sf - bf)).round().clamp(0.0, 255.0) as u8;
        }
    });
    ImageBuffer::<Rgb<u8>, Vec<u8>>::from_raw(img.width(), img.height(), out)
        .expect("unsharp_mask_rgb buffer size mismatch")
}

fn unsharp_mask_gray(img: &GrayImage, amount: f32) -> GrayImage {
    let blurred = image::imageops::blur(img, 1.2);
    let src = img.as_raw();
    let blur_raw = blurred.as_raw();
    let mut out = vec![0u8; src.len()];
    out.par_chunks_mut(16384).enumerate().for_each(|(idx, chunk)| {
        let offset = idx * 16384;
        let s_slice = &src[offset..offset + chunk.len()];
        let b_slice = &blur_raw[offset..offset + chunk.len()];
        for ((dst, &s), &b) in chunk.iter_mut().zip(s_slice).zip(b_slice) {
            let sf = s as f32;
            let bf = b as f32;
            *dst = (sf + amount * (sf - bf)).round().clamp(0.0, 255.0) as u8;
        }
    });
    ImageBuffer::<Luma<u8>, Vec<u8>>::from_raw(img.width(), img.height(), out)
        .expect("unsharp_mask_gray buffer size mismatch")
}

fn denoise_rgb(img: &RgbImage, strength: f32) -> RgbImage {
    let blend = strength.clamp(0.0, 1.0);
    let keep = 1.0 - blend;
    let blurred = image::imageops::blur(img, 0.8 + blend * 1.4);
    let src = img.as_raw();
    let blur_raw = blurred.as_raw();
    let mut out = vec![0u8; src.len()];
    out.par_chunks_mut(16384).enumerate().for_each(|(idx, chunk)| {
        let offset = idx * 16384;
        let s_slice = &src[offset..offset + chunk.len()];
        let b_slice = &blur_raw[offset..offset + chunk.len()];
        for ((dst, &s), &b) in chunk.iter_mut().zip(s_slice).zip(b_slice) {
            *dst = ((s as f32) * keep + (b as f32) * blend)
                .round()
                .clamp(0.0, 255.0) as u8;
        }
    });
    ImageBuffer::from_raw(img.width(), img.height(), out).expect("denoise_rgb mismatch")
}

fn apply_shadow_removal(img: &mut RgbImage, strength: f32) {
    let s = strength.clamp(0.0, 1.0);
    if s <= 1e-4 {
        return;
    }
    let keep = 1.0 - s;
    let bg = estimate_background_rgb(img);
    let bg_raw = bg.as_raw();
    img.as_mut()
        .par_chunks_mut(3 * 4096)
        .enumerate()
        .for_each(|(idx, chunk)| {
            let offset = idx * 3 * 4096;
            let bg_slice = &bg_raw[offset..offset + chunk.len()];
            for (px, b_px) in chunk
                .as_chunks_mut::<3>()
                .0
                .iter_mut()
                .zip(bg_slice.as_chunks::<3>().0.iter())
            {
                for c in 0..3 {
                    let orig = px[c] as f32;
                    let norm = (orig / (b_px[c].max(1) as f32)) * 255.0;
                    px[c] = (orig * keep + norm * s).round().clamp(0.0, 255.0) as u8;
                }
            }
        });
}

fn apply_background_removal(img: &mut RgbImage) {
    let bg = estimate_background_rgb(img);
    let bg_raw = bg.as_raw();
    img.as_mut()
        .par_chunks_mut(3 * 4096)
        .enumerate()
        .for_each(|(idx, chunk)| {
            let offset = idx * 3 * 4096;
            let bg_slice = &bg_raw[offset..offset + chunk.len()];
            for (px, b_px) in chunk
                .as_chunks_mut::<3>()
                .0
                .iter_mut()
                .zip(bg_slice.as_chunks::<3>().0.iter())
            {
                let diff = (b_px[0] as i32 - px[0] as i32).abs()
                    + (b_px[1] as i32 - px[1] as i32).abs()
                    + (b_px[2] as i32 - px[2] as i32).abs();
                let luma = 0.299 * (px[0] as f32) + 0.587 * (px[1] as f32) + 0.114 * (px[2] as f32);
                if diff < 45 && luma > 155.0 {
                    px[0] = 255;
                    px[1] = 255;
                    px[2] = 255;
                }
            }
        });
}

fn apply_auto_levels_rgb(img: &mut RgbImage) {
    let (w, h) = img.dimensions();
    let total = w * h;
    if total == 0 {
        return;
    }
    let hist = img
        .as_raw()
        .par_chunks(3 * 4096)
        .fold(
            || [0u32; 256],
            |mut acc, chunk| {
                for px in chunk.as_chunks::<3>().0 {
                    let luma = (0.299 * px[0] as f32 + 0.587 * px[1] as f32 + 0.114 * px[2] as f32)
                        .round()
                        .clamp(0.0, 255.0) as usize;
                    acc[luma] += 1;
                }
                acc
            },
        )
        .reduce(
            || [0u32; 256],
            |mut a, b| {
                for i in 0..256 {
                    a[i] += b[i];
                }
                a
            },
        );
    let low = percentile_from_hist(&hist, total, 0.02) as f32;
    let high = (percentile_from_hist(&hist, total, 0.98) as f32).max(low + 16.0);
    let scale = 255.0 / (high - low);
    let mut lut = [0u8; 256];
    for (i, slot) in lut.iter_mut().enumerate() {
        *slot = (((i as f32) - low) * scale).round().clamp(0.0, 255.0) as u8;
    }
    img.as_mut().par_chunks_mut(16384).for_each(|chunk| {
        for v in chunk {
            *v = lut[*v as usize];
        }
    });
}
