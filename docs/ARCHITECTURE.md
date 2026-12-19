# BakwanPDF Target Architecture

## 1. Cargo Workspace Layout

```text
PDFTools/
├── Cargo.toml                  # Workspace root (`crates/bakwan-core`, `src-tauri`, resolver 2)
├── crates/bakwan-core/         # UI-agnostic Rust core (vision, pdf, ocr, tools, state, jobs, error)
├── src-tauri/                  # Tauri 2 desktop host, security validation, IPC commands, WebView2 GPU flags
├── frontend/                   # React 19 + TypeScript + Vite 6 + Tailwind 4 UI (`public/bakwan_mascot.png`)
├── libs/pdfium.dll             # Native PDFium x64 binary
└── docs/                       # Architecture, audits, security, performance reports
```

## 2. Data, Caching & Hardware Acceleration Flow

- **State ownership**: Rust `BackendState` (`src-tauri/src/state.rs`) owns `AppState`, memory-bounded `ScannerBuffers` (`raw_proxy_bytes`, `warped_full`, `warped_proxy_rgba`, `warped_proxy_bytes`, `scanned_cache_path`, `owned_source_path`, `preview_bytes`, `last_used_seq`), `scanner_lru_seq`, `PdfiumWorker`, byte-budgeted `pdf_png_cache` (`ByteLruCache<(u64, usize, u32), Vec<u8>>`, 128 MB), `render_cancels`, `cache_dir`, and active job `CancellationToken`s behind `Mutex`.
- **SIMD + Rayon vision pipeline**: `bakwan-core::vision::simd` uses `fast_image_resize` (AVX2/SSE4.1/NEON runtime SIMD dispatch) for `make_proxy`, `fit_to_hvs_a4`, `merge_id_card`, `detect_document_corners`, `estimate_skew_angle`, and background estimation; `geometry.rs` combines a color-aware paper likelihood map, oriented 4-side Hough line proposals, and binder-hole-safe contour refinement; `enhance.rs` uses separable 1D morphology, precomputed 256-entry LUTs, and `rayon` parallel pixel loops.
- **Memory-bounded scanner cache & WebGL2 live preview**: Full-res raw source images stay on disk (`page.path`) and are loaded on demand; proxy/preview buffers store compressed JPEG Q88 (`raw_proxy_bytes`, `warped_proxy_bytes`, `preview_bytes`); `warped_full`/`warped_proxy_rgba` are capped to `MAX_ACTIVE_WARPED_PAGES = 2` via LRU eviction (`evict_inactive_warped`), with lazy regeneration in `protocol.rs` when switching back to an older scanned page; full-res scanned outputs spill to JPEG Q92 files in `scanner_cache_dir()` (`scanned_cache_path`) and are deleted via `Drop` on replace/remove/clear and `WindowEvent::Destroyed`. `ScannerGlCanvas.tsx` uploads raw RGBA to a WebGL2 fragment shader for 0 ms slider latency (60–120 FPS) and commits to Rust SIMD/Rayon on release.
- **Multi-threaded PDF & batch pipelines (`rayon`)**: `compress_pdf`, `export_pdf_to_images` (4-page chunks), `build_pdf_from_images` / `build_pdf_from_jpegs` (chunked scanner PDF export), `toolkit_import_pdfs`, `scanner_import_images`, `scanner_run_batch_scan`, `batch_run` (bounded chunks 2–4), and `ocr_extract_pdf_batch` (bounded chunks 2–4) process pages and files in parallel across CPU cores with bounded peak RAM.
- **Offline OCR routing (`bakwan-core::ocr`)**: Extracts native PDF text via `PdfiumWorker`, auto-detects `tesseract` across `PATH` and standard Windows install paths, and runs direct in-memory WinRT `Windows::Media::Ocr::OcrEngine` via `windows 0.62` (zero PowerShell spawn, zero temp PNG disk I/O).
- **`bakwan://` Custom URI Scheme & Fast Binary IPC**: `src-tauri/src/protocol.rs` serves `/pdf-page`, `/pdf-tile`, `/scanner-preview` (`?fmt=rgba` or JPEG/PNG with magic-byte MIME detection), and `/recent-thumb` directly from Rust memory/cache; fallback IPC commands transfer raw bytes via `tauri::ipc::Response` (`ArrayBuffer`).
- **Priority `PdfiumWorker` isolation**: `PdfiumWorker` (`crates/bakwan-core/src/pdf/renderer.rs`) owns `Pdfium`, a 6-doc `LruCache`, a 128 MB `ByteLruCache` keyed by `(u64, PathBuf, usize, u32)` with `EvictPath`/`ClearDocuments` invalidation, and a `BinaryHeap` priority queue (`High`/`Normal`/`Low`) with `CancellationToken` abort and `render_tile` clipping on a dedicated OS thread.
- **Seamless PDF Viewer & WebView2 OOP GPU rasterization**: `PdfViewerView.tsx` uses progressive dual-layer rendering (240px -> HiDPI), viewport tile rendering at `zoom > 150%`, predictive lookahead prefetch, and virtualized continuous scroll; `tauri.conf.json` configures WebView2 GPU/OOP rasterization flags; `ScannerMultiPreview` caches blob URLs by page signature.
