use std::collections::BTreeSet;
use std::path::PathBuf;

use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
pub enum EnhancePreset {
    Original,
    #[default]
    MagicColor,
    BwAdaptive,
    GrayscaleCrisp,
}

#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct EnhanceParams {
    pub preset: EnhancePreset,
    pub brightness: f32,
    pub contrast: f32,
    pub sharpness: f32,
    #[serde(default)]
    pub auto_enhance: bool,
    #[serde(default)]
    pub document_filter: bool,
    #[serde(default)]
    pub saturation: f32,
    #[serde(default)]
    pub exposure: f32,
    #[serde(default)]
    pub white_balance: f32,
    #[serde(default)]
    pub noise_reduction: f32,
    #[serde(default)]
    pub shadow_removal: bool,
    #[serde(default = "default_shadow_strength")]
    pub shadow_strength: f32,
    #[serde(default)]
    pub background_removal: bool,
}

fn default_shadow_strength() -> f32 {
    0.5
}

impl Default for EnhanceParams {
    fn default() -> Self {
        Self {
            preset: EnhancePreset::MagicColor,
            brightness: 0.0,
            contrast: 1.0,
            sharpness: 0.3,
            auto_enhance: false,
            document_filter: false,
            saturation: 0.0,
            exposure: 0.0,
            white_balance: 0.0,
            noise_reduction: 0.0,
            shadow_removal: false,
            shadow_strength: 0.5,
            background_removal: false,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Default, Serialize, Deserialize)]
pub enum PageSize {
    #[default]
    A4,
    Letter,
    FitToImage,
    Custom {
        width_mm: f32,
        height_mm: f32,
    },
}

#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct ExportConfig {
    pub page_size: PageSize,
    pub jpeg_quality: u8,
}

impl Default for ExportConfig {
    fn default() -> Self {
        Self {
            page_size: PageSize::A4,
            jpeg_quality: 85,
        }
    }
}

#[derive(Debug, Clone, PartialEq)]
pub struct ScannedPage {
    pub id: u64,
    pub path: PathBuf,
    pub name: String,
    pub raw_dims: (u32, u32),
    pub corners: [[f32; 2]; 4],
    pub rotation_deg: u16,
    pub params: EnhanceParams,
    pub scanned: bool,
    pub preview_dirty: bool,
    pub file_size_bytes: Option<u64>,
}

impl ScannedPage {
    pub fn new(id: u64, path: PathBuf, raw_dims: (u32, u32), corners: [[f32; 2]; 4]) -> Self {
        let name = path
            .file_name()
            .and_then(|n| n.to_str())
            .unwrap_or("image")
            .to_string();
        let file_size_bytes = std::fs::metadata(&path).ok().map(|m| m.len());
        Self {
            id,
            path,
            name,
            raw_dims,
            corners,
            rotation_deg: 0,
            params: EnhanceParams::default(),
            scanned: false,
            preview_dirty: false,
            file_size_bytes,
        }
    }
}

#[derive(Debug, Clone, Default)]
pub struct ScannerState {
    pub pages: Vec<ScannedPage>,
    pub selected: Option<usize>,
    pub show_enhanced: bool,
    pub export: ExportConfig,
    pub next_id: u64,
}

impl ScannerState {
    pub fn new() -> Self {
        Self {
            pages: Vec::new(),
            selected: None,
            show_enhanced: false,
            export: ExportConfig::default(),
            next_id: 1,
        }
    }

    pub fn alloc_id(&mut self) -> u64 {
        let id = self.next_id;
        self.next_id += 1;
        id
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct PdfSource {
    pub id: u64,
    pub path: PathBuf,
    pub name: String,
    pub page_count: usize,
    pub is_image_source: bool,
    pub file_size_bytes: Option<u64>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ToolkitPage {
    pub uid: u64,
    pub source_id: u64,
    pub source_page_index: usize,
    pub rotation_deg: u16,
}

#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct ToolkitSnapshot {
    pub pages: Vec<ToolkitPage>,
    pub selected: BTreeSet<usize>,
}

#[derive(Debug, Clone)]
pub struct UndoStack {
    undo: Vec<ToolkitSnapshot>,
    redo: Vec<ToolkitSnapshot>,
    limit: usize,
}

impl Default for UndoStack {
    fn default() -> Self {
        Self::new(64)
    }
}

impl UndoStack {
    pub fn new(limit: usize) -> Self {
        Self {
            undo: Vec::new(),
            redo: Vec::new(),
            limit: limit.max(1),
        }
    }

    pub fn push(&mut self, snapshot: ToolkitSnapshot) {
        self.redo.clear();
        if self.undo.len() == self.limit {
            self.undo.remove(0);
        }
        self.undo.push(snapshot);
    }

    pub fn undo(&mut self, current: ToolkitSnapshot) -> Option<ToolkitSnapshot> {
        let prev = self.undo.pop()?;
        self.redo.push(current);
        Some(prev)
    }

    pub fn redo(&mut self, current: ToolkitSnapshot) -> Option<ToolkitSnapshot> {
        let next = self.redo.pop()?;
        self.undo.push(current);
        Some(next)
    }

    pub fn can_undo(&self) -> bool {
        !self.undo.is_empty()
    }

    pub fn can_redo(&self) -> bool {
        !self.redo.is_empty()
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub enum SplitMode {
    EveryN(usize),
    CustomRanges(String),
    ExplodeAll,
}

impl Default for SplitMode {
    fn default() -> Self {
        Self::EveryN(1)
    }
}

#[derive(Debug, Clone, Default)]
pub struct ToolkitState {
    pub sources: Vec<PdfSource>,
    pub pages: Vec<ToolkitPage>,
    pub selected: BTreeSet<usize>,
    pub range_input: String,
    pub split_mode: SplitMode,
    pub undo_stack: UndoStack,
    pub next_source_id: u64,
    pub next_page_uid: u64,
}

impl ToolkitState {
    pub fn new() -> Self {
        Self {
            sources: Vec::new(),
            pages: Vec::new(),
            selected: BTreeSet::new(),
            range_input: String::new(),
            split_mode: SplitMode::default(),
            undo_stack: UndoStack::default(),
            next_source_id: 1,
            next_page_uid: 1,
        }
    }

    pub fn snapshot(&self) -> ToolkitSnapshot {
        ToolkitSnapshot {
            pages: self.pages.clone(),
            selected: self.selected.clone(),
        }
    }

    pub fn restore(&mut self, snapshot: ToolkitSnapshot) {
        self.pages = snapshot.pages;
        self.selected = snapshot.selected;
    }

    pub fn alloc_source_id(&mut self) -> u64 {
        let id = self.next_source_id;
        self.next_source_id += 1;
        id
    }

    pub fn alloc_page_uid(&mut self) -> u64 {
        let uid = self.next_page_uid;
        self.next_page_uid += 1;
        uid
    }
}

#[derive(Debug, Clone)]
pub struct AppState {
    pub scanner: ScannerState,
    pub toolkit: ToolkitState,
    pub pdfium_available: bool,
}

impl Default for AppState {
    fn default() -> Self {
        Self {
            scanner: ScannerState::new(),
            toolkit: ToolkitState::new(),
            pdfium_available: false,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn sample_snapshot(uids: &[u64], sel: &[usize]) -> ToolkitSnapshot {
        ToolkitSnapshot {
            pages: uids
                .iter()
                .map(|&uid| ToolkitPage {
                    uid,
                    source_id: 1,
                    source_page_index: uid as usize - 1,
                    rotation_deg: 0,
                })
                .collect(),
            selected: sel.iter().copied().collect(),
        }
    }

    #[test]
    fn undo_redo_roundtrip_and_branch_clear() {
        let mut stack = UndoStack::new(2);
        assert!(!stack.can_undo());
        assert!(!stack.can_redo());

        let s0 = sample_snapshot(&[1, 2], &[]);
        let s1 = sample_snapshot(&[1], &[0]);
        let s2 = sample_snapshot(&[2, 1], &[1]);

        stack.push(s0.clone());
        stack.push(s1.clone());
        assert!(stack.can_undo());
        assert!(!stack.can_redo());

        let u1 = stack.undo(s2.clone()).expect("first undo");
        assert_eq!(u1, s1);
        assert!(stack.can_redo());

        let r1 = stack.redo(u1).expect("redo");
        assert_eq!(r1, s2);

        let u1_again = stack.undo(r1).expect("second undo");
        stack.push(u1_again);
        assert!(!stack.can_redo());
    }

    #[test]
    fn undo_stack_respects_capacity_limit() {
        let mut stack = UndoStack::new(2);
        let s0 = sample_snapshot(&[1], &[]);
        let s1 = sample_snapshot(&[1, 2], &[]);
        let s2 = sample_snapshot(&[1, 2, 3], &[]);
        let current = sample_snapshot(&[1, 2, 3, 4], &[]);

        stack.push(s0);
        stack.push(s1.clone());
        stack.push(s2.clone());

        assert_eq!(stack.undo(current.clone()), Some(s2));
        assert_eq!(stack.undo(current.clone()), Some(s1));
        assert_eq!(stack.undo(current), None);
    }
}

