# Security & Privacy Review

## 1. Offline-First & Privacy Guarantees
- **Zero telemetry / zero cloud calls**: Verified by full codebase audit—no analytics/telemetry SDKs, no remote endpoints, and no outbound network requests in Rust or frontend code. All PDF rendering (`pdfium-render`), PDF assembly/splitting/compression (`lopdf`), computer vision (`bakwan-core::vision`), and OCR (`pdfium` text layer + built-in `Windows.Media.Ocr.OcrEngine` + optional local `tesseract` CLI) execute 100% locally.
- **No document content logging**: Errors returned from `CoreError::public_message()` avoid dumping document contents or raw OS paths.

## 2. Tauri 2 Least-Privilege Capabilities & CSP
- `src-tauri/capabilities/default.json` grants least-privilege `core:default`, `dialog:allow-open`, and `dialog:allow-save` without `fs:*` or `shell:*` wildcards.
- `src-tauri/tauri.conf.json` enforces CSP: `default-src 'self'; img-src 'self' data: blob: http://bakwan.localhost bakwan:; connect-src 'self' ipc: http://ipc.localhost http://bakwan.localhost bakwan:; style-src 'self' 'unsafe-inline'; script-src 'self'`.
- `additionalBrowserArgs` enables only local WebView2 GPU rasterization flags (`--enable-gpu-rasterization --enable-oop-rasterization --enable-zero-copy --ignore-gpu-blocklist --enable-accelerated-2d-canvas`).

## 3. Input & Path Validation (`src-tauri/src/security.rs`)
- Rejects empty paths, null bytes (`\0`), and `..` parent-directory traversal components.
- Enforces extension allowlists (`pdf` for Toolkit/Security/Optimize, `jpg`/`jpeg`/`png`/`webp` for Scanner) and a 250 MB input file cap (`MAX_INPUT_FILE_BYTES`).
- Validates OCR language parameter (`[a-zA-Z0-9+_-]`) before invoking `tesseract` CLI, preventing argument injection.
- Built-in Windows OCR runs directly in memory via WinRT `Windows::Media::Ocr::OcrEngine` (`windows 0.62`) with zero PowerShell spawn and zero temp PNG disk I/O.

## 4. Temporary File Lifecycle
- Temporary Tesseract CLI OCR PNGs (`bakwan_ocr_<pid>_<nanos>.png`, `bakwan_ocr_tsv_<pid>_<nanos>.png`) and split source PDFs (`bakwan_split_src_<pid>.pdf`) are deleted immediately after processing; built-in WinRT Windows OCR runs purely in memory without temp files.
- Temporary PDFs created by `scanner_send_to_toolkit` are tracked in `BackendState::generated_pdf_sources` and cleaned up on `WindowEvent::Destroyed`.
- Scanner disk-cache files (`scanned_cache_path` JPEG Q92 outputs and `owned_source_path` temp sources from webcam capture, book split, and ID card merge) reside inside `BackendState::scanner_cache_dir()` (`app_cache_dir/scanner_cache` or `temp_dir/bakwan_scanner_cache`). `ScannerBuffers::drop` and `set_scanned_cache_path` delete files immediately on overwrite, page removal, or scanner clear, and `BackendState::cleanup_scanner_cache()` sweeps remaining files and removes the empty cache directory on `WindowEvent::Destroyed`.
