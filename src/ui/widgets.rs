//! Small pieces that several parts of the window are made of.

use std::rc::Rc;

use gpui_kit::component::button::{Button, ButtonVariants as _};
use gpui_kit::component::{Icon, IconNamed, Sizable as _};
use gpui_kit::prelude::*;
use gpui_kit::{App, Div, ElementId, FontWeight, Role, SharedString, Stateful, Window, div, px};
use rust_runjs::compile::Language;

use super::look::SMALL_TEXT_SIZE;
use super::theme::{Color, Palette};

/// Height of buttons and of the entries in the sidebar.
pub const CONTROL: f32 = 30.0;

/// The icons in use. They are among the ones that the toolkit brings along.
#[derive(Debug, Clone, Copy)]
pub enum Mark {
    Play,
    Square,
    Warning,
    Error,
    Info,
    Open,
    Closed,
    Below,
    Right,
    Settings,
    Plus,
    Folder,
    Close,
    Check,
}

impl IconNamed for Mark {
    fn path(self) -> SharedString {
        let name = match self {
            Self::Play => "play",
            Self::Square => "square",
            Self::Warning => "triangle-alert",
            Self::Error => "circle-x",
            Self::Info => "info",
            Self::Open => "chevron-down",
            Self::Closed => "chevron-right",
            Self::Below => "panel-bottom",
            Self::Right => "panel-right",
            Self::Settings => "settings-2",
            Self::Plus => "plus",
            Self::Folder => "folder-open",
            Self::Close => "close",
            Self::Check => "check",
        };
        format!("icons/{name}.svg").into()
    }
}

pub fn icon(mark: Mark, size: f32, color: Color) -> Icon {
    Icon::new(mark).size(px(size)).text_color(color)
}

/// A button without a text. `hint` is its name, and the tooltip together with the shortcut.
pub fn icon_button(
    id: impl Into<ElementId>,
    mark: Mark,
    hint: &str,
    shortcut: Option<&str>,
    palette: &Palette,
) -> Button {
    let tooltip = match shortcut {
        Some(shortcut) => format!("{hint} ({shortcut})"),
        None => hint.to_owned(),
    };
    Button::new(id)
        .ghost()
        .icon(Icon::new(mark).size(px(16.0)))
        .size(px(CONTROL))
        .text_color(palette.dim)
        .accessibility_label(hint.to_owned())
        .tooltip(tooltip)
}

/// One of a few choices next to each other.
pub fn choice(
    id: impl Into<ElementId>,
    name: impl Into<SharedString>,
    chosen: bool,
    palette: &Palette,
) -> Button {
    Button::new(id)
        .ghost()
        .small()
        .label(name)
        .toggled(chosen)
        .when(!chosen, |button| button.text_color(palette.dim))
        .when(chosen, |button| button.bg(palette.hover))
}

/// Something that is pressed as a whole and is not a plain button.
pub fn pressable(
    id: impl Into<ElementId>,
    name: impl Into<SharedString>,
    role: Role,
    palette: &Palette,
) -> Stateful<Div> {
    let ring = palette.link;
    div()
        .id(id)
        .role(role)
        .aria_label(name)
        .tab_index(0)
        .cursor_pointer()
        .border_2()
        .border_color(gpui_kit::transparent_black())
        .focus_visible(move |style| style.border_color(ring))
}

/// A few choices joined to one control. Each has what it shows, its full name, and whether it is
/// the chosen one.
pub fn segments<const N: usize>(
    id: &'static str,
    name: &'static str,
    options: [(&'static str, &'static str, bool); N],
    palette: &Palette,
    radius: f32,
    on_pick: impl Fn(usize, &mut Window, &mut App) + 'static,
) -> Stateful<Div> {
    let on_pick = Rc::new(on_pick);
    let options = options.into_iter().enumerate();
    let options = options.map(|(index, (shown, full, chosen))| {
        let on_pick = on_pick.clone();
        let ink = palette.ink;
        pressable(("option", index), full, Role::RadioButton, palette)
            .aria_toggled(chosen.into())
            .flex_1()
            .flex()
            .items_center()
            .justify_center()
            .h(px(24.0))
            .px(px(8.0))
            .rounded(px((radius - 2.0).max(0.0)))
            .text_color(palette.dim)
            .when(!chosen, |option| {
                option.hover(move |option| option.text_color(ink))
            })
            .when(chosen, |option| {
                option
                    .bg(palette.sheet)
                    .text_color(palette.ink)
                    .font_weight(FontWeight::SEMIBOLD)
            })
            .when(shown != full, |option| option.tooltip(tooltip(full)))
            .child(shown)
            .on_click(move |_, window, cx| on_pick(index, window, cx))
    });
    div()
        .id(id)
        .role(Role::RadioGroup)
        .aria_label(name)
        .flex()
        .p(px(2.0))
        .rounded(px(radius))
        .bg(palette.hover)
        .children(options.collect::<Vec<_>>())
}

pub fn language_mark(language: Language) -> &'static str {
    match language {
        Language::JavaScript => "JS",
        Language::TypeScript => "TS",
    }
}

/// The square with JS or TS in it.
pub fn language_tile(language: Language) -> Div {
    let (fill, ink) = match language {
        Language::JavaScript => (Color(0xF7DF1E), Color(0x1C2321)),
        Language::TypeScript => (Color(0x3178C6), Color(0xFFFFFF)),
    };
    div()
        .flex_none()
        .size(px(18.0))
        .rounded(px(4.0))
        .bg(fill)
        .text_color(ink)
        .text_size(px(9.5))
        .line_height(px(10.0))
        .font_weight(FontWeight::SEMIBOLD)
        .flex()
        .items_end()
        .justify_end()
        .pr(px(2.0))
        .pb(px(1.0))
        .child(language_mark(language))
}

pub fn heading(text: &'static str, palette: &Palette) -> Div {
    div()
        .text_size(SMALL_TEXT_SIZE)
        .font_weight(FontWeight::MEDIUM)
        .text_color(palette.dim)
        .child(text)
}

/// A strip that says what went wrong.
pub fn notice(text: impl Into<SharedString>, palette: &Palette) -> Div {
    div()
        .flex()
        .items_start()
        .gap(px(10.0))
        .px(px(14.0))
        .py(px(8.0))
        .bg(palette.warn_fill)
        .child(
            icon(Mark::Warning, 16.0, palette.warn)
                .flex_none()
                .mt(px(2.0)),
        )
        .child(div().flex_1().min_w_0().child(text.into()))
}

pub fn tooltip(
    text: impl Into<SharedString>,
) -> impl Fn(&mut Window, &mut App) -> gpui_kit::AnyView {
    let text = text.into();
    move |window, cx| gpui_kit::component::tooltip::Tooltip::new(text.clone()).build(window, cx)
}

#[cfg(test)]
mod tests {
    use gpui_kit::AssetSource as _;

    use super::*;

    #[test]
    fn every_icon_is_in_the_program() {
        for mark in [
            Mark::Play,
            Mark::Square,
            Mark::Warning,
            Mark::Error,
            Mark::Info,
            Mark::Open,
            Mark::Closed,
            Mark::Below,
            Mark::Right,
            Mark::Settings,
            Mark::Plus,
            Mark::Folder,
            Mark::Close,
            Mark::Check,
        ] {
            let found = gpui_kit::assets::Assets.load(&mark.path());
            assert!(matches!(found, Ok(Some(_))), "{mark:?}");
        }
    }
}
