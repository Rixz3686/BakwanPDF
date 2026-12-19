use std::path::{Component, Path, PathBuf};

use bakwan_core::error::CoreError;

pub const MAX_INPUT_FILE_BYTES: u64 = 250 * 1024 * 1024;

fn check_basic_path(raw: &str) -> Result<PathBuf, CoreError> {
    let trimmed = raw.trim();
    if trimmed.is_empty() || trimmed.contains('\0') {
        return Err(CoreError::InvalidPath("Path kosong atau tidak valid".to_string()));
    }
    let path = PathBuf::from(trimmed);
    for comp in path.components() {
        if matches!(comp, Component::ParentDir) {
            return Err(CoreError::InvalidPath(
                "Path traversal ('..') tidak diizinkan".to_string(),
            ));
        }
    }
    Ok(path)
}

fn check_extension(path: &Path, allowed_exts: &[&str]) -> Result<(), CoreError> {
    let ext = path
        .extension()
        .and_then(|e| e.to_str())
        .map(str::to_ascii_lowercase)
        .unwrap_or_default();
    if !allowed_exts.iter().any(|allowed| *allowed == ext) {
        return Err(CoreError::InvalidPath(format!(
            "Ekstensi file '.{ext}' tidak didukung"
        )));
    }
    Ok(())
}

pub fn validate_input_file(
    raw: &str,
    allowed_exts: &[&str],
    max_bytes: u64,
) -> Result<PathBuf, CoreError> {
    let path = check_basic_path(raw)?;
    check_extension(&path, allowed_exts)?;
    let canonical = std::fs::canonicalize(&path)
        .map_err(|_| CoreError::InvalidPath("File tidak ditemukan".to_string()))?;
    let meta = std::fs::metadata(&canonical)
        .map_err(|_| CoreError::InvalidPath("File tidak ditemukan".to_string()))?;
    if !meta.is_file() {
        return Err(CoreError::InvalidPath("Target bukan file reguler".to_string()));
    }
    if meta.len() > max_bytes {
        return Err(CoreError::InvalidInput(format!(
            "Ukuran file melebihi batas {} MB",
            max_bytes / (1024 * 1024)
        )));
    }
    Ok(path)
}

pub fn validate_output_path(raw: &str, allowed_exts: &[&str]) -> Result<PathBuf, CoreError> {
    let path = check_basic_path(raw)?;
    check_extension(&path, allowed_exts)?;
    let Some(parent) = path.parent() else {
        return Err(CoreError::InvalidPath("Folder tujuan tidak valid".to_string()));
    };
    if !parent.as_os_str().is_empty() && !parent.is_dir() {
        return Err(CoreError::InvalidPath("Folder tujuan tidak ditemukan".to_string()));
    }
    Ok(path)
}

pub fn validate_output_dir(raw: &str) -> Result<PathBuf, CoreError> {
    let path = check_basic_path(raw)?;
    if !path.is_dir() {
        return Err(CoreError::InvalidPath("Folder output tidak ditemukan".to_string()));
    }
    Ok(path)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn rejects_parent_traversal_and_null_bytes() {
        assert!(validate_input_file("../secret.pdf", &["pdf"], MAX_INPUT_FILE_BYTES).is_err());
        assert!(validate_input_file("doc\0.pdf", &["pdf"], MAX_INPUT_FILE_BYTES).is_err());
        assert!(validate_output_path("out/../bad.pdf", &["pdf"]).is_err());
    }

    #[test]
    fn validate_input_file_edge_cases() {
        let ok = |s: &str| validate_input_file(s, &["pdf"], MAX_INPUT_FILE_BYTES);
        assert!(ok("").is_err());
        assert!(ok("   ").is_err());
        assert!(ok("a/../b.pdf").is_err());
        let dir = std::env::temp_dir().join("bakwan_sec_test");
        std::fs::create_dir_all(&dir).unwrap();
        let txt = dir.join("x.txt");
        std::fs::write(&txt, b"x").unwrap();
        assert!(ok(txt.to_str().unwrap()).is_err());
        assert!(ok(dir.join("missing.pdf").to_str().unwrap()).is_err());
        let dir_pdf = dir.join("folder.pdf");
        std::fs::create_dir_all(&dir_pdf).unwrap();
        assert!(ok(dir_pdf.to_str().unwrap()).is_err());
        let good = dir.join("good.pdf");
        std::fs::write(&good, b"%PDF-1.4").unwrap();
        assert_eq!(ok(good.to_str().unwrap()).unwrap(), good);
        assert!(validate_input_file(good.to_str().unwrap(), &["pdf"], 2).is_err());
        let _ = std::fs::remove_dir_all(&dir);
    }
}
