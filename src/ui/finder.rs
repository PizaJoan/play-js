//! Finds anything by its name: what is open, commands, themes and code colours.

use std::cell::Cell;
use std::rc::Rc;

use gpui_kit::component::command::{Command as Palette, CommandGroup, CommandItem, CommandState};
use gpui_kit::component::{IndexPath, WindowExt as _};
use gpui_kit::prelude::*;
use gpui_kit::{Context, SharedString, Window, div, px};

use super::app::App;
use super::command::{Command, NAMED};
use super::look;
use super::session::{Mode, Settings};
use super::tabs::TabId;
use super::theme::{Color, DARK_SYNTAX};
use super::widgets;

#[derive(Clone)]
enum Choice {
    Tab(TabId),
    Command(Command),
    Theme {
        name: String,
        dark: bool,
    },
    /// Empty for the colours of the theme.
    CodeColors(&'static str),
}

struct Entry {
    choice: Choice,
    name: SharedString,
    /// On the right, for example a shortcut.
    detail: &'static str,
    is_current: bool,
}

type Group = (&'static str, Vec<Entry>);

pub fn open(app: &App, window: &mut Window, cx: &mut Context<App>) {
    let groups: Rc<[Group]> = groups(app).into();
    let dim = app.theme.palette.dim;
    let state = cx.new(|cx| CommandState::new(window, cx));
    let app = cx.weak_entity();
    let just_opened = Cell::new(true);
    window.open_dialog(cx, move |dialog, window, cx| {
        if just_opened.replace(false) {
            state.update(cx, |state, cx| state.focus(window, cx));
        }
        let items = groups.iter().map(|(name, entries)| {
            let items = entries.iter().map(|entry| item(entry, dim));
            CommandGroup::new().label(*name).items(items)
        });
        let chosen = {
            let (app, groups) = (app.clone(), groups.clone());
            move |at: IndexPath, window: &mut Window, cx: &mut gpui_kit::App| {
                let choice = groups[at.section].1[at.row].choice.clone();
                window.close_dialog(cx);
                _ = app.update(cx, |app, cx| choose(app, choice, window, cx));
            }
        };
        let palette = Palette::new(&state)
            .bordered(false)
            .placeholder("Find open code, a command or a theme")
            .max_h(px(380.0))
            .on_confirm(chosen);
        let palette = items.fold(palette, Palette::group);
        dialog
            .w(px(480.0))
            .margin_top(px(56.0))
            .p(px(4.0))
            .close_button(false)
            .child(palette)
    });
}

fn item(entry: &Entry, dim: Color) -> CommandItem {
    let (name, detail) = (entry.name.clone(), entry.detail);
    let is_current = entry.is_current;
    CommandItem::new().label(name.clone()).child(move |_, _| {
        div()
            .w_full()
            .flex()
            .items_center()
            .gap(px(8.0))
            .child(div().flex_1().min_w_0().truncate().child(name.clone()))
            .when(is_current, |row| {
                row.child(widgets::icon(widgets::Mark::Check, 14.0, dim))
            })
            .child(
                div()
                    .text_size(look::SMALL_TEXT_SIZE)
                    .text_color(dim)
                    .child(detail),
            )
    })
}

fn groups(app: &App) -> Vec<Group> {
    let active = app.tabs.active().id;
    let open = app.tabs.iter().map(|tab| Entry {
        choice: Choice::Tab(tab.id),
        name: tab.document.title().into(),
        detail: widgets::language_mark(tab.document.language),
        is_current: tab.id == active,
    });
    let commands = NAMED.iter().map(|(name, command)| Entry {
        choice: Choice::Command(*command),
        name: (*name).into(),
        detail: command.shortcut(),
        is_current: false,
    });
    let themes = app.library.themes.iter().map(|theme| Entry {
        choice: Choice::Theme {
            name: theme.name.to_string(),
            dark: theme.dark,
        },
        name: format!("Theme: {}", theme.name).into(),
        detail: if theme.dark { "Dark" } else { "Light" },
        is_current: theme.name == app.theme.name,
    });
    vec![
        ("Open", open.collect()),
        ("Commands", commands.collect()),
        ("Themes", themes.collect()),
        ("Code colours", code_colors(app)),
    ]
}

fn code_colors(app: &App) -> Vec<Entry> {
    let settings = Settings {
        theme: Mode::Dark,
        ..app.settings.clone()
    };
    let dark_theme = app.library.current(&settings, true).name;
    let own = ("", format!("Code: same as {dark_theme}"));
    let others = DARK_SYNTAX.iter();
    let others = others.map(|syntax| (syntax.name, format!("Code: {}", syntax.name)));
    let entry = |(choice, name): (&'static str, String)| Entry {
        choice: Choice::CodeColors(choice),
        name: name.into(),
        detail: "Dark",
        is_current: app.theme.dark && settings.dark_syntax == choice,
    };
    std::iter::once(own).chain(others).map(entry).collect()
}

fn choose(app: &mut App, choice: Choice, window: &mut Window, cx: &mut Context<App>) {
    match choice {
        Choice::Tab(id) => app.select(id, window, cx),
        Choice::Command(command) => {
            // Some commands are about the code.
            app.focus_editor(window, cx);
            app.execute(command, window, cx);
        }
        Choice::Theme { name, dark } => {
            app.change_settings(window, cx, |settings| {
                if dark {
                    settings.dark_theme = name;
                } else {
                    settings.light_theme = name;
                }
            });
            show(app, dark, window, cx);
        }
        Choice::CodeColors(name) => {
            app.change_settings(window, cx, |settings| {
                settings.dark_syntax = name.to_owned()
            });
            show(app, true, window, cx);
        }
    }
}

/// Switches between light and dark when what was chosen could not be seen otherwise.
fn show(app: &mut App, dark: bool, window: &mut Window, cx: &mut Context<App>) {
    if app.theme.dark != dark {
        app.change_settings(window, cx, |settings| {
            settings.theme = if dark { Mode::Dark } else { Mode::Light };
        });
    }
}
