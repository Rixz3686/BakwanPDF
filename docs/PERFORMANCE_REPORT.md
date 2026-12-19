# BakwanPDF Performance Report

## 1. Core Pipeline Benchmarks (`release` profile)

Measured via `cargo test -p bakwan-core --test perf_smoke --release -- --nocapture` on a `1200x1600` synthetic document image (`MagicColor` preset, A4 JPEG quality 85, `280px` PDFium thumbnail, 2-page PDF):

| Operation | Baseline | After Opts | Notes |
| :--- | ---: | ---: | :--- |
| `detect_document_corners` (1200x1600) | `18.47 ms` | `28.50 ms` | Paper-likelihood map + oriented 4-side Hough + binder-hole-safe contour refinement |
| `enhance_image` (`MagicColor`) | `174.99 ms` | `46.09 ms` | ~3.8x faster (SIMD bg resize, separable morph, 256-LUT, Rayon) |
| `make_proxy` (1400px) | — | `4.18 ms` | `fast_image_resize` SIMD Bilinear |
| `fit_to_hvs_a4` (edge-to-edge A4) | — | `6.67 ms` | `fast_image_resize` SIMD CatmullRom |
| `build_pdf_from_images` (2 pages A4) | — | `35.72 ms` | Parallel `rayon` JPEG encoding |
| `PdfiumWorker` cold open + render (page 0) | `17.22 ms` | `12.23 ms` | First open of PDF on worker thread (replaces legacy `PdfThumbRenderer`) |
| `PdfiumWorker` warm open-doc render (page 1) | `17.22 ms` | `3.45 ms` | Cached `LruCache<u64, (PathBuf, PdfDocument)>` (cap 6) |
| `PdfiumWorker::render_tile` (600x600 viewport) | — | `4.63 ms` | Viewport-clipped tile at `2400x3200` logical resolution |
| `run_windows_ocr_on_image` (320x120) | ~300+ ms (PowerShell + disk PNG) | `18.61 ms` | Direct in-memory WinRT `SoftwareBitmap` + `OcrEngine` |

## 2. Frontend Production Bundle (`vite build`)

- `dist/index.html`: `0.47 kB` (gzip `0.33 kB`)
- `dist/assets/index-B-gOFdJy.css`: `29.69 kB` (gzip `6.38 kB`)
- `dist/assets/index--pQoXnSu.js`: `439.24 kB` (gzip `118.14 kB`)

## 3. Runtime & Hardware Acceleration Optimizations Implemented

- **Priority `PdfiumWorker` + Open-Doc Cache + Byte-Budgeted LRU**: Dedicated OS thread uses `BinaryHeap` priority queue (`High`/`Normal`/`Low`), cooperative `CancellationToken` abort on fast scroll, `LruCache` of 6 open `PdfDocument` handles (evicted on delete/rename/exit), `render_tile` viewport clipping, and `ByteLruCache` (128 MB RAM budget) for both `RgbaImage` and PNG caches.
- **`bakwan://` Custom URI Scheme & Raw RGBA Pipeline (`src-tauri/src/protocol.rs`)**: Streams `/pdf-page`, `/pdf-tile`, `/scanner-preview` (`?fmt=rgba` or `png`), and `/recent-thumb` directly from Rust memory with `Cache-Control` headers, bypassing base64/IPC JSON overhead.
- **Seamless PDF Viewer (`PdfViewerView.tsx`)**: Progressive dual-layer rendering (instant 240px base -> HiDPI crossfade), viewport tile rendering at zoom `> 150%`, predictive lookahead prefetch (`Priority::Low`) with stale cancellation, and strict DOM virtualization in continuous scroll mode.
- **Memory-Bounded Scanner Pipeline (`src-tauri/src/state.rs`, `src-tauri/src/commands/scanner.rs`)**: Eliminates the ~80–110 MB/page RAM spike (`~845 MB` on multi-photo batches) by dropping permanent `raw_full`/`scanned_full` RAM buffers: full-res source images load on demand from disk, proxies use JPEG Q88 (instead of uncompressed PNG), `warped_full`/`warped_proxy_rgba` are LRU-capped at `MAX_ACTIVE_WARPED_PAGES = 2` (with lazy regeneration on `/scanner-preview/.../warped/...?fmt=rgba`), scanned outputs spill to JPEG Q92 disk cache (`scanned_cache_path`), and batch scan / PDF (`build_pdf_from_jpegs`) / image export execute in bounded 2–4 page parallel chunks.
- **WebGL2 GPU Live Scanner (`ScannerGlCanvas.tsx`)**: Renders `warped_proxy_rgba` directly onto a WebGL2 fragment shader canvas (`0 ms` slider latency at 60–120 FPS without debounce), committing to Rust SIMD/Rayon `scannerUpdateEnhance` on pointer/key release.
- **Persistent Disk Thumbnail Cache (`src-tauri/src/store.rs`)**: Caches page-0 `220px` thumbnails under `app_cache_dir/thumbs/{sha256_16}_{mtime}.png` (auto-pruned at 200 files).
- **Native In-Memory Windows OCR (`crates/bakwan-core/src/ocr.rs`)**: Direct WinRT `Windows::Media::Ocr::OcrEngine` + `SoftwareBitmap::CreateCopyWithAlphaFromBuffer` via `windows 0.62` (zero PowerShell spawn, zero temp PNG disk I/O).
- **SIMD + Rayon Core & WebView2 GPU Rasterization**: `fast_image_resize` (AVX2/SSE4.1/NEON), `rayon` multi-threaded pipelines, and WebView2 GPU/OOP rasterization flags in `tauri.conf.json`.
