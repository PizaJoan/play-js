//! The editor and the results side by side.

use eframe::egui::{
    CursorIcon, EventFilter, Id, Key, Pos2, Rangef, Rect, ScrollArea, Sense, Shape, Stroke, Ui,
    UiBuilder, epaint::CubicBezierShape, vec2,
};
use rust_runjs::run::Outcome;

use super::command::Command;
use super::editor::{self, Caret};
use super::playground::RunState;
use super::results::{self, Arrangement};
use super::session::Settings;
use super::tabs::Tab;
use super::theme::{self, Palette};

/// Between the panes. Wide enough to follow a line from the code to a result further down.
const GAP: f32 = 18.0;
const NARROWEST_PANE: f32 = 140.0;

/// Returns where the caret is.
pub fn show(ui: &mut Ui, tab: &mut Tab, settings: &Settings, split: &mut f32) -> Caret {
    let area = ui.available_rect_before_wrap();
    let widest = (area.width() - GAP - NARROWEST_PANE).max(NARROWEST_PANE);
    let gap_left = area.left() + (area.width() * *split).clamp(NARROWEST_PANE, widest);
    let gap = Rect::from_x_y_ranges(gap_left..=gap_left + GAP, area.y_range());
    let gap_id = ui.scope_id().with("divider");

    let painter = ui.painter().clone();
    let divider = painter.add(Shape::Noop);
    let caret = if settings.align_results {
        aligned(ui, tab, settings, gap.x_range())
    } else {
        separate(ui, tab, settings, area, gap)
    };

    let palette = Palette::of(ui.visuals());
    let handle = ui
        .interact(gap, gap_id, Sense::click_and_drag())
        .on_hover_and_drag_cursor(CursorIcon::ResizeHorizontal);
    if handle.double_clicked() {
        *split = 0.5;
    } else if handle.dragged()
        && let Some(pointer) = handle.interact_pointer_pos()
    {
        *split = (pointer.x - GAP / 2.0 - area.left()) / area.width();
    }
    if handle.has_focus() {
        move_with_arrow_keys(ui, gap_id, split);
    }
    let in_use = handle.hovered() || handle.dragged() || handle.has_focus();
    let stroke = if in_use {
        Stroke::new(2.0, palette.accent)
    } else {
        Stroke::new(1.0, palette.divider)
    };
    painter.set(divider, Shape::vline(gap.left(), gap.y_range(), stroke));
    *split = split.clamp(0.0, 1.0);
    caret
}

fn move_with_arrow_keys(ui: &Ui, id: Id, split: &mut f32) {
    let filter = EventFilter {
        horizontal_arrows: true,
        ..EventFilter::default()
    };
    ui.memory_mut(|memory| memory.set_focus_lock_filter(id, filter));
    let step = |key| ui.input(|input| input.num_presses(key)) as f32 * 0.02;
    *split += step(Key::ArrowRight) - step(Key::ArrowLeft);
}

fn aligned(ui: &mut Ui, tab: &mut Tab, settings: &Settings, gap: Rangef) -> Caret {
    let view_height = ui.available_height();
    ScrollArea::vertical()
        .id_salt(("aligned", tab.id))
        .auto_shrink(false)
        .show(ui, |ui| {
            let area = ui.max_rect();
            let min_height = view_height.max(tab.playground.results.height());
            let code_rect = Rect::from_x_y_ranges(area.left()..=gap.min, area.y_range());
            let results_rect = Rect::from_x_y_ranges(gap.max..=area.right(), area.y_range());

            let code_ui = &mut ui.new_child(UiBuilder::new().max_rect(code_rect));
            let code = show_code(code_ui, tab, settings, min_height);
            let results_ui = &mut ui.new_child(UiBuilder::new().max_rect(results_rect));
            let arrangement = Arrangement::BesideCode(&code.line_tops);
            let shown = show_results(results_ui, tab, settings, &arrangement);

            let palette = Palette::of(ui.visuals());
            let half_line = theme::line_height(settings.font_size) / 2.0;
            for (line, to) in &shown.groups {
                let Some(top) = code.line_tops.get(*line as usize - 1) else {
                    continue;
                };
                let from = area.top() + top + half_line;
                let stroke = if shown.hovered_line == Some(*line) {
                    Stroke::new(1.5, palette.accent)
                } else {
                    Stroke::new(1.0, palette.outline)
                };
                link(ui, gap, from, *to, stroke);
            }

            after(code_ui, tab, &code, &shown);
            let height = code.height.max(shown.height);
            ui.expand_to_include_rect(Rect::from_min_size(area.min, vec2(area.width(), height)));
            code.caret
        })
        .inner
}

/// Ties a source line to its first result.
fn link(ui: &Ui, gap: Rangef, from: f32, to: f32, stroke: Stroke) {
    let middle = gap.center();
    ui.painter().add(CubicBezierShape::from_points_stroke(
        [
            Pos2::new(gap.min, from),
            Pos2::new(middle, from),
            Pos2::new(middle, to),
            Pos2::new(gap.max, to),
        ],
        false,
        eframe::egui::Color32::TRANSPARENT,
        stroke,
    ));
}

fn separate(ui: &mut Ui, tab: &mut Tab, settings: &Settings, area: Rect, gap: Rect) -> Caret {
    let code_rect = Rect::from_x_y_ranges(area.left()..=gap.left(), area.y_range());
    let results_rect = Rect::from_x_y_ranges(gap.right()..=area.right(), area.y_range());

    let code_ui = &mut ui.new_child(UiBuilder::new().max_rect(code_rect));
    let code = ScrollArea::vertical()
        .id_salt(("code", tab.id))
        .auto_shrink(false)
        .show(code_ui, |ui| {
            let code = show_code(ui, tab, settings, area.height());
            (code, ui.new_child(UiBuilder::new().max_rect(ui.max_rect())))
        })
        .inner;
    let (code, code_ui) = code;

    let results_ui = &mut ui.new_child(UiBuilder::new().max_rect(results_rect));
    let shown = ScrollArea::vertical()
        .id_salt(("results", tab.id))
        .auto_shrink(false)
        .show(results_ui, |ui| {
            let shown = show_results(ui, tab, settings, &Arrangement::InOrder);
            ui.allocate_space(vec2(0.0, shown.height));
            shown
        })
        .inner;
    after(&code_ui, tab, &code, &shown);
    ui.advance_cursor_after_rect(area);
    code.caret
}

fn show_code(ui: &mut Ui, tab: &mut Tab, settings: &Settings, min_height: f32) -> editor::Shown {
    let Tab {
        editor, document, ..
    } = tab;
    let shown = editor.show(ui, document, settings.font_size, min_height);
    if shown.changed {
        tab.playground.changed();
    }
    shown
}

fn show_results(
    ui: &Ui,
    tab: &mut Tab,
    settings: &Settings,
    arrangement: &Arrangement<'_>,
) -> results::Shown {
    let results = &mut tab.playground.results;
    let shown = results.show(ui, settings.font_size, arrangement);
    if results.len() == 0
        && let Some(message) = nothing_to_show(&tab.playground.state, settings)
    {
        let galley = ui.painter().layout(
            message,
            eframe::egui::TextStyle::Body.resolve(ui.style()),
            Palette::of(ui.visuals()).dim,
            ui.max_rect().width() - 20.0,
        );
        let at = ui.max_rect().min + vec2(10.0, 4.0);
        ui.painter()
            .galley(at, galley, Palette::of(ui.visuals()).dim);
    }
    shown
}

fn nothing_to_show(state: &RunState, settings: &Settings) -> Option<String> {
    match state {
        RunState::NeverRan if settings.auto_run => None,
        RunState::NeverRan => Some(format!(
            "Press {} to run this code.",
            Command::Run.shortcut()
        )),
        RunState::Finished {
            outcome: Outcome::Completed,
            ..
        } => Some(if settings.auto_log {
            "Nothing to show yet. Type an expression, or call console.log().".to_owned()
        } else {
            "Nothing was logged. Values of expressions are turned off in Settings.".to_owned()
        }),
        RunState::Stopped => Some("Stopped before there was anything to show.".to_owned()),
        RunState::Running { .. } | RunState::Finished { .. } => None,
    }
}

/// What the results ask of the editor.
fn after(code_ui: &Ui, tab: &mut Tab, code: &editor::Shown, results: &results::Shown) {
    if let Some(line) = results.hovered_line {
        code.highlight_line(code_ui, line);
    }
    if let Some(line) = results.go_to_line {
        let text = &tab.document.text;
        tab.editor.go_to_line(code_ui.ctx(), text, line);
        code_ui.ctx().request_repaint();
    }
}
