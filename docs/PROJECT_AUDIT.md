# BakwanPDF Project Audit

## 1. Current Repository Structure

Root workspace: `PDFTools` (Windows 11 x64, Rust edition `2024`).

| Path | Role | Notes |
| :--- | :--- | :--- |
| `Cargo.toml` | Virtual Cargo workspace | Members: `crates/bakwan-core`, `src-tauri` |
| `crates/bakwan-core/src/state.rs` | Domain models, scanner/toolkit state, undo stack | UI-agnostic |
| `crates/bakwan-core/src/pdf/` | `builder.rs`, `manipulator.rs`, `renderer.rs`, `range.rs`, `compress.rs`, `convert.rs`, `annotate.rs`, `page_ops.rs`, `security_ops.rs` | `lopdf` (`PdfSourceData::load_document`) + `pdfium-render` (`PdfiumWorker`, legacy `PdfThumbRenderer` removed) + `rayon` + `fast_image_resize` SIMD |
| `crates/bakwan-core/src/vision/` | `geometry.rs`, `enhance.rs`, `scanner_modes.rs`, `simd.rs` | `fast_image_resize` SIMD + `rayon` + LUTs + oriented Hough & paper-likelihood detection |
| `crates/bakwan-core/src/ocr.rs` | Digital PDF text extraction + `Windows.Media.Ocr.OcrEngine` + `tesseract` auto-detect | Offline-only, in-memory WinRT |
| `crates/bakwan-core/src/tools.rs` | QR scan, document classification, duplicate hash, contact sheet, PDF compare, booklet imposition | Pure Rust + `rqrr` + `sha2` |
| `crates/bakwan-core/src/jobs.rs` | Cooperative `CancellationToken` & progress models | Thread-safe |
| `src-tauri/src/` | Tauri 2 host, `BackendState`, `protocol.rs`, `security.rs`, `store.rs`, `commands/` | `bakwan://` custom protocol (with lazy warped RGBA regen), JPEG/PNG fast binary IPC, bounded `ScannerBuffers` (`MAX_ACTIVE_WARPED_PAGES = 2`, disk-spilled `scanned_cache_path`), `pdf_png_cache` |
| `src-tauri/build.rs` | Copies `libs/pdfium.dll` only when size differs | Prevents `os error 32` lock during dev |
| `frontend/src/` | React 19 + TS + Vite 6 + Tailwind 4 UI | 15 Vitest component tests, WebGL2 live scanner, virtualized PDF viewer |

## 2. Verification Snapshot

- `cargo clippy --workspace --all-targets -- -D warnings`: 0 warnings, 0 errors.
- `cargo test --workspace --quiet`: 71 passed (60 `bakwan-core` unit + 1 `perf_smoke` + 10 `bakwan-tauri` unit).
- Runtime smoke tests: `target\debug\bakwan-tauri.exe` and `target\release\bakwan-tauri.exe` both stayed alive 3s with zero crashes / zero `STATUS_STACK_OVERFLOW` (`0xc00000fd`), and exited cleanly.
- `npm --prefix frontend run typecheck`, `test`, `build`: TypeScript clean, 15/15 Vitest tests passed (0 `act()` warnings), Vite production bundle built (`dist/assets/index--pQoXnSu.js`, `439.24 kB`).
- `libs/pdfium.dll` (`8,073,216` bytes) is bundled and verified via `PdfiumWorker` tests.
- Round 1 hardening: `batch_run` `JobGuard` + `rename` prefix sanitization, `viewer_search_text` UTF-8 boundary fix, `scanner_import_bytes` size/ext guards, `bakwan://` CORS origin allowlist, `remove_dir_all` + startup temp sweep, `compress_pdf` checked FlateDecode sizes, `impose_booklet` unique temp filename + error cleanup, `build_pdf_from_jpegs` zero-dim/`NaN` guards, `warp_perspective` finite-corner/max-dim clamp, and frontend race/blob/webcam cleanup fixes.
- Round 2 hardening: `apply_header_footer` expanded-length X-offset, `ImStamp` collision-safe XObject names, `page_ops` non-finite/OOB guards, `range.rs` `saturating_add`, `security.rs` canonical target validation (preserving original path for Windows `\\?\` safety), `tools_contact_sheet` empty-valid-paths error, `workspace_find_duplicates` 5000-path cap, `PdfToolkitView` `resolveTargetSource()` + busy guards, `AnnotateView` pure state updates via `itemsRef` + `.catch`, `ScannerView` webcam `.catch` + `customMmRef`, plus expanded Rust edge tests and Vitest suite.
