mod apps;
mod catalog;
mod catalog_settings;
mod config;
mod db;
mod diskfind;
mod dupes;
mod exclude;
mod filetype;
mod mounts;
mod ops;
mod query;
mod rank;
mod roostprops; // roost-props (temporary)
mod scanner;
mod sources;
mod thumbjob;
mod thumbs;
mod ui;

fn main() -> gtk::glib::ExitCode {
    ui::run()
}
