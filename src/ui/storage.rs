//! The state file. It is a RON map from names to more RON, and the session is one of its entries.

use std::collections::BTreeMap;
use std::ffi::OsString;
use std::path::{Path, PathBuf};
use std::{env, fs, io};

use super::session::Session;

const KEY: &str = "app";

pub struct Storage {
    /// `None` when there is no place for it, and then nothing is kept.
    path: Option<PathBuf>,
}

impl Storage {
    pub fn new() -> Self {
        let path = match env::var_os("RUST_RUNJS_STATE") {
            Some(path) => Some(path.into()),
            None => folder(|name| env::var_os(name)).map(|folder| folder.join("app.ron")),
        };
        Self { path }
    }

    /// The folder of the state file, which also holds the user's themes.
    pub fn folder(&self) -> Option<&Path> {
        self.path.as_deref()?.parent()
    }

    /// `None` on the first launch. A file that cannot be read is set aside, not written over.
    pub fn load(&self) -> Option<Session> {
        let path = self.path.as_deref()?;
        let contents = fs::read_to_string(path).ok()?;
        let session = parse(&contents);
        if session.is_none() {
            _ = fs::copy(path, path.with_extension("ron.unreadable"));
        }
        session
    }

    pub fn save(&self, session: &Session) -> io::Result<()> {
        let Some(path) = &self.path else {
            return Ok(());
        };
        let others = fs::read_to_string(path).unwrap_or_default();
        let contents = write(session, &others).map_err(io::Error::other)?;
        if let Some(folder) = path.parent() {
            fs::create_dir_all(folder)?;
        }
        // Readers see the old file or the new one, never half of it.
        let unfinished = path.with_extension("ron.new");
        fs::write(&unfinished, contents)?;
        fs::rename(&unfinished, path)
    }
}

type Entries = BTreeMap<String, String>;

fn parse(contents: &str) -> Option<Session> {
    let entries: Entries = ron::from_str(contents).ok()?;
    ron::from_str(entries.get(KEY)?).ok()
}

/// Keeps the entries of the current `contents` that are not ours.
fn write(session: &Session, contents: &str) -> Result<String, ron::Error> {
    let mut entries: Entries = ron::from_str(contents).unwrap_or_default();
    entries.insert(KEY.to_owned(), ron::to_string(session)?);
    ron::ser::to_string_pretty(&entries, ron::ser::PrettyConfig::default())
}

fn folder(var: impl Fn(&str) -> Option<OsString>) -> Option<PathBuf> {
    let var = |name| {
        var(name)
            .map(PathBuf::from)
            .filter(|path| path.is_absolute())
    };
    if cfg!(windows) {
        Some(var("APPDATA")?.join("rust-runjs").join("data"))
    } else {
        let data = var("XDG_DATA_HOME").or_else(|| Some(var("HOME")?.join(".local/share")));
        Some(data?.join("rust-runjs"))
    }
}

#[cfg(test)]
mod tests {
    use rust_runjs::compile::Language;

    use super::super::session::{Mode, SavedOrigin, SavedTab, Settings};
    use super::*;

    /// As version 0.1 wrote it.
    const OLD: &str = r#"{
    "app": "(tabs:[(text:\"1 + 1;\\n\\\"a\\\"\",language:TypeScript,origin:Scratch(2))],active:0,split:0.4,settings:(auto_run:false,auto_log:true,show_undefined:false,align_results:true,time_limit_seconds:9,font_size:16.0,theme:Dark))",
    "window": "(inner_size_points:Some((1100.0,700.0)))",
}"#;

    #[test]
    fn a_state_file_from_before_the_themes_still_loads() {
        let session = parse(OLD).unwrap();
        let tab = SavedTab {
            text: "1 + 1;\n\"a\"".to_owned(),
            language: Language::TypeScript,
            origin: SavedOrigin::Scratch(2),
        };
        assert_eq!(session.tabs, [tab]);
        assert_eq!(session.split, 0.4);
        let settings = Settings {
            auto_run: false,
            time_limit_seconds: 9,
            font_size: 16.0,
            theme: Mode::Dark,
            ..Settings::default()
        };
        assert_eq!(session.settings, settings);
    }

    #[test]
    fn what_is_written_can_be_read_back() {
        let mut session = parse(OLD).unwrap();
        session.settings.dark_syntax = "Rosé Pine".to_owned();
        let written = write(&session, OLD).unwrap();
        assert_eq!(parse(&written).as_ref(), Some(&session));
        assert!(written.contains("inner_size_points"));
        assert_eq!(parse(&write(&session, "nonsense").unwrap()), Some(session));
    }

    #[test]
    fn an_unreadable_file_is_set_aside() {
        let folder = env::temp_dir().join(format!("rust-runjs-{}-state", std::process::id()));
        let path = folder.join("app.ron");
        let storage = Storage {
            path: Some(path.clone()),
        };
        assert_eq!(storage.load(), None);
        storage.save(&Session::default()).unwrap();
        assert_eq!(storage.load(), Some(Session::default()));

        fs::write(&path, "{ \"app\": ").unwrap();
        assert_eq!(storage.load(), None);
        let copy = fs::read_to_string(path.with_extension("ron.unreadable"));
        assert_eq!(copy.unwrap(), "{ \"app\": ");
        fs::remove_dir_all(folder).unwrap();
    }

    #[test]
    #[cfg(not(windows))]
    fn the_file_is_where_it_always_was() {
        let at = |vars: &'static [(&str, &str)]| {
            folder(move |name| {
                let found = vars.iter().find(|(var, _)| *var == name);
                found.map(|(_, value)| value.into())
            })
        };
        let home = Some("/home/me/.local/share/rust-runjs".into());
        assert_eq!(at(&[("HOME", "/home/me")]), home);
        let data = Some("/data/rust-runjs".into());
        assert_eq!(
            at(&[("HOME", "/home/me"), ("XDG_DATA_HOME", "/data")]),
            data
        );
        assert_eq!(at(&[]), None);
    }
}
