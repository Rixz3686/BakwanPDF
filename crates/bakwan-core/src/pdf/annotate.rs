use std::collections::BTreeSet;
use std::path::Path;

use image::codecs::jpeg::JpegEncoder;
use lopdf::{dictionary, Dictionary, Document, Object, ObjectId, Stream};
use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct WatermarkConfig {
    pub text: String,
    pub opacity: f32,
    pub angle_deg: f32,
    pub font_size: f32,
    pub color_rgb: [f32; 3],
    pub pages: Option<Vec<usize>>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum PageNumberPosition {
    BottomCenter,
    BottomRight,
    BottomLeft,
    TopCenter,
    TopRight,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PageNumberConfig {
    pub position: PageNumberPosition,
    pub format: String,
    pub start_number: usize,
    pub font_size: f32,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct HeaderFooterConfig {
    pub header_left: String,
    pub header_center: String,
    pub header_right: String,
    pub footer_left: String,
    pub footer_center: String,
    pub footer_right: String,
    pub font_size: f32,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "camelCase", rename_all_fields = "camelCase")]
pub enum AnnotationItem {
    Text {
        page_index: usize,
        x_norm: f32,
        y_norm: f32,
        text: String,
        font_size: f32,
        color_rgb: [f32; 3],
        opacity: f32,
    },
    Highlight {
        page_index: usize,
        x_norm: f32,
        y_norm: f32,
        w_norm: f32,
        h_norm: f32,
        color_rgb: [f32; 3],
        opacity: f32,
    },
    Underline {
        page_index: usize,
        x_norm: f32,
        y_norm: f32,
        w_norm: f32,
        color_rgb: [f32; 3],
    },
    Strikethrough {
        page_index: usize,
        x_norm: f32,
        y_norm: f32,
        w_norm: f32,
        color_rgb: [f32; 3],
    },
    Rect {
        page_index: usize,
        x_norm: f32,
        y_norm: f32,
        w_norm: f32,
        h_norm: f32,
        color_rgb: [f32; 3],
        stroke_width: f32,
        opacity: f32,
    },
    Circle {
        page_index: usize,
        x_norm: f32,
        y_norm: f32,
        w_norm: f32,
        h_norm: f32,
        color_rgb: [f32; 3],
        stroke_width: f32,
        opacity: f32,
    },
    Line {
        page_index: usize,
        x1_norm: f32,
        y1_norm: f32,
        x2_norm: f32,
        y2_norm: f32,
        color_rgb: [f32; 3],
        stroke_width: f32,
    },
    Arrow {
        page_index: usize,
        x1_norm: f32,
        y1_norm: f32,
        x2_norm: f32,
        y2_norm: f32,
        color_rgb: [f32; 3],
        stroke_width: f32,
    },
    Freehand {
        page_index: usize,
        points: Vec<[f32; 2]>,
        color_rgb: [f32; 3],
        stroke_width: f32,
        opacity: f32,
    },
    StickyNote {
        page_index: usize,
        x_norm: f32,
        y_norm: f32,
        text: String,
    },
    ImageStamp {
        page_index: usize,
        x_norm: f32,
        y_norm: f32,
        w_norm: f32,
        h_norm: f32,
        png_bytes: Vec<u8>,
    },
    SignatureStamp {
        page_index: usize,
        x_norm: f32,
        y_norm: f32,
        w_norm: f32,
        h_norm: f32,
        png_bytes: Vec<u8>,
    },
    RedactionBox {
        page_index: usize,
        x_norm: f32,
        y_norm: f32,
        w_norm: f32,
        h_norm: f32,
    },
}

fn escape_pdf_str(s: &str) -> String {
    s.chars()
        .filter(|c| *c >= ' ' && *c <= '~')
        .map(|c| match c {
            '(' => "\\(".to_string(),
            ')' => "\\)".to_string(),
            '\\' => "\\\\".to_string(),
            other => other.to_string(),
        })
        .collect()
}

fn read_page_box(doc: &Document, page_id: ObjectId) -> (f32, f32) {
    let mut cur = Some(page_id);
    while let Some(id) = cur {
        if let Ok(dict) = doc.get_dictionary(id) {
            if let Ok(Object::Array(arr)) = dict.get(b"MediaBox")
                && arr.len() >= 4
            {
                let to_f = |o: &Object| match o {
                    Object::Real(v) => *v as f32,
                    Object::Integer(v) => *v as f32,
                    _ => 0.0,
                };
                return (
                    (to_f(&arr[2]) - to_f(&arr[0])).abs().max(1.0),
                    (to_f(&arr[3]) - to_f(&arr[1])).abs().max(1.0),
                );
            }
            cur = dict.get(b"Parent").ok().and_then(|o| o.as_reference().ok());
        } else {
            break;
        }
    }
    (595.28, 841.89)
}

fn ensure_page_resources_font_and_gs(
    doc: &mut Document,
    page_id: ObjectId,
    alpha: f32,
) -> (String, String) {
    let font_id = doc.add_object(dictionary! {
        "Type" => "Font",
        "Subtype" => "Type1",
        "BaseFont" => "Helvetica",
    });
    let gs_id = doc.add_object(dictionary! {
        "Type" => "ExtGState",
        "ca" => Object::Real(alpha.clamp(0.05, 1.0) as f64),
        "CA" => Object::Real(alpha.clamp(0.05, 1.0) as f64),
    });

    let font_key = format!("FBak{}", font_id.0);
    let gs_key = format!("GSBak{}", gs_id.0);

    let res_obj = doc
        .get_dictionary(page_id)
        .ok()
        .and_then(|d| d.get(b"Resources").ok().cloned());

    match res_obj {
        Some(Object::Reference(res_id)) => {
            if let Ok(res_dict) = doc.get_dictionary_mut(res_id) {
                add_font_gs_to_dict(res_dict, &font_key, font_id, &gs_key, gs_id);
            }
        }
        Some(Object::Dictionary(mut res_dict)) => {
            add_font_gs_to_dict(&mut res_dict, &font_key, font_id, &gs_key, gs_id);
            if let Ok(page_dict) = doc.get_dictionary_mut(page_id) {
                page_dict.set("Resources", Object::Dictionary(res_dict));
            }
        }
        _ => {
            let mut res_dict = Dictionary::new();
            add_font_gs_to_dict(&mut res_dict, &font_key, font_id, &gs_key, gs_id);
            if let Ok(page_dict) = doc.get_dictionary_mut(page_id) {
                page_dict.set("Resources", Object::Dictionary(res_dict));
            }
        }
    }

    (font_key, gs_key)
}

fn add_font_gs_to_dict(
    res_dict: &mut Dictionary,
    font_key: &str,
    font_id: ObjectId,
    gs_key: &str,
    gs_id: ObjectId,
) {
    let mut fonts = res_dict
        .get(b"Font")
        .ok()
        .and_then(|o| o.as_dict().ok())
        .cloned()
        .unwrap_or_default();
    fonts.set(font_key, font_id);
    res_dict.set("Font", fonts);

    let mut gs = res_dict
        .get(b"ExtGState")
        .ok()
        .and_then(|o| o.as_dict().ok())
        .cloned()
        .unwrap_or_default();
    gs.set(gs_key, gs_id);
    res_dict.set("ExtGState", gs);
}

fn add_xobject_to_page(doc: &mut Document, page_id: ObjectId, name: &str, xobj_id: ObjectId) {
    let res_obj = doc
        .get_dictionary(page_id)
        .ok()
        .and_then(|d| d.get(b"Resources").ok().cloned());
    match res_obj {
        Some(Object::Reference(res_id)) => {
            if let Ok(res_dict) = doc.get_dictionary_mut(res_id) {
                let mut xobjs = res_dict
                    .get(b"XObject")
                    .ok()
                    .and_then(|o| o.as_dict().ok())
                    .cloned()
                    .unwrap_or_default();
                xobjs.set(name, xobj_id);
                res_dict.set("XObject", xobjs);
            }
        }
        Some(Object::Dictionary(mut res_dict)) => {
            let mut xobjs = res_dict
                .get(b"XObject")
                .ok()
                .and_then(|o| o.as_dict().ok())
                .cloned()
                .unwrap_or_default();
            xobjs.set(name, xobj_id);
            res_dict.set("XObject", xobjs);
            if let Ok(page_dict) = doc.get_dictionary_mut(page_id) {
                page_dict.set("Resources", Object::Dictionary(res_dict));
            }
        }
        _ => {
            let mut res_dict = Dictionary::new();
            res_dict.set("XObject", dictionary! { name => xobj_id });
            if let Ok(page_dict) = doc.get_dictionary_mut(page_id) {
                page_dict.set("Resources", Object::Dictionary(res_dict));
            }
        }
    }
}

fn append_content_stream(doc: &mut Document, page_id: ObjectId, op_bytes: Vec<u8>) {
    let overlay_id = doc.add_object(Stream::new(dictionary! {}, op_bytes));
    let existing = doc
        .get_dictionary(page_id)
        .ok()
        .and_then(|d| d.get(b"Contents").ok().cloned());
    let mut arr = Vec::new();
    match existing {
        Some(Object::Reference(r)) => arr.push(Object::Reference(r)),
        Some(Object::Array(a)) => arr.extend(a),
        _ => {}
    }
    arr.push(Object::Reference(overlay_id));
    if let Ok(page_dict) = doc.get_dictionary_mut(page_id) {
        page_dict.set("Contents", Object::Array(arr));
    }
}

/// Applies a diagonal/horizontal text watermark to selected (or all) pages.
pub fn apply_watermark(
    input_path: &Path,
    output_path: &Path,
    cfg: &WatermarkConfig,
) -> Result<(), String> {
    let mut doc = Document::load(input_path).map_err(|e| format!("Failed to load PDF: {e}"))?;
    let pages = doc.get_pages();
    let targets: BTreeSet<usize> = match &cfg.pages {
        Some(p) if !p.is_empty() => p.iter().copied().collect(),
        _ => (0..pages.len()).collect(),
    };

    let text = escape_pdf_str(&cfg.text);
    let rad = cfg.angle_deg.to_radians();
    let cos = rad.cos();
    let sin = rad.sin();
    let fs = cfg.font_size.clamp(8.0, 144.0);
    let [r, g, b] = cfg.color_rgb;

    for (idx, (_, page_id)) in pages.into_iter().enumerate() {
        if !targets.contains(&idx) {
            continue;
        }
        let (pw, ph) = read_page_box(&doc, page_id);
        let (font_key, gs_key) = ensure_page_resources_font_and_gs(&mut doc, page_id, cfg.opacity);
        let cx = pw * 0.5 - (text.len() as f32 * fs * 0.25) * cos;
        let cy = ph * 0.5 - (text.len() as f32 * fs * 0.25) * sin;
        let ops = format!(
            "q /{gs_key} gs {r:.3} {g:.3} {b:.3} rg BT /{font_key} {fs:.1} Tf {cos:.4} {sin:.4} {nsin:.4} {cos:.4} {cx:.2} {cy:.2} Tm ({text}) Tj ET Q\n",
            nsin = -sin
        );
        append_content_stream(&mut doc, page_id, ops.into_bytes());
    }

    doc.save(output_path)
        .map_err(|e| format!("Failed to save watermarked PDF: {e}"))?;
    Ok(())
}

/// Applies page numbers across all pages using `{n}` and `{total}` placeholders.
pub fn apply_page_numbers(
    input_path: &Path,
    output_path: &Path,
    cfg: &PageNumberConfig,
) -> Result<(), String> {
    let mut doc = Document::load(input_path).map_err(|e| format!("Failed to load PDF: {e}"))?;
    let pages = doc.get_pages();
    let total = pages.len();
    let fs = cfg.font_size.clamp(6.0, 48.0);

    for (idx, (_, page_id)) in pages.into_iter().enumerate() {
        let (pw, ph) = read_page_box(&doc, page_id);
        let (font_key, _) = ensure_page_resources_font_and_gs(&mut doc, page_id, 1.0);
        let label = cfg
            .format
            .replace("{n}", &(cfg.start_number + idx).to_string())
            .replace("{total}", &total.to_string());
        let esc = escape_pdf_str(&label);
        let approx_w = esc.len() as f32 * fs * 0.5;
        let (x, y) = match cfg.position {
            PageNumberPosition::BottomCenter => ((pw - approx_w) * 0.5, 24.0),
            PageNumberPosition::BottomRight => (pw - approx_w - 32.0, 24.0),
            PageNumberPosition::BottomLeft => (32.0, 24.0),
            PageNumberPosition::TopCenter => ((pw - approx_w) * 0.5, ph - 32.0),
            PageNumberPosition::TopRight => (pw - approx_w - 32.0, ph - 32.0),
        };
        let ops = format!("q 0.2 0.2 0.2 rg BT /{font_key} {fs:.1} Tf 1 0 0 1 {x:.2} {y:.2} Tm ({esc}) Tj ET Q\n");
        append_content_stream(&mut doc, page_id, ops.into_bytes());
    }

    doc.save(output_path)
        .map_err(|e| format!("Failed to save numbered PDF: {e}"))?;
    Ok(())
}

/// Applies header and footer text slots across all pages.
pub fn apply_header_footer(
    input_path: &Path,
    output_path: &Path,
    cfg: &HeaderFooterConfig,
) -> Result<(), String> {
    let mut doc = Document::load(input_path).map_err(|e| format!("Failed to load PDF: {e}"))?;
    let pages = doc.get_pages();
    let total = pages.len();
    let fs = cfg.font_size.clamp(6.0, 36.0);

    for (idx, (_, page_id)) in pages.into_iter().enumerate() {
        let (pw, ph) = read_page_box(&doc, page_id);
        let (font_key, _) = ensure_page_resources_font_and_gs(&mut doc, page_id, 1.0);
        let expand = |s: &str| {
            s.replace("{n}", &(idx + 1).to_string())
                .replace("{total}", &total.to_string())
        };
        let hl = expand(&cfg.header_left);
        let hc = expand(&cfg.header_center);
        let hr = expand(&cfg.header_right);
        let fl = expand(&cfg.footer_left);
        let fc = expand(&cfg.footer_center);
        let frr = expand(&cfg.footer_right);
        let wid = |s: &str| s.chars().count() as f32 * fs * 0.5;
        let slots = [
            (escape_pdf_str(&hl), 32.0, ph - 28.0),
            (escape_pdf_str(&hc), (pw - wid(&hc)) * 0.5, ph - 28.0),
            (escape_pdf_str(&hr), pw - wid(&hr) - 32.0, ph - 28.0),
            (escape_pdf_str(&fl), 32.0, 20.0),
            (escape_pdf_str(&fc), (pw - wid(&fc)) * 0.5, 20.0),
            (escape_pdf_str(&frr), pw - wid(&frr) - 32.0, 20.0),
        ];

        let mut ops = String::from("q 0.25 0.25 0.25 rg ");
        for (txt, x, y) in slots {
            if txt.is_empty() {
                continue;
            }
            ops.push_str(&format!(
                "BT /{font_key} {fs:.1} Tf 1 0 0 1 {:.2} {y:.2} Tm ({txt}) Tj ET ",
                x.max(12.0)
            ));
        }
        ops.push_str("Q\n");
        append_content_stream(&mut doc, page_id, ops.into_bytes());
    }

    doc.save(output_path)
        .map_err(|e| format!("Failed to save header/footer PDF: {e}"))?;
    Ok(())
}

/// Bakes interactive annotations (text, highlights, shapes, freehand, stamps) into the PDF.
pub fn apply_annotations(
    input_path: &Path,
    output_path: &Path,
    items: &[AnnotationItem],
) -> Result<(), String> {
    let mut doc = Document::load(input_path).map_err(|e| format!("Failed to load PDF: {e}"))?;
    let pages: Vec<ObjectId> = doc.get_pages().into_values().collect();

    for (item_idx, item) in items.iter().enumerate() {
        let page_idx = match item {
            AnnotationItem::Text { page_index, .. }
            | AnnotationItem::Highlight { page_index, .. }
            | AnnotationItem::Underline { page_index, .. }
            | AnnotationItem::Strikethrough { page_index, .. }
            | AnnotationItem::Rect { page_index, .. }
            | AnnotationItem::Circle { page_index, .. }
            | AnnotationItem::Line { page_index, .. }
            | AnnotationItem::Arrow { page_index, .. }
            | AnnotationItem::Freehand { page_index, .. }
            | AnnotationItem::StickyNote { page_index, .. }
            | AnnotationItem::ImageStamp { page_index, .. }
            | AnnotationItem::SignatureStamp { page_index, .. }
            | AnnotationItem::RedactionBox { page_index, .. } => *page_index,
        };
        let Some(&page_id) = pages.get(page_idx) else {
            continue;
        };
        let (pw, ph) = read_page_box(&doc, page_id);

        match item {
            AnnotationItem::Text {
                x_norm,
                y_norm,
                text,
                font_size,
                color_rgb,
                opacity,
                ..
            } => {
                let (font_key, gs_key) = ensure_page_resources_font_and_gs(&mut doc, page_id, *opacity);
                let x = x_norm.clamp(0.0, 1.0) * pw;
                let y = (1.0 - y_norm.clamp(0.0, 1.0)) * ph;
                let esc = escape_pdf_str(text);
                let ops = format!(
                    "q /{gs_key} gs {:.3} {:.3} {:.3} rg BT /{font_key} {:.1} Tf 1 0 0 1 {x:.2} {y:.2} Tm ({esc}) Tj ET Q\n",
                    color_rgb[0], color_rgb[1], color_rgb[2], font_size.clamp(6.0, 96.0)
                );
                append_content_stream(&mut doc, page_id, ops.into_bytes());
            }
            AnnotationItem::Highlight {
                x_norm,
                y_norm,
                w_norm,
                h_norm,
                color_rgb,
                opacity,
                ..
            } => {
                let (_, gs_key) = ensure_page_resources_font_and_gs(&mut doc, page_id, *opacity);
                let x = x_norm.clamp(0.0, 1.0) * pw;
                let w = w_norm.clamp(0.01, 1.0) * pw;
                let h = h_norm.clamp(0.01, 1.0) * ph;
                let y = (1.0 - y_norm.clamp(0.0, 1.0)) * ph - h;
                let ops = format!(
                    "q /{gs_key} gs {:.3} {:.3} {:.3} rg {x:.2} {y:.2} {w:.2} {h:.2} re f Q\n",
                    color_rgb[0], color_rgb[1], color_rgb[2]
                );
                append_content_stream(&mut doc, page_id, ops.into_bytes());
            }
            AnnotationItem::Underline {
                x_norm,
                y_norm,
                w_norm,
                color_rgb,
                ..
            }
            | AnnotationItem::Strikethrough {
                x_norm,
                y_norm,
                w_norm,
                color_rgb,
                ..
            } => {
                let x = x_norm.clamp(0.0, 1.0) * pw;
                let w = w_norm.clamp(0.01, 1.0) * pw;
                let y = (1.0 - y_norm.clamp(0.0, 1.0)) * ph;
                let ops = format!(
                    "q 1.5 w {:.3} {:.3} {:.3} RG {x:.2} {y:.2} m {:.2} {y:.2} l S Q\n",
                    color_rgb[0],
                    color_rgb[1],
                    color_rgb[2],
                    x + w
                );
                append_content_stream(&mut doc, page_id, ops.into_bytes());
            }
            AnnotationItem::Rect {
                x_norm,
                y_norm,
                w_norm,
                h_norm,
                color_rgb,
                stroke_width,
                opacity,
                ..
            } => {
                let (_, gs_key) = ensure_page_resources_font_and_gs(&mut doc, page_id, *opacity);
                let x = x_norm.clamp(0.0, 1.0) * pw;
                let w = w_norm.clamp(0.01, 1.0) * pw;
                let h = h_norm.clamp(0.01, 1.0) * ph;
                let y = (1.0 - y_norm.clamp(0.0, 1.0)) * ph - h;
                let ops = format!(
                    "q /{gs_key} gs {:.2} w {:.3} {:.3} {:.3} RG {x:.2} {y:.2} {w:.2} {h:.2} re S Q\n",
                    stroke_width.clamp(0.5, 20.0),
                    color_rgb[0],
                    color_rgb[1],
                    color_rgb[2]
                );
                append_content_stream(&mut doc, page_id, ops.into_bytes());
            }
            AnnotationItem::Circle {
                x_norm,
                y_norm,
                w_norm,
                h_norm,
                color_rgb,
                stroke_width,
                opacity,
                ..
            } => {
                let (_, gs_key) = ensure_page_resources_font_and_gs(&mut doc, page_id, *opacity);
                let cx = (x_norm + w_norm * 0.5) * pw;
                let cy = (1.0 - (y_norm + h_norm * 0.5)) * ph;
                let rx = (w_norm * 0.5 * pw).max(2.0);
                let ry = (h_norm * 0.5 * ph).max(2.0);
                let k = 0.5522848f32;
                let ox = rx * k;
                let oy = ry * k;
                let ops = format!(
                    "q /{gs_key} gs {:.2} w {:.3} {:.3} {:.3} RG \
                     {:.2} {:.2} m \
                     {:.2} {:.2} {:.2} {:.2} {:.2} {:.2} c \
                     {:.2} {:.2} {:.2} {:.2} {:.2} {:.2} c \
                     {:.2} {:.2} {:.2} {:.2} {:.2} {:.2} c \
                     {:.2} {:.2} {:.2} {:.2} {:.2} {:.2} c S Q\n",
                    stroke_width.clamp(0.5, 20.0),
                    color_rgb[0],
                    color_rgb[1],
                    color_rgb[2],
                    cx - rx, cy,
                    cx - rx, cy + oy, cx - ox, cy + ry, cx, cy + ry,
                    cx + ox, cy + ry, cx + rx, cy + oy, cx + rx, cy,
                    cx + rx, cy - oy, cx + ox, cy - ry, cx, cy - ry,
                    cx - ox, cy - ry, cx - rx, cy - oy, cx - rx, cy
                );
                append_content_stream(&mut doc, page_id, ops.into_bytes());
            }
            AnnotationItem::Line {
                x1_norm,
                y1_norm,
                x2_norm,
                y2_norm,
                color_rgb,
                stroke_width,
                ..
            } => {
                let x1 = x1_norm * pw;
                let y1 = (1.0 - y1_norm) * ph;
                let x2 = x2_norm * pw;
                let y2 = (1.0 - y2_norm) * ph;
                let ops = format!(
                    "q {:.2} w {:.3} {:.3} {:.3} RG {x1:.2} {y1:.2} m {x2:.2} {y2:.2} l S Q\n",
                    stroke_width.clamp(0.5, 20.0),
                    color_rgb[0],
                    color_rgb[1],
                    color_rgb[2]
                );
                append_content_stream(&mut doc, page_id, ops.into_bytes());
            }
            AnnotationItem::Arrow {
                x1_norm,
                y1_norm,
                x2_norm,
                y2_norm,
                color_rgb,
                stroke_width,
                ..
            } => {
                let x1 = x1_norm * pw;
                let y1 = (1.0 - y1_norm) * ph;
                let x2 = x2_norm * pw;
                let y2 = (1.0 - y2_norm) * ph;
                let angle = (y2 - y1).atan2(x2 - x1);
                let head = 10.0f32;
                let ax1 = x2 - head * (angle - 0.45).cos();
                let ay1 = y2 - head * (angle - 0.45).sin();
                let ax2 = x2 - head * (angle + 0.45).cos();
                let ay2 = y2 - head * (angle + 0.45).sin();
                let ops = format!(
                    "q {:.2} w {:.3} {:.3} {:.3} RG {x1:.2} {y1:.2} m {x2:.2} {y2:.2} l {ax1:.2} {ay1:.2} m {x2:.2} {y2:.2} l {ax2:.2} {ay2:.2} l S Q\n",
                    stroke_width.clamp(0.5, 20.0),
                    color_rgb[0],
                    color_rgb[1],
                    color_rgb[2]
                );
                append_content_stream(&mut doc, page_id, ops.into_bytes());
            }
            AnnotationItem::Freehand {
                points,
                color_rgb,
                stroke_width,
                opacity,
                ..
            } => {
                if points.len() < 2 {
                    continue;
                }
                let (_, gs_key) = ensure_page_resources_font_and_gs(&mut doc, page_id, *opacity);
                let mut ops = format!(
                    "q /{gs_key} gs {:.2} w 1 J 1 j {:.3} {:.3} {:.3} RG {:.2} {:.2} m ",
                    stroke_width.clamp(0.5, 20.0),
                    color_rgb[0],
                    color_rgb[1],
                    color_rgb[2],
                    points[0][0] * pw,
                    (1.0 - points[0][1]) * ph
                );
                for pt in &points[1..] {
                    ops.push_str(&format!("{:.2} {:.2} l ", pt[0] * pw, (1.0 - pt[1]) * ph));
                }
                ops.push_str("S Q\n");
                append_content_stream(&mut doc, page_id, ops.into_bytes());
            }
            AnnotationItem::StickyNote {
                x_norm,
                y_norm,
                text,
                ..
            } => {
                let (font_key, _) = ensure_page_resources_font_and_gs(&mut doc, page_id, 1.0);
                let x = x_norm.clamp(0.0, 0.9) * pw;
                let y = (1.0 - y_norm.clamp(0.0, 0.9)) * ph - 48.0;
                let esc = escape_pdf_str(text);
                let ops = format!(
                    "q 0.99 0.91 0.55 rg 0.85 0.65 0.10 RG 1 w {x:.2} {y:.2} 140 48 re B \
                     0.1 0.1 0.1 rg BT /{font_key} 9 Tf 1 0 0 1 {:.2} {:.2} Tm ({esc}) Tj ET Q\n",
                    x + 6.0,
                    y + 28.0
                );
                append_content_stream(&mut doc, page_id, ops.into_bytes());
            }
            AnnotationItem::ImageStamp {
                x_norm,
                y_norm,
                w_norm,
                h_norm,
                png_bytes,
                ..
            }
            | AnnotationItem::SignatureStamp {
                x_norm,
                y_norm,
                w_norm,
                h_norm,
                png_bytes,
                ..
            } => {
                let Ok(img) = image::load_from_memory(png_bytes) else {
                    continue;
                };
                let rgba = img.to_rgba8();
                let (iw, ih) = rgba.dimensions();
                if iw == 0 || ih == 0 {
                    continue;
                }
                let mut rgb = image::RgbImage::new(iw, ih);
                let mut alpha = Vec::with_capacity((iw as usize) * (ih as usize));
                let mut has_alpha = false;
                for (px, rgba_px) in rgb.pixels_mut().zip(rgba.pixels()) {
                    let [r, g, b, a] = rgba_px.0;
                    alpha.push(a);
                    if a < 255 {
                        has_alpha = true;
                    }
                    *px = if a == 0 {
                        image::Rgb([255, 255, 255])
                    } else {
                        image::Rgb([r, g, b])
                    };
                }
                let mut jpg = Vec::new();
                if rgb
                    .write_with_encoder(JpegEncoder::new_with_quality(&mut jpg, 92))
                    .is_err()
                {
                    continue;
                }
                let mut img_dict = dictionary! {
                    "Type" => "XObject",
                    "Subtype" => "Image",
                    "Width" => iw as i64,
                    "Height" => ih as i64,
                    "ColorSpace" => "DeviceRGB",
                    "BitsPerComponent" => 8,
                    "Filter" => "DCTDecode",
                };
                if has_alpha {
                    let mut smask_stream = Stream::new(
                        dictionary! {
                            "Type" => "XObject",
                            "Subtype" => "Image",
                            "Width" => iw as i64,
                            "Height" => ih as i64,
                            "ColorSpace" => "DeviceGray",
                            "BitsPerComponent" => 8,
                        },
                        alpha,
                    );
                    let _ = smask_stream.compress();
                    let smask_id = doc.add_object(smask_stream);
                    img_dict.set("SMask", smask_id);
                }
                let xobj_id = doc.add_object(Stream::new(img_dict, jpg));
                let xname = format!("ImStamp{}_{item_idx}", xobj_id.0);
                add_xobject_to_page(&mut doc, page_id, &xname, xobj_id);
                let x = x_norm.clamp(0.0, 1.0) * pw;
                let w = w_norm.clamp(0.02, 1.0) * pw;
                let h = h_norm.clamp(0.02, 1.0) * ph;
                let y = (1.0 - y_norm.clamp(0.0, 1.0)) * ph - h;
                let ops = format!("q {w:.2} 0 0 {h:.2} {x:.2} {y:.2} cm /{xname} Do Q\n");
                append_content_stream(&mut doc, page_id, ops.into_bytes());
            }
            AnnotationItem::RedactionBox {
                x_norm,
                y_norm,
                w_norm,
                h_norm,
                ..
            } => {
                let x = x_norm.clamp(0.0, 1.0) * pw;
                let w = w_norm.clamp(0.01, 1.0) * pw;
                let h = h_norm.clamp(0.01, 1.0) * ph;
                let y = (1.0 - y_norm.clamp(0.0, 1.0)) * ph - h;
                let ops = format!("q 0 0 0 rg {x:.2} {y:.2} {w:.2} {h:.2} re f Q\n");
                append_content_stream(&mut doc, page_id, ops.into_bytes());
            }
        }
    }

    doc.save(output_path)
        .map_err(|e| format!("Failed to save annotated PDF: {e}"))?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::pdf::builder::build_pdf_from_images;
    use crate::state::{ExportConfig, PageSize};
    use image::{DynamicImage, Rgb, RgbImage};

    #[test]
    fn watermark_numbers_and_annotations_succeed() {
        let img = DynamicImage::ImageRgb8(RgbImage::from_pixel(100, 140, Rgb([240, 240, 240])));
        let bytes = build_pdf_from_images(
            &[img],
            &ExportConfig {
                page_size: PageSize::A4,
                jpeg_quality: 80,
            },
        )
        .unwrap();
        let dir = std::env::temp_dir();
        let inp = dir.join("bakwan_ann_in.pdf");
        let wm = dir.join("bakwan_ann_wm.pdf");
        let num = dir.join("bakwan_ann_num.pdf");
        let ann = dir.join("bakwan_ann_out.pdf");
        std::fs::write(&inp, bytes).unwrap();

        apply_watermark(
            &inp,
            &wm,
            &WatermarkConfig {
                text: "CONFIDENTIAL".to_string(),
                opacity: 0.35,
                angle_deg: 45.0,
                font_size: 48.0,
                color_rgb: [0.8, 0.1, 0.1],
                pages: None,
            },
        )
        .unwrap();

        apply_page_numbers(
            &wm,
            &num,
            &PageNumberConfig {
                position: PageNumberPosition::BottomCenter,
                format: "{n} / {total}".to_string(),
                start_number: 1,
                font_size: 10.0,
            },
        )
        .unwrap();

        apply_annotations(
            &num,
            &ann,
            &[AnnotationItem::Rect {
                page_index: 0,
                x_norm: 0.1,
                y_norm: 0.1,
                w_norm: 0.3,
                h_norm: 0.2,
                color_rgb: [1.0, 0.0, 0.0],
                stroke_width: 2.0,
                opacity: 0.9,
            }],
        )
        .unwrap();

        assert!(Document::load(&ann).is_ok());
        for p in [inp, wm, num, ann] {
            let _ = std::fs::remove_file(p);
        }
    }

    #[test]
    fn signature_stamp_with_alpha_writes_smask() {
        use image::{ImageFormat, Rgba, RgbaImage};
        use std::io::Cursor;

        let base = DynamicImage::ImageRgb8(RgbImage::from_pixel(100, 140, Rgb([255, 255, 255])));
        let bytes = build_pdf_from_images(
            &[base],
            &ExportConfig {
                page_size: PageSize::A4,
                jpeg_quality: 80,
            },
        )
        .unwrap();
        let dir = std::env::temp_dir();
        let inp = dir.join("bakwan_smask_in.pdf");
        let out = dir.join("bakwan_smask_out.pdf");
        std::fs::write(&inp, bytes).unwrap();

        let mut sig = RgbaImage::from_pixel(20, 10, Rgba([0, 0, 0, 0]));
        sig.put_pixel(10, 5, Rgba([17, 24, 39, 255]));
        let mut png_bytes = Vec::new();
        DynamicImage::ImageRgba8(sig)
            .write_to(&mut Cursor::new(&mut png_bytes), ImageFormat::Png)
            .unwrap();

        apply_annotations(
            &inp,
            &out,
            &[AnnotationItem::SignatureStamp {
                page_index: 0,
                x_norm: 0.5,
                y_norm: 0.5,
                w_norm: 0.2,
                h_norm: 0.1,
                png_bytes,
            }],
        )
        .unwrap();

        let saved = Document::load(&out).unwrap();
        let has_smask = saved.objects.values().any(|obj| match obj {
            Object::Stream(stream) => stream.dict.get(b"SMask").is_ok(),
            _ => false,
        });
        assert!(has_smask, "expected SMask on transparent SignatureStamp XObject");

        for p in [inp, out] {
            let _ = std::fs::remove_file(p);
        }
    }

    fn blank_pdf(pages: usize) -> Vec<u8> {
        let imgs: Vec<DynamicImage> = (0..pages)
            .map(|_| DynamicImage::ImageRgb8(RgbImage::from_pixel(50, 70, Rgb([255, 255, 255]))))
            .collect();
        build_pdf_from_images(
            &imgs,
            &ExportConfig {
                page_size: PageSize::A4,
                jpeg_quality: 80,
            },
        )
        .unwrap()
    }

    #[test]
    fn header_footer_expands_tokens_on_12_pages() {
        let dir = std::env::temp_dir();
        let inp = dir.join("bakwan_hf12_in.pdf");
        let out = dir.join("bakwan_hf12_out.pdf");
        std::fs::write(&inp, blank_pdf(12)).unwrap();
        apply_header_footer(
            &inp,
            &out,
            &HeaderFooterConfig {
                header_left: String::new(),
                header_center: "Page {n}/{total}".into(),
                header_right: String::new(),
                footer_left: String::new(),
                footer_center: String::new(),
                footer_right: "{n}/{total}".into(),
                font_size: 10.0,
            },
        )
        .unwrap();
        let saved = Document::load(&out).unwrap();
        let pages = saved.get_pages();
        assert_eq!(pages.len(), 12);
        let last = *pages.get(&12).unwrap();
        let content = saved.get_page_content(last);
        let text = String::from_utf8_lossy(&content);
        assert!(text.contains("(12/12)"), "expanded footer missing");
        assert!(text.contains("(Page 12/12)"), "expanded header missing");
        for p in [inp, out] {
            let _ = std::fs::remove_file(p);
        }
    }

    #[test]
    fn multi_pass_stamps_do_not_collide() {
        use image::{ImageFormat, Rgba, RgbaImage};
        use std::io::Cursor;

        let dir = std::env::temp_dir();
        let inp = dir.join("bakwan_mp_in.pdf");
        let mid = dir.join("bakwan_mp_mid.pdf");
        let out = dir.join("bakwan_mp_out.pdf");
        std::fs::write(&inp, blank_pdf(1)).unwrap();
        let mut png_bytes = Vec::new();
        DynamicImage::ImageRgba8(RgbaImage::from_pixel(8, 8, Rgba([10, 20, 30, 255])))
            .write_to(&mut Cursor::new(&mut png_bytes), ImageFormat::Png)
            .unwrap();
        let stamp = |kind_sig: bool| {
            if kind_sig {
                AnnotationItem::SignatureStamp {
                    page_index: 0,
                    x_norm: 0.1,
                    y_norm: 0.1,
                    w_norm: 0.2,
                    h_norm: 0.1,
                    png_bytes: png_bytes.clone(),
                }
            } else {
                AnnotationItem::ImageStamp {
                    page_index: 0,
                    x_norm: 0.5,
                    y_norm: 0.5,
                    w_norm: 0.2,
                    h_norm: 0.1,
                    png_bytes: png_bytes.clone(),
                }
            }
        };
        apply_annotations(&inp, &mid, &[stamp(true)]).unwrap();
        apply_annotations(&mid, &out, &[stamp(false)]).unwrap();

        let saved = Document::load(&out).unwrap();
        let page = *saved.get_pages().get(&1).unwrap();
        let (res, _) = saved.get_page_resources(page).unwrap();
        let xo = res.unwrap().get(b"XObject").unwrap();
        let xo = match xo {
            Object::Reference(id) => saved.get_dictionary(*id).unwrap(),
            o => o.as_dict().unwrap(),
        };
        let n = xo.iter().filter(|(k, _)| k.starts_with(b"ImStamp")).count();
        assert_eq!(n, 2, "stamp XObject names collided");
        for p in [inp, mid, out] {
            let _ = std::fs::remove_file(p);
        }
    }
}
