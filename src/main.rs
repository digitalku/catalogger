mod catalog;
mod config;
mod db;
mod exclude;
mod mounts;
mod ops;
mod scanner;
mod thumbs;
mod ui;

fn main() -> gtk::glib::ExitCode {
    ui::run()
}
