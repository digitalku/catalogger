//! The question before a paste or drop whose names are taken in the target
//! folder: folders of one name merged (files of one name renamed, replaced
//! or skipped) or both kept with a free name (`ops::OnClash`).

use super::App;
use crate::db;
use crate::ops::{Clash, ClashKind, FileRule, OnClash};
use adw::prelude::*;
use gtk::glib;
use std::path::Path;
use std::rc::Rc;

/// The rules of the combo row, in its order.
const RULES: [(FileRule, &str); 3] = [(FileRule::Rename, "Rename"), (FileRule::Replace, "Replace"), (FileRule::Skip, "Skip")];

impl App {
    /// Asks what to do with the clashes (when any is two folders or two
    /// files; other clashes always keep both), then calls `then` with the
    /// answer. Cancel calls nothing.
    pub(super) fn ask_clash(self: &Rc<Self>, clashes: Vec<Clash>, to: &str, then: impl Fn(&Rc<App>, OnClash) + 'static) {
        let folders = clashes.iter().any(|c| c.kind == ClashKind::Folders);
        let files = clashes.iter().any(|c| c.kind == ClashKind::Files);
        if !folders && !files {
            then(self, OnClash::KeepBoth);
            return;
        }
        let heading = match clashes.as_slice() {
            [c] => format!("“{}” Already Exists in “{to}”", c.name),
            _ => format!("{} Items Already Exist in “{to}”", super::sidebar::group_digits(clashes.len() as i64)),
        };
        let free = |c: &Clash| free_name_like(&c.name);
        let d = if folders {
            let mut body = match clashes.as_slice() {
                [c] => format!("Merge puts what is in both folders together in one folder. Keep Both names the incoming one “{}”.", free(c)),
                _ => "Merge puts folders of one name together in one folder. Keep Both gives the incoming items free names, such as “Name (2)”.".to_string(),
            };
            if let [c] = clashes.as_slice()
                && let (Some(there), Some(coming)) = (self.describe(&c.dst), self.describe(&c.src))
            {
                body += &format!("\n\nIn “{to}”: {there}\nComing in: {coming}");
            }
            let d = adw::AlertDialog::new(Some(&heading), Some(&body));
            let combo = adw::ComboRow::builder().title("Files with the same name").model(&gtk::StringList::new(&RULES.map(|r| r.1))).build();
            combo.set_selected(0);
            let list = gtk::ListBox::new();
            list.add_css_class("boxed-list");
            list.set_selection_mode(gtk::SelectionMode::None);
            list.append(&combo);
            d.set_extra_child(Some(&list));
            d.add_responses(&[("cancel", "Cancel"), ("keep-both", "Keep Both"), ("merge", "Merge")]);
            d.set_response_appearance("merge", adw::ResponseAppearance::Suggested);
            d.set_default_response(Some("merge"));
            let weak = Rc::downgrade(self);
            d.connect_response(None, move |_, resp| {
                let Some(app) = weak.upgrade() else { return };
                match resp {
                    "merge" => then(&app, OnClash::Merge(RULES.get(combo.selected() as usize).map_or(FileRule::Rename, |r| r.0))),
                    "keep-both" => then(&app, OnClash::KeepBoth),
                    _ => {}
                }
            });
            d
        } else {
            let body = match clashes.as_slice() {
                [c] => format!("Replace overwrites the file there. Rename names the incoming one “{}”. Skip leaves it out.", free(c)),
                _ => "Replace overwrites the files there. Rename gives the incoming ones free names, such as “Name (2).jpg”. Skip leaves them out.".to_string(),
            };
            let d = adw::AlertDialog::new(Some(&heading), Some(&body));
            d.add_responses(&[("cancel", "Cancel"), ("skip", "Skip"), ("replace", "Replace"), ("rename", "Rename")]);
            d.set_response_appearance("replace", adw::ResponseAppearance::Destructive);
            d.set_response_appearance("rename", adw::ResponseAppearance::Suggested);
            d.set_default_response(Some("rename"));
            let weak = Rc::downgrade(self);
            d.connect_response(None, move |_, resp| {
                let Some(app) = weak.upgrade() else { return };
                let rule = match resp {
                    "skip" => FileRule::Skip,
                    "replace" => FileRule::Replace,
                    "rename" => FileRule::Rename,
                    _ => return,
                };
                then(&app, OnClash::Merge(rule));
            });
            d
        };
        d.set_close_response("cancel");
        d.present(Some(&self.window));
    }

    /// “3.2 GB, modified 2026-11-02 14:05” for an item of a cataloged disk.
    fn describe(&self, p: &Path) -> Option<String> {
        let item = self.item_for_path(p)?;
        let st = self.state.borrow();
        let e = db::entry_by_path(&st.catalog.as_ref()?.conn, item.volume_id, &item.rel).ok()??;
        let size = glib::format_size(e.size.max(0) as u64);
        let date = e.mtime.and_then(|t| glib::DateTime::from_unix_local(t).ok()).and_then(|d| d.format("%Y-%m-%d %H:%M").ok());
        Some(match date {
            Some(d) => format!("{size}, modified {d}"),
            None => size.to_string(),
        })
    }
}

/// The name Keep Both or Rename would most likely give (“Photos (2)”,
/// “a (2).jpg”, as `ops::free_name`), for the dialog's text.
fn free_name_like(name: &str) -> String {
    match name.rsplit_once('.') {
        Some((s, e)) if !s.is_empty() => format!("{s} (2).{e}"),
        _ => format!("{name} (2)"),
    }
}

#[cfg(test)]
mod tests {
    #[test]
    fn free_name_like() {
        assert_eq!(super::free_name_like("a.jpg"), "a (2).jpg");
        assert_eq!(super::free_name_like("Photos"), "Photos (2)");
        assert_eq!(super::free_name_like(".bashrc"), ".bashrc (2)");
    }
}
