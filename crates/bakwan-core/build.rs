use std::ffi::OsStr;
use std::path::PathBuf;

fn main() {
    let manifest_dir = std::env::var("CARGO_MANIFEST_DIR")
        .map(PathBuf::from)
        .unwrap_or_else(|_| PathBuf::from("."));
    let src = manifest_dir
        .parent()
        .and_then(|p| p.parent())
        .map(|root| root.join("libs").join("pdfium.dll"))
        .unwrap_or_else(|| PathBuf::from("libs/pdfium.dll"));
    println!("cargo:rerun-if-changed={}", src.display());
    if !src.exists() {
        return;
    }
    if let Ok(out_dir) = std::env::var("OUT_DIR") {
        let out_path = PathBuf::from(out_dir);
        if let Some(target_dir) = out_path
            .ancestors()
            .find(|p| p.file_name() == Some(OsStr::new("build")))
            .and_then(|p| p.parent())
            && let Err(err) = std::fs::copy(&src, target_dir.join("pdfium.dll"))
        {
            println!("cargo:warning=Failed to copy pdfium.dll: {err}");
        }
    }
}
