//! The computer's apps, for Catalogger's own Open With (`ui/openwith.rs`).
//!
//! Outside the Flatpak, GIO knows them (`gio::AppInfo`). Inside it, the
//! sandbox only sees its own runtime's apps, so the host's `.desktop` files
//! are read directly (`--filesystem=host`, `host-os`, `host-etc`) and an app
//! is started on the host with `flatpak-spawn --host gio launch` (the
//! `--talk-name=org.freedesktop.Flatpak` permission).

use gtk::gio;
use gtk::glib;
use gtk::prelude::*;
use std::collections::HashMap;
use std::path::{Path, PathBuf};

/// One app that can open files.
#[derive(Clone, Debug)]
pub struct HostApp {
    /// The desktop file's id, `org.gnome.Papers.desktop`.
    pub id: String,
    pub name: String,
    /// An icon name, or an absolute path as the sandbox sees it.
    pub icon: Option<String>,
    /// The desktop file as the host sees it (for `gio launch`).
    pub desktop: PathBuf,
    /// The content types it lists (`MimeType=`).
    pub types: Vec<String>,
}

pub fn in_flatpak() -> bool {
    Path::new("/.flatpak-info").exists()
}

/// Where the host keeps `.desktop` files: as the sandbox sees the folder, and
/// as the host does. User folders first: they override the system's.
fn desktop_dirs() -> Vec<(PathBuf, PathBuf)> {
    let home = glib::home_dir();
    let same = |p: PathBuf| (p.clone(), p);
    vec![
        same(home.join(".local/share/applications")),
        same(home.join(".local/share/flatpak/exports/share/applications")),
        same(PathBuf::from("/var/lib/flatpak/exports/share/applications")),
        same(PathBuf::from("/var/lib/snapd/desktop/applications")),
        (PathBuf::from("/run/host/usr/local/share/applications"), PathBuf::from("/usr/local/share/applications")),
        (PathBuf::from("/run/host/usr/share/applications"), PathBuf::from("/usr/share/applications")),
    ]
}

/// Where the host's icons are, for the icon theme (in the Flatpak).
pub fn icon_dirs() -> Vec<PathBuf> {
    let home = glib::home_dir();
    vec![
        home.join(".local/share/icons"),
        home.join(".local/share/flatpak/exports/share/icons"),
        PathBuf::from("/var/lib/flatpak/exports/share/icons"),
        PathBuf::from("/var/lib/snapd/desktop/icons"),
        PathBuf::from("/run/host/usr/share/icons"),
        PathBuf::from("/run/host/usr/share/pixmaps"),
    ]
}

/// The apps of one `applications` folder, by desktop id (`sub/x.desktop` is
/// `sub-x.desktop`).
pub fn read_dir(dir: &Path, host_dir: &Path) -> Vec<HostApp> {
    let mut out = Vec::new();
    let mut stack = vec![(dir.to_path_buf(), String::new())];
    while let Some((d, prefix)) = stack.pop() {
        let Ok(rd) = std::fs::read_dir(&d) else { continue };
        for e in rd.flatten() {
            let name = e.file_name().to_string_lossy().into_owned();
            let path = e.path();
            if path.is_dir() {
                stack.push((path, format!("{prefix}{name}-")));
            } else if let Some(app) = name.strip_suffix(".desktop").and_then(|_| parse(&path, &format!("{prefix}{name}"))) {
                let rel = path.strip_prefix(dir).unwrap_or(&path).to_path_buf();
                out.push(HostApp { desktop: host_dir.join(rel), ..app });
            }
        }
    }
    out
}

/// One desktop file: an application shown in menus, or `None`.
fn parse(path: &Path, id: &str) -> Option<HostApp> {
    let kf = glib::KeyFile::new();
    kf.load_from_file(path, glib::KeyFileFlags::NONE).ok()?;
    const G: &str = "Desktop Entry";
    if kf.string(G, "Type").ok()?.as_str() != "Application" {
        return None;
    }
    if kf.boolean(G, "NoDisplay").unwrap_or(false) || kf.boolean(G, "Hidden").unwrap_or(false) {
        return None;
    }
    let name = kf.locale_string(G, "Name", None).ok()?.to_string();
    let icon = kf.string(G, "Icon").ok().map(|s| {
        let s = s.to_string();
        // An absolute path on the host: under /run/host in the sandbox.
        if in_flatpak() && s.starts_with("/usr/") { format!("/run/host{s}") } else { s }
    });
    let types = kf.string(G, "MimeType").map(|s| s.split(';').filter(|t| !t.is_empty()).map(str::to_string).collect()).unwrap_or_default();
    Some(HostApp { id: id.to_string(), name, icon, desktop: path.to_path_buf(), types })
}

/// The system's default app per content type, from the host's
/// `mimeapps.list` files, nearest first.
fn host_defaults() -> HashMap<String, Vec<String>> {
    let home = glib::home_dir();
    let files = [
        home.join(".config/gnome-mimeapps.list"),
        home.join(".config/mimeapps.list"),
        PathBuf::from("/run/host/etc/xdg/gnome-mimeapps.list"),
        PathBuf::from("/run/host/etc/xdg/mimeapps.list"),
        PathBuf::from("/run/host/usr/share/applications/gnome-mimeapps.list"),
        PathBuf::from("/run/host/usr/share/applications/mimeapps.list"),
        PathBuf::from("/run/host/usr/share/applications/defaults.list"),
    ];
    let mut out: HashMap<String, Vec<String>> = HashMap::new();
    for f in files {
        let kf = glib::KeyFile::new();
        if kf.load_from_file(&f, glib::KeyFileFlags::NONE).is_err() {
            continue;
        }
        let Ok(keys) = kf.keys("Default Applications") else { continue };
        for k in keys.iter() {
            let Ok(v) = kf.string("Default Applications", k) else { continue };
            out.entry(k.to_string()).or_default().extend(v.split(';').filter(|s| !s.is_empty()).map(str::to_string));
        }
    }
    out
}

/// The apps of this computer, read once per use.
pub struct Apps {
    pub list: Vec<HostApp>,
    defaults: HashMap<String, Vec<String>>,
    /// Outside the Flatpak: GIO's own, by id (empty inside it).
    infos: HashMap<String, gio::AppInfo>,
    native: bool,
}

impl Apps {
    pub fn load() -> Self {
        if !in_flatpak() {
            let mut infos = HashMap::new();
            let mut list: Vec<HostApp> = gio::AppInfo::all()
                .into_iter()
                .filter(|a| a.should_show())
                .filter_map(|a| {
                    let id = a.id()?.to_string();
                    let types = a.supported_types().iter().map(|s| s.to_string()).collect();
                    let icon = a.icon().and_then(|i| i.to_string()).map(|s| s.to_string());
                    let app = HostApp { id: id.clone(), name: a.display_name().to_string(), icon, desktop: PathBuf::new(), types };
                    infos.insert(id, a);
                    Some(app)
                })
                .collect();
            list.sort_by_key(|a| a.name.to_lowercase());
            return Self { list, defaults: HashMap::new(), infos, native: true };
        }
        let mut seen = std::collections::HashSet::new();
        let mut list = Vec::new();
        for (dir, host) in desktop_dirs() {
            for app in read_dir(&dir, &host) {
                if seen.insert(app.id.clone()) {
                    list.push(app);
                }
            }
        }
        list.sort_by_key(|a| a.name.to_lowercase());
        Self { list, defaults: host_defaults(), infos: HashMap::new(), native: false }
    }

    pub fn by_id(&self, id: &str) -> Option<&HostApp> {
        self.list.iter().find(|a| a.id == id)
    }

    /// The system's default for a content type.
    pub fn system_default(&self, ct: &str) -> Option<&HostApp> {
        if self.native {
            let id = gio::AppInfo::default_for_type(ct, false)?.id()?;
            return self.by_id(&id);
        }
        self.defaults.get(ct)?.iter().find_map(|id| self.by_id(id))
    }

    /// The apps that say they open `ct` (or a type it is a kind of), and the
    /// rest, both by name; the system's default first.
    pub fn for_type(&self, ct: &str) -> (Vec<&HostApp>, Vec<&HostApp>) {
        let (mut fit, rest): (Vec<&HostApp>, Vec<&HostApp>) =
            self.list.iter().partition(|a| a.types.iter().any(|t| gio::content_type_is_a(ct, t) || t == ct));
        if let Some(d) = self.system_default(ct)
            && let Some(i) = fit.iter().position(|a| a.id == d.id)
        {
            let d = fit.remove(i);
            fit.insert(0, d);
        }
        (fit, rest)
    }

    /// Opens `file` with `app`.
    pub fn launch(&self, app: &HostApp, file: &Path, ctx: Option<&gio::AppLaunchContext>) -> Result<(), String> {
        if self.native {
            let info = self.infos.get(&app.id).ok_or_else(|| format!("{} is not installed any more", app.name))?;
            return info.launch(&[gio::File::for_path(file)], ctx).map_err(|e: glib::Error| e.to_string());
        }
        let mut child = std::process::Command::new("flatpak-spawn")
            .arg("--host")
            .arg("gio")
            .arg("launch")
            .arg(&app.desktop)
            .arg(file)
            .spawn()
            .map_err(|e| format!("Could not start {}: {e}", app.name))?;
        // Reaped when it ends, not waited for.
        std::thread::spawn(move || {
            let _ = child.wait();
        });
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn desktop_files() {
        let tmp = tempfile::tempdir().unwrap();
        let apps = tmp.path().join("applications");
        std::fs::create_dir_all(apps.join("kde")).unwrap();
        std::fs::write(apps.join("viewer.desktop"), "[Desktop Entry]\nType=Application\nName=Viewer\nIcon=viewer\nExec=viewer %f\nMimeType=application/pdf;image/png;\n").unwrap();
        std::fs::write(apps.join("hidden.desktop"), "[Desktop Entry]\nType=Application\nName=Hidden\nNoDisplay=true\nExec=x\n").unwrap();
        std::fs::write(apps.join("kde/okular.desktop"), "[Desktop Entry]\nType=Application\nName=Okular\nExec=okular\nMimeType=application/pdf;\n").unwrap();
        std::fs::write(apps.join("link.desktop"), "[Desktop Entry]\nType=Link\nName=Site\nURL=x\n").unwrap();
        let mut found = read_dir(&apps, Path::new("/usr/share/applications"));
        found.sort_by_key(|a| a.id.clone());
        let ids: Vec<&str> = found.iter().map(|a| a.id.as_str()).collect();
        assert_eq!(ids, ["kde-okular.desktop", "viewer.desktop"]);
        assert_eq!(found[1].types, ["application/pdf", "image/png"]);
        assert_eq!(found[0].desktop, Path::new("/usr/share/applications/kde/okular.desktop"), "as the host sees it");
        let all = Apps { list: found, defaults: HashMap::from([("application/pdf".to_string(), vec!["viewer.desktop".to_string()])]), infos: HashMap::new(), native: false };
        let (fit, rest) = all.for_type("application/pdf");
        assert_eq!(fit.iter().map(|a| a.name.as_str()).collect::<Vec<_>>(), ["Viewer", "Okular"], "the default first");
        assert!(rest.is_empty());
        assert_eq!(all.system_default("application/pdf").unwrap().name, "Viewer");
    }
}
