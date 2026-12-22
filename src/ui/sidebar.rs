//! The list of what is open.

use gpui_kit::component::button::ButtonVariants as _;
use gpui_kit::component::scroll::ScrollableElement as _;
use gpui_kit::component::{Icon, Sizable as _, TitleBar};
use gpui_kit::prelude::*;
use gpui_kit::{Context, FontWeight, Role, div, px};

use super::app::App;
use super::command::Command;
use super::header;
use super::look;
use super::status;
use super::tabs::Tab;
use super::widgets::{self, Mark, icon_button, pressable};

pub const WIDTH: f32 = 196.0;

impl App {
    pub(super) fn sidebar(&self, cx: &mut Context<Self>) -> impl IntoElement + use<> {
        let palette = &self.theme.palette;
        let (scratches, files): (Vec<_>, Vec<_>) = self
            .tabs
            .iter()
            .partition(|tab| tab.document.path().is_none());
        let group = |name, add: (&'static str, &'static str, Mark, Command)| {
            let (id, hint, mark, command) = add;
            let button = icon_button(id, mark, hint, Some(command.shortcut()), palette)
                .size(px(24.0))
                .on_click(cx.listener(move |app, _, window, cx| app.execute(command, window, cx)));
            div()
                .flex_none()
                .flex()
                .items_center()
                .justify_between()
                .h(px(24.0))
                .mt(px(8.0))
                .mb(px(2.0))
                .pl(px(8.0))
                .child(widgets::heading(name, palette))
                .child(button)
        };
        let scratch_heading = group(
            "Scratches",
            ("new", "New scratch", Mark::Plus, Command::NewTab),
        );
        let file_heading = group("Files", ("open", "Open files", Mark::Folder, Command::Open));

        // `reveal` counts on the headings being next to the entries.
        let list = div()
            .id("open")
            .role(Role::TabList)
            .aria_label("Open code")
            .flex_1()
            .min_h_0()
            .flex()
            .flex_col()
            .gap(px(1.0))
            .px(px(8.0))
            .pb(px(8.0))
            .overflow_y_scroll()
            .track_scroll(&self.sidebar_scroll)
            .child(scratch_heading)
            .children(scratches.iter().map(|tab| self.entry(tab, cx)))
            .child(file_heading)
            .children(files.iter().map(|tab| self.entry(tab, cx)));

        let bar = TitleBar::new()
            .window_controls(false)
            .h(px(header::HEIGHT))
            .px(px(8.0))
            .border_b_0()
            .bg(palette.ground)
            .child(div().occlude().flex_1().child(self.find_button(cx)));
        div()
            .id("sidebar")
            .flex_none()
            .w(px(WIDTH))
            .h_full()
            .flex()
            .flex_col()
            .child(bar)
            .child(
                div()
                    .relative()
                    .flex_1()
                    .min_h_0()
                    .flex()
                    .flex_col()
                    .child(list)
                    .vertical_scrollbar(&self.sidebar_scroll),
            )
    }

    fn find_button(&self, cx: &mut Context<Self>) -> impl IntoElement + use<> {
        let palette = &self.theme.palette;
        let shortcut = Command::Find.shortcut();
        pressable("find", "Find", Role::Button, palette)
            .aria_keyshortcuts(shortcut)
            .h(px(widgets::CONTROL))
            .px(px(8.0))
            .rounded(px(self.settings.radius()))
            .bg(palette.hover)
            .text_color(palette.dim)
            .flex()
            .items_center()
            .justify_between()
            .child("Find")
            .child(div().text_size(look::SMALL_TEXT_SIZE).child(shortcut))
            .on_click(cx.listener(|app, _, window, cx| app.execute(Command::Find, window, cx)))
    }

    fn entry(&self, tab: &Tab, cx: &mut Context<Self>) -> impl IntoElement + use<> {
        let palette = &self.theme.palette;
        let id = tab.id;
        let current = id == self.tabs.active().id;
        let title = tab.document.title();
        let modified = tab.document.is_modified();
        let place = tab.document.path().map(|path| match modified {
            true => format!("{}\nHas unsaved changes", path.display()),
            false => path.display().to_string(),
        });
        let name = match modified {
            true => format!("{title}, unsaved changes"),
            false => title.clone(),
        };
        let hover = palette.hover;

        let dot = div()
            .flex_none()
            .size(px(7.0))
            .rounded_full()
            .bg(palette.accent);
        let close = gpui_kit::component::button::Button::new("close")
            .ghost()
            .xsmall()
            .icon(Icon::new(Mark::Close).size(px(13.0)))
            .size(px(20.0))
            .text_color(palette.dim)
            .tab_stop(false)
            .accessibility_label(format!("Close {title}"))
            .on_click(cx.listener(move |app, _, window, cx| {
                cx.stop_propagation();
                app.close(id, window, cx);
            }));
        pressable(("tab", id), name, Role::Tab, palette)
            .group("entry")
            .aria_selected(current)
            .aria_description(status::language(tab.document.language))
            .flex_none()
            .h(px(widgets::CONTROL))
            .pl(px(6.0))
            .pr(px(3.0))
            .rounded(px(self.settings.radius()))
            .flex()
            .items_center()
            .gap(px(8.0))
            .when(current, |entry| {
                entry.bg(palette.sheet).font_weight(FontWeight::SEMIBOLD)
            })
            .when(!current, |entry| entry.hover(|entry| entry.bg(hover)))
            .child(widgets::language_tile(tab.document.language))
            .child(div().flex_1().min_w_0().truncate().child(title))
            .when(modified, |entry| entry.child(dot))
            .child(
                div()
                    .flex_none()
                    .invisible()
                    .group_hover("entry", |close| close.visible())
                    .child(close),
            )
            .when_some(place, |entry, place| entry.tooltip(widgets::tooltip(place)))
            .on_click(cx.listener(move |app, _, window, cx| app.select(id, window, cx)))
            .on_aux_click(
                cx.listener(move |app, event: &gpui_kit::ClickEvent, window, cx| {
                    if event.is_middle_click() {
                        app.close(id, window, cx);
                    }
                }),
            )
    }

    /// Scrolls the current entry into view.
    pub(super) fn reveal_in_sidebar(&self) {
        let on_files = self.tabs.active().document.path().is_some();
        let headings = if on_files { 2 } else { 1 };
        self.sidebar_scroll
            .scroll_to_item(self.tabs.active_index() + headings);
    }
}
