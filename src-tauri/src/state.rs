use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::Mutex;
use std::sync::atomic::{AtomicU64, Ordering};

use bakwan_core::jobs::CancellationToken;
use bakwan_core::pdf::{ByteLruCache, DEFAULT_RENDER_CACHE_BYTES, PdfiumWorker};
use bakwan_core::state::AppState;
use image::codecs::jpeg::JpegEncoder;
use image::codecs::png::{CompressionType, FilterType, PngEncoder};
use image::{ColorType, DynamicImage, ImageEncoder, RgbaImage};

use crate::store::StoreManager;

pub const MAX_ACTIVE_WARPED_PAGES: usize = 2;

/// Memory-bounded cached buffers for a single imported scanner page.
/// Full-resolution source images stay on disk; full-resolution scanned outputs
/// spill to `scanned_cache_path` and are cleaned up on replace/remove/clear/exit.
pub struct ScannerBuffers {
    pub raw_proxy_bytes: Vec<u8>,
    pub warped_full: Option<DynamicImage>,
    pub warped_proxy_rgba: Option<(u32, u32, Vec<u8>)>,
    pub warped_proxy_bytes: Option<Vec<u8>>,
    pub scanned_cache_path: Option<PathBuf>,
    pub owned_source_path: Option<PathBuf>,
    pub preview_bytes: Option<Vec<u8>>,
    pub last_used_seq: u64,
}

impl ScannerBuffers {
    pub fn new_proxy(raw_proxy_bytes: Vec<u8>, owned_source_path: Option<PathBuf>) -> Self {
        Self {
            raw_proxy_bytes,
            warped_full: None,
            warped_proxy_rgba: None,
            warped_proxy_bytes: None,
            scanned_cache_path: None,
            owned_source_path,
            preview_bytes: None,
            last_used_seq: 0,
        }
    }

    pub fn clear_warped(&mut self) {
        self.warped_full = None;
        self.warped_proxy_rgba = None;
        self.warped_proxy_bytes = None;
    }

    pub fn set_scanned_cache_path(&mut self, next: Option<PathBuf>) {
        if let Some(prev) = self.scanned_cache_path.take()
            && next.as_ref() != Some(&prev)
        {
            let _ = std::fs::remove_file(prev);
        }
        self.scanned_cache_path = next;
    }
}

impl Drop for ScannerBuffers {
    fn drop(&mut self) {
        if let Some(path) = self.scanned_cache_path.take() {
            let _ = std::fs::remove_file(path);
        }
        if let Some(path) = self.owned_source_path.take() {
            let _ = std::fs::remove_file(path);
        }
    }
}

pub fn evict_inactive_warped(buffers: &mut HashMap<u64, ScannerBuffers>, max_keep: usize) {
    let mut active: Vec<(u64, u64)> = buffers
        .iter()
        .filter(|(_, buf)| {
            buf.warped_full.is_some()
                || buf.warped_proxy_rgba.is_some()
                || buf.warped_proxy_bytes.is_some()
        })
        .map(|(&id, buf)| (id, buf.last_used_seq))
        .collect();
    if active.len() <= max_keep {
        return;
    }
    active.sort_unstable_by_key(|a| std::cmp::Reverse(a.1));
    for (id, _) in active.into_iter().skip(max_keep) {
        if let Some(buf) = buffers.get_mut(&id) {
            buf.clear_warped();
        }
    }
}

pub struct BackendState {
    pub pdfium: PdfiumWorker,
    pub app: Mutex<AppState>,
    pub scanner_images: Mutex<HashMap<u64, ScannerBuffers>>,
    pub scanner_lru_seq: AtomicU64,
    pub pdf_png_cache: Mutex<ByteLruCache<(u64, usize, u32), Vec<u8>>>,
    pub render_cancels: Mutex<HashMap<String, CancellationToken>>,
    pub generated_pdf_sources: Mutex<HashMap<u64, PathBuf>>,
    pub jobs: Mutex<HashMap<String, CancellationToken>>,
    pub store: Mutex<StoreManager>,
    pub cache_dir: Mutex<Option<PathBuf>>,
    pub startup_files: Mutex<Vec<String>>,
}

impl BackendState {
    pub fn new() -> Self {
        let pdfium = PdfiumWorker::new(256);
        let pdfium_available = pdfium.is_available();
        let app = AppState {
            pdfium_available,
            ..Default::default()
        };
        Self {
            pdfium,
            app: Mutex::new(app),
            scanner_images: Mutex::new(HashMap::new()),
            scanner_lru_seq: AtomicU64::new(1),
            pdf_png_cache: Mutex::new(ByteLruCache::new(DEFAULT_RENDER_CACHE_BYTES)),
            render_cancels: Mutex::new(HashMap::new()),
            generated_pdf_sources: Mutex::new(HashMap::new()),
            jobs: Mutex::new(HashMap::new()),
            store: Mutex::new(StoreManager::default()),
            cache_dir: Mutex::new(None),
            startup_files: Mutex::new(Vec::new()),
        }
    }

    pub fn next_scanner_seq(&self) -> u64 {
        self.scanner_lru_seq.fetch_add(1, Ordering::Relaxed)
    }

    pub fn scanner_cache_dir(&self) -> PathBuf {
        let base = self
            .cache_dir
            .lock()
            .ok()
            .and_then(|d| d.clone())
            .map(|p| p.join("scanner_cache"))
            .unwrap_or_else(|| std::env::temp_dir().join("bakwan_scanner_cache"));
        let _ = std::fs::create_dir_all(&base);
        base
    }

    pub fn cleanup_scanner_cache(&self) {
        if let Ok(mut buffers) = self.scanner_images.lock() {
            buffers.clear();
        }
        let dir = self
            .cache_dir
            .lock()
            .ok()
            .and_then(|d| d.clone())
            .map(|p| p.join("scanner_cache"))
            .unwrap_or_else(|| std::env::temp_dir().join("bakwan_scanner_cache"));
        let _ = std::fs::remove_dir_all(dir);
    }

    pub fn current_render_token(&self, scope: &str) -> CancellationToken {
        let mut map = match self.render_cancels.lock() {
            Ok(m) => m,
            Err(_) => return CancellationToken::new(),
        };
        map.entry(scope.to_string())
            .or_insert_with(CancellationToken::new)
            .clone()
    }

    pub fn reset_render_token(&self, scope: &str) -> CancellationToken {
        let next = CancellationToken::new();
        if let Ok(mut map) = self.render_cancels.lock()
            && let Some(prev) = map.insert(scope.to_string(), next.clone())
        {
            prev.cancel();
        }
        next
    }
}

impl Default for BackendState {
    fn default() -> Self {
        Self::new()
    }
}

pub fn encode_rgba_png(img: &RgbaImage) -> Result<Vec<u8>, String> {
    let mut bytes = Vec::with_capacity((img.width() * img.height()) as usize);
    let encoder = PngEncoder::new_with_quality(&mut bytes, CompressionType::Fast, FilterType::NoFilter);
    encoder
        .write_image(img.as_raw(), img.width(), img.height(), ColorType::Rgba8.into())
        .map_err(|e| format!("PNG encode failed: {e}"))?;
    Ok(bytes)
}

pub fn encode_dynamic_jpeg(img: &DynamicImage, quality: u8) -> Result<Vec<u8>, String> {
    let rgb = img.to_rgb8();
    let (w, h) = rgb.dimensions();
    if w == 0 || h == 0 {
        return Err("image has zero dimension".to_string());
    }
    let mut bytes = Vec::with_capacity(((w as usize) * (h as usize)) / 4);
    let encoder = JpegEncoder::new_with_quality(&mut bytes, quality.clamp(1, 100));
    rgb.write_with_encoder(encoder)
        .map_err(|e| format!("JPEG encode failed: {e}"))?;
    Ok(bytes)
}

pub fn save_dynamic_jpeg(img: &DynamicImage, path: &Path, quality: u8) -> Result<(), String> {
    let bytes = encode_dynamic_jpeg(img, quality)?;
    std::fs::write(path, bytes).map_err(|e| format!("JPEG save failed: {e}"))
}

pub fn encode_dynamic_png(img: &DynamicImage) -> Result<Vec<u8>, String> {
    let mut bytes = Vec::with_capacity((img.width() * img.height()) as usize);
    let encoder = PngEncoder::new_with_quality(&mut bytes, CompressionType::Fast, FilterType::NoFilter);
    match img {
        DynamicImage::ImageLuma8(gray) => encoder
            .write_image(gray.as_raw(), gray.width(), gray.height(), ColorType::L8.into())
            .map_err(|e| format!("PNG encode failed: {e}"))?,
        DynamicImage::ImageRgb8(rgb) => encoder
            .write_image(rgb.as_raw(), rgb.width(), rgb.height(), ColorType::Rgb8.into())
            .map_err(|e| format!("PNG encode failed: {e}"))?,
        DynamicImage::ImageRgba8(rgba) => encoder
            .write_image(rgba.as_raw(), rgba.width(), rgba.height(), ColorType::Rgba8.into())
            .map_err(|e| format!("PNG encode failed: {e}"))?,
        _ => {
            let rgb = img.to_rgb8();
            encoder
                .write_image(rgb.as_raw(), rgb.width(), rgb.height(), ColorType::Rgb8.into())
                .map_err(|e| format!("PNG encode failed: {e}"))?;
        }
    }
    Ok(bytes)
}
