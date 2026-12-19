//! What Catalogger remembers between runs on this machine: the catalogs opened
//! recently, the window's size, apps and backup folders. How a catalog is
//! shown (view, zoom, columns, hidden files, tabs…) is kept in the catalog's
//! own folder (`catalog_settings`); a window works on those values here, and
//! this file keeps the last ones used, for a catalog opened the first time
//! and for the welcome page.

use serde::{Deserialize, Serialize};
use std::collections::HashMap;
use std::path::{Path, PathBuf};

const MAX_RECENT: usize = 10;

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(default)]
pub struct Config {
    pub recent: Vec<PathBuf>,
    /// `grid` or `list`: for folders, and (`search_view`, empty: the same)
    /// for search results.
    pub view: String,
    pub search_view: String,
    pub width: i32,
    pub height: i32,
    /// The tabs left open in each catalog (by its folder), for next time.
    pub tabs: HashMap<String, SavedTabs>,
    /// Whether the inspector (the right pane) is shown.
    pub inspector: bool,
    /// Where a new search looks: 0 every disk, 1 this disk, 2 this folder.
    pub search_in: u32,
    /// Whether search starts by itself a moment after typing (else on Enter).
    pub search_while_typing: bool,
    /// How tags ticked in the search bar's Tags menu are joined while fewer
    /// than two say it: Any (true) or All.
    pub tag_rule_any: bool,
    /// Identical Files shows only the sets it can act on now: two copies or
    /// more on attached disks.
    pub dupes_attached_only: bool,
    /// Zoom levels (`ui::zoom`): grid 0–5, list 0–3.
    pub grid_zoom: u32,
    pub list_zoom: u32,
    /// 1 once `list_zoom` counts Compact (2026-12-16); older files had
    /// Small at 0.
    #[serde(default)]
    pub zoom_rev: u32,
    /// Whether names starting with a dot are listed (Ctrl+H).
    pub show_hidden: bool,
    /// Whether search leaves out code files (Hide Code Files,
    /// `filetype::Category::Code`).
    pub hide_code: bool,
    /// Whether a folder in the grid shows some of its pictures.
    pub folder_covers: bool,
    /// Where each catalog (by its folder) was backed up last.
    pub backup_dirs: HashMap<String, PathBuf>,
    /// The app chosen in Catalogger per content type.
    pub default_apps: HashMap<String, ChosenApp>,
    /// The list view's columns shown besides Name (`ui::columns::OPTIONAL`).
    pub columns: Vec<String>,
    /// List column widths set by hand, by column title.
    pub column_widths: std::collections::BTreeMap<String, i32>,
    /// The catalog folder open in this window, whose own settings every
    /// save writes too (`catalog_settings::save_for`).
    #[serde(skip)]
    pub catalog: Option<PathBuf>,
    /// The sidebar's order of that catalog's locations (volume ids, top
    /// first), from and to its `settings.json`; empty: by name.
    #[serde(skip)]
    pub location_order: Vec<i64>,
    /// That catalog's tags put on last from the inspector (tag ids, newest
    /// first, `RECENT_TAGS` at most), from and to its `settings.json`.
    #[serde(skip)]
    pub recent_tags: Vec<i64>,
}

/// Recent tags kept (`Config::recent_tags`).
pub const RECENT_TAGS: usize = 8;

/// An app chosen with "Always use": its desktop id, and its name to show.
#[derive(Clone, Debug, Default, Serialize, Deserialize, PartialEq)]
#[serde(default)]
pub struct ChosenApp {
    pub id: String,
    pub name: String,
}

/// One tab as it is remembered: where it was, not its history.
#[derive(Clone, Debug, Default, Serialize, Deserialize, PartialEq)]
#[serde(default)]
pub struct SavedTab {
    /// A folder of this disk, or (`None`) a search.
    pub volume_id: Option<i64>,
    pub rel: String,
    /// A search (with `volume_id` and `rel` where it was made), if not empty.
    pub search: String,
    pub scope: u32,
    /// Show Subfolder Contents (saved as `flat` before it replaced Flat View).
    #[serde(alias = "flat")]
    pub subfolders: bool,
    /// `filetype::TypeFilter::id`.
    pub filter: String,
    /// The rating filter: files with this many stars or more (0: any).
    pub rating: u8,
    /// The Tags page (with `volume_id` and `rel` where it was opened).
    pub tags: bool,
    /// The Identical Files page (the same).
    pub dupes: bool,
}

#[derive(Clone, Debug, Default, Serialize, Deserialize, PartialEq)]
#[serde(default)]
pub struct SavedTabs {
    pub tabs: Vec<SavedTab>,
    pub selected: usize,
}

/// The list columns shown at first besides Name; Source is turned on from
/// the Columns menu.
pub const DEFAULT_COLUMNS: &[&str] = &["Size", "Modified", "Rating"];

impl Default for Config {
    fn default() -> Self {
        Self {
            recent: Vec::new(),
            view: "grid".into(),
            search_view: String::new(),
            width: 1100,
            height: 720,
            tabs: HashMap::new(),
            inspector: false,
            search_in: 0,
            search_while_typing: true,
            tag_rule_any: false,
            dupes_attached_only: false,
            grid_zoom: 1,
            list_zoom: 2,
            zoom_rev: 1,
            show_hidden: false,
            hide_code: false,
            folder_covers: true,
            backup_dirs: HashMap::new(),
            default_apps: HashMap::new(),
            location_order: Vec::new(),
            recent_tags: Vec::new(),
            columns: DEFAULT_COLUMNS.iter().map(|c| c.to_string()).collect(),
            column_widths: Default::default(),
            catalog: None,
        }
    }
}

thread_local! {
    /// Run after every save: the other windows take what they share
    /// (`ui::windows::share_config`).
    static ON_SAVE: std::cell::Cell<Option<fn(&Config)>> = const { std::cell::Cell::new(None) };
}

pub fn on_save(f: fn(&Config)) {
    ON_SAVE.with(|c| c.set(Some(f)));
}

fn path() -> PathBuf {
    gtk::glib::user_config_dir().join("catalogger").join("settings.json")
}

impl Config {
    pub fn load() -> Self {
        let mut cfg: Config = std::fs::read_to_string(path()).ok().and_then(|s| serde_json::from_str(&s).ok()).unwrap_or_default();
        if cfg.zoom_rev < 1 {
            // Compact came in before Small.
            cfg.list_zoom += 1;
            cfg.zoom_rev = 1;
        }
        cfg
    }

    /// The view of search results.
    pub fn search_view(&self) -> &str {
        if self.search_view.is_empty() { &self.view } else { &self.search_view }
    }

    pub fn save(&self) {
        let p = path();
        if let Some(dir) = p.parent() {
            let _ = std::fs::create_dir_all(dir);
        }
        if let Ok(s) = serde_json::to_string_pretty(self) {
            let _ = std::fs::write(p, s);
        }
        crate::catalog_settings::save_for(self);
        if let Some(f) = ON_SAVE.with(|c| c.get()) {
            f(self);
        }
    }

    /// Takes what all windows share from `other` (saved by another window):
    /// recent catalogs, saved tabs, backup folders, chosen apps and Search
    /// While Typing. What belongs to this window's catalog (views, zoom,
    /// columns, inspector, hidden and code files, covers, Search In, the Tags rule,
    /// Identical Files' Attached Disks Only, the location order, recent tags)
    /// and its size stay its own.
    pub fn adopt(&mut self, other: &Config) {
        let keep = (
            (self.view.clone(), self.search_view.clone(), self.width, self.height, self.inspector, self.grid_zoom, self.list_zoom),
            (self.show_hidden, self.columns.clone(), self.column_widths.clone(), self.folder_covers, self.search_in, self.tag_rule_any, self.dupes_attached_only),
            (self.catalog.clone(), self.tabs.clone()),
            (self.location_order.clone(), self.recent_tags.clone(), self.hide_code),
        );
        *self = other.clone();
        ((self.view, self.search_view, self.width, self.height, self.inspector, self.grid_zoom, self.list_zoom), (self.show_hidden, self.columns, self.column_widths, self.folder_covers, self.search_in, self.tag_rule_any, self.dupes_attached_only), (self.catalog, _), (self.location_order, self.recent_tags, self.hide_code)) = keep.clone();
        // This window's own catalog's tabs are its own; the others' come
        // from the other window.
        if let Some(c) = &keep.2.0 {
            let k = crate::catalog_settings::key(c);
            match keep.2.1.get(&k) {
                Some(t) => self.tabs.insert(k, t.clone()),
                None => self.tabs.remove(&k),
            };
        }
    }

    pub fn add_recent(&mut self, p: &Path) {
        self.recent.retain(|r| r != p);
        self.recent.insert(0, p.to_path_buf());
        self.recent.truncate(MAX_RECENT);
        self.save();
    }

    pub fn forget_recent(&mut self, p: &Path) {
        self.recent.retain(|r| r != p);
        self.tabs.remove(&p.to_string_lossy().into_owned());
        self.save();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn windows_share_settings() {
        // Two windows: one opens a catalog, the other changes its zoom and a
        // preference; the first then saves. Nothing of either is lost.
        let mut a = Config::default();
        let mut b = Config::default();
        a.recent.push("/cat/one".into());
        b.adopt(&a);
        b.grid_zoom = 3;
        b.search_while_typing = false;
        a.adopt(&b);
        assert_eq!(a.grid_zoom, 1, "a window's own zoom stays");
        assert!(!a.search_while_typing, "a preference is shared");
        assert_eq!(b.recent, vec![PathBuf::from("/cat/one")]);
    }

    /// Tabs saved before Show Subfolder Contents replaced Flat View keep it on.
    #[test]
    fn old_flat_tabs() {
        let t: SavedTab = serde_json::from_str(r#"{"rel": "Photos", "flat": true}"#).unwrap();
        assert!(t.subfolders);
        let t: SavedTab = serde_json::from_str(r#"{"rel": "Photos", "subfolders": true}"#).unwrap();
        assert!(t.subfolders);
    }
}
