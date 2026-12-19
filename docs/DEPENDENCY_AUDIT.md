# Dependency Audit

## 1. Rust Core Dependencies (`crates/bakwan-core/Cargo.toml`)

| Crate | Version | Purpose |
| :--- | :--- | :--- |
| `image` | `0.25` (`jpeg`, `png`, `webp`, `tiff`) | Image decoding/encoding, pixel buffers |
| `imageproc` | `0.27` | Canny edges, contours, morphology, blur |
| `nalgebra` | `0.35` | Homography SVD & matrix math |
| `rayon` | `1.12` | Parallel warp, LUT enhancement, batch scan, JPEG PDF encoding |
| `fast_image_resize` | `5` | Runtime SIMD (AVX2/SSE4.1/NEON) image resizing |
| `lopdf` | `0.48` | Lossless PDF merge/split/rotate/assemble |
| `pdfium-render` | `0.9` | Primary PDF rendering & text extraction |
| `lru` | `0.19` | `ByteLruCache` (128 MB RAM budget) & 6-doc PDF handle LRU |
| `serde` | `1` (`derive`) | Typed IPC DTOs & state serialization |
| `thiserror` | `2` | Structured `CoreError` without raw path leaks |
| `zip` | `2` (`deflate`) | OOXML `.docx` & batch archive export |
| `sha2` | `0.10` | Hashing & integrity helpers |
| `rqrr` | `0.9` | QR/barcode detection |
| `windows` | `0.62` | Windows target only: in-memory WinRT `Windows.Media.Ocr.OcrEngine` |

## 2. Tauri Host Dependencies (`src-tauri/Cargo.toml`)

| Crate | Version | Purpose |
| :--- | :--- | :--- |
| `tauri`, `tauri-build`, `tauri-plugin-dialog` | `2` | Tauri 2 Windows WebView2 runtime + native open/save dialogs |
| `tokio` | `1` (`rt-multi-thread`, `sync`) | Async commands & `spawn_blocking` offloading |
| `rayon` | `1.12` | Parallel image import, batch scan chunks, cached export |
| `image`, `serde`, `serde_json`, `uuid`, `sha2` | `0.25` / `1` / `0.10` | Fast PNG encoding, IPC DTOs, temp file IDs, `ByteLruCache` (`pdf_png_cache` via `bakwan-core`) |

## 3. Frontend Dependencies (`frontend/package.json`)

| Package | Version | Purpose |
| :--- | :--- | :--- |
| `react`, `react-dom` | `^19.0.0` | Component UI |
| `@tauri-apps/api`, `@tauri-apps/plugin-dialog` | `^2.4.0` / `^2.2.0` | Typed IPC & native dialog calls |
| `lucide-react` | `^0.487.0` | Crisp vector icons |
| `vite`, `typescript`, `tailwindcss`, `vitest` | `^6.2.0` / `^5.8.2` / `^4.1.0` / `^3.0.9` | Build, strict typechecking, styling, component tests (dev) |
