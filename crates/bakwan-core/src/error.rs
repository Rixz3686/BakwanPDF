use thiserror::Error;

/// Structured domain error for BakwanPDF core operations.
#[derive(Debug, Error)]
pub enum CoreError {
    #[error("I/O error: {0}")]
    Io(#[from] std::io::Error),

    #[error("Invalid file path: {0}")]
    InvalidPath(String),

    #[error("Invalid input: {0}")]
    InvalidInput(String),

    #[error("PDF error: {0}")]
    Pdf(String),

    #[error("Image error: {0}")]
    Image(String),

    #[error("PDFium runtime unavailable")]
    PdfiumUnavailable,

    #[error("OCR engine unavailable: {0}")]
    OcrUnavailable(String),

    #[error("Operation cancelled")]
    Cancelled,
}

impl CoreError {
    /// Returns a sanitized user-safe message without leaking raw internal paths.
    pub fn public_message(&self) -> String {
        match self {
            Self::Io(err) => format!("File system operation failed ({})", err.kind()),
            Self::InvalidPath(msg)
            | Self::InvalidInput(msg)
            | Self::Pdf(msg)
            | Self::Image(msg)
            | Self::OcrUnavailable(msg) => msg.clone(),
            Self::PdfiumUnavailable => "PDFium engine is not available".to_string(),
            Self::Cancelled => "Operation cancelled by user".to_string(),
        }
    }
}
