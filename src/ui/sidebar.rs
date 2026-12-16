//! The disks of the catalog, and under them the progress of a scan and of
//! Make All Thumbnails.

use super::{App, Location, VolumeState};
use crate::db;
use adw::prelude::*;
use gtk::{gio, glib};
use std::rc::Rc;

pub struct Widgets {
    pub root: adw::ToolbarView,
    pub title: adw::WindowTitle,
    pub list: gtk::ListBox,
    pub dupe_list: gtk::ListBox,
    pub dupe_count: gtk::Label,
    /// One row, "Tags", opening the Tags page; and its count of tags.
    pub tags_row_list: gtk::ListBox,
    pub tags_count: gtk::Label,
    /// The Ratings group: a row per rating items have (`ratings.rs`).
    pub ratings_heading: gtk::Label,
    pub ratings_list: gtk::ListBox,
    pub scan: ProgressBox,
    pub thumbs: ProgressBox,
    /// Copying, moving, trashing, deleting (`opbox.rs`).
    pub op: ProgressBox,
}

pub struct ProgressBox {
    pub root: gtk::Box,
    pub title: gtk::Label,
    pub detail: gtk::Label,
    pub bar: gtk::ProgressBar,
    pub cancel: gtk::Button,
}

fn progress_box() -> ProgressBox {
    let title = gtk::Label::builder().xalign(0.0).ellipsize(gtk::pango::EllipsizeMode::End).css_classes(["heading"]).build();
    let detail = gtk::Label::builder().xalign(0.0).ellipsize(gtk::pango::EllipsizeMode::Middle).css_classes(["dim-label", "caption"]).build();
    let bar = gtk::ProgressBar::new();
    // An × in a small circle, as Files shows beside a running job.
    let cancel = gtk::Button::builder()
        .icon_name("window-close-symbolic")
        .tooltip_text("Stop")
        .valign(gtk::Align::Center)
        .css_classes(["flat", "circular"])
        .build();
    let texts = gtk::Box::builder().orientation(gtk::Orientation::Vertical).spacing(2).hexpand(true).build();
    texts.append(&title);
    texts.append(&detail);
    let top = gtk::Box::builder().spacing(6).build();
    top.append(&texts);
    top.append(&cancel);
    let root = gtk::Box::builder().orientation(gtk::Orientation::Vertical).spacing(8).css_classes(["scan-box"]).visible(false).build();
    root.append(&top);
    root.append(&bar);
    ProgressBox { root, title, detail, bar, cancel }
}

pub fn build() -> Widgets {
    let title = adw::WindowTitle::new("Catalogger", "");
    let header = adw::HeaderBar::builder().title_widget(&title).build();
    let add = gtk::Button::builder().icon_name("list-add-symbolic").tooltip_text("Add Location…").action_name("win.add-disk").build();
    header.pack_start(&add);
    let menu = gio::Menu::new();
    let s1 = gio::Menu::new();
    s1.append(Some("Add Location…"), Some("win.add-disk"));
    s1.append(Some("Scan All Attached Locations"), Some("win.scan-all"));
    menu.append_section(None, &s1);
    let s2 = gio::Menu::new();
    s2.append(Some("New Window"), Some("app.new-window"));
    s2.append(Some("Open Catalog…"), Some("win.open-catalog"));
    s2.append(Some("New Catalog…"), Some("win.new-catalog"));
    s2.append(Some("Close Catalog"), Some("win.close-catalog"));
    menu.append_section(None, &s2);
    let s3 = gio::Menu::new();
    s3.append(Some("Preferences"), Some("win.preferences"));
    s3.append(Some("About Catalogger"), Some("win.about"));
    menu.append_section(None, &s3);
    header.pack_end(&gtk::MenuButton::builder().icon_name("open-menu-symbolic").menu_model(&menu).tooltip_text("Main Menu").primary(true).build());

    let list = gtk::ListBox::builder().css_classes(["navigation-sidebar"]).build();
    let tags_count = gtk::Label::builder().css_classes(["dim-label", "caption"]).build();
    let tags_box = gtk::Box::builder().spacing(10).css_classes(["volume-row"]).build();
    tags_box.append(&gtk::Image::from_icon_name("catalogger-tag-symbolic"));
    tags_box.append(&gtk::Label::builder().label("Tags").xalign(0.0).hexpand(true).build());
    tags_box.append(&tags_count);
    let tags_row_list = gtk::ListBox::builder().css_classes(["navigation-sidebar"]).build();
    tags_row_list.append(&gtk::ListBoxRow::builder().child(&tags_box).tooltip_text("Every tag: find, rename, recolour, delete").build());
    let dupe_count = gtk::Label::builder().css_classes(["dim-label", "caption"]).build();
    let dupe_box = gtk::Box::builder().spacing(10).css_classes(["volume-row"]).build();
    dupe_box.append(&gtk::Image::from_icon_name("edit-copy-symbolic"));
    dupe_box.append(&gtk::Label::builder().label("Identical Files").xalign(0.0).hexpand(true).build());
    dupe_box.append(&dupe_count);
    let dupe_list = gtk::ListBox::builder().css_classes(["navigation-sidebar"]).visible(false).build();
    let dupe_row = gtk::ListBoxRow::builder().child(&dupe_box).tooltip_text("Files that exist more than once, to review").build();
    dupe_list.append(&dupe_row);
    let lists = gtk::Box::builder().orientation(gtk::Orientation::Vertical).build();
    lists.append(&list);
    lists.append(&dupe_list);
    lists.append(&tags_row_list);
    let ratings_heading = gtk::Label::builder().label("Ratings").xalign(0.0).css_classes(["dim-label", "caption-heading"]).margin_start(18).margin_top(12).margin_bottom(2).visible(false).build();
    let ratings_list = gtk::ListBox::builder().css_classes(["navigation-sidebar"]).visible(false).build();
    lists.append(&ratings_heading);
    lists.append(&ratings_list);
    let scroller = gtk::ScrolledWindow::builder().hscrollbar_policy(gtk::PolicyType::Never).vexpand(true).child(&lists).build();

    let scan = progress_box();
    let thumbs = progress_box();
    let op = progress_box();
    let body = gtk::Box::builder().orientation(gtk::Orientation::Vertical).build();
    body.append(&scroller);
    body.append(&thumbs.root);
    body.append(&op.root);
    body.append(&scan.root);

    let root = adw::ToolbarView::new();
    root.add_top_bar(&header);
    root.set_content(Some(&body));
    Widgets { root, title, list, dupe_list, dupe_count, tags_row_list, tags_count, ratings_heading, ratings_list, scan, thumbs, op }
}

/// A location's icon, by what it is: a network folder, a folder, or a whole
/// disk (removable when mounted under /media).
pub(super) fn location_icon(vol: &crate::db::Volume) -> &'static str {
    location_icon_for(vol.fs_uuid.as_deref(), &vol.root_rel, &vol.last_path)
}

/// A folder when its path in the filesystem (`root_rel`) is not the
/// filesystem's root and ends as the folder added; a disk mounted from a
/// subvolume (`/@data` at /media/x/Data) is still the whole disk.
fn location_icon_for(fs_uuid: Option<&str>, root_rel: &str, last_path: &str) -> &'static str {
    let last = |p: &str| p.trim_end_matches('/').rsplit('/').next().unwrap_or("").to_string();
    if fs_uuid.is_some_and(|u| u.contains("://")) {
        return "folder-remote-symbolic";
    }
    let inner = root_rel.trim_matches('/');
    if !inner.is_empty() && last(root_rel) == last(last_path) {
        return "folder-symbolic";
    }
    if last_path.starts_with("/media/") || last_path.starts_with("/run/media/") { "drive-removable-media-symbolic" } else { "drive-harddisk-symbolic" }
}

pub fn volume_detail(v: &VolumeState) -> String {
    let mut parts = Vec::new();
    if v.vol.scanned_at.is_none() && v.vol.file_count == 0 {
        parts.push("Not scanned".to_string());
    } else {
        parts.push(format!("{} files", group_digits(v.vol.file_count)));
        parts.push(glib::format_size(v.vol.total_size.max(0) as u64).to_string());
    }
    if v.root.is_none() {
        parts.push("not attached".into());
    }
    parts.join(" · ")
}

pub fn group_digits(n: i64) -> String {
    let s = n.abs().to_string();
    let mut out = String::new();
    for (i, c) in s.chars().enumerate() {
        if i > 0 && (s.len() - i).is_multiple_of(3) {
            out.push(',');
        }
        out.push(c);
    }
    if n < 0 { format!("-{out}") } else { out }
}

impl App {
    pub(super) fn setup_sidebar(self: &Rc<Self>) {
        let weak = Rc::downgrade(self);
        self.side.list.connect_row_selected(move |_, row| {
            if let Some(app) = weak.upgrade()
                && let Some(row) = row
            {
                app.open_disk_row(row);
            }
        });
        // A click on the disk already chosen (no selection change): its top
        // folder too, from any folder of it.
        let weak = Rc::downgrade(self);
        self.side.list.connect_row_activated(move |_, row| {
            if let Some(app) = weak.upgrade() {
                app.open_disk_row(row);
            }
        });
        let weak = Rc::downgrade(self);
        self.side.scan.cancel.set_tooltip_text(Some("Stop Scanning"));
        self.side.scan.cancel.connect_clicked(move |b| {
            if let Some(app) = weak.upgrade() {
                b.set_sensitive(false);
                app.side.scan.detail.set_text("Stopping…");
                app.cancel_scans();
            }
        });
        let weak = Rc::downgrade(self);
        self.side.dupe_list.connect_row_activated(move |_, _| {
            if let Some(app) = weak.upgrade() {
                app.show_review(None);
            }
        });
        let weak = Rc::downgrade(self);
        self.side.thumbs.cancel.set_tooltip_text(Some("Stop Making Thumbnails"));
        self.side.thumbs.cancel.connect_clicked(move |_| {
            if let Some(app) = weak.upgrade() {
                app.stop_disk_thumbs();
            }
        });
    }

    /// The disk of `row`, at its top folder (nothing if already there).
    fn open_disk_row(self: &Rc<Self>, row: &gtk::ListBoxRow) {
        if self.state.borrow().rebuilding {
            return;
        }
        let id = self.state.borrow().volumes.get(row.index() as usize).map(|v| v.vol.id);
        let Some(id) = id else { return };
        let same = matches!(&self.state.borrow().location, Location::Folder { volume_id, rel } if *volume_id == id && rel.is_empty());
        if !same || self.state.borrow().mode != super::Mode::Browse {
            self.br.search_bar.set_search_mode(false);
            self.navigate(Location::Folder { volume_id: id, rel: String::new() });
        }
        self.split.set_show_content(true);
    }

    /// Re-reads the disks from the catalog, finds which are attached, and
    /// rebuilds the list.
    pub fn refresh_volumes(self: &Rc<Self>) {
        let mountinfo = crate::mounts::read_mountinfo();
        let volumes = {
            let st = self.state.borrow();
            let Some(cat) = &st.catalog else { return };
            let vols = db::volumes(&cat.conn).unwrap_or_default();
            let mut probe = crate::mounts::Probe::new(&mountinfo);
            let out: Vec<VolumeState> = vols
                .into_iter()
                .map(|vol| {
                    let root = probe.locate(vol.fs_uuid.as_deref(), &vol.root_rel, &vol.last_path);
                    if let Some(r) = &root {
                        let r = r.to_string_lossy();
                        if r != vol.last_path {
                            let _ = db::set_volume_path(&cat.conn, vol.id, &r);
                        }
                    }
                    VolumeState { vol, root }
                })
                .collect();
            out
        };
        {
            let mut st = self.state.borrow_mut();
            st.volumes = volumes.clone();
            st.mountinfo = mountinfo;
        }
        self.rebuild_sidebar();
    }

    pub fn rebuild_sidebar(self: &Rc<Self>) {
        let (volumes, selected, scanning) = {
            let st = self.state.borrow();
            // The Tags and Identical Files pages have their own row selected.
            let sel = match &st.location {
                _ if matches!(st.mode, super::Mode::Tags | super::Mode::Dupes) => None,
                Location::Folder { volume_id, .. } => Some(*volume_id),
                Location::Nothing => None,
            };
            let scanning: Vec<i64> = st.scan.iter().map(|s| s.volume_id).chain(st.disk_thumbs.iter().map(|d| d.volume_id)).collect();
            (st.volumes.clone(), sel, scanning)
        };
        self.state.borrow_mut().rebuilding = true;
        let list = &self.side.list;
        while let Some(child) = list.first_child() {
            list.remove(&child);
        }
        for v in &volumes {
            let icon = gtk::Image::from_icon_name(location_icon(&v.vol));
            let name = gtk::Label::builder()
                .label(&v.vol.name)
                .xalign(0.0)
                .ellipsize(gtk::pango::EllipsizeMode::End)
                .css_classes(["volume-name"])
                .build();
            let detail = gtk::Label::builder()
                .label(volume_detail(v))
                .xalign(0.0)
                .ellipsize(gtk::pango::EllipsizeMode::End)
                .css_classes(["dim-label", "caption"])
                .build();
            let texts = gtk::Box::builder().orientation(gtk::Orientation::Vertical).spacing(2).hexpand(true).build();
            texts.append(&name);
            texts.append(&detail);
            let rowbox = gtk::Box::builder().spacing(10).css_classes(["volume-row"]).build();
            rowbox.append(&icon);
            rowbox.append(&texts);
            if scanning.contains(&v.vol.id) {
                rowbox.append(&adw::Spinner::new());
            }
            let menu = gio::Menu::new();
            let item = |label: &str, action: &str| {
                let i = gio::MenuItem::new(Some(label), None);
                i.set_action_and_target_value(Some(action), Some(&v.vol.id.to_variant()));
                i
            };
            let s1 = gio::Menu::new();
            s1.append_item(&item("Open in New Tab", "win.volume-new-tab"));
            s1.append_item(&item("Scan Location", "win.volume-scan"));
            // An action that is never enabled greys the entry out for a disk that is away.
            s1.append_item(&item("Make All Thumbnails", if v.root.is_some() { "win.volume-thumbs" } else { "win.unavailable" }));
            s1.append_item(&item("Properties", "win.volume-properties"));
            menu.append_section(None, &s1);
            let s2 = gio::Menu::new();
            // Not found: point at where it is now.
            if v.root.is_none() {
                s2.append_item(&item("Locate…", "win.volume-locate"));
            }
            s2.append_item(&item("Remove from Catalog…", "win.volume-remove"));
            menu.append_section(None, &s2);
            let more = gtk::MenuButton::builder()
                .icon_name("view-more-symbolic")
                .menu_model(&menu)
                .valign(gtk::Align::Center)
                .css_classes(["flat", "circular"])
                .tooltip_text("Location Menu")
                .build();
            rowbox.append(&more);
            let row = gtk::ListBoxRow::builder().child(&rowbox).build();
            row.set_tooltip_text(Some(&match &v.root {
                Some(r) => format!("{}\nAttached at {}", v.vol.name, r.display()),
                None => format!("{}\nNot attached. Last seen at {}", v.vol.name, v.vol.last_path),
            }));
            if v.root.is_none() {
                row.add_css_class("offline");
            }
            let volume_id = v.vol.id;
            let middle = gtk::GestureClick::builder().button(gtk::gdk::BUTTON_MIDDLE).build();
            let weak = Rc::downgrade(self);
            middle.connect_pressed(move |g, _, _, _| {
                g.set_state(gtk::EventSequenceState::Claimed);
                if let Some(app) = weak.upgrade() {
                    app.open_in_new_tab(Location::Folder { volume_id, rel: String::new() });
                }
            });
            row.add_controller(middle);
            self.attach_drop(
                &row,
                Rc::new(move |app: &Rc<App>| {
                    let root = app.volume(volume_id)?.root?;
                    Some((
                        crate::ops::Item { volume_id, root, rel: String::new() },
                        Some(Location::Folder { volume_id, rel: String::new() }),
                    ))
                }),
            );
            list.append(&row);
            if Some(v.vol.id) == selected {
                list.select_row(Some(&row));
            }
        }
        self.state.borrow_mut().rebuilding = false;
    }
}

#[cfg(test)]
mod tests {
    use super::location_icon_for as icon;

    #[test]
    fn locations_look_like_what_they_are() {
        assert_eq!(icon(Some("u"), "/", "/"), "drive-harddisk-symbolic");
        assert_eq!(icon(Some("u"), "/", "/media/me/USB"), "drive-removable-media-symbolic");
        assert_eq!(icon(Some("u"), "/@data", "/media/me/Data"), "drive-removable-media-symbolic", "a subvolume mounted is the disk");
        assert_eq!(icon(Some("u"), "/home/me/Inbox", "/home/me/Inbox"), "folder-symbolic");
        assert_eq!(icon(Some("u"), "/@home/me/Inbox", "/home/me/Inbox"), "folder-symbolic");
        assert_eq!(icon(Some("u"), "/Photos", "/media/me/USB/Photos"), "folder-symbolic", "a folder on a USB disk");
        assert_eq!(icon(None, "/srv/x", "/srv/x"), "folder-symbolic", "known by its path");
        assert_eq!(icon(Some("smb://nas/share"), "/", "/run/user/1000/gvfs/x"), "folder-remote-symbolic");
    }
}
