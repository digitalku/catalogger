//! Exclude from Index… and Include in Index, from the item menu: a pattern
//! added to (or taken from) the folder's disk, and the catalog brought in
//! line at once (`ops::exclude_folders`, `ops::include_folders`).

use super::App;
use super::browser::{ExcludeRules, Row};
use super::sidebar::group_digits;
use crate::db::{KIND_DIR, KIND_EXCLUDED};
use crate::exclude::escape;
use crate::ops::{self, ExcludePreview, Outcome};
use adw::prelude::*;
use std::collections::BTreeMap;
use std::rc::Rc;

/// Per disk, the patterns to add.
type Patterns = BTreeMap<i64, Vec<String>>;

/// Every selected item is an indexed folder, not a disk itself.
pub(super) fn can_exclude(rows: &[Row]) -> bool {
    !rows.is_empty() && rows.iter().all(|r| r.kind == KIND_DIR && r.id.is_some() && !r.rel.is_empty())
}

/// Every selected item is an excluded folder in the catalog.
pub(super) fn can_include(rows: &[Row]) -> bool {
    !rows.is_empty() && rows.iter().all(|r| r.kind == KIND_EXCLUDED && r.id.is_some())
}

/// The patterns for these folders: their paths, or (`by_name`) their names.
fn patterns(rows: &[Row], by_name: bool) -> Patterns {
    let mut out = Patterns::new();
    for r in rows {
        let p = escape(if by_name { &r.name } else { &r.rel });
        let v = out.entry(r.volume_id).or_default();
        if !v.contains(&p) {
            v.push(p);
        }
    }
    out
}

fn plural(n: i64, one: &str, many: &str) -> String {
    format!("{} {}", group_digits(n), if n == 1 { one } else { many })
}

/// The confirmation's text for one choice of scope.
fn body(rows: &[Row], pre: &ExcludePreview) -> String {
    let mut s = if pre.items == 0 {
        "Nothing inside is in the catalog.".to_string()
    } else {
        let mut s = format!(
            "{} inside {} removed from the catalog",
            plural(pre.items, "item", "items"),
            if pre.items == 1 { "is" } else { "are" }
        );
        if pre.marked > 0 {
            s += &format!(
                "; the tags, notes, ratings and sources of {} come back with Include in Index until Clean Up Catalog",
                plural(pre.marked, "of them", "of them")
            );
        }
        s.push('.');
        s
    };
    s += " The files on the disk are not touched.";
    let others = pre.folders.len().saturating_sub(rows.len()) as i64;
    if others > 0 {
        s += &format!(" {} of that name {} excluded too.", plural(others, "other folder", "other folders"), if others == 1 { "is" } else { "are" });
    }
    s += if rows.len() == 1 { " The folder stays listed, marked not indexed." } else { " The folders stay listed, marked not indexed." };
    s
}

impl App {
    fn exclude_preview(&self, pats: &Patterns) -> ExcludePreview {
        let st = self.state.borrow();
        let mut out = ExcludePreview::default();
        let Some(cat) = &st.catalog else { return out };
        for (v, p) in pats {
            if let Ok(pre) = ops::exclude_preview(&cat.conn, *v, p) {
                out.folders.extend(pre.folders);
                out.items += pre.items;
                out.marked += pre.marked;
            }
        }
        out
    }

    /// Exclude from Index…: asks first, as what is inside leaves the index.
    pub(super) fn exclude_selected(self: &Rc<Self>) {
        self.exclude_rows(self.selected_rows());
    }

    /// Exclude from Index… for one folder of a disk (`volume_id/rel`).
    pub(super) fn exclude_folder_at(self: &Rc<Self>, target: &str) {
        let Some((v, rel)) = target.split_once('/') else { return };
        let Ok(volume_id) = v.parse::<i64>() else { return };
        let entry = self.state.borrow().catalog.as_ref().and_then(|c| crate::db::entry_by_path(&c.conn, volume_id, rel).ok().flatten());
        match entry {
            Some(e) => self.exclude_rows(vec![Row::from_entry(e)]),
            None => self.toast("That folder is not in the catalog yet; try again in a moment"),
        }
    }

    fn exclude_rows(self: &Rc<Self>, rows: Vec<Row>) {
        if !can_exclude(&rows) {
            return;
        }
        let (by_path, by_name) = (patterns(&rows, false), patterns(&rows, true));
        let (pre_path, pre_name) = (self.exclude_preview(&by_path), self.exclude_preview(&by_name));
        let heading = match rows.as_slice() {
            [one] => format!("Exclude “{}”?", one.name),
            many => format!("Exclude {} Folders?", many.len()),
        };
        let d = adw::AlertDialog::new(Some(&heading), Some(&body(&rows, &pre_path)));
        let only = gtk::CheckButton::with_label(if rows.len() == 1 { "Only this folder" } else { "Only these folders" });
        let mut names: Vec<&str> = rows.iter().map(|r| r.name.as_str()).collect();
        names.sort_unstable();
        names.dedup();
        let every = gtk::CheckButton::with_label(&match names.as_slice() {
            [one] => format!("Every folder named “{one}” in this location"),
            _ => "Every folder with these names in its location".to_string(),
        });
        every.set_group(Some(&only));
        only.set_active(true);
        let choices = gtk::Box::new(gtk::Orientation::Vertical, 6);
        choices.append(&only);
        choices.append(&every);
        d.set_extra_child(Some(&choices));
        {
            let (d, rows) = (d.clone(), rows.clone());
            every.connect_toggled(move |b| d.set_body(&body(&rows, if b.is_active() { &pre_name } else { &pre_path })));
        }
        d.add_responses(&[("cancel", "Cancel"), ("exclude", "Exclude")]);
        d.set_response_appearance("exclude", adw::ResponseAppearance::Destructive);
        d.set_close_response("cancel");
        let weak = Rc::downgrade(self);
        d.connect_response(None, move |_, resp| {
            let Some(app) = weak.upgrade() else { return };
            if resp != "exclude" {
                return;
            }
            let pats = if every.is_active() { by_name.clone() } else { by_path.clone() };
            let Some(cat) = app.catalog_dir() else { return };
            let n = rows.len();
            let first = rows[0].name.clone();
            app.run_op_then(
                move || {
                    let mut out = Outcome::default();
                    for (v, p) in &pats {
                        out.merge(ops::exclude_folders(&cat, *v, p)?);
                    }
                    Ok(out)
                },
                move |app, out| {
                    app.apply_outcome(out, true);
                    app.toast(&if n == 1 { format!("“{first}” is excluded from the index") } else { format!("{n} folders are excluded from the index") });
                    app.offer_clean_up();
                },
            );
        });
        d.present(Some(&self.window));
    }

    /// Include in Index: the folder's own path pattern goes; a pattern that
    /// may match other folders is left to the exclude settings.
    pub(super) fn include_selected(self: &Rc<Self>) {
        let rows = self.selected_rows();
        if !can_include(&rows) {
            return;
        }
        // Per disk: the folders, and the patterns that go.
        let mut plan: BTreeMap<i64, (Vec<String>, Vec<String>)> = BTreeMap::new();
        let mut blocked = None;
        {
            let st = self.state.borrow();
            let Some(cat) = &st.catalog else { return };
            'rows: for r in &rows {
                let rules = ExcludeRules::load(&cat.conn, r.volume_id);
                let entry = plan.entry(r.volume_id).or_default();
                for (p, every) in rules.all_matching(&r.name, &r.rel) {
                    if every || p != escape(&r.rel) {
                        blocked = Some((r.clone(), p.to_string(), every));
                        break 'rows;
                    }
                    entry.1.push(p.to_string());
                }
                entry.0.push(r.rel.clone());
            }
        }
        if let Some((row, pattern, every)) = blocked {
            self.explain_pattern(&row, &pattern, every);
            return;
        }
        let Some(cat) = self.catalog_dir() else { return };
        let plan: Vec<(i64, Vec<String>, Vec<String>, bool)> = plan
            .into_iter()
            .map(|(v, (rels, pats))| (v, rels, pats, self.volume(v).is_some_and(|s| s.root.is_some())))
            .collect();
        let offline: Vec<String> = plan.iter().filter(|p| !p.3).filter_map(|p| self.volume(p.0)).map(|s| s.vol.name).collect();
        let n = rows.len();
        let first = rows[0].name.clone();
        self.run_op_then(
            move || {
                let mut out = Outcome::default();
                for (v, rels, pats, attached) in &plan {
                    out.merge(ops::include_folders(&cat, *v, rels, pats, *attached)?);
                }
                Ok(out)
            },
            move |app, out| {
                app.apply_outcome(out, true);
                let what = if n == 1 { format!("“{first}” is") } else { format!("{n} folders are") };
                app.toast(&match offline.as_slice() {
                    [] => format!("{what} indexed again"),
                    [disk] => format!("{what} included. Contents are indexed at the next scan of “{disk}”."),
                    _ => format!("{what} included. Contents are indexed at the next scan of their locations."),
                });
            },
        );
    }

    /// A folder kept out by a name pattern or one for every disk: taking
    /// that pattern away would index other folders too.
    fn explain_pattern(self: &Rc<Self>, row: &Row, pattern: &str, every: bool) {
        let body = if pattern == super::browser::HIDDEN_RULE {
            "It is a hidden folder (its name starts with a dot), and Exclude Hidden Folders is on in Preferences. Turning that off indexes every hidden folder.".to_string()
        } else {
            format!(
                "It matches {pattern}, set {}. Removing that pattern indexes every folder it matches, so change it in the exclude settings.",
                if every { "for every location" } else { "for this location" }
            )
        };
        let heading = if pattern == super::browser::HIDDEN_RULE { format!("“{}” Is a Hidden Folder", row.name) } else { format!("“{}” Is Excluded by a Pattern", row.name) };
        let d = adw::AlertDialog::new(Some(&heading), Some(&body));
        d.add_responses(&[("close", "Close"), ("settings", "Open Exclude Settings")]);
        d.set_response_appearance("settings", adw::ResponseAppearance::Suggested);
        d.set_default_response(Some("settings"));
        d.set_close_response("close");
        let weak = Rc::downgrade(self);
        let volume_id = row.volume_id;
        d.connect_response(None, move |_, resp| {
            if resp == "settings"
                && let Some(app) = weak.upgrade()
            {
                if every {
                    app.show_preferences();
                } else {
                    app.show_volume_properties(volume_id);
                }
            }
        });
        d.present(Some(&self.window));
    }
}
