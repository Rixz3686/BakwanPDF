use std::path::{Path, PathBuf};
use std::time::{SystemTime, UNIX_EPOCH};

use bakwan_core::state::EnhanceParams;
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct AppSettings {
    pub theme: String,
    pub language: String,
    pub default_export_dir: String,
    pub default_export_format: String,
    pub scanner_default_preset: String,
    pub ocr_lang: String,
    pub compression_preset: String,
    pub max_concurrency: usize,
    pub remember_history: bool,
}

impl Default for AppSettings {
    fn default() -> Self {
        Self {
            theme: "dark".to_string(),
            language: "id".to_string(),
            default_export_dir: String::new(),
            default_export_format: "pdf".to_string(),
            scanner_default_preset: "MagicColor".to_string(),
            ocr_lang: "eng".to_string(),
            compression_preset: "ebook".to_string(),
            max_concurrency: 2,
            remember_history: true,
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct RecentDocEntry {
    pub path: String,
    pub name: String,
    pub size_bytes: u64,
    pub modified_ts: u64,
    pub page_count: usize,
    pub sha256: String,
    #[serde(default)]
    pub thumb_key: Option<String>,
    pub favorite: bool,
    pub tags: Vec<String>,
    pub category: String,
    pub last_opened_ts: u64,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ProcessingHistoryEntry {
    pub id: String,
    pub kind: String,
    pub label: String,
    pub status: String,
    pub timestamp: u64,
    pub output_path: Option<String>,
    pub detail: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct CustomFilterPreset {
    pub id: String,
    pub name: String,
    pub params: EnhanceParams,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct WorkspaceData {
    pub recents: Vec<RecentDocEntry>,
    pub history: Vec<ProcessingHistoryEntry>,
    pub custom_presets: Vec<CustomFilterPreset>,
}

pub struct StoreManager {
    base_dir: PathBuf,
    pub settings: AppSettings,
    pub workspace: WorkspaceData,
}

fn now_ts() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_secs())
        .unwrap_or(0)
}

fn compute_sha256_short(path: &Path) -> String {
    let Ok(bytes) = std::fs::read(path) else {
        return String::new();
    };
    let mut hasher = Sha256::new();
    hasher.update(&bytes);
    format!("{:x}", hasher.finalize())
}

impl StoreManager {
    pub fn new(base_dir: PathBuf) -> Self {
        let mut mgr = Self {
            base_dir,
            settings: AppSettings::default(),
            workspace: WorkspaceData::default(),
        };
        mgr.load_from_disk();
        mgr
    }

    pub fn set_base_dir(&mut self, dir: PathBuf) {
        self.base_dir = dir;
        self.load_from_disk();
    }

    fn settings_path(&self) -> PathBuf {
        self.base_dir.join("settings.json")
    }

    fn workspace_path(&self) -> PathBuf {
        self.base_dir.join("workspace.json")
    }

    pub fn load_from_disk(&mut self) {
        if let Ok(raw) = std::fs::read_to_string(self.settings_path())
            && let Ok(parsed) = serde_json::from_str::<AppSettings>(&raw)
        {
            self.settings = parsed;
        }
        if let Ok(raw) = std::fs::read_to_string(self.workspace_path())
            && let Ok(parsed) = serde_json::from_str::<WorkspaceData>(&raw)
        {
            self.workspace = parsed;
        }
    }

    pub fn save_settings(&self) -> Result<(), String> {
        std::fs::create_dir_all(&self.base_dir)
            .map_err(|e| format!("Failed to create config dir: {e}"))?;
        let json = serde_json::to_string_pretty(&self.settings)
            .map_err(|e| format!("Serialize settings failed: {e}"))?;
        std::fs::write(self.settings_path(), json)
            .map_err(|e| format!("Write settings failed: {e}"))
    }

    pub fn save_workspace(&self) -> Result<(), String> {
        std::fs::create_dir_all(&self.base_dir)
            .map_err(|e| format!("Failed to create data dir: {e}"))?;
        let json = serde_json::to_string_pretty(&self.workspace)
            .map_err(|e| format!("Serialize workspace failed: {e}"))?;
        std::fs::write(self.workspace_path(), json)
            .map_err(|e| format!("Write workspace failed: {e}"))
    }

    pub fn add_recent(&mut self, path: &Path, page_count: usize, category: Option<String>) {
        if !self.settings.remember_history {
            return;
        }
        let path_str = path.to_string_lossy().to_string();
        let name = path
            .file_name()
            .and_then(|n| n.to_str())
            .unwrap_or("Document")
            .to_string();
        let meta = std::fs::metadata(path).ok();
        let size_bytes = meta.as_ref().map(|m| m.len()).unwrap_or(0);
        let modified_ts = meta
            .and_then(|m| m.modified().ok())
            .and_then(|t| t.duration_since(UNIX_EPOCH).ok())
            .map(|d| d.as_secs())
            .unwrap_or(0);
        let sha256 = if size_bytes <= 50 * 1024 * 1024 {
            compute_sha256_short(path)
        } else {
            String::new()
        };
        let thumb_key = thumb_cache_key(&sha256, modified_ts);

        let existing = self
            .workspace
            .recents
            .iter()
            .position(|r| r.path.eq_ignore_ascii_case(&path_str))
            .map(|idx| self.workspace.recents.remove(idx));

        let entry = RecentDocEntry {
            path: path_str,
            name,
            size_bytes,
            modified_ts,
            page_count,
            sha256,
            thumb_key,
            favorite: existing.as_ref().is_some_and(|e| e.favorite),
            tags: existing.as_ref().map(|e| e.tags.clone()).unwrap_or_default(),
            category: category
                .or_else(|| existing.map(|e| e.category))
                .unwrap_or_else(|| "Document".to_string()),
            last_opened_ts: now_ts(),
        };
        self.workspace.recents.insert(0, entry);
        self.workspace.recents.truncate(100);
        let _ = self.save_workspace();
    }

    pub fn push_history(
        &mut self,
        kind: &str,
        label: &str,
        status: &str,
        output_path: Option<String>,
        detail: Option<String>,
    ) {
        if !self.settings.remember_history {
            return;
        }
        self.workspace.history.insert(
            0,
            ProcessingHistoryEntry {
                id: uuid::Uuid::new_v4().to_string(),
                kind: kind.to_string(),
                label: label.to_string(),
                status: status.to_string(),
                timestamp: now_ts(),
                output_path,
                detail,
            },
        );
        self.workspace.history.truncate(200);
        let _ = self.save_workspace();
    }
}

impl Default for StoreManager {
    fn default() -> Self {
        Self::new(std::env::temp_dir().join("bakwanpdf_store"))
    }
}

pub fn thumb_cache_key(sha256: &str, modified_ts: u64) -> Option<String> {
    if sha256.len() < 16 {
        return None;
    }
    Some(format!("{}_{}", &sha256[..16], modified_ts))
}

pub fn save_thumb_if_missing(cache_dir: &Path, key: &str, png_bytes: &[u8]) {
    let thumbs_dir = cache_dir.join("thumbs");
    if std::fs::create_dir_all(&thumbs_dir).is_err() {
        return;
    }
    let target = thumbs_dir.join(format!("{key}.png"));
    if target.exists() {
        return;
    }
    let _ = std::fs::write(&target, png_bytes);

    if let Ok(entries) = std::fs::read_dir(&thumbs_dir) {
        let mut files: Vec<(std::time::SystemTime, PathBuf)> = entries
            .filter_map(Result::ok)
            .filter_map(|e| {
                let p = e.path();
                let mtime = e.metadata().ok()?.modified().ok()?;
                Some((mtime, p))
            })
            .collect();
        if files.len() > 200 {
            files.sort_by_key(|(t, _)| *t);
            let to_remove = files.len() - 200;
            for (_, path) in files.into_iter().take(to_remove) {
                let _ = std::fs::remove_file(path);
            }
        }
    }
}
