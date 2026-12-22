//! The question before closing, and the system's file pickers.

use std::cell::Cell;
use std::path::PathBuf;

use futures::channel::oneshot;
use gpui_kit::component::WindowExt as _;
use gpui_kit::component::button::{Button, ButtonVariants as _};
use gpui_kit::prelude::*;
use gpui_kit::{Context, Window, div, px};
use rust_runjs::compile::Language;

use super::app::App;
use super::document::Document;
use super::tabs::{Tab, TabId};

const JAVASCRIPT: (&str, &[&str]) = ("JavaScript", &["js", "mjs", "cjs"]);
const TYPESCRIPT: (&str, &[&str]) = ("TypeScript", &["ts", "mts", "cts"]);

#[derive(Clone, Copy)]
pub enum Purpose {
    Open,
    SaveAs { tab: TabId, then_close: bool },
}

/// Without paths when the user cancelled.
pub type Picked = oneshot::Receiver<Vec<PathBuf>>;

pub fn pick_files(window: &Window) -> Picked {
    let every: Vec<_> = [JAVASCRIPT.1, TYPESCRIPT.1].concat();
    let dialog = rfd::FileDialog::new()
        .set_parent(window)
        .set_title("Open")
        .add_filter("JavaScript and TypeScript", &every)
        .add_filter("All files", &["*"]);
    ask(|| dialog.pick_files().unwrap_or_default())
}

pub fn pick_where_to_save(document: &Document, window: &Window) -> Picked {
    let mut kinds = [JAVASCRIPT, TYPESCRIPT];
    if document.language == Language::TypeScript {
        kinds.reverse();
    }
    let mut dialog = rfd::FileDialog::new()
        .set_parent(window)
        .set_title("Save as")
        .set_file_name(document.file_name_suggestion());
    if let Some(folder) = document.path().and_then(|path| path.parent()) {
        dialog = dialog.set_directory(folder);
    }
    for (name, extensions) in kinds {
        dialog = dialog.add_filter(name, extensions);
    }
    let dialog = dialog.add_filter("All files", &["*"]);
    ask(|| dialog.save_file().into_iter().collect())
}

/// On its own thread, so the window stays alive behind the dialog.
fn ask(question: impl FnOnce() -> Vec<PathBuf> + Send + 'static) -> Picked {
    let (answer, picked) = oneshot::channel();
    std::thread::spawn(move || {
        _ = answer.send(question());
    });
    picked
}

/// For when there is no window to say it in.
pub fn no_window(reason: &str) {
    eprintln!("Could not open a window: {reason}");
    rfd::MessageDialog::new()
        .set_level(rfd::MessageLevel::Error)
        .set_title(super::NAME)
        .set_description(format!("Could not open a window.\n\n{reason}"))
        .show();
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum CloseAnswer {
    Save,
    Discard,
    Cancel,
}

/// Calls [`App::answer_close`] with what the user chose.
pub fn confirm_close(tab: &Tab, window: &mut Window, cx: &mut Context<App>) {
    let is_file = tab.document.path().is_some();
    let title = format!("Close {}?", tab.document.title());
    let (reason, save) = if is_file {
        let reason = "It has changes that are not saved to the file yet.";
        (reason, "Save and close")
    } else {
        let reason = "Its text is not saved to a file and will be gone.";
        (reason, "Save as and close")
    };
    let app = cx.weak_entity();
    let id = tab.id;
    let answers = move |answer: CloseAnswer| {
        let app = app.clone();
        move |_: &gpui_kit::ClickEvent, window: &mut Window, cx: &mut gpui_kit::App| {
            window.close_dialog(cx);
            _ = app.update(cx, |app, cx| app.answer_close(id, answer, window, cx));
        }
    };

    let safest = cx.focus_handle();
    let just_opened = Cell::new(true);
    window.open_dialog(cx, move |dialog, window, cx| {
        if just_opened.replace(false) {
            safest.focus(window, cx);
        }
        let buttons = div()
            .flex()
            .flex_wrap()
            .justify_end()
            .gap(px(8.0))
            .child(
                Button::new("cancel")
                    .ghost()
                    .label("Cancel")
                    .on_click(answers(CloseAnswer::Cancel)),
            )
            .child(
                Button::new("discard")
                    .outline()
                    .label("Close without saving")
                    .on_click(answers(CloseAnswer::Discard)),
            )
            .child(
                Button::new("save")
                    .primary()
                    .track_focus(&safest)
                    .label(save)
                    .on_click(answers(CloseAnswer::Save)),
            );
        dialog
            .title(title.clone())
            .w(px(430.0))
            .close_button(false)
            .child(reason)
            .footer(buttons)
    });
}
