//! Everything the user can ask for, and the keys that ask for it.

use eframe::egui::{Key, Modifiers};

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
    Settings,
    LargerText,
    SmallerText,
    ResetText,
    /// Handled by the editor, and only while it has the focus.
    Edit(Edit),
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Shift {
    No,
    Yes,
    /// For keys that need Shift on some keyboards and not on others.
    Either,
}

/// All of them with Ctrl. The first entry of a command is the one shown to the user.
const SHORTCUTS: &[(Command, Shift, Key)] = &[
    (Command::Run, Shift::No, Key::R),
    (Command::Stop, Shift::Yes, Key::R),
    (Command::NewTab, Shift::No, Key::T),
    (Command::CloseTab, Shift::No, Key::W),
    (Command::NextTab, Shift::No, Key::Tab),
    (Command::PreviousTab, Shift::Yes, Key::Tab),
    (Command::SelectTab(0), Shift::No, Key::Num1),
    (Command::SelectTab(1), Shift::No, Key::Num2),
    (Command::SelectTab(2), Shift::No, Key::Num3),
    (Command::SelectTab(3), Shift::No, Key::Num4),
    (Command::SelectTab(4), Shift::No, Key::Num5),
    (Command::SelectTab(5), Shift::No, Key::Num6),
    (Command::SelectTab(6), Shift::No, Key::Num7),
    (Command::SelectTab(7), Shift::No, Key::Num8),
    (Command::SelectTab(8), Shift::No, Key::Num9),
    (Command::Open, Shift::No, Key::O),
    (Command::Save, Shift::No, Key::S),
    (Command::SaveAs, Shift::Yes, Key::S),
    (
        Command::Edit(Edit::ToggleComment),
        Shift::Either,
        Key::Slash,
    ),
    (Command::Edit(Edit::DeleteLine), Shift::Yes, Key::K),
    (Command::Edit(Edit::DuplicateLine), Shift::Yes, Key::D),
    (Command::LargerText, Shift::Either, Key::Equals),
    (Command::LargerText, Shift::Either, Key::Plus),
    (Command::SmallerText, Shift::No, Key::Minus),
    (Command::ResetText, Shift::No, Key::Num0),
    (Command::Settings, Shift::No, Key::Comma),
];

pub fn for_key(key: Key, modifiers: Modifiers) -> Option<Command> {
    if !modifiers.command || modifiers.alt {
        return None;
    }
    let matches = |shift| match shift {
        Shift::No => !modifiers.shift,
        Shift::Yes => modifiers.shift,
        Shift::Either => true,
    };
    let found = SHORTCUTS
        .iter()
        .find(|(_, shift, with)| *with == key && matches(*shift));
    found.map(|(command, ..)| *command)
}

impl Command {
    pub fn shortcut(self) -> String {
        let entry = SHORTCUTS.iter().find(|(command, ..)| *command == self);
        let (_, shift, key) = entry.expect("every command has a shortcut");
        let shift = if *shift == Shift::Yes { "Shift+" } else { "" };
        format!("Ctrl+{shift}{}", key.symbol_or_name())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const CTRL: Modifiers = Modifiers::COMMAND;
    const CTRL_SHIFT: Modifiers = Modifiers::COMMAND.plus(Modifiers::SHIFT);

    #[test]
    fn shift_tells_commands_apart() {
        assert_eq!(for_key(Key::S, CTRL), Some(Command::Save));
        assert_eq!(for_key(Key::S, CTRL_SHIFT), Some(Command::SaveAs));
        assert_eq!(for_key(Key::T, CTRL_SHIFT), None);
        assert_eq!(for_key(Key::S, Modifiers::NONE), None);
    }

    #[test]
    fn symbols_work_where_they_need_shift() {
        let comment = Some(Command::Edit(Edit::ToggleComment));
        assert_eq!(for_key(Key::Slash, CTRL), comment);
        assert_eq!(for_key(Key::Slash, CTRL_SHIFT), comment);
        assert_eq!(for_key(Key::Plus, CTRL_SHIFT), Some(Command::LargerText));
    }

    #[test]
    fn alt_gr_is_not_ctrl() {
        let alt_gr = Modifiers::COMMAND.plus(Modifiers::ALT);
        assert_eq!(for_key(Key::Num0, alt_gr), None);
    }

    #[test]
    fn no_two_commands_share_keys() {
        for (command, shift, key) in SHORTCUTS {
            let modifiers = if *shift == Shift::Yes {
                CTRL_SHIFT
            } else {
                CTRL
            };
            assert_eq!(for_key(*key, modifiers), Some(*command));
        }
    }

    #[test]
    fn shortcuts_read_like_the_keys() {
        assert_eq!(Command::SaveAs.shortcut(), "Ctrl+Shift+S");
        assert_eq!(Command::LargerText.shortcut(), "Ctrl+=");
    }
}
