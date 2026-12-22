//! The bar on top of the code. It is also what the window is moved by.

use gpui_kit::component::button::ButtonVariants as _;
use gpui_kit::component::{Icon, TitleBar};
use gpui_kit::prelude::*;
use gpui_kit::{Context, FontWeight, Window, div, px};
use rust_runjs::compile::Language;

use super::app::App;
use super::command::Command;
use super::dock::main_width;
use super::look;
use super::status;
use super::widgets::{self, Mark, icon_button, segments};

pub const HEIGHT: f32 = 44.0;
/// Below this width there is no room for the place of the caret.
const NARROW: f32 = 520.0;

impl App {
    pub(super) fn header(
        &self,
        window: &Window,
        cx: &mut Context<Self>,
    ) -> impl IntoElement + use<> {
        let palette = &self.theme.palette;
        let tab = self.tabs.active();
        let app = cx.weak_entity();
        let languages = [Language::JavaScript, Language::TypeScript];
        let language = segments(
            "language",
            "Language",
            languages.map(|language| {
                let short = widgets::language_mark(language);
                (
                    short,
                    status::language(language),
                    language == tab.document.language,
                )
            }),
            palette,
            self.settings.radius(),
            move |index, window, cx| {
                _ = app.update(cx, |app, cx| app.set_language(languages[index], window, cx));
            },
        );
        let caret = self.editor().read(cx).cursor_position();
        let caret = (main_width(window) >= NARROW).then(|| {
            div()
                .text_size(look::SMALL_TEXT_SIZE)
                .text_color(palette.dim)
                .mr(px(8.0))
                .child(format!(
                    "Line {}, column {}",
                    caret.line + 1,
                    caret.character + 1
                ))
        });

        let title = div()
            .min_w_0()
            .truncate()
            .font_weight(FontWeight::SEMIBOLD)
            .child(tab.document.title());
        let left = div()
            .flex_1()
            .min_w_0()
            .pr(px(12.0))
            .flex()
            .items_center()
            .gap(px(12.0))
            .child(title)
            .child(div().occlude().flex_none().child(language));
        let hint = Command::Settings.shortcut();
        let settings = icon_button("settings", Mark::Settings, "Settings", Some(hint), palette);
        let settings = settings
            .on_click(cx.listener(|app, _, window, cx| app.execute(Command::Settings, window, cx)));
        let right = div()
            .flex_none()
            .flex()
            .items_center()
            .gap(px(6.0))
            .mr(px(6.0))
            .children(caret)
            .child(
                div()
                    .occlude()
                    .flex()
                    .gap(px(6.0))
                    .child(self.run_button(cx))
                    .child(settings),
            );
        let app = cx.weak_entity();
        let bar = TitleBar::new()
            .h(px(HEIGHT))
            .pl(px(14.0))
            .border_b_0()
            .bg(palette.sheet)
            .on_close_window(move |_, window, cx| {
                _ = app.update(cx, |app, _| app.save_session());
                window.remove_window();
            })
            .child(left)
            .child(right);
        // There is a second bar above the sidebar, and they need different names.
        div().id("header").flex_none().child(bar)
    }

    /// Runs, or stops what is running.
    fn run_button(&self, cx: &mut Context<Self>) -> impl IntoElement + use<> {
        let playground = &self.tabs.active().playground;
        let (command, name, mark) = if playground.is_running() && !playground.just_started() {
            (Command::Stop, "Stop", Mark::Square)
        } else {
            (Command::Run, "Run", Mark::Play)
        };
        gpui_kit::component::button::Button::new("run")
            .primary()
            .h(px(widgets::CONTROL))
            .min_w(px(76.0))
            .icon(Icon::new(mark).size(px(13.0)))
            .label(name)
            .tooltip(format!("{name} ({})", command.shortcut()))
            .on_click(cx.listener(move |app, _, window, cx| app.execute(command, window, cx)))
    }
}
