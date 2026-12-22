//! The desktop interface.

mod app;
mod command;
mod dialogs;
mod dock;
mod document;
mod editing;
mod editor;
mod finder;
mod header;
mod highlight;
mod look;
mod outline;
mod playground;
mod results;
mod session;
mod settings;
mod sidebar;
mod status;
mod storage;
mod tabs;
mod theme;
mod theme_files;
mod widgets;

use std::path::PathBuf;

use gpui_kit::component::TitleBar;
use gpui_kit::{
    AppContext as _, Bounds, TitlebarOptions, WindowBounds, WindowDecorations, WindowOptions, px,
    size,
};

use app::App;
use storage::Storage;

const NAME: &str = "rust-runjs";

/// Opens the window with `files` in it and returns when it closes.
pub fn run(files: Vec<PathBuf>) {
    let app = gpui_kit::application().with_assets(gpui_kit::assets::Assets);
    app.run(move |cx| {
        look::load_fonts(cx);
        gpui_kit::init(cx);
        editor::init(cx);
        command::bind_keys(cx);

        let storage = Storage::new();
        let session = storage.load().unwrap_or_default();
        let (width, height) = session.window;
        let bounds = Bounds::centered(None, size(px(width), px(height)), cx);
        let options = WindowOptions {
            titlebar: Some(TitlebarOptions {
                title: Some(NAME.into()),
                ..TitleBar::title_bar_options()
            }),
            window_bounds: Some(if session.maximized {
                WindowBounds::Maximized(bounds)
            } else {
                WindowBounds::Windowed(bounds)
            }),
            window_min_size: Some(size(px(640.0), px(400.0))),
            window_decorations: Some(WindowDecorations::Client),
            app_id: Some(NAME.to_owned()),
            icon: Some(look::icon()),
            ..TitleBar::window_options()
        };
        let build = move |window: &mut _, cx: &mut gpui_kit::App| {
            cx.new(|cx| App::new(storage, session, files, window, cx))
        };
        let window = gpui_kit::open_window(options, cx, build);
        cx.spawn(async move |cx| {
            if let Err(error) = window.await {
                dialogs::no_window(&error.to_string());
                cx.update(|cx| cx.quit());
            }
        })
        .detach();
    });
}
