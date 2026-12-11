//! What Catalogger remembers between runs on this machine: the catalogs opened
//! recently and how the files are shown. Everything about a catalog itself is
//! kept inside the catalog folder.

use serde::{Deserialize, Serialize};
use std::collections::HashMap;
use std::path::{Path, PathBuf};

const MAX_RECENT: usize = 10;

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(default)]
pub struct Config {
    pub recent: Vec<PathBuf>,
    /// `grid` or `list`.
    pub view: String,
    pub width: i32,
    pub height: i32,
    /// The tabs left open in each catalog (by its folder), for next time.
    pub tabs: HashMap<String, SavedTabs>,
    /// Whether the inspector (the right pane) is shown.
    pub inspector: bool,
}

/// One tab as it is remembered: where it was, not its history.
#[derive(Clone, Debug, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct SavedTab {
    /// A folder of this disk, or (`None`) a search.
    pub volume_id: Option<i64>,
    pub rel: String,
    pub search: String,
    pub scope: u32,
    pub flat: bool,
    /// `filetype::TypeFilter::id`.
    pub filter: String,
}

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct SavedTabs {
    pub tabs: Vec<SavedTab>,
    pub selected: usize,
}

impl Default for Config {
    fn default() -> Self {
        Self { recent: Vec::new(), view: "grid".into(), width: 1100, height: 720, tabs: HashMap::new(), inspector: false }
    }
}

fn path() -> PathBuf {
    gtk::glib::user_config_dir().join("catalogger").join("settings.json")
}

impl Config {
    pub fn load() -> Self {
        std::fs::read_to_string(path())
            .ok()
            .and_then(|s| serde_json::from_str(&s).ok())
            .unwrap_or_default()
    }

    pub fn save(&self) {
        let p = path();
        if let Some(dir) = p.parent() {
            let _ = std::fs::create_dir_all(dir);
        }
        if let Ok(s) = serde_json::to_string_pretty(self) {
            let _ = std::fs::write(p, s);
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
