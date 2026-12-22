//! The settings. Every change shows right away in the window behind them.

use gpui_kit::component::WindowExt as _;
use gpui_kit::component::button::{Button, ButtonVariants as _};
use gpui_kit::component::input::{InputEvent, InputState, NumberInput};
use gpui_kit::component::scroll::ScrollableElement as _;
use gpui_kit::component::select::{SearchableVec, Select, SelectEvent, SelectState};
use gpui_kit::component::switch::Switch;
use gpui_kit::component::{Disableable as _, IndexPath, Sizable as _};
use gpui_kit::prelude::*;
use gpui_kit::{
    AnyElement, Context, Div, Entity, FontWeight, Role, ScrollHandle, SharedString, Stateful,
    Subscription, Task, TextSystem, WeakEntity, Window, div, font, px,
};

use super::app::App;
use super::command::{Command, NAMED};
use super::look;
use super::session::{Corners, Dock, Mode, Settings, Spacing};
use super::theme::{Color, DARK_SYNTAX, Palette, Syntax};
use super::widgets::{self, Mark, icon, pressable, segments};

/// What the toolkit's editor does by itself.
const EDITOR_SHORTCUTS: &[(&str, &str)] = &[
    ("Find in the code", "Ctrl+F"),
    ("Replace in the code", "Ctrl+H"),
    ("Undo", "Ctrl+Z"),
    ("Redo", "Ctrl+Y"),
];

type Fonts = SearchableVec<SharedString>;

struct SettingsView {
    app: Entity<App>,
    page: Page,
    scroll: ScrollHandle,
    font: Entity<SelectState<Fonts>>,
    font_size: Entity<InputState>,
    time_limit: Entity<InputState>,
    _subscriptions: [Subscription; 4],
    _find_fonts: Task<()>,
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Page {
    Appearance,
    Running,
    Shortcuts,
}

pub fn open(app: &App, window: &mut Window, cx: &mut Context<App>) {
    let settings = app.settings.clone();
    let app = cx.entity();
    let view = cx.new(|cx| SettingsView::new(app, &settings, window, cx));
    window.open_dialog(cx, move |dialog, _, _| {
        dialog.title("Settings").w(px(720.0)).child(view.clone())
    });
}

impl SettingsView {
    fn new(
        app: Entity<App>,
        settings: &Settings,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        let number =
            |value: String, from: f64, to: f64, window: &mut Window, cx: &mut Context<Self>| {
                cx.new(|cx| {
                    let state = InputState::new(window, cx).default_value(value);
                    state.step(1.0).min(from).max(to)
                })
            };
        let (smallest, largest) = Settings::FONT_SIZES.into_inner();
        let size = settings.font_size.to_string();
        let font_size = number(size, smallest.into(), largest.into(), window, cx);
        let (shortest, longest) = Settings::TIME_LIMITS.into_inner();
        let limit = settings.time_limit_seconds.to_string();
        let time_limit = number(limit, shortest.into(), longest.into(), window, cx);

        let chosen = settings.code_font.clone();
        let (fonts, at) = font_choices(Vec::new(), &chosen);
        let font = cx.new(|cx| SelectState::new(fonts, at, window, cx).searchable(true));

        let system = cx.text_system().clone();
        let found = cx.background_spawn(async move { monospace_fonts(&system) });
        let find_fonts = cx.spawn_in(window, async move |view, cx| {
            let found = found.await;
            _ = view.update_in(cx, |view: &mut Self, window, cx| {
                let (fonts, at) = font_choices(found, &chosen);
                view.font.update(cx, |state, cx| {
                    state.set_items(fonts, window, cx);
                    state.set_selected_index(at, window, cx);
                });
            });
        });
        Self {
            _subscriptions: [
                cx.observe(&app, |_, _, cx| cx.notify()),
                cx.subscribe_in(&font, window, Self::font_chosen),
                cx.subscribe_in(&font_size, window, |view, input, event, window, cx| {
                    let size = typed(input, event, cx);
                    if let Some(size) = size.filter(|size| Settings::FONT_SIZES.contains(size)) {
                        view.change(window, cx, |settings| settings.font_size = size);
                    }
                }),
                cx.subscribe_in(&time_limit, window, |view, input, event, window, cx| {
                    let limit = typed(input, event, cx);
                    if let Some(limit) = limit.filter(|limit| Settings::TIME_LIMITS.contains(limit))
                    {
                        view.change(window, cx, |settings| settings.time_limit_seconds = limit);
                    }
                }),
            ],
            _find_fonts: find_fonts,
            app,
            page: Page::Appearance,
            scroll: ScrollHandle::new(),
            font,
            font_size,
            time_limit,
        }
    }

    fn font_chosen(
        &mut self,
        _: &Entity<SelectState<Fonts>>,
        SelectEvent::Confirm(name): &SelectEvent<Fonts>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let name = name.as_deref().filter(|name| *name != look::CODE_FONT);
        let name = name.unwrap_or_default().to_owned();
        self.change(window, cx, |settings| settings.code_font = name);
    }

    fn change(
        &self,
        window: &mut Window,
        cx: &mut Context<Self>,
        change: impl FnOnce(&mut Settings),
    ) {
        self.app
            .update(cx, |app, cx| app.change_settings(window, cx, change));
    }

    fn pages(&self, palette: &Palette, cx: &mut Context<Self>) -> impl IntoElement + use<> {
        let pages = [
            ("appearance", "Appearance", Page::Appearance),
            ("running", "Running", Page::Running),
            ("shortcuts", "Shortcuts", Page::Shortcuts),
        ];
        let radius = self.app.read(cx).settings.radius();
        let pages = pages.map(|(id, name, page)| {
            let (hover, chosen) = (palette.hover, self.page == page);
            pressable(id, name, Role::Tab, palette)
                .aria_selected(chosen)
                .flex()
                .items_center()
                .h(px(widgets::CONTROL))
                .px(px(8.0))
                .rounded(px(radius))
                .when(chosen, |tab| {
                    tab.bg(hover).font_weight(FontWeight::SEMIBOLD)
                })
                .when(!chosen, |tab| tab.hover(move |tab| tab.bg(hover)))
                .child(name)
                .on_click(cx.listener(move |view, _, _, cx| {
                    view.page = page;
                    view.scroll = ScrollHandle::new();
                    cx.notify();
                }))
        });
        div()
            .id("pages")
            .role(Role::TabList)
            .aria_label("Settings")
            .flex_none()
            .w(px(130.0))
            .flex()
            .flex_col()
            .gap(px(2.0))
            .children(pages)
    }

    fn appearance(&self, cx: &mut Context<Self>) -> AnyElement {
        let app = self.app.read(cx);
        let settings = app.settings.clone();
        let theme = app.theme.clone();
        let palette = &theme.palette;
        let radius = settings.radius();
        let dark_theme = app.library.current(
            &Settings {
                theme: Mode::Dark,
                dark_syntax: String::new(),
                ..settings.clone()
            },
            true,
        );
        let light_theme = app.library.current(
            &Settings {
                theme: Mode::Light,
                ..settings.clone()
            },
            false,
        );
        let cards = |dark: bool, chosen: &str| {
            let themes = app.library.themes.iter().enumerate();
            let themes = themes.filter(|(_, theme)| theme.dark == dark);
            let cards = themes.map(|(index, theme)| {
                let name = theme.name.to_string();
                let is_chosen = theme.name == chosen;
                let shown = (&theme.palette, &theme.syntax);
                card(
                    ("theme", index),
                    &theme.name,
                    is_chosen,
                    shown,
                    palette,
                    radius,
                )
                .on_click(cx.listener(move |view, _, window, cx| {
                    let name = name.clone();
                    view.change(window, cx, |settings| match dark {
                        true => settings.dark_theme = name,
                        false => settings.light_theme = name,
                    });
                }))
            });
            cards.collect::<Vec<_>>()
        };
        let light = cards(false, &light_theme.name);
        let dark = cards(true, &dark_theme.name);

        let own = ("Same as theme", "", dark_theme.syntax.clone());
        let others = DARK_SYNTAX.iter();
        let others = others.map(|s| (s.name, s.name, s.on(&dark_theme.palette)));
        let codes = std::iter::once(own).chain(others).enumerate();
        let codes = codes.map(|(index, (label, name, syntax))| {
            let is_chosen = settings.dark_syntax == name;
            let shown = (&dark_theme.palette, &syntax);
            card(("code", index), label, is_chosen, shown, palette, radius).on_click(cx.listener(
                move |view, _, window, cx| {
                    view.change(window, cx, |settings| {
                        settings.dark_syntax = name.to_owned()
                    });
                },
            ))
        });
        let codes: Vec<_> = codes.collect();

        let view = cx.weak_entity();
        let modes = [Mode::System, Mode::Light, Mode::Dark];
        let mode = segments(
            "mode",
            "Light or dark",
            [
                ("System", "System", settings.theme == Mode::System),
                ("Light", "Light", settings.theme == Mode::Light),
                ("Dark", "Dark", settings.theme == Mode::Dark),
            ],
            palette,
            radius,
            pick(&view, move |settings, index| settings.theme = modes[index]),
        );
        let spacings = [Spacing::Compact, Spacing::Normal, Spacing::Roomy];
        let spacing = segments(
            "spacing",
            "Line spacing",
            [
                ("Compact", "Compact", settings.spacing == Spacing::Compact),
                ("Normal", "Normal", settings.spacing == Spacing::Normal),
                ("Roomy", "Roomy", settings.spacing == Spacing::Roomy),
            ],
            palette,
            radius,
            pick(&view, move |settings, index| {
                settings.spacing = spacings[index]
            }),
        );
        let all_corners = [Corners::Square, Corners::Soft, Corners::Round];
        let corners = segments(
            "corners",
            "Corners",
            [
                ("Square", "Square", settings.corners == Corners::Square),
                ("Soft", "Soft", settings.corners == Corners::Soft),
                ("Round", "Round", settings.corners == Corners::Round),
            ],
            palette,
            radius,
            pick(&view, move |settings, index| {
                settings.corners = all_corners[index]
            }),
        );

        page()
            .child(field("Light or dark", mode))
            .child(gallery("Light theme", light))
            .child(gallery("Dark theme", dark))
            .child(gallery("Code colours in the dark theme", codes))
            .child(field(
                "Code font",
                Select::new(&self.font)
                    .small()
                    .accessibility_label("Code font"),
            ))
            .child(field(
                "Text size",
                NumberInput::new(&self.font_size)
                    .small()
                    .accessibility_label("Text size"),
            ))
            .child(field("Line spacing", spacing))
            .child(field("Corners", corners))
            .child(self.own_themes(palette, cx))
            .into_any_element()
    }

    fn own_themes(&self, palette: &Palette, cx: &mut Context<Self>) -> impl IntoElement + use<> {
        let app = self.app.read(cx);
        let folder = app.themes_folder().filter(|folder| folder.is_dir());
        let problems = app.library.problems.iter();
        let problems: Vec<_> = problems
            .map(|problem| widgets::notice(problem.clone(), palette).rounded(px(6.0)))
            .collect();
        let copy = Button::new("copy theme")
            .outline()
            .small()
            .label("Copy the current theme to a file")
            .on_click(cx.listener(|view, _, window, cx| {
                view.app.update(cx, |app, cx| app.copy_theme(window, cx));
            }));
        let open = folder.map(|folder| {
            Button::new("open folder")
                .ghost()
                .small()
                .label("Open the themes folder")
                .on_click(move |_, _, cx| cx.open_with_system(&folder))
        });
        div()
            .flex()
            .flex_col()
            .gap(px(8.0))
            .child(title("Your own themes"))
            .child(
                div()
                    .text_color(palette.dim)
                    .child("A theme is a JSON file. Changes show up here when you save it."),
            )
            .children(problems)
            .child(div().flex().gap(px(8.0)).child(copy).children(open))
    }

    fn running(&self, cx: &mut Context<Self>) -> AnyElement {
        let app = self.app.read(cx);
        let settings = app.settings.clone();
        let theme = app.theme.clone();
        let palette = &theme.palette;
        let view = cx.weak_entity();
        let switch = |id: &'static str,
                      name: &'static str,
                      on: bool,
                      enabled: bool,
                      set: fn(&mut Settings, bool)| {
            let set = {
                let view = view.clone();
                move |on: bool, window: &mut Window, cx: &mut gpui_kit::App| {
                    _ = view.update(cx, |view, cx| {
                        view.change(window, cx, |settings| set(settings, on));
                    });
                }
            };
            let flip = set.clone();
            let switch = Switch::new(id)
                .checked(on)
                .disabled(!enabled)
                .accessibility_label(name)
                .on_click(move |on: &bool, window, cx| set(*on, window, cx));
            let label = div()
                .id((id, 0_usize))
                .child(name)
                .when(!enabled, |label| label.text_color(palette.dim))
                .when(enabled, |label| {
                    label
                        .cursor_pointer()
                        .on_click(move |_, window, cx| flip(!on, window, cx))
                });
            div()
                .flex()
                .items_center()
                .gap(px(10.0))
                .child(switch)
                .child(label)
        };
        let docks = [Dock::Below, Dock::Right];
        let dock = segments(
            "dock",
            "Results",
            [
                (
                    "Below the code",
                    "Below the code",
                    settings.dock == Dock::Below,
                ),
                ("To the right", "To the right", settings.dock == Dock::Right),
            ],
            palette,
            settings.radius(),
            pick(&view, move |settings, index| settings.dock = docks[index]),
        );
        page()
            .child(switch(
                "auto run",
                "Run as you type",
                settings.auto_run,
                true,
                |settings, on| settings.auto_run = on,
            ))
            .child(switch(
                "auto log",
                "Show the value of each expression",
                settings.auto_log,
                true,
                |settings, on| settings.auto_log = on,
            ))
            .child(switch(
                "undefined",
                "Include undefined values",
                settings.show_undefined,
                settings.auto_log,
                |settings, on| settings.show_undefined = on,
            ))
            .child(field(
                "Time limit in seconds",
                NumberInput::new(&self.time_limit)
                    .small()
                    .accessibility_label("Time limit in seconds"),
            ))
            .child(field("Results", dock))
            .child(switch(
                "align",
                "Put each result beside its line of code",
                settings.align_results,
                settings.dock == Dock::Right,
                |settings, on| settings.align_results = on,
            ))
            .into_any_element()
    }

    fn shortcuts(&self, cx: &mut Context<Self>) -> AnyElement {
        let theme = self.app.read(cx).theme.clone();
        let dim = theme.palette.dim;
        let find = ("Find open code, commands and themes", Command::Find);
        let commands = std::iter::once(&find).chain(NAMED);
        let commands = commands.map(|(name, command)| (*name, command.shortcut()));
        let rows = commands.chain(EDITOR_SHORTCUTS.iter().copied());
        let rows = rows.map(|(name, shortcut)| {
            div()
                .flex()
                .justify_between()
                .gap(px(12.0))
                .child(name)
                .child(div().flex_none().text_color(dim).child(shortcut))
        });
        page()
            .gap(px(7.0))
            .children(rows.collect::<Vec<_>>())
            .into_any_element()
    }
}

impl Render for SettingsView {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let theme = self.app.read(cx).theme.clone();
        let page = match self.page {
            Page::Appearance => self.appearance(cx),
            Page::Running => self.running(cx),
            Page::Shortcuts => self.shortcuts(cx),
        };
        div()
            .flex()
            .gap(px(20.0))
            .h(px(480.0))
            .text_size(look::TEXT_SIZE)
            .child(self.pages(&theme.palette, cx))
            .child(
                div()
                    .relative()
                    .flex_1()
                    .min_w_0()
                    .h_full()
                    .child(
                        div()
                            .id("page")
                            .size_full()
                            .pr(px(14.0))
                            .overflow_y_scroll()
                            .track_scroll(&self.scroll)
                            .child(page),
                    )
                    .vertical_scrollbar(&self.scroll),
            )
    }
}

fn page() -> Div {
    div().flex().flex_col().gap(px(16.0)).pb(px(8.0))
}

fn title(text: &'static str) -> Div {
    div().font_weight(FontWeight::MEDIUM).child(text)
}

fn field(name: &'static str, control: impl IntoElement) -> Div {
    div()
        .flex()
        .items_center()
        .gap(px(12.0))
        .child(title(name).flex_none().w(px(150.0)))
        .child(div().flex_1().max_w(px(280.0)).child(control))
}

fn gallery(name: &'static str, cards: Vec<Stateful<Div>>) -> Div {
    let cards = div()
        .id(name)
        .role(Role::RadioGroup)
        .aria_label(name)
        .grid()
        .grid_cols(3)
        .gap(px(8.0))
        .children(cards);
    div()
        .flex()
        .flex_col()
        .gap(px(8.0))
        .child(title(name))
        .child(cards)
}

/// A piece of code in the colours of `shown`, on the backgrounds that it will be on.
fn card(
    id: (&'static str, usize),
    name: &str,
    is_chosen: bool,
    shown: (&Palette, &Syntax),
    palette: &Palette,
    radius: f32,
) -> Stateful<Div> {
    let (p, syntax) = shown;
    let piece = |text: &'static str, color: Color| div().text_color(color).child(text);
    let line = |pieces: Vec<Div>| div().flex().whitespace_nowrap().children(pieces);
    let code = div()
        .rounded_tl(px(radius.min(6.0)))
        .bg(p.sheet)
        .pt(px(6.0))
        .pl(px(8.0))
        .h(px(46.0))
        .overflow_hidden()
        .font_family(look::CODE_FONT)
        .text_size(px(11.0))
        .line_height(px(17.0))
        .text_color(p.ink)
        .child(line(vec![
            piece("const ", syntax.keyword),
            piece("n = ", p.ink),
            piece("42", syntax.number),
        ]))
        .child(line(vec![
            piece("log", syntax.function),
            piece("(", p.ink),
            piece("\"hi\"", syntax.string),
            piece(")", p.ink),
        ]));
    let edge = if is_chosen {
        palette.link
    } else {
        palette.edge
    };
    let sample = div()
        .rounded(px(radius))
        .border_1()
        .border_color(edge)
        .overflow_hidden()
        .bg(p.ground)
        .pt(px(8.0))
        .pl(px(10.0))
        .child(code);
    let name = name.to_owned();
    pressable(id, name.clone(), Role::RadioButton, palette)
        .aria_toggled(is_chosen.into())
        .rounded(px(radius + 2.0))
        .flex()
        .flex_col()
        .gap(px(4.0))
        .p(px(2.0))
        .child(sample)
        .child(
            div()
                .flex()
                .items_center()
                .gap(px(4.0))
                .px(px(2.0))
                .when(is_chosen, |label| {
                    label.font_weight(FontWeight::SEMIBOLD).child(icon(
                        Mark::Check,
                        13.0,
                        palette.link,
                    ))
                })
                .child(div().min_w_0().truncate().child(name)),
        )
}

fn pick(
    view: &WeakEntity<SettingsView>,
    set: impl Fn(&mut Settings, usize) + 'static,
) -> impl Fn(usize, &mut Window, &mut gpui_kit::App) + 'static {
    let view = view.clone();
    move |index, window, cx| {
        _ = view.update(cx, |view, cx| {
            view.change(window, cx, |settings| set(settings, index));
        });
    }
}

/// The number in `input` right after it changed.
fn typed<T: std::str::FromStr>(
    input: &Entity<InputState>,
    event: &InputEvent,
    cx: &gpui_kit::App,
) -> Option<T> {
    let changed = matches!(event, InputEvent::Change);
    changed.then(|| input.read(cx).value().trim().parse().ok())?
}

/// The fonts to choose from, starting with ours, and where `chosen` is.
fn font_choices(mut found: Vec<String>, chosen: &str) -> (Fonts, Option<IndexPath>) {
    // It stays in the list even when it is not installed any more.
    if !chosen.is_empty() && !found.iter().any(|name| name == chosen) {
        found.insert(0, chosen.to_owned());
    }
    found.retain(|name| name != look::CODE_FONT);
    found.insert(0, look::CODE_FONT.to_owned());
    let at = found.iter().position(|name| name == chosen);
    let at = IndexPath::default().row(at.unwrap_or_default());
    let names: Vec<SharedString> = found.into_iter().map(SharedString::from).collect();
    (SearchableVec::new(names), Some(at))
}

/// The installed fonts whose characters are all as wide as each other.
fn monospace_fonts(system: &TextSystem) -> Vec<String> {
    let mut names = system.all_font_names();
    names.sort();
    names.dedup();
    // Those starting with a dot are for the system itself.
    names.retain(|name| {
        let id = system.resolve_font(&font(name.clone()));
        let width = |c| system.advance(id, px(100.0), c).ok().map(|size| size.width);
        !name.starts_with('.') && width('i').is_some() && width('i') == width('M')
    });
    names
}
