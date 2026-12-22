//! The code editor: the one of the toolkit, plus the lexer in `highlight` and the edits in
//! `editing`.

use std::cell::Cell;
use std::ops::Range;
use std::rc::Rc;

use gpui_kit::base::input::language_config::LanguageConfig;
use gpui_kit::base::input::{
    AutoClosingPair, HighlightStyleResolver, InputEdit, InputHighlighter, LanguageProvider,
    LineDecoration, LineDecorationProvider, Redo, SyntaxContext, SyntaxContextProvider,
    set_language_provider,
};
use gpui_kit::component::ActiveTheme as _;
use gpui_kit::component::input::{EditorState, Position, Rope};
use gpui_kit::{App, Context, HighlightStyle, KeyBinding, SharedString, Window};
use rust_runjs::compile::Language;

use super::document::Document;
use super::editing::{self, Edit, Selection};
use super::highlight::{self, Token};

/// The source line that is highlighted because the pointer is on its result, 1-based.
pub type LinkedLine = Rc<Cell<Option<u32>>>;

pub fn init(cx: &mut App) {
    set_language_provider(Rc::new(Languages::new()), cx);
    // The toolkit only has Ctrl+Y.
    cx.bind_keys([KeyBinding::new("ctrl-shift-z", Redo, Some("Input"))]);
}

pub fn new(
    document: &Document,
    linked: &LinkedLine,
    window: &mut Window,
    cx: &mut Context<EditorState>,
) -> EditorState {
    let mut state = EditorState::new(window, cx)
        .language(language_id(document.language))
        .line_number(true)
        .folding(false)
        .indent_guides(false)
        .default_value(&document.text);
    let factory = |language: &str| -> Option<Box<dyn InputHighlighter>> {
        Some(Box::new(Highlighter {
            language: language_of(language),
            runs: Vec::new(),
        }))
    };
    state.set_highlighter_factory(Rc::new(factory), cx);
    let linked = Rc::new(LinkedLineDecoration(linked.clone()));
    // It stays for as long as the editor does.
    _ = state.create_line_decorations_collection(linked, cx);
    state
}

pub fn set_language(state: &mut EditorState, language: Language, cx: &mut Context<EditorState>) {
    state.set_highlighter(language_id(language), cx);
}

/// Returns `false` when there was nothing to do.
pub fn edit(
    state: &mut EditorState,
    edit: Edit,
    window: &mut Window,
    cx: &mut Context<EditorState>,
) -> bool {
    let range = state.selected_range();
    let selection = if state.is_selection_reversed() {
        Selection {
            anchor: range.end,
            head: range.start,
        }
    } else {
        Selection {
            anchor: range.start,
            head: range.end,
        }
    };
    let text = state.value();
    let Some(edited) = editing::apply(edit, &text, selection) else {
        return false;
    };
    let (range, with) = editing::difference(&text, &edited.text);
    // One step to undo, and the view stays where it is.
    state.begin_undo_group();
    state.set_selected_range(range, cx);
    state.replace(with.to_owned(), window, cx);
    let Selection { anchor, head } = edited.selection;
    state.set_selected_range_with_direction(edited.selection.range(), head < anchor, cx);
    state.end_undo_group();
    true
}

/// `line` is 1-based.
pub fn go_to_line(
    state: &mut EditorState,
    line: u32,
    window: &mut Window,
    cx: &mut Context<EditorState>,
) {
    state.set_cursor_position(Position::new(line.saturating_sub(1), 0), window, cx);
    state.focus(window, cx);
}

fn language_id(language: Language) -> &'static str {
    match language {
        Language::JavaScript => "javascript",
        Language::TypeScript => "typescript",
    }
}

fn language_of(id: &str) -> Language {
    match id {
        "typescript" => Language::TypeScript,
        _ => Language::JavaScript,
    }
}

struct Highlighter {
    language: Language,
    /// One after the other, over the whole text.
    runs: Vec<(Range<usize>, Token)>,
}

impl Highlighter {
    fn highlight(&mut self, text: &str) {
        let mut at = 0;
        let run = |(piece, token): (&str, Token)| {
            let start = at;
            at += piece.len();
            (start..at, token)
        };
        self.runs = highlight::lex(text, self.language)
            .into_iter()
            .map(run)
            .collect();
    }

    /// The runs in `range`, cut to it.
    fn runs_in(&self, range: &Range<usize>) -> Vec<(Range<usize>, Token)> {
        let first = self.runs.partition_point(|(run, _)| run.end <= range.start);
        let runs = self.runs[first..].iter();
        runs.take_while(|(run, _)| run.start < range.end)
            .map(|(run, token)| (run.start.max(range.start)..run.end.min(range.end), *token))
            .collect()
    }
}

impl InputHighlighter for Highlighter {
    fn language(&self) -> SharedString {
        language_id(self.language).into()
    }

    fn update(
        &mut self,
        _: Option<InputEdit>,
        text: &Rope,
        _: bool,
        _: &mut Window,
        _: &mut Context<EditorState>,
    ) {
        self.highlight(&text.to_string());
    }

    fn styles(
        &self,
        range: &Range<usize>,
        resolver: &dyn HighlightStyleResolver,
    ) -> Vec<(Range<usize>, HighlightStyle)> {
        let style = |token| name(token).and_then(|name| resolver.style(name));
        let mut styles: Vec<_> = self
            .runs_in(range)
            .into_iter()
            .map(|(run, token)| (run, style(token).unwrap_or_default()))
            .collect();
        // The text can be ahead of the last update.
        let end = styles.last().map_or(range.start, |(run, _)| run.end);
        if end < range.end {
            styles.push((end..range.end, HighlightStyle::default()));
        }
        styles
    }

    fn fold_ranges(&self, _: &Rope) -> Vec<gpui_kit::base::input::FoldRange> {
        Vec::new()
    }
}

/// The name that `look` gives the colour of a token.
pub fn name(token: Token) -> Option<&'static str> {
    Some(match token {
        Token::Plain => return None,
        Token::Comment => "comment",
        Token::String => "string",
        Token::Number => "number",
        Token::Regex => "string.regex",
        Token::Keyword => "keyword",
        Token::Constant => "constant",
        Token::Function => "function",
        Token::Property => "property",
    })
}

struct LinkedLineDecoration(LinkedLine);

impl LineDecorationProvider for LinkedLineDecoration {
    fn line_decorations(&self, rows: Range<usize>, cx: &App) -> Vec<LineDecoration> {
        let row = self.0.get().map(|line| line as usize - 1);
        let decorate = |row| LineDecoration::new(row).with_background(cx.theme().selection);
        let shown = row.filter(|row| rows.contains(row));
        shown.map(decorate).into_iter().collect()
    }
}

/// What the editor knows about both languages: which characters come in pairs, and where not to
/// close them.
struct Languages(Rc<LanguageConfig>);

impl Languages {
    fn new() -> Self {
        let in_code = |open: &'static str, close: &'static str| {
            AutoClosingPair::new(open, close)
                .not_in([SyntaxContext::String, SyntaxContext::Comment])
        };
        Self(Rc::new(LanguageConfig::default().auto_closing_pairs([
            // A value in a template, so in the middle of a string.
            AutoClosingPair::new("${", "}"),
            in_code("(", ")"),
            in_code("[", "]"),
            in_code("{", "}"),
            in_code("\"", "\""),
            in_code("'", "'"),
            in_code("`", "`"),
        ])))
    }
}

impl LanguageProvider for Languages {
    fn config(&self, _: &str) -> Rc<LanguageConfig> {
        self.0.clone()
    }

    fn syntax_context_provider(&self, _: &str) -> Option<Rc<dyn SyntaxContextProvider>> {
        Some(Rc::new(Literals))
    }
}

struct Literals;

impl SyntaxContextProvider for Literals {
    fn context_at(&self, text: &Rope, offset: usize) -> SyntaxContext {
        if highlight::ends_inside_literal(&text.slice(..offset).to_string()) {
            SyntaxContext::String
        } else {
            SyntaxContext::Code
        }
    }
}
