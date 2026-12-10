//! The disks of the catalog, and the progress of a scan under them.

use super::{App, Location, VolumeState};
use crate::db;
use adw::prelude::*;
use gtk::{gio, glib};
use std::rc::Rc;

pub struct Widgets {
    pub root: adw::ToolbarView,
    pub title: adw::WindowTitle,
    pub list: gtk::ListBox,
    pub scan_box: gtk::Box,
    pub scan_title: gtk::Label,
    pub scan_detail: gtk::Label,
    pub scan_bar: gtk::ProgressBar,
    pub scan_cancel: gtk::Button,
}

pub fn build() -> Widgets {
    let title = adw::WindowTitle::new("Catalogger", "");
    let header = adw::HeaderBar::builder().title_widget(&title).build();
    let add = gtk::Button::builder().icon_name("list-add-symbolic").tooltip_text("Add Disk…").action_name("win.add-disk").build();
    header.pack_start(&add);
    let menu = gio::Menu::new();
    let s1 = gio::Menu::new();
    s1.append(Some("Add Disk…"), Some("win.add-disk"));
    s1.append(Some("Scan All Attached Disks"), Some("win.scan-all"));
    menu.append_section(None, &s1);
    let s2 = gio::Menu::new();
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
    let scroller = gtk::ScrolledWindow::builder().hscrollbar_policy(gtk::PolicyType::Never).vexpand(true).child(&list).build();

    let scan_title = gtk::Label::builder().xalign(0.0).ellipsize(gtk::pango::EllipsizeMode::End).css_classes(["heading"]).build();
    let scan_detail = gtk::Label::builder().xalign(0.0).ellipsize(gtk::pango::EllipsizeMode::Middle).css_classes(["dim-label", "caption"]).build();
    let scan_bar = gtk::ProgressBar::new();
    let scan_cancel = gtk::Button::builder()
        .icon_name("process-stop-symbolic")
        .tooltip_text("Stop")
        .valign(gtk::Align::Center)
        .css_classes(["flat", "circular"])
        .build();
    let texts = gtk::Box::builder().orientation(gtk::Orientation::Vertical).spacing(2).hexpand(true).build();
    texts.append(&scan_title);
    texts.append(&scan_detail);
    let top = gtk::Box::builder().spacing(6).build();
    top.append(&texts);
    top.append(&scan_cancel);
    let scan_box = gtk::Box::builder().orientation(gtk::Orientation::Vertical).spacing(8).css_classes(["scan-box"]).visible(false).build();
    scan_box.append(&top);
    scan_box.append(&scan_bar);

    let body = gtk::Box::builder().orientation(gtk::Orientation::Vertical).build();
    body.append(&scroller);
    body.append(&scan_box);

    let root = adw::ToolbarView::new();
    root.add_top_bar(&header);
    root.set_content(Some(&body));
    Widgets { root, title, list, scan_box, scan_title, scan_detail, scan_bar, scan_cancel }
}

fn volume_icon(v: &VolumeState) -> &'static str {
    match v.vol.fs_uuid.as_deref() {
        Some(u) if u.contains("://") => "folder-remote-symbolic",
        _ if v.vol.last_path.starts_with("/media/") || v.vol.last_path.starts_with("/run/media/") => {
            "drive-removable-media-symbolic"
        }
        _ => "drive-harddisk-symbolic",
    }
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
            let Some(app) = weak.upgrade() else { return };
            if app.state.borrow().rebuilding {
                return;
            }
            let Some(row) = row else { return };
            let id = app.state.borrow().volumes.get(row.index() as usize).map(|v| v.vol.id);
            if let Some(id) = id {
                let same = matches!(&app.state.borrow().location, Location::Folder { volume_id, rel } if *volume_id == id && rel.is_empty());
                if !same || app.state.borrow().mode == super::Mode::Search {
                    app.br.search_bar.set_search_mode(false);
                    app.navigate(Location::Folder { volume_id: id, rel: String::new() });
                }
                app.split.set_show_content(true);
            }
        });
        let weak = Rc::downgrade(self);
        self.side.scan_cancel.connect_clicked(move |_| {
            if let Some(app) = weak.upgrade() {
                app.cancel_scans();
            }
        });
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
            let sel = match &st.location {
                Location::Folder { volume_id, .. } => Some(*volume_id),
                Location::Nothing => None,
            };
            let scanning: Vec<i64> = st.scan.iter().map(|s| s.volume_id).collect();
            (st.volumes.clone(), sel, scanning)
        };
        self.state.borrow_mut().rebuilding = true;
        let list = &self.side.list;
        while let Some(child) = list.first_child() {
            list.remove(&child);
        }
        for v in &volumes {
            let icon = gtk::Image::from_icon_name(volume_icon(v));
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
            s1.append_item(&item("Scan Disk", "win.volume-scan"));
            s1.append_item(&item("Properties", "win.volume-properties"));
            menu.append_section(None, &s1);
            let s2 = gio::Menu::new();
            s2.append_item(&item("Remove from Catalog…", "win.volume-remove"));
            menu.append_section(None, &s2);
            let more = gtk::MenuButton::builder()
                .icon_name("view-more-symbolic")
                .menu_model(&menu)
                .valign(gtk::Align::Center)
                .css_classes(["flat", "circular"])
                .tooltip_text("Disk Menu")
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
            list.append(&row);
            if Some(v.vol.id) == selected {
                list.select_row(Some(&row));
            }
        }
        self.state.borrow_mut().rebuilding = false;
    }
}
