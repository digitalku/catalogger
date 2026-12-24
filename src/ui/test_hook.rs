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
//! diskclick:N        click the sidebar's disk row N
//! go:REL               open a folder of the current disk
//! meta:KEY=VALUE       set a catalog setting and list again
//! search:TEXT          search ("" ends the search)
//! type:TEXT            put TEXT in the search entry as typed (searches after its pause)
//! enter                press Enter in the search entry
//! scopemenu            open the scope menu and print its items (wait:1 before snap)
//! scope:N              where search looks: 0 every location, 1 this location, 2 this folder, 3 this folder including not indexed
//! pattern:all|PAT      add an exclude pattern as the settings do (`N|PAT`: the N-th disk only)
//! hidden:1|0           switch Exclude Hidden Folders as Preferences does
//! scanexclude          exclude the top folder the running scan is in
//! backup:PARENT        back the catalog up into a new folder inside PARENT (no chooser)
//! restore:FOLDER       restore from the backup FOLDER (asks first: respond:restore)
//! restorenew:B>PARENT  restore backup B into a new catalog folder inside PARENT
//! locate:N|FOLDER      Locate… for the N-th disk at FOLDER (asks: respond:use)
//! keepall              Identical Files' button for every set shown (asks: respond:ok)
//! view                 switch between grid and list
//! tag:NAME             tag the selection with NAME
//! inspector:1|0        show or hide the inspector
//! itag:NAME            type NAME in the inspector's tag field and press Enter
//! untag:NAME           take tag NAME off what the inspector shows (its ×)
//! note:TEXT            type TEXT as the note in the inspector (\n: new line) and save it
//! source:TEXT          type TEXT as the source in the inspector and save it
//! columns:A,B          the list columns shown besides Name (Size, Modified, Rating, Source)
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
//! idle                 wait until no scan, operation, list load, thumbnail or duplicates job runs
//! snap:NAME            save the window to $TMPDIR/catalogger-NAME.png
//! window:new|N        open a window, or act on the Nth (steps after act there)
//! closewindow / windows close this window / print the open windows' titles
//! snapnow:NAME         the same 250 ms after the step before, while a list may still load
//! snapfast:NAME        the same 40 ms after (an operation's box while it runs)
//! run:COMMAND          run a shell command and wait for it
//! notetype:TEXT      type TEXT into the inspector's note without leaving it
//! tagtick:NAME        tick or untick NAME in the search bar's Tags menu
//! tagfind:TEXT        type TEXT in the Tags menu's search and press Enter
//! tagrule:any|all      switch that menu's rule
//! tagview               print the query, the Tags button and the rule
//! tagspage             open the Tags page
//! tagchoose:A,B         choose tags A and B on the Tags page
//! tp:ACTION[:ARG]       run a Tags page action (show, rename, delete, color:red, …)
//! dialogtext:TEXT    type TEXT into the first entry (or entry row) of the alert on top
//! roostprops:PATH     Import File Properties from PATH into the folder on screen (roost-props, temporary)
//! combo:N          choose item N of the first combo row of the alert on top
//! dupechoose:S,C     choose copy C of Identical Files' set S (from 0); dupefolder:S,C clicks its Show in Folder
//! dupekeeps           print each set's chosen copy
//! active              print which window is active and its desktop notifications
//! spinrow:TITLE[=N]  bring the dialog's row TITLE into view (a spin row: setting it to N; prints it and the stored dupes limit) (wait:1 after opening the dialog, or it cannot scroll yet)
//! suggestions        print what the search field offers
//! pathbar              print whether the path bar is shown
//! excludecode:1|0    switch Exclude Code Files from Index as Preferences does (asks: respond:ok)
//! results             print the title's subtitle, the page shown and the rows' paths
//! quit                 close the window
//! ```

use super::{App, Location};
use adw::prelude::*;
use gtk::glib;
use std::path::PathBuf;
use std::rc::Rc;
use std::time::Duration;

/// `CATALOGGER_STALLS=1`: reports every main-loop stall over 50 ms (the
/// window not answering), with the test step running if there is one.
pub fn watch_stalls() {
    static STARTED: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);
    if std::env::var("CATALOGGER_STALLS").ok().as_deref() != Some("1") || STARTED.swap(true, std::sync::atomic::Ordering::Relaxed) {
        return;
    }
    let last = std::cell::Cell::new(std::time::Instant::now());
    glib::timeout_add_local(Duration::from_millis(5), move || {
        let now = std::time::Instant::now();
        let gap = now.duration_since(last.get()).as_millis();
        if gap > 50 {
            let step = STEP.with(|s| s.borrow().clone());
            eprintln!("catalogger: stall {gap} ms (step {step})");
        }
        last.set(now);
        glib::ControlFlow::Continue
    });
}

/// Prints `text` as a `catalogger:` line while a test script runs (what the
/// headless check cannot see, such as desktop notifications).
pub fn note(text: &str) {
    if std::env::var_os("CATALOGGER_TEST").is_some_and(|s| !s.is_empty()) {
        eprintln!("catalogger: {text}");
    }
}

thread_local! {
    static STEP: std::cell::RefCell<String> = std::cell::RefCell::new("-".into());
}

pub fn start(app: &Rc<App>) {
    // Once, in the first window; `window:` steps move to another.
    static STARTED: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);
    if STARTED.swap(true, std::sync::atomic::Ordering::Relaxed) {
        return;
    }
    let Some(script) = std::env::var("CATALOGGER_TEST").ok().filter(|s| !s.is_empty()) else { return };
    let mut weak = Rc::downgrade(app);
    glib::spawn_future_local(async move {
        glib::timeout_future(Duration::from_millis(600)).await;
        for step in script.split(';').map(str::trim).filter(|s| !s.is_empty()) {
            // A step acts on the list once it is loaded (`loader.rs`);
            // `snapnow` catches the load itself.
            for _ in 0..if step.starts_with("snapnow:") || step.starts_with("snapfast:") { 0 } else { 500 } {
                match weak.upgrade() {
                    Some(app) if app.state.borrow().loading || app.state.borrow().paging.as_ref().is_some_and(|p| p.busy) => {}
                    _ => break,
                }
                glib::timeout_future(Duration::from_millis(20)).await;
            }
            // A window closed by a step: the steps go on in the first one left.
            let open = |a: &Rc<App>| super::WINDOWS.with(|w| w.borrow().iter().any(|x| Rc::ptr_eq(x, a)));
            let Some(app) = weak.upgrade().filter(open).or_else(|| super::WINDOWS.with(|w| w.borrow().first().cloned())) else { return };
            weak = Rc::downgrade(&app);
            let (cmd, arg) = step.split_once(':').unwrap_or((step, ""));
            eprintln!("catalogger: step {step}");
            if !matches!(cmd, "wait" | "idle") {
                STEP.with(|s| *s.borrow_mut() = step.to_string());
            }
            match cmd {
                // `window:new` opens a window, `window:N` acts on the Nth; the
                // steps after act there.
                "window" => {
                    let target = if arg == "new" {
                        app.window.application().and_downcast::<adw::Application>().map(|a| super::windows::new_window(&a))
                    } else {
                        super::WINDOWS.with(|w| w.borrow().get(arg.parse::<usize>().unwrap_or(0)).cloned())
                    };
                    if let Some(t) = target {
                        t.window.present();
                        weak = Rc::downgrade(&t);
                    }
                }
                "closewindow" => app.window.close(),
                // Whether each window is the active one, and the desktop
                // notifications it holds.
                "active" => {
                    for (i, w) in super::WINDOWS.with(|w| w.borrow().clone()).iter().enumerate() {
                        eprintln!("catalogger: window {i} active={} notifications {:?}", w.window.is_active(), w.state.borrow().notifications);
                    }
                }
                // Clean Up Catalog without its question.
                "cleanup" => app.run_clean_up(),
                "windows" => {
                    let titles: Vec<String> = super::WINDOWS.with(|w| w.borrow().iter().map(|a| format!("{} visible={}", a.window.title().unwrap_or_default(), a.window.is_visible())).collect());
                    eprintln!("catalogger: windows {titles:?}");
                }
                "open" => app.open_catalog(PathBuf::from(arg)),
                "new" => app.create_catalog(PathBuf::from(arg)),
                // As Open Catalog… and New Catalog… after their chooser.
                "opencatalog" => app.open_catalog_from_menu(PathBuf::from(arg)),
                "newcatalog" => app.create_catalog_from_menu(PathBuf::from(arg)),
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
                "diskclick" => {
                    // As a click on the sidebar's disk row N: chosen, then activated.
                    if let Some(row) = app.side.list.row_at_index(arg.parse().unwrap_or(0)) {
                        app.side.list.select_row(Some(&row));
                        row.activate();
                    }
                }
                "disk" => {
                    let id = app.state.borrow().volumes.get(arg.parse::<usize>().unwrap_or(0)).map(|v| v.vol.id);
                    if let Some(id) = id {
                        app.navigate(Location::Folder { volume_id: id, rel: String::new() });
                    }
                }
                "moveloc" => {
                    // As a drag of the sidebar's location FROM to the gap GAP
                    // (0 before the first); prints the order.
                    let (from, gap) = arg.split_once(',').unwrap_or((arg, "0"));
                    let id = app.state.borrow().volumes.get(from.parse::<usize>().unwrap_or(0)).map(|v| v.vol.id);
                    if let Some(id) = id {
                        app.move_location(id, gap.parse().unwrap_or(0));
                    }
                    let names: Vec<String> = app.state.borrow().volumes.iter().map(|v| v.vol.name.clone()).collect();
                    eprintln!("catalogger: locations {}", names.join(", "));
                }
                "history" => {
                    // The Undo and Redo steps, oldest first.
                    let h = app.history.borrow();
                    let labels = |v: &[super::undo::Step]| v.iter().map(|s| s.label.clone()).collect::<Vec<_>>().join(", ");
                    eprintln!("catalogger: history undo [{}] redo [{}]", labels(&h.undo), labels(&h.redo));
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
                "type" => {
                    // As typed: the entry's own pause decides when to search.
                    app.br.search_bar.set_search_mode(true);
                    app.br.search_entry.grab_focus();
                    app.br.search_entry.set_text(arg);
                    app.br.search_entry.set_position(-1);
                }
                "enter" => {
                    app.br.search_entry.emit_activate();
                }
                "scope" => app.br.search_scope.set_selected(arg.parse().unwrap_or(0)),
                "scopemenu" => {
                    // Opens the scope menu (wait:1, then snap) and prints its
                    // items as written: text, greyed out or not, tooltip.
                    app.br.search_scope.emit_by_name::<()>("activate", &[]);
                    let weak = Rc::downgrade(&app);
                    glib::timeout_add_local_once(std::time::Duration::from_millis(500), move || {
                        let Some(app) = weak.upgrade() else { return };
                        let mut items: Vec<(u32, bool, String)> = Vec::new();
                        for (w, list) in app.br.scope_items.borrow().iter() {
                            let Some(i) = w.upgrade() else { continue };
                            let Some(b) = i.child() else { continue };
                            let label = b.first_child().and_then(|c| c.next_sibling()).and_downcast::<gtk::Label>().map(|l| l.text().to_string()).unwrap_or_default();
                            let tip = b.tooltip_text().map(|t| t.to_string()).unwrap_or_default();
                            items.push((i.position(), *list, format!("{label} sensitive={} tip={tip:?}", b.is_sensitive())));
                        }
                        items.sort();
                        for (pos, list, t) in items {
                            eprintln!("catalogger: scope item {pos} {} {t}", if list { "menu" } else { "button" });
                        }
                    });
                }
                "excludecode" => app.set_code_excluded(arg == "1", || {}),
                "results" => {
                    let mut paths = Vec::new();
                    for i in 0..app.br.store.n_items() {
                        if let Some(r) = app.br.store.item(i).and_then(|o| super::browser::row_of(&o)) {
                            paths.push(r.rel);
                        }
                    }
                    let page = app.br.stack.visible_child_name().unwrap_or_default();
                    let status = if page == "status" { format!(" {:?}", app.br.status.title()) } else { String::new() };
                    eprintln!("catalogger: results {:?} page {page}{status} rows {paths:?}", app.br.title.subtitle());
                }
                "hidden" => app.set_hidden_excluded(arg == "1", || {}),
                "backup" => app.back_up_into(PathBuf::from(arg)),
                // The Identical Files page: scroll so set N is at the top,
                // click set N's Keep Selected, print the set at the top.
                "dupescroll" | "dupekeep" | "dupetop" => {
                    let w = &app.br.dupes_page;
                    let mut sets = Vec::new();
                    let mut c = w.sets.first_child();
                    while let Some(x) = c {
                        c = x.next_sibling();
                        sets.push(x);
                    }
                    let n: usize = arg.parse().unwrap_or(0);
                    let adj = w.scroller.vadjustment();
                    let inner = w.scroller.child().unwrap();
                    let y_of = |g: &gtk::Widget| g.compute_point(&inner, &gtk::graphene::Point::new(0.0, 0.0)).map_or(0.0, |p| p.y() as f64);
                    match cmd {
                        "dupescroll" => {
                            if let Some(g) = sets.get(n) {
                                // The viewport's own place, shifted by the scroll.
                                adj.set_value(adj.value() + y_of(g));
                            }
                        }
                        "dupekeep" => {
                            let b = sets.get(n).and_then(|g| {
                                let st = app.state.borrow();
                                st.review.as_ref()?.groups.values().find(|r| r.widget.upcast_ref::<gtk::Widget>() == g).map(|r| r.keep_button.clone())
                            });
                            if let Some(b) = b {
                                b.grab_focus();
                                b.emit_clicked();
                            }
                        }
                        _ => {
                            let top = sets.iter().position(|g| y_of(g) + g.height() as f64 > 1.0);
                            let name = top.and_then(|i| sets[i].downcast_ref::<adw::PreferencesGroup>().map(|g| g.title().to_string()));
                            let more = if w.more.is_visible() { w.more.label().to_string() } else { String::new() };
                            eprintln!("catalogger: dupes {} sets, scroll {:.0}, top #{:?} {:?} subtitle {:?} more {:?} switch {} button {:?} sensitive {} note {:?}", sets.len(), adj.value(), top, name, app.br.title.subtitle(), more, w.attached_only.is_active(), w.all_button.label().unwrap_or_default(), w.all_button.is_sensitive(), w.all_note.label());
                        }
                    }
                }
                // SET,COPY: choose copy COPY of set SET (as shown, from 0),
                // or click its Show in Folder; dupekeeps prints each set's
                // chosen copy.
                "dupechoose" | "dupefolder" | "dupekeeps" => {
                    let mut sets = Vec::new();
                    let mut c = app.br.dupes_page.sets.first_child();
                    while let Some(x) = c {
                        c = x.next_sibling();
                        sets.push(x);
                    }
                    let group_of = |g: &gtk::Widget| {
                        let st = app.state.borrow();
                        st.review.as_ref()?.groups.values().find(|r| r.widget.upcast_ref::<gtk::Widget>() == g).map(|r| (r.set.clone(), r.keep.clone()))
                    };
                    // The widgets of a kind under `w`, in order.
                    fn under<T: IsA<gtk::Widget>>(w: &gtk::Widget, out: &mut Vec<T>) {
                        let mut c = w.first_child();
                        while let Some(x) = c {
                            c = x.next_sibling();
                            if let Some(t) = x.downcast_ref::<T>() {
                                out.push(t.clone());
                            }
                            under(&x, out);
                        }
                    }
                    let (s, k) = arg.split_once(',').unwrap_or((arg, "0"));
                    let (s, k): (usize, usize) = (s.parse().unwrap_or(0), k.parse().unwrap_or(0));
                    match cmd {
                        "dupechoose" => {
                            let mut checks: Vec<gtk::CheckButton> = Vec::new();
                            if let Some(g) = sets.get(s) {
                                under(g, &mut checks);
                            }
                            match checks.get(k) {
                                Some(c) => c.set_active(true),
                                None => eprintln!("catalogger: dupechoose {arg}: no such copy"),
                            }
                        }
                        "dupefolder" => {
                            let mut buttons: Vec<gtk::Button> = Vec::new();
                            if let Some(g) = sets.get(s) {
                                under(g, &mut buttons);
                            }
                            buttons.retain(|b| b.tooltip_text().as_deref() == Some("Show in Folder"));
                            match buttons.get(k) {
                                Some(b) => b.emit_clicked(),
                                None => eprintln!("catalogger: dupefolder {arg}: no such copy"),
                            }
                        }
                        _ => {
                            for (i, g) in sets.iter().enumerate() {
                                let mut checks: Vec<gtk::CheckButton> = Vec::new();
                                under(g, &mut checks);
                                let shown = checks.iter().position(|c| c.is_active());
                                if let Some((set, keep)) = group_of(g) {
                                    let kept = *keep.borrow();
                                    eprintln!("catalogger: dupekeeps set {i}: keep {kept} {:?} (shown {shown:?})", set.copies.get(kept).map(|e| e.path.clone()));
                                }
                            }
                        }
                    }
                }
                // Identical Files' Attached Disks Only switch: on or off.
                "dupesattached" => app.br.dupes_page.attached_only.set_active(arg == "on"),
                "keepall" => {
                    // As the all-sets button is clicked (its bar replaces it).
                    let b = app.state.borrow().review.as_ref().map(|_| app.br.dupes_page.all_button.clone());
                    match b {
                        Some(b) => b.emit_clicked(),
                        None => app.confirm_keep_all(),
                    }
                }
                "locate" => {
                    // N|FOLDER: the N-th disk is now at FOLDER (no chooser).
                    if let Some((n, p)) = arg.split_once('|') {
                        let id = app.state.borrow().volumes.get(n.parse::<usize>().unwrap_or(0)).map(|v| v.vol.id);
                        if let Some(id) = id {
                            app.locate_at(id, PathBuf::from(p));
                        }
                    }
                }
                "restorenew" => {
                    // A backup into a new catalog folder: BACKUP>PARENT.
                    if let Some((b, p)) = arg.split_once('>') {
                        app.restore_into(PathBuf::from(b), PathBuf::from(p));
                    }
                }
                "restore" => {
                    if let Some(cat) = app.catalog_dir() {
                        app.confirm_restore(cat, PathBuf::from(arg));
                    }
                }
                "scanexclude" => {
                    // The top folder of what is being scanned, as the item menu would.
                    let target = app.state.borrow().scan.as_ref().map(|s| (s.volume_id, s.current.split('/').next().unwrap_or("").to_string()));
                    eprintln!("catalogger: scan is in {target:?}");
                    if let Some((v, top)) = target.filter(|t| !t.1.is_empty()) {
                        app.exclude_folder_at(&format!("{v}/{top}"));
                    }
                }
                "pattern" => {
                    // As added in the settings: `all|PAT` or `N|PAT` (the N-th disk).
                    let (scope, pat) = arg.split_once('|').unwrap_or(("all", arg));
                    let volume = scope.parse::<usize>().ok().and_then(|i| app.state.borrow().volumes.get(i).map(|v| v.vol.id));
                    app.add_patterns(volume, vec![pat.to_string()], |_| {});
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
                // The inspector's tag field: focus it (and type), print its
                // list; `TEXT>N` puts on row N.
                "tagfield" => {
                    let (text, take) = match arg.split_once('>') {
                        Some((t, n)) => (t, n.parse::<i32>().ok()),
                        None => (arg, None),
                    };
                    app.insp.tag_entry.grab_focus();
                    app.insp.tag_entry.set_text(text);
                    app.refresh_tag_field();
                    app.print_tag_field();
                    if let Some(n) = take {
                        app.take_tag_row(n);
                        app.print_tag_field();
                    }
                }
                // Only moves the focus into the tag field (what opens its
                // list is left to the field); `tagprint` prints the list.
                "tagfocus" => {
                    app.insp.tag_entry.grab_focus();
                }
                "tagprint" => app.print_tag_field(),
                "tagblur" => {
                    if app.state.borrow().shows_list() {
                        app.br.list.grab_focus();
                    } else {
                        app.br.grid.grab_focus();
                    }
                }
                "chipclick" => match app.chip_named(arg) {
                    Some((_, b)) => b.emit_clicked(),
                    None => eprintln!("catalogger: no chip “{arg}”"),
                },
                // A chip's menu: `NAME` prints it, `NAME,ITEM` runs chip.ITEM.
                "chipmenu" => {
                    let (name, item) = arg.split_once(',').map_or((arg, None), |(n, i)| (n, Some(i)));
                    match app.chip_named(name) {
                        Some((chip, _)) => app.chip_menu_step(name, chip.has_css_class("partial"), item, &chip),
                        None => eprintln!("catalogger: no chip “{name}”"),
                    }
                }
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
                "notetype" => {
                    // Typed into the note, not saved: the note keeps the focus.
                    app.show_inspector();
                    app.insp.note_view.grab_focus();
                    app.insp.note_view.buffer().set_text(&arg.replace("\\n", "\n"));
                }
                "note" => {
                    app.show_inspector();
                    app.insp.note_view.buffer().set_text(&arg.replace("\\n", "\n"));
                    app.save_note();
                }
                "source" => {
                    // Typed into the inspector's Source and saved (after
                    // `action:source-replace-all;respond:ok` too).
                    if !app.br.inspector_split.shows_sidebar() {
                        app.show_inspector();
                    }
                    app.insp.source.entry.set_text(arg);
                    app.save_source();
                }
                "columns" => {
                    // The list columns shown besides Name, e.g. `Size,Source`.
                    let on: Vec<&str> = arg.split(',').map(str::trim).collect();
                    for c in super::columns::OPTIONAL {
                        app.show_column(c, on.contains(c));
                    }
                }
                "unselect" => {
                    app.br.selection.unselect_all();
                }
                "keep" => {
                    // Keep copy N of the first open set of identical files, trash the others.
                    let set = app.state.borrow().catalog.as_ref().and_then(|c| crate::db::dupe_sets(&c.conn, None).ok()).and_then(|s| s.into_iter().next());
                    if let Some(set) = set {
                        app.keep_one(set, arg.parse().unwrap_or(0));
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
                "subfolders" => app.set_subfolders(arg == "1"),
                // Star ratings: the selection rated; a click on a sidebar row; the folder filter.
                "rate" => {
                    let rows = app.selected_rows();
                    app.rate_rows(&rows, arg.parse().unwrap_or(0));
                }
                "ratingrow" => {
                    let l = &app.side.ratings_list;
                    let mut c = l.first_child();
                    while let Some(w) = c {
                        if w.widget_name() == arg {
                            l.emit_by_name::<()>("row-activated", &[&w]);
                        }
                        c = w.next_sibling();
                    }
                }
                "minstars" => app.set_min_stars(arg.parse().unwrap_or(0)),
                // A custom thumbnail from a picture file, on the selection (no portal headless).
                "customthumb" => {
                    let rows: Vec<_> = app.selected_rows().into_iter().filter(|r| r.id.is_some()).collect();
                    let p = std::path::PathBuf::from(arg);
                    let size = app.thumb_size();
                    app.set_custom_thumb(rows, move || crate::thumbs::from_picture_file(&p, size));
                }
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
                "tagspage" => app.open_tags_page(),
                // roost-props (temporary): import an export into the folder on screen (no chooser).
                "roostprops" => {
                    let here = match &app.state.borrow().location {
                        super::Location::Folder { volume_id, rel } => Some((*volume_id, rel.clone())),
                        _ => None,
                    };
                    if let Some((v, rel)) = here {
                        app.import_properties(v, rel, PathBuf::from(arg));
                    }
                }
                "tagchoose" => {
                    // Chooses the listed tags named (comma separated) on the Tags page.
                    let names: Vec<String> = arg.split(',').map(|n| n.trim().to_lowercase()).collect();
                    app.choose_tags_named(&names);
                }
                "tp" => {
                    let (name, target) = arg.split_once(':').map_or((arg, None), |(n, t)| (n, Some(t.to_variant())));
                    app.tags_page_action(name, target.as_ref());
                }
                "tagtick" => {
                    // Ticks or unticks a tag in the search bar's Tags menu.
                    let on = !crate::query::tag_view(&app.br.search_entry.text()).tags.iter().any(|t| t.eq_ignore_ascii_case(arg));
                    app.tick_tag(arg, on);
                }
                "tagfind" => {
                    // Typed into the Tags menu's search, then Enter.
                    app.fill_tag_pick();
                    app.br.tag_pick.filter.set_text(arg);
                    app.br.tag_pick.filter.emit_activate();
                }
                "tagrule" => app.br.tag_pick.rule.set_active_name(Some(arg)),
                // Opens the search bar's Tags menu; tagrows prints what it lists.
                "tagmenu" if arg == "close" => app.br.tag_pick.popover.popdown(),
                "tagmenu" => app.br.tag_pick.popover.popup(),
                "tagrows" => app.print_tag_rows(),
                "tagview" => {
                    // The query and what the Tags button and its menu say.
                    app.fill_tag_pick();
                    let v = crate::query::tag_view(&app.br.search_entry.text());
                    eprintln!(
                        "catalogger: tagview query={:?} button={:?} rule={:?} editable={}",
                        app.br.search_entry.text(),
                        app.br.tag_pick.button.label().unwrap_or_default(),
                        app.br.tag_pick.rule.active_name().unwrap_or_default(),
                        v.editable
                    );
                }
                "combo" => {
                    // Chooses item N of the first combo row of the alert on top.
                    let row = app.window.visible_dialog().and_downcast::<adw::AlertDialog>().and_then(|d| d.extra_child()).and_then(|c| c.first_child()).and_downcast::<adw::ComboRow>();
                    if let Some(r) = row {
                        r.set_selected(arg.parse().unwrap_or(0));
                        eprintln!("catalogger: combo {}", r.selected());
                    }
                }
                "dialogtext" => {
                    // Types into the first entry row of the alert on top, or
                    // its entry (a name asked for: `ask_name`).
                    let extra = app.window.visible_dialog().and_downcast::<adw::AlertDialog>().and_then(|d| d.extra_child());
                    if let Some(e) = extra.as_ref().and_then(|c| c.downcast_ref::<gtk::Entry>()) {
                        e.set_text(arg);
                    } else if let Some(r) = extra.and_then(|c| c.first_child()).and_downcast::<adw::EntryRow>() {
                        r.set_text(arg);
                    }
                }
                "spinrow" => {
                    // A row of the dialog on top (Preferences), by title; a
                    // spin row's value can be set.
                    let (title, value) = match arg.split_once('=') {
                        Some((t, v)) => (t, v.parse::<f64>().ok()),
                        None => (arg, None),
                    };
                    let mut stack: Vec<gtk::Widget> = app.window.visible_dialog().map(|d| d.upcast()).into_iter().collect();
                    let mut found = None;
                    while let Some(w) = stack.pop() {
                        if let Some(r) = w.downcast_ref::<adw::PreferencesRow>().filter(|r| r.title() == title) {
                            found = Some(r.clone());
                            break;
                        }
                        let mut c = w.first_child();
                        while let Some(x) = c {
                            c = x.next_sibling();
                            stack.push(x);
                        }
                    }
                    match found {
                        Some(r) => {
                            let spin = r.downcast_ref::<adw::SpinRow>();
                            if let (Some(s), Some(v)) = (spin, value) {
                                s.set_value(v);
                            }
                            if let Some(sw) = r.ancestor(gtk::ScrolledWindow::static_type()).and_downcast::<gtk::ScrolledWindow>()
                                && let Some(p) = r.compute_point(&sw, &gtk::graphene::Point::new(0.0, 0.0))
                            {
                                let adj = sw.vadjustment();
                                adj.set_value(adj.value() + p.y() as f64 - 80.0);
                            }
                            let kb = app.state.borrow().catalog.as_ref().map(|c| crate::dupes::min_kb(&c.conn));
                            match spin {
                                Some(s) => eprintln!("catalogger: spinrow {title} = {} (dupes_min_kb {kb:?})", s.value()),
                                None => eprintln!("catalogger: spinrow {title} shown"),
                            }
                        }
                        None => eprintln!("catalogger: spinrow {title} not found"),
                    }
                }
                "respond" => {
                    // Answer the alert on top as if its button ID were pressed.
                    if let Some(d) = app.window.visible_dialog().and_downcast::<adw::AlertDialog>() {
                        // With its detail, so `connect_response(Some(id))` hears it.
                        d.emit_by_name_with_details::<()>("response", glib::Quark::from_str(arg), &[&arg]);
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
                        let paging = st.paging.as_ref().is_some_and(|p| p.busy || p.want_all);
                        if st.scan.is_none() && st.queue.is_empty() && !st.busy && !st.loading && !paging && st.folder_thumbs.is_none() && st.disk_thumbs.is_none() {
                            break;
                        }
                    }
                }
                "snap" | "snapnow" | "snapfast" => {
                    drop(app);
                    // Let a frame be drawn, thumbnails included, first.
                    let ms = match cmd {
                        "snap" => 500,
                        "snapnow" => 250,
                        _ => 40,
                    };
                    glib::timeout_future(Duration::from_millis(ms)).await;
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
                "suggestions" => {
                    // What the search field offers now (a popover is not in snapshots).
                    let shown = app.br.suggest.is_visible();
                    eprintln!("catalogger: suggestions {} {:?}", if shown { "shown" } else { "hidden" }, app.state.borrow().suggest_inserts);
                }
                "pathbar" => {
                    let shown = app.br.path_row.is_visible() && app.br.path_scroller.is_visible();
                    eprintln!("catalogger: path bar {}", if shown { "shown" } else { "hidden" });
                }
                "toastbutton" => {
                    // Clicks the button labelled `arg` of a toast on screen.
                    fn find(w: &gtk::Widget, label: &str) -> Option<gtk::Button> {
                        if let Some(b) = w.downcast_ref::<gtk::Button>()
                            && b.label().is_some_and(|l| l == label)
                        {
                            return Some(b.clone());
                        }
                        let mut c = w.first_child();
                        while let Some(child) = c {
                            if let Some(b) = find(&child, label) {
                                return Some(b);
                            }
                            c = child.next_sibling();
                        }
                        None
                    }
                    match find(app.toasts.upcast_ref(), arg) {
                        Some(b) => b.emit_clicked(),
                        None => eprintln!("catalogger: no toast button {arg}"),
                    }
                }
                "clipboard" => {
                    // Prints the clipboard's text (a moment later: read async).
                    app.window.clipboard().read_text_async(None::<&gtk::gio::Cancellable>, |r| {
                        println!("catalogger: clipboard {:?}", r.ok().flatten().map(|t| t.to_string()));
                    });
                }
                "menu" => {
                    // `menu:Y` (the empty space's menu) or `menu:Y,item`, at
                    // x = 300, y = Y in the file view; prints whether it
                    // scrolls once shown.
                    let (y, which) = arg.split_once(',').unwrap_or((arg, ""));
                    let w: gtk::Widget = if app.br.grid_scroller.is_mapped() { app.br.grid_scroller.clone().upcast() } else { app.br.list_scroller.clone().upcast() };
                    app.popup_menu(&w, 300.0, y.parse().unwrap_or(0.0), which == "item");
                    glib::timeout_add_local_once(Duration::from_millis(800), move || {
                        let mut stack: Vec<gtk::Widget> = vec![w];
                        let mut found = false;
                        while let Some(x) = stack.pop() {
                            if let Ok(sw) = x.clone().downcast::<gtk::ScrolledWindow>()
                                && sw.is_mapped()
                                && sw.ancestor(gtk::PopoverMenu::static_type()).is_some()
                            {
                                let a = sw.vadjustment();
                                println!("catalogger: menu contents {} shown {} scrolls {}", a.upper(), a.page_size(), a.upper() > a.page_size() + 0.5);
                                found = true;
                                break;
                            }
                            let mut c = x.first_child();
                            while let Some(ch) = c {
                                c = ch.next_sibling();
                                stack.push(ch);
                            }
                        }
                        if !found {
                            println!("catalogger: menu not shown");
                        }
                    });
                }
                "find" => app.open_find(arg),
                "viewstate" => {
                    // Where the files are: scroll, selection, find field, focus.
                    let sc = if app.state.borrow().shows_list() { &app.br.list_scroller } else { &app.br.grid_scroller };
                    let names: Vec<String> = app.selected_rows().into_iter().map(|r| r.name).collect();
                    let focus = gtk::prelude::GtkWindowExt::focus(&app.window).map(|w| w.type_().name());
                    eprintln!("catalogger: viewstate scroll {} selected {names:?} find {} focus {focus:?} active {}", sc.vadjustment().value(), app.find_state(), app.window.is_active());
                }
                "rows" => {
                    // The list held: rows, where the band is, ids listed twice, the header.
                    let rows: Vec<super::browser::Row> = (0..app.br.store.n_items()).filter_map(|i| app.br.store.item(i).as_ref().and_then(super::browser::row_of)).collect();
                    let band = rows.iter().position(|r| r.band);
                    let beneath = rows.iter().filter(|r| r.beneath).count();
                    let mut ids: Vec<i64> = rows.iter().filter_map(|r| r.id).collect();
                    ids.sort_unstable();
                    let n = ids.len();
                    ids.dedup();
                    let own_after = band.is_some_and(|b| rows[b..].iter().any(|r| !r.beneath));
                    eprintln!(
                        "catalogger: rows {} band {:?} beneath {} twice {} own-after-band {} more {} subtitle {:?}",
                        rows.len(), band, beneath, n - ids.len(), own_after, app.paging_more(), app.br.title.subtitle()
                    );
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
