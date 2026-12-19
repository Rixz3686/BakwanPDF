# Migration Plan & Feature Status

## Migration Phases (All Completed)

1. **Stage 1 — Audit & Architecture**: Completed (`PROJECT_AUDIT.md`, `PDFIUM_AUDIT.md`, `DEPENDENCY_AUDIT.md`, `TECHNICAL_DEBT.md`, `ARCHITECTURE.md`, `TECHNICAL_DECISIONS.md`).
2. **Stage 2 — Decouple Rust Core**: Moved `state`, `pdf`, `vision` into `crates/bakwan-core`; added `error`, `jobs`, `ocr`, `PdfiumWorker`, `scanner_modes`, and `simd`.
3. **Stage 3 — Tauri 2 Foundation**: Scaffolded `src-tauri`, bundled `libs/pdfium.dll`, generated icons from `frontend/public/bakwan_mascot.png`, implemented least-privilege capabilities, security validation, and binary IPC.
4. **Stage 4 & 5 — Frontend & Feature Migration**: Built React 19 + TS + Vite 6 + Tailwind 4 UI (`1366x860` windowed default), migrated Scanner (HVS A4 edge-to-edge, Batch Scan + progress, Checkbox Export, Multi Preview + Pointer-Drag Reorder), PDF Toolkit, Viewer, Annotate, Optimize, Security, Batch, Tools, and OCR.
5. **Stage 6 — Testing, Optimization & Hardware Acceleration**: Applied `fast_image_resize` SIMD, full multi-threaded `rayon` pipelines (`vision`, `compress`, `convert`, `batch`, `ocr`, `toolkit_import_pdfs`), LUTs, `raw_full`/`warped_full`/`scanned_full` reuse, fast PNG IPC + `pdf_png_cache`, native Windows OCR fallback + Tesseract auto-detect, WebView2 OOP GPU flags, and full `clippy`/unit/Vitest/`perf_smoke` verification.

## Feature Classification

| Feature | Legacy Status | Current Tauri 2 Status |
| :--- | :--- | :--- |
| PDF Import, Merge, Split, Extract, Rotate, Duplicate, Delete | Implemented (`lopdf`) | Migrated & verified via `bakwan-core` + parallel import |
| PDF Thumbnail & Page Rendering | Implemented (`pdfium-render`) | Migrated via `PdfiumWorker` + `pdf_png_cache` + fast PNG IPC |
| Undo / Redo Stack | Implemented (`UndoStack`) | Migrated + `Ctrl+Z`/`Ctrl+Y` |
| Document Scanner (4-corner detect, warp, deskew, HVS A4) | Implemented (`vision/geometry.rs`) | Migrated + SIMD/Rayon + normalized SVG overlay + Batch Scan + Multi Preview |
| Image Enhancement (Original, Magic Color, Gray, B&W + sliders) | Implemented (`vision/enhance.rs`) | Migrated + SIMD/Rayon/LUTs + `warped_full` instant slider cache |
| PDF Text Extraction & OCR | Missing | PDFium text layer + built-in `Windows OCR` + `Tesseract` auto-detect |
| Drag-and-Drop & Native Dialogs | Implemented (`eframe`/`rfd`) | Tauri 2 `onDragDropEvent`, Pointer-Drag Reorder, `plugin-dialog` |
