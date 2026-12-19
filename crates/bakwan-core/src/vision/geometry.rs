use std::path::Path;

use image::{DynamicImage, GenericImageView, ImageBuffer, ImageDecoder, ImageReader, Luma, Rgb, Rgba};
use imageproc::contours::find_contours;
use imageproc::contrast::otsu_level;
use imageproc::distance_transform::Norm;
use imageproc::edges::canny;
use imageproc::geometry::convex_hull;
use imageproc::morphology::{dilate, erode};
use imageproc::point::Point;
use nalgebra::{Matrix3, SMatrix, SVector};
use rayon::prelude::*;

use crate::vision::simd::resize_fit_max;

/// Orders 4 corners deterministically as [TL, TR, BR, BL].
pub fn order_corners(pts: [[f32; 2]; 4]) -> [[f32; 2]; 4] {
    let mut tl_idx = 0;
    let mut min_sum = f32::INFINITY;
    for (i, p) in pts.iter().enumerate() {
        let s = p[0] + p[1];
        if s < min_sum {
            min_sum = s;
            tl_idx = i;
        }
    }

    let mut br_idx = (tl_idx + 1) % 4;
    let mut max_sum = f32::NEG_INFINITY;
    for (i, p) in pts.iter().enumerate() {
        if i == tl_idx {
            continue;
        }
        let s = p[0] + p[1];
        if s > max_sum {
            max_sum = s;
            br_idx = i;
        }
    }

    let mut rem = [0usize; 2];
    let mut k = 0;
    for i in 0..4 {
        if i != tl_idx && i != br_idx {
            rem[k] = i;
            k += 1;
        }
    }

    let (a, b) = (rem[0], rem[1]);
    let diff_a = pts[a][0] - pts[a][1];
    let diff_b = pts[b][0] - pts[b][1];
    let (tr_idx, bl_idx) = if diff_a >= diff_b { (a, b) } else { (b, a) };

    [pts[tl_idx], pts[tr_idx], pts[br_idx], pts[bl_idx]]
}

fn inset_fallback(w: f32, h: f32) -> [[f32; 2]; 4] {
    let mx = w * 0.02;
    let my = h * 0.02;
    [[mx, my], [w - mx, my], [w - mx, h - my], [mx, h - my]]
}

fn quad_area(pts: &[Point<i32>]) -> f64 {
    let n = pts.len();
    let mut area = 0.0f64;
    for i in 0..n {
        let j = (i + 1) % n;
        area += (pts[i].x as f64) * (pts[j].y as f64) - (pts[j].x as f64) * (pts[i].y as f64);
    }
    area.abs() * 0.5
}

fn collect_chain(pts: &[Point<i32>], start: usize, end: usize) -> Vec<Point<i32>> {
    let n = pts.len();
    let mut out = Vec::new();
    let mut idx = start;
    loop {
        out.push(pts[idx]);
        if idx == end || out.len() > n {
            break;
        }
        idx = (idx + 1) % n;
    }
    out
}

fn split_into_4_chains(pts: &[Point<i32>], corners: [Point<i32>; 4]) -> Option<[Vec<Point<i32>>; 4]> {
    let n = pts.len();
    if n < 4 {
        return None;
    }
    let mut oriented = pts.to_vec();
    let mut signed = 0.0f64;
    for i in 0..n {
        let j = (i + 1) % n;
        signed += (oriented[i].x as f64) * (oriented[j].y as f64)
            - (oriented[j].x as f64) * (oriented[i].y as f64);
    }
    if signed < 0.0 {
        oriented.reverse();
    }

    let i_tl = oriented.iter().position(|&p| p == corners[0])?;
    let i_tr = oriented.iter().position(|&p| p == corners[1])?;
    let i_br = oriented.iter().position(|&p| p == corners[2])?;
    let i_bl = oriented.iter().position(|&p| p == corners[3])?;

    let o_tr = (i_tr + n - i_tl) % n;
    let o_br = (i_br + n - i_tl) % n;
    let o_bl = (i_bl + n - i_tl) % n;
    if !(0 < o_tr && o_tr < o_br && o_br < o_bl) {
        return None;
    }

    Some([
        collect_chain(&oriented, i_tl, i_tr),
        collect_chain(&oriented, i_tr, i_br),
        collect_chain(&oriented, i_br, i_bl),
        collect_chain(&oriented, i_bl, i_tl),
    ])
}

fn fit_line_tls_weighted(pts: &[Point<i32>], weights: &[f64]) -> Option<(f32, f32, f32)> {
    let mut w_sum = 0.0f64;
    let mut mx = 0.0f64;
    let mut my = 0.0f64;
    for (p, &w) in pts.iter().zip(weights.iter()) {
        w_sum += w;
        mx += w * p.x as f64;
        my += w * p.y as f64;
    }
    if w_sum <= 1e-9 {
        return None;
    }
    mx /= w_sum;
    my /= w_sum;

    let mut cxx = 0.0f64;
    let mut cxy = 0.0f64;
    let mut cyy = 0.0f64;
    for (p, &w) in pts.iter().zip(weights.iter()) {
        let dx = p.x as f64 - mx;
        let dy = p.y as f64 - my;
        cxx += w * dx * dx;
        cxy += w * dx * dy;
        cyy += w * dy * dy;
    }
    if cxx + cyy < 1e-6 {
        return None;
    }

    let trace = cxx + cyy;
    let diff = cxx - cyy;
    let disc = (diff * diff + 4.0 * cxy * cxy).sqrt();
    let lambda_min = 0.5 * (trace - disc);

    let (vx, vy) = if cxy.abs() > 1e-12 {
        let v1 = (lambda_min - cyy, cxy);
        let v2 = (cxy, lambda_min - cxx);
        if v1.0 * v1.0 + v1.1 * v1.1 >= v2.0 * v2.0 + v2.1 * v2.1 {
            v1
        } else {
            v2
        }
    } else if cxx <= cyy {
        (1.0, 0.0)
    } else {
        (0.0, 1.0)
    };

    let norm = (vx * vx + vy * vy).sqrt();
    if norm < 1e-9 {
        return None;
    }
    let a = vx / norm;
    let b = vy / norm;
    let c = a * mx + b * my;
    Some((a as f32, b as f32, c as f32))
}

fn fit_line_huber(pts: &[Point<i32>]) -> Option<(f32, f32, f32)> {
    if pts.len() < 2 {
        return None;
    }
    let mut weights = vec![1.0f64; pts.len()];
    let mut line = None;
    let delta = 2.5f64;
    for iter in 0..3 {
        let (a, b, c) = fit_line_tls_weighted(pts, &weights)?;
        line = Some((a, b, c));
        if iter == 2 {
            break;
        }
        for (i, p) in pts.iter().enumerate() {
            let r = (a as f64 * p.x as f64 + b as f64 * p.y as f64 - c as f64).abs();
            weights[i] = if r <= delta { 1.0 } else { delta / r };
        }
    }
    line
}

/// Loads an image and applies its EXIF orientation metadata if present.
pub fn load_image_oriented(path: &Path) -> Result<DynamicImage, String> {
    let reader = ImageReader::open(path)
        .map_err(|e| format!("failed to open {}: {e}", path.display()))?
        .with_guessed_format()
        .map_err(|e| format!("failed to detect format {}: {e}", path.display()))?;
    let mut decoder = reader
        .into_decoder()
        .map_err(|e| format!("failed to decode {}: {e}", path.display()))?;
    let orientation = decoder.orientation().ok();
    let mut img = DynamicImage::from_decoder(decoder)
        .map_err(|e| format!("failed to read {}: {e}", path.display()))?;
    if let Some(orient) = orientation {
        img.apply_orientation(orient);
    }
    Ok(img)
}

fn quad_area_f32(pts: &[[f32; 2]; 4]) -> f32 {
    let mut area = 0.0f32;
    for i in 0..4 {
        let j = (i + 1) % 4;
        area += pts[i][0] * pts[j][1] - pts[j][0] * pts[i][1];
    }
    area.abs() * 0.5
}

fn intersect_lines(l1: (f32, f32, f32), l2: (f32, f32, f32)) -> Option<[f32; 2]> {
    let (a1, b1, c1) = l1;
    let (a2, b2, c2) = l2;
    let det = a1 * b2 - a2 * b1;
    if det.abs() < 1e-4 {
        return None;
    }
    let x = (c1 * b2 - c2 * b1) / det;
    let y = (a1 * c2 - a2 * c1) / det;
    if x.is_finite() && y.is_finite() {
        Some([x, y])
    } else {
        None
    }
}

fn contour_to_quad(
    contour_pts: &[Point<i32>],
    hull: &[Point<i32>],
    hull_area: f64,
    max_w: f32,
    max_h: f32,
) -> Option<[[f32; 2]; 4]> {
    if hull_area < 1.0 || hull.len() < 4 {
        return None;
    }

    let mut tl = hull[0];
    let mut br = hull[0];
    let mut tr = hull[0];
    let mut bl = hull[0];
    for &p in hull.iter().skip(1) {
        if p.x + p.y < tl.x + tl.y {
            tl = p;
        }
        if p.x + p.y > br.x + br.y {
            br = p;
        }
        if p.x - p.y > tr.x - tr.y {
            tr = p;
        }
        if p.x - p.y < bl.x - bl.y {
            bl = p;
        }
    }

    let extreme_fallback = order_corners([
        [tl.x as f32, tl.y as f32],
        [tr.x as f32, tr.y as f32],
        [br.x as f32, br.y as f32],
        [bl.x as f32, bl.y as f32],
    ]);
    if quad_area_f32(&extreme_fallback) < 1.0 {
        return None;
    }

    let sw_i = max_w.round() as i32;
    let sh_i = max_h.round() as i32;
    let chains = split_into_4_chains(contour_pts, [tl, tr, br, bl])
        .or_else(|| split_into_4_chains(hull, [tl, tr, br, bl]));

    let Some([top_c, right_c, bottom_c, left_c]) = chains else {
        return Some(extreme_fallback);
    };

    let fit_side = |chain: &[Point<i32>]| -> Option<(f32, f32, f32)> {
        let interior: Vec<Point<i32>> = chain
            .iter()
            .copied()
            .filter(|p| !(p.x <= 1 || p.x >= sw_i - 2 || p.y <= 1 || p.y >= sh_i - 2))
            .collect();
        let pts = if interior.len() >= 8 && interior.len() * 2 >= chain.len() {
            &interior
        } else {
            chain
        };
        fit_line_huber(pts)
    };

    let (Some(l_top), Some(l_right), Some(l_bottom), Some(l_left)) = (
        fit_side(&top_c),
        fit_side(&right_c),
        fit_side(&bottom_c),
        fit_side(&left_c),
    ) else {
        return Some(extreme_fallback);
    };

    let (Some(p_tl), Some(p_tr), Some(p_br), Some(p_bl)) = (
        intersect_lines(l_top, l_left),
        intersect_lines(l_top, l_right),
        intersect_lines(l_right, l_bottom),
        intersect_lines(l_bottom, l_left),
    ) else {
        return Some(extreme_fallback);
    };

    let clamped = order_corners([
        [p_tl[0].clamp(0.0, max_w), p_tl[1].clamp(0.0, max_h)],
        [p_tr[0].clamp(0.0, max_w), p_tr[1].clamp(0.0, max_h)],
        [p_br[0].clamp(0.0, max_w), p_br[1].clamp(0.0, max_h)],
        [p_bl[0].clamp(0.0, max_w), p_bl[1].clamp(0.0, max_h)],
    ]);

    if quad_area_f32(&clamped) < (hull_area as f32) * 0.80 {
        return Some(extreme_fallback);
    }
    Some(clamped)
}

fn is_sane_document_quad(q: &[[f32; 2]; 4]) -> bool {
    let min_cos = 45f32.to_radians().cos();
    for i in 0..4 {
        let a = q[i];
        let b = q[(i + 1) % 4];
        let c = q[(i + 2) % 4];
        let ab = [b[0] - a[0], b[1] - a[1]];
        let bc = [c[0] - b[0], c[1] - b[1]];
        let cross = ab[0] * bc[1] - ab[1] * bc[0];
        if cross <= 0.0 {
            return false;
        }
        let u = [a[0] - b[0], a[1] - b[1]];
        let len_u = (u[0] * u[0] + u[1] * u[1]).sqrt();
        let len_v = (bc[0] * bc[0] + bc[1] * bc[1]).sqrt();
        if len_u < 1.0 || len_v < 1.0 {
            return false;
        }
        let cos_theta = (u[0] * bc[0] + u[1] * bc[1]) / (len_u * len_v);
        if cos_theta.abs() > min_cos {
            return false;
        }
    }
    let top = dist(q[0], q[1]);
    let right = dist(q[1], q[2]);
    let bottom = dist(q[2], q[3]);
    let left = dist(q[3], q[0]);
    let h_ratio = top.min(bottom) / top.max(bottom).max(1.0);
    let v_ratio = left.min(right) / left.max(right).max(1.0);
    h_ratio >= 0.45 && v_ratio >= 0.45
}

fn compute_signed_sobel(buf: &ImageBuffer<Luma<u8>, Vec<u8>>) -> (Vec<i16>, Vec<i16>, Vec<u8>) {
    let (sw, sh) = buf.dimensions();
    let w = sw as usize;
    let h = sh as usize;
    let raw = buf.as_raw();
    let mut gx_out = vec![0i16; w * h];
    let mut gy_out = vec![0i16; w * h];
    let mut grad = vec![0u8; w * h];
    if w < 3 || h < 3 {
        return (gx_out, gy_out, grad);
    }
    for y in 1..h - 1 {
        let r0 = (y - 1) * w;
        let r1 = y * w;
        let r2 = (y + 1) * w;
        for x in 1..w - 1 {
            let tl = raw[r0 + x - 1] as i32;
            let tc = raw[r0 + x] as i32;
            let tr = raw[r0 + x + 1] as i32;
            let ml = raw[r1 + x - 1] as i32;
            let mr = raw[r1 + x + 1] as i32;
            let bl = raw[r2 + x - 1] as i32;
            let bc = raw[r2 + x] as i32;
            let br = raw[r2 + x + 1] as i32;
            let gx = -tl + tr - 2 * ml + 2 * mr - bl + br;
            let gy = -tl - 2 * tc - tr + bl + 2 * bc + br;
            let idx = r1 + x;
            gx_out[idx] = gx.clamp(i16::MIN as i32, i16::MAX as i32) as i16;
            gy_out[idx] = gy.clamp(i16::MIN as i32, i16::MAX as i32) as i16;
            grad[idx] = ((gx.abs() + gy.abs()) >> 2).min(255) as u8;
        }
    }
    (gx_out, gy_out, grad)
}

fn build_paper_likelihood_map(
    rgb: &image::RgbImage,
    score_raw: &[u8],
    paper_ref: u8,
) -> Vec<u8> {
    let (sw, sh) = rgb.dimensions();
    let w = sw as usize;
    let h = sh as usize;
    let n = w * h;
    let raw = rgb.as_raw();
    if n == 0 || raw.len() < n * 3 {
        return score_raw.to_vec();
    }

    // Estimate actual paper RGB from bright neutral pixels in the central 25%..75% box.
    let x0 = w / 4;
    let x1 = (w * 3 / 4).max(x0 + 1);
    let y0 = h / 4;
    let y1 = (h * 3 / 4).max(y0 + 1);
    let min_white = paper_ref.saturating_sub(28);
    let mut sum_r = 0u64;
    let mut sum_g = 0u64;
    let mut sum_b = 0u64;
    let mut cnt = 0u64;
    for y in y0..y1 {
        for x in x0..x1 {
            let idx = y * w + x;
            if score_raw[idx] >= min_white {
                let p = idx * 3;
                sum_r += raw[p] as u64;
                sum_g += raw[p + 1] as u64;
                sum_b += raw[p + 2] as u64;
                cnt += 1;
            }
        }
    }
    let (pr, pg, pb) = if cnt >= 24 {
        (
            sum_r as f32 / cnt as f32,
            sum_g as f32 / cnt as f32,
            sum_b as f32 / cnt as f32,
        )
    } else {
        let p_f = paper_ref as f32;
        (p_f, p_f, p_f)
    };
    let pl = 0.299 * pr + 0.587 * pg + 0.114 * pb;
    let cr = pr - pl;
    let cg = pg - pl;
    let cb = pb - pl;

    let dark_thresh = (paper_ref as f32 * 0.48).max(32.0);
    let mut dark_bin = vec![0u8; n];
    for (i, chunk) in raw.as_chunks::<3>().0.iter().enumerate() {
        let luma = 0.299 * chunk[0] as f32 + 0.587 * chunk[1] as f32 + 0.114 * chunk[2] as f32;
        if luma < dark_thresh {
            dark_bin[i] = 255;
        }
    }
    let local_dark = box_blur_separable(&dark_bin, w, h, 6);
    let pref_f = (paper_ref as f32).max(40.0);

    raw.as_chunks::<3>()
        .0
        .par_iter()
        .enumerate()
        .map(|(i, chunk)| {
            let r = chunk[0] as f32;
            let g = chunk[1] as f32;
            let b = chunk[2] as f32;
            let luma = 0.299 * r + 0.587 * g + 0.114 * b;
            let chroma_dist =
                ((r - luma) - cr).abs() + ((g - luma) - cg).abs() + ((b - luma) - cb).abs();
            let chroma_pen = (chroma_dist - 10.0).max(0.0) * 4.5;
            let luma_score = if luma >= pref_f * 0.85 {
                255.0
            } else if luma >= pref_f * 0.48 {
                let t = (luma - pref_f * 0.48) / (pref_f * 0.37).max(1.0);
                140.0 + t * 115.0
            } else {
                (luma / (pref_f * 0.48).max(1.0)) * 115.0
            };
            let dark_frac = local_dark[i] / 255.0;
            let clutter_pen = (dark_frac - 0.18).max(0.0) * 380.0;
            (luma_score - chroma_pen - clutter_pen).clamp(0.0, 255.0) as u8
        })
        .collect()
}

fn point_in_quad(p: [f32; 2], q: &[[f32; 2]; 4]) -> bool {
    for i in 0..4 {
        let a = q[i];
        let b = q[(i + 1) % 4];
        let cross = (b[0] - a[0]) * (p[1] - a[1]) - (b[1] - a[1]) * (p[0] - a[0]);
        if cross < -0.5 {
            return false;
        }
    }
    true
}

struct EdgeEvidence<'a> {
    w: usize,
    h: usize,
    paper_prob: &'a [u8],
    edge_gx: &'a [i16],
    edge_gy: &'a [i16],
    edge_mag: &'a [u8],
    gray_mag: &'a [u8],
}

fn score_quad_v2(q: &[[f32; 2]; 4], ev: &EdgeEvidence<'_>) -> f64 {
    let w = ev.w;
    let h = ev.h;
    if w < 16 || h < 16 {
        return 0.0;
    }

    let mut min_x = w as f32;
    let mut max_x = 0.0f32;
    let mut min_y = h as f32;
    let mut max_y = 0.0f32;
    for p in q {
        min_x = min_x.min(p[0]);
        max_x = max_x.max(p[0]);
        min_y = min_y.min(p[1]);
        max_y = max_y.max(p[1]);
    }
    let x0 = (min_x.floor() as isize).clamp(0, w as isize - 1) as usize;
    let x1 = (max_x.ceil() as isize).clamp(0, w as isize - 1) as usize;
    let y0 = (min_y.floor() as isize).clamp(0, h as isize - 1) as usize;
    let y1 = (max_y.ceil() as isize).clamp(0, h as isize - 1) as usize;

    let mut inside_total = 0usize;
    let mut inside_paper_sum = 0.0f64;
    let mut y = y0;
    while y <= y1 {
        let mut x = x0;
        while x <= x1 {
            if point_in_quad([x as f32 + 0.5, y as f32 + 0.5], q) {
                inside_total += 1;
                inside_paper_sum += ev.paper_prob[y * w + x] as f64 / 255.0;
            }
            x += 8;
        }
        y += 8;
    }
    if inside_total == 0 {
        return 0.0;
    }
    let inside_purity = inside_paper_sum / inside_total as f64;
    if inside_purity < 0.50 {
        return 0.0;
    }

    let cx = (q[0][0] + q[1][0] + q[2][0] + q[3][0]) * 0.25;
    let cy = (q[0][1] + q[1][1] + q[2][1] + q[3][1]) * 0.25;
    let border_lim_x = w.saturating_sub(4) as isize;
    let border_lim_y = h.saturating_sub(4) as isize;

    let mut min_edge_inward = 1.0f64;
    let mut sum_edge_inward = 0.0f64;
    let mut edge_inward_cnt = 0usize;
    let mut min_edge_grad = 1.0f64;
    let mut interior_samples = 0usize;
    let mut grad_supported = 0usize;
    let mut out_valid = 0usize;
    let mut out_sep = 0usize;

    let sample_prob = |px: f32, py: f32| -> Option<u8> {
        let sx = px.round() as isize;
        let sy = py.round() as isize;
        if sx >= 0 && sx < w as isize && sy >= 0 && sy < h as isize {
            Some(ev.paper_prob[sy as usize * w + sx as usize])
        } else {
            None
        }
    };

    for i in 0..4 {
        let a = q[i];
        let b = q[(i + 1) % 4];
        let dx = b[0] - a[0];
        let dy = b[1] - a[1];
        let len = (dx * dx + dy * dy).sqrt().max(1.0);
        let mut inx = -dy / len;
        let mut iny = dx / len;
        if (cx - a[0]) * inx + (cy - a[1]) * iny < 0.0 {
            inx = -inx;
            iny = -iny;
        }

        let mut p3_valid = 0usize;
        let mut p3_sum = 0.0f64;
        let mut p13_valid = 0usize;
        let mut p13_sum = 0.0f64;
        let mut e_samples = 0usize;
        let mut e_grad_hits = 0usize;
        for step in 1..13 {
            let t = step as f32 / 13.0;
            let px = a[0] + dx * t;
            let py = a[1] + dy * t;

            if let Some(v3) = sample_prob(px + inx * 3.0, py + iny * 3.0) {
                p3_valid += 1;
                p3_sum += v3 as f64 / 255.0;
            }
            if let Some(v13) = sample_prob(px + inx * 13.0, py + iny * 13.0) {
                p13_valid += 1;
                p13_sum += v13 as f64 / 255.0;
            }

            let ix = px.round() as isize;
            let iy = py.round() as isize;
            if ix <= 3 || ix >= border_lim_x || iy <= 3 || iy >= border_lim_y {
                continue;
            }
            interior_samples += 1;
            e_samples += 1;
            let mut max_g = 0u8;
            for off in -2..=2 {
                let sx = (px + inx * off as f32).round() as isize;
                let sy = (py + iny * off as f32).round() as isize;
                if sx >= 0 && sx < w as isize && sy >= 0 && sy < h as isize {
                    let g = ev.edge_mag[sy as usize * w + sx as usize];
                    if g > max_g {
                        max_g = g;
                    }
                }
            }
            if max_g >= 14 {
                grad_supported += 1;
                e_grad_hits += 1;
            }

            let o6 = sample_prob(px - inx * 6.0, py - iny * 6.0);
            let o11 = sample_prob(px - inx * 11.0, py - iny * 11.0);
            if let Some(min_out) = match (o6, o11) {
                (Some(u), Some(v)) => Some(u.min(v)),
                (Some(u), None) | (None, Some(u)) => Some(u),
                (None, None) => None,
            } {
                out_valid += 1;
                if min_out < 118 || max_g >= 20 {
                    out_sep += 1;
                }
            }
        }
        if p3_valid > 0 || p13_valid > 0 {
            let f3 = if p3_valid > 0 {
                p3_sum / p3_valid as f64
            } else {
                0.5
            };
            let f13 = if p13_valid > 0 {
                p13_sum / p13_valid as f64
            } else {
                f3
            };
            let f = 0.65 * f3 + 0.35 * f13;
            min_edge_inward = min_edge_inward.min(f);
            sum_edge_inward += f;
            edge_inward_cnt += 1;
        }
        if e_samples >= 4 {
            let gf = e_grad_hits as f64 / e_samples as f64;
            min_edge_grad = min_edge_grad.min(gf);
        }
    }

    let mean_edge_inward = if edge_inward_cnt > 0 {
        sum_edge_inward / edge_inward_cnt as f64
    } else {
        0.5
    };
    let mean_grad = if interior_samples > 0 {
        grad_supported as f64 / interior_samples as f64
    } else {
        0.65
    };
    let outward_sep = if out_valid > 0 {
        out_sep as f64 / out_valid as f64
    } else {
        0.65
    };

    let area_ratio = (quad_area_f32(q) as f64) / ((w as f64) * (h as f64));
    let area_factor = area_ratio.powf(0.28);
    let center_bonus = if point_in_quad([w as f32 * 0.5, h as f32 * 0.5], q) {
        1.15
    } else {
        0.85
    };

    let border_corners = q
        .iter()
        .filter(|p| {
            p[0] <= 3.0 || p[0] >= (w as f32 - 4.0) || p[1] <= 3.0 || p[1] >= (h as f32 - 4.0)
        })
        .count();
    let border_penalty = if border_corners >= 3 && inside_purity < 0.88 {
        0.70
    } else {
        1.0
    };

    let min_in_w = 0.12 + 0.88 * min_edge_inward;
    (inside_purity * inside_purity * inside_purity)
        * (min_in_w * min_in_w)
        * (0.45 + 0.55 * mean_edge_inward)
        * (0.30 + 0.70 * outward_sep)
        * (0.30 + 0.70 * mean_grad)
        * (0.45 + 0.55 * min_edge_grad)
        * area_factor
        * center_bonus
        * border_penalty
}

fn find_best_line_quad(
    ev: &EdgeEvidence<'_>,
    contour_hint: Option<[[f32; 2]; 4]>,
) -> Option<(f64, [[f32; 2]; 4])> {
    let w = ev.w;
    let h = ev.h;
    if w < 32 || h < 32 {
        return None;
    }

    // Estimate paper centroid from high-confidence paper pixels.
    let mut sum_x = 0.0f64;
    let mut sum_y = 0.0f64;
    let mut cnt = 0usize;
    for y in (0..h).step_by(2) {
        let row = &ev.paper_prob[y * w..(y + 1) * w];
        for x in (0..w).step_by(2) {
            if row[x] >= 150 {
                sum_x += x as f64;
                sum_y += y as f64;
                cnt += 1;
            }
        }
    }
    let (cx, cy) = if cnt >= 30 {
        ((sum_x / cnt as f64) as f32, (sum_y / cnt as f64) as f32)
    } else {
        (w as f32 * 0.5, h as f32 * 0.5)
    };

    let max_diag = ((w * w + h * h) as f32).sqrt();
    let rho_step = 2.0f32;
    let num_rho = ((2.0 * max_diag / rho_step).ceil() as usize).saturating_add(4);
    let rho_offset = max_diag + 2.0;

    // Inward normal angle centers (deg): Top=90, Right=180, Bottom=-90, Left=0.
    let center_degs = [90i32, 180i32, -90i32, 0i32];
    const HALF_SPAN: i32 = 24;
    const NUM_ANGLES: usize = (HALF_SPAN * 2 + 1) as usize;

    let mut side_pools: [Vec<(f32, f32, f32)>; 4] = Default::default();
    let margin_x = w as f32 * 0.08;
    let margin_y = h as f32 * 0.08;

    let sample_prob = |px: f32, py: f32| -> f32 {
        let ix = px.round() as isize;
        let iy = py.round() as isize;
        if ix >= 0 && ix < w as isize && iy >= 0 && iy < h as isize {
            ev.paper_prob[iy as usize * w + ix as usize] as f32
        } else {
            0.0
        }
    };

    for (side_idx, &base_deg) in center_degs.iter().enumerate() {
        let mut trig = [(0.0f32, 0.0f32); NUM_ANGLES];
        for (a_idx, slot) in trig.iter_mut().enumerate() {
            let rad = ((base_deg - HALF_SPAN + a_idx as i32) as f32).to_radians();
            *slot = (rad.cos(), rad.sin());
        }

        let mut acc = vec![0.0f32; NUM_ANGLES * num_rho];
        for y in (2..h - 2).step_by(2) {
            let yf = y as f32;
            if side_idx == 0 && yf > cy + margin_y {
                continue;
            }
            if side_idx == 2 && yf < cy - margin_y {
                continue;
            }
            let row_off = y * w;
            for x in (2..w - 2).step_by(2) {
                let idx = row_off + x;
                let mag = ev.edge_mag[idx];
                if mag < 14 {
                    continue;
                }
                let xf = x as f32;
                if side_idx == 1 && xf < cx - margin_x {
                    continue;
                }
                if side_idx == 3 && xf > cx + margin_x {
                    continue;
                }
                let gx = ev.edge_gx[idx] as f32;
                let gy = ev.edge_gy[idx] as f32;
                let g_l1 = gx.abs() + gy.abs();
                if g_l1 < 1.0 {
                    continue;
                }

                // Approximate side normal for fast transition weighting.
                let (bnx, bny) = trig[NUM_ANGLES / 2];
                let p_in = sample_prob(xf + bnx * 6.0, yf + bny * 6.0);
                let p_out = sample_prob(xf - bnx * 6.0, yf - bny * 6.0);
                let trans_w = if p_in >= 125.0 && p_out <= 115.0 {
                    1.0
                } else if p_in >= 125.0 && p_out >= 125.0 {
                    if ev.gray_mag[idx] >= 22 { 0.35 } else { 0.08 }
                } else if p_in >= 95.0 && p_out < 95.0 {
                    0.55
                } else {
                    0.12
                };
                let vote = (mag as f32) * trans_w;

                for (a_idx, &(inx, iny)) in trig.iter().enumerate() {
                    let align = (gx * inx + gy * iny).abs();
                    if align < 0.65 * g_l1 {
                        continue;
                    }
                    let rho = xf * inx + yf * iny;
                    let r_bin = ((rho + rho_offset) / rho_step).round() as isize;
                    if r_bin >= 0 && (r_bin as usize) < num_rho {
                        acc[a_idx * num_rho + r_bin as usize] += vote;
                    }
                }
            }
        }

        // Extract top-3 NMS peaks.
        let mut peaks: Vec<(f32, usize, usize)> = Vec::new();
        for a in 0..NUM_ANGLES {
            let row = &acc[a * num_rho..(a + 1) * num_rho];
            for (r, &v) in row.iter().enumerate() {
                if v > 20.0 {
                    peaks.push((v, a, r));
                }
            }
        }
        peaks.sort_by(|a, b| b.0.partial_cmp(&a.0).unwrap_or(std::cmp::Ordering::Equal));

        let mut chosen: Vec<(usize, usize)> = Vec::new();
        for &(_, a, r) in &peaks {
            if chosen.len() >= 4 {
                break;
            }
            let too_close = chosen
                .iter()
                .any(|&(ca, cr)| a.abs_diff(ca) <= 3 && r.abs_diff(cr) <= 5);
            if !too_close {
                chosen.push((a, r));
            }
        }

        // Single-pass TLS refinement over all chosen peaks of this side.
        let mut sup_pts: [Vec<Point<i32>>; 4] = Default::default();
        let mut sup_w: [Vec<f64>; 4] = Default::default();
        if !chosen.is_empty() {
            for y in (2..h - 2).step_by(2) {
                let yf = y as f32;
                let row_off = y * w;
                for x in (2..w - 2).step_by(2) {
                    let idx = row_off + x;
                    let mag = ev.edge_mag[idx];
                    if mag < 14 {
                        continue;
                    }
                    let xf = x as f32;
                    let gx = ev.edge_gx[idx] as f32;
                    let gy = ev.edge_gy[idx] as f32;
                    let g_l1 = gx.abs() + gy.abs();
                    if g_l1 < 1.0 {
                        continue;
                    }
                    for (ci, &(a, r)) in chosen.iter().enumerate() {
                        let (inx, iny) = trig[a];
                        let rho = r as f32 * rho_step - rho_offset;
                        if (xf * inx + yf * iny - rho).abs() <= 3.5
                            && (gx * inx + gy * iny).abs() >= 0.65 * g_l1
                        {
                            sup_pts[ci].push(Point::new(x as i32, y as i32));
                            sup_w[ci].push(mag as f64);
                        }
                    }
                }
            }
        }
        for (ci, &(a, r)) in chosen.iter().enumerate() {
            let (inx, iny) = trig[a];
            let rho = r as f32 * rho_step - rho_offset;
            if sup_pts[ci].len() >= 8
                && let Some(line) = fit_line_tls_weighted(&sup_pts[ci], &sup_w[ci])
            {
                side_pools[side_idx].push(line);
            } else {
                side_pools[side_idx].push((inx, iny, rho));
            }
        }
    }

    // Add image border lines when paper touches that border.
    let strip = (w.min(h) / 32).max(2);
    let border_hit = |xs: std::ops::Range<usize>, ys: std::ops::Range<usize>| -> bool {
        let mut hits = 0usize;
        let mut total = 0usize;
        for y in ys {
            for x in xs.clone() {
                total += 1;
                if ev.paper_prob[y * w + x] >= 120 {
                    hits += 1;
                }
            }
        }
        total > 0 && hits * 4 >= total
    };
    if border_hit(0..w, 0..strip) {
        side_pools[0].push((0.0, 1.0, 0.0));
    }
    if border_hit(w.saturating_sub(strip)..w, 0..h) {
        side_pools[1].push((-1.0, 0.0, -(w as f32)));
    }
    if border_hit(0..w, h.saturating_sub(strip)..h) {
        side_pools[2].push((0.0, -1.0, -(h as f32)));
    }
    if border_hit(0..strip, 0..h) {
        side_pools[3].push((1.0, 0.0, 0.0));
    }

    // Inject lines from the best contour hint so Hough can mix-and-match sides with contours.
    if let Some(hq) = contour_hint {
        let ord = order_corners(hq);
        for i in 0..4 {
            let p0 = ord[i];
            let p1 = ord[(i + 1) % 4];
            let dx = p1[0] - p0[0];
            let dy = p1[1] - p0[1];
            let len = (dx * dx + dy * dy).sqrt();
            if len >= 4.0 {
                let mut inx = -dy / len;
                let mut iny = dx / len;
                if (cx - p0[0]) * inx + (cy - p0[1]) * iny < 0.0 {
                    inx = -inx;
                    iny = -iny;
                }
                side_pools[i].push((inx, iny, inx * p0[0] + iny * p0[1]));
            }
        }
    }

    if side_pools.iter().any(|p| p.is_empty()) {
        return None;
    }

    let wf = w as f32;
    let hf = h as f32;
    let min_area = wf * hf * 0.12;
    let mut best_score = 0.0f64;
    let mut best_quad = None;

    for &l_top in &side_pools[0] {
        for &l_right in &side_pools[1] {
            let Some(p_tr) = intersect_lines(l_top, l_right) else {
                continue;
            };
            if p_tr[0] < -20.0 || p_tr[0] > wf + 20.0 || p_tr[1] < -20.0 || p_tr[1] > hf + 20.0 {
                continue;
            }
            for &l_bottom in &side_pools[2] {
                let Some(p_br) = intersect_lines(l_right, l_bottom) else {
                    continue;
                };
                if p_br[0] < -20.0 || p_br[0] > wf + 20.0 || p_br[1] < -20.0 || p_br[1] > hf + 20.0 {
                    continue;
                }
                for &l_left in &side_pools[3] {
                    let (Some(p_tl), Some(p_bl)) =
                        (intersect_lines(l_top, l_left), intersect_lines(l_bottom, l_left))
                    else {
                        continue;
                    };
                    if p_tl[0] < -20.0
                        || p_tl[0] > wf + 20.0
                        || p_tl[1] < -20.0
                        || p_tl[1] > hf + 20.0
                        || p_bl[0] < -20.0
                        || p_bl[0] > wf + 20.0
                        || p_bl[1] < -20.0
                        || p_bl[1] > hf + 20.0
                    {
                        continue;
                    }
                    let q = order_corners([
                        [p_tl[0].clamp(0.0, wf), p_tl[1].clamp(0.0, hf)],
                        [p_tr[0].clamp(0.0, wf), p_tr[1].clamp(0.0, hf)],
                        [p_br[0].clamp(0.0, wf), p_br[1].clamp(0.0, hf)],
                        [p_bl[0].clamp(0.0, wf), p_bl[1].clamp(0.0, hf)],
                    ]);
                    if quad_area_f32(&q) < min_area || !is_sane_document_quad(&q) {
                        continue;
                    }
                    let sc = score_quad_v2(&q, ev);
                    if sc > best_score {
                        best_score = sc;
                        best_quad = Some(q);
                    }
                }
            }
        }
    }

    best_quad.map(|q| (best_score, q))
}

fn refine_quad_edges_to_paper(
    q: [[f32; 2]; 4],
    paper_prob: &[u8],
    sw: u32,
    sh: u32,
) -> [[f32; 2]; 4] {
    let w = sw as usize;
    let h = sh as usize;
    if w < 16 || h < 16 {
        return q;
    }
    let ordered = order_corners(q);
    let cx = (ordered[0][0] + ordered[1][0] + ordered[2][0] + ordered[3][0]) * 0.25;
    let cy = (ordered[0][1] + ordered[1][1] + ordered[2][1] + ordered[3][1]) * 0.25;
    let max_step = (sw.min(sh) as f32 * 0.16).round() as usize;

    let mut lines = [(0.0f32, 0.0f32, 0.0f32); 4];
    let mut any_trimmed = false;
    for i in 0..4 {
        let p0 = ordered[i];
        let p1 = ordered[(i + 1) % 4];
        let dx = p1[0] - p0[0];
        let dy = p1[1] - p0[1];
        let len = (dx * dx + dy * dy).sqrt();
        if len < 1e-4 {
            return q;
        }
        let mut inx = -dy / len;
        let mut iny = dx / len;
        if (cx - p0[0]) * inx + (cy - p0[1]) * iny < 0.0 {
            inx = -inx;
            iny = -iny;
        }

        let edge_paper_frac = |offset: f32| -> f32 {
            let mut v1 = 0usize;
            let mut h1 = 0usize;
            let mut v2 = 0usize;
            let mut h2 = 0usize;
            for step in 1..25 {
                let t = step as f32 / 25.0;
                let bx = p0[0] + dx * t;
                let by = p0[1] + dy * t;
                let sx1 = (bx + inx * offset).round() as isize;
                let sy1 = (by + iny * offset).round() as isize;
                let sx2 = (bx + inx * (offset + 10.0)).round() as isize;
                let sy2 = (by + iny * (offset + 10.0)).round() as isize;
                if sx1 >= 0 && sx1 < w as isize && sy1 >= 0 && sy1 < h as isize {
                    v1 += 1;
                    if paper_prob[sy1 as usize * w + sx1 as usize] >= 120 {
                        h1 += 1;
                    }
                }
                if sx2 >= 0 && sx2 < w as isize && sy2 >= 0 && sy2 < h as isize {
                    v2 += 1;
                    if paper_prob[sy2 as usize * w + sx2 as usize] >= 120 {
                        h2 += 1;
                    }
                }
            }
            let f1 = if v1 > 0 { h1 as f32 / v1 as f32 } else { 0.0 };
            let f2 = if v2 > 0 { h2 as f32 / v2 as f32 } else { f1 };
            0.65 * f1 + 0.35 * f2
        };

        let mut trim = 0.0f32;
        if edge_paper_frac(2.5) < 0.56 {
            let mut s = 3usize;
            while s <= max_step {
                if edge_paper_frac(s as f32) >= 0.74 {
                    trim = (s as f32 - 2.0).max(0.0);
                    break;
                }
                s += 2;
            }
        }
        if trim > 0.0 {
            any_trimmed = true;
        }
        lines[i] = (inx, iny, inx * p0[0] + iny * p0[1] + trim);
    }

    if !any_trimmed {
        return q;
    }

    let (Some(p_tl), Some(p_tr), Some(p_br), Some(p_bl)) = (
        intersect_lines(lines[0], lines[3]),
        intersect_lines(lines[0], lines[1]),
        intersect_lines(lines[1], lines[2]),
        intersect_lines(lines[2], lines[3]),
    ) else {
        return q;
    };

    let sw_f = sw as f32;
    let sh_f = sh as f32;
    let refined = order_corners([
        [p_tl[0].clamp(0.0, sw_f), p_tl[1].clamp(0.0, sh_f)],
        [p_tr[0].clamp(0.0, sw_f), p_tr[1].clamp(0.0, sh_f)],
        [p_br[0].clamp(0.0, sw_f), p_br[1].clamp(0.0, sh_f)],
        [p_bl[0].clamp(0.0, sw_f), p_bl[1].clamp(0.0, sh_f)],
    ]);

    if is_sane_document_quad(&refined)
        && quad_area_f32(&refined) >= (sw as f32 * sh as f32) * 0.12
    {
        refined
    } else {
        q
    }
}

fn find_best_quad_scored(
    contours: &[imageproc::contours::Contour<i32>],
    min_area: f64,
    max_area: f64,
    ev: &EdgeEvidence<'_>,
) -> Option<(f64, [[f32; 2]; 4])> {
    let mut best_score = 0.0f64;
    let mut best_quad = None;

    for contour in contours {
        if contour.points.len() < 4 {
            continue;
        }
        let hull = convex_hull(contour.points.clone());
        if hull.len() < 4 {
            continue;
        }
        let hull_area = quad_area(&hull);
        if hull_area < min_area || hull_area > max_area {
            continue;
        }
        if let Some(q) = contour_to_quad(&contour.points, &hull, hull_area, ev.w as f32, ev.h as f32)
            && is_sane_document_quad(&q)
        {
            let sc = score_quad_v2(&q, ev);
            if sc > best_score {
                best_score = sc;
                best_quad = Some(q);
            }
        }
    }
    best_quad.map(|q| (best_score, q))
}

fn analyze_paper_and_borders(
    score_buf: &ImageBuffer<Luma<u8>, Vec<u8>>,
    blurred: &ImageBuffer<Luma<u8>, Vec<u8>>,
    mask_thresh: u8,
    sw: u32,
    sh: u32,
) -> (u8, [f32; 4], f32, f32) {
    let score_raw = score_buf.as_raw();
    let w = sw as usize;
    let h = sh as usize;

    let x0 = (w / 10).min(w.saturating_sub(1));
    let x1 = (w - w / 10).max(x0 + 1);
    let y0 = (h / 10).min(h.saturating_sub(1));
    let y1 = (h - h / 10).max(y0 + 1);
    let mut hist = [0u32; 256];
    let mut center_count = 0u32;
    for y in y0..y1 {
        let row = &score_raw[y * w..(y + 1) * w];
        for &v in &row[x0..x1] {
            hist[v as usize] += 1;
            center_count += 1;
        }
    }
    let target = (center_count as f64 * 0.85).ceil() as u32;
    let mut acc = 0u32;
    let mut paper_ref = 0u8;
    for (val, &cnt) in hist.iter().enumerate() {
        acc += cnt;
        if acc >= target {
            paper_ref = val as u8;
            break;
        }
    }

    let paper_border_thresh = (paper_ref as f32 * 0.65)
        .min(paper_ref as f32 - 55.0)
        .max(100.0);
    let strip = (sw.min(sh) / 32).max(2) as usize;
    let strip_h = strip.min(h);
    let strip_w = strip.min(w);

    let count_frac = |xs: std::ops::Range<usize>, ys: std::ops::Range<usize>| -> f32 {
        let mut hits = 0usize;
        let mut total = 0usize;
        for y in ys {
            let row = &score_raw[y * w..(y + 1) * w];
            for &v in &row[xs.clone()] {
                total += 1;
                if (v as f32) >= paper_border_thresh {
                    hits += 1;
                }
            }
        }
        if total == 0 {
            0.0
        } else {
            hits as f32 / total as f32
        }
    };

    let border_paper_frac = [
        count_frac(0..w, 0..strip_h),
        count_frac(w.saturating_sub(strip_w)..w, 0..h),
        count_frac(0..w, h.saturating_sub(strip_h)..h),
        count_frac(0..strip_w, 0..h),
    ];

    let mut bg_sum = 0u64;
    let mut bg_cnt = 0u64;
    let mut fg_sum = 0u64;
    let mut fg_cnt = 0u64;
    for &p in blurred.as_raw() {
        if p < mask_thresh {
            bg_sum += p as u64;
            bg_cnt += 1;
        } else {
            fg_sum += p as u64;
            fg_cnt += 1;
        }
    }
    let bg_mean = if bg_cnt > 0 {
        bg_sum as f32 / bg_cnt as f32
    } else {
        0.0
    };
    let fg_mean = if fg_cnt > 0 {
        fg_sum as f32 / fg_cnt as f32
    } else {
        bg_mean
    };

    (paper_ref, border_paper_frac, bg_mean, fg_mean)
}

fn box_blur_separable(src: &[u8], w: usize, h: usize, radius: usize) -> Vec<f32> {
    let mut horiz = vec![0.0f32; w * h];
    let mut row_prefix = vec![0u32; w + 1];
    for y in 0..h {
        let row = &src[y * w..(y + 1) * w];
        row_prefix[0] = 0;
        for x in 0..w {
            row_prefix[x + 1] = row_prefix[x] + row[x] as u32;
        }
        let out_row = &mut horiz[y * w..(y + 1) * w];
        for (x, out_val) in out_row.iter_mut().enumerate().take(w) {
            let x0 = x.saturating_sub(radius);
            let x1 = (x + radius + 1).min(w);
            *out_val = (row_prefix[x1] - row_prefix[x0]) as f32 / (x1 - x0) as f32;
        }
    }

    let mut out = vec![0.0f32; w * h];
    let mut col_prefix = vec![0.0f32; h + 1];
    for x in 0..w {
        col_prefix[0] = 0.0;
        for y in 0..h {
            col_prefix[y + 1] = col_prefix[y] + horiz[y * w + x];
        }
        for y in 0..h {
            let y0 = y.saturating_sub(radius);
            let y1 = (y + radius + 1).min(h);
            out[y * w + x] = (col_prefix[y1] - col_prefix[y0]) / (y1 - y0) as f32;
        }
    }
    out
}

fn expand_quad_to_enclose_ink(
    q: [[f32; 2]; 4],
    rgb: &image::RgbImage,
    score_buf: &ImageBuffer<Luma<u8>, Vec<u8>>,
    paper_ref: u8,
    sw: u32,
    sh: u32,
) -> [[f32; 2]; 4] {
    if paper_ref < 110 || sw < 16 || sh < 16 {
        return q;
    }
    let w = sw as usize;
    let h = sh as usize;
    let gray: Vec<u8> = rgb
        .as_raw()
        .as_chunks::<3>()
        .0
        .iter()
        .map(|p| (0.299 * p[0] as f32 + 0.587 * p[1] as f32 + 0.114 * p[2] as f32).round() as u8)
        .collect();
    let score_raw = score_buf.as_raw();

    let local_luma = box_blur_separable(&gray, w, h, 8);
    let local_whiteness = box_blur_separable(score_raw, w, h, 8);

    let paper_floor = (paper_ref as f32 * 0.62).max(110.0);
    let neighbor_floor = (paper_ref as f32 * 0.58).max(100.0);
    let r = 6usize;

    let ordered = order_corners(q);
    let mut connected_paper = vec![0u8; w * h];
    let mut queue = std::collections::VecDeque::new();
    let bfs_thresh = (neighbor_floor * 0.85) as u8;

    for sy in (0..h).step_by(4) {
        for sx in (0..w).step_by(4) {
            let idx = sy * w + sx;
            if score_raw[idx] >= bfs_thresh
                && point_in_quad([sx as f32 + 0.5, sy as f32 + 0.5], &ordered)
            {
                connected_paper[idx] = 1;
                queue.push_back(idx);
            }
        }
    }
    let qcx = ((ordered[0][0] + ordered[1][0] + ordered[2][0] + ordered[3][0]) * 0.25)
        .round()
        .clamp(0.0, (w - 1) as f32) as usize;
    let qcy = ((ordered[0][1] + ordered[1][1] + ordered[2][1] + ordered[3][1]) * 0.25)
        .round()
        .clamp(0.0, (h - 1) as f32) as usize;
    let cidx = qcy * w + qcx;
    if connected_paper[cidx] == 0 && score_raw[cidx] >= bfs_thresh {
        connected_paper[cidx] = 1;
        queue.push_back(cidx);
    }

    while let Some(idx) = queue.pop_front() {
        let cx = idx % w;
        let cy = idx / w;
        if cx > 0 {
            let n = idx - 1;
            if connected_paper[n] == 0 && score_raw[n] >= bfs_thresh {
                connected_paper[n] = 1;
                queue.push_back(n);
            }
        }
        if cx + 1 < w {
            let n = idx + 1;
            if connected_paper[n] == 0 && score_raw[n] >= bfs_thresh {
                connected_paper[n] = 1;
                queue.push_back(n);
            }
        }
        if cy > 0 {
            let n = idx - w;
            if connected_paper[n] == 0 && score_raw[n] >= bfs_thresh {
                connected_paper[n] = 1;
                queue.push_back(n);
            }
        }
        if cy + 1 < h {
            let n = idx + w;
            if connected_paper[n] == 0 && score_raw[n] >= bfs_thresh {
                connected_paper[n] = 1;
                queue.push_back(n);
            }
        }
    }

    let mut ink_mask = vec![0u8; w * h];
    let rc = 4usize;
    for y in 1..h - 1 {
        for x in 1..w - 1 {
            let idx = y * w + x;
            if local_whiteness[idx] < paper_floor {
                continue;
            }
            if local_luma[idx] - (gray[idx] as f32) < 22.0 {
                continue;
            }
            let cardinals = [
                y * w + x.saturating_sub(r),
                y * w + (x + r).min(w - 1),
                y.saturating_sub(r) * w + x,
                (y + r).min(h - 1) * w + x,
            ];
            let on_paper = cardinals
                .iter()
                .filter(|&&n_idx| score_raw[n_idx] as f32 >= neighbor_floor)
                .count();
            if on_paper < 3 {
                continue;
            }
            let conn_cardinals = [
                y * w + x.saturating_sub(rc),
                y * w + (x + rc).min(w - 1),
                y.saturating_sub(rc) * w + x,
                (y + rc).min(h - 1) * w + x,
            ];
            let on_connected = conn_cardinals
                .iter()
                .filter(|&&n_idx| connected_paper[n_idx] != 0)
                .count();
            if on_connected >= 2 {
                ink_mask[idx] = 1;
            }
        }
    }

    let mut ink_pts = Vec::new();
    for y in 1..h - 1 {
        for x in 1..w - 1 {
            let idx = y * w + x;
            if ink_mask[idx] == 0 {
                continue;
            }
            let has_neighbor = ink_mask[(y - 1) * w + (x - 1)] != 0
                || ink_mask[(y - 1) * w + x] != 0
                || ink_mask[(y - 1) * w + (x + 1)] != 0
                || ink_mask[y * w + (x - 1)] != 0
                || ink_mask[y * w + (x + 1)] != 0
                || ink_mask[(y + 1) * w + (x - 1)] != 0
                || ink_mask[(y + 1) * w + x] != 0
                || ink_mask[(y + 1) * w + (x + 1)] != 0;
            if has_neighbor {
                ink_pts.push([x as f32 + 0.5, y as f32 + 0.5]);
            }
        }
    }
    if ink_pts.is_empty() {
        return q;
    }

    let cx = (ordered[0][0] + ordered[1][0] + ordered[2][0] + ordered[3][0]) * 0.25;
    let cy = (ordered[0][1] + ordered[1][1] + ordered[2][1] + ordered[3][1]) * 0.25;
    let max_push = sw.min(sh) as f32 * 0.05;

    let mut lines = [(0.0f32, 0.0f32, 0.0f32); 4];
    for i in 0..4 {
        let p0 = ordered[i];
        let p1 = ordered[(i + 1) % 4];
        let dx = p1[0] - p0[0];
        let dy = p1[1] - p0[1];
        let len = (dx * dx + dy * dy).sqrt();
        if len < 1e-4 {
            return q;
        }
        let mut nx = dy / len;
        let mut ny = -dx / len;
        if (cx - p0[0]) * nx + (cy - p0[1]) * ny > 0.0 {
            nx = -nx;
            ny = -ny;
        }
        let mut push = 0.0f32;
        for p in &ink_pts {
            let raw_d = (p[0] - p0[0]) * nx + (p[1] - p0[1]) * ny;
            if raw_d > 0.5 {
                let d = raw_d + 2.0;
                if d > push {
                    push = d;
                }
            }
        }
        push = push.min(max_push);
        lines[i] = (nx, ny, nx * p0[0] + ny * p0[1] + push);
    }

    let (Some(p_tl), Some(p_tr), Some(p_br), Some(p_bl)) = (
        intersect_lines(lines[0], lines[3]),
        intersect_lines(lines[0], lines[1]),
        intersect_lines(lines[1], lines[2]),
        intersect_lines(lines[2], lines[3]),
    ) else {
        return q;
    };

    let sw_f = sw as f32;
    let sh_f = sh as f32;
    let expanded = order_corners([
        [p_tl[0].clamp(0.0, sw_f), p_tl[1].clamp(0.0, sh_f)],
        [p_tr[0].clamp(0.0, sw_f), p_tr[1].clamp(0.0, sh_f)],
        [p_br[0].clamp(0.0, sw_f), p_br[1].clamp(0.0, sh_f)],
        [p_bl[0].clamp(0.0, sw_f), p_bl[1].clamp(0.0, sh_f)],
    ]);

    if quad_area_f32(&expanded) >= quad_area_f32(&ordered) {
        expanded
    } else {
        q
    }
}

/// Detects the largest 4-corner document contour in pixel coordinates [TL, TR, BR, BL].
pub fn detect_document_corners(img: &DynamicImage) -> [[f32; 2]; 4] {
    let (orig_w, orig_h) = img.dimensions();
    let wf = orig_w.max(1) as f32;
    let hf = orig_h.max(1) as f32;
    if orig_w < 16 || orig_h < 16 {
        return inset_fallback(wf, hf);
    }

    let max_dim = 480u32;
    let small = resize_fit_max(img, max_dim);

    let (sw, sh) = small.dimensions();
    let scale_x = wf / sw.max(1) as f32;
    let scale_y = hf / sh.max(1) as f32;
    let total_area = (sw as f64) * (sh as f64);

    // Color-aware paper whiteness map suppresses saturated desk/chair edges.
    let rgb = small.to_rgb8();
    let score_raw: Vec<u8> = rgb
        .as_raw()
        .par_chunks_exact(3)
        .map(|p| {
            let r = p[0] as f32;
            let g = p[1] as f32;
            let b = p[2] as f32;
            let luma = 0.299 * r + 0.587 * g + 0.114 * b;
            let sat = r.max(g).max(b) - r.min(g).min(b);
            (luma - 1.5 * sat).clamp(0.0, 255.0) as u8
        })
        .collect();
    let score_buf = ImageBuffer::<Luma<u8>, Vec<u8>>::from_raw(sw, sh, score_raw)
        .expect("whiteness map size mismatch");
    let blurred = image::imageops::blur(&score_buf, 2.0);
    let mask_thresh = otsu_level(&blurred);
    let (paper_ref, border_paper_frac, bg_mean, fg_mean) =
        analyze_paper_and_borders(&score_buf, &blurred, mask_thresh, sw, sh);

    if paper_ref >= 115 && border_paper_frac.iter().all(|&f| f >= 0.72) {
        return [[0.0, 0.0], [wf, 0.0], [wf, hf], [0.0, hf]];
    }

    let paper_prob = build_paper_likelihood_map(&rgb, score_buf.as_raw(), paper_ref);
    let prob_buf = ImageBuffer::<Luma<u8>, Vec<u8>>::from_raw(sw, sh, paper_prob.clone())
        .expect("paper_prob size mismatch");
    let prob_blurred = image::imageops::blur(&prob_buf, 1.2);
    let gray_img = small.to_luma8();
    let gray_blurred = image::imageops::blur(&gray_img, 1.2);

    let (gx_prob, gy_prob, mag_prob) = compute_signed_sobel(&prob_blurred);
    let (gx_gray, gy_gray, mag_gray) = compute_signed_sobel(&gray_blurred);
    let n_px = (sw as usize) * (sh as usize);
    let mut edge_gx = vec![0i16; n_px];
    let mut edge_gy = vec![0i16; n_px];
    let mut edge_mag = vec![0u8; n_px];
    for i in 0..n_px {
        if mag_prob[i] >= mag_gray[i] {
            edge_gx[i] = gx_prob[i];
            edge_gy[i] = gy_prob[i];
            edge_mag[i] = mag_prob[i];
        } else {
            edge_gx[i] = gx_gray[i];
            edge_gy[i] = gy_gray[i];
            edge_mag[i] = mag_gray[i];
        }
    }
    let ev = EdgeEvidence {
        w: sw as usize,
        h: sh as usize,
        paper_prob: &paper_prob,
        edge_gx: &edge_gx,
        edge_gy: &edge_gy,
        edge_mag: &edge_mag,
        gray_mag: &mag_gray,
    };

    let separation = fg_mean - bg_mean;
    let run_stage1 = separation >= 50.0 || bg_mean < 110.0;
    let mut best_scored: Option<(f64, [[f32; 2]; 4])> = None;
    let mut consider = |cand: Option<(f64, [[f32; 2]; 4])>| {
        if let Some((sc, q)) = cand
            && best_scored.is_none_or(|(b_sc, _)| sc > b_sc)
        {
            best_scored = Some((sc, q));
        }
    };

    if run_stage1 {
        let blurred_raw = blurred.as_raw();
        // Candidate A: standard Otsu whiteness mask.
        let mask_a_raw: Vec<u8> = blurred_raw
            .par_iter()
            .map(|&p| if p >= mask_thresh { 255 } else { 0 })
            .collect();
        let mask_a = ImageBuffer::<Luma<u8>, Vec<u8>>::from_raw(sw, sh, mask_a_raw)
            .expect("otsu mask size mismatch");
        let opened_a = dilate(&erode(&mask_a, Norm::LInf, 2), Norm::LInf, 2);
        let contours_a = find_contours::<i32>(&opened_a);
        consider(find_best_quad_scored(
            &contours_a,
            total_area * 0.15,
            total_area * 0.995,
            &ev,
        ));

        // Candidate B: Sobel edge-barrier severs paper from adjacent white desks/deskmats.
        let mask_b_raw: Vec<u8> = blurred_raw
            .par_iter()
            .zip(edge_mag.par_iter())
            .map(|(&p, &g)| if p >= mask_thresh && g < 16 { 255 } else { 0 })
            .collect();
        let mask_b = ImageBuffer::<Luma<u8>, Vec<u8>>::from_raw(sw, sh, mask_b_raw)
            .expect("edge-barrier mask size mismatch");
        let opened_b = dilate(&erode(&mask_b, Norm::LInf, 2), Norm::LInf, 2);
        let closed_b = erode(&dilate(&opened_b, Norm::LInf, 2), Norm::LInf, 2);
        let contours_b = find_contours::<i32>(&closed_b);
        consider(find_best_quad_scored(
            &contours_b,
            total_area * 0.15,
            total_area * 0.995,
            &ev,
        ));

        // Candidate D: strong opening severs wide bridges; closing seals binder holes.
        let opened_d = dilate(&erode(&mask_a, Norm::LInf, 5), Norm::LInf, 5);
        let closed_d = erode(&dilate(&opened_d, Norm::LInf, 3), Norm::LInf, 3);
        let contours_d = find_contours::<i32>(&closed_d);
        consider(find_best_quad_scored(
            &contours_d,
            total_area * 0.15,
            total_area * 0.995,
            &ev,
        ));

        // Candidate E: color+clutter paper likelihood mask with binder-hole closing.
        let mask_e_raw: Vec<u8> = prob_blurred
            .as_raw()
            .par_iter()
            .map(|&p| if p >= 125 { 255 } else { 0 })
            .collect();
        let mask_e = ImageBuffer::<Luma<u8>, Vec<u8>>::from_raw(sw, sh, mask_e_raw)
            .expect("prob mask size mismatch");
        let opened_e = dilate(&erode(&mask_e, Norm::LInf, 3), Norm::LInf, 3);
        let closed_e = erode(&dilate(&opened_e, Norm::LInf, 3), Norm::LInf, 3);
        let contours_e = find_contours::<i32>(&closed_e);
        consider(find_best_quad_scored(
            &contours_e,
            total_area * 0.15,
            total_area * 0.995,
            &ev,
        ));
    }

    // Oriented-edge Hough 4-line quad proposal (bridges white-on-white gaps & binder holes).
    drop(consider);
    let contour_hint = best_scored.map(|(_, q)| q);
    if let Some((sc, q)) = find_best_line_quad(&ev, contour_hint)
        && best_scored.is_none_or(|(b_sc, _)| sc > b_sc)
    {
        best_scored = Some((sc, q));
    }

    let mut best_quad = best_scored.map(|(_, q)| q);

    // Stage 2: dilated Canny edges catch documents when paper and background share brightness.
    if best_quad.is_none() {
        let edges = canny(&gray_blurred, 30.0, 100.0);
        let dilated = dilate(&edges, Norm::LInf, 2);
        let edge_contours = find_contours::<i32>(&dilated);
        best_quad = find_best_quad_scored(
            &edge_contours,
            total_area * 0.10,
            total_area * 0.995,
            &ev,
        )
        .map(|(_, q)| q);
        if !run_stage1
            && best_quad.is_none_or(|q| quad_area_f32(&q) < (total_area as f32) * 0.40)
        {
            return [[0.0, 0.0], [wf, 0.0], [wf, hf], [0.0, hf]];
        }
    }

    match best_quad {
        Some(q) => {
            let refined = refine_quad_edges_to_paper(q, &paper_prob, sw, sh);
            let enclosed =
                expand_quad_to_enclose_ink(refined, &rgb, &score_buf, paper_ref, sw, sh);
            let pts = [
                [
                    (enclosed[0][0] * scale_x).clamp(0.0, wf),
                    (enclosed[0][1] * scale_y).clamp(0.0, hf),
                ],
                [
                    (enclosed[1][0] * scale_x).clamp(0.0, wf),
                    (enclosed[1][1] * scale_y).clamp(0.0, hf),
                ],
                [
                    (enclosed[2][0] * scale_x).clamp(0.0, wf),
                    (enclosed[2][1] * scale_y).clamp(0.0, hf),
                ],
                [
                    (enclosed[3][0] * scale_x).clamp(0.0, wf),
                    (enclosed[3][1] * scale_y).clamp(0.0, hf),
                ],
            ];
            order_corners(pts)
        }
        None => inset_fallback(wf, hf),
    }
}

/// Computes a 3x3 projective homography mapping `src` points to `dst` points via 8x8 LU solve.
pub fn compute_homography(
    src: [[f32; 2]; 4],
    dst: [[f32; 2]; 4],
) -> Option<Matrix3<f32>> {
    let mut a = SMatrix::<f64, 8, 8>::zeros();
    let mut b = SVector::<f64, 8>::zeros();

    for i in 0..4 {
        let x = src[i][0] as f64;
        let y = src[i][1] as f64;
        let u = dst[i][0] as f64;
        let v = dst[i][1] as f64;

        let r0 = 2 * i;
        a[(r0, 0)] = x;
        a[(r0, 1)] = y;
        a[(r0, 2)] = 1.0;
        a[(r0, 6)] = -u * x;
        a[(r0, 7)] = -u * y;
        b[r0] = u;

        let r1 = 2 * i + 1;
        a[(r1, 3)] = x;
        a[(r1, 4)] = y;
        a[(r1, 5)] = 1.0;
        a[(r1, 6)] = -v * x;
        a[(r1, 7)] = -v * y;
        b[r1] = v;
    }

    let h = a.lu().solve(&b)?;
    if !h.iter().all(|v| v.is_finite()) {
        return None;
    }

    let mat = Matrix3::new(
        h[0] as f32,
        h[1] as f32,
        h[2] as f32,
        h[3] as f32,
        h[4] as f32,
        h[5] as f32,
        h[6] as f32,
        h[7] as f32,
        1.0,
    );
    if mat.determinant().abs() < 1e-9 {
        return None;
    }
    Some(mat)
}

#[inline]
fn dist(a: [f32; 2], b: [f32; 2]) -> f32 {
    let dx = a[0] - b[0];
    let dy = a[1] - b[1];
    (dx * dx + dy * dy).sqrt()
}

/// Warps the quadrilateral defined by `corners` into a flat top-down rectangular image.
pub fn warp_perspective(img: &DynamicImage, corners: [[f32; 2]; 4]) -> DynamicImage {
    let (src_w, src_h) = img.dimensions();
    if src_w == 0 || src_h == 0 {
        return img.clone();
    }

    let scaled_corners = if src_w > 2
        && src_h > 2
        && corners
            .iter()
            .all(|c| (-0.01..=1.01).contains(&c[0]) && (-0.01..=1.01).contains(&c[1]))
    {
        corners.map(|c| {
            [
                c[0].clamp(0.0, 1.0) * src_w as f32,
                c[1].clamp(0.0, 1.0) * src_h as f32,
            ]
        })
    } else {
        corners
    };

    let [tl, tr, br, bl] = order_corners(scaled_corners);
    if [tl, tr, br, bl]
        .iter()
        .any(|p| !p[0].is_finite() || !p[1].is_finite())
    {
        return img.clone();
    }
    let max_dim = (src_w.max(src_h).saturating_mul(2)).clamp(1, 8000);
    let out_w = (dist(tl, tr).max(dist(bl, br)).round() as u32).clamp(1, max_dim);
    let out_h = (dist(tl, bl).max(dist(tr, br)).round() as u32).clamp(1, max_dim);

    let src = [tl, tr, br, bl];
    let dst = [
        [0.0, 0.0],
        [out_w as f32, 0.0],
        [out_w as f32, out_h as f32],
        [0.0, out_h as f32],
    ];

    let Some(h_inv) = compute_homography(dst, src) else {
        return img.clone();
    };

    let max_x = (src_w - 1) as f32;
    let max_y = (src_h - 1) as f32;

    if img.color().has_alpha() {
        let src_buf = img.to_rgba8();
        let src_raw = src_buf.as_raw();
        let mut out_raw = vec![0u8; (out_w as usize) * (out_h as usize) * 4];
        let row_bytes = (out_w as usize) * 4;

        out_raw
            .par_chunks_mut(row_bytes)
            .enumerate()
            .for_each(|(dy, row)| {
                let yf = dy as f32;
                for dx in 0..out_w as usize {
                    let xf = dx as f32;
                    let w = h_inv[(2, 0)] * xf + h_inv[(2, 1)] * yf + h_inv[(2, 2)];
                    let inv_w = if w.abs() > 1e-7 { 1.0 / w } else { 1.0 };
                    let sx = ((h_inv[(0, 0)] * xf + h_inv[(0, 1)] * yf + h_inv[(0, 2)]) * inv_w)
                        .clamp(0.0, max_x);
                    let sy = ((h_inv[(1, 0)] * xf + h_inv[(1, 1)] * yf + h_inv[(1, 2)]) * inv_w)
                        .clamp(0.0, max_y);
                    let px = bilinear_sample::<4>(src_raw, src_w as usize, src_h as usize, sx, sy);
                    let off = dx * 4;
                    row[off..off + 4].copy_from_slice(&px);
                }
            });

        let buf = ImageBuffer::<Rgba<u8>, Vec<u8>>::from_raw(out_w, out_h, out_raw)
            .expect("buffer size matches out_w * out_h * 4");
        DynamicImage::ImageRgba8(buf)
    } else {
        let src_buf = img.to_rgb8();
        let src_raw = src_buf.as_raw();
        let mut out_raw = vec![0u8; (out_w as usize) * (out_h as usize) * 3];
        let row_bytes = (out_w as usize) * 3;

        out_raw
            .par_chunks_mut(row_bytes)
            .enumerate()
            .for_each(|(dy, row)| {
                let yf = dy as f32;
                for dx in 0..out_w as usize {
                    let xf = dx as f32;
                    let w = h_inv[(2, 0)] * xf + h_inv[(2, 1)] * yf + h_inv[(2, 2)];
                    let inv_w = if w.abs() > 1e-7 { 1.0 / w } else { 1.0 };
                    let sx = ((h_inv[(0, 0)] * xf + h_inv[(0, 1)] * yf + h_inv[(0, 2)]) * inv_w)
                        .clamp(0.0, max_x);
                    let sy = ((h_inv[(1, 0)] * xf + h_inv[(1, 1)] * yf + h_inv[(1, 2)]) * inv_w)
                        .clamp(0.0, max_y);
                    let px = bilinear_sample::<3>(src_raw, src_w as usize, src_h as usize, sx, sy);
                    let off = dx * 3;
                    row[off..off + 3].copy_from_slice(&px);
                }
            });

        let buf = ImageBuffer::<Rgb<u8>, Vec<u8>>::from_raw(out_w, out_h, out_raw)
            .expect("buffer size matches out_w * out_h * 3");
        DynamicImage::ImageRgb8(buf)
    }
}

#[inline]
fn bilinear_sample<const C: usize>(
    raw: &[u8],
    w: usize,
    h: usize,
    sx: f32,
    sy: f32,
) -> [u8; C] {
    let x0 = sx.floor() as usize;
    let y0 = sy.floor() as usize;
    let x1 = (x0 + 1).min(w - 1);
    let y1 = (y0 + 1).min(h - 1);
    let fx = sx - x0 as f32;
    let fy = sy - y0 as f32;
    let w00 = (1.0 - fx) * (1.0 - fy);
    let w10 = fx * (1.0 - fy);
    let w01 = (1.0 - fx) * fy;
    let w11 = fx * fy;

    let i00 = (y0 * w + x0) * C;
    let i10 = (y0 * w + x1) * C;
    let i01 = (y1 * w + x0) * C;
    let i11 = (y1 * w + x1) * C;

    let mut out = [0u8; C];
    for c in 0..C {
        let v = raw[i00 + c] as f32 * w00
            + raw[i10 + c] as f32 * w10
            + raw[i01 + c] as f32 * w01
            + raw[i11 + c] as f32 * w11;
        out[c] = v.round().clamp(0.0, 255.0) as u8;
    }
    out
}

/// Estimates document text skew angle in degrees within [-6, 6] via horizontal projection variance.
pub fn estimate_skew_angle(img: &DynamicImage) -> f32 {
    let (w, h) = img.dimensions();
    if w < 32 || h < 32 {
        return 0.0;
    }
    let small = resize_fit_max(img, 400);
    let gray = small.to_luma8();
    let (sw, sh) = gray.dimensions();
    let thresh = otsu_level(&gray);

    // Exclude outer 8% border margin so border slivers never bias text-line skew.
    let mx = (sw * 8 / 100).max(2);
    let my = (sh * 8 / 100).max(2);
    let cx = sw as f32 * 0.5;
    let cy = sh as f32 * 0.5;
    let mut fg_pts = Vec::new();
    for y in my..sh.saturating_sub(my) {
        for x in mx..sw.saturating_sub(mx) {
            let p = gray.get_pixel(x, y)[0];
            if p <= thresh && p < 245 {
                fg_pts.push((x as f32 - cx, y as f32 - cy));
            }
        }
    }
    if fg_pts.len() < 30 {
        return 0.0;
    }

    let diag = ((sw * sw + sh * sh) as f32).sqrt().ceil() as usize;
    let score_angle = |deg: f32| -> f64 {
        let rad = deg.to_radians();
        let sin_a = rad.sin();
        let cos_a = rad.cos();
        let mut bins = vec![0u32; diag + 2];
        let half = diag as f32 * 0.5;
        for &(x, y) in &fg_pts {
            let y_proj = (-x * sin_a + y * cos_a + half).round();
            if y_proj >= 0.0 {
                let idx = y_proj as usize;
                if idx < bins.len() {
                    bins[idx] += 1;
                }
            }
        }
        bins.iter().map(|&c| (c as f64) * (c as f64)).sum()
    };

    let score_0 = score_angle(0.0);
    let (best_coarse_deg, best_coarse_score) = (-6..=6)
        .into_par_iter()
        .map(|step| {
            let d = step as f32;
            (d, score_angle(d))
        })
        .reduce(
            || (0.0f32, score_0),
            |a, b| if b.1 > a.1 { b } else { a },
        );

    let (best_deg, best_score) = (-5..=5)
        .into_par_iter()
        .map(|k| {
            let d = (best_coarse_deg + k as f32 * 0.2).clamp(-6.0, 6.0);
            (d, score_angle(d))
        })
        .reduce(
            || (best_coarse_deg, best_coarse_score),
            |a, b| if b.1 > a.1 { b } else { a },
        );
    if best_score > score_0 * 1.05 {
        best_deg
    } else {
        0.0
    }
}

/// Straightens slight post-warp tilt using estimated text-line skew.
pub fn deskew_image(img: &DynamicImage) -> DynamicImage {
    let angle = estimate_skew_angle(img);
    if angle.abs() < 0.4 || angle.abs() > 10.0 {
        return img.clone();
    }

    let (w, h) = img.dimensions();
    if w == 0 || h == 0 {
        return img.clone();
    }
    let rad = angle.to_radians();
    let cos_a = rad.cos();
    let sin_a = rad.sin();
    let abs_cos = cos_a.abs();
    let abs_sin = sin_a.abs();
    // Expand canvas to the rotated bounding box so edge/corner text is never clipped.
    let new_w = ((w as f32 * abs_cos + h as f32 * abs_sin).ceil() as u32).max(w);
    let new_h = ((w as f32 * abs_sin + h as f32 * abs_cos).ceil() as u32).max(h);
    let src_cx = w as f32 * 0.5;
    let src_cy = h as f32 * 0.5;
    let dst_cx = new_w as f32 * 0.5;
    let dst_cy = new_h as f32 * 0.5;
    let wf = (w - 1) as f32;
    let hf = (h - 1) as f32;

    if img.color().has_alpha() {
        let src_buf = img.to_rgba8();
        let src_raw = src_buf.as_raw();
        let row_bytes = (new_w as usize) * 4;
        let mut out_raw = vec![255u8; row_bytes * (new_h as usize)];
        out_raw.par_chunks_mut(row_bytes).enumerate().for_each(|(dy, row)| {
            let y = dy as f32 - dst_cy;
            for dx in 0..new_w as usize {
                let x = dx as f32 - dst_cx;
                let sx = src_cx + x * cos_a - y * sin_a;
                let sy = src_cy + x * sin_a + y * cos_a;
                if sx >= 0.0 && sx <= wf && sy >= 0.0 && sy <= hf {
                    let px = bilinear_sample::<4>(src_raw, w as usize, h as usize, sx, sy);
                    row[dx * 4..dx * 4 + 4].copy_from_slice(&px);
                }
            }
        });
        let buf = ImageBuffer::<Rgba<u8>, Vec<u8>>::from_raw(new_w, new_h, out_raw)
            .expect("deskew rgba buffer size mismatch");
        DynamicImage::ImageRgba8(buf)
    } else {
        let src_buf = img.to_rgb8();
        let src_raw = src_buf.as_raw();
        let row_bytes = (new_w as usize) * 3;
        let mut out_raw = vec![255u8; row_bytes * (new_h as usize)];
        out_raw.par_chunks_mut(row_bytes).enumerate().for_each(|(dy, row)| {
            let y = dy as f32 - dst_cy;
            for dx in 0..new_w as usize {
                let x = dx as f32 - dst_cx;
                let sx = src_cx + x * cos_a - y * sin_a;
                let sy = src_cy + x * sin_a + y * cos_a;
                if sx >= 0.0 && sx <= wf && sy >= 0.0 && sy <= hf {
                    let px = bilinear_sample::<3>(src_raw, w as usize, h as usize, sx, sy);
                    row[dx * 3..dx * 3 + 3].copy_from_slice(&px);
                }
            }
        });
        let buf = ImageBuffer::<Rgb<u8>, Vec<u8>>::from_raw(new_w, new_h, out_raw)
            .expect("deskew rgb buffer size mismatch");
        DynamicImage::ImageRgb8(buf)
    }
}

#[cfg(test)]
mod safety_tests {
    use super::*;
    use image::RgbImage;

    #[test]
    fn warp_perspective_handles_nan_degenerate_and_extreme_corners() {
        let img = DynamicImage::ImageRgb8(RgbImage::from_pixel(64, 48, Rgb([200, 200, 200])));

        let nan_out = warp_perspective(
            &img,
            [[f32::NAN, 0.0], [1.0, 0.0], [1.0, 1.0], [0.0, 1.0]],
        );
        assert_eq!(nan_out.dimensions(), (64, 48));

        let deg_out = warp_perspective(
            &img,
            [[10.0, 10.0], [10.0, 10.0], [10.0, 10.0], [10.0, 10.0]],
        );
        assert_eq!(deg_out.dimensions(), (64, 48));

        let extreme_out = warp_perspective(
            &img,
            [[0.0, 0.0], [1_000_000.0, 0.0], [1_000_000.0, 1_000_000.0], [0.0, 1_000_000.0]],
        );
        assert!(extreme_out.width() <= 128 && extreme_out.height() <= 128);
    }
}
