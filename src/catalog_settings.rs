//! How a catalog is shown, kept in its own folder (`settings.json` beside
//! `catalogger.db`), so it goes wherever the folder goes: views, zoom,
//! columns, inspector, hidden files, covers, Search In, the Tags menu's rule,
//! the open tabs, the order of the locations and the tags used last. What the catalog stores (excludes, thumbnail kinds,
//! Identical Files) stays in its database; what belongs to the machine
//! (recent catalogs, window size, backup folders, apps) in `Config`.
//!
//! The window works on its `Config`; opening a catalog copies this file into
//! it (`apply_to`), and every `Config::save` writes it back (`from_config`).
//! Keys this build does not know are kept, so a newer build's settings
//! survive an older one.

use crate::config::{Config, SavedTabs};
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;
use std::path::Path;

pub const FILE: &str = "settings.json";

/// The zoom levels by name (`ui::zoom::GRID`, `LIST`): kept by name so
/// adding a level does not change a saved one.
pub const GRID_LEVELS: [&str; 6] = ["Small", "Medium", "Large", "Extra Large", "Huge", "Giant"];
pub const LIST_LEVELS: [&str; 4] = ["Compact", "Small", "Medium", "Large"];

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq)]
#[serde(default)]
pub struct CatalogSettings {
    pub version: u32,
    /// `grid` or `list`, for folders and for search.
    pub view: String,
    pub search_view: String,
    pub grid_zoom: String,
    pub list_zoom: String,
    /// The list columns shown besides Name, and widths set by hand.
    pub columns: Vec<String>,
    pub column_widths: BTreeMap<String, i32>,
    pub inspector: bool,
    pub show_hidden: bool,
    /// Search leaves out code files (missing: off).
    pub hide_code: bool,
    pub folder_covers: bool,
    pub search_in: u32,
    pub tag_rule_any: bool,
    pub dupes_attached_only: bool,
    pub tabs: SavedTabs,
    /// The sidebar's locations by volume id, top first (dragged there);
    /// empty or missing: by name. Ids not in it follow, by name.
    pub location_order: Vec<i64>,
    /// Tags put on last from the inspector (ids, newest first).
    pub recent_tags: Vec<i64>,
    /// Keys of another build, kept as they are.
    #[serde(flatten)]
    pub other: serde_json::Map<String, serde_json::Value>,
}

/// Missing keys read as a new catalog's (`Config::default`).
impl Default for CatalogSettings {
    fn default() -> Self {
        let cfg = Config::default();
        let mut s = Self::from_config(&cfg, Path::new(""), None);
        s.version = 0;
        // Missing: as the folders' view.
        s.search_view = String::new();
        s
    }
}

fn level_name(levels: &[&str], i: u32, fallback: usize) -> String {
    levels.get(i as usize).copied().unwrap_or(levels[fallback]).to_string()
}

fn level_index(levels: &[&str], name: &str, fallback: u32) -> u32 {
    levels.iter().position(|l| *l == name).map(|i| i as u32).unwrap_or(fallback)
}

impl CatalogSettings {
    /// The settings in `folder`, if it has them and they read.
    pub fn load(folder: &Path) -> Option<Self> {
        let text = std::fs::read_to_string(folder.join(FILE)).ok()?;
        match serde_json::from_str(&text) {
            Ok(s) => Some(s),
            Err(e) => {
                eprintln!("catalogger: {} not read: {e}", folder.join(FILE).display());
                None
            }
        }
    }

    /// Writes them into `folder` (beside, then renamed over, so a failure
    /// never leaves half a file). A folder that cannot be written (read-only
    /// media) is an error the caller may ignore.
    pub fn save(&self, folder: &Path) -> std::io::Result<()> {
        let text = serde_json::to_string_pretty(self).map_err(std::io::Error::other)?;
        let tmp = folder.join(format!("{FILE}.tmp"));
        std::fs::write(&tmp, text)?;
        std::fs::rename(&tmp, folder.join(FILE))
    }

    /// What `cfg` (a window's) holds for the catalog in `folder`, keeping
    /// the keys of `old` this build does not know.
    pub fn from_config(cfg: &Config, folder: &Path, old: Option<&CatalogSettings>) -> Self {
        Self {
            version: 1,
            view: cfg.view.clone(),
            search_view: cfg.search_view().to_string(),
            grid_zoom: level_name(&GRID_LEVELS, cfg.grid_zoom, 1),
            list_zoom: level_name(&LIST_LEVELS, cfg.list_zoom, 2),
            columns: cfg.columns.clone(),
            column_widths: cfg.column_widths.clone(),
            inspector: cfg.inspector,
            show_hidden: cfg.show_hidden,
            hide_code: cfg.hide_code,
            folder_covers: cfg.folder_covers,
            search_in: cfg.search_in,
            tag_rule_any: cfg.tag_rule_any,
            dupes_attached_only: cfg.dupes_attached_only,
            tabs: cfg.tabs.get(&key(folder)).cloned().unwrap_or_default(),
            location_order: cfg.location_order.clone(),
            recent_tags: cfg.recent_tags.clone(),
            other: old.map(|o| o.other.clone()).unwrap_or_default(),
        }
    }

    /// Puts them into a window's `cfg` for the catalog in `folder`.
    pub fn apply_to(&self, cfg: &mut Config, folder: &Path) {
        cfg.view = if self.view == "list" { "list".into() } else { "grid".into() };
        cfg.search_view = if self.search_view == "list" || self.search_view == "grid" { self.search_view.clone() } else { cfg.view.clone() };
        cfg.grid_zoom = level_index(&GRID_LEVELS, &self.grid_zoom, 1);
        cfg.list_zoom = level_index(&LIST_LEVELS, &self.list_zoom, 2);
        cfg.columns = self.columns.clone();
        cfg.column_widths = self.column_widths.clone();
        cfg.inspector = self.inspector;
        cfg.show_hidden = self.show_hidden;
        cfg.hide_code = self.hide_code;
        cfg.folder_covers = self.folder_covers;
        cfg.search_in = self.search_in.min(2);
        cfg.tag_rule_any = self.tag_rule_any;
        cfg.dupes_attached_only = self.dupes_attached_only;
        cfg.tabs.insert(key(folder), self.tabs.clone());
        cfg.location_order = self.location_order.clone();
        cfg.recent_tags = self.recent_tags.iter().copied().take(crate::config::RECENT_TAGS).collect();
    }
}

/// How `Config::tabs` names a catalog: its folder.
pub fn key(folder: &Path) -> String {
    folder.to_string_lossy().into_owned()
}

/// Writes the settings of the catalog `cfg` has open (`Config::catalog`),
/// keeping what the file holds that this build does not know. Quietly does
/// nothing where the folder cannot be written.
pub fn save_for(cfg: &Config) {
    let Some(folder) = &cfg.catalog else { return };
    if !folder.join(crate::catalog::DB_FILE).exists() {
        return;
    }
    let old = CatalogSettings::load(folder);
    let new = CatalogSettings::from_config(cfg, folder, old.as_ref());
    if old.as_ref() != Some(&new) {
        let _ = new.save(folder);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn round_trip_and_unknown_keys() {
        let tmp = tempfile::tempdir().unwrap();
        let folder = tmp.path();
        let mut cfg = Config { view: "list".into(), grid_zoom: 5, list_zoom: 0, show_hidden: true, ..Config::default() };
        cfg.search_view = "grid".into();
        cfg.column_widths.insert("Location".into(), 420);
        cfg.tabs.insert(key(folder), SavedTabs { tabs: vec![Default::default(), Default::default()], selected: 1 });
        cfg.location_order = vec![3, 1, 2];
        cfg.recent_tags = vec![7, 4];
        let s = CatalogSettings::from_config(&cfg, folder, None);
        assert_eq!((s.grid_zoom.as_str(), s.list_zoom.as_str()), ("Giant", "Compact"));
        s.save(folder).unwrap();
        // A newer build added a key: it stays.
        let mut v: serde_json::Value = serde_json::from_str(&std::fs::read_to_string(folder.join(FILE)).unwrap()).unwrap();
        v["future_thing"] = serde_json::json!(7);
        std::fs::write(folder.join(FILE), v.to_string()).unwrap();
        let back = CatalogSettings::load(folder).unwrap();
        let mut other = Config::default();
        back.apply_to(&mut other, folder);
        assert_eq!((other.view.as_str(), other.search_view.as_str(), other.grid_zoom, other.list_zoom), ("list", "grid", 5, 0));
        assert!(other.show_hidden);
        assert_eq!(other.column_widths["Location"], 420);
        assert_eq!(other.tabs[&key(folder)].tabs.len(), 2);
        assert_eq!(other.location_order, [3, 1, 2]);
        assert_eq!(other.recent_tags, [7, 4]);
        let again = CatalogSettings::from_config(&other, folder, Some(&back));
        again.save(folder).unwrap();
        assert_eq!(CatalogSettings::load(folder).unwrap().other["future_thing"], 7);
    }

    #[test]
    fn a_file_with_little_in_it() {
        let tmp = tempfile::tempdir().unwrap();
        std::fs::write(tmp.path().join(FILE), r#"{"view": "list", "list_zoom": "Nonsense"}"#).unwrap();
        let s = CatalogSettings::load(tmp.path()).unwrap();
        let mut cfg = Config::default();
        s.apply_to(&mut cfg, tmp.path());
        assert_eq!(cfg.view, "list");
        assert_eq!(cfg.search_view, "list", "missing: as the folders' view");
        assert_eq!(cfg.list_zoom, 2, "an unknown level: Medium");
        assert!(cfg.folder_covers, "missing: as in a new catalog");
    }
}
