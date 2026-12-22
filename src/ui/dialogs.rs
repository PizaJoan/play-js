//! Windows on top of the main one: settings, the question before closing, and the system's file
//! pickers.

use std::path::PathBuf;
use std::sync::mpsc::{Receiver, TryRecvError, channel};

use eframe::egui::{
    Color32, Context, DragValue, Frame, Grid, Id, Margin, Modal, RichText, TextStyle,
    ThemePreference, Ui,
};
use rust_runjs::compile::Language;

use super::command::Command;
use super::document::Document;
use super::editing::Edit;
use super::session::Settings;
use super::tabs::TabId;

const JAVASCRIPT: (&str, &[&str]) = ("JavaScript", &["js", "mjs", "cjs"]);
const TYPESCRIPT: (&str, &[&str]) = ("TypeScript", &["ts", "mts", "cts"]);

#[derive(Clone, Copy)]
pub enum Purpose {
    Open,
    SaveAs { tab: TabId, then_close: bool },
}

/// A system file picker. It runs on its own thread, so the window stays alive behind it.
pub struct FilePicker {
    purpose: Purpose,
    picked: Receiver<Vec<PathBuf>>,
}

impl FilePicker {
    pub fn open(ctx: &Context, frame: &eframe::Frame) -> Self {
        let every: Vec<_> = [JAVASCRIPT.1, TYPESCRIPT.1].concat();
        let dialog = rfd::FileDialog::new()
            .set_parent(frame)
            .set_title("Open")
            .add_filter("JavaScript and TypeScript", &every)
            .add_filter("All files", &["*"]);
        Self::start(ctx, Purpose::Open, || {
            dialog.pick_files().unwrap_or_default()
        })
    }

    pub fn save(
        ctx: &Context,
        frame: &eframe::Frame,
        document: &Document,
        tab: TabId,
        then_close: bool,
    ) -> Self {
        let mut kinds = [JAVASCRIPT, TYPESCRIPT];
        if document.language == Language::TypeScript {
            kinds.reverse();
        }
        let mut dialog = rfd::FileDialog::new()
            .set_parent(frame)
            .set_title("Save as")
            .set_file_name(document.file_name_suggestion());
        if let Some(folder) = document.path().and_then(|path| path.parent()) {
            dialog = dialog.set_directory(folder);
        }
        for (name, extensions) in kinds {
            dialog = dialog.add_filter(name, extensions);
        }
        let dialog = dialog.add_filter("All files", &["*"]);
        Self::start(ctx, Purpose::SaveAs { tab, then_close }, || {
            dialog.save_file().into_iter().collect()
        })
    }

    fn start(
        ctx: &Context,
        purpose: Purpose,
        ask: impl FnOnce() -> Vec<PathBuf> + Send + 'static,
    ) -> Self {
        let (answer, picked) = channel();
        let ctx = ctx.clone();
        std::thread::spawn(move || {
            _ = answer.send(ask());
            ctx.request_repaint();
        });
        Self { purpose, picked }
    }

    /// `None` while the picker is still open. No paths when the user cancelled.
    pub fn poll(&self) -> Option<(Purpose, Vec<PathBuf>)> {
        match self.picked.try_recv() {
            Ok(paths) => Some((self.purpose, paths)),
            Err(TryRecvError::Disconnected) => Some((self.purpose, Vec::new())),
            Err(TryRecvError::Empty) => None,
        }
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum CloseAnswer {
    Save,
    Discard,
    Cancel,
}

pub fn confirm_close(ctx: &Context, document: &Document) -> Option<CloseAnswer> {
    let is_file = document.path().is_some();
    let modal = modal(ctx, "confirm close", |ui| {
        ui.set_max_width(380.0);
        ui.heading(format!("Close {}?", document.title()));
        ui.label(if is_file {
            "It has changes that are not saved to the file yet."
        } else {
            "Its text is not saved to a file and will be gone."
        });
        ui.add_space(8.0);
        ui.horizontal(|ui| {
            let mut answer = None;
            let save = ui.button(if is_file {
                "Save and close"
            } else {
                "Save as and close"
            });
            if ui.memory(|memory| memory.focused().is_none()) {
                save.request_focus();
            }
            for (button, means) in [
                (save, CloseAnswer::Save),
                (ui.button("Close without saving"), CloseAnswer::Discard),
                (ui.button("Cancel"), CloseAnswer::Cancel),
            ] {
                if button.clicked() {
                    answer = Some(means);
                }
            }
            answer
        })
        .inner
    });
    let dismissed = modal.should_close().then_some(CloseAnswer::Cancel);
    modal.inner.or(dismissed)
}

/// `false` once the user is done with it.
pub fn settings(ctx: &Context, settings: &mut Settings) -> bool {
    let modal = modal(ctx, "settings", |ui| {
        let done = ui.horizontal_top(|ui| {
            ui.vertical(|ui| {
                ui.set_width(262.0);
                ui.heading("Settings");
                ui.add_space(4.0);
                options(ui, settings);
                ui.add_space(8.0);
                let done = ui.button("Done");
                if ui.memory(|memory| memory.focused().is_none()) {
                    done.request_focus();
                }
                done.clicked()
            })
            .inner
                | {
                    ui.add_space(16.0);
                    ui.vertical(|ui| {
                        ui.heading("Shortcuts");
                        ui.add_space(4.0);
                        shortcuts(ui);
                    });
                    false
                }
        });
        done.inner
    });
    !(modal.inner || modal.should_close())
}

fn options(ui: &mut Ui, settings: &mut Settings) {
    ui.checkbox(&mut settings.auto_run, "Run as you type");
    ui.checkbox(&mut settings.auto_log, "Show the value of each expression");
    ui.add_enabled_ui(settings.auto_log, |ui| {
        ui.checkbox(&mut settings.show_undefined, "Include undefined values");
    });
    ui.checkbox(&mut settings.align_results, "Align results with code");
    ui.add_space(4.0);
    Grid::new("numbers").num_columns(2).show(ui, |ui| {
        let label = ui.label("Time limit");
        let limit = DragValue::new(&mut settings.time_limit_seconds)
            .range(Settings::TIME_LIMITS)
            .speed(0.1)
            .suffix(" s");
        ui.add(limit).labelled_by(label.id);
        ui.end_row();

        let label = ui.label("Font size");
        let size = DragValue::new(&mut settings.font_size)
            .range(Settings::FONT_SIZES)
            .speed(0.1)
            .fixed_decimals(0);
        ui.add(size).labelled_by(label.id);
        settings.font_size = settings.font_size.round();
        ui.end_row();

        ui.label("Theme");
        ui.horizontal(|ui| {
            for (theme, name) in [
                (ThemePreference::System, "System"),
                (ThemePreference::Dark, "Dark"),
                (ThemePreference::Light, "Light"),
            ] {
                ui.radio_value(&mut settings.theme, theme, name);
            }
        });
        ui.end_row();
    });
}

fn shortcuts(ui: &mut Ui) {
    let height = ui.text_style_height(&TextStyle::Body);
    let grid = Grid::new("shortcuts").num_columns(2).min_row_height(height);
    grid.spacing([12.0, 3.0]).show(ui, |ui| {
        for (what, command) in [
            ("Run", Command::Run),
            ("Stop", Command::Stop),
            ("New tab", Command::NewTab),
            ("Close tab", Command::CloseTab),
            ("Next tab", Command::NextTab),
            ("Previous tab", Command::PreviousTab),
            ("Open", Command::Open),
            ("Save", Command::Save),
            ("Save as", Command::SaveAs),
            ("Toggle comment", Command::Edit(Edit::ToggleComment)),
            ("Delete line", Command::Edit(Edit::DeleteLine)),
            ("Duplicate line", Command::Edit(Edit::DuplicateLine)),
            ("Larger text", Command::LargerText),
            ("Smaller text", Command::SmallerText),
        ] {
            ui.label(what);
            ui.label(RichText::new(command.shortcut()).weak());
            ui.end_row();
        }
    });
}

fn modal<T>(
    ctx: &Context,
    name: &str,
    content: impl FnOnce(&mut Ui) -> T,
) -> eframe::egui::ModalResponse<T> {
    let frame = Frame::window(&ctx.global_style()).inner_margin(Margin::same(18));
    Modal::new(Id::unique(name))
        .frame(frame)
        .backdrop_color(Color32::from_black_alpha(90))
        .show(ctx, content)
}
