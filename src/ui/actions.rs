//! The window's actions (`win.*`), their keyboard shortcuts, and when each is
//! available.

use super::{App, Listing, Location, Mode};
use crate::{db, ops};
use adw::prelude::*;
use gtk::{gio, glib};
use std::rc::Rc;

impl App {
    fn action(self: &Rc<Self>, name: &str, f: impl Fn(&Rc<App>) + 'static) {
        let a = gio::SimpleAction::new(name, None);
        let weak = Rc::downgrade(self);
        a.connect_activate(move |_, _| {
            if let Some(app) = weak.upgrade() {
                f(&app);
            }
        });
        self.window.add_action(&a);
    }

    fn int_action(self: &Rc<Self>, name: &str, f: impl Fn(&Rc<App>, i64) + 'static) {
        let a = gio::SimpleAction::new(name, Some(glib::VariantTy::INT64));
        let weak = Rc::downgrade(self);
        a.connect_activate(move |_, p| {
            if let (Some(app), Some(id)) = (weak.upgrade(), p.and_then(|p| p.get::<i64>())) {
                f(&app, id);
            }
        });
        self.window.add_action(&a);
    }

    fn set_enabled(&self, name: &str, on: bool) {
        if let Some(a) = self.window.lookup_action(name).and_downcast::<gio::SimpleAction>() {
            a.set_enabled(on);
        }
    }

    pub(super) fn setup_actions(self: &Rc<Self>) {
        self.action("about", |app| app.show_about());
        self.action("new-catalog", |app| app.choose_new_catalog());
        self.action("open-catalog", |app| app.choose_catalog());
        self.action("close-catalog", |app| app.close_catalog());
        self.action("preferences", |app| app.show_preferences());
        self.action("exclude-settings", |app| {
            let target = app.state.borrow().exclude_settings;
            match target {
                Some(Some(v)) => app.show_volume_properties(v),
                _ => app.show_preferences(),
            }
        });
        self.action("add-disk", |app| app.choose_disk());
        self.action("scan-all", |app| {
            let ids: Vec<i64> = app.state.borrow().volumes.iter().filter(|v| v.root.is_some()).map(|v| v.vol.id).collect();
            if ids.is_empty() {
                app.toast("No location of this catalog is attached");
            }
            for id in ids {
                app.queue_scan(id, String::new());
            }
        });
        self.int_action("volume-scan", |app, id| app.queue_scan(id, String::new()));
        self.int_action("volume-thumbs", |app, id| app.make_all_thumbs(id));
        self.int_action("unavailable", |_, _| {});
        self.int_action("volume-properties", |app, id| app.show_volume_properties(id));
        self.int_action("volume-remove", |app, id| app.confirm_remove_volume(id));
        self.int_action("volume-move-up", |app, id| app.step_location(id, -1));
        self.int_action("volume-move-down", |app, id| app.step_location(id, 1));
        self.action("scan-current", |app| {
            if let Some(v) = app.current_volume() {
                app.queue_scan(v.vol.id, String::new());
            }
        });
        self.action("scan-folder", |app| {
            let loc = app.state.borrow().location.clone();
            if let Location::Folder { volume_id, rel } = loc {
                app.queue_scan(volume_id, rel);
            }
        });
        self.action("scan-selected", |app| {
            for r in app.selected_rows() {
                if r.kind == crate::db::KIND_DIR && r.id.is_some() {
                    app.queue_scan(r.volume_id, r.rel.clone());
                }
            }
        });
        self.action("exclude", |app| app.exclude_selected());
        self.action("include", |app| app.include_selected());
        {
            // Show Hidden Files (Ctrl+H): a check item in the folder menus,
            // and a switch in Preferences.
            let a = gio::SimpleAction::new_stateful("show-hidden", None, &self.state.borrow().config.show_hidden.to_variant());
            a.connect_activate(|a, _| {
                let on = !a.state().and_then(|s| s.get::<bool>()).unwrap_or(false);
                a.change_state(&on.to_variant());
            });
            let weak = Rc::downgrade(self);
            a.connect_change_state(move |a, v| {
                let (Some(app), Some(on)) = (weak.upgrade(), v.and_then(|v| v.get::<bool>())) else { return };
                a.set_state(&on.to_variant());
                {
                    let mut st = app.state.borrow_mut();
                    st.config.show_hidden = on;
                    st.config.save();
                }
                app.reload_view();
            });
            self.window.add_action(&a);
        }
        {
            // Hide Code Files: a check item in the filter popover; search only.
            let a = gio::SimpleAction::new_stateful("hide-code", None, &self.state.borrow().config.hide_code.to_variant());
            a.connect_activate(|a, _| {
                let on = !a.state().and_then(|s| s.get::<bool>()).unwrap_or(false);
                a.change_state(&on.to_variant());
            });
            let weak = Rc::downgrade(self);
            a.connect_change_state(move |a, v| {
                let (Some(app), Some(on)) = (weak.upgrade(), v.and_then(|v| v.get::<bool>())) else { return };
                a.set_state(&on.to_variant());
                {
                    let mut st = app.state.borrow_mut();
                    st.config.hide_code = on;
                    st.config.save();
                }
                if app.state.borrow().mode == Mode::Search {
                    app.run_search();
                }
            });
            self.window.add_action(&a);
        }
        self.action("go-up", |app| app.go_up());
        self.action("go-back", |app| app.go_history(-1));
        self.action("go-forward", |app| app.go_history(1));
        self.int_action("go-history", |app, i| app.go_history_to(i.max(0) as usize));
        self.action("toggle-view", |app| app.toggle_view());
        self.action("reset-column-widths", |app| app.reset_column_widths());
        self.action("new-tab", |app| app.new_tab());
        self.action("close-tab", |app| app.close_current_tab());
        self.action("reopen-tab", |app| app.reopen_tab());
        self.action("open-in-new-tab", |app| app.open_selected_in_tabs());
        self.int_action("volume-new-tab", |app, id| app.open_in_new_tab(Location::Folder { volume_id: id, rel: String::new() }));
        self.action("search", |app| {
            let on = !app.br.search_bar.is_search_mode();
            app.br.search_bar.set_search_mode(on);
            if on {
                app.br.search_entry.grab_focus();
            }
        });
        self.action("open", |app| {
            let rows = app.selected_rows();
            match rows.as_slice() {
                [one] => app.activate_row(one),
                many => {
                    for r in many.iter().filter(|r| !r.is_folder_like()) {
                        app.open_row(r);
                    }
                }
            }
        });
        self.action("tags", |app| app.show_inspector());
        // Every row of the place, a paged list loaded whole first (`paging.rs`).
        self.action("select-all", |app| app.select_all_rows());
        self.action("review-dupes", |app| app.show_review(None));
        self.action("show-copies", |app| {
            let hash = app.selected_rows().first().and_then(|r| r.id).and_then(|id| {
                app.state.borrow().catalog.as_ref().and_then(|c| crate::db::dupe_hash_of(&c.conn, id))
            });
            if let Some(h) = hash {
                app.show_review(Some(h));
            }
        });
        self.int_action("tag-rename", |app, id| app.rename_tag(id));
        self.int_action("tag-delete", |app, id| app.confirm_delete_tag(id));
        {
            let a = gio::SimpleAction::new("tag-color", Some(glib::VariantTy::STRING));
            let weak = Rc::downgrade(self);
            a.connect_activate(move |_, p| {
                let (Some(app), Some(s)) = (weak.upgrade(), p.and_then(|p| p.get::<String>())) else { return };
                if let Some((id, color)) = s.split_once(':')
                    && let Ok(id) = id.parse()
                {
                    app.set_tag_color(id, color);
                }
            });
            self.window.add_action(&a);
        }
        self.action("open-with", |app| {
            if let [r] = app.selected_rows().as_slice() {
                app.launch_row(r, true);
            }
        });
        self.action("reveal", |app| {
            if let Some(r) = app.selected_rows().first() {
                let rel = ops::parent_rel(&r.rel).to_string();
                app.navigate(Location::Folder { volume_id: r.volume_id, rel });
                // The item shown, selected and in view, once listed (paging
                // towards it in a long folder).
                if let Some(id) = r.id {
                    app.after_load(move |app| app.select_entry(id));
                }
            }
        });
        self.action("show-in-files", |app| {
            if let Some(r) = app.selected_rows().first() {
                app.show_in_files(r.volume_id, &r.rel, true);
            }
        });
        self.action("show-folder-in-files", |app| {
            let loc = app.state.borrow().location.clone();
            if let Location::Folder { volume_id, rel } = loc {
                app.show_in_files(volume_id, &rel, false);
            }
        });
        // The selection's paths; with nothing selected, the open folder's
        // (Ctrl+Shift+C in a folder).
        self.action("copy-path", |app| {
            let rows = app.selected_rows();
            if rows.is_empty() {
                app.copy_folder_path();
            } else {
                app.copy_paths(rows.iter().map(|r| (r.volume_id, r.rel.clone())).collect());
            }
        });
        self.action("copy-folder-path", |app| app.copy_folder_path());
        self.action("copy", |app| app.to_clipboard(false));
        self.action("cut", |app| app.to_clipboard(true));
        self.action("paste", |app| {
            let Some(dest) = app.current_target() else {
                app.toast("Open a folder in an attached location to paste into");
                return;
            };
            // Catalogger's own Copy/Cut, or files another app copied (`clipboard.rs`).
            app.paste_clipboard(dest);
        });
        self.action("new-folder", |app| {
            let Some(dest) = app.current_target() else { return };
            app.ask_name("New Folder", "New Folder", "Create", move |app, name| {
                let Some(cat) = app.catalog_dir() else { return };
                let dest = dest.clone();
                app.run_op_then(
                    move || {
                        let mut out = ops::create_folder(&cat, dest.volume_id, &dest.root, &dest.rel, &name)?;
                        out.done.push(made(&dest, &name));
                        Ok(out)
                    },
                    |app, out| {
                        app.record_outcome("New Folder", &out, false);
                        app.apply_outcome(out, true);
                    },
                );
            });
        });
        self.action("new-file", |app| {
            let Some(dest) = app.current_target() else { return };
            app.ask_name("New File", "New File.txt", "Create", move |app, name| {
                let Some(cat) = app.catalog_dir() else { return };
                let dest = dest.clone();
                let rel = ops::join_rel(&dest.rel, ops::validate_name(&name).unwrap_or(&name));
                let d2 = dest.clone();
                app.run_op_then(
                    move || {
                        let mut out = ops::create_file(&cat, d2.volume_id, &d2.root, &d2.rel, &name)?;
                        out.done.push(made(&d2, &name));
                        Ok(out)
                    },
                    move |app, out| {
                        app.record_outcome("New File", &out, false);
                        let volume_id = dest.volume_id;
                        app.apply_outcome(out, true);
                        // The new file selected, so Enter opens it.
                        let id = app.state.borrow().catalog.as_ref().and_then(|c| db::entry_by_path(&c.conn, volume_id, &rel).ok().flatten()).map(|e| e.id);
                        if let Some(id) = id {
                            app.after_load(move |app| app.select_entry(id));
                        }
                    },
                );
            });
        });
        self.action("rename", |app| {
            let rows = app.selected_rows();
            let [row] = rows.as_slice() else { return };
            if !app.rows_allowed(&rows, super::protect::Op::Move) {
                return;
            }
            let Some(root) = app.volume(row.volume_id).and_then(|v| v.root) else { return };
            let row = row.clone();
            app.ask_name(&format!("Rename “{}”", row.name), &row.name.clone(), "Rename", move |app, name| {
                let Some(cat) = app.catalog_dir() else { return };
                let (root, row) = (root.clone(), row.clone());
                app.run_op_then(
                    move || {
                        let mut out = ops::rename(&cat, row.volume_id, &root, &row.rel, &name)?;
                        let from = ops::abs_path(&root, &row.rel);
                        let to = from.with_file_name(ops::validate_name(&name).unwrap_or(&name));
                        if from != to {
                            out.done.push(ops::Done { from, ident: ops::ident(&to), to });
                        }
                        Ok(out)
                    },
                    |app, out| {
                        app.record_outcome("Rename", &out, true);
                        app.apply_outcome(out, true);
                    },
                );
            });
        });
        self.action("undo", |app| app.undo());
        self.action("redo", |app| app.redo());
        self.action("trash", |app| app.confirm_remove(false));
        self.action("delete", |app| app.confirm_remove(true));

        // Keys that act on files only while the file view has the focus, so
        // typing in the search entry keeps Ctrl+C or Delete for itself.
        let local = gtk::ShortcutController::new();
        for (accel, action) in [
            ("<Control>c", "win.copy"),
            ("<Control>x", "win.cut"),
            ("<Control>v", "win.paste"),
            ("Delete", "win.trash"),
            ("KP_Delete", "win.trash"),
            ("<Shift>Delete", "win.delete"),
            ("F2", "win.rename"),
            ("BackSpace", "win.go-up"),
            ("<Control><Shift>c", "win.copy-path"),
            ("<Control>z", "win.undo"),
            ("<Control><Shift>z", "win.redo"),
        ] {
            local.add_shortcut(gtk::Shortcut::new(gtk::ShortcutTrigger::parse_string(accel), Some(gtk::NamedAction::new(action))));
        }
        self.br.stack.add_controller(local);
        // Ahead of the views, which would take Ctrl+Enter as Enter.
        let early = gtk::ShortcutController::new();
        early.set_propagation_phase(gtk::PropagationPhase::Capture);
        for accel in ["<Control>Return", "<Control>KP_Enter"] {
            early.add_shortcut(gtk::Shortcut::new(gtk::ShortcutTrigger::parse_string(accel), Some(gtk::NamedAction::new("win.open-in-new-tab"))));
        }
        // Ahead of the views' own Select All, which only sees the rows held.
        early.add_shortcut(gtk::Shortcut::new(gtk::ShortcutTrigger::parse_string("<Control>a"), Some(gtk::NamedAction::new("win.select-all"))));
        self.br.stack.add_controller(early);

        if let Some(app) = self.window.application() {
            for (action, accels) in [
                ("win.search", &["<Control>f"][..]),
                ("win.go-up", &["<Alt>Up"]),
                ("win.go-back", &["<Alt>Left"]),
                ("win.go-forward", &["<Alt>Right"]),
                ("win.new-folder", &["<Control><Shift>n"]),
                ("win.new-file", &["<Control><Alt>n"]),
                ("win.scan-folder", &["F5"]),
                ("win.open-catalog", &["<Control>o"]),
                ("win.preferences", &["<Control>comma"]),
                ("win.add-disk", &["<Control>d"]),
                ("win.toggle-view", &["<Control>1"]),
                ("win.subfolders", &["<Control>b"]),
                ("win.inspector", &["<Control>i"]),
                ("win.show-hidden", &["<Control>h"]),
                ("win.new-tab", &["<Control>t"]),
                ("win.close-tab", &["<Control>w"]),
                ("win.reopen-tab", &["<Control><Shift>t"]),
            ] {
                app.set_accels_for_action(action, accels);
            }
        }
        self.update_actions();
    }

    fn to_clipboard(self: &Rc<Self>, cut: bool) {
        let op = if cut { super::protect::Op::Move } else { super::protect::Op::Copy };
        if !self.rows_allowed(&self.selected_rows(), op) {
            return;
        }
        let mut paths = Vec::new();
        for r in self.selected_rows() {
            let Some(root) = self.volume(r.volume_id).and_then(|v| v.root) else {
                self.toast("Only files in an attached location can be copied or moved");
                return;
            };
            paths.push(ops::abs_path(&root, &r.rel));
        }
        if paths.is_empty() {
            return;
        }
        let n = paths.len();
        self.files_to_desktop(&paths, cut);
        super::windows::set_clipboard(Some((paths, cut)));
        let what = if n == 1 { "1 item".to_string() } else { format!("{n} items") };
        self.toast(&format!("{what} ready to {}. Open a folder and paste.", if cut { "move" } else { "copy" }));
        self.update_actions();
    }

    /// Move to Trash trashes at once, as Files does: the items can come back
    /// from the Trash, and their tags and notes with them (until Clean Up
    /// Catalog); its toast offers Undo. Delete Permanently asks first,
    /// saying what the catalog loses with the files.
    fn confirm_remove(self: &Rc<Self>, permanently: bool) {
        let rows = self.selected_rows();
        if rows.is_empty() || !self.rows_allowed(&rows, super::protect::Op::Remove) {
            return;
        }
        if !permanently {
            self.remove_rows(rows, false);
            return;
        }
        // Items inside folders, and those with tags, a note, a rating or a source.
        let (inside, marked) = {
            let st = self.state.borrow();
            let Some(c) = &st.catalog else { return };
            rows.iter().fold((0i64, 0i64), |(i, m), r| {
                let own = i64::from(!r.tags.is_empty() || r.note.is_some() || r.rating.is_some() || r.source.is_some());
                let (below, below_marked) = if r.is_dir() && r.id.is_some() { crate::db::count_below_marked(&c.conn, r.volume_id, &r.rel).unwrap_or((0, 0)) } else { (0, 0) };
                (i + below, m + own + below_marked)
            })
        };
        let digits = super::sidebar::group_digits;
        let n = rows.len();
        let what = if n == 1 { format!("“{}”", rows[0].name) } else { format!("{} Items", digits(n as i64)) };
        let mut body = "They are deleted from the disk and cannot be brought back.".to_string();
        if inside > 0 {
            body += &format!(" The folders hold {} {}.", digits(inside), if inside == 1 { "item" } else { "items" });
        }
        if marked > 0 {
            body += &format!(
                " {} {} tags, notes, ratings or sources. These are removed from the catalog with them.",
                if marked == 1 { "One of them".to_string() } else { format!("{} of them", digits(marked)) },
                if marked == 1 { "has" } else { "have" },
            );
        }
        let d = adw::AlertDialog::new(Some(&format!("Delete {what} Permanently?")), Some(&body));
        d.add_responses(&[("cancel", "Cancel"), ("delete", "Delete Permanently")]);
        d.set_default_response(Some("cancel"));
        d.set_response_appearance("delete", adw::ResponseAppearance::Destructive);
        d.set_close_response("cancel");
        let weak = Rc::downgrade(self);
        d.connect_response(None, move |_, resp| {
            if resp == "delete"
                && let Some(app) = weak.upgrade()
            {
                app.remove_rows(rows.clone(), true);
            }
        });
        d.present(Some(&self.window));
    }

    /// Trash or delete these rows (one disk's), in the operations box.
    fn remove_rows(self: &Rc<Self>, rows: Vec<super::browser::Row>, permanently: bool) {
        if !self.rows_allowed(&rows, super::protect::Op::Remove) {
            return;
        }
        let Some(first) = rows.first() else { return };
        let volume_id = first.volume_id;
        let Some(root) = self.volume(volume_id).and_then(|v| v.root) else { return };
        let rels: Vec<String> = rows.iter().filter(|r| r.volume_id == volume_id).map(|r| r.rel.clone()).collect();
        let Some(cat) = self.catalog_dir() else { return };
        let first_name = first.name.clone();
        let all = rels.clone();
        let n = rels.len();
        let title = match (n, permanently) {
            (1, false) => format!("Moving “{first_name}” to the Trash"),
            (1, true) => format!("Deleting “{first_name}”"),
            (n, false) => format!("Moving {} items to the Trash", super::sidebar::group_digits(n as i64)),
            (n, true) => format!("Deleting {} items", super::sidebar::group_digits(n as i64)),
        };
        let again = (rows.clone(), permanently);
        if self.queue_if_busy(Box::new(move |app| app.remove_rows(again.0, again.1))) {
            return;
        }
        let since = ops::trash_stamp();
        self.run_op_boxed(
            title,
            false,
            move |report, cancel| Ok(ops::trash_with(&cat, volume_id, &root, &rels, permanently, &mut |d, t, name| report(d, t, name), cancel)),
            move |app, mut out| {
                let errors = std::mem::take(&mut out.errors);
                let stopped = out.stopped;
                let done = all.iter().filter(|r| !ops::abs_path(&app.volume(volume_id).and_then(|v| v.root).unwrap_or_default(), r).exists()).count();
                app.apply_outcome(out, false);
                let verb = if permanently { "deleted" } else { "moved to the Trash" };
                let text = if stopped {
                    format!("Stopped: {done} of {} items {verb}", all.len())
                } else if all.len() == 1 {
                    format!("“{first_name}” {verb}")
                } else {
                    format!("{} items {verb}", super::sidebar::group_digits(done as i64))
                };
                if permanently && (done > 0 || stopped) {
                    // Nothing brings these back: no Undo may skip over them.
                    app.clear_history();
                }
                if done > 0 && !permanently {
                    let gone: Vec<String> = all.iter().filter(|r| !ops::abs_path(&app.volume(volume_id).and_then(|v| v.root).unwrap_or_default(), r).exists()).cloned().collect();
                    let step = app.record_step("Move to Trash", super::undo::Kind::Trashed { groups: vec![(volume_id, gone)], since: since.clone() });
                    app.toast_undo(&text, step);
                } else if done > 0 || stopped {
                    app.toast(&text);
                }
                if errors.is_empty() {
                    return;
                }
                if permanently {
                    app.error("Some Items Could Not Be Deleted", &ops::summarize(&errors));
                    return;
                }
                // Disks without a trash (some removable or network ones):
                // offer to delete instead, for the items that stayed.
                let left: Vec<String> = all.iter().filter(|r| ops::abs_path(&app.volume(volume_id).and_then(|v| v.root).unwrap_or_default(), r).exists()).cloned().collect();
                if left.is_empty() {
                    app.error("Some Items Could Not Be Moved to the Trash", &ops::summarize(&errors));
                    return;
                }
                let body = format!("{}\n\nDelete them permanently instead? This cannot be undone.", ops::summarize(&errors));
                app.confirm("Could Not Move to the Trash", &body, "Delete Permanently", move |app| {
                    let (Some(cat), Some(root)) = (app.catalog_dir(), app.volume(volume_id).and_then(|v| v.root)) else { return };
                    let left = left.clone();
                    app.clear_history();
                    app.run_op(move || Ok(ops::trash(&cat, volume_id, &root, &left, true)));
                });
            },
        );
    }

    /// A toast after an operation, with Undo when it has a step: the same
    /// as Ctrl+Z for that step (`undo.rs`), gone once the step is undone.
    pub(super) fn toast_undo(self: &Rc<Self>, text: &str, step: Option<super::undo::Step>) {
        let Some(step) = step else {
            self.toast(text);
            return;
        };
        let t = adw::Toast::builder().title(text).button_label("Undo").priority(adw::ToastPriority::High).timeout(8).build();
        let id = step.id;
        let weak = Rc::downgrade(self);
        t.connect_button_clicked(move |_| {
            if let Some(app) = weak.upgrade() {
                app.undo_from_toast(step.clone());
            }
        });
        let w2 = Rc::downgrade(self);
        t.connect_dismissed(move |_| {
            if let Some(app) = w2.upgrade() {
                let mut h = app.history.borrow_mut();
                if h.toast.as_ref().is_some_and(|x| x.0 == id) {
                    h.toast = None;
                }
            }
        });
        self.history.borrow_mut().toast = Some((id, t.clone()));
        self.toasts.add_toast(t);
    }

    /// Copies the open folder's path (a folder, not search).
    fn copy_folder_path(self: &Rc<Self>) {
        let loc = {
            let st = self.state.borrow();
            (st.mode == Mode::Browse).then(|| st.location.clone())
        };
        if let Some(Location::Folder { volume_id, rel }) = loc {
            self.copy_paths(vec![(volume_id, rel)]);
        }
    }

    /// The full path of an item: under where its disk is attached, else
    /// where it was last.
    pub fn full_path(&self, volume_id: i64, rel: &str) -> Option<String> {
        let v = self.volume(volume_id)?;
        let root = v.root.clone().unwrap_or_else(|| v.vol.last_path.clone().into());
        Some(ops::abs_path(&root, rel).to_string_lossy().into_owned())
    }

    /// Puts the full paths of items on the clipboard, one per line.
    pub(super) fn copy_paths(self: &Rc<Self>, items: Vec<(i64, String)>) {
        let paths: Vec<String> = items.iter().filter_map(|(v, rel)| self.full_path(*v, rel)).collect();
        if paths.is_empty() {
            return;
        }
        let away = items.iter().any(|(v, _)| self.volume(*v).is_some_and(|v| v.root.is_none()));
        self.window.clipboard().set_text(&paths.join("\n"));
        let what = if paths.len() == 1 { "Path copied" } else { "Paths copied" };
        self.toast(&if away { format!("{what} (disk not attached)") } else { what.to_string() });
    }

    pub(super) fn show_in_files(self: &Rc<Self>, volume_id: i64, rel: &str, select: bool) {
        let Some(vs) = self.volume(volume_id) else { return };
        let Some(root) = vs.root else {
            self.toast(&format!("Attach “{}” first", vs.vol.name));
            return;
        };
        let file = gio::File::for_path(ops::abs_path(&root, rel));
        let launcher = gtk::FileLauncher::new(Some(&file));
        let weak = Rc::downgrade(self);
        glib::spawn_future_local(async move {
            let Some(app) = weak.upgrade() else { return };
            let r = if select {
                launcher.open_containing_folder_future(Some(&app.window)).await
            } else {
                launcher.launch_future(Some(&app.window)).await
            };
            if let Err(e) = r
                && !e.matches(gtk::DialogError::Dismissed)
            {
                app.toast(&format!("Could not open Files: {}", e.message()));
            }
        });
    }

    /// Enables what makes sense for the folder on screen and the selection.
    pub fn update_actions(&self) {
        self.update_undo_actions();
        let rows = self.selected_rows();
        let (has_catalog, clip, mode, listing, loc_online, has_volumes) = {
            let st = self.state.borrow();
            let loc_online = match &st.location {
                Location::Folder { volume_id, .. } => st.volumes.iter().any(|v| v.vol.id == *volume_id && v.root.is_some()),
                Location::Nothing => false,
            };
            (st.catalog.is_some(), self.clipboard_has_files(), st.mode, st.listing, loc_online, !st.volumes.is_empty())
        };
        let browse = mode == Mode::Browse;
        let online_rows = !rows.is_empty() && rows.iter().all(|r| self.volume(r.volume_id).is_some_and(|v| v.root.is_some()));
        let target = browse && loc_online && listing != Listing::None;
        let at_root = matches!(&self.state.borrow().location, Location::Folder { rel, .. } if rel.is_empty());

        for a in ["close-catalog", "preferences", "add-disk", "backup-catalog", "restore-catalog"] {
            self.set_enabled(a, has_catalog);
        }
        self.set_enabled("scan-all", has_catalog && has_volumes);
        self.set_enabled("clean-up", has_catalog && !self.clean_up_blocked());
        self.set_enabled("unavailable", false);
        self.set_enabled("go-up", browse && !at_root && matches!(self.state.borrow().location, Location::Folder { .. }));
        self.set_enabled("search", has_catalog);
        let (back, forward) = {
            let st = self.state.borrow();
            (st.history_pos > 0, st.history_pos + 1 < st.history.len())
        };
        self.set_enabled("go-back", has_catalog && back);
        self.set_enabled("go-forward", has_catalog && forward);
        self.set_enabled("scan-current", has_catalog && loc_online);
        self.set_enabled("scan-folder", browse && loc_online && listing == Listing::Catalog);
        self.set_enabled("show-folder-in-files", browse && loc_online);
        self.set_enabled("open", !rows.is_empty());
        // One file: the portal's chooser handles one file per dialog.
        // A search result, or a file from a subfolder (Show Subfolder Contents).
        self.set_enabled("reveal", matches!(rows.as_slice(), [r] if mode == Mode::Search || r.beneath));
        // Subfolder contents come from the catalog: not in a folder read from the disk.
        self.set_enabled("subfolders", browse && listing == Listing::Catalog);
        self.br.subfolders_button.set_tooltip_text(Some(if listing == Listing::Live {
            "Show Subfolder Contents lists the catalog: not for a folder that is not indexed"
        } else {
            "Show Subfolder Contents (Ctrl+B)"
        }));
        // The Tags and Identical Files pages have no files to filter or
        // inspect.
        let files = !matches!(mode, Mode::Tags | Mode::Dupes);
        self.set_enabled("filter", has_catalog && files);
        self.set_enabled("inspector", has_catalog && files);
        self.set_enabled("filter-all", has_catalog && files);
        self.set_enabled("toggle-view", files);
        self.set_enabled("new-tab", has_catalog);
        self.set_enabled("volume-new-tab", has_catalog);
        self.set_enabled("close-tab", has_catalog && self.br.tab_view.n_pages() > 1);
        self.set_enabled("reopen-tab", has_catalog && !self.state.borrow().closed_tabs.is_empty());
        self.set_enabled("open-in-new-tab", !rows.is_empty() && rows.iter().all(|r| r.is_dir()));
        self.set_enabled("show-in-files", rows.len() == 1 && online_rows);
        let in_folder = browse && matches!(self.state.borrow().location, Location::Folder { .. });
        self.set_enabled("copy-path", !rows.is_empty() || in_folder);
        self.set_enabled("copy-folder-path", in_folder);
        self.set_enabled("tags", !rows.is_empty() && rows.iter().all(|r| r.id.is_some()));
        self.set_enabled("exclude", has_catalog && super::indexing::can_exclude(&rows));
        self.set_enabled("include", has_catalog && super::indexing::can_include(&rows));
        self.set_enabled("show-copies", rows.len() == 1 && rows[0].dupes);
        // Custom thumbnails: on catalog entries (never a catalog folder).
        let entries = !rows.is_empty() && rows.iter().all(|r| r.id.is_some() && !r.is_catalog());
        self.set_enabled("thumb-from-clipboard", entries && self.clipboard_may_hold_picture());
        self.set_enabled("thumb-from-file", entries);
        self.set_enabled("thumb-remove", rows.iter().any(|r| r.custom_thumb));
        self.set_enabled("rate", rows.iter().any(|r| r.id.is_some()));
        // Catalog folders are shown, never changed (`protect.rs`).
        let catalogs = rows.iter().any(|r| r.is_catalog());
        let online_rows = online_rows && !catalogs;
        self.set_enabled("open-with", online_rows && rows.len() == 1 && !rows[0].is_dir());
        self.set_enabled("copy", online_rows);
        self.set_enabled("cut", online_rows);
        self.set_enabled("paste", target && clip);
        self.set_enabled("new-folder", target);
        self.set_enabled("new-file", target);
        self.set_enabled("rename", rows.len() == 1 && online_rows);
        self.set_enabled("trash", online_rows);
        self.set_enabled("delete", online_rows);
        self.update_roost_props_actions(has_catalog); // roost-props (temporary)
        self.set_enabled(
            "scan-selected",
            online_rows && rows.iter().any(|r| r.kind == crate::db::KIND_DIR && r.id.is_some()),
        );
    }
}

/// A new item `name` in the folder `dest`, for Undo.
fn made(dest: &ops::Item, name: &str) -> ops::Done {
    let p = ops::abs_path(&dest.root, &ops::join_rel(&dest.rel, ops::validate_name(name).unwrap_or(name)));
    ops::Done { from: p.clone(), ident: ops::ident(&p), to: p }
}
