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
//! meta:KEY=VALUE       set a catalog setting and list again
//! search:TEXT          search ("" ends the search)
//! view                 switch between grid and list
//! tag:NAME             tag the selection with NAME
//! inspector:1|0        show or hide the inspector
//! itag:NAME            type NAME in the inspector's tag field and press Enter
//! untag:NAME           take tag NAME off what the inspector shows (its ×)
//! note:TEXT            type TEXT as the note in the inspector (\n: new line) and save it
//! unselect             clear the selection
//! showtag:NAME         list what carries the tag NAME
//! keep:N               keep copy N of the first set of identical files, trash the rest
//! drop:PATH,…>REL      drop files on folder REL of the current disk
//! select:N|all         select the N-th item, or every item
//! action:NAME          activate win.NAME
//! vaction:NAME:N       activate win.NAME for the N-th disk
//! close                close the dialog on top
//! respond:ID           answer the alert on top with its response ID
//! wait:SECONDS         wait (scans run meanwhile)
//! idle                 wait until no scan, operation, thumbnail or duplicates job runs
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
                "tag" => {
                    // Tags the selection with NAME (made if new), straight in the catalog.
                    let ids: Vec<i64> = app.selected_rows().iter().filter_map(|r| r.id).collect();
                    if let Some(cat) = &app.state.borrow().catalog
                        && let Ok(t) = crate::db::create_tag(&cat.conn, arg, crate::db::TAG_COLORS[ids.len() % 8])
                    {
                        let _ = crate::db::set_tag(&cat.conn, &ids, t, true);
                    }
                    app.refresh_tags();
                    app.reload_view();
                }
                "showtag" => app.show_tag(arg),
                "inspector" => {
                    if arg == "1" {
                        app.show_inspector();
                    } else {
                        app.br.inspector_split.set_show_sidebar(false);
                    }
                }
                "itag" => {
                    app.insp.tag_entry.set_text(arg);
                    app.insp.tag_entry.emit_activate();
                }
                "untag" => {
                    let id = app.state.borrow().tag_list.iter().find(|t| t.name.eq_ignore_ascii_case(arg)).map(|t| t.id);
                    if let Some(id) = id {
                        app.apply_tag(id, false);
                    }
                }
                "note" => {
                    app.show_inspector();
                    app.insp.note_view.buffer().set_text(&arg.replace("\\n", "\n"));
                    app.save_note();
                }
                "unselect" => {
                    app.br.selection.unselect_all();
                }
                "keep" => {
                    // Keep copy N of the first open set of identical files, trash the others.
                    let set = app.state.borrow().catalog.as_ref().and_then(|c| crate::db::dupe_sets(&c.conn, None).ok()).and_then(|s| s.into_iter().next());
                    if let Some(set) = set {
                        app.keep_one(set, arg.parse().unwrap_or(0), None);
                    }
                }
                "drop" => {
                    // As if PATH,PATH… were dropped on the folder REL of the current disk.
                    let (paths, rel) = arg.split_once('>').unwrap_or((arg, ""));
                    let paths: Vec<PathBuf> = paths.split(',').map(PathBuf::from).collect();
                    if let Some(v) = app.current_volume()
                        && let Some(root) = v.root
                    {
                        let dest = crate::ops::Item { volume_id: v.vol.id, root, rel: rel.to_string() };
                        let cut = App::drop_action(gtk::gdk::ModifierType::empty(), &paths, &dest) == gtk::gdk::DragAction::MOVE;
                        eprintln!("catalogger: drop {}", if cut { "moves" } else { "copies" });
                        app.drop_paths(paths, dest, cut);
                    }
                }
                "meta" => {
                    let (k, v) = arg.split_once('=').unwrap_or((arg, ""));
                    if let Some(cat) = &app.state.borrow().catalog {
                        let _ = crate::db::meta_set(&cat.conn, k, v);
                    }
                    app.reload_view();
                }
                "flat" => app.set_flat(arg == "1"),
                "tab" => match arg {
                    "new" => app.new_tab(),
                    "close" => app.close_current_tab(),
                    "reopen" => app.reopen_tab(),
                    _ => match arg.strip_prefix("open:") {
                        // A folder of the current disk, in a new tab.
                        Some(rel) => {
                            if let Some(v) = app.current_volume() {
                                app.open_in_new_tab(Location::Folder { volume_id: v.vol.id, rel: rel.to_string() });
                            }
                        }
                        None => app.select_tab(arg.parse().unwrap_or(0)),
                    },
                },
                "filter" => {
                    // A kind (`pictures`), `all`, or extensions (`.jpg,.png`).
                    let f = if arg.starts_with('.') { crate::filetype::TypeFilter::extensions(arg) } else { crate::filetype::TypeFilter::from_id(arg) };
                    app.set_filter(f);
                }
                "cap" => {
                    app.state.borrow_mut().flat_limit = arg.parse().unwrap_or(50_000);
                    app.reload_view();
                }
                "scroll" => {
                    // To a fraction (0 to 1) of the list's length.
                    let f: f64 = arg.parse().unwrap_or(1.0);
                    for s in [&app.br.grid_scroller, &app.br.list_scroller] {
                        let a = s.vadjustment();
                        a.set_value(f * (a.upper() - a.page_size()));
                    }
                }
                "select" => {
                    if arg == "all" {
                        app.br.selection.select_all();
                    } else {
                        app.br.selection.select_item(arg.parse().unwrap_or(0), true);
                    }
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
                "respond" => {
                    // Answer the alert on top as if its button ID were pressed.
                    if let Some(d) = app.window.visible_dialog().and_downcast::<adw::AlertDialog>() {
                        d.emit_by_name::<()>("response", &[&arg]);
                        d.force_close();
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
                        if st.scan.is_none() && st.queue.is_empty() && !st.busy && st.folder_thumbs.is_none() && st.disk_thumbs.is_none() {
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
