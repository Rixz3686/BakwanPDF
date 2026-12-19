pub mod annotate;
pub mod builder;
pub mod compress;
pub mod convert;
pub mod manipulator;
pub mod page_ops;
pub mod range;
pub mod renderer;
pub mod security_ops;

use std::path::PathBuf;

#[derive(Debug, Clone)]
pub enum PdfSourceData {
    Path(PathBuf),
    Bytes(Vec<u8>),
    Document(Box<lopdf::Document>),
}

impl PdfSourceData {
    pub(crate) fn load_document(&self) -> Result<lopdf::Document, String> {
        match self {
            Self::Path(path) => lopdf::Document::load(path)
                .map_err(|e| format!("failed to load {}: {e}", path.display())),
            Self::Bytes(bytes) => lopdf::Document::load_mem(bytes)
                .map_err(|e| format!("failed to load PDF bytes: {e}")),
            Self::Document(doc) => Ok((**doc).clone()),
        }
    }
}

pub use annotate::{
    apply_annotations, apply_header_footer, apply_page_numbers, apply_watermark, AnnotationItem,
    HeaderFooterConfig, PageNumberConfig, PageNumberPosition, WatermarkConfig,
};
pub use builder::{build_pdf_from_images, build_pdf_from_jpegs, image_to_single_page_pdf};
pub use compress::{compress_pdf, CompressOptions, CompressPreset, CompressReport};
pub use convert::{
    export_pdf_to_docx, export_pdf_to_html, export_pdf_to_images, export_pdf_to_text,
    export_text_to_docx, ImageExportFormat,
};
pub use manipulator::{
    explode_pages, export_assembled_pdf, load_pdf_page_count, split_by_ranges, split_every_n,
};
pub use page_ops::{add_blank_page, crop_pages, replace_page, resize_pages, update_pdf_metadata};
pub use range::{format_page_ranges, parse_page_ranges};
pub use renderer::{
    ByteLruCache, PdfMetadata, PdfiumWorker, RenderPriority, DEFAULT_RENDER_CACHE_BYTES,
};
pub use security_ops::{
    decrypt_pdf, encrypt_pdf, inspect_security, redact_pdf, remove_metadata, PdfSecurityInfo,
    RedactionRect,
};
