# PDFium Integration Audit

## 1. Binding & Native Library Setup

- **Crate**: `pdfium-render = "0.9"`
- **Native Binary**: `libs/pdfium.dll` (8,073,216 bytes, Windows x64 `bblanchon/pdfium-binaries`).
- **Build Copy (`src-tauri/build.rs`)**: Resolves the `build` ancestor directory of `OUT_DIR`, targets `target/<profile>/pdfium.dll`, and copies `libs/pdfium.dll` only when missing or when file size differs (avoids `os error 32` file locks when `BakwanPDF` is running during dev).
- **Runtime Resolution (`crates/bakwan-core/src/pdf/renderer.rs`)**: `try_bind_pdfium()` checks `<exe_dir>/pdfium.dll`, `<exe_dir>/libs/pdfium.dll`, `<exe_dir>/resources/pdfium.dll`, `<exe_dir>/_up_/libs/pdfium.dll`, `pdfium.dll`, `libs/pdfium.dll`, `../../libs/pdfium.dll`, then falls back to `Pdfium::bind_to_system_library()`.
- **Bundling (`src-tauri/tauri.conf.json`)**: Includes `"../libs/pdfium.dll": "pdfium.dll"` under `bundle.resources`.

## 2. Lifecycle, Memory & Thread Safety

- **FFI Affinity**: `PdfiumWorker` pins the `Pdfium` handle to one dedicated OS worker thread accessed via `std::sync::mpsc` request channels so non-`Sync` FFI handles never cross threads.
- **Dual Cache Architecture & Priority Queue**:
  1. `PdfiumWorker` maintains a 6-document open-handle `LruCache<u64, (PathBuf, PdfDocument)>`, a `BinaryHeap` priority queue (`High`/`Normal`/`Low`) with `CancellationToken` abort, `render_tile` viewport clipping, and a 128 MB `ByteLruCache` for rendered `RgbaImage` pages keyed by `(u64, PathBuf, usize, u32)` with `ByteLruCache::remove_where` eviction on `EvictPath` and `ClearDocuments`.
  2. `BackendState::pdf_png_cache` (`src-tauri/src/state.rs`) caches fast-encoded PNG bytes in a 128 MB `ByteLruCache<(u64, usize, u32), Vec<u8>>` so repeated `bakwan://` protocol and IPC requests skip PNG re-encoding.
- **Text Extraction & Metadata**: `PdfiumWorker` exposes `extract_text` and `get_metadata` for offline PDF text layer search and OCR fallback.
- **Graceful Fallback**: If `pdfium.dll` is unavailable, `make_placeholder(max_dim)` renders a non-panicking placeholder image.
