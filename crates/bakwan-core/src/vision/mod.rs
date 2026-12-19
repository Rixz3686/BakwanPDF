pub mod enhance;
pub mod geometry;
pub mod scanner_modes;
pub(crate) mod simd;

pub use enhance::{
    enhance_image, make_proxy, process_page_from_image, process_page_full, warp_and_orient_image,
};
pub use geometry::{
    compute_homography, deskew_image, detect_document_corners, estimate_skew_angle,
    load_image_oriented, order_corners, warp_perspective,
};
pub use scanner_modes::{fit_to_hvs_a4, merge_id_card, split_book_scan};

#[cfg(test)]
mod tests {
    use super::*;
    use crate::state::{EnhanceParams, EnhancePreset};
    use image::{DynamicImage, GenericImageView, ImageBuffer, Luma, Rgb};
    use nalgebra::Vector3;

    #[test]
    fn order_corners_sorts_tl_tr_br_bl() {
        let shuffled = [[200.0, 300.0], [10.0, 20.0], [20.0, 290.0], [210.0, 15.0]];
        let ordered = order_corners(shuffled);
        assert_eq!(ordered[0], [10.0, 20.0]);
        assert_eq!(ordered[1], [210.0, 15.0]);
        assert_eq!(ordered[2], [200.0, 300.0]);
        assert_eq!(ordered[3], [20.0, 290.0]);
    }

    #[test]
    fn compute_homography_identity_and_projective_accuracy() {
        let pts = [[0.0, 0.0], [100.0, 0.0], [100.0, 200.0], [0.0, 200.0]];
        let id = compute_homography(pts, pts).expect("identity homography");
        for p in pts {
            let v = id * Vector3::new(p[0], p[1], 1.0);
            assert!((v[0] / v[2] - p[0]).abs() < 1e-3);
            assert!((v[1] / v[2] - p[1]).abs() < 1e-3);
        }

        let src = [[12.0, 18.0], [220.0, 35.0], [240.0, 310.0], [5.0, 290.0]];
        let dst = [[0.0, 0.0], [200.0, 0.0], [200.0, 300.0], [0.0, 300.0]];
        let h = compute_homography(src, dst).expect("projective homography");
        for (s, d) in src.iter().zip(dst.iter()) {
            let v = h * Vector3::new(s[0], s[1], 1.0);
            let px = v[0] / v[2];
            let py = v[1] / v[2];
            assert!((px - d[0]).abs() < 1e-3, "x mismatch: {px} vs {}", d[0]);
            assert!((py - d[1]).abs() < 1e-3, "y mismatch: {py} vs {}", d[1]);
        }
    }

    #[test]
    fn warp_perspective_dimensions_and_corner_colors() {
        let mut img = ImageBuffer::<Rgb<u8>, Vec<u8>>::from_pixel(120, 100, Rgb([128, 128, 128]));
        for y in 10..20 {
            for x in 10..20 {
                img.put_pixel(x, y, Rgb([255, 0, 0]));
            }
        }
        for y in 10..20 {
            for x in 100..110 {
                img.put_pixel(x, y, Rgb([0, 255, 0]));
            }
        }
        for y in 80..90 {
            for x in 100..110 {
                img.put_pixel(x, y, Rgb([0, 0, 255]));
            }
        }
        for y in 80..90 {
            for x in 10..20 {
                img.put_pixel(x, y, Rgb([255, 255, 0]));
            }
        }

        let corners = [[10.0, 10.0], [109.0, 10.0], [109.0, 89.0], [10.0, 89.0]];
        let warped = warp_perspective(&DynamicImage::ImageRgb8(img), corners);
        assert_eq!(warped.dimensions(), (99, 79));

        let rgb = warped.to_rgb8();
        let tl = rgb.get_pixel(0, 0);
        let tr = rgb.get_pixel(98, 0);
        let br = rgb.get_pixel(98, 78);
        let bl = rgb.get_pixel(0, 78);
        assert!(tl[0] > 200 && tl[1] < 50 && tl[2] < 50, "TL={tl:?}");
        assert!(tr[1] > 200 && tr[0] < 50 && tr[2] < 50, "TR={tr:?}");
        assert!(br[2] > 200 && br[0] < 50 && br[1] < 50, "BR={br:?}");
        assert!(bl[0] > 200 && bl[1] > 200 && bl[2] < 50, "BL={bl:?}");
    }

    fn synthetic_shadow_doc() -> DynamicImage {
        let (w, h) = (160u32, 120u32);
        let mut img = ImageBuffer::<Rgb<u8>, Vec<u8>>::new(w, h);
        for y in 0..h {
            for x in 0..w {
                let bg = (235.0 - (x as f32 / w as f32) * 120.0) as u8;
                let is_text = (40..120).contains(&x) && (50..62).contains(&y);
                let v = if is_text { bg / 6 } else { bg };
                img.put_pixel(x, y, Rgb([v, v, v]));
            }
        }
        DynamicImage::ImageRgb8(img)
    }

    #[test]
    fn magic_color_and_grayscale_crisp_normalize_shadow_gradient() {
        let doc = synthetic_shadow_doc();

        let mc = enhance_image(
            &doc,
            &EnhanceParams {
                preset: EnhancePreset::MagicColor,
                brightness: 0.0,
                contrast: 1.0,
                sharpness: 0.0,
                ..Default::default()
            },
        )
        .to_rgb8();
        let right_bg = mc.get_pixel(145, 20);
        assert!(
            right_bg[0] > 220 && right_bg[1] > 220 && right_bg[2] > 220,
            "MagicColor dark-side background should normalize toward white, got {right_bg:?}"
        );

        let gc = enhance_image(
            &doc,
            &EnhanceParams {
                preset: EnhancePreset::GrayscaleCrisp,
                brightness: 0.0,
                contrast: 1.0,
                sharpness: 0.0,
                ..Default::default()
            },
        )
        .to_luma8();
        let gc_right = gc.get_pixel(145, 20)[0];
        let gc_text = gc.get_pixel(80, 56)[0];
        assert!(gc_right > 210, "GrayscaleCrisp bg={gc_right}");
        assert!(gc_text < 90, "GrayscaleCrisp text={gc_text}");
    }

    #[test]
    fn bw_adaptive_produces_strictly_binary_output() {
        let (w, h) = (160u32, 120u32);
        let mut img = ImageBuffer::<Luma<u8>, Vec<u8>>::new(w, h);
        for y in 0..h {
            for x in 0..w {
                let bg = (200.0 - (x as f32 / w as f32) * 80.0) as u8;
                let is_text = (45..115).contains(&x) && (52..62).contains(&y);
                img.put_pixel(x, y, Luma([if is_text { 20 } else { bg }]));
            }
        }

        let out = enhance_image(
            &DynamicImage::ImageLuma8(img),
            &EnhanceParams {
                preset: EnhancePreset::BwAdaptive,
                brightness: 0.0,
                contrast: 1.0,
                sharpness: 0.0,
                ..Default::default()
            },
        )
        .to_luma8();

        for px in out.pixels() {
            assert!(px[0] == 0 || px[0] == 255, "non-binary pixel: {}", px[0]);
        }
        assert_eq!(out.get_pixel(80, 56)[0], 0);
        assert_eq!(out.get_pixel(10, 10)[0], 255);
    }

    #[test]
    fn detect_document_corners_finds_bright_rectangle() {
        let (w, h) = (320u32, 240u32);
        let mut img = ImageBuffer::<Rgb<u8>, Vec<u8>>::from_pixel(w, h, Rgb([15, 15, 20]));
        for y in 40..200 {
            for x in 50..270 {
                img.put_pixel(x, y, Rgb([240, 240, 235]));
            }
        }

        let corners = detect_document_corners(&DynamicImage::ImageRgb8(img));
        let expected = [[50.0, 40.0], [270.0, 40.0], [270.0, 200.0], [50.0, 200.0]];
        for (c, e) in corners.iter().zip(expected.iter()) {
            assert!(
                (c[0] - e[0]).abs() <= 12.0 && (c[1] - e[1]).abs() <= 12.0,
                "detected corner {c:?} too far from expected {e:?}"
            );
        }
    }

    #[test]
    fn deskew_image_straightens_tilted_text_lines() {
        let (w, h) = (300u32, 240u32);
        let mut img = ImageBuffer::<Rgb<u8>, Vec<u8>>::from_pixel(w, h, Rgb([255, 255, 255]));
        let rad = 4.0f32.to_radians();
        let slope = rad.tan();
        for row_base in [50.0f32, 90.0, 130.0, 170.0] {
            for x in 40..260 {
                let y_center = row_base + (x as f32 - 150.0) * slope;
                for dy in -2..=2 {
                    let y = (y_center.round() as i32 + dy).clamp(0, h as i32 - 1) as u32;
                    img.put_pixel(x, y, Rgb([15, 15, 15]));
                }
            }
        }
        let tilted = DynamicImage::ImageRgb8(img);
        let initial_skew = geometry::estimate_skew_angle(&tilted);
        assert!(
            (initial_skew - 4.0).abs() < 1.0,
            "expected ~4.0 deg skew, got {initial_skew}"
        );

        let straight = deskew_image(&tilted);
        let residual = geometry::estimate_skew_angle(&straight);
        assert!(
            residual.abs() < 1.0,
            "expected residual skew < 1.0 deg, got {residual}"
        );
    }

    fn point_in_convex_quad(p: [f32; 2], q: [[f32; 2]; 4]) -> bool {
        for i in 0..4 {
            let a = q[i];
            let b = q[(i + 1) % 4];
            let cross = (b[0] - a[0]) * (p[1] - a[1]) - (b[1] - a[1]) * (p[0] - a[0]);
            if cross < -1.0 {
                return false;
            }
        }
        true
    }

    #[test]
    fn detect_document_corners_encloses_border_clipped_perspective_paper() {
        let (w, h) = (320u32, 400u32);
        let mut img = ImageBuffer::<Rgb<u8>, Vec<u8>>::from_pixel(w, h, Rgb([20, 20, 24]));
        // 5-gon paper widening toward bottom-right and touching the right border (x=319).
        let poly = [
            [22.0f32, 6.0],
            [268.0, 6.0],
            [319.0, 260.0],
            [319.0, 376.0],
            [282.0, 392.0],
            [10.0, 392.0],
        ];
        for y in 0..h {
            for x in 0..w {
                let px = x as f32 + 0.5;
                let py = y as f32 + 0.5;
                let mut inside = false;
                let mut j = poly.len() - 1;
                for i in 0..poly.len() {
                    let yi = poly[i][1];
                    let yj = poly[j][1];
                    if ((yi > py) != (yj > py))
                        && (px < (poly[j][0] - poly[i][0]) * (py - yi) / (yj - yi) + poly[i][0])
                    {
                        inside = !inside;
                    }
                    j = i;
                }
                if inside {
                    img.put_pixel(x, y, Rgb([242, 242, 238]));
                }
            }
        }
        // Dark text blocks near the right edge that a naive 4-point RDP would slice through.
        for &(tx, ty) in &[(305u32, 290u32), (290, 360)] {
            for dy in 0..8 {
                for dx in 0..10 {
                    img.put_pixel((tx + dx).min(w - 1), (ty + dy).min(h - 1), Rgb([25, 25, 25]));
                }
            }
        }

        let corners = detect_document_corners(&DynamicImage::ImageRgb8(img));
        assert!(
            corners[2][0] >= 310.0,
            "BR corner {:?} should enclose right-border paper edge",
            corners[2]
        );
        assert!(point_in_convex_quad([305.0, 290.0], corners), "text (305,290) clipped by {corners:?}");
        assert!(point_in_convex_quad([290.0, 360.0], corners), "text (290,360) clipped by {corners:?}");
    }

    #[test]
    fn deskew_image_expands_canvas_without_clipping_corner_text() {
        let (w, h) = (300u32, 240u32);
        let mut img = ImageBuffer::<Rgb<u8>, Vec<u8>>::from_pixel(w, h, Rgb([255, 255, 255]));
        let rad = 4.0f32.to_radians();
        let slope = rad.tan();
        for row_base in [25.0f32, 80.0, 140.0, 205.0] {
            for x in 10..290 {
                let y_center = row_base + (x as f32 - 150.0) * slope;
                for dy in -2..=2 {
                    let y = (y_center.round() as i32 + dy).clamp(0, h as i32 - 1) as u32;
                    img.put_pixel(x, y, Rgb([15, 15, 15]));
                }
            }
        }
        let tilted = DynamicImage::ImageRgb8(img);
        let before_dark = tilted.to_luma8().pixels().filter(|p| p[0] < 160).count();

        let straight = deskew_image(&tilted);
        let (sw, sh) = straight.dimensions();
        assert!(sw >= w && sh >= h, "canvas should expand, got {sw}x{sh}");
        let luma = straight.to_luma8();
        let after_dark = luma.pixels().filter(|p| p[0] < 160).count();
        let (mut min_x, mut max_x) = (sw, 0u32);
        for (x, _, p) in luma.enumerate_pixels() {
            if p[0] < 160 {
                min_x = min_x.min(x);
                max_x = max_x.max(x);
            }
        }
        assert!(
            after_dark >= (before_dark * 9) / 10 && max_x.saturating_sub(min_x) >= 270,
            "corner text clipped during deskew: before={before_dark}, after={after_dark}, span={}..={}",
            min_x,
            max_x
        );
    }

    #[test]
    fn detect_document_corners_ignores_two_tone_desk_and_keyboard() {
        let (w, h) = (400u32, 480u32);
        let mut img = ImageBuffer::from_fn(w, h, |x, _| {
            if x < 180 {
                Rgb([20, 20, 25])
            } else {
                Rgb([155, 130, 100])
            }
        });
        let quad = [
            [80.0f32, 50.0],
            [310.0, 75.0],
            [345.0, 420.0],
            [45.0, 405.0],
        ];
        for y in 0..h {
            for x in 0..w {
                if point_in_convex_quad([x as f32 + 0.5, y as f32 + 0.5], quad) {
                    img.put_pixel(x, y, Rgb([238, 238, 235]));
                }
            }
        }
        // Place dark text blocks just inside each margin to verify no text is clipped.
        let text_blocks = [(92u32, 68u32), (288, 92), (320, 398), (62, 386)];
        for &(tx, ty) in &text_blocks {
            for dy in 0..6 {
                for dx in 0..10 {
                    img.put_pixel(tx + dx, ty + dy, Rgb([25, 25, 25]));
                }
            }
        }

        let corners = detect_document_corners(&DynamicImage::ImageRgb8(img));
        for (c, e) in corners.iter().zip(quad.iter()) {
            assert!(
                (c[0] - e[0]).abs() <= 12.0 && (c[1] - e[1]).abs() <= 12.0,
                "corner {c:?} drifted from paper edge {e:?}"
            );
        }
        for &(tx, ty) in &text_blocks {
            let p = [tx as f32 + 5.0, ty as f32 + 3.0];
            assert!(
                point_in_convex_quad(p, corners),
                "margin text {p:?} outside detected quad {corners:?}"
            );
        }
    }

    #[test]
    fn detect_document_corners_handles_full_bleed_shaded_paper_without_clipping_text() {
        let (w, h) = (400u32, 520u32);
        let mut img = ImageBuffer::from_fn(w, h, |x, _| {
            let t = x as f32 / (w - 1) as f32;
            let r = (225.0 - 60.0 * t).round() as u8;
            let g = (220.0 - 60.0 * t).round() as u8;
            let b = (210.0 - 58.0 * t).round() as u8;
            Rgb([r, g, b])
        });
        let text_blocks = [(18u32, 22u32), (345, 28), (350, 470), (22, 475)];
        for &(tx, ty) in &text_blocks {
            for dy in 0..10 {
                for dx in 0..16 {
                    img.put_pixel((tx + dx).min(w - 1), (ty + dy).min(h - 1), Rgb([28, 28, 30]));
                }
            }
        }

        let corners = detect_document_corners(&DynamicImage::ImageRgb8(img));
        assert!(
            corners[0][0] <= 10.0 && corners[0][1] <= 10.0,
            "TL {:?} should cover full-bleed paper",
            corners[0]
        );
        assert!(
            corners[1][0] >= 390.0 && corners[1][1] <= 10.0,
            "TR {:?} should cover full-bleed paper",
            corners[1]
        );
        assert!(
            corners[2][0] >= 390.0 && corners[2][1] >= 510.0,
            "BR {:?} should cover full-bleed paper",
            corners[2]
        );
        assert!(
            corners[3][0] <= 10.0 && corners[3][1] >= 510.0,
            "BL {:?} should cover full-bleed paper",
            corners[3]
        );
        for &(tx, ty) in &text_blocks {
            let p = [tx as f32 + 8.0, ty as f32 + 5.0];
            assert!(
                point_in_convex_quad(p, corners),
                "text block {p:?} clipped by {corners:?}"
            );
        }
    }

    #[test]
    fn detect_document_corners_encloses_text_on_shadowed_paper_edge_against_desk() {
        let (w, h) = (400u32, 520u32);
        let mut img = ImageBuffer::from_pixel(w, h, Rgb([28, 28, 34]));
        for y in 35..485 {
            for x in 40..360 {
                let t = (x - 40) as f32 / 319.0;
                let v = (235.0 - 100.0 * t).round() as u8;
                img.put_pixel(x, y, Rgb([v, v.saturating_sub(2), v.saturating_sub(5)]));
            }
        }
        let text_blocks = [(55u32, 55u32), (325, 90), (330, 440), (60, 445)];
        for &(tx, ty) in &text_blocks {
            for dy in 0..8 {
                for dx in 0..12 {
                    img.put_pixel(tx + dx, ty + dy, Rgb([20, 20, 22]));
                }
            }
        }

        let corners = detect_document_corners(&DynamicImage::ImageRgb8(img));
        assert!(
            corners[0][0] >= 25.0 && corners[1][0] <= 375.0,
            "detected quad {corners:?} expanded too far into dark desk"
        );
        for &(tx, ty) in &text_blocks {
            let p = [tx as f32 + 6.0, ty as f32 + 4.0];
            assert!(
                point_in_convex_quad(p, corners),
                "shadowed text block {p:?} clipped by {corners:?}"
            );
        }
    }

    #[test]
    fn detect_document_corners_ignores_bright_patterned_deskmat_and_white_desk_corners() {
        let (w, h) = (400u32, 520u32);
        let mut img = ImageBuffer::from_pixel(w, h, Rgb([22, 22, 26]));

        // Monochrome anime-style patterned region on the left of the deskmat (separated by dark gap).
        for y in 0..420u32 {
            for x in 0..88u32 {
                let stripe = ((x + y) / 14).is_multiple_of(2);
                let px = if stripe {
                    Rgb([175, 172, 168])
                } else {
                    Rgb([32, 32, 36])
                };
                img.put_pixel(x, y, px);
            }
        }
        // White desk strips with dark lines at bottom-left and bottom-right.
        for y in 465..520u32 {
            for x in 0..180u32 {
                let px = if (x % 20) < 3 {
                    Rgb([40, 40, 42])
                } else {
                    Rgb([220, 218, 214])
                };
                img.put_pixel(x, y, px);
            }
        }
        for y in 455..520u32 {
            for x in 325..400u32 {
                img.put_pixel(x, y, Rgb([222, 220, 216]));
            }
        }

        // Warm off-white notebook page in the center.
        for y in 95..435u32 {
            for x in 95..325u32 {
                img.put_pixel(x, y, Rgb([212, 205, 195]));
            }
        }
        let text_blocks = [(115u32, 115u32), (295, 120), (295, 405), (115, 405)];
        for &(tx, ty) in &text_blocks {
            for dy in 0..8 {
                for dx in 0..12 {
                    img.put_pixel(tx + dx, ty + dy, Rgb([28, 28, 30]));
                }
            }
        }

        let corners = detect_document_corners(&DynamicImage::ImageRgb8(img));
        let expected = [[95.0, 95.0], [325.0, 95.0], [325.0, 435.0], [95.0, 435.0]];
        for (c, e) in corners.iter().zip(expected.iter()) {
            assert!(
                (c[0] - e[0]).abs() <= 18.0 && (c[1] - e[1]).abs() <= 18.0,
                "corner {c:?} overshot from notebook edge {e:?}"
            );
        }
        for &(tx, ty) in &text_blocks {
            let p = [tx as f32 + 6.0, ty as f32 + 4.0];
            assert!(
                point_in_convex_quad(p, corners),
                "notebook text {p:?} clipped by {corners:?}"
            );
        }
    }

    #[test]
    fn detect_document_corners_handles_binder_holes_and_thin_deskmat_bridge() {
        let (w, h) = (400u32, 520u32);
        let mut img = ImageBuffer::from_pixel(w, h, Rgb([22, 22, 26]));

        // Bright anime patch on top-left separated by only a thin 6px shadow from paper left edge x=88.
        for y in 0..260u32 {
            for x in 0..82u32 {
                img.put_pixel(x, y, Rgb([205, 205, 205]));
            }
            for x in 82..88u32 {
                img.put_pixel(x, y, Rgb([55, 55, 58]));
            }
        }
        // Bright white desk strip at bottom separated by a 30px dark deskmat strip.
        for y in 465..520u32 {
            for x in 0..w {
                img.put_pixel(x, y, Rgb([220, 218, 214]));
            }
        }
        // Notebook paper x=88..328, y=95..435.
        for y in 95..435u32 {
            for x in 88..328u32 {
                img.put_pixel(x, y, Rgb([208, 200, 190]));
            }
        }
        // Column of dark circular binder holes along the right edge x=316..324, spaced every 20px.
        let mut cy = 110i32;
        while cy <= 420 {
            for y in (cy - 4)..=(cy + 4) {
                for x in 316..=324i32 {
                    let dx = x - 320;
                    let dy = y - cy;
                    if dx * dx + dy * dy <= 16 {
                        img.put_pixel(x as u32, y as u32, Rgb([26, 26, 28]));
                    }
                }
            }
            cy += 20;
        }
        let text_blocks = [(105u32, 115u32), (285, 120), (285, 405), (105, 405)];
        for &(tx, ty) in &text_blocks {
            for dy in 0..8 {
                for dx in 0..12 {
                    img.put_pixel(tx + dx, ty + dy, Rgb([28, 28, 30]));
                }
            }
        }

        let corners = detect_document_corners(&DynamicImage::ImageRgb8(img));
        let expected = [[88.0, 95.0], [328.0, 95.0], [328.0, 435.0], [88.0, 435.0]];
        for (c, e) in corners.iter().zip(expected.iter()) {
            assert!(
                (c[0] - e[0]).abs() <= 15.0 && (c[1] - e[1]).abs() <= 15.0,
                "corner {c:?} drifted from notebook edge {e:?}"
            );
        }
        for &(tx, ty) in &text_blocks {
            let p = [tx as f32 + 6.0, ty as f32 + 4.0];
            assert!(
                point_in_convex_quad(p, corners),
                "notebook text {p:?} clipped by {corners:?}"
            );
        }
    }

    #[test]
    fn estimate_skew_angle_ignores_dark_border_sliver_on_straight_page() {
        let (w, h) = (400u32, 500u32);
        let border_x = (w as f32 * 0.03).ceil() as u32;
        let border_y = (h as f32 * 0.03).ceil() as u32;
        let mut img = ImageBuffer::from_fn(w, h, |x, y| {
            // 3% dark border sliver on edges (slightly slanted on left to mimic warp residue).
            let left_sliver = border_x.saturating_sub((y / 120).min(border_x));
            if x < left_sliver || x >= w - border_x || y < border_y || y >= h - border_y {
                Rgb([20, 20, 25])
            } else {
                Rgb([245, 245, 245])
            }
        });
        for row_y in [80u32, 140, 200, 260, 320, 380, 420] {
            for x in 40..360 {
                for dy in -2i32..=2 {
                    let y = (row_y as i32 + dy) as u32;
                    img.put_pixel(x, y, Rgb([20, 20, 20]));
                }
            }
        }

        let angle = geometry::estimate_skew_angle(&DynamicImage::ImageRgb8(img));
        assert_eq!(angle, 0.0, "expected 0.0 skew on straight page with 3% border sliver, got {angle}");
    }

    #[test]
    fn magic_color_and_grayscale_crisp_flatten_corner_vignette_and_tint() {
        let (w, h) = (200u32, 200u32);
        let mut img = ImageBuffer::from_fn(w, h, |x, y| {
            let dx = (x as f32 - 100.0) / 100.0;
            let dy = (y as f32 - 100.0) / 100.0;
            let t = ((dx * dx + dy * dy) / 2.0).sqrt().clamp(0.0, 1.0);
            let r = (245.0 + t * (170.0 - 245.0)).round() as u8;
            let g = (245.0 + t * (165.0 - 245.0)).round() as u8;
            let b = (245.0 + t * (148.0 - 245.0)).round() as u8;
            Rgb([r, g, b])
        });

        // Center text, near-corner text, and red/blue logo block.
        for y in 96..104 {
            for x in 85..115 {
                img.put_pixel(x, y, Rgb([22, 22, 22]));
            }
        }
        for y in 18..25 {
            for x in 18..42 {
                img.put_pixel(x, y, Rgb([22, 22, 22]));
            }
        }
        for y in 140..152 {
            for x in 140..152 {
                img.put_pixel(x, y, Rgb([210, 35, 35]));
            }
            for x in 152..164 {
                img.put_pixel(x, y, Rgb([35, 65, 210]));
            }
        }

        let doc = DynamicImage::ImageRgb8(img);
        let mc = enhance_image(
            &doc,
            &EnhanceParams {
                preset: EnhancePreset::MagicColor,
                brightness: 0.0,
                contrast: 1.0,
                sharpness: 0.0,
                ..Default::default()
            },
        )
        .to_rgb8();

        let center_bg = mc.get_pixel(100, 80);
        let corners = [
            mc.get_pixel(5, 5),
            mc.get_pixel(194, 5),
            mc.get_pixel(5, 194),
            mc.get_pixel(194, 194),
        ];
        for c in corners.iter().chain(std::iter::once(&center_bg)) {
            assert!(
                c[0] >= 248 && c[1] >= 248 && c[2] >= 248,
                "MagicColor bg should be near-pure white, got {c:?}"
            );
        }
        for c in corners {
            for ch in 0..3 {
                let diff = c[ch].abs_diff(center_bg[ch]);
                assert!(
                    diff <= 6,
                    "MagicColor corner {c:?} vs center {center_bg:?} ch {ch} diff={diff}"
                );
            }
        }

        let mc_center_text = mc.get_pixel(100, 100);
        let mc_corner_text = mc.get_pixel(30, 21);
        assert!(
            mc_center_text[0] < 80 && mc_center_text[1] < 80 && mc_center_text[2] < 80,
            "MagicColor center text={mc_center_text:?}"
        );
        assert!(
            mc_corner_text[0] < 80 && mc_corner_text[1] < 80 && mc_corner_text[2] < 80,
            "MagicColor corner text={mc_corner_text:?}"
        );

        let red_logo = mc.get_pixel(146, 146);
        let blue_logo = mc.get_pixel(158, 146);
        assert!(
            red_logo[0] as i16 - red_logo[2] as i16 > 60,
            "MagicColor red logo lost color: {red_logo:?}"
        );
        assert!(
            blue_logo[2] as i16 - blue_logo[0] as i16 > 60,
            "MagicColor blue logo lost color: {blue_logo:?}"
        );

        let gc = enhance_image(
            &doc,
            &EnhanceParams {
                preset: EnhancePreset::GrayscaleCrisp,
                brightness: 0.0,
                contrast: 1.0,
                sharpness: 0.0,
                ..Default::default()
            },
        )
        .to_luma8();

        let gc_center = gc.get_pixel(100, 80)[0];
        let gc_corners = [
            gc.get_pixel(5, 5)[0],
            gc.get_pixel(194, 5)[0],
            gc.get_pixel(5, 194)[0],
            gc.get_pixel(194, 194)[0],
        ];
        assert!(gc_center >= 248, "GrayscaleCrisp center={gc_center}");
        for c in gc_corners {
            assert!(c >= 248, "GrayscaleCrisp corner={c}");
        }
        assert!(gc.get_pixel(100, 100)[0] < 80, "GrayscaleCrisp center text={}", gc.get_pixel(100, 100)[0]);
        assert!(gc.get_pixel(30, 21)[0] < 80, "GrayscaleCrisp corner text={}", gc.get_pixel(30, 21)[0]);
    }

    #[test]
    fn warp_perspective_handles_normalized_corners_without_blank_output() {
        let mut img = ImageBuffer::<Rgb<u8>, Vec<u8>>::from_pixel(200, 300, Rgb([230, 225, 210]));
        for y in 120..180 {
            for x in 60..140 {
                img.put_pixel(x, y, Rgb([20, 20, 20]));
            }
        }
        let norm_corners = [[0.1, 0.1], [0.9, 0.1], [0.9, 0.9], [0.1, 0.9]];
        let warped = warp_perspective(&DynamicImage::ImageRgb8(img), norm_corners);
        assert_eq!(warped.dimensions(), (160, 240));
        let has_dark_ink = warped
            .to_rgb8()
            .pixels()
            .any(|p| p[0] < 60 && p[1] < 60 && p[2] < 60);
        assert!(has_dark_ink, "warped output should preserve dark content");
    }

    #[test]
    fn detect_document_corners_separates_neutral_paper_from_warm_peach_folder_and_plastic_frame() {
        let mut img = ImageBuffer::from_pixel(480u32, 640u32, Rgb([28u8, 30, 34]));
        // Outer frosted plastic rim + warm peach/tan folder backing.
        for y in 70u32..570 {
            for x in 50u32..430 {
                let is_rim = !(58..422).contains(&x) || !(78..562).contains(&y);
                let px = if is_rim {
                    Rgb([185, 185, 188])
                } else {
                    Rgb([224, 174, 132])
                };
                img.put_pixel(x, y, px);
            }
        }
        // Inner neutral off-white paper with dark text strokes.
        for y in 110u32..530 {
            for x in 95u32..385 {
                img.put_pixel(x, y, Rgb([210, 212, 208]));
            }
        }
        for row in (135u32..500).step_by(28) {
            for x in 120u32..355 {
                if (x / 6) % 3 != 0 {
                    img.put_pixel(x, row, Rgb([40, 42, 46]));
                }
            }
        }

        let corners = order_corners(detect_document_corners(&DynamicImage::ImageRgb8(img)));
        assert!(
            corners[0][0] >= 75.0 && corners[0][0] <= 112.0 && corners[0][1] >= 90.0 && corners[0][1] <= 128.0,
            "TL should lock onto inner paper, got {:?}",
            corners[0]
        );
        assert!(
            corners[1][0] >= 368.0 && corners[1][0] <= 405.0 && corners[1][1] >= 90.0 && corners[1][1] <= 128.0,
            "TR should lock onto inner paper, got {:?}",
            corners[1]
        );
        assert!(
            corners[2][0] >= 368.0 && corners[2][0] <= 405.0 && corners[2][1] >= 512.0 && corners[2][1] <= 550.0,
            "BR should lock onto inner paper, got {:?}",
            corners[2]
        );
        assert!(
            corners[3][0] >= 75.0 && corners[3][0] <= 112.0 && corners[3][1] >= 512.0 && corners[3][1] <= 550.0,
            "BL should lock onto inner paper, got {:?}",
            corners[3]
        );
    }

    #[test]
    fn detect_document_corners_bridges_horizontal_white_desk_band_across_side_edges() {
        let mut img = ImageBuffer::from_fn(480u32, 640u32, |_x, y| {
            if y < 410 {
                Rgb([34u8, 36, 40])
            } else if y < 510 {
                Rgb([222, 222, 220])
            } else {
                Rgb([26, 28, 32])
            }
        });
        // Paper at x in 80..400, y in 90..580 with subtle bottom shading and thin side shadow.
        for y in 90u32..580 {
            let t = (y - 90) as f32 / 490.0;
            let shade = (232.0 - t * 38.0).round() as u8;
            for x in 80u32..400 {
                img.put_pixel(x, y, Rgb([shade, shade, shade.saturating_sub(2)]));
            }
            let shadow = shade.saturating_sub(32);
            img.put_pixel(79, y, Rgb([shadow, shadow, shadow]));
            img.put_pixel(400, y, Rgb([shadow, shadow, shadow]));
        }
        for row in (130u32..555).step_by(32) {
            for x in 105u32..375 {
                if (x / 5) % 2 == 0 {
                    img.put_pixel(x, row, Rgb([38, 40, 44]));
                }
            }
        }

        let corners = order_corners(detect_document_corners(&DynamicImage::ImageRgb8(img)));
        assert!(
            corners[0][0] >= 62.0 && corners[0][0] <= 95.0 && corners[0][1] >= 72.0 && corners[0][1] <= 108.0,
            "TL should match paper corner, got {:?}",
            corners[0]
        );
        assert!(
            corners[1][0] >= 385.0 && corners[1][0] <= 418.0 && corners[1][1] >= 72.0 && corners[1][1] <= 108.0,
            "TR should match paper corner, got {:?}",
            corners[1]
        );
        assert!(
            corners[2][0] >= 382.0 && corners[2][0] <= 418.0 && corners[2][1] >= 560.0 && corners[2][1] <= 598.0,
            "BR should not truncate at white band, got {:?}",
            corners[2]
        );
        assert!(
            corners[3][0] >= 62.0 && corners[3][0] <= 98.0 && corners[3][1] >= 560.0 && corners[3][1] <= 598.0,
            "BL should not truncate at white band, got {:?}",
            corners[3]
        );
    }
}
