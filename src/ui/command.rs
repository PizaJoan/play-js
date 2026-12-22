//! Everything the user can ask for, and the keys that ask for it.

use gpui_kit::{Action, App, KeyBinding};

use super::editing::Edit;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Command {
    NewTab,
    CloseTab,
    NextTab,
    PreviousTab,
    /// 0-based.
    SelectTab(usize),
    Open,
    Save,
    SaveAs,
    Run,
    Stop,
    Find,
    Settings,
    MoveResults,
    SwitchPane,
    LargerText,
    SmallerText,
    ResetText,
    /// Only while the editor has the focus.
    Edit(Edit),
}

/// How a command travels from a key to the window.
#[derive(Debug, Clone, PartialEq, Eq, Action)]
#[action(namespace = rust_runjs, no_json)]
pub struct Do(pub Command);

/// What the user sees, and the keys in the words of the toolkit. There can be several, because
/// some keyboards need Shift for a character and others do not.
type Shortcut = (Command, &'static str, &'static [&'static str]);

const SHORTCUTS: &[Shortcut] = &[
    (Command::Find, "Ctrl+K", &["ctrl-k"]),
    (Command::Run, "Ctrl+R", &["ctrl-r"]),
    (Command::Stop, "Ctrl+Shift+R", &["ctrl-shift-r"]),
    (Command::NewTab, "Ctrl+T", &["ctrl-t"]),
    (Command::CloseTab, "Ctrl+W", &["ctrl-w"]),
    (Command::NextTab, "Ctrl+Tab", &["ctrl-tab"]),
    (Command::PreviousTab, "Ctrl+Shift+Tab", &["ctrl-shift-tab"]),
    (Command::SelectTab(0), "Ctrl+1", &["ctrl-1"]),
    (Command::SelectTab(1), "Ctrl+2", &["ctrl-2"]),
    (Command::SelectTab(2), "Ctrl+3", &["ctrl-3"]),
    (Command::SelectTab(3), "Ctrl+4", &["ctrl-4"]),
    (Command::SelectTab(4), "Ctrl+5", &["ctrl-5"]),
    (Command::SelectTab(5), "Ctrl+6", &["ctrl-6"]),
    (Command::SelectTab(6), "Ctrl+7", &["ctrl-7"]),
    (Command::SelectTab(7), "Ctrl+8", &["ctrl-8"]),
    (Command::SelectTab(8), "Ctrl+9", &["ctrl-9"]),
    (Command::Open, "Ctrl+O", &["ctrl-o"]),
    (Command::Save, "Ctrl+S", &["ctrl-s"]),
    (Command::SaveAs, "Ctrl+Shift+S", &["ctrl-shift-s"]),
    (
        Command::Edit(Edit::ToggleComment),
        "Ctrl+/",
        &["ctrl-/", "ctrl-shift-/"],
    ),
    (
        Command::Edit(Edit::DeleteLine),
        "Ctrl+Shift+K",
        &["ctrl-shift-k"],
    ),
    (
        Command::Edit(Edit::DuplicateLine),
        "Ctrl+Shift+D",
        &["ctrl-shift-d"],
    ),
    (Command::MoveResults, "Ctrl+J", &["ctrl-j"]),
    (Command::SwitchPane, "F6", &["f6"]),
    (
        Command::LargerText,
        "Ctrl+=",
        &["ctrl-=", "ctrl-shift-=", "ctrl-+", "ctrl-shift-+"],
    ),
    (Command::SmallerText, "Ctrl+-", &["ctrl--"]),
    (Command::ResetText, "Ctrl+0", &["ctrl-0"]),
    (Command::Settings, "Ctrl+,", &["ctrl-,"]),
];

/// The ones that have a name of their own, in the order in which they are listed.
pub const NAMED: &[(&str, Command)] = &[
    ("Run", Command::Run),
    ("Stop", Command::Stop),
    ("New scratch", Command::NewTab),
    ("Open files", Command::Open),
    ("Save", Command::Save),
    ("Save as", Command::SaveAs),
    ("Close", Command::CloseTab),
    ("Next in the sidebar", Command::NextTab),
    ("Previous in the sidebar", Command::PreviousTab),
    ("Switch between code and results", Command::SwitchPane),
    ("Move results to the other side", Command::MoveResults),
    ("Toggle comment", Command::Edit(Edit::ToggleComment)),
    ("Delete line", Command::Edit(Edit::DeleteLine)),
    ("Duplicate line", Command::Edit(Edit::DuplicateLine)),
    ("Larger text", Command::LargerText),
    ("Smaller text", Command::SmallerText),
    ("Reset text size", Command::ResetText),
    ("Settings", Command::Settings),
];

/// Without a context these win over what the editor does with the same keys.
pub fn bind_keys(cx: &mut App) {
    let bindings = SHORTCUTS.iter().flat_map(|(command, _, keys)| {
        let keys = keys.iter();
        keys.map(|key| KeyBinding::new(key, Do(*command), None))
    });
    cx.bind_keys(bindings);
}

impl Command {
    pub fn shortcut(self) -> &'static str {
        let entry = SHORTCUTS.iter().find(|(command, ..)| *command == self);
        entry.expect("every command has a shortcut").1
    }
}

#[cfg(test)]
mod tests {
    use std::collections::HashSet;

    use gpui_kit::Keystroke;

    use super::*;

    #[test]
    fn every_key_exists_and_does_one_thing() {
        let mut seen = HashSet::new();
        for key in SHORTCUTS.iter().flat_map(|(.., keys)| *keys) {
            let keystroke = Keystroke::parse(key).unwrap();
            assert!(!keystroke.modifiers.alt, "{key} would take Alt Gr");
            assert!(seen.insert(keystroke), "{key} is there twice");
        }
    }

    #[test]
    fn what_the_user_reads_is_what_the_key_does() {
        for (command, shown, keys) in SHORTCUTS {
            assert_eq!(
                shown.to_lowercase().replace('+', "-"),
                keys[0],
                "{command:?}"
            );
        }
    }

    #[test]
    fn every_named_command_has_a_shortcut() {
        for (_, command) in NAMED {
            assert!(!command.shortcut().is_empty());
        }
        assert_eq!(Command::SaveAs.shortcut(), "Ctrl+Shift+S");
    }
}
