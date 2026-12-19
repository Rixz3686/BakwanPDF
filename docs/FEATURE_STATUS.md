# BakwanPDF Feature Status

| Module | Feature | Status | Notes |
| :--- | :--- | :--- | :--- |
| Core | `bakwan-core` decoupling | Done | Zero `egui` deps; 60 unit tests + 1 `perf_smoke` test |
| Core | `PdfiumWorker` + `libs/pdfium.dll` | Done | Thread-safe worker + metadata & text extraction + PNG cache |
| Core | `ocr` module | Done | PDFium text layer + built-in `Windows OCR` + `Tesseract` auto-detect + chunked parallel batch OCR + `OcrDrawer` searchable PDF export (`ocrLang` wired) |
| Core | SIMD + Rayon vision & PDF pipeline | Done | `fast_image_resize` SIMD, LUTs, separable morph, parallel `compress_pdf`, `export_pdf_to_images`, `build_pdf_from_images` / `build_pdf_from_jpegs` |
| Tauri 2 | `bakwan-tauri` runtime & IPC | Done | Memory-bounded `ScannerBuffers` + RAII disk cache cleanup, JPEG/PNG `Response`, WebView2 OOP GPU flags, security validation, 10 unit tests |
| Frontend | React 19 + TS + Vite 6 + Tailwind 4 | Done | Dark Slate + Golden Amber tokens, windowed `1366x860` layout, 15 Vitest tests (0 `act()` warnings) |
| Workspace | Recent files, quick tools, default naming | Done | Default export/save naming `BakwanPDF_YYYY-MM-DD_HH-MM-SS.<ext>` |
| Viewer | PDF single/two-page view, zoom, fit, text search | Done | `bakwan://` custom protocol, progressive dual-layer, viewport tiling, lookahead prefetch, virtualization, multi-PDF switcher (`useActivePdfSource`) |
| Scanner | Import, auto-detect, manual 4-corner crop, rotate, edge-to-edge HVS A4 | Done | Paper-likelihood + oriented Hough corner detect, `warped_full` + WebGL2 preview |
| Scanner | Batch Scan + live progress + checkbox-synced export | Done | Skips scanned pages, emits `scanner-scan-progress`, disk-spilled JPEG Q92 `scanned_cache_path` + chunked export (`build_pdf_from_jpegs`) |
| Scanner | Multi Preview + Pointer-Drag Reorder | Done | Scanned filter, position dropdown/buttons, cached blob URLs, Tauri-safe pointer drag |
| Toolkit | Import, grid, reorder, select, rotate, dup, delete, merge, extract, split, undo/redo | Done | Parallel multi-PDF import + `Ctrl+Z/Y/A`, `Delete`, `Esc` + pointer drag |
| Annotate / Optimize / Security / Batch / Tools | Annotations, compression, encryption/watermark, batch ops, QR/contact sheet | Done | Draggable/resizable annotations & transparent signature stamps, multi-PDF switcher (`useActivePdfSource`), Batch `max_concurrency`/`ocr_lang` & scanned-PDF OCR fallback, parallel `compress_pdf` & `batch_run`, `defaultBakwanFileName` |
| Legacy | `pdftools` (`egui`) | Removed | Replaced completely by `bakwan-tauri` + `frontend` |
