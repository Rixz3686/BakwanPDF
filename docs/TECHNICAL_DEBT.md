# Technical Debt Register

## Resolved
- **Legacy `egui` UI files**: Removed; root `Cargo.toml` is a pure virtual workspace (`crates/bakwan-core`, `src-tauri`).
- **OCR integration & native WinRT in-memory Windows OCR**: Implemented PDFium digital text extraction, `tesseract` path auto-detection, and direct in-memory WinRT `Windows::Media::Ocr::OcrEngine` via `windows 0.62` (`crates/bakwan-core/src/ocr.rs`), eliminating PowerShell process spawn and temp PNG disk I/O.
- **Cooperative job & render cancellation**: Implemented via `CancellationToken` (`Arc<AtomicBool>`) in `crates/bakwan-core/src/jobs.rs` for batch jobs and `PdfiumWorker` priority render cancellation.
- **Per-miss `load_pdf_from_file` & unbounded item LRU**: Resolved via open-document `LruCache` (capacity 6, evicted on rename/delete/exit), `BinaryHeap` priority queue (`High`/`Normal`/`Low`), `render_tile` viewport clipping, and `ByteLruCache` (128 MB RAM budget).
- **Scanner IPC/slider latency**: Resolved via `bakwan://` custom URI scheme (`?fmt=rgba`), `warped_proxy_rgba`, and WebGL2 fragment shader live preview (`ScannerGlCanvas.tsx`) with commit-on-release to Rust SIMD/Rayon.
- **Serial PDF/batch/OCR bottlenecks**: Parallelized `compress_pdf`, `export_pdf_to_images`, `toolkit_import_pdfs`, `batch_run`, `ocr_extract_pdf_batch`, `detect_document_corners`, and `estimate_skew_angle` with `rayon` + `fast_image_resize` SIMD.
- **PDFium DLL build lock**: Resolved via size-checked `pdfium.dll` copy in `src-tauri/build.rs`.
- **Scanner unbounded RAM growth (`~80–110 MB/page`)**: Resolved by removing permanent `raw_full`/`scanned_full` RAM caches, switching proxies to JPEG Q88, LRU-capping `warped_full`/`warped_proxy_rgba` at `MAX_ACTIVE_WARPED_PAGES = 2` (with lazy protocol regeneration), spilling scanned outputs to RAII-cleaned JPEG Q92 files in `scanner_cache_dir()`, and chunking batch scan/PDF/image export (`build_pdf_from_jpegs`).
- **Dead-code & helper duplication cleanup**: Removed unused `PdfThumbRenderer`, `process_batch_full`, and unused i18n/export symbols; deduplicated PDF loading via `PdfSourceData::load_document` and frontend source selection via `useActivePdfSource`.

## Remaining Low-Priority Items
1. **String-based errors in legacy `bakwan-core` helpers (`Result<_, String>`)**: Core modules still mix `CoreError` and `Result<_, String>`; gradually unifying on `CoreError` will improve structured error handling.
