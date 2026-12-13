//! The sidebar's operations box: copying, moving, trashing and deleting,
//! with a real bar (the total is known before it starts), what is in hand,
//! the speed and time left for copies, and Stop. Operations run one at a
//! time; one started meanwhile waits its turn (`State::op_queue`).

use super::App;
use crate::ops::Outcome;
use adw::prelude::*;
use gtk::{gio, glib};
use std::rc::Rc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

/// Something waiting for the operation running now.
pub type QueuedOp = Box<dyn FnOnce(&Rc<App>)>;

/// What an operation's worker reports: done, total, the item in hand.
pub type Report<'a> = &'a (dyn Fn(u64, u64, &str) + Sync);

impl App {
    pub(super) fn setup_opbox(self: &Rc<Self>) {
        let weak = Rc::downgrade(self);
        self.side.op.cancel.connect_clicked(move |b| {
            if let Some(app) = weak.upgrade()
                && let Some(c) = &app.state.borrow().op_cancel
            {
                c.store(true, Ordering::Relaxed);
                b.set_sensitive(false);
                app.side.op.detail.set_text("Stopping…");
            }
        });
    }

    /// Whether an operation runs; if so, `op` waits its turn (with a word in
    /// the box) and true is returned.
    pub(super) fn queue_if_busy(self: &Rc<Self>, op: QueuedOp) -> bool {
        if !self.state.borrow().busy {
            return false;
        }
        let n = {
            let mut st = self.state.borrow_mut();
            st.op_queue.push_back(op);
            st.op_queue.len()
        };
        self.toast(&if n == 1 { "It starts when the operation running now ends".to_string() } else { format!("It starts after {} operations", n) });
        self.side.op.title.set_tooltip_text(Some(&format!("Then: {n} more")));
        true
    }

    /// Starts the next waiting operation, if any.
    pub(super) fn pump_ops(self: &Rc<Self>) {
        if self.state.borrow().busy {
            return;
        }
        let next = self.state.borrow_mut().op_queue.pop_front();
        self.side.op.title.set_tooltip_text(None);
        if let Some(op) = next {
            op(self);
        }
    }

    /// Runs `work` on a worker with the operations box: `title`, a bar,
    /// "1,234 of 5,000 · name" (or, `bytes`, sizes with speed and time
    /// left), and Stop. `then` gets the outcome.
    pub(super) fn run_op_boxed<F>(self: &Rc<Self>, title: String, bytes: bool, work: F, then: impl FnOnce(&Rc<App>, Outcome) + 'static)
    where
        F: FnOnce(Report, &AtomicBool) -> Result<Outcome, String> + Send + 'static,
    {
        let cancel = Arc::new(AtomicBool::new(false));
        {
            let mut st = self.state.borrow_mut();
            st.busy = true;
            st.op_cancel = Some(cancel.clone());
        }
        self.update_actions();
        let b = &self.side.op;
        b.title.set_text(&title);
        b.detail.set_text("Starting…");
        b.bar.set_fraction(0.0);
        b.cancel.set_sensitive(true);
        b.cancel.set_tooltip_text(Some(&format!("Stop {}", stop_what(&title))));
        b.root.set_visible(true);
        let started = Instant::now();
        let (tx, rx) = async_channel::unbounded::<(u64, u64, String)>();
        let weak = Rc::downgrade(self);
        glib::spawn_future_local(async move {
            while let Ok((done, total, name)) = rx.recv().await {
                let Some(app) = weak.upgrade() else { return };
                if app.state.borrow().op_cancel.as_ref().is_some_and(|c| c.load(Ordering::Relaxed)) {
                    continue;
                }
                // "index\tstatus" is for a listener (a set's group); the box shows the status.
                let shown = name.split_once('\t').map(|(_, s)| s).unwrap_or(&name);
                if !bytes && total <= 1 {
                    // One item has no steps to count: the bar pulses meanwhile.
                    pulse_while_busy(&app);
                    app.side.op.detail.set_text(shown);
                } else {
                    app.side.op.bar.set_fraction(if total == 0 { 0.0 } else { (done as f64 / total as f64).min(1.0) });
                    app.side.op.detail.set_text(&detail(done, total, shown, bytes, started.elapsed()));
                }
                let listener = app.state.borrow().op_listener.clone();
                if let Some(l) = listener {
                    l(done, total, &name);
                }
            }
        });
        let weak = Rc::downgrade(self);
        glib::spawn_future_local(async move {
            let r = gio::spawn_blocking(move || {
                // At most ten reports a second reach the box.
                let last = Mutex::new(Instant::now() - Duration::from_secs(1));
                let report = move |done: u64, total: u64, name: &str| {
                    let mut l = last.lock().unwrap_or_else(|e| e.into_inner());
                    if l.elapsed() >= Duration::from_millis(100) || done >= total {
                        *l = Instant::now();
                        let _ = tx.send_blocking((done, total, name.to_string()));
                    }
                };
                work(&report, &cancel)
            })
            .await;
            let Some(app) = weak.upgrade() else { return };
            {
                let mut st = app.state.borrow_mut();
                st.busy = false;
                st.op_cancel = None;
            }
            app.side.op.root.set_visible(false);
            let long = started.elapsed() > Duration::from_secs(10);
            match r {
                Ok(Ok(out)) => {
                    if long && !app.window.is_active() {
                        let n = gio::Notification::new(if out.stopped { "Stopped" } else { "Done" });
                        n.set_body(Some(&title));
                        if let Some(a) = app.window.application() {
                            a.send_notification(Some("operation"), &n);
                        }
                    }
                    then(&app, out);
                    app.tell_other_windows();
                }
                Ok(Err(e)) => app.error("Could Not Do That", &e),
                Err(_) => app.error("Could Not Do That", "The operation stopped unexpectedly."),
            }
            app.update_actions();
            app.pump_ops();
        });
    }
}

/// "Stop Moving to the Trash" from "Moving 12 items to the Trash".
fn stop_what(title: &str) -> String {
    for (start, what) in [("Moving", "Moving"), ("Copying", "Copying"), ("Deleting", "Deleting"), ("Keeping", "Trashing the Copies")] {
        if title.starts_with(start) {
            return if what == "Moving" && title.ends_with("to the Trash") { "Moving to the Trash".into() } else { what.into() };
        }
    }
    String::new()
}

/// Pulses the operations box's bar until the operation ends (once).
fn pulse_while_busy(app: &Rc<App>) {
    if app.side.op.bar.has_css_class("pulsing") {
        return;
    }
    app.side.op.bar.add_css_class("pulsing");
    let weak = Rc::downgrade(app);
    glib::timeout_add_local(Duration::from_millis(120), move || {
        let Some(app) = weak.upgrade() else { return glib::ControlFlow::Break };
        if !app.state.borrow().busy || !app.side.op.root.is_visible() {
            app.side.op.bar.remove_css_class("pulsing");
            return glib::ControlFlow::Break;
        }
        app.side.op.bar.pulse();
        glib::ControlFlow::Continue
    });
}

/// "1,234 of 5,000 · name", or for bytes "1.2 GB of 4.5 GB · 35 MB/s ·
/// about 2 minutes left · name".
fn detail(done: u64, total: u64, name: &str, bytes: bool, elapsed: Duration) -> String {
    let digits = |n: u64| super::sidebar::group_digits(n as i64);
    // Before the total is known: only what is going on ("Counting…").
    if total == 0 {
        return name.to_string();
    }
    let mut parts = Vec::new();
    if bytes {
        parts.push(format!("{} of {}", glib::format_size(done), glib::format_size(total)));
        let secs = elapsed.as_secs_f64();
        if secs >= 3.0 && done > 0 {
            let speed = done as f64 / secs;
            parts.push(format!("{}/s", glib::format_size(speed as u64)));
            let left = (total.saturating_sub(done)) as f64 / speed;
            parts.push(match left as u64 {
                0..60 => "less than a minute left".to_string(),
                60..120 => "about a minute left".to_string(),
                s if s < 3600 => format!("about {} minutes left", s / 60),
                s => format!("about {} hours left", s / 3600),
            });
        }
    } else {
        parts.push(format!("{} of {}", digits(done), digits(total)));
    }
    if !name.is_empty() {
        parts.push(name.to_string());
    }
    parts.join(" · ")
}
