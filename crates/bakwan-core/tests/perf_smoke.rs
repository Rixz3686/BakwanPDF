use std::time::Instant;

use bakwan_core::pdf::{PdfiumWorker, RenderPriority, build_pdf_from_images};
use bakwan_core::state::{EnhanceParams, EnhancePreset, ExportConfig, PageSize};
use bakwan_core::vision::{detect_document_corners, enhance_image, fit_to_hvs_a4, make_proxy};
use image::{DynamicImage, Rgb, RgbImage};

#[test]
fn benchmark_core_pipeline() {
    let mut img = RgbImage::from_pixel(1200, 1600, Rgb([40, 42, 48]));
    for y in 120..1480 {
        for x in 100..1100 {
            img.put_pixel(x, y, Rgb([235, 235, 230]));
        }
    }
    let dyn_img = DynamicImage::ImageRgb8(img);

    let t0 = Instant::now();
    let corners = detect_document_corners(&dyn_img);
    let detect_ms = t0.elapsed().as_secs_f64() * 1000.0;
    assert_eq!(corners.len(), 4);

    let params = EnhanceParams {
        preset: EnhancePreset::MagicColor,
        brightness: 0.0,
        contrast: 1.0,
        sharpness: 0.3,
        ..Default::default()
    };
    let t1 = Instant::now();
    let enhanced = enhance_image(&dyn_img, &params);
    let enhance_ms = t1.elapsed().as_secs_f64() * 1000.0;

    let t_proxy = Instant::now();
    let proxy = make_proxy(&dyn_img, 1400);
    let proxy_ms = t_proxy.elapsed().as_secs_f64() * 1000.0;
    assert!(proxy.width() <= 1400);

    let t_a4 = Instant::now();
    let fitted = fit_to_hvs_a4(&enhanced);
    let fit_a4_ms = t_a4.elapsed().as_secs_f64() * 1000.0;
    assert!(fitted.width() > 0);

    let cfg = ExportConfig {
        page_size: PageSize::A4,
        jpeg_quality: 85,
    };
    let t2 = Instant::now();
    let pdf_bytes = build_pdf_from_images(&[enhanced.clone(), enhanced], &cfg).expect("build pdf");
    let build_pdf_ms = t2.elapsed().as_secs_f64() * 1000.0;

    let tmp = std::env::temp_dir().join("bakwan_perf_smoke.pdf");
    std::fs::write(&tmp, &pdf_bytes).expect("write temp pdf");

    let worker = PdfiumWorker::new(64);
    let t_cold = Instant::now();
    let p0 = worker.render_page_with_priority(10, tmp.clone(), 0, 280, RenderPriority::High, None);
    let pdfium_cold_ms = t_cold.elapsed().as_secs_f64() * 1000.0;
    assert!(p0.is_some());

    let t_warm = Instant::now();
    let p1 = worker.render_page_with_priority(10, tmp.clone(), 1, 280, RenderPriority::High, None);
    let pdfium_warm_doc_ms = t_warm.elapsed().as_secs_f64() * 1000.0;
    assert!(p1.is_some());

    let t_tile = Instant::now();
    let tile = worker.render_tile(10, tmp.clone(), 0, 2400, 3200, 200, 200, 600, 600, RenderPriority::High, None);
    let pdfium_tile_ms = t_tile.elapsed().as_secs_f64() * 1000.0;
    assert!(tile.is_some());

    worker.evict_path(tmp.clone());
    let _ = std::fs::remove_file(&tmp);

    #[cfg(target_os = "windows")]
    let win_ocr_ms = {
        let ocr_img = DynamicImage::ImageRgb8(RgbImage::from_pixel(320, 120, Rgb([255, 255, 255])));
        let t_ocr = Instant::now();
        let _ = bakwan_core::ocr::run_windows_ocr_on_image(&ocr_img, "eng");
        t_ocr.elapsed().as_secs_f64() * 1000.0
    };
    #[cfg(not(target_os = "windows"))]
    let win_ocr_ms = 0.0;

    println!(
        "PERF_MS detect={detect_ms:.2} enhance={enhance_ms:.2} make_proxy={proxy_ms:.2} fit_a4={fit_a4_ms:.2} build_pdf={build_pdf_ms:.2} pdfium_cold={pdfium_cold_ms:.2} pdfium_warm_doc={pdfium_warm_doc_ms:.2} pdfium_tile={pdfium_tile_ms:.2} win_ocr={win_ocr_ms:.2}"
    );
}
