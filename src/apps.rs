//! The computer's apps, for Catalogger's own Open With (`ui/openwith.rs`).
//!
//! Outside the Flatpak, GIO knows them (`gio::AppInfo`). Inside it, the
//! sandbox only sees its own runtime's apps, so the host's `.desktop` files
//! are read directly (`--filesystem=host`, `host-os`, `host-etc`) and an app
//! is started on the host through `flatpak-spawn --host` (the
//! `--talk-name=org.freedesktop.Flatpak` permission), off the main thread
//! (`HostLaunch`).
//!
//! A D-Bus activatable app (`DBusActivatable=true`, as Loupe) is sent
//! `org.freedesktop.Application.Open` with `gdbus call`, which waits for the
//! reply. `gio launch` sends that call and exits without waiting: when the
//! app was not running yet, the call went with it, and the app started with
//! no window (a double click that opened nothing, the next one worked).
//! `gio launch` stays for the other apps, and as the fallback. Both carry
//! the window's activation token, so the app's window comes to the front.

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
    /// `DBusActivatable=true`: opened with `org.freedesktop.Application`.
    pub dbus: bool,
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
    let dbus = kf.boolean(G, "DBusActivatable").unwrap_or(false);
    Some(HostApp { id: id.to_string(), name, icon, desktop: path.to_path_buf(), types, dbus })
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
                    let app = HostApp { id: id.clone(), name: a.display_name().to_string(), icon, desktop: PathBuf::new(), types, dbus: false };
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

    /// Opens `file` with `app`: at once outside the Flatpak (`None`), or
    /// the host launch to run off the main thread inside it.
    pub fn launch(&self, app: &HostApp, file: &Path, ctx: &gio::AppLaunchContext) -> Result<Option<HostLaunch>, String> {
        let gfile = gio::File::for_path(file);
        if self.native {
            let info = self.infos.get(&app.id).ok_or_else(|| format!("{} is not installed any more", app.name))?;
            info.launch(std::slice::from_ref(&gfile), Some(ctx)).map_err(|e: glib::Error| e.to_string())?;
            return Ok(None);
        }
        // Asked now, on the main thread: the window's own token.
        let token = ctx.startup_notify_id(None::<&gio::AppInfo>, std::slice::from_ref(&gfile)).map(|t| t.to_string());
        Ok(Some(HostLaunch::new(app, file, &gfile.uri(), token.as_deref())))
    }
}

/// An app's bus name and object path, from its desktop id
/// (`org.gnome.Loupe.desktop` → `org.gnome.Loupe`, `/org/gnome/Loupe`).
fn dbus_target(id: &str) -> Option<(String, String)> {
    let name = id.strip_suffix(".desktop")?;
    let valid = name.contains('.')
        && name.split('.').all(|p| !p.is_empty() && !p.starts_with(|c: char| c.is_ascii_digit()) && p.chars().all(|c| c.is_ascii_alphanumeric() || c == '_' || c == '-'));
    valid.then(|| (name.to_string(), format!("/{}", name.replace('.', "/").replace('-', "_"))))
}

/// The arguments of `org.freedesktop.Application.Open` for `uri`, as
/// `gdbus call` reads them.
fn open_args(uri: &str, token: Option<&str>) -> [String; 2] {
    let uris = vec![uri.to_string()].to_variant();
    let data = glib::VariantDict::new(None);
    if let Some(t) = token {
        data.insert_value("activation-token", &t.to_variant());
        data.insert_value("desktop-startup-id", &t.to_variant());
    }
    [uris.print(true).to_string(), data.end().print(true).to_string()]
}

/// Opening a file with a host app from the Flatpak: `flatpak-spawn --host`
/// commands tried in turn until one works. `run` waits for them, so it
/// belongs on a worker (`gio::spawn_blocking`).
pub struct HostLaunch {
    name: String,
    tries: Vec<Vec<String>>,
}

impl HostLaunch {
    fn new(app: &HostApp, file: &Path, uri: &str, token: Option<&str>) -> Self {
        let mut tries = Vec::new();
        if app.dbus
            && let Some((bus, path)) = dbus_target(&app.id)
        {
            let [uris, data] = open_args(uri, token);
            let mut c: Vec<String> = ["--host", "gdbus", "call", "--session", "--dest", &bus, "--object-path", &path].map(str::to_string).into();
            c.extend(["--method".into(), "org.freedesktop.Application.Open".into(), uris, data]);
            tries.push(c);
        }
        let mut c = vec!["--host".to_string()];
        if let Some(t) = token {
            c.push(format!("--env=XDG_ACTIVATION_TOKEN={t}"));
            c.push(format!("--env=DESKTOP_STARTUP_ID={t}"));
        }
        c.extend(["gio".into(), "launch".into(), app.desktop.to_string_lossy().into_owned(), file.to_string_lossy().into_owned()]);
        tries.push(c);
        Self { name: app.name.clone(), tries }
    }

    /// Runs the tries until one ends well; the last failure otherwise.
    pub fn run(self) -> Result<(), String> {
        let mut why = String::new();
        for args in self.tries {
            match std::process::Command::new("flatpak-spawn").args(&args).stdin(std::process::Stdio::null()).output() {
                Ok(out) if out.status.success() => return Ok(()),
                Ok(out) => why = String::from_utf8_lossy(&out.stderr).trim().to_string(),
                Err(e) => why = e.to_string(),
            }
        }
        Err(format!("Could not open with {}: {why}", self.name))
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
        assert!(!found[1].dbus);
        let all = Apps { list: found, defaults: HashMap::from([("application/pdf".to_string(), vec!["viewer.desktop".to_string()])]), infos: HashMap::new(), native: false };
        let (fit, rest) = all.for_type("application/pdf");
        assert_eq!(fit.iter().map(|a| a.name.as_str()).collect::<Vec<_>>(), ["Viewer", "Okular"], "the default first");
        assert!(rest.is_empty());
        assert_eq!(all.system_default("application/pdf").unwrap().name, "Viewer");
    }

    #[test]
    fn dbus_activatable() {
        let tmp = tempfile::tempdir().unwrap();
        std::fs::write(tmp.path().join("org.gnome.Loupe.desktop"), "[Desktop Entry]\nType=Application\nName=Image Viewer\nExec=loupe %U\nDBusActivatable=true\n").unwrap();
        let found = read_dir(tmp.path(), Path::new("/usr/share/applications"));
        assert!(found[0].dbus);
        assert_eq!(dbus_target("org.gnome.Loupe.desktop"), Some(("org.gnome.Loupe".into(), "/org/gnome/Loupe".into())));
        assert_eq!(dbus_target("com.example.my-app.desktop"), Some(("com.example.my-app".into(), "/com/example/my_app".into())));
        assert_eq!(dbus_target("vlc.desktop"), None);
        assert_eq!(dbus_target("org.2x.App.desktop"), None);
        // Each launch: Open first, `gio launch` after, both with the token.
        let launch = HostLaunch::new(&found[0], Path::new("/home/a/b.png"), "file:///home/a/b.png", Some("tok"));
        assert_eq!(launch.tries.len(), 2);
        assert_eq!(launch.tries[0][..3], ["--host", "gdbus", "call"]);
        assert!(launch.tries[1].contains(&"--env=XDG_ACTIVATION_TOKEN=tok".to_string()));
        assert_eq!(launch.tries[1].last().unwrap(), "/home/a/b.png");
    }

    #[test]
    fn open_args_quote() {
        let [uris, data] = open_args("file:///a/it's%20b.png", Some("t'1"));
        assert_eq!(glib::Variant::parse(None, &uris).unwrap().get::<Vec<String>>().unwrap(), ["file:///a/it's%20b.png"]);
        let d = glib::VariantDict::new(Some(&glib::Variant::parse(None, &data).unwrap()));
        assert_eq!(d.lookup::<String>("activation-token").unwrap().unwrap(), "t'1");
        let [_, empty] = open_args("file:///x", None);
        assert_eq!(empty, "@a{sv} {}");
    }
}
