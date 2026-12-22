//! The strips around the workspace: tabs and buttons on top, the state of the run below.

use std::time::Duration;

use eframe::egui::{
    Align, Align2, Button, ComboBox, CursorIcon, Layout, Pos2, Rect, Response, Role, ScrollArea,
    Sense, Shape, Stroke, StrokeKind, TextStyle, Ui, WidgetInfo, scroll_area::ScrollBarVisibility,
    vec2,
};
use rust_runjs::compile::Language;
use rust_runjs::run::Outcome;

use super::command::Command;
use super::editor::Caret;
use super::playground::RunState;
use super::tabs::{Tab, TabId, Tabs};
use super::theme::Palette;

const LONGEST_TITLE: usize = 32;

pub enum Clicked {
    Command(Command),
    CloseTab(TabId),
}

/// `reveal` scrolls the active tab into view when there are more tabs than fit.
pub fn top_strip(ui: &mut Ui, tabs: &Tabs, reveal: bool) -> Option<Clicked> {
    let height = ui.spacing().interact_size.y + 10.0;
    let (strip, _) = ui.allocate_exact_size(vec2(ui.available_width(), height), Sense::hover());
    let divider = Stroke::new(1.0, Palette::of(ui.visuals()).divider);
    ui.painter()
        .hline(strip.x_range(), strip.bottom() - 0.5, divider);

    let mut clicked = None;
    let layout = Layout::right_to_left(Align::Center);
    let builder = eframe::egui::UiBuilder::new().max_rect(strip);
    ui.scope_builder(builder.layout(layout), |ui| {
        ui.spacing_mut().item_spacing.x = 6.0;
        ui.add_space(8.0);
        let button = ui.button("Settings");
        for (command, response) in [
            (Command::Settings, button),
            run_button(ui, tabs.active().playground.is_running()),
        ] {
            if response.on_hover_text(command.shortcut()).clicked() {
                clicked = Some(Clicked::Command(command));
            }
        }
        ui.add_space(4.0);
        ui.with_layout(Layout::left_to_right(Align::Min), |ui| {
            ui.spacing_mut().item_spacing.x = 0.0;
            ui.style_mut().always_scroll_the_only_direction = true;
            let strip =
                ScrollArea::horizontal().scroll_bar_visibility(ScrollBarVisibility::AlwaysHidden);
            strip.show(ui, |ui| {
                for (index, tab) in tabs.iter().enumerate() {
                    let active = index == tabs.active_index();
                    let (button, close) = tab_button(ui, tab, active, height);
                    if active && reveal {
                        button.scroll_to_me(None);
                    }
                    if close || button.middle_clicked() {
                        clicked = Some(Clicked::CloseTab(tab.id));
                    } else if button.clicked() {
                        clicked = Some(Clicked::Command(Command::SelectTab(index)));
                    }
                }
                let new = Button::new("+").frame_when_inactive(false);
                let new = ui
                    .add_sized([height, height - 1.0], new)
                    .on_hover_text(format!("New tab, {}", Command::NewTab.shortcut()));
                if new.clicked() {
                    clicked = Some(Clicked::Command(Command::NewTab));
                }
            });
        });
    });
    clicked
}

/// Runs, or stops what is running.
fn run_button(ui: &mut Ui, running: bool) -> (Command, Response) {
    let (command, name) = if running {
        (Command::Stop, "Stop")
    } else {
        (Command::Run, "Run")
    };
    // The spaces leave room for the mark.
    let button = ui.add(Button::new(format!("     {name}")));
    button.widget_info(|| WidgetInfo::labeled(Role::Button, true, name));

    let centre = Pos2::new(button.rect.left() + 15.0, button.rect.center().y);
    let color = Palette::of(ui.visuals()).accent;
    let mark = if running {
        let square = Rect::from_center_size(centre, vec2(8.0, 8.0));
        Shape::rect_filled(square, 0.0, color)
    } else {
        let corners = [vec2(-3.5, -5.0), vec2(5.0, 0.0), vec2(-3.5, 5.0)];
        let corners = corners.map(|corner| centre + corner).into();
        Shape::convex_polygon(corners, color, Stroke::NONE)
    };
    ui.painter().add(mark);
    (command, button)
}

/// The tab itself, and whether its close button was clicked.
fn tab_button(ui: &mut Ui, tab: &Tab, active: bool, height: f32) -> (Response, bool) {
    const PADDING: f32 = 12.0;
    const DOT: f32 = 12.0;
    const CLOSE: f32 = 18.0;

    let palette = Palette::of(ui.visuals());
    let font = TextStyle::Button.resolve(ui.style());
    let color = if active { palette.ink } else { palette.dim };
    let modified = tab.document.is_modified();
    let title = tab.document.title();
    let shown = match title.char_indices().nth(LONGEST_TITLE) {
        Some((end, _)) => format!("{}…", &title[..end]),
        None => title.clone(),
    };
    let text = ui.painter().layout_no_wrap(shown, font, color);
    let dot = if modified { DOT } else { 0.0 };
    let width = PADDING + dot + text.size().x + 8.0 + CLOSE + 6.0;

    let (rect, button) = ui.allocate_exact_size(vec2(width, height), Sense::click());
    button.widget_info(|| WidgetInfo::selected(Role::Tab, true, active, title.as_str()));
    let button = button.on_hover_cursor(CursorIcon::PointingHand);
    let painter = ui.painter();
    if active {
        painter.rect_filled(rect, 0.0, palette.base);
        let top = Rect::from_min_size(rect.min, vec2(rect.width(), 2.0));
        painter.rect_filled(top, 0.0, palette.accent);
        painter.vline(
            rect.right(),
            rect.y_range(),
            Stroke::new(1.0, palette.divider),
        );
    } else if ui.rect_contains_pointer(rect) {
        painter.rect_filled(rect, 0.0, palette.raised);
    }
    let middle = rect.center().y;
    if modified {
        let centre = Pos2::new(rect.left() + PADDING + 3.0, middle);
        painter.circle_filled(centre, 3.5, palette.accent);
    }
    let at = Pos2::new(rect.left() + PADDING + dot, middle - text.size().y / 2.0);
    painter.galley(at, text, color);
    if button.has_focus() {
        let ring = Stroke::new(1.5, palette.accent);
        painter.rect_stroke(rect.shrink(2.0), 2.0, ring, StrokeKind::Inside);
    }

    let close = Rect::from_center_size(
        Pos2::new(rect.right() - 6.0 - CLOSE / 2.0, middle),
        vec2(CLOSE, CLOSE),
    );
    let close = ui.put(close, Button::new("×").frame_when_inactive(false).small());
    let close = close.on_hover_text(format!("Close {title}"));

    let button = match (tab.document.path(), modified) {
        (Some(path), true) => {
            button.on_hover_text(format!("{}\nHas unsaved changes", path.display()))
        }
        (Some(path), false) => button.on_hover_text(path.display().to_string()),
        (None, _) => button,
    };
    (button, close.clicked())
}

/// Returns `true` when the language changed.
pub fn status_bar(ui: &mut Ui, tab: &mut Tab, caret: Caret) -> bool {
    let language = &mut tab.document.language;
    let before = *language;
    ui.horizontal(|ui| {
        ui.label(describe(&tab.playground.state));
        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
            ComboBox::from_id_salt("language")
                .selected_text(name(*language))
                .show_ui(ui, |ui| {
                    for choice in [Language::JavaScript, Language::TypeScript] {
                        let option = ui.selectable_value(language, choice, name(choice));
                        if option.clicked() {
                            ui.close();
                        }
                    }
                });
            ui.label(format!("Line {}, column {}", caret.line, caret.column));
        });
    });
    *language != before
}

fn name(language: Language) -> &'static str {
    match language {
        Language::JavaScript => "JavaScript",
        Language::TypeScript => "TypeScript",
    }
}

fn describe(state: &RunState) -> String {
    match state {
        RunState::NeverRan => "Not run yet".to_owned(),
        RunState::Running { .. } => "Running".to_owned(),
        RunState::Stopped => "Stopped".to_owned(),
        RunState::Finished { outcome, elapsed } => {
            let how = match outcome {
                Outcome::Completed => "Finished in",
                Outcome::TimedOut => "Timed out after",
                Outcome::TooMuchOutput => "Too much output after",
            };
            format!("{how} {}", duration(*elapsed))
        }
    }
}

fn duration(elapsed: Duration) -> String {
    match elapsed.as_millis() {
        0 => "under 1 ms".to_owned(),
        millis @ 1..1000 => format!("{millis} ms"),
        _ => format!("{:.1} s", elapsed.as_secs_f32()),
    }
}

/// What to say when the last run did not get to its end by itself.
pub fn cut_short(state: &RunState) -> Option<&'static str> {
    match state {
        RunState::Finished {
            outcome: Outcome::TimedOut,
            ..
        } => Some(
            "The code was stopped because it kept running past the time limit without a pause. \
             Look for a loop that never ends, or raise the limit in Settings.",
        ),
        RunState::Finished {
            outcome: Outcome::TooMuchOutput,
            ..
        } => Some(
            "The code was stopped because it logged more than can be shown. \
             Look for a console call inside a long loop.",
        ),
        _ => None,
    }
}

/// Returns `true` when the user dismissed it.
pub fn notice(ui: &mut Ui, text: &str, can_dismiss: bool) -> bool {
    let palette = Palette::of(ui.visuals());
    ui.horizontal_top(|ui| {
        let size = ui.spacing().interact_size.y;
        let (mark, _) = ui.allocate_exact_size(vec2(14.0, size), Sense::hover());
        let font = TextStyle::Heading.resolve(ui.style());
        ui.painter().text(
            mark.center(),
            Align2::CENTER_CENTER,
            "!",
            font,
            palette.warn,
        );
        let button_width = if can_dismiss { 80.0 } else { 0.0 };
        let text_width = ui.available_width() - button_width;
        ui.allocate_ui_with_layout(
            vec2(text_width, size),
            Layout::left_to_right(Align::Center).with_main_wrap(true),
            |ui| {
                ui.set_width(text_width);
                ui.label(text);
            },
        );
        can_dismiss && ui.button("Dismiss").clicked()
    })
    .inner
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn durations_read_naturally() {
        let text = |micros| duration(Duration::from_micros(micros));
        assert_eq!(text(400), "under 1 ms");
        assert_eq!(text(12_700), "12 ms");
        assert_eq!(text(1_240_000), "1.2 s");
    }

    #[test]
    fn only_runs_that_were_cut_short_get_a_notice() {
        let finished = |outcome| RunState::Finished {
            outcome,
            elapsed: Duration::ZERO,
        };
        assert!(cut_short(&finished(Outcome::TimedOut)).is_some());
        assert!(cut_short(&finished(Outcome::TooMuchOutput)).is_some());
        assert!(cut_short(&finished(Outcome::Completed)).is_none());
        assert!(cut_short(&RunState::Stopped).is_none());
    }
}
