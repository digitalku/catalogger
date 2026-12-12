mod apps;
mod catalog;
mod config;
mod db;
mod dupes;
mod exclude;
mod filetype;
mod mounts;
mod ops;
mod query;
mod scanner;
mod thumbjob;
mod thumbs;
mod ui;

fn main() -> gtk::glib::ExitCode {
    ui::run()
}
