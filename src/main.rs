#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

mod ui;

fn main() {
    let files = std::env::args_os().skip(1).map(Into::into).collect();
    ui::run(files);
}
