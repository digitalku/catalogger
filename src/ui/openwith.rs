//! Open and Open With, as in Files: a double click opens a file with the
//! app chosen for its type in Catalogger; with none yet, it asks (an app
//! list with "Always use for …"); Open With in the item menu asks every time
//! and changes the choice. Choices are kept per content type on this
//! machine (`Config::default_apps`); the system's defaults are left alone.

use super::App;
use super::browser::Row;
use crate::apps::{Apps, HostApp};
use adw::prelude::*;
use gtk::{gio, glib};
use std::cell::RefCell;
use std::path::{Path, PathBuf};
use std::rc::Rc;

/// The content type a file is opened as, from its name.
pub fn content_type(name: &str) -> String {
    gio::content_type_guess(Some(name), None).0.to_string()
}

/// "PDF document".
pub fn type_name(ct: &str) -> String {
    gio::content_type_get_description(ct).to_string()
}

fn icon_of(app: &HostApp) -> gtk::Image {
    let img = gtk::Image::builder().pixel_size(32).build();
    match app.icon.as_deref().and_then(|s| gio::Icon::for_string(s).ok()) {
        Some(i) => img.set_from_gicon(&i),
        None => img.set_icon_name(Some("application-x-executable")),
    }
    img
}

impl App {
    /// Host apps' icons, in the Flatpak (once).
    pub(super) fn setup_open_with(&self) {
        if crate::apps::in_flatpak() {
            let theme = gtk::IconTheme::for_display(&WidgetExt::display(&self.window));
            for d in crate::apps::icon_dirs() {
                theme.add_search_path(d);
            }
        }
    }

    /// The app Catalogger opens files of this type with, if one was chosen.
    pub(super) fn default_app_for(&self, ct: &str) -> Option<String> {
        self.state.borrow().config.default_apps.get(ct).map(|c| c.id.clone())
    }

    /// What the inspector says Open does with a file of this name.
    pub(super) fn opens_with_text(&self, name: &str) -> String {
        match self.state.borrow().config.default_apps.get(&content_type(name)) {
            Some(c) => format!("Opens with {}", c.name),
            None => "Asks which app".into(),
        }
    }

    /// Opens a file of an attached disk: with the app chosen for its type,
    /// or (none yet, or `choose`) after asking.
    pub(super) fn open_file(self: &Rc<Self>, row: &Row, path: PathBuf, choose: bool) {
        let ct = content_type(&row.name);
        let apps = Apps::load();
        if apps.list.is_empty() {
            // No app list (no access to the host's): the desktop's own way.
            self.portal_open(path, choose);
            return;
        }
        let chosen = self.default_app_for(&ct);
        if !choose && let Some(id) = &chosen {
            match apps.by_id(id) {
                Some(app) => {
                    self.launch_app(&apps, app, &path);
                    return;
                }
                None => self.toast("The app chosen for this kind of file is no longer installed; choose another"),
            }
        }
        self.show_app_chooser(apps, row.name.clone(), path, ct, chosen);
    }

    fn launch_app(self: &Rc<Self>, apps: &Apps, app: &HostApp, path: &Path) {
        let ctx = WidgetExt::display(&self.window).app_launch_context();
        match apps.launch(app, path, ctx.upcast_ref()) {
            Ok(None) => {}
            // The Flatpak: started on the host, waited for on a worker.
            Ok(Some(launch)) => {
                let weak = Rc::downgrade(self);
                glib::spawn_future_local(async move {
                    if let Ok(Err(e)) = gio::spawn_blocking(move || launch.run()).await
                        && let Some(app) = weak.upgrade()
                    {
                        app.toast(&e);
                    }
                });
            }
            Err(e) => self.toast(&format!("Could not open with {}: {e}", app.name)),
        }
    }

    fn portal_open(self: &Rc<Self>, path: PathBuf, choose: bool) {
        let launcher = gtk::FileLauncher::new(Some(&gio::File::for_path(&path)));
        launcher.set_always_ask(choose);
        let weak = Rc::downgrade(self);
        glib::spawn_future_local(async move {
            let Some(app) = weak.upgrade() else { return };
            if let Err(e) = launcher.launch_future(Some(&app.window)).await
                && !e.matches(gtk::DialogError::Dismissed)
            {
                app.toast(&format!("Could not open: {}", e.message()));
            }
        });
    }

    /// The app list: recommended apps (the system's default first), the
    /// others below, and "Always use for …".
    fn show_app_chooser(self: &Rc<Self>, apps: Apps, name: String, path: PathBuf, ct: String, chosen: Option<String>) {
        let (fit, rest) = apps.for_type(&ct);
        let selected: Rc<RefCell<Option<String>>> =
            Rc::new(RefCell::new(chosen.clone().filter(|id| apps.by_id(id).is_some()).or_else(|| fit.first().map(|a| a.id.clone()))));
        let dialog = adw::Dialog::builder().title(format!("Open “{name}”")).content_width(440).content_height(580).build();
        let open = gtk::Button::builder().label("Open").css_classes(["suggested-action"]).build();
        let header = adw::HeaderBar::new();
        header.pack_end(&open);
        let page = adw::PreferencesPage::new();
        let mut leader: Option<gtk::CheckButton> = None;
        let mut add_rows = |group: &adw::PreferencesGroup, list: &[&HostApp], expander: Option<&adw::ExpanderRow>| {
            for app in list {
                let row = adw::ActionRow::builder().title(glib::markup_escape_text(&app.name)).activatable(true).build();
                let check = gtk::CheckButton::builder().valign(gtk::Align::Center).active(selected.borrow().as_deref() == Some(app.id.as_str())).build();
                if let Some(l) = &leader {
                    check.set_group(Some(l));
                } else {
                    leader = Some(check.clone());
                }
                let (sel, id) = (selected.clone(), app.id.clone());
                check.connect_toggled(move |c| {
                    if c.is_active() {
                        *sel.borrow_mut() = Some(id.clone());
                    }
                });
                row.add_prefix(&check);
                row.add_prefix(&icon_of(app));
                row.set_activatable_widget(Some(&check));
                match expander {
                    Some(e) => e.add_row(&row),
                    None => group.add(&row),
                }
            }
        };
        let rec = adw::PreferencesGroup::builder().title("Recommended Apps").build();
        if fit.is_empty() {
            rec.set_description(Some(&format!("No app says it opens {}; any below may still.", type_name(&ct))));
        }
        add_rows(&rec, &fit, None);
        page.add(&rec);
        if !rest.is_empty() {
            let others = adw::PreferencesGroup::new();
            let exp = adw::ExpanderRow::builder().title("Other Apps").expanded(fit.is_empty()).build();
            add_rows(&others, &rest, Some(&exp));
            others.add(&exp);
            page.add(&others);
        }
        let always_group = adw::PreferencesGroup::new();
        let always = adw::SwitchRow::builder().title(format!("Always use for “{}”", type_name(&ct))).active(chosen.is_some()).build();
        always_group.add(&always);
        page.add(&always_group);
        let view = adw::ToolbarView::new();
        view.add_top_bar(&header);
        view.set_content(Some(&page));
        dialog.set_child(Some(&view));
        let weak = Rc::downgrade(self);
        let dlg = dialog.downgrade();
        let apps = Rc::new(apps);
        open.connect_clicked(move |_| {
            let Some(app) = weak.upgrade() else { return };
            let Some(id) = selected.borrow().clone() else { return };
            {
                let mut st = app.state.borrow_mut();
                if always.is_active() {
                    let name = apps.by_id(&id).map(|a| a.name.clone()).unwrap_or_default();
                    st.config.default_apps.insert(ct.clone(), crate::config::ChosenApp { id: id.clone(), name });
                } else if st.config.default_apps.get(&ct).is_some_and(|c| c.id == id) {
                    // Turned off for the app chosen so far: ask next time.
                    st.config.default_apps.remove(&ct);
                }
                st.config.save();
            }
            if let Some(d) = dlg.upgrade() {
                d.close();
            }
            if let Some(a) = apps.by_id(&id) {
                app.launch_app(&apps, a, &path);
            }
            app.refresh_inspector();
        });
        dialog.present(Some(&self.window));
    }
}
