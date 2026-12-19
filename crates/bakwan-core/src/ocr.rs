use std::path::PathBuf;
use std::process::Command;
use std::sync::OnceLock;
use std::time::{SystemTime, UNIX_EPOCH};

use image::DynamicImage;
use serde::{Deserialize, Serialize};

use crate::error::CoreError;

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct OcrEngineStatus {
    pub pdfium_text_available: bool,
    pub tesseract_available: bool,
    pub windows_ocr_available: bool,
    pub tesseract_version: Option<String>,
    pub available_languages: Vec<String>,
}

fn configure_no_window(cmd: &mut Command) {
    #[cfg(target_os = "windows")]
    {
        use std::os::windows::process::CommandExt;
        const CREATE_NO_WINDOW: u32 = 0x0800_0000;
        cmd.creation_flags(CREATE_NO_WINDOW);
    }
    #[cfg(not(target_os = "windows"))]
    let _ = cmd;
}

fn resolve_tesseract_bin() -> Option<PathBuf> {
    let mut probe = Command::new("tesseract");
    probe.arg("--version");
    configure_no_window(&mut probe);
    if probe.output().is_ok_and(|o| o.status.success()) {
        return Some(PathBuf::from("tesseract"));
    }

    #[cfg(target_os = "windows")]
    {
        let mut candidates = vec![
            PathBuf::from(r"C:\Program Files\Tesseract-OCR\tesseract.exe"),
            PathBuf::from(r"C:\Program Files (x86)\Tesseract-OCR\tesseract.exe"),
        ];
        if let Ok(local_app) = std::env::var("LOCALAPPDATA") {
            candidates.push(PathBuf::from(local_app).join("Programs").join("Tesseract-OCR").join("tesseract.exe"));
        }
        if let Ok(profile) = std::env::var("USERPROFILE") {
            candidates.push(PathBuf::from(profile).join("scoop").join("shims").join("tesseract.exe"));
        }
        if let Ok(exe) = std::env::current_exe()
            && let Some(dir) = exe.parent()
        {
            candidates.push(dir.join("tesseract").join("tesseract.exe"));
            candidates.push(dir.join("libs").join("tesseract").join("tesseract.exe"));
        }
        for path in candidates {
            if path.is_file() {
                return Some(path);
            }
        }
    }

    None
}

fn windows_ocr_available() -> bool {
    #[cfg(target_os = "windows")]
    {
        static AVAILABLE: OnceLock<bool> = OnceLock::new();
        *AVAILABLE.get_or_init(|| {
            use windows::Media::Ocr::OcrEngine;
            OcrEngine::AvailableRecognizerLanguages()
                .and_then(|langs| langs.Size())
                .map(|sz| sz > 0)
                .unwrap_or(false)
        })
    }
    #[cfg(not(target_os = "windows"))]
    {
        false
    }
}

/// Probes local Tesseract CLI and built-in Windows OCR availability without panicking.
pub fn detect_ocr_status(pdfium_text_available: bool) -> OcrEngineStatus {
    let win_ocr = windows_ocr_available();
    let Some(bin) = resolve_tesseract_bin() else {
        return OcrEngineStatus {
            pdfium_text_available,
            tesseract_available: false,
            windows_ocr_available: win_ocr,
            tesseract_version: None,
            available_languages: Vec::new(),
        };
    };

    let mut ver_cmd = Command::new(&bin);
    ver_cmd.arg("--version");
    configure_no_window(&mut ver_cmd);
    let Ok(out) = ver_cmd.output() else {
        return OcrEngineStatus {
            pdfium_text_available,
            tesseract_available: false,
            windows_ocr_available: win_ocr,
            tesseract_version: None,
            available_languages: Vec::new(),
        };
    };

    if !out.status.success() {
        return OcrEngineStatus {
            pdfium_text_available,
            tesseract_available: false,
            windows_ocr_available: win_ocr,
            tesseract_version: None,
            available_languages: Vec::new(),
        };
    }

    let first_line = String::from_utf8_lossy(&out.stdout)
        .lines()
        .next()
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(ToOwned::to_owned);

    let mut langs_cmd = Command::new(&bin);
    langs_cmd.arg("--list-langs");
    configure_no_window(&mut langs_cmd);
    let langs = langs_cmd
        .output()
        .ok()
        .filter(|o| o.status.success())
        .map(|o| {
            String::from_utf8_lossy(&o.stdout)
                .lines()
                .skip(1)
                .map(str::trim)
                .filter(|s| !s.is_empty())
                .map(ToOwned::to_owned)
                .collect::<Vec<_>>()
        })
        .unwrap_or_default();

    OcrEngineStatus {
        pdfium_text_available,
        tesseract_available: true,
        windows_ocr_available: win_ocr,
        tesseract_version: first_line,
        available_languages: langs,
    }
}

#[cfg(target_os = "windows")]
fn resolve_winrt_ocr_engine(lang: &str) -> Result<windows::Media::Ocr::OcrEngine, CoreError> {
    use windows::Globalization::Language;
    use windows::Media::Ocr::OcrEngine;
    use windows::core::HSTRING;

    let lower = lang.trim().to_ascii_lowercase();
    let tag = match lower.as_str() {
        "ind" | "id" => Some("id"),
        "eng" | "en" => Some("en-US"),
        other if !other.is_empty() && !other.contains('+') => Some(other),
        _ => None,
    };

    if let Some(code) = tag
        && let Ok(language) = Language::CreateLanguage(&HSTRING::from(code))
        && OcrEngine::IsLanguageSupported(&language).unwrap_or(false)
        && let Ok(engine) = OcrEngine::TryCreateFromLanguage(&language)
    {
        return Ok(engine);
    }

    if let Ok(engine) = OcrEngine::TryCreateFromUserProfileLanguages() {
        return Ok(engine);
    }

    let langs = OcrEngine::AvailableRecognizerLanguages()
        .map_err(|e| CoreError::OcrUnavailable(format!("Windows OCR languages unavailable: {e}")))?;
    let count = langs
        .Size()
        .map_err(|e| CoreError::OcrUnavailable(format!("Windows OCR language count failed: {e}")))?;
    if count == 0 {
        return Err(CoreError::OcrUnavailable(
            "Windows OCR has no installed recognizer languages".to_string(),
        ));
    }
    let first = langs
        .GetAt(0)
        .map_err(|e| CoreError::OcrUnavailable(format!("Windows OCR language lookup failed: {e}")))?;
    OcrEngine::TryCreateFromLanguage(&first)
        .map_err(|e| CoreError::OcrUnavailable(format!("Windows OCR init failed: {e}")))
}

/// Runs native Windows built-in OCR (`Windows.Media.Ocr.OcrEngine`) directly in memory.
pub fn run_windows_ocr_on_image(img: &DynamicImage, lang: &str) -> Result<String, CoreError> {
    #[cfg(target_os = "windows")]
    {
        use windows::Graphics::Imaging::{BitmapAlphaMode, BitmapPixelFormat, SoftwareBitmap};
        use windows::Storage::Streams::DataWriter;

        let rgba = img.to_rgba8();
        let (width, height) = rgba.dimensions();
        if width == 0 || height == 0 {
            return Ok(String::new());
        }

        let mut bgra = rgba.into_raw();
        let (pixels, _) = bgra.as_chunks_mut::<4>();
        for px in pixels {
            px.swap(0, 2);
        }

        let writer = DataWriter::new()
            .map_err(|e| CoreError::OcrUnavailable(format!("WinRT DataWriter failed: {e}")))?;
        writer
            .WriteBytes(&bgra)
            .map_err(|e| CoreError::OcrUnavailable(format!("WinRT WriteBytes failed: {e}")))?;
        let buffer = writer
            .DetachBuffer()
            .map_err(|e| CoreError::OcrUnavailable(format!("WinRT DetachBuffer failed: {e}")))?;

        let bitmap = SoftwareBitmap::CreateCopyWithAlphaFromBuffer(
            &buffer,
            BitmapPixelFormat::Bgra8,
            width as i32,
            height as i32,
            BitmapAlphaMode::Premultiplied,
        )
        .map_err(|e| CoreError::OcrUnavailable(format!("SoftwareBitmap creation failed: {e}")))?;

        let engine = resolve_winrt_ocr_engine(lang)?;
        let op = engine
            .RecognizeAsync(&bitmap)
            .map_err(|e| CoreError::OcrUnavailable(format!("Windows OCR RecognizeAsync failed: {e}")))?;
        let result = op
            .join()
            .map_err(|e| CoreError::OcrUnavailable(format!("Windows OCR await failed: {e}")))?;
        let lines = result
            .Lines()
            .map_err(|e| CoreError::OcrUnavailable(format!("Windows OCR lines failed: {e}")))?;

        let count = lines.Size().unwrap_or(0);
        let mut out_lines = Vec::with_capacity(count as usize);
        for i in 0..count {
            if let Ok(line) = lines.GetAt(i)
                && let Ok(txt) = line.Text()
            {
                let s = txt.to_string();
                let trimmed = s.trim_end();
                if !trimmed.is_empty() {
                    out_lines.push(trimmed.to_string());
                }
            }
        }
        Ok(out_lines.join("\n"))
    }
    #[cfg(not(target_os = "windows"))]
    {
        let _ = (img, lang);
        Err(CoreError::OcrUnavailable(
            "Windows OCR is only available on Windows".to_string(),
        ))
    }
}

/// Runs local Tesseract OCR on an in-memory image using a cleaned-up temp PNG.
pub fn run_tesseract_on_image(img: &DynamicImage, lang: &str) -> Result<String, CoreError> {
    let clean_lang = lang.trim();
    if clean_lang.is_empty()
        || !clean_lang
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || c == '+' || c == '_' || c == '-')
    {
        return Err(CoreError::InvalidInput("Invalid OCR language code".to_string()));
    }

    let Some(bin) = resolve_tesseract_bin() else {
        return Err(CoreError::OcrUnavailable(
            "Tesseract CLI not found. Use Windows OCR or install Tesseract.".to_string(),
        ));
    };

    let stamp = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_nanos())
        .unwrap_or(0);
    let tmp_png = std::env::temp_dir().join(format!(
        "bakwan_ocr_{}_{}.png",
        std::process::id(),
        stamp
    ));

    img.save(&tmp_png)
        .map_err(|e| CoreError::Image(format!("Failed to stage OCR image: {e}")))?;

    let mut cmd = Command::new(bin);
    cmd.arg(&tmp_png).arg("stdout").arg("-l").arg(clean_lang);
    configure_no_window(&mut cmd);
    let output = cmd.output();

    let _ = std::fs::remove_file(&tmp_png);

    let out = output.map_err(|_| {
        CoreError::OcrUnavailable(
            "Tesseract CLI not found. Use Windows OCR or install Tesseract.".to_string(),
        )
    })?;

    if !out.status.success() {
        let stderr = String::from_utf8_lossy(&out.stderr);
        return Err(CoreError::OcrUnavailable(format!(
            "Tesseract failed: {}",
            stderr.trim()
        )));
    }

    Ok(String::from_utf8_lossy(&out.stdout).trim().to_string())
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct OcrDetailedResult {
    pub text: String,
    pub confidence: Option<f32>,
    pub tables: Vec<Vec<Vec<String>>>,
}

/// Runs Tesseract TSV mode to extract text, mean confidence (0-100), and simple tabular rows.
pub fn run_tesseract_detailed(
    img: &DynamicImage,
    lang: &str,
    extract_tables: bool,
) -> Result<OcrDetailedResult, CoreError> {
    let clean_lang = lang.trim();
    if clean_lang.is_empty()
        || !clean_lang
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || c == '+' || c == '_' || c == '-')
    {
        return Err(CoreError::InvalidInput("Invalid OCR language code".to_string()));
    }

    let Some(bin) = resolve_tesseract_bin() else {
        return Err(CoreError::OcrUnavailable(
            "Tesseract CLI not found. Use Windows OCR or install Tesseract.".to_string(),
        ));
    };

    let stamp = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_nanos())
        .unwrap_or(0);
    let tmp_png = std::env::temp_dir().join(format!("bakwan_ocr_tsv_{}_{}.png", std::process::id(), stamp));
    img.save(&tmp_png)
        .map_err(|e| CoreError::Image(format!("Failed to stage OCR image: {e}")))?;

    let mut cmd = Command::new(bin);
    cmd.arg(&tmp_png)
        .arg("stdout")
        .arg("-l")
        .arg(clean_lang)
        .arg("tsv");
    configure_no_window(&mut cmd);
    let output = cmd.output();
    let _ = std::fs::remove_file(&tmp_png);

    let out = output.map_err(|_| {
        CoreError::OcrUnavailable(
            "Tesseract CLI not found on PATH. Use PDFium text extraction or install Tesseract.".to_string(),
        )
    })?;
    if !out.status.success() {
        let stderr = String::from_utf8_lossy(&out.stderr);
        return Err(CoreError::OcrUnavailable(format!(
            "Tesseract failed: {}",
            stderr.trim()
        )));
    }

    let tsv = String::from_utf8_lossy(&out.stdout);
    let mut conf_sum = 0.0f32;
    let mut conf_cnt = 0usize;
    let mut lines_map: std::collections::BTreeMap<(i32, i32, i32), Vec<(i32, String)>> =
        std::collections::BTreeMap::new();

    for line in tsv.lines().skip(1) {
        let cols: Vec<&str> = line.split('\t').collect();
        if cols.len() < 12 {
            continue;
        }
        let par: i32 = cols[2].parse().unwrap_or(0);
        let blk: i32 = cols[3].parse().unwrap_or(0);
        let ln: i32 = cols[4].parse().unwrap_or(0);
        let left: i32 = cols[6].parse().unwrap_or(0);
        let conf: f32 = cols[10].parse().unwrap_or(-1.0);
        let word = cols[11].trim();
        if conf >= 0.0 && !word.is_empty() {
            conf_sum += conf;
            conf_cnt += 1;
        }
        if !word.is_empty() {
            lines_map
                .entry((blk, par, ln))
                .or_default()
                .push((left, word.to_string()));
        }
    }

    let mut text_lines = Vec::with_capacity(lines_map.len());
    let mut table_rows: Vec<Vec<String>> = Vec::new();
    for (_, mut words) in lines_map {
        words.sort_by_key(|(x, _)| *x);
        let joined = words
            .iter()
            .map(|(_, w)| w.as_str())
            .collect::<Vec<_>>()
            .join(" ");
        if extract_tables && words.len() >= 2 {
            // Split into cells when horizontal gap between adjacent words is wide (> 60px)
            let mut cells = Vec::new();
            let mut cur = words[0].1.clone();
            let mut prev_x = words[0].0;
            for (x, w) in words.into_iter().skip(1) {
                if x - prev_x > 80 {
                    cells.push(cur);
                    cur = w;
                } else {
                    cur.push(' ');
                    cur.push_str(&w);
                }
                prev_x = x;
            }
            cells.push(cur);
            if cells.len() >= 2 {
                table_rows.push(cells);
            }
        }
        text_lines.push(joined);
    }

    let confidence = if conf_cnt > 0 {
        Some((conf_sum / conf_cnt as f32).clamp(0.0, 100.0))
    } else {
        None
    };

    Ok(OcrDetailedResult {
        text: text_lines.join("\n"),
        confidence,
        tables: if table_rows.is_empty() {
            Vec::new()
        } else {
            vec![table_rows]
        },
    })
}

/// Runs image OCR using the requested mode (`auto`, `windows_ocr`, or `tesseract`).
pub fn run_image_ocr(img: &DynamicImage, lang: &str, mode: &str) -> Result<(String, &'static str), CoreError> {
    match mode {
        "windows_ocr" => Ok((run_windows_ocr_on_image(img, lang)?, "windows_ocr")),
        "tesseract" => {
            if resolve_tesseract_bin().is_some() {
                Ok((run_tesseract_on_image(img, lang)?, "tesseract"))
            } else if windows_ocr_available() {
                Ok((run_windows_ocr_on_image(img, lang)?, "windows_ocr"))
            } else {
                Err(CoreError::OcrUnavailable(
                    "Neither Tesseract nor Windows OCR is available".to_string(),
                ))
            }
        }
        _ => {
            if resolve_tesseract_bin().is_some() {
                Ok((run_tesseract_on_image(img, lang)?, "tesseract"))
            } else if windows_ocr_available() {
                Ok((run_windows_ocr_on_image(img, lang)?, "windows_ocr"))
            } else {
                Err(CoreError::OcrUnavailable(
                    "No OCR engine available (install Tesseract or enable Windows OCR)".to_string(),
                ))
            }
        }
    }
}

/// Runs detailed image OCR using Tesseract TSV when available, falling back to Windows OCR.
pub fn run_image_ocr_detailed(
    img: &DynamicImage,
    lang: &str,
    mode: &str,
    extract_tables: bool,
) -> Result<(OcrDetailedResult, &'static str), CoreError> {
    let use_windows = mode == "windows_ocr"
        || (mode != "windows_ocr" && resolve_tesseract_bin().is_none() && windows_ocr_available());
    if use_windows {
        let text = run_windows_ocr_on_image(img, lang)?;
        return Ok((
            OcrDetailedResult {
                text,
                confidence: None,
                tables: Vec::new(),
            },
            "windows_ocr",
        ));
    }
    if resolve_tesseract_bin().is_some() {
        let detail = run_tesseract_detailed(img, lang, extract_tables)?;
        return Ok((detail, "tesseract"));
    }
    Err(CoreError::OcrUnavailable(
        "No OCR engine available (install Tesseract or enable Windows OCR)".to_string(),
    ))
}

/// Heuristic language hint for Indonesian vs English documents.
pub fn detect_ocr_language_hint(text: &str) -> &'static str {
    let lower = text.to_ascii_lowercase();
    let id_markers = ["yang", "dan", "untuk", "dengan", "pada", "dari", "halaman", "nomor"];
    let en_markers = ["the", "and", "for", "with", "from", "page", "document", "total"];
    let id_hits = id_markers.iter().filter(|m| lower.contains(*m)).count();
    let en_hits = en_markers.iter().filter(|m| lower.contains(*m)).count();
    if id_hits > en_hits {
        "ind"
    } else if en_hits > id_hits {
        "eng"
    } else {
        "ind+eng"
    }
}

/// Builds a searchable PDF by overlaying invisible (`3 Tr`) text onto each page.
pub fn export_searchable_pdf(
    pdf_path: &std::path::Path,
    out_path: &std::path::Path,
    pages_text: &[String],
) -> Result<(), CoreError> {
    let mut doc = lopdf::Document::load(pdf_path)
        .map_err(|e| CoreError::Pdf(format!("Failed to open PDF: {e}")))?;
    let page_ids: Vec<lopdf::ObjectId> = doc.get_pages().into_values().collect();
    for (idx, page_id) in page_ids.into_iter().enumerate() {
        let Some(txt) = pages_text.get(idx) else {
            continue;
        };
        if txt.trim().is_empty() {
            continue;
        }
        let mut font_dict = lopdf::Dictionary::new();
        font_dict.set("Type", "Font");
        font_dict.set("Subtype", "Type1");
        font_dict.set("BaseFont", "Helvetica");
        let font_id = doc.add_object(font_dict);
        let font_key = format!("FOcr{}", font_id.0);
        if let Ok(res_obj) = doc.get_dictionary(page_id).and_then(|d| d.get(b"Resources")).cloned() {
            match res_obj {
                lopdf::Object::Reference(res_id) => {
                    if let Ok(res) = doc.get_dictionary_mut(res_id) {
                        let mut fonts = res
                            .get(b"Font")
                            .ok()
                            .and_then(|o| o.as_dict().ok())
                            .cloned()
                            .unwrap_or_default();
                        fonts.set(font_key.as_str(), font_id);
                        res.set("Font", fonts);
                    }
                }
                lopdf::Object::Dictionary(mut res) => {
                    let mut fonts = res
                        .get(b"Font")
                        .ok()
                        .and_then(|o| o.as_dict().ok())
                        .cloned()
                        .unwrap_or_default();
                    fonts.set(font_key.as_str(), font_id);
                    res.set("Font", fonts);
                    if let Ok(pd) = doc.get_dictionary_mut(page_id) {
                        pd.set("Resources", lopdf::Object::Dictionary(res));
                    }
                }
                _ => {}
            }
        }
        let mut ops = format!("q BT 3 Tr /{font_key} 8 Tf ");
        for (line_idx, line) in txt.lines().take(120).enumerate() {
            let esc: String = line
                .chars()
                .filter(|c| *c >= ' ' && *c <= '~')
                .map(|c| match c {
                    '(' => "\\(".to_string(),
                    ')' => "\\)".to_string(),
                    '\\' => "\\\\".to_string(),
                    other => other.to_string(),
                })
                .collect();
            if esc.is_empty() {
                continue;
            }
            let y = (800.0 - (line_idx as f32 * 10.0)).max(12.0);
            ops.push_str(&format!("1 0 0 1 24 {y:.1} Tm ({esc}) Tj "));
        }
        ops.push_str("ET Q\n");
        let stream_id = doc.add_object(lopdf::Stream::new(lopdf::Dictionary::new(), ops.into_bytes()));
        let existing = doc
            .get_dictionary(page_id)
            .ok()
            .and_then(|d| d.get(b"Contents").ok().cloned());
        let mut arr = Vec::new();
        match existing {
            Some(lopdf::Object::Reference(r)) => arr.push(lopdf::Object::Reference(r)),
            Some(lopdf::Object::Array(a)) => arr.extend(a),
            _ => {}
        }
        arr.push(lopdf::Object::Reference(stream_id));
        if let Ok(pd) = doc.get_dictionary_mut(page_id) {
            pd.set("Contents", lopdf::Object::Array(arr));
        }
    }
    doc.save(out_path)
        .map_err(|e| CoreError::Pdf(format!("Failed to save searchable PDF: {e}")))?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn detect_ocr_status_never_panics() {
        let status = detect_ocr_status(true);
        assert!(status.pdfium_text_available);
    }

    #[test]
    fn reject_invalid_ocr_language_code() {
        let img = DynamicImage::new_rgb8(8, 8);
        let err = run_tesseract_on_image(&img, "eng; rm -rf /").unwrap_err();
        assert!(matches!(err, CoreError::InvalidInput(_)));
    }

    #[cfg(target_os = "windows")]
    #[test]
    fn windows_ocr_runs_cleanly_on_synthetic_image() {
        if !windows_ocr_available() {
            return;
        }
        let img = DynamicImage::new_rgb8(64, 32);
        let res = run_windows_ocr_on_image(&img, "eng");
        assert!(res.is_ok(), "Windows OCR failed: {res:?}");
    }
}
