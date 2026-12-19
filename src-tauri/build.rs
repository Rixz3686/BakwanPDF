use std::ffi::OsStr;
use std::path::PathBuf;

fn main() {
    let manifest_dir = std::env::var("CARGO_MANIFEST_DIR")
        .map(PathBuf::from)
        .unwrap_or_else(|_| PathBuf::from("."));
    let src = manifest_dir
        .parent()
        .map(|root| root.join("libs").join("pdfium.dll"))
        .unwrap_or_else(|| PathBuf::from("../libs/pdfium.dll"));
    println!("cargo:rerun-if-changed={}", src.display());
    if src.exists()
        && let Ok(out_dir) = std::env::var("OUT_DIR")
    {
        let out_path = PathBuf::from(out_dir);
        if let Some(target_dir) = out_path
            .ancestors()
            .find(|p| p.file_name() == Some(OsStr::new("build")))
            .and_then(|p| p.parent())
        {
            let dst = target_dir.join("pdfium.dll");
            let same_size = std::fs::metadata(&src)
                .ok()
                .zip(std::fs::metadata(&dst).ok())
                .is_some_and(|(s, d)| s.len() == d.len());
            if !same_size
                && let Err(err) = std::fs::copy(&src, &dst)
            {
                println!("cargo:warning=Failed to copy pdfium.dll: {err}");
            }
        }
    }

    if std::env::var("CARGO_CFG_TARGET_OS").as_deref() == Ok("windows") {
        if std::env::var("CARGO_CFG_TARGET_ENV").as_deref() == Ok("msvc") {
            println!("cargo:rustc-link-arg=/STACK:16777216");
        } else {
            println!("cargo:rustc-link-arg=-Wl,--stack,16777216");
        }
    }

    tauri_build::build();
}
