use std::collections::{BinaryHeap, HashMap};
use std::hash::Hash;
use std::num::NonZeroUsize;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Condvar, Mutex, mpsc};

use image::{Rgba, RgbaImage};
use lru::LruCache;
use pdfium_render::prelude::*;
use serde::{Deserialize, Serialize};

use crate::error::CoreError;
use crate::jobs::CancellationToken;

pub const DEFAULT_RENDER_CACHE_BYTES: usize = 128 * 1024 * 1024;
const OPEN_DOC_CACHE_CAP: usize = 6;

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct PdfMetadata {
    pub page_count: usize,
    pub title: Option<String>,
    pub author: Option<String>,
    pub page_width_pt: f32,
    pub page_height_pt: f32,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub enum RenderPriority {
    Low = 1,
    Normal = 2,
    High = 3,
}

/// Byte-budgeted LRU cache that evicts oldest entries once `max_bytes` would be exceeded.
pub struct ByteLruCache<K: Eq + Hash, V> {
    inner: LruCache<K, (V, usize)>,
    current_bytes: usize,
    max_bytes: usize,
}

impl<K: Eq + Hash, V> ByteLruCache<K, V> {
    pub fn new(max_bytes: usize) -> Self {
        Self {
            inner: LruCache::unbounded(),
            current_bytes: 0,
            max_bytes: max_bytes.max(1024),
        }
    }

    pub fn get(&mut self, key: &K) -> Option<&V> {
        self.inner.get(key).map(|(val, _)| val)
    }

    pub fn put(&mut self, key: K, value: V, byte_size: usize) {
        if let Some((_, old_size)) = self.inner.pop(&key) {
            self.current_bytes = self.current_bytes.saturating_sub(old_size);
        }
        while !self.inner.is_empty() && self.current_bytes.saturating_add(byte_size) > self.max_bytes {
            if let Some((_, (_, evicted_size))) = self.inner.pop_lru() {
                self.current_bytes = self.current_bytes.saturating_sub(evicted_size);
            } else {
                break;
            }
        }
        self.current_bytes = self.current_bytes.saturating_add(byte_size);
        self.inner.put(key, (value, byte_size));
    }

    pub fn len(&self) -> usize {
        self.inner.len()
    }

    pub fn is_empty(&self) -> bool {
        self.inner.is_empty()
    }

    pub fn current_bytes(&self) -> usize {
        self.current_bytes
    }

    pub fn clear(&mut self) {
        self.inner.clear();
        self.current_bytes = 0;
    }

    pub fn remove_where<F: Fn(&K) -> bool>(&mut self, pred: F)
    where
        K: Clone,
    {
        let matching: Vec<K> = self
            .inner
            .iter()
            .filter(|(k, _)| pred(k))
            .map(|(k, _)| k.clone())
            .collect();
        for k in matching {
            if let Some((_, size)) = self.inner.pop(&k) {
                self.current_bytes = self.current_bytes.saturating_sub(size);
            }
        }
    }
}

fn try_bind_pdfium() -> Option<Pdfium> {
    let mut candidates: Vec<PathBuf> = Vec::new();
    if let Ok(exe) = std::env::current_exe()
        && let Some(dir) = exe.parent()
    {
        candidates.push(dir.join("pdfium.dll"));
        candidates.push(dir.join("libs").join("pdfium.dll"));
        candidates.push(dir.join("resources").join("pdfium.dll"));
        candidates.push(dir.join("_up_").join("libs").join("pdfium.dll"));
    }
    candidates.push(PathBuf::from("pdfium.dll"));
    candidates.push(PathBuf::from("libs/pdfium.dll"));
    candidates.push(PathBuf::from("../../libs/pdfium.dll"));

    for path in candidates {
        if path.exists()
            && let Ok(bindings) = Pdfium::bind_to_library(&path)
        {
            return Some(Pdfium::new(bindings));
        }
    }

    Pdfium::bind_to_system_library().ok().map(Pdfium::new)
}

fn make_placeholder(max_dim: u32) -> RgbaImage {
    let max_dim = max_dim.max(32);
    let h = max_dim;
    let w = ((max_dim as f32) * (595.28 / 841.89)).round().max(24.0) as u32;
    let mut img = RgbaImage::from_pixel(w, h, Rgba([30, 32, 40, 255]));
    let border = Rgba([64, 70, 88, 255]);
    let inner_accent = Rgba([44, 48, 60, 255]);

    for x in 0..w {
        for t in 0..2.min(h) {
            img.put_pixel(x, t, border);
            img.put_pixel(x, h - 1 - t, border);
        }
    }
    for y in 0..h {
        for t in 0..2.min(w) {
            img.put_pixel(t, y, border);
            img.put_pixel(w - 1 - t, y, border);
        }
    }

    let margin = (w / 6).max(4);
    let bar_h = (h / 24).max(2);
    for row in 0..3 {
        let y0 = (h / 5) + row * (bar_h * 3);
        let x1 = if row == 2 { w * 2 / 3 } else { w - margin };
        for y in y0..(y0 + bar_h).min(h - 3) {
            for x in margin..x1.min(w - 3) {
                img.put_pixel(x, y, inner_accent);
            }
        }
    }

    img
}

fn extract_text_from_doc(
    doc: &PdfDocument<'_>,
    page_idx: i32,
    page_index: usize,
) -> Result<String, CoreError> {
    let page = doc
        .pages()
        .get(page_idx)
        .map_err(|e| CoreError::Pdf(format!("Invalid page index {page_index}: {e}")))?;
    let text = page
        .text()
        .map_err(|e| CoreError::Pdf(format!("Failed to read PDF text layer: {e}")))?;
    Ok(text.all())
}

fn metadata_from_doc(doc: &PdfDocument<'_>) -> Result<PdfMetadata, CoreError> {
    let page_count = doc.pages().len() as usize;
    let (page_width_pt, page_height_pt) = doc
        .pages()
        .get(0)
        .map(|p| (p.width().value, p.height().value))
        .unwrap_or((595.28, 841.89));
    let meta = doc.metadata();
    let title = meta
        .get(PdfDocumentMetadataTagType::Title)
        .map(|t| t.value().trim().to_string())
        .filter(|s| !s.is_empty());
    let author = meta
        .get(PdfDocumentMetadataTagType::Author)
        .map(|t| t.value().trim().to_string())
        .filter(|s| !s.is_empty());
    Ok(PdfMetadata {
        page_count,
        title,
        author,
        page_width_pt,
        page_height_pt,
    })
}

fn render_page_from_doc(doc: &PdfDocument<'_>, page_index: usize, max_dim: u32) -> Option<RgbaImage> {
    let page_idx = i32::try_from(page_index).ok()?;
    let page = doc.pages().get(page_idx).ok()?;
    let config = PdfRenderConfig::new()
        .set_target_width(max_dim as i32)
        .set_maximum_height(max_dim as i32);
    let bitmap = page.render_with_config(&config).ok()?;
    Some(bitmap.as_image().ok()?.into_rgba8())
}

#[allow(clippy::too_many_arguments)]
fn render_tile_from_doc(
    doc: &PdfDocument<'_>,
    page_index: usize,
    full_width: u32,
    full_height: u32,
    tile_x: u32,
    tile_y: u32,
    tile_w: u32,
    tile_h: u32,
) -> Option<RgbaImage> {
    let page_idx = i32::try_from(page_index).ok()?;
    let page = doc.pages().get(page_idx).ok()?;
    let tile_w_i = i32::try_from(tile_w.clamp(1, 2048)).ok()?;
    let tile_h_i = i32::try_from(tile_h.clamp(1, 2048)).ok()?;
    let full_w_i = i32::try_from(full_width.clamp(16, 12000)).ok()?;
    let full_h_i = i32::try_from(full_height.clamp(16, 16000)).ok()?;
    let origin_x = -(i32::try_from(tile_x).ok()?);
    let origin_y = -(i32::try_from(tile_y).ok()?);

    let mut bitmap = PdfBitmap::empty(tile_w_i, tile_h_i, PdfBitmapFormat::BGRA).ok()?;
    let config = PdfRenderConfig::new()
        .set_target_size(full_w_i, full_h_i)
        .set_origin(origin_x, origin_y);
    page.render_into_bitmap_with_config(&mut bitmap, &config).ok()?;
    Some(bitmap.as_image().ok()?.into_rgba8())
}

fn get_or_open_doc<'a, 'c>(
    pdfium: &'a Pdfium,
    doc_cache: &'c mut LruCache<u64, (PathBuf, PdfDocument<'a>)>,
    source_id: u64,
    path: &Path,
) -> Option<&'c PdfDocument<'a>> {
    // Reopen if path changed under the same source_id (e.g. file replaced).
    let needs_load = match doc_cache.peek(&source_id) {
        Some((cached_path, _)) => cached_path != path,
        None => true,
    };
    if needs_load {
        let doc = pdfium.load_pdf_from_file(path, None).ok()?;
        doc_cache.put(source_id, (path.to_path_buf(), doc));
    }
    doc_cache.get(&source_id).map(|(_, doc)| doc)
}

enum PdfiumJob {
    IsAvailable(mpsc::Sender<bool>),
    RenderPage {
        source_id: u64,
        path: PathBuf,
        page_index: usize,
        max_dim: u32,
        cancel: Option<CancellationToken>,
        reply: mpsc::Sender<Option<RgbaImage>>,
    },
    RenderTile {
        source_id: u64,
        path: PathBuf,
        page_index: usize,
        full_width: u32,
        full_height: u32,
        tile_x: u32,
        tile_y: u32,
        tile_w: u32,
        tile_h: u32,
        cancel: Option<CancellationToken>,
        reply: mpsc::Sender<Option<RgbaImage>>,
    },
    ExtractText {
        path: PathBuf,
        page_index: usize,
        reply: mpsc::Sender<Result<String, CoreError>>,
    },
    GetMetadata {
        path: PathBuf,
        reply: mpsc::Sender<Result<PdfMetadata, CoreError>>,
    },
    EvictPath(PathBuf),
    ClearDocuments,
}

struct PrioritizedJob {
    priority: RenderPriority,
    seq: u64,
    job: PdfiumJob,
}

impl PartialEq for PrioritizedJob {
    fn eq(&self, other: &Self) -> bool {
        self.priority == other.priority && self.seq == other.seq
    }
}

impl Eq for PrioritizedJob {}

impl PartialOrd for PrioritizedJob {
    fn partial_cmp(&self, other: &Self) -> Option<std::cmp::Ordering> {
        Some(self.cmp(other))
    }
}

impl Ord for PrioritizedJob {
    fn cmp(&self, other: &Self) -> std::cmp::Ordering {
        self.priority
            .cmp(&other.priority)
            .then_with(|| self.seq.cmp(&other.seq))
    }
}

#[derive(Default)]
struct JobQueue {
    heap: BinaryHeap<PrioritizedJob>,
    next_seq: u64,
}

/// Thread-safe handle to a dedicated OS thread owning `Pdfium` and an open-document LRU cache.
#[derive(Clone)]
pub struct PdfiumWorker {
    queue: Arc<(Mutex<JobQueue>, Condvar)>,
}

impl PdfiumWorker {
    pub fn new(cache_capacity: usize) -> Self {
        let queue = Arc::new((Mutex::new(JobQueue::default()), Condvar::new()));
        let worker_queue = Arc::clone(&queue);

        std::thread::Builder::new()
            .name("bakwan-pdfium".to_string())
            .stack_size(8 * 1024 * 1024)
            .spawn(move || {
                let pdfium = try_bind_pdfium();
                let mut page_cache: ByteLruCache<(u64, PathBuf, usize, u32), RgbaImage> = ByteLruCache::new(
                    if cache_capacity <= 32 {
                        32 * 1024 * 1024
                    } else {
                        DEFAULT_RENDER_CACHE_BYTES
                    },
                );
                let mut doc_cache: LruCache<u64, (PathBuf, PdfDocument<'_>)> =
                    LruCache::new(NonZeroUsize::new(OPEN_DOC_CACHE_CAP).expect("non-zero doc cache"));
                let mut path_to_ids: HashMap<PathBuf, Vec<u64>> = HashMap::new();

                loop {
                    let item = {
                        let (lock, cv) = &*worker_queue;
                        let mut guard = match lock.lock() {
                            Ok(g) => g,
                            Err(_) => break,
                        };
                        while guard.heap.is_empty() {
                            guard = match cv.wait(guard) {
                                Ok(g) => g,
                                Err(_) => return,
                            };
                        }
                        guard.heap.pop()
                    };

                    let Some(PrioritizedJob { job, .. }) = item else {
                        continue;
                    };

                    match job {
                        PdfiumJob::IsAvailable(reply) => {
                            let _ = reply.send(pdfium.is_some());
                        }
                        PdfiumJob::RenderPage {
                            source_id,
                            path,
                            page_index,
                            max_dim,
                            cancel,
                            reply,
                        } => {
                            if cancel.as_ref().is_some_and(CancellationToken::is_cancelled) {
                                let _ = reply.send(None);
                                continue;
                            }
                            let max_dim = max_dim.max(16);
                            let key = (source_id, path.clone(), page_index, max_dim);
                            if let Some(cached) = page_cache.get(&key) {
                                let _ = reply.send(Some(cached.clone()));
                                continue;
                            }

                            let rendered = if let Some(ref pd) = pdfium {
                                if let Some(doc) = get_or_open_doc(pd, &mut doc_cache, source_id, &path) {
                                    path_to_ids.entry(path.clone()).or_default().push(source_id);
                                    render_page_from_doc(doc, page_index, max_dim)
                                } else {
                                    None
                                }
                            } else {
                                Some(make_placeholder(max_dim))
                            };

                            if let Some(ref img) = rendered {
                                page_cache.put(key, img.clone(), img.as_raw().len());
                            }
                            let _ = reply.send(rendered);
                        }
                        PdfiumJob::RenderTile {
                            source_id,
                            path,
                            page_index,
                            full_width,
                            full_height,
                            tile_x,
                            tile_y,
                            tile_w,
                            tile_h,
                            cancel,
                            reply,
                        } => {
                            if cancel.as_ref().is_some_and(CancellationToken::is_cancelled) {
                                let _ = reply.send(None);
                                continue;
                            }
                            let rendered = if let Some(ref pd) = pdfium {
                                if let Some(doc) = get_or_open_doc(pd, &mut doc_cache, source_id, &path) {
                                    path_to_ids.entry(path.clone()).or_default().push(source_id);
                                    render_tile_from_doc(
                                        doc,
                                        page_index,
                                        full_width,
                                        full_height,
                                        tile_x,
                                        tile_y,
                                        tile_w,
                                        tile_h,
                                    )
                                } else {
                                    None
                                }
                            } else {
                                Some(make_placeholder(tile_w.max(tile_h)))
                            };
                            let _ = reply.send(rendered);
                        }
                        PdfiumJob::ExtractText {
                            path,
                            page_index,
                            reply,
                        } => {
                            let res = match pdfium {
                                Some(ref pd) => {
                                    let page_idx = match i32::try_from(page_index) {
                                        Ok(v) => v,
                                        Err(_) => {
                                            let _ = reply.send(Err(CoreError::InvalidInput(
                                                "Page index out of range".to_string(),
                                            )));
                                            continue;
                                        }
                                    };
                                    let cached_id = doc_cache
                                        .iter()
                                        .find(|(_, (p, _))| p == &path)
                                        .map(|(id, _)| *id);
                                    if let Some(id) = cached_id
                                        && let Some((_, doc)) = doc_cache.get(&id)
                                    {
                                        extract_text_from_doc(doc, page_idx, page_index)
                                    } else {
                                        pd.load_pdf_from_file(&path, None)
                                            .map_err(|e| CoreError::Pdf(format!("Failed to open PDF: {e}")))
                                            .and_then(|doc| extract_text_from_doc(&doc, page_idx, page_index))
                                    }
                                }
                                None => Err(CoreError::PdfiumUnavailable),
                            };
                            let _ = reply.send(res);
                        }
                        PdfiumJob::GetMetadata { path, reply } => {
                            let res = match pdfium {
                                Some(ref pd) => {
                                    let cached_id = doc_cache
                                        .iter()
                                        .find(|(_, (p, _))| p == &path)
                                        .map(|(id, _)| *id);
                                    if let Some(id) = cached_id
                                        && let Some((_, doc)) = doc_cache.get(&id)
                                    {
                                        metadata_from_doc(doc)
                                    } else {
                                        pd.load_pdf_from_file(&path, None)
                                            .map_err(|e| CoreError::Pdf(format!("Failed to open PDF: {e}")))
                                            .and_then(|doc| metadata_from_doc(&doc))
                                    }
                                }
                                None => Err(CoreError::PdfiumUnavailable),
                            };
                            let _ = reply.send(res);
                        }
                        PdfiumJob::EvictPath(path) => {
                            if let Some(ids) = path_to_ids.remove(&path) {
                                for id in ids {
                                    doc_cache.pop(&id);
                                }
                            }
                            let matching: Vec<u64> = doc_cache
                                .iter()
                                .filter(|(_, (p, _))| p == &path)
                                .map(|(id, _)| *id)
                                .collect();
                            for id in matching {
                                doc_cache.pop(&id);
                            }
                            page_cache.remove_where(|(_, p, _, _)| p == &path);
                        }
                        PdfiumJob::ClearDocuments => {
                            doc_cache.clear();
                            path_to_ids.clear();
                            page_cache.clear();
                        }
                    }
                }
            })
            .expect("spawn bakwan-pdfium worker");

        Self { queue }
    }

    fn enqueue(&self, priority: RenderPriority, job: PdfiumJob) {
        let (lock, cv) = &*self.queue;
        if let Ok(mut guard) = lock.lock() {
            guard.next_seq = guard.next_seq.wrapping_add(1);
            let seq = guard.next_seq;
            guard.heap.push(PrioritizedJob { priority, seq, job });
            cv.notify_one();
        }
    }

    pub fn is_available(&self) -> bool {
        let (reply, rx) = mpsc::channel();
        self.enqueue(RenderPriority::High, PdfiumJob::IsAvailable(reply));
        rx.recv().unwrap_or(false)
    }

    pub fn render_page(
        &self,
        source_id: u64,
        path: PathBuf,
        page_index: usize,
        max_dim: u32,
    ) -> Option<RgbaImage> {
        self.render_page_with_priority(
            source_id,
            path,
            page_index,
            max_dim,
            RenderPriority::Normal,
            None,
        )
    }

    pub fn render_page_with_priority(
        &self,
        source_id: u64,
        path: PathBuf,
        page_index: usize,
        max_dim: u32,
        priority: RenderPriority,
        cancel: Option<CancellationToken>,
    ) -> Option<RgbaImage> {
        if cancel.as_ref().is_some_and(CancellationToken::is_cancelled) {
            return None;
        }
        let (reply, rx) = mpsc::channel();
        self.enqueue(
            priority,
            PdfiumJob::RenderPage {
                source_id,
                path,
                page_index,
                max_dim,
                cancel,
                reply,
            },
        );
        rx.recv().ok().flatten()
    }

    #[allow(clippy::too_many_arguments)]
    pub fn render_tile(
        &self,
        source_id: u64,
        path: PathBuf,
        page_index: usize,
        full_width: u32,
        full_height: u32,
        tile_x: u32,
        tile_y: u32,
        tile_w: u32,
        tile_h: u32,
        priority: RenderPriority,
        cancel: Option<CancellationToken>,
    ) -> Option<RgbaImage> {
        if cancel.as_ref().is_some_and(CancellationToken::is_cancelled) {
            return None;
        }
        let (reply, rx) = mpsc::channel();
        self.enqueue(
            priority,
            PdfiumJob::RenderTile {
                source_id,
                path,
                page_index,
                full_width,
                full_height,
                tile_x,
                tile_y,
                tile_w,
                tile_h,
                cancel,
                reply,
            },
        );
        rx.recv().ok().flatten()
    }

    pub fn extract_page_text(&self, path: PathBuf, page_index: usize) -> Result<String, CoreError> {
        let (reply, rx) = mpsc::channel();
        self.enqueue(
            RenderPriority::Normal,
            PdfiumJob::ExtractText {
                path,
                page_index,
                reply,
            },
        );
        rx.recv().map_err(|_| CoreError::PdfiumUnavailable)?
    }

    pub fn get_metadata(&self, path: PathBuf) -> Result<PdfMetadata, CoreError> {
        let (reply, rx) = mpsc::channel();
        self.enqueue(RenderPriority::High, PdfiumJob::GetMetadata { path, reply });
        rx.recv().map_err(|_| CoreError::PdfiumUnavailable)?
    }

    pub fn evict_path(&self, path: PathBuf) {
        self.enqueue(RenderPriority::High, PdfiumJob::EvictPath(path));
    }

    pub fn clear_documents(&self) {
        self.enqueue(RenderPriority::High, PdfiumJob::ClearDocuments);
    }
}

#[cfg(test)]
pub(crate) fn shared_test_pdfium() -> &'static PdfiumWorker {
    static WORKER: std::sync::OnceLock<PdfiumWorker> = std::sync::OnceLock::new();
    WORKER.get_or_init(|| PdfiumWorker::new(16))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::pdf::builder::build_pdf_from_images;
    use crate::state::{ExportConfig, PageSize};
    use image::{DynamicImage, Rgb, RgbImage};

    #[test]
    fn placeholder_renders_without_panicking() {
        let img = make_placeholder(128);
        assert_eq!(img.height(), 128);
        assert!(img.width() > 0);
    }

    #[test]
    fn byte_lru_evicts_oldest_entries_beyond_budget() {
        let mut cache: ByteLruCache<u32, Vec<u8>> = ByteLruCache::new(1024);
        cache.put(1, vec![1u8; 400], 400);
        cache.put(2, vec![2u8; 400], 400);
        assert_eq!(cache.len(), 2);
        assert_eq!(cache.current_bytes(), 800);

        // Touch key 1 so key 2 becomes LRU
        assert!(cache.get(&1).is_some());
        cache.put(3, vec![3u8; 400], 400);

        assert!(cache.current_bytes() <= 1024);
        assert!(cache.get(&1).is_some());
        assert!(cache.get(&2).is_none());
        assert!(cache.get(&3).is_some());
    }

    #[test]
    fn cancelled_render_returns_none_immediately() {
        let worker = shared_test_pdfium();
        let token = CancellationToken::new();
        token.cancel();
        let res = worker.render_page_with_priority(
            999,
            PathBuf::from("nonexistent.pdf"),
            0,
            200,
            RenderPriority::Low,
            Some(token),
        );
        assert!(res.is_none());
    }

    #[test]
    fn pdfium_binds_and_renders_real_pdf_and_tile() {
        let manifest_dll = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../libs/pdfium.dll");
        if !manifest_dll.exists() {
            return;
        }
        let worker = shared_test_pdfium();
        assert!(
            worker.is_available(),
            "pdfium.dll exists at {} but failed to bind",
            manifest_dll.display()
        );

        let img = DynamicImage::ImageRgb8(RgbImage::from_pixel(100, 140, Rgb([220, 40, 40])));
        let cfg = ExportConfig {
            page_size: PageSize::A4,
            jpeg_quality: 85,
        };
        let bytes = build_pdf_from_images(&[img], &cfg).expect("build pdf");
        let tmp = std::env::temp_dir().join("pdftools_pdfium_render_test.pdf");
        std::fs::write(&tmp, &bytes).expect("write temp pdf");

        let rendered = worker
            .render_page(42, tmp.clone(), 0, 160)
            .expect("pdfium should render page 0");
        assert!(rendered.width() > 0 && rendered.height() > 0);
        let has_red_pixel = rendered
            .pixels()
            .any(|p| p[0] > 180 && p[1] < 90 && p[2] < 90);
        assert!(has_red_pixel, "expected red PDF content, got placeholder or blank");

        let tile = worker
            .render_tile(42, tmp.clone(), 0, 400, 560, 100, 100, 200, 200, RenderPriority::High, None)
            .expect("pdfium should render tile");
        assert_eq!(tile.width(), 200);
        assert_eq!(tile.height(), 200);
        assert!(
            tile.pixels().any(|p| p[0] > 180 && p[1] < 90 && p[2] < 90),
            "expected red PDF content in tile"
        );

        let cached = worker.render_page(42, tmp.clone(), 0, 160);
        assert!(cached.is_some());

        let meta = worker.get_metadata(tmp.clone()).expect("metadata");
        assert_eq!(meta.page_count, 1);
        assert!(meta.page_width_pt > 0.0 && meta.page_height_pt > 0.0);
        let text = worker.extract_page_text(tmp.clone(), 0).expect("extract text");
        assert!(text.trim().is_empty(), "image-only PDF should have empty text layer");

        worker.evict_path(tmp.clone());
        let _ = std::fs::remove_file(&tmp);
    }
}
