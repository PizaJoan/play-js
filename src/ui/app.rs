//! The application: its state and what each command does.

use std::cell::Cell;
use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::rc::Rc;
use std::time::{Duration, Instant};

use futures::StreamExt as _;
use futures::channel::mpsc;
use gpui_kit::base::ElementExt as _;
use gpui_kit::component::input::{EditorState, InputEvent};
use gpui_kit::component::window_corner_radii;
use gpui_kit::prelude::*;
use gpui_kit::{
    Along as _, Axis, Context, DragMoveEvent, Entity, FocusHandle, Focusable as _, KeyDownEvent,
    Pixels, Role, ScrollHandle, SharedString, Subscription, Task, UniformListScrollHandle, Window,
    WindowAppearance, WindowBounds, div, px,
};
use notify::Watcher as _;

use super::command::{Command, Do};
use super::dialogs::{self, CloseAnswer, Purpose};
use super::dock::Advances;
use super::document::Document;
use super::editing::Edit;
use super::editor::{self, LinkedLine};
use super::look;
use super::playground::SHORT_RUN;
use super::session::{Dock, Session, Settings};
use super::storage::Storage;
use super::tabs::{Tab, TabId, Tabs};
use super::theme::Theme;
use super::theme_files::Library;
use super::{finder, settings, status, widgets};

const SAVE_INTERVAL: Duration = Duration::from_secs(5);
/// An editor can write a theme file in several steps.
const THEME_FILE_PAUSE: Duration = Duration::from_millis(150);
const SMALLEST_PANE: f32 = 0.15;
/// How thick the strip between the panes is.
pub const SPLITTER: f32 = 7.0;

pub struct App {
    pub(super) tabs: Tabs,
    /// For the tabs that have been shown.
    editors: HashMap<TabId, Editor>,
    pub(super) settings: Settings,
    pub(super) library: Library,
    /// The one in use.
    pub(super) theme: Rc<Theme>,
    split: f32,
    split_below: f32,
    window: (f32, f32),
    maximized: bool,

    /// Highlighted in the editor while the pointer is on its result.
    pub(super) linked: LinkedLine,
    /// The line of the results that the pointer is on.
    pub(super) pointed: Option<usize>,
    pub(super) results_focus: FocusHandle,
    pub(super) results_scroll: UniformListScrollHandle,
    pub(super) sidebar_scroll: ScrollHandle,
    /// What the bar of the results says about the run.
    pub(super) run_state: SharedString,
    pub(super) advances: Advances,
    /// From the top of the panes to the first line of the code.
    pub(super) code_top: f32,
    /// As of the last frame.
    pub(super) panes_top: Rc<Cell<Pixels>>,

    pub(super) problem: Option<String>,
    picking: bool,
    storage: Storage,
    /// Tells the window that a run has something new.
    wake: mpsc::Sender<()>,
    auto_run: Option<Task<()>>,
    auto_save: Option<Task<()>>,
    theme_watcher: Option<notify::RecommendedWatcher>,
    theme_changed: mpsc::Sender<()>,
    _subscriptions: Vec<Subscription>,
    _tasks: Vec<Task<()>>,
}

struct Editor {
    state: Entity<EditorState>,
    _subscriptions: [Subscription; 2],
}

/// What is dragged to resize the panes.
struct Splitter;

impl App {
    pub fn new(
        storage: Storage,
        session: Session,
        files: Vec<PathBuf>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        let Session {
            tabs,
            active,
            split,
            split_below,
            window: size,
            maximized,
            settings,
        } = session;
        let (tabs, failed) = match Tabs::restore(tabs, active) {
            Some(mut tabs) => {
                let failed = tabs.open(files);
                (tabs, failed)
            }
            None => Tabs::first_launch(files),
        };
        let library = Library::load(themes_folder(&storage).as_deref());
        let theme = library.current(&settings, is_dark(window));

        // One message is enough to say that there is something to look at.
        let (wake, woken) = mpsc::channel(0);
        let (theme_changed, theme_changes) = mpsc::channel(0);
        let results_focus = cx.focus_handle().tab_stop(true).tab_index(0);
        let mut app = Self {
            tabs,
            editors: HashMap::new(),
            settings,
            library,
            theme: Rc::new(theme),
            split,
            split_below,
            window: size,
            maximized,
            linked: LinkedLine::default(),
            pointed: None,
            results_focus: results_focus.clone(),
            results_scroll: UniformListScrollHandle::new(),
            sidebar_scroll: ScrollHandle::new(),
            run_state: SharedString::default(),
            advances: Advances::default(),
            code_top: 0.0,
            panes_top: Rc::default(),
            problem: None,
            picking: false,
            storage,
            wake,
            auto_run: None,
            auto_save: None,
            theme_watcher: None,
            theme_changed,
            _subscriptions: vec![
                cx.observe_window_appearance(window, |app, window, cx| app.apply_look(window, cx)),
                cx.observe_window_bounds(window, Self::window_moved),
                cx.on_focus_lost(window, |app, window, cx| app.focus_editor(window, cx)),
                cx.on_blur(&results_focus, window, |app, _, cx| {
                    app.linked.set(None);
                    cx.notify();
                }),
            ],
            _tasks: vec![
                Self::poll_when_woken(woken, window, cx),
                Self::reload_themes_when_changed(theme_changes, window, cx),
            ],
        };
        app.report_unreadable(failed);
        app.watch_themes();
        look::install(&app.theme, &app.settings, cx);
        app.show_active(window, cx);

        let this = cx.weak_entity();
        window.on_window_should_close(cx, move |_, cx| {
            _ = this.update(cx, |app, _| app.save_session());
            true
        });
        app
    }

    pub(super) fn editor(&self) -> &Entity<EditorState> {
        &self.editors[&self.tabs.active().id].state
    }

    pub(super) fn focus_editor(&self, window: &mut Window, cx: &mut Context<Self>) {
        self.editor()
            .update(cx, |editor, cx| editor.focus(window, cx));
    }

    /// Call it after anything that can change which tab is active.
    fn show_active(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Tab { id, document, .. } = self.tabs.active();
        let id = *id;
        if !self.editors.contains_key(&id) {
            let editor = self.new_editor(id, document, window, cx);
            self.editors.insert(id, editor);
        }
        let open: Vec<_> = self.tabs.iter().map(|tab| tab.id).collect();
        self.editors.retain(|id, _| open.contains(id));
        self.linked.set(None);
        self.pointed = None;
        self.results_scroll = UniformListScrollHandle::new();
        self.reveal_in_sidebar();
        self.focus_editor(window, cx);
        self.run_when_due(window, cx);
        self.changed(window, cx);
    }

    fn new_editor(
        &self,
        id: TabId,
        document: &Document,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Editor {
        let state = cx.new(|cx| editor::new(document, &self.linked, window, cx));
        let on_event = move |app: &mut Self,
                             state: &Entity<EditorState>,
                             event: &InputEvent,
                             window: &mut Window,
                             cx: &mut Context<Self>| {
            if let InputEvent::Change = event {
                app.edited(id, state, window, cx);
            }
        };
        Editor {
            _subscriptions: [
                cx.subscribe_in(&state, window, on_event),
                // For the position of the caret and of the results beside the code.
                cx.observe(&state, |_, _, cx| cx.notify()),
            ],
            state,
        }
    }

    fn edited(
        &mut self,
        id: TabId,
        state: &Entity<EditorState>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if let Some(tab) = self.tabs.get_mut(id) {
            tab.document.text = state.read(cx).value().to_string();
            tab.playground.changed();
            self.run_when_due(window, cx);
            self.changed(window, cx);
        }
    }

    /// Draws again, and writes the state file in a while.
    fn changed(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        cx.notify();
        if self.auto_save.is_none() {
            self.auto_save = Some(cx.spawn_in(window, async move |app, cx| {
                cx.background_executor().timer(SAVE_INTERVAL).await;
                _ = app.update(cx, |app, _| {
                    app.auto_save = None;
                    app.save_session();
                });
            }));
        }
    }

    pub(super) fn save_session(&mut self) {
        let session = Session {
            tabs: self
                .tabs
                .iter()
                .map(|tab| tab.document.to_saved())
                .collect(),
            active: self.tabs.active_index(),
            split: self.split,
            split_below: self.split_below,
            window: self.window,
            maximized: self.maximized,
            settings: self.settings.clone(),
        };
        if let Err(error) = self.storage.save(&session) {
            eprintln!("Could not save the state: {error}");
        }
    }

    fn window_moved(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let bounds = window.window_bounds();
        self.maximized = matches!(bounds, WindowBounds::Maximized(_));
        // The size of a maximized window would replace the one to go back to.
        if let WindowBounds::Windowed(bounds) = bounds {
            self.window = (bounds.size.width.into(), bounds.size.height.into());
        }
        self.changed(window, cx);
    }

    pub(super) fn on_command(
        &mut self,
        Do(command): &Do,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.execute(*command, window, cx);
    }

    pub(super) fn execute(
        &mut self,
        command: Command,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let shown = self.tabs.active().id;
        match command {
            Command::NewTab => self.tabs.add_scratch(""),
            Command::CloseTab => return self.close(shown, window, cx),
            Command::NextTab => self.tabs.next(),
            Command::PreviousTab => self.tabs.previous(),
            Command::SelectTab(index) => self.tabs.select(index),
            Command::Open => return self.pick(Purpose::Open, window, cx),
            Command::Save => return self.save(shown, false, window, cx),
            Command::SaveAs => {
                let purpose = Purpose::SaveAs {
                    tab: shown,
                    then_close: false,
                };
                return self.pick(purpose, window, cx);
            }
            Command::Run => self.run(cx),
            Command::Stop => self.tabs.active_mut().playground.stop(),
            Command::Find => return finder::open(self, window, cx),
            Command::Settings => return settings::open(self, window, cx),
            Command::MoveResults => {
                return self.change_settings(window, cx, |settings| {
                    settings.dock = match settings.dock {
                        Dock::Below => Dock::Right,
                        Dock::Right => Dock::Below,
                    };
                });
            }
            Command::SwitchPane => {
                if self.results_focus.is_focused(window) {
                    self.focus_editor(window, cx);
                } else {
                    self.results_focus.focus(window, cx);
                }
                return cx.notify();
            }
            Command::LargerText => {
                return self.change_settings(window, cx, |settings| settings.change_font_size(1.0));
            }
            Command::SmallerText => {
                return self
                    .change_settings(window, cx, |settings| settings.change_font_size(-1.0));
            }
            Command::ResetText => {
                return self.change_settings(window, cx, Settings::reset_font_size);
            }
            Command::Edit(edit) => {
                self.edit(edit, window, cx);
                return;
            }
        }
        self.show_active(window, cx);
    }

    /// Returns `false` when the editor should handle the key itself.
    fn edit(&mut self, edit: Edit, window: &mut Window, cx: &mut Context<Self>) -> bool {
        self.editor().clone().update(cx, |state, cx| {
            state.focus_handle(cx).is_focused(window) && editor::edit(state, edit, window, cx)
        })
    }

    /// Typing an opening bracket or a quote over a selection puts it around the selection.
    fn wrap_selection(
        &mut self,
        event: &KeyDownEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let keystroke = &event.keystroke;
        if keystroke.modifiers.control || keystroke.modifiers.platform {
            return;
        }
        let typed = keystroke.key_char.as_deref().unwrap_or_default();
        let mut typed = typed.chars();
        if let (Some(typed), None) = (typed.next(), typed.next())
            && self.edit(Edit::Wrap(typed), window, cx)
        {
            cx.stop_propagation();
        }
    }

    pub(super) fn select(&mut self, id: TabId, window: &mut Window, cx: &mut Context<Self>) {
        self.tabs.select_id(id);
        self.show_active(window, cx);
    }

    pub(super) fn set_language(
        &mut self,
        language: rust_runjs::compile::Language,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let tab = self.tabs.active_mut();
        tab.document.language = language;
        tab.playground.changed();
        self.editor()
            .update(cx, |state, cx| editor::set_language(state, language, cx));
        self.show_active(window, cx);
    }

    /// `line` is 1-based.
    pub(super) fn go_to_line(&mut self, line: u32, window: &mut Window, cx: &mut Context<Self>) {
        self.editor()
            .update(cx, |state, cx| editor::go_to_line(state, line, window, cx));
        cx.notify();
    }

    fn run(&mut self, cx: &mut Context<Self>) {
        let options = self
            .settings
            .run_options(self.tabs.active().document.language);
        let Tab {
            document,
            playground,
            ..
        } = self.tabs.active_mut();
        let wake = std::sync::Mutex::new(self.wake.clone());
        playground.start(&document.text, options, move || {
            // Fails when a message is waiting already, and that one will do.
            _ = wake.lock().map(|mut wake| wake.try_send(()));
        });
        cx.spawn(async move |app, cx| {
            cx.background_executor().timer(SHORT_RUN).await;
            _ = app.update(cx, |app, cx| {
                if app.tabs.active().playground.is_running() {
                    cx.notify();
                }
            });
        })
        .detach();
        cx.notify();
    }

    fn run_when_due(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.auto_run = None;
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
            Some(Duration::ZERO) => self.run(cx),
            Some(left) => {
                self.auto_run = Some(cx.spawn_in(window, async move |app, cx| {
                    cx.background_executor().timer(left).await;
                    _ = app.update_in(cx, Self::run_when_due);
                }));
            }
        }
    }

    fn poll_when_woken(
        mut woken: mpsc::Receiver<()>,
        window: &Window,
        cx: &Context<Self>,
    ) -> Task<()> {
        cx.spawn_in(window, async move |app, cx| {
            while woken.next().await.is_some() {
                let polled = app.update(cx, |app, cx| {
                    for tab in app.tabs.iter_mut() {
                        tab.playground.poll();
                    }
                    cx.notify();
                });
                if polled.is_err() {
                    break;
                }
            }
        })
    }

    pub(super) fn close(&mut self, id: TabId, window: &mut Window, cx: &mut Context<Self>) {
        let Some(tab) = self.tabs.get_mut(id) else {
            return;
        };
        if tab.document.loses_text_when_closed() {
            self.select(id, window, cx);
            dialogs::confirm_close(self.tabs.active(), window, cx);
        } else {
            self.tabs.close(id);
            self.show_active(window, cx);
        }
    }

    pub(super) fn answer_close(
        &mut self,
        id: TabId,
        answer: CloseAnswer,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        match answer {
            CloseAnswer::Save => self.save(id, true, window, cx),
            CloseAnswer::Discard => {
                self.tabs.close(id);
                self.show_active(window, cx);
            }
            CloseAnswer::Cancel => {}
        }
    }

    fn save(&mut self, id: TabId, then_close: bool, window: &mut Window, cx: &mut Context<Self>) {
        let Some(tab) = self.tabs.get_mut(id) else {
            return;
        };
        match tab.document.save() {
            None => {
                let purpose = Purpose::SaveAs {
                    tab: id,
                    then_close,
                };
                return self.pick(purpose, window, cx);
            }
            Some(Ok(())) => {
                self.problem = None;
                if then_close {
                    self.tabs.close(id);
                }
            }
            Some(Err(error)) => {
                let name = tab.document.title();
                self.problem = Some(failure("save", name.as_ref(), &error));
            }
        }
        self.show_active(window, cx);
    }

    /// Asks the user for files with the dialog of the system. The window stays alive behind it.
    fn pick(&mut self, purpose: Purpose, window: &mut Window, cx: &mut Context<Self>) {
        if self.picking {
            return;
        }
        let picked = match purpose {
            Purpose::Open => dialogs::pick_files(window),
            Purpose::SaveAs { tab, .. } => match self.tabs.get_mut(tab) {
                Some(tab) => dialogs::pick_where_to_save(&tab.document, window),
                None => return,
            },
        };
        self.picking = true;
        cx.spawn_in(window, async move |app, cx| {
            let paths = picked.await.unwrap_or_default();
            _ = app.update_in(cx, |app, window, cx| {
                app.picking = false;
                app.picked(purpose, paths, window, cx);
            });
        })
        .detach();
    }

    /// Without `paths` when the user cancelled.
    fn picked(
        &mut self,
        purpose: Purpose,
        paths: Vec<PathBuf>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if paths.is_empty() {
            return;
        }
        self.problem = None;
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
                    if let Err(error) = tab.document.save_as(path.clone()) {
                        self.problem = Some(failure("save", &path, &error));
                    }
                }
                let language = tab.document.language;
                self.tabs.arrange();
                if self.problem.is_some() {
                    // It stays open, whatever was asked.
                } else if then_close {
                    self.tabs.close(id);
                } else if let Some(editor) = self.editors.get(&id) {
                    // The name of the file decides the language.
                    let set = |state: &mut EditorState, cx: &mut Context<EditorState>| {
                        editor::set_language(state, language, cx);
                    };
                    editor.state.update(cx, set);
                }
            }
        }
        self.show_active(window, cx);
    }

    fn report_unreadable(&mut self, failed: Vec<(PathBuf, std::io::Error)>) {
        if !failed.is_empty() {
            let reasons = failed
                .iter()
                .map(|(path, error)| failure("open", path, error));
            self.problem = Some(reasons.collect::<Vec<_>>().join("\n"));
        }
    }

    pub(super) fn change_settings(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
        change: impl FnOnce(&mut Settings),
    ) {
        let before = self.settings.clone();
        change(&mut self.settings);
        if self.settings != before {
            self.tabs.active_mut().playground.changed();
            self.apply_look(window, cx);
            self.run_when_due(window, cx);
            self.changed(window, cx);
        }
    }

    fn apply_look(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.theme = Rc::new(self.library.current(&self.settings, is_dark(window)));
        look::install(&self.theme, &self.settings, cx);
        cx.notify();
    }

    pub(super) fn themes_folder(&self) -> Option<PathBuf> {
        themes_folder(&self.storage)
    }

    /// Writes the current theme to a file for the user to edit, and uses that one from now on.
    pub(super) fn copy_theme(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(folder) = self.themes_folder() else {
            return;
        };
        match self.library.copy(&self.theme, &folder) {
            Ok((name, path)) => {
                let dark = self.theme.dark;
                self.library = Library::load(Some(&folder));
                self.watch_themes();
                self.change_settings(window, cx, |settings| {
                    if dark {
                        settings.dark_theme = name;
                        settings.dark_syntax.clear();
                    } else {
                        settings.light_theme = name;
                    }
                });
                cx.reveal_path(&path);
            }
            Err(error) => {
                self.problem = Some(failure("write to", &folder, &error));
                cx.notify();
            }
        }
    }

    /// Does nothing when there is no folder yet, or when it is watched already.
    fn watch_themes(&mut self) {
        let folder = self.themes_folder().filter(|folder| folder.is_dir());
        let Some(folder) = folder.filter(|_| self.theme_watcher.is_none()) else {
            return;
        };
        let mut changed = self.theme_changed.clone();
        let watcher = notify::recommended_watcher(move |event: notify::Result<notify::Event>| {
            // Reading the files is an event too, and that is what follows a change.
            if event.is_ok_and(|event| !event.kind.is_access()) {
                _ = changed.try_send(());
            }
        });
        let watched = watcher.and_then(|mut watcher| {
            watcher.watch(&folder, notify::RecursiveMode::NonRecursive)?;
            Ok(watcher)
        });
        match watched {
            Ok(watcher) => self.theme_watcher = Some(watcher),
            Err(error) => eprintln!("Could not watch {}: {error}", folder.display()),
        }
    }

    fn reload_themes_when_changed(
        mut changes: mpsc::Receiver<()>,
        window: &Window,
        cx: &Context<Self>,
    ) -> Task<()> {
        cx.spawn_in(window, async move |app, cx| {
            while changes.next().await.is_some() {
                cx.background_executor().timer(THEME_FILE_PAUSE).await;
                let reloaded = app.update_in(cx, |app, window, cx| {
                    app.library = Library::load(app.themes_folder().as_deref());
                    app.apply_look(window, cx);
                });
                if reloaded.is_err() {
                    break;
                }
            }
        })
    }

    fn axis(&self) -> Axis {
        match self.settings.dock {
            Dock::Below => Axis::Vertical,
            Dock::Right => Axis::Horizontal,
        }
    }

    /// Share of the space that the editor gets.
    pub(super) fn split(&mut self) -> &mut f32 {
        match self.settings.dock {
            Dock::Below => &mut self.split_below,
            Dock::Right => &mut self.split,
        }
    }

    fn resize_panes(&mut self, share: f32, window: &mut Window, cx: &mut Context<Self>) {
        *self.split() = share.clamp(SMALLEST_PANE, 1.0 - SMALLEST_PANE);
        self.changed(window, cx);
    }

    fn panes(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement + use<> {
        let axis = self.axis();
        let share = *self.split();
        let vertical = axis == Axis::Vertical;
        let drag = move |app: &mut Self,
                         event: &DragMoveEvent<Splitter>,
                         window: &mut Window,
                         cx: &mut Context<Self>| {
            let at = event.event.position - event.bounds.origin;
            let size = event.bounds.size;
            app.resize_panes(at.along(axis) / size.along(axis), window, cx);
        };
        let code = div()
            .min_w_0()
            .min_h_0()
            .flex_basis(gpui_kit::relative(share))
            .capture_key_down(cx.listener(Self::wrap_selection))
            .on_prepaint({
                let top = self.panes_top.clone();
                move |bounds, _, _| top.set(bounds.top())
            })
            .child(self.code(cx));
        div()
            .id("panes")
            .flex_1()
            .min_h_0()
            .flex()
            .when(vertical, |panes| panes.flex_col())
            .on_drag_move(cx.listener(drag))
            .child(code)
            .child(self.splitter(cx))
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .min_h_0()
                    .child(self.dock(window, cx)),
            )
    }

    fn code(&self, _: &mut Context<Self>) -> impl IntoElement + use<> {
        gpui_kit::component::input::Editor::new(self.editor())
            .h(gpui_kit::relative(1.0))
            .bordered(false)
            .font(look::code_font(&self.settings))
            .text_size(px(self.settings.font_size))
            .line_height(px(self.settings.line_height()))
            .aria_label("Code")
    }

    fn splitter(&mut self, cx: &mut Context<Self>) -> impl IntoElement + use<> {
        let palette = &self.theme.palette;
        let (edge, link) = (palette.edge, palette.link);
        let vertical = self.axis() == Axis::Vertical;
        let share = *self.split();
        let keys = move |app: &mut Self,
                         event: &KeyDownEvent,
                         window: &mut Window,
                         cx: &mut Context<Self>| {
            let step = match (event.keystroke.key.as_str(), vertical) {
                ("up", true) | ("left", false) => -0.02,
                ("down", true) | ("right", false) => 0.02,
                _ => return,
            };
            let share = *app.split() + step;
            app.resize_panes(share, window, cx);
        };
        let line = div()
            .map(|line| match vertical {
                true => line.w_full().h(px(1.0)),
                false => line.h_full().w(px(1.0)),
            })
            .bg(edge)
            .group_hover("splitter", |line| line.bg(link));
        div()
            .id("splitter")
            .group("splitter")
            .role(Role::Splitter)
            .aria_label("Size of the results")
            .aria_numeric_value(f64::from(share * 100.0).round())
            .tab_index(0)
            .flex_none()
            .map(|handle| match vertical {
                true => handle.w_full().h(px(SPLITTER)).cursor_row_resize(),
                false => handle.h_full().w(px(SPLITTER)).cursor_col_resize(),
            })
            .focus_visible(move |handle| handle.bg(link))
            .on_drag(Splitter, |_, _, _, cx| cx.new(|_| gpui_kit::Empty))
            .on_key_down(cx.listener(keys))
            .on_click(
                cx.listener(|app, event: &gpui_kit::ClickEvent, window, cx| {
                    if event.click_count() == 2 {
                        let Session {
                            split, split_below, ..
                        } = Session::default();
                        let share = match app.settings.dock {
                            Dock::Below => split_below,
                            Dock::Right => split,
                        };
                        app.resize_panes(share, window, cx);
                    }
                }),
            )
            .child(line)
    }

    fn problem(&self, cx: &mut Context<Self>) -> Option<impl IntoElement + use<>> {
        use gpui_kit::component::Sizable as _;
        use gpui_kit::component::button::Button;
        let problem = self.problem.clone()?;
        let dismiss = cx.listener(|app, _: &gpui_kit::ClickEvent, _, cx| {
            app.problem = None;
            cx.notify();
        });
        let button = Button::new("dismiss").small().label("Dismiss");
        let strip = widgets::notice(problem, &self.theme.palette);
        Some(strip.child(button.outline().on_click(dismiss)))
    }
}

impl Render for App {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let theme = self.theme.clone();
        let palette = &theme.palette;
        let radii = window_corner_radii(window, cx);
        let cut_short = status::cut_short(&self.tabs.active().playground.state);
        let main = div()
            .flex_1()
            .min_w_0()
            .h_full()
            .flex()
            .flex_col()
            .bg(palette.sheet)
            .rounded_tr(radii.top_right)
            .rounded_br(radii.bottom_right)
            .child(self.header(window, cx))
            .children(self.problem(cx))
            .children(cut_short.map(|text| widgets::notice(text, palette)))
            .child(self.panes(window, cx));
        div()
            .id("app")
            .key_context("App")
            .on_action(cx.listener(Self::on_command))
            .size_full()
            .flex()
            .bg(palette.ground)
            .rounded_tl(radii.top_left)
            .rounded_tr(radii.top_right)
            .rounded_bl(radii.bottom_left)
            .rounded_br(radii.bottom_right)
            .font_family(look::TEXT_FONT)
            .text_size(look::TEXT_SIZE)
            .text_color(palette.ink)
            .child(self.sidebar(cx))
            .child(main)
    }
}

fn is_dark(window: &Window) -> bool {
    matches!(
        window.appearance(),
        WindowAppearance::Dark | WindowAppearance::VibrantDark
    )
}

fn themes_folder(storage: &Storage) -> Option<PathBuf> {
    Some(storage.folder()?.join("themes"))
}

fn failure(what: &str, path: &Path, error: &std::io::Error) -> String {
    format!("Could not {what} {}: {error}", path.display())
}
