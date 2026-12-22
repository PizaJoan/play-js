#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

mod ui;

use eframe::egui::ViewportBuilder;

const NAME: &str = "rust-runjs";

fn main() -> eframe::Result {
    let files = std::env::args_os().skip(1).map(Into::into).collect();
    let options = eframe::NativeOptions {
        viewport: ViewportBuilder::default()
            .with_title(NAME)
            .with_app_id(NAME)
            .with_icon(ui::icon())
            .with_inner_size([1100.0, 700.0])
            .with_min_inner_size([600.0, 400.0]),
        persistence_path: std::env::var_os("RUST_RUNJS_STATE").map(Into::into),
        ..Default::default()
    };
    eframe::run_native(
        NAME,
        options,
        Box::new(|context| Ok(Box::new(ui::App::new(context, files)))),
    )
}
