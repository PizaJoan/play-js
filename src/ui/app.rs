//! The application: its state, what each command does, and the strips around the workspace.

use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

use eframe::egui::{Context, Event, Frame, Margin, Panel, Ui, UiBuilder, vec2};

use super::chrome::{self, Clicked};
use super::command::{self, Command};
use super::dialogs::{self, CloseAnswer, FilePicker, Purpose};
use super::session::{Session, Settings};
use super::tabs::{Tab, TabId, Tabs};
use super::theme::{self, Palette};
use super::workspace;

const SAVE_INTERVAL: Duration = Duration::from_secs(5);

pub struct App {
    tabs: Tabs,
    settings: Settings,
    split: f32,
    window: Option<Window>,
    picker: Option<FilePicker>,
    problem: Option<String>,
    /// Since when there may be something the state file does not have yet.
    unsaved_since: Option<Instant>,
    reveal_active_tab: bool,
    /// egui keeps the focus out of the main window for one more frame after a modal closes.
    window_just_closed: bool,
}

/// Blocks the main window while it is open.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Window {
    Settings,
    ConfirmClose(TabId),
}

impl App {
    pub fn new(context: &eframe::CreationContext<'_>, files: Vec<PathBuf>) -> Self {
        let saved: Option<Session> = context
            .storage
            .and_then(|storage| eframe::get_value(storage, eframe::APP_KEY));
        let Session {
            tabs,
            active,
            split,
            settings,
        } = saved.unwrap_or_default();
        let (tabs, failed) = match Tabs::restore(tabs, active) {
            Some(mut tabs) => {
                let failed = tabs.open(files);
                (tabs, failed)
            }
            None => Tabs::first_launch(files),
        };

        let mut app = Self {
            tabs,
            settings,
            split,
            window: None,
            picker: None,
            problem: None,
            unsaved_since: None,
            reveal_active_tab: true,
            window_just_closed: false,
        };
        app.report_unreadable(failed);
        context
            .egui_ctx
            .options_mut(|options| options.zoom_with_keyboard = false);
        app.apply_look(&context.egui_ctx);
        app.tabs.active().editor.focus(&context.egui_ctx);
        app
    }

    fn apply_look(&self, ctx: &Context) {
        ctx.set_theme(self.settings.theme);
        theme::install(ctx, self.settings.font_size);
    }

    fn report_unreadable(&mut self, failed: Vec<(PathBuf, std::io::Error)>) {
        if !failed.is_empty() {
            let reasons = failed
                .iter()
                .map(|(path, error)| failure("open", path, error));
            self.problem = Some(reasons.collect::<Vec<_>>().join("\n"));
        }
    }

    fn execute(&mut self, command: Command, ctx: &Context, frame: &eframe::Frame) {
        let shown = self.tabs.active().id;
        match command {
            Command::NewTab => self.tabs.add_scratch(""),
            Command::CloseTab => self.close(shown),
            Command::NextTab => self.tabs.next(),
            Command::PreviousTab => self.tabs.previous(),
            Command::SelectTab(index) => self.tabs.select(index),
            Command::Open => {
                self.picker
                    .get_or_insert_with(|| FilePicker::open(ctx, frame));
            }
            Command::Save => self.save(shown, false, ctx, frame),
            Command::SaveAs => self.pick_file_to_save(shown, false, ctx, frame),
            Command::Run => self.run(ctx),
            Command::Stop => self.tabs.active_mut().playground.stop(),
            Command::Settings => self.window = Some(Window::Settings),
            Command::LargerText => self.settings.change_font_size(1.0),
            Command::SmallerText => self.settings.change_font_size(-1.0),
            Command::ResetText => self.settings.reset_font_size(),
            Command::Edit(_) => {}
        }
        if self.tabs.active().id != shown {
            self.reveal_active_tab = true;
        }
        if self.window.is_none() {
            self.tabs.active().editor.focus(ctx);
        }
        ctx.request_repaint();
    }

    fn run(&mut self, ctx: &Context) {
        let Tab {
            document,
            playground,
            ..
        } = self.tabs.active_mut();
        let wake = ctx.clone();
        let options = self.settings.run_options(document.language);
        playground.start(&document.text, options, move || wake.request_repaint());
    }

    fn run_when_due(&mut self, ctx: &Context) {
        if !self.settings.auto_run {
            return;
        }
        let tab = self.tabs.active();
        let options = self.settings.run_options(tab.document.language);
        let due = tab
            .playground
            .due_in(&tab.document.text, &options, Instant::now());
        match due {
            None => {}
            Some(Duration::ZERO) => self.run(ctx),
            Some(left) => ctx.request_repaint_after(left),
        }
    }

    fn close(&mut self, id: TabId) {
        let Some(tab) = self.tabs.get_mut(id) else {
            return;
        };
        if tab.document.loses_text_when_closed() {
            self.tabs.select_id(id);
            self.window = Some(Window::ConfirmClose(id));
        } else {
            self.tabs.close(id);
        }
    }

    fn save(&mut self, id: TabId, then_close: bool, ctx: &Context, frame: &eframe::Frame) {
        let Some(tab) = self.tabs.get_mut(id) else {
            return;
        };
        match tab.document.save() {
            None => self.pick_file_to_save(id, then_close, ctx, frame),
            Some(Ok(())) if then_close => self.tabs.close(id),
            Some(Ok(())) => self.problem = None,
            Some(Err(error)) => {
                let name = tab.document.title();
                self.problem = Some(failure("save", name.as_ref(), &error));
            }
        }
    }

    fn pick_file_to_save(
        &mut self,
        id: TabId,
        then_close: bool,
        ctx: &Context,
        frame: &eframe::Frame,
    ) {
        if self.picker.is_none()
            && let Some(tab) = self.tabs.get_mut(id)
        {
            self.picker = Some(FilePicker::save(ctx, frame, &tab.document, id, then_close));
        }
    }

    fn finish_picking(&mut self, ctx: &Context) {
        let Some((purpose, paths)) = self.picker.as_ref().and_then(FilePicker::poll) else {
            return;
        };
        self.picker = None;
        if paths.is_empty() {
            return;
        }
        self.problem = None;
        self.reveal_active_tab = true;
        self.unsaved_since.get_or_insert_with(Instant::now);
        match purpose {
            Purpose::Open => {
                let failed = self.tabs.open(paths);
                self.report_unreadable(failed);
            }
            Purpose::SaveAs {
                tab: id,
                then_close,
            } => {
                let Some(tab) = self.tabs.get_mut(id) else {
                    return;
                };
                for path in paths {
                    match tab.document.save_as(path.clone()) {
                        Ok(()) if then_close => return self.tabs.close(id),
                        Ok(()) => {}
                        Err(error) => self.problem = Some(failure("save", &path, &error)),
                    }
                }
            }
        }
        self.tabs.active().editor.focus(ctx);
    }

    /// Takes the shortcuts out of the input. They run at the end of the frame, once the editor
    /// has everything that was typed before them.
    fn take_shortcuts(&self, ctx: &Context) -> Vec<Command> {
        if self.window.is_some() {
            return Vec::new();
        }
        let mut commands = Vec::new();
        ctx.input_mut(|input| {
            input.events.retain(|event| {
                let Event::Key {
                    key,
                    pressed: true,
                    repeat,
                    modifiers,
                    ..
                } = event
                else {
                    return true;
                };
                match command::for_key(*key, *modifiers) {
                    None | Some(Command::Edit(_)) => true,
                    Some(command) => {
                        if !repeat {
                            commands.push(command);
                        }
                        false
                    }
                }
            });
        });
        commands
    }

    fn notices(&mut self, ui: &mut Ui) {
        let palette = Palette::of(ui.visuals());
        let cut_short = chrome::cut_short(&self.tabs.active().playground.state);
        let frame = Frame::new()
            .fill(palette.warn_fill)
            .inner_margin(Margin::symmetric(10, 4));
        let panel = |name: &'static str| Panel::bottom(name).frame(frame).resizable(false);
        if let Some(text) = cut_short {
            panel("cut short").show(ui, |ui| chrome::notice(ui, text, false));
        }
        if let Some(text) = &self.problem
            && panel("problem")
                .show(ui, |ui| chrome::notice(ui, text, true))
                .inner
        {
            self.problem = None;
        }
    }

    /// eframe only saves while drawing, and an idle window does not draw.
    fn save_when_due(&mut self, ctx: &Context) {
        if let Some(since) = self.unsaved_since {
            let due = since + SAVE_INTERVAL + Duration::from_millis(100);
            ctx.request_repaint_after(due.saturating_duration_since(Instant::now()));
        }
    }

    fn window(&mut self, ctx: &Context, frame: &eframe::Frame) {
        match self.window {
            None => {}
            Some(Window::Settings) => {
                let before = self.settings.clone();
                let open = dialogs::settings(ctx, &mut self.settings);
                if self.settings != before {
                    self.tabs.active_mut().playground.changed();
                    ctx.request_repaint();
                }
                if !open {
                    self.close_window(ctx);
                }
            }
            Some(Window::ConfirmClose(id)) => {
                let answer = self
                    .tabs
                    .get_mut(id)
                    .map(|tab| dialogs::confirm_close(ctx, &tab.document));
                let answer = answer.unwrap_or(Some(CloseAnswer::Cancel));
                match answer {
                    None => return,
                    Some(CloseAnswer::Save) => self.save(id, true, ctx, frame),
                    Some(CloseAnswer::Discard) => self.tabs.close(id),
                    Some(CloseAnswer::Cancel) => {}
                }
                self.close_window(ctx);
            }
        }
    }

    fn close_window(&mut self, ctx: &Context) {
        self.window = None;
        self.window_just_closed = true;
        ctx.request_repaint();
    }
}

impl eframe::App for App {
    fn logic(&mut self, ctx: &Context, _: &mut eframe::Frame) {
        for tab in self.tabs.iter_mut() {
            tab.playground.poll();
        }
        self.finish_picking(ctx);
    }

    fn ui(&mut self, ui: &mut Ui, frame: &mut eframe::Frame) {
        let ctx = ui.ctx().clone();
        if ctx.input(|input| !input.events.is_empty()) {
            self.unsaved_since.get_or_insert_with(Instant::now);
        }
        let mut commands = self.take_shortcuts(&ctx);
        let mut closing = None;

        let palette = Palette::of(ui.visuals());
        ui.painter().rect_filled(ui.max_rect(), 0.0, palette.base);
        let strip = Frame::new().fill(palette.chrome);
        ui.spacing_mut().item_spacing.y = 0.0;
        let clicked = strip.show(ui, |ui| {
            chrome::top_strip(ui, &self.tabs, self.reveal_active_tab)
        });
        self.reveal_active_tab = false;
        match clicked.inner {
            None => {}
            Some(Clicked::Command(command)) => commands.push(command),
            Some(Clicked::CloseTab(id)) => closing = Some(id),
        }

        let (rest, status) = {
            let area = ui.available_rect_before_wrap();
            area.split_top_bottom_at_y(area.bottom() - ui.spacing().interact_size.y - 8.0)
        };
        let main = &mut ui.new_child(UiBuilder::new().max_rect(rest));
        self.notices(main);
        let caret = workspace::show(
            main,
            self.tabs.active_mut(),
            &self.settings,
            &mut self.split,
        );

        ui.painter().rect_filled(status, 0.0, palette.chrome);
        let status = status.shrink2(vec2(10.0, 4.0));
        let status = &mut ui.new_child(UiBuilder::new().max_rect(status));
        let tab = self.tabs.active_mut();
        if chrome::status_bar(status, tab, caret) {
            tab.playground.changed();
        }

        if std::mem::take(&mut self.window_just_closed) {
            self.tabs.active().editor.focus(&ctx);
            ctx.request_repaint();
        }
        self.window(&ctx, frame);
        if let Some(id) = closing {
            self.close(id);
            ctx.request_repaint();
        }
        for command in commands {
            self.execute(command, &ctx, frame);
        }
        self.run_when_due(&ctx);
        self.save_when_due(&ctx);
        self.apply_look(&ctx);
    }

    fn save(&mut self, storage: &mut dyn eframe::Storage) {
        let session = Session {
            tabs: self
                .tabs
                .iter()
                .map(|tab| tab.document.to_saved())
                .collect(),
            active: self.tabs.active_index(),
            split: self.split,
            settings: self.settings.clone(),
        };
        eframe::set_value(storage, eframe::APP_KEY, &session);
        self.unsaved_since = None;
    }

    fn auto_save_interval(&self) -> Duration {
        SAVE_INTERVAL
    }

    /// Everything worth keeping is in [`Session`].
    fn persist_egui_memory(&self) -> bool {
        false
    }
}

fn failure(what: &str, path: &Path, error: &std::io::Error) -> String {
    format!("Could not {what} {}: {error}", path.display())
}
