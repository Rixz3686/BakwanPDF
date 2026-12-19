<p align="center">
  <img src="src-tauri/icons/128x128@2x.png" alt="BakwanPDF" width="128" />
</p>

<h1 align="center">BakwanPDF</h1>

BakwanPDF adalah aplikasi desktop Windows 10/11 x64 all-in-one untuk **PDF Toolkit** dan **Document Scanner** yang dibangun dengan **Rust + Tauri 2 + React 19 + TypeScript + Vite + PDFium**.

Seluruh pemrosesan berjalan **100% Local-First & No Telemetry**: manipulasi PDF, computer vision, dan OCR dieksekusi sepenuhnya secara offline di perangkat pengguna tanpa pelacakan maupun panggilan jaringan eksternal. Aplikasi memanfaatkan akselerasi lokal berupa CPU SIMD (`fast_image_resize`), multi-threading (`rayon`), live preview WebGL2, dan GPU rasterization WebView2.

## Fitur Utama

### 1. Workspace
- Ringkasan dokumen aktif dan riwayat file terbaru.
- Akses cepat (quick actions) ke berbagai modul utama.
- Format penamaan file ekspor/simpan default: `BakwanPDF_YYYY-MM-DD_HH-MM-SS.<ext>`.

### 2. PDF Viewer
- Mode tampilan **Single Page**, **Two Page**, dan **Continuous Scroll** tervirtualisasi.
- Progressive dual-layer rendering (preview cepat -> HiDPI) dan viewport tiling pada zoom > 150%.
- Pencarian teks, panel salin teks, inspeksi metadata PDF, dan cetak.
- Multi-PDF source switcher ketika lebih dari satu dokumen dimuat.

### 3. Document Scanner
- Impor gambar (`JPG`, `JPEG`, `PNG`, `WEBP`) atau tangkapan kamera.
- Deteksi 4 sudut dokumen otomatis (color-aware paper likelihood + oriented Hough) dan koreksi sudut manual.
- Rotasi halaman, mode **Buku** (split 2 halaman), dan mode **ID Card** (gabung depan-belakang).
- Enhancement gambar (**Original**, **Magic Color**, **Grayscale**, **B&W**) dengan live preview WebGL2 real-time.
- Preset kanvas **HVS A4** edge-to-edge.
- **Batch Scan** dengan opsi pilihan (semua, belum di-scan, atau pilih manual) dan indikator progres langsung.
- **Multi Preview** dengan filter halaman hasil scan dan pointer-drag reorder.
- Ekspor PDF/PNG/JPEG sinkron checkbox atau kirim langsung ke PDF Toolkit.

### 4. PDF Toolkit
- Impor multi-PDF secara paralel dengan grid thumbnail dan indikator seleksi.
- Reorder halaman via pointer-drag atau tombol posisi.
- Rotasi, duplikat, hapus, tambah halaman kosong, ganti halaman, crop margin, dan resize halaman.
- Merge, extract, split (per N halaman, custom range, atau explode), dan edit metadata.
- Dukungan **Undo/Redo** (`Ctrl+Z`/`Ctrl+Y`), pilih semua (`Ctrl+A`), dan hapus (`Delete`).

### 5. OCR Offline
- Ekstraksi teks native PDF melalui PDFium.
- OCR otomatis untuk gambar dan PDF hasil scan menggunakan **Windows OCR** (WinRT in-memory) atau **Tesseract** lokal (auto-detect).
- Mode single page dan batch OCR dengan pemilihan bahasa (`ocrLang`).
- Ekspor hasil ke teks, `.docx`, atau Searchable PDF.

### 6. Anotasi & Markup
- Tool highlight, underline, strikethrough, teks, bentuk (persegi, lingkaran, garis, panah), freehand, sticky note, dan redaction box.
- Stempel gambar dan tanda tangan kanvas transparan yang dapat digeser (drag) dan diubah ukurannya (resize).
- Penambahan watermark, nomor halaman, serta header/footer.

### 7. Kompres & Ekspor
- Kompresi PDF dengan preset **Low**, **Medium**, **High**, dan **Custom**.
- Konversi PDF ke gambar (`PNG`/`JPEG`), `TXT`, `HTML`, dan `DOCX`.

### 8. Keamanan & Privasi
- Enkripsi dan dekripsi PDF dengan kata sandi.
- Inspeksi status keamanan dokumen.
- Penghapusan metadata sensitif dan redaksi konten secara permanen.

### 9. Batch Processing
- Pemrosesan massal multi-file untuk kompresi, watermark, OCR, konversi gambar, dan enhance.
- Pengaturan batas concurrency (`max_concurrency`) serta dukungan pembatalan proses.

### 10. Alat Lain
- Pemindai QR/Barcode.
- Klasifikasi dokumen dan deteksi file duplikat berbasis SHA-256.
- Pembuatan contact sheet, perbandingan visual 2 PDF, dan booklet imposition.

### 11. Pengaturan
- Tema **Dark** / **Light** dan bahasa antarmuka **Indonesia (ID)** / **English (EN)**.
- Konfigurasi bahasa default OCR, batas concurrency batch, dan preset kompresi default.

## Struktur Workspace

- `crates/bakwan-core/` — Core domain Rust (`vision`, `pdf`, `ocr`, `tools`, `state`, `jobs`, `error`)
- `src-tauri/` — Backend Tauri 2, validasi keamanan path, `bakwan://` custom protocol, IPC commands, bundling `libs/pdfium.dll`
- `frontend/` — UI React 19 + TypeScript + Vite 6 + Tailwind CSS 4
- `libs/pdfium.dll` — Binary PDFium native x64
- `docs/` — Dokumentasi arsitektur, audit, keamanan, performa, dan keputusan teknis

## Menjalankan, Build & Verifikasi

```powershell
# Development (Vite HMR + Tauri window)
.\frontend\node_modules\.bin\tauri.cmd dev

# Build release executable (target/release/bakwan-tauri.exe + pdfium.dll)
.\frontend\node_modules\.bin\tauri.cmd build --no-bundle

# Jalankan binary release langsung
cargo run --release

# Verifikasi Rust & Frontend
cargo clippy --workspace --all-targets -- -D warnings
cargo test --workspace --quiet
npm --prefix frontend run typecheck
npm --prefix frontend run test
npm --prefix frontend run build
```
