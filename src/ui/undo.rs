//! Undo and Redo of file operations done in Catalogger (Ctrl+Z,
//! Ctrl+Shift+Z), as in Files: moves (and renames) go back, copies and new
//! items go to the Trash, items moved to the Trash come back. Each undo is
//! a step of its own the other way, which Redo runs: undoing a move is a
//! move back, undoing a copy trashes the copies (Redo puts them back from
//! the Trash).
//!
//! Five steps are kept, for this window's catalog and this run only. An
//! operation no Undo can bring back (Delete Permanently, a merge, a file
//! replaced) empties the history, so Ctrl+Z never skips over it. An item
//! changed since its step (moved, renamed, deleted, in Catalogger or
//! outside) is left alone; one whose old place is taken stays where it is.

use super::App;
use crate::ops::{self, Done};
use adw::prelude::*;
use std::path::{Path, PathBuf};
use std::rc::Rc;

/// How many steps back.
pub const DEPTH: usize = 5;

#[derive(Clone, Debug)]
pub struct Step {
    pub id: u64,
    /// What the owner did: "Move", "Copy", "Rename", "Move to Trash",
    /// "New Folder", "New File"; its undo step keeps it, for "Redo Move".
    pub label: String,
    pub kind: Kind,
}

#[derive(Clone, Debug)]
pub enum Kind {
    /// Items moved: undoing moves each from `to` back to `from`.
    Moved(Vec<Done>),
    /// Items made (copies, new items, items back from the Trash), with what
    /// they are: undoing moves them to the Trash.
    Made(Vec<(PathBuf, Option<(u64, u64)>)>),
    /// Items moved to the Trash at `since` (`ops::trash_stamp`), per
    /// location: undoing puts them back.
    Trashed { groups: Vec<(i64, Vec<String>)>, since: String },
}

impl Kind {
    fn is_empty(&self) -> bool {
        match self {
            Kind::Moved(v) => v.is_empty(),
            Kind::Made(v) => v.is_empty(),
            Kind::Trashed { groups, .. } => groups.iter().all(|g| g.1.is_empty()),
        }
    }
}

/// The history of one window: undo steps, the last one last, and redo steps.
#[derive(Default)]
pub struct History {
    pub undo: Vec<Step>,
    pub redo: Vec<Step>,
    next_id: u64,
    /// The toast offering Undo for a step, gone once that step is undone.
    pub toast: Option<(u64, adw::Toast)>,
}

impl History {
    fn new_id(&mut self) -> u64 {
        self.next_id += 1;
        self.next_id
    }

    /// A new operation's step: on top, the oldest past `DEPTH` dropped, and
    /// nothing left to redo.
    pub fn push(&mut self, label: &str, kind: Kind) -> Option<Step> {
        if kind.is_empty() {
            return None;
        }
        let step = Step { id: self.new_id(), label: label.to_string(), kind };
        self.undo.push(step.clone());
        let over = self.undo.len().saturating_sub(DEPTH);
        self.undo.drain(..over);
        self.redo.clear();
        Some(step)
    }

    pub fn clear(&mut self) {
        self.undo.clear();
        self.redo.clear();
    }
}

/// What a step needs attached: the locations (by id) it works in, and the
/// paths it touches (for those found by path).
fn paths_of(kind: &Kind) -> (Vec<i64>, Vec<PathBuf>) {
    match kind {
        Kind::Moved(v) => (Vec::new(), v.iter().flat_map(|d| [d.to.clone(), d.from.parent().map(Path::to_path_buf).unwrap_or_default()]).collect()),
        Kind::Made(v) => (Vec::new(), v.iter().map(|x| x.0.clone()).collect()),
        Kind::Trashed { groups, .. } => (groups.iter().map(|g| g.0).collect(), Vec::new()),
    }
}

/// The folder all `paths` are in, if one.
fn common_parent(paths: &[PathBuf]) -> Option<PathBuf> {
    let first = paths.first()?.parent()?.to_path_buf();
    paths.iter().all(|p| p.parent() == Some(first.as_path())).then_some(first)
}

/// "“name”" or "3 items".
fn what(paths: &[PathBuf]) -> String {
    match paths {
        [one] => format!("“{}”", one.file_name().map(|n| n.to_string_lossy()).unwrap_or_default()),
        _ => format!("{} items", super::sidebar::group_digits(paths.len() as i64)),
    }
}

impl App {
    /// Remembers a finished operation for Undo: a move's items (`cut`) or
    /// the items it made. One that overwrote or merged empties the history.
    pub(super) fn record_outcome(&self, label: &str, out: &ops::Outcome, cut: bool) -> Option<Step> {
        if out.lossy {
            self.clear_history();
            return None;
        }
        let kind = if cut { Kind::Moved(out.done.clone()) } else { Kind::Made(out.done.iter().map(|d| (d.to.clone(), d.ident)).collect()) };
        self.record_step(label, kind)
    }

    pub(super) fn record_step(&self, label: &str, kind: Kind) -> Option<Step> {
        let step = self.history.borrow_mut().push(label, kind);
        self.update_undo_actions();
        step
    }

    /// Forgets every step (another catalog, a location removed or taken
    /// over, an operation no Undo can bring back).
    pub(super) fn clear_history(&self) {
        self.history.borrow_mut().clear();
        self.update_undo_actions();
    }

    pub(super) fn update_undo_actions(&self) {
        let (u, r) = {
            let h = self.history.borrow();
            (!h.undo.is_empty(), !h.redo.is_empty())
        };
        let has_catalog = self.state.borrow().catalog.is_some();
        for (name, on) in [("undo", u), ("redo", r)] {
            if let Some(a) = self.window.lookup_action(name).and_downcast::<gtk::gio::SimpleAction>() {
                a.set_enabled(on && has_catalog);
            }
        }
    }

    /// "Undo Move", "Redo Rename": for the folder menu.
    pub(super) fn undo_labels(&self) -> (Option<String>, Option<String>) {
        let h = self.history.borrow();
        (h.undo.last().map(|s| format!("Undo {}", s.label)), h.redo.last().map(|s| format!("Redo {}", s.label)))
    }

    /// Ctrl+Z: the last step undone.
    pub(super) fn undo(self: &Rc<Self>) {
        if self.queue_if_busy(Box::new(|app| app.undo())) {
            return;
        }
        let Some(step) = self.history.borrow().undo.last().cloned() else { return };
        if self.step_waits(&step) {
            return;
        }
        self.history.borrow_mut().undo.pop();
        self.run_step(step, false);
    }

    /// Ctrl+Shift+Z: the last undo undone.
    pub(super) fn redo(self: &Rc<Self>) {
        if self.queue_if_busy(Box::new(|app| app.redo())) {
            return;
        }
        let Some(step) = self.history.borrow().redo.last().cloned() else { return };
        if self.step_waits(&step) {
            return;
        }
        self.history.borrow_mut().redo.pop();
        self.run_step(step, true);
    }

    /// A toast's Undo: its own step, wherever it is in the history now (or
    /// gone from it, when the history was emptied since).
    pub(super) fn undo_from_toast(self: &Rc<Self>, step: Step) {
        let again = step.clone();
        if self.queue_if_busy(Box::new(move |app| app.undo_from_toast(again))) {
            return;
        }
        if self.step_waits(&step) {
            return;
        }
        self.history.borrow_mut().undo.retain(|s| s.id != step.id);
        self.run_step(step, false);
    }

    /// Whether a step needs a location that is not attached (it stays in
    /// the history, and a toast says which).
    fn step_waits(&self, step: &Step) -> bool {
        let (ids, paths) = paths_of(&step.kind);
        let name = {
            let st = self.state.borrow();
            // A path under an attached location is there, whatever else was
            // last seen at that place.
            let attached = |p: &Path| st.volumes.iter().any(|a| a.root.as_ref().is_some_and(|r| p.starts_with(r)));
            let away = st.volumes.iter().find(|v| {
                v.root.is_none()
                    && (ids.contains(&v.vol.id) || paths.iter().any(|p| !v.vol.last_path.is_empty() && p.starts_with(&v.vol.last_path) && !attached(p)))
            });
            match away {
                Some(v) => v.vol.name.clone(),
                None => return false,
            }
        };
        self.toast(&format!("Attach “{name}” to undo this"));
        true
    }

    /// Runs `step` the other way (undo, or with `redo` a redo) in the
    /// operations box, and puts what undoes that on the other list.
    fn run_step(self: &Rc<Self>, step: Step, redo: bool) {
        let Some(cat) = self.catalog_dir() else { return };
        let roots: Vec<(i64, PathBuf)> = self.state.borrow().volumes.iter().filter_map(|v| Some((v.vol.id, v.root.clone()?))).collect();
        let dismiss = {
            let mut h = self.history.borrow_mut();
            match &h.toast {
                Some((id, _)) if *id == step.id => h.toast.take(),
                _ => None,
            }
        };
        if let Some((_, t)) = dismiss {
            t.dismiss();
        }
        let verb = if redo { "Redo" } else { "Undo" };
        let title = format!("{verb} {}", step.label);
        let kind = step.kind.clone();
        let r2 = roots.clone();
        // Trashing (undoing a copy or a new item) starts after this.
        let since = ops::trash_stamp();
        self.run_op_boxed(
            title.clone(),
            false,
            move |report, cancel| {
                let out = match &kind {
                    Kind::Moved(items) => {
                        let total = items.len() as u64;
                        let mut n = 0u64;
                        let mut last = String::new();
                        ops::move_back(
                            &cat,
                            &r2,
                            items,
                            &mut |name, _| {
                                if name != last {
                                    last = name.to_string();
                                    n += 1;
                                }
                                report(n.min(total), total, name);
                            },
                            cancel,
                        )
                    }
                    Kind::Made(items) => ops::trash_made(&cat, &r2, items, &mut |d, t, name| report(d, t, name), cancel),
                    Kind::Trashed { groups, since } => {
                        let mut out = ops::Outcome::default();
                        for (volume_id, rels) in groups {
                            let Some((_, root)) = r2.iter().find(|r| r.0 == *volume_id) else { continue };
                            report(0, 1, "");
                            out.merge(ops::untrash(&cat, *volume_id, root, rels, since));
                            for rel in rels {
                                let p = ops::abs_path(root, rel);
                                if let Some(id) = ops::ident(&p) {
                                    out.done.push(Done { from: p.clone(), to: p, ident: Some(id) });
                                }
                            }
                        }
                        out
                    }
                };
                Ok(out)
            },
            move |app, out| {
                // What undoes this run, and the items it left where.
                let (back, here, trashed): (Kind, Vec<PathBuf>, bool) = match &step.kind {
                    Kind::Moved(_) => (Kind::Moved(out.done.clone()), out.done.iter().map(|d| d.to.clone()).collect(), false),
                    Kind::Trashed { .. } => (Kind::Made(out.done.iter().map(|d| (d.to.clone(), d.ident)).collect()), out.done.iter().map(|d| d.to.clone()).collect(), false),
                    Kind::Made(_) => {
                        let mut groups: Vec<(i64, Vec<String>)> = Vec::new();
                        for d in &out.done {
                            if let Some(i) = ops::item_of(&roots, &d.to) {
                                match groups.iter_mut().find(|g| g.0 == i.volume_id) {
                                    Some(g) => g.1.push(i.rel),
                                    None => groups.push((i.volume_id, vec![i.rel])),
                                }
                            }
                        }
                        (Kind::Trashed { groups, since }, out.done.iter().map(|d| d.to.clone()).collect(), true)
                    }
                };
                {
                    let mut h = app.history.borrow_mut();
                    if !back.is_empty() {
                        let s = Step { id: h.new_id(), label: step.label.clone(), kind: back };
                        if redo {
                            h.undo.push(s);
                            let over = h.undo.len().saturating_sub(DEPTH);
                            h.undo.drain(..over);
                        } else {
                            h.redo.push(s);
                        }
                    }
                }
                let stopped = out.stopped;
                app.update_undo_actions();
                app.apply_outcome(out, true);
                if !here.is_empty() {
                    let place = if trashed {
                        " in the Trash".to_string()
                    } else {
                        common_parent(&here).and_then(|p| app.folder_name_of(&p)).map(|n| format!(" in “{n}”")).unwrap_or_default()
                    };
                    let head = if stopped { format!("Stopped: {title}") } else { title.clone() };
                    app.toast(&format!("{head}: {}{place}", what(&here)));
                    if !trashed {
                        app.select_paths(&here);
                    }
                } else if stopped {
                    app.toast(&format!("Stopped: {title}"));
                }
            },
        );
    }

    /// The name of a folder as the window shows it (a location's at its top).
    fn folder_name_of(&self, p: &Path) -> Option<String> {
        let st = self.state.borrow();
        if let Some(v) = st.volumes.iter().find(|v| v.root.as_deref() == Some(p)) {
            return Some(v.vol.name.clone());
        }
        p.file_name().map(|n| n.to_string_lossy().into_owned())
    }

    /// Selects the items at `paths` once the folder on screen, when they are
    /// in it, is listed again.
    fn select_paths(self: &Rc<Self>, paths: &[PathBuf]) {
        let Some(dir) = common_parent(paths) else { return };
        let Some(target) = self.current_target() else { return };
        if ops::abs_path(&target.root, &target.rel) != dir {
            return;
        }
        let ids: Vec<i64> = {
            let st = self.state.borrow();
            let Some(c) = &st.catalog else { return };
            paths
                .iter()
                .filter_map(|p| {
                    let rel = p.strip_prefix(&target.root).ok()?.to_string_lossy().into_owned();
                    crate::db::entry_by_path(&c.conn, target.volume_id, &rel).ok().flatten().map(|e| e.id)
                })
                .collect()
        };
        self.after_load(move |app| {
            for (i, id) in ids.iter().enumerate() {
                if i == 0 {
                    app.select_entry(*id);
                } else if let Some(pos) = app.state.borrow().positions.get(id).copied() {
                    app.br.selection.select_item(pos, false);
                }
            }
        });
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn made(n: usize) -> Kind {
        Kind::Made((0..n).map(|i| (PathBuf::from(format!("/x/{i}")), None)).collect())
    }

    #[test]
    fn five_steps_and_redo_cleared() {
        let mut h = History::default();
        assert!(h.push("Copy", made(0)).is_none(), "nothing done, nothing kept");
        for i in 0..7 {
            h.push(&format!("Copy {i}"), made(1));
        }
        assert_eq!(h.undo.len(), DEPTH);
        assert_eq!(h.undo[0].label, "Copy 2");
        h.redo.push(h.undo.pop().unwrap());
        assert_eq!(h.redo.len(), 1);
        h.push("Rename", made(1));
        assert!(h.redo.is_empty(), "a new operation: nothing to redo");
        let ids: Vec<u64> = h.undo.iter().map(|s| s.id).collect();
        assert!(ids.windows(2).all(|w| w[0] < w[1]));
    }

    #[test]
    fn toast_words() {
        assert_eq!(what(&[PathBuf::from("/a/b.txt")]), "“b.txt”");
        assert_eq!(what(&[PathBuf::from("/a/b"), PathBuf::from("/a/c")]), "2 items");
        assert_eq!(common_parent(&[PathBuf::from("/a/b"), PathBuf::from("/a/c")]), Some(PathBuf::from("/a")));
        assert_eq!(common_parent(&[PathBuf::from("/a/b"), PathBuf::from("/d/c")]), None);
    }
}
