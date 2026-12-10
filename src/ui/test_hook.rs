//! Development hook: `CATALOGGER_TEST` runs a script of steps against the
//! window and saves snapshots of it, for checking the UI without touching
//! the desktop (see `scripts/headless.sh`). Steps are separated by `;`:
//!
//! ```text
//! open:PATH            open a catalog folder
//! new:PATH             make a catalog folder and open it
//! add:PATH|NAME|PAT,…  add a folder as a disk (no dialog) and scan it
//! adddialog:PATH       show the Add dialog for a folder
//! disk:N               show the N-th disk (from 0)
//! go:REL               open a folder of the current disk
//! search:TEXT          search ("" ends the search)
//! view                 switch between grid and list
//! select:N             select the N-th item
//! action:NAME          activate win.NAME
//! vaction:NAME:N       activate win.NAME for the N-th disk
//! close                close the dialog on top
//! wait:SECONDS         wait (scans run meanwhile)
//! idle                 wait until no scan or operation is running
//! snap:NAME            save the window to $TMPDIR/catalogger-NAME.png
//! run:COMMAND          run a shell command and wait for it
//! quit                 close the window
//! ```

use super::{App, Location};
use adw::prelude::*;
use gtk::glib;
use std::path::PathBuf;
use std::rc::Rc;
use std::time::Duration;

pub fn start(app: &Rc<App>) {
    let Some(script) = std::env::var("CATALOGGER_TEST").ok().filter(|s| !s.is_empty()) else { return };
    let weak = Rc::downgrade(app);
    glib::spawn_future_local(async move {
        glib::timeout_future(Duration::from_millis(600)).await;
        for step in script.split(';').map(str::trim).filter(|s| !s.is_empty()) {
            let Some(app) = weak.upgrade() else { return };
            let (cmd, arg) = step.split_once(':').unwrap_or((step, ""));
            eprintln!("catalogger: step {step}");
            match cmd {
                "open" => app.open_catalog(PathBuf::from(arg)),
                "new" => app.create_catalog(PathBuf::from(arg)),
                "add" => {
                    let mut parts = arg.split('|');
                    let path = parts.next().unwrap_or_default();
                    let name = parts.next().unwrap_or("Disk").to_string();
                    let patterns: Vec<String> = parts.next().unwrap_or("").split(',').filter(|s| !s.is_empty()).map(str::to_string).collect();
                    match crate::mounts::identify(std::path::Path::new(path)) {
                        Ok(id) => {
                            eprintln!("catalogger: identified {id:?}");
                            app.add_volume(&id, name, &patterns);
                        }
                        Err(e) => eprintln!("catalogger: identify failed: {e}"),
                    }
                }
                "adddialog" => match crate::mounts::identify(std::path::Path::new(arg)) {
                    Ok(id) => app.confirm_add_disk(id),
                    Err(e) => eprintln!("catalogger: identify failed: {e}"),
                },
                "disk" => {
                    let id = app.state.borrow().volumes.get(arg.parse::<usize>().unwrap_or(0)).map(|v| v.vol.id);
                    if let Some(id) = id {
                        app.navigate(Location::Folder { volume_id: id, rel: String::new() });
                    }
                }
                "go" => {
                    if let Some(v) = app.current_volume() {
                        app.navigate(Location::Folder { volume_id: v.vol.id, rel: arg.to_string() });
                    }
                }
                "search" => {
                    app.br.search_bar.set_search_mode(!arg.is_empty());
                    app.br.search_entry.set_text(arg);
                    app.run_search();
                }
                "view" => app.toggle_view(),
                "select" => {
                    app.br.selection.select_item(arg.parse().unwrap_or(0), true);
                }
                "action" => {
                    let _ = WidgetExt::activate_action(&app.window, &format!("win.{arg}"), None);
                }
                "vaction" => {
                    let (name, n) = arg.split_once(':').unwrap_or((arg, "0"));
                    let id = app.state.borrow().volumes.get(n.parse::<usize>().unwrap_or(0)).map(|v| v.vol.id);
                    if let Some(id) = id {
                        let _ = WidgetExt::activate_action(&app.window, &format!("win.{name}"), Some(&id.to_variant()));
                    }
                }
                "close" => {
                    if let Some(d) = app.window.visible_dialog() {
                        d.force_close();
                    }
                }
                "wait" => {
                    let secs: f64 = arg.parse().unwrap_or(1.0);
                    drop(app);
                    glib::timeout_future(Duration::from_secs_f64(secs)).await;
                }
                "idle" => {
                    drop(app);
                    for _ in 0..600 {
                        glib::timeout_future(Duration::from_millis(100)).await;
                        let Some(app) = weak.upgrade() else { return };
                        let st = app.state.borrow();
                        if st.scan.is_none() && st.queue.is_empty() && !st.busy {
                            break;
                        }
                    }
                }
                "snap" => {
                    drop(app);
                    // Let a frame be drawn, thumbnails included, first.
                    glib::timeout_future(Duration::from_millis(500)).await;
                    let Some(app) = weak.upgrade() else { return };
                    match render_window_png(app.window.upcast_ref(), &format!("catalogger-{arg}.png")) {
                        Some(p) => eprintln!("catalogger: snapshot {}", p.display()),
                        None => eprintln!("catalogger: snapshot {arg} failed"),
                    }
                }
                "run" => {
                    let st = std::process::Command::new("sh").arg("-c").arg(arg).status();
                    eprintln!("catalogger: run → {st:?}");
                }
                "quit" => app.window.close(),
                other => eprintln!("catalogger: unknown step {other}"),
            }
        }
        eprintln!("catalogger: script done");
    });
}

fn render_window_png(window: &gtk::Window, name: &str) -> Option<PathBuf> {
    let paintable = gtk::WidgetPaintable::new(Some(window));
    let snapshot = gtk::Snapshot::new();
    paintable.snapshot(&snapshot, window.width() as f64, window.height() as f64);
    let node = snapshot.to_node()?;
    let texture = window.renderer()?.render_texture(&node, None);
    let path = glib::tmp_dir().join(name);
    texture.save_to_png(&path).ok()?;
    Some(path)
}
