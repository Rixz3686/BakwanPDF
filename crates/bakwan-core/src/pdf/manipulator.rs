use std::collections::{HashMap, VecDeque};
use std::path::{Path, PathBuf};

use lopdf::{dictionary, Dictionary, Document, Object, ObjectId};

use crate::pdf::range::parse_page_ranges;
use crate::pdf::PdfSourceData;
use crate::state::ToolkitPage;

pub fn load_pdf_page_count(source: &PdfSourceData) -> Result<usize, String> {
    let doc = source.load_document()?;
    Ok(doc.get_pages().len())
}

struct InheritedPageAttrs {
    media_box: Option<Object>,
    crop_box: Option<Object>,
    resources: Option<Object>,
    rotate: i64,
}

fn resolve_inherited_attrs(doc: &Document, page_id: ObjectId) -> InheritedPageAttrs {
    let mut media_box = None;
    let mut crop_box = None;
    let mut resources = None;
    let mut rotate = None;

    let mut cur = Some(page_id);
    let mut depth = 0;
    while let Some(id) = cur {
        if depth > 64 {
            break;
        }
        depth += 1;
        let Ok(dict) = doc.get_dictionary(id) else {
            break;
        };
        if media_box.is_none()
            && let Ok(v) = dict.get(b"MediaBox")
        {
            media_box = Some(v.clone());
        }
        if crop_box.is_none()
            && let Ok(v) = dict.get(b"CropBox")
        {
            crop_box = Some(v.clone());
        }
        if resources.is_none()
            && let Ok(v) = dict.get(b"Resources")
        {
            resources = Some(v.clone());
        }
        if rotate.is_none()
            && let Ok(v) = dict.get(b"Rotate")
            && let Ok(deg) = v.as_i64()
        {
            rotate = Some(deg);
        }
        if media_box.is_some() && crop_box.is_some() && resources.is_some() && rotate.is_some() {
            break;
        }
        cur = dict
            .get(b"Parent")
            .ok()
            .and_then(|o| o.as_reference().ok());
    }

    InheritedPageAttrs {
        media_box,
        crop_box,
        resources,
        rotate: rotate.unwrap_or(0),
    }
}

fn remap_object(
    obj: &mut Object,
    src_doc: &Document,
    dst_doc: &mut Document,
    remap: &mut HashMap<ObjectId, ObjectId>,
    queue: &mut VecDeque<ObjectId>,
) {
    match obj {
        Object::Reference(id) => {
            if let Some(&new_id) = remap.get(id) {
                *id = new_id;
            } else if src_doc.objects.contains_key(id) {
                let new_id = dst_doc.new_object_id();
                remap.insert(*id, new_id);
                queue.push_back(*id);
                *id = new_id;
            }
        }
        Object::Array(arr) => {
            for item in arr.iter_mut() {
                remap_object(item, src_doc, dst_doc, remap, queue);
            }
        }
        Object::Dictionary(dict) => {
            remap_dict(dict, src_doc, dst_doc, remap, queue);
        }
        Object::Stream(stream) => {
            remap_dict(&mut stream.dict, src_doc, dst_doc, remap, queue);
        }
        _ => {}
    }
}

fn remap_dict(
    dict: &mut Dictionary,
    src_doc: &Document,
    dst_doc: &mut Document,
    remap: &mut HashMap<ObjectId, ObjectId>,
    queue: &mut VecDeque<ObjectId>,
) {
    for (_, val) in dict.iter_mut() {
        remap_object(val, src_doc, dst_doc, remap, queue);
    }
}

fn clone_page_into(
    src_doc: &Document,
    src_page_id: ObjectId,
    extra_rot_deg: u16,
    dst_doc: &mut Document,
    dst_pages_id: ObjectId,
) -> Result<ObjectId, String> {
    let inherited = resolve_inherited_attrs(src_doc, src_page_id);
    // Per-page remap isolates duplicated pages so each has independent /Rotate and /Parent.
    let mut remap: HashMap<ObjectId, ObjectId> = HashMap::new();
    let mut queue: VecDeque<ObjectId> = VecDeque::new();

    let dst_page_id = dst_doc.new_object_id();
    remap.insert(src_page_id, dst_page_id);
    queue.push_back(src_page_id);

    while let Some(src_id) = queue.pop_front() {
        let Some(src_obj) = src_doc.objects.get(&src_id) else {
            continue;
        };
        let mut cloned = src_obj.clone();
        let dst_id = remap[&src_id];

        if src_id == src_page_id
            && let Object::Dictionary(ref mut dict) = cloned
        {
            dict.remove(b"Parent");
            if !dict.has(b"MediaBox")
                && let Some(mb) = inherited.media_box.clone()
            {
                dict.set("MediaBox", mb);
            }
            if !dict.has(b"CropBox")
                && let Some(cb) = inherited.crop_box.clone()
            {
                dict.set("CropBox", cb);
            }
            if !dict.has(b"Resources")
                && let Some(res) = inherited.resources.clone()
            {
                dict.set("Resources", res);
            }

            let total_rot = (inherited.rotate + extra_rot_deg as i64).rem_euclid(360);
            if total_rot == 0 {
                dict.remove(b"Rotate");
            } else {
                dict.set("Rotate", Object::Integer(total_rot));
            }
        }

        remap_object(&mut cloned, src_doc, dst_doc, &mut remap, &mut queue);

        if src_id == src_page_id
            && let Object::Dictionary(ref mut dict) = cloned
        {
            dict.set("Parent", dst_pages_id);
        }

        dst_doc.objects.insert(dst_id, cloned);
    }

    Ok(dst_page_id)
}

fn clone_info_into(src_doc: &Document, dst_doc: &mut Document) {
    let Ok(info_ref) = src_doc.trailer.get(b"Info") else {
        return;
    };
    let Ok(src_info_id) = info_ref.as_reference() else {
        return;
    };
    let mut remap: HashMap<ObjectId, ObjectId> = HashMap::new();
    let mut queue: VecDeque<ObjectId> = VecDeque::new();
    let dst_info_id = dst_doc.new_object_id();
    remap.insert(src_info_id, dst_info_id);
    queue.push_back(src_info_id);

    while let Some(src_id) = queue.pop_front() {
        let Some(src_obj) = src_doc.objects.get(&src_id) else {
            continue;
        };
        let mut cloned = src_obj.clone();
        let dst_id = remap[&src_id];
        remap_object(&mut cloned, src_doc, dst_doc, &mut remap, &mut queue);
        dst_doc.objects.insert(dst_id, cloned);
    }

    dst_doc.trailer.set("Info", dst_info_id);
}

struct LoadedSource {
    doc: Document,
    page_ids: Vec<ObjectId>,
}

fn export_from_loaded(
    loaded: &HashMap<u64, LoadedSource>,
    pages: &[ToolkitPage],
    out_path: &Path,
) -> Result<(), String> {
    if pages.is_empty() {
        return Err("no pages to export".to_string());
    }

    let mut dst_doc = Document::with_version("1.5");
    let dst_pages_id = dst_doc.new_object_id();
    let mut dst_page_ids = Vec::with_capacity(pages.len());

    for page in pages {
        let src = loaded
            .get(&page.source_id)
            .ok_or_else(|| format!("missing source id {}", page.source_id))?;
        let &src_page_id = src.page_ids.get(page.source_page_index).ok_or_else(|| {
            format!(
                "page index {} out of bounds for source {} (has {} pages)",
                page.source_page_index,
                page.source_id,
                src.page_ids.len()
            )
        })?;
        let cloned_id = clone_page_into(
            &src.doc,
            src_page_id,
            page.rotation_deg,
            &mut dst_doc,
            dst_pages_id,
        )?;
        dst_page_ids.push(cloned_id);
    }

    if let Some(primary) = loaded.get(&pages[0].source_id) {
        clone_info_into(&primary.doc, &mut dst_doc);
    }

    let kids: Vec<Object> = dst_page_ids.iter().copied().map(Object::Reference).collect();
    let pages_dict = dictionary! {
        "Type" => "Pages",
        "Count" => dst_page_ids.len() as i64,
        "Kids" => kids,
    };
    dst_doc
        .objects
        .insert(dst_pages_id, Object::Dictionary(pages_dict));

    let catalog_id = dst_doc.add_object(dictionary! {
        "Type" => "Catalog",
        "Pages" => dst_pages_id,
    });
    dst_doc.trailer.set("Root", catalog_id);

    if let Some(parent) = out_path.parent()
        && !parent.as_os_str().is_empty()
    {
        std::fs::create_dir_all(parent)
            .map_err(|e| format!("failed to create output directory: {e}"))?;
    }
    dst_doc
        .save(out_path)
        .map(|_| ())
        .map_err(|e| format!("failed to save {}: {e}", out_path.display()))
}

pub fn export_assembled_pdf(
    sources: &[(u64, PdfSourceData)],
    pages: &[ToolkitPage],
    out_path: &Path,
) -> Result<(), String> {
    if pages.is_empty() {
        return Err("no pages to export".to_string());
    }

    let source_map: HashMap<u64, &PdfSourceData> =
        sources.iter().map(|(id, data)| (*id, data)).collect();
    let mut loaded: HashMap<u64, LoadedSource> = HashMap::new();

    for page in pages {
        if loaded.contains_key(&page.source_id) {
            continue;
        }
        let data = source_map
            .get(&page.source_id)
            .ok_or_else(|| format!("missing source id {}", page.source_id))?;
        let doc = data.load_document()?;
        let page_ids: Vec<ObjectId> = doc.get_pages().into_values().collect();
        loaded.insert(page.source_id, LoadedSource { doc, page_ids });
    }

    export_from_loaded(&loaded, pages, out_path)
}

fn make_pages_for_indices(indices: &[usize]) -> Vec<ToolkitPage> {
    indices
        .iter()
        .enumerate()
        .map(|(i, &page_idx)| ToolkitPage {
            uid: (i + 1) as u64,
            source_id: 1,
            source_page_index: page_idx,
            rotation_deg: 0,
        })
        .collect()
}

pub fn split_every_n(
    source: &PdfSourceData,
    n: usize,
    out_dir: &Path,
    base_name: &str,
) -> Result<Vec<PathBuf>, String> {
    if n == 0 {
        return Err("split chunk size must be >= 1".to_string());
    }
    let doc = source.load_document()?;
    let page_ids: Vec<ObjectId> = doc.get_pages().into_values().collect();
    let total = page_ids.len();
    if total == 0 {
        return Err("source PDF has 0 pages".to_string());
    }

    std::fs::create_dir_all(out_dir)
        .map_err(|e| format!("failed to create output directory: {e}"))?;

    let mut loaded = HashMap::new();
    loaded.insert(1, LoadedSource { doc, page_ids });

    let mut outputs = Vec::new();
    for (chunk_idx, start) in (0..total).step_by(n).enumerate() {
        let end = (start + n).min(total);
        let indices: Vec<usize> = (start..end).collect();
        let pages = make_pages_for_indices(&indices);
        let out_path = out_dir.join(format!("{base_name}_part_{:03}.pdf", chunk_idx + 1));
        export_from_loaded(&loaded, &pages, &out_path)?;
        outputs.push(out_path);
    }
    Ok(outputs)
}

pub fn split_by_ranges(
    source: &PdfSourceData,
    ranges: &[String],
    out_dir: &Path,
    base_name: &str,
) -> Result<Vec<PathBuf>, String> {
    if ranges.is_empty() {
        return Err("no ranges provided".to_string());
    }
    let doc = source.load_document()?;
    let page_ids: Vec<ObjectId> = doc.get_pages().into_values().collect();
    let total = page_ids.len();
    if total == 0 {
        return Err("source PDF has 0 pages".to_string());
    }

    std::fs::create_dir_all(out_dir)
        .map_err(|e| format!("failed to create output directory: {e}"))?;

    let mut loaded = HashMap::new();
    loaded.insert(1, LoadedSource { doc, page_ids });

    let mut outputs = Vec::new();
    for (idx, range_str) in ranges.iter().enumerate() {
        let indices = parse_page_ranges(range_str, total)?;
        if indices.is_empty() {
            return Err(format!("range '{range_str}' selected no pages"));
        }
        let pages = make_pages_for_indices(&indices);
        let out_path = out_dir.join(format!("{base_name}_range_{:03}.pdf", idx + 1));
        export_from_loaded(&loaded, &pages, &out_path)?;
        outputs.push(out_path);
    }
    Ok(outputs)
}

pub fn explode_pages(
    source: &PdfSourceData,
    out_dir: &Path,
    base_name: &str,
) -> Result<Vec<PathBuf>, String> {
    split_every_n(source, 1, out_dir, base_name)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::pdf::builder::image_to_single_page_pdf;
    use image::{DynamicImage, Rgb, RgbImage};
    use lopdf::Stream;
    use std::time::{SystemTime, UNIX_EPOCH};

    fn temp_dir(label: &str) -> PathBuf {
        let nanos = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap()
            .as_nanos();
        let dir = std::env::temp_dir().join(format!("pdftools_{label}_{nanos}"));
        std::fs::create_dir_all(&dir).unwrap();
        dir
    }

    fn synthetic_pdf(page_labels: &[&str], title: Option<&str>) -> Document {
        let mut doc = Document::with_version("1.5");
        let pages_id = doc.new_object_id();
        let font_id = doc.add_object(dictionary! {
            "Type" => "Font",
            "Subtype" => "Type1",
            "BaseFont" => "Helvetica",
        });

        let mut page_ids = Vec::new();
        for label in page_labels {
            let content = format!("BT /F1 18 Tf 72 720 Td ({label}) Tj ET");
            let content_id = doc.add_object(Stream::new(dictionary! {}, content.into_bytes()));
            let page_id = doc.add_object(dictionary! {
                "Type" => "Page",
                "Parent" => pages_id,
                "Contents" => content_id,
            });
            page_ids.push(page_id);
        }

        // Put MediaBox and Resources on /Pages to verify inheritance.
        let kids: Vec<Object> = page_ids.into_iter().map(Object::Reference).collect();
        doc.objects.insert(
            pages_id,
            Object::Dictionary(dictionary! {
                "Type" => "Pages",
                "Count" => kids.len() as i64,
                "Kids" => kids,
                "MediaBox" => vec![0.into(), 0.into(), 612.into(), 792.into()],
                "Resources" => dictionary! {
                    "Font" => dictionary! {
                        "F1" => font_id,
                    },
                },
            }),
        );

        let catalog_id = doc.add_object(dictionary! {
            "Type" => "Catalog",
            "Pages" => pages_id,
        });
        doc.trailer.set("Root", catalog_id);

        if let Some(t) = title {
            let info_id = doc.add_object(dictionary! {
                "Title" => Object::string_literal(t),
            });
            doc.trailer.set("Info", info_id);
        }

        doc
    }

    fn page_content_bytes(doc: &Document, page_id: ObjectId) -> Vec<u8> {
        doc.get_page_content(page_id)
    }

    fn page_rotate(doc: &Document, page_id: ObjectId) -> i64 {
        doc.get_dictionary(page_id)
            .unwrap()
            .get(b"Rotate")
            .and_then(|o| o.as_i64())
            .unwrap_or(0)
    }

    #[test]
    fn merge_cut_reorder_rotate_duplicate_and_insert_image() {
        let dir = temp_dir("manip_core");
        let doc1 = synthetic_pdf(&["A1", "A2", "A3"], Some("PrimaryDoc"));
        let doc2 = synthetic_pdf(&["B1", "B2"], None);
        let img = DynamicImage::ImageRgb8(RgbImage::from_pixel(100, 80, Rgb([10, 200, 30])));
        let img_pdf_bytes = image_to_single_page_pdf(&img, 85).unwrap();

        let sources = vec![
            (1, PdfSourceData::Document(Box::new(doc1))),
            (2, PdfSourceData::Document(Box::new(doc2))),
            (3, PdfSourceData::Bytes(img_pdf_bytes)),
        ];

        // Duplicate A1 with 90 vs 270, insert B2 rotated 180, insert image PDF, omit A2/A3/B1.
        let pages = vec![
            ToolkitPage { uid: 1, source_id: 1, source_page_index: 0, rotation_deg: 90 },
            ToolkitPage { uid: 2, source_id: 1, source_page_index: 0, rotation_deg: 270 },
            ToolkitPage { uid: 3, source_id: 2, source_page_index: 1, rotation_deg: 180 },
            ToolkitPage { uid: 4, source_id: 3, source_page_index: 0, rotation_deg: 0 },
        ];

        let out_path = dir.join("merged.pdf");
        export_assembled_pdf(&sources, &pages, &out_path).unwrap();

        let merged = Document::load(&out_path).unwrap();
        let merged_pages: Vec<ObjectId> = merged.get_pages().into_values().collect();
        assert_eq!(merged_pages.len(), 4);

        assert_eq!(page_rotate(&merged, merged_pages[0]), 90);
        assert_eq!(page_rotate(&merged, merged_pages[1]), 270);
        assert_eq!(page_rotate(&merged, merged_pages[2]), 180);
        assert_eq!(page_rotate(&merged, merged_pages[3]), 0);

        assert!(String::from_utf8_lossy(&page_content_bytes(&merged, merged_pages[0])).contains("(A1)"));
        assert!(String::from_utf8_lossy(&page_content_bytes(&merged, merged_pages[1])).contains("(A1)"));
        assert!(String::from_utf8_lossy(&page_content_bytes(&merged, merged_pages[2])).contains("(B2)"));

        // Verify inherited MediaBox and Resources were preserved.
        let p0 = merged.get_dictionary(merged_pages[0]).unwrap();
        assert!(p0.has(b"MediaBox"));
        assert!(p0.has(b"Resources"));

        // Verify /Info metadata preserved from primary source.
        let info_id = merged.trailer.get(b"Info").unwrap().as_reference().unwrap();
        let info = merged.get_dictionary(info_id).unwrap();
        assert!(info.has(b"Title"));

        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn split_every_n_ranges_and_explode() {
        let dir = temp_dir("manip_split");
        let doc = synthetic_pdf(&["P1", "P2", "P3", "P4", "P5"], None);
        let src = PdfSourceData::Document(Box::new(doc));
        assert_eq!(load_pdf_page_count(&src).unwrap(), 5);

        let every2 = split_every_n(&src, 2, &dir.join("every2"), "doc").unwrap();
        assert_eq!(every2.len(), 3);
        assert_eq!(load_pdf_page_count(&PdfSourceData::Path(every2[0].clone())).unwrap(), 2);
        assert_eq!(load_pdf_page_count(&PdfSourceData::Path(every2[2].clone())).unwrap(), 1);

        let by_range = split_by_ranges(
            &src,
            &["1, 3-4".to_string(), "5-end".to_string()],
            &dir.join("ranges"),
            "doc",
        )
        .unwrap();
        assert_eq!(by_range.len(), 2);
        assert_eq!(load_pdf_page_count(&PdfSourceData::Path(by_range[0].clone())).unwrap(), 3);
        assert_eq!(load_pdf_page_count(&PdfSourceData::Path(by_range[1].clone())).unwrap(), 1);

        let exploded = explode_pages(&src, &dir.join("explode"), "doc").unwrap();
        assert_eq!(exploded.len(), 5);
        for p in &exploded {
            assert_eq!(load_pdf_page_count(&PdfSourceData::Path(p.clone())).unwrap(), 1);
        }

        let _ = std::fs::remove_dir_all(&dir);
    }
}
