//! The text of a tab and the file behind it, if any.

use std::fs;
use std::io;
use std::path::{Path, PathBuf};

use rust_runjs::compile::Language;

use super::session::{SavedOrigin, SavedTab};

pub const SAMPLE: &str = r#"// Values show up on the right as you type.
const langs = [
  { name: "JavaScript", born: 1995 },
  { name: "TypeScript", born: 2012 },
  { name: "Rust", born: 2015 },
];

langs.map((lang) => lang.name.length);
console.table(langs);
const last = langs.at(-1);
`${last.name}: ${last.born - langs[0].born} years younger`;
"#;

pub struct Document {
    pub text: String,
    pub language: Language,
    pub origin: Origin,
}

pub enum Origin {
    Scratch(u32),
    File(File),
}

pub struct File {
    pub path: PathBuf,
    /// What the file holds. `None` when it could not be read after a restart.
    contents: Option<String>,
    windows_line_endings: bool,
}

pub fn language_of(path: &Path) -> Option<Language> {
    match path.extension()?.to_str()?.to_ascii_lowercase().as_str() {
        "ts" | "mts" | "cts" => Some(Language::TypeScript),
        "js" | "mjs" | "cjs" => Some(Language::JavaScript),
        _ => None,
    }
}

impl File {
    fn read(path: PathBuf) -> io::Result<Self> {
        let contents = fs::read_to_string(&path)?;
        let windows_line_endings = contents.contains("\r\n");
        Ok(Self {
            path,
            contents: Some(contents.replace("\r\n", "\n")),
            windows_line_endings,
        })
    }

    fn write(&mut self, text: &str) -> io::Result<()> {
        if self.windows_line_endings {
            fs::write(&self.path, text.replace('\n', "\r\n"))?;
        } else {
            fs::write(&self.path, text)?;
        }
        self.contents = Some(text.to_owned());
        Ok(())
    }
}

impl Document {
    pub fn scratch(number: u32, text: &str) -> Self {
        Self {
            text: text.to_owned(),
            language: Language::default(),
            origin: Origin::Scratch(number),
        }
    }

    pub fn open(path: PathBuf) -> io::Result<Self> {
        let language = language_of(&path).unwrap_or_default();
        let file = File::read(path)?;
        Ok(Self {
            text: file.contents.clone().unwrap_or_default(),
            language,
            origin: Origin::File(file),
        })
    }

    pub fn path(&self) -> Option<&Path> {
        match &self.origin {
            Origin::Scratch(_) => None,
            Origin::File(file) => Some(&file.path),
        }
    }

    pub fn title(&self) -> String {
        match &self.origin {
            Origin::Scratch(number) => format!("Untitled {number}"),
            Origin::File(file) => {
                let name = file.path.file_name().unwrap_or(file.path.as_os_str());
                name.to_string_lossy().into_owned()
            }
        }
    }

    pub fn file_name_suggestion(&self) -> String {
        match (&self.origin, self.language) {
            (Origin::File(_), _) => self.title(),
            (Origin::Scratch(number), Language::JavaScript) => format!("untitled-{number}.js"),
            (Origin::Scratch(number), Language::TypeScript) => format!("untitled-{number}.ts"),
        }
    }

    /// The text differs from the file it belongs to.
    pub fn is_modified(&self) -> bool {
        match &self.origin {
            Origin::Scratch(_) => false,
            Origin::File(file) => file.contents.as_ref() != Some(&self.text),
        }
    }

    pub fn loses_text_when_closed(&self) -> bool {
        match &self.origin {
            Origin::Scratch(_) => !self.text.trim().is_empty() && self.text != SAMPLE,
            Origin::File(_) => self.is_modified(),
        }
    }

    /// Writes to the file the document came from. `None` when there is no such file.
    pub fn save(&mut self) -> Option<io::Result<()>> {
        match &mut self.origin {
            Origin::Scratch(_) => None,
            Origin::File(file) => Some(file.write(&self.text)),
        }
    }

    /// On failure the document still belongs to the file it had before.
    pub fn save_as(&mut self, path: PathBuf) -> io::Result<()> {
        let mut file = File {
            path,
            contents: None,
            windows_line_endings: match &self.origin {
                Origin::Scratch(_) => false,
                Origin::File(file) => file.windows_line_endings,
            },
        };
        file.write(&self.text)?;
        self.language = language_of(&file.path).unwrap_or(self.language);
        self.origin = Origin::File(file);
        Ok(())
    }

    pub fn to_saved(&self) -> SavedTab {
        let origin = match &self.origin {
            Origin::Scratch(number) => SavedOrigin::Scratch(*number),
            Origin::File(file) => match file.path.to_str() {
                Some(path) => SavedOrigin::File {
                    path: path.to_owned(),
                    modified: self.is_modified(),
                },
                None => SavedOrigin::Scratch(1),
            },
        };
        SavedTab {
            text: self.text.clone(),
            language: self.language,
            origin,
        }
    }

    /// Picks up what happened to the file in the meantime, but never at the cost of unsaved text.
    pub fn restore(saved: SavedTab) -> Self {
        let SavedTab {
            mut text,
            language,
            origin,
        } = saved;
        let origin = match origin {
            SavedOrigin::Scratch(number) => Origin::Scratch(number),
            SavedOrigin::File { path, modified } => {
                let file = File::read(path.clone().into()).unwrap_or(File {
                    path: path.into(),
                    contents: None,
                    windows_line_endings: false,
                });
                if let (false, Some(contents)) = (modified, &file.contents) {
                    text.clone_from(contents);
                }
                Origin::File(file)
            }
        };
        Self {
            text,
            language,
            origin,
        }
    }
}

#[cfg(test)]
mod tests {
    use rust_runjs::output::Level;
    use rust_runjs::run::{Event, Run};

    use super::super::session::Settings;
    use super::*;

    #[test]
    fn the_sample_shows_values_and_no_errors() {
        let options = Settings::default().run_options(Language::default());
        let run = Run::start(SAMPLE.to_owned(), options, || {});
        let mut shown = Vec::new();
        while let Some(event) = run.next() {
            if let Event::Entry(entry) = event {
                shown.push((entry.line, entry.level, entry.to_string()));
            }
        }
        let table = "(index)\tname\tborn\n0\tJavaScript\t1995\n1\tTypeScript\t2012\n2\tRust\t2015";
        assert_eq!(
            shown,
            [
                (Some(8), Level::Result, "[10, 10, 4]".to_owned()),
                (Some(9), Level::Log, table.to_owned()),
                (Some(11), Level::Result, "Rust: 20 years younger".to_owned()),
            ]
        );
    }

    struct Folder(PathBuf);

    impl Folder {
        fn new(name: &str) -> Self {
            let path =
                std::env::temp_dir().join(format!("rust-runjs-{}-{name}", std::process::id()));
            fs::create_dir_all(&path).unwrap();
            Self(path)
        }

        fn file(&self, name: &str, contents: &str) -> PathBuf {
            let path = self.0.join(name);
            fs::write(&path, contents).unwrap();
            path
        }
    }

    impl Drop for Folder {
        fn drop(&mut self) {
            _ = fs::remove_dir_all(&self.0);
        }
    }

    #[test]
    fn the_sample_is_short_and_closes_without_asking() {
        assert!(SAMPLE.lines().count() < 12);
        let mut document = Document::scratch(1, SAMPLE);
        assert!(!document.loses_text_when_closed());
        document.text.push('x');
        assert!(document.loses_text_when_closed());
        document.text = " \n".into();
        assert!(!document.loses_text_when_closed());
    }

    #[test]
    fn the_extension_sets_the_language() {
        let language = |name: &str| language_of(Path::new(name));
        for name in ["a.ts", "a.MTS", "b.cts"] {
            assert_eq!(language(name), Some(Language::TypeScript));
        }
        assert_eq!(language("a.js"), Some(Language::JavaScript));
        assert_eq!(language("ts"), None);
    }

    #[test]
    fn editing_and_saving_a_file() {
        let folder = Folder::new("save");
        let mut document = Document::open(folder.file("a.ts", "one\r\ntwo\r\n")).unwrap();
        assert_eq!(document.language, Language::TypeScript);
        assert_eq!(document.text, "one\ntwo\n");
        assert!(!document.is_modified());

        document.text.push_str("three");
        assert!(document.is_modified());
        document.save().unwrap().unwrap();
        assert!(!document.is_modified());
        let written = fs::read_to_string(document.path().unwrap()).unwrap();
        assert_eq!(written, "one\r\ntwo\r\nthree");
    }

    #[test]
    fn a_failed_save_as_keeps_the_document() {
        let folder = Folder::new("fail");
        let mut document = Document::open(folder.file("a.js", "a")).unwrap();
        document.text = "b".into();
        assert!(
            document
                .save_as(folder.0.join("missing").join("b.ts"))
                .is_err()
        );
        assert_eq!(document.title(), "a.js");
        assert_eq!(document.text, "b");
        assert!(document.is_modified());
    }

    #[test]
    fn restoring_prefers_the_file_unless_there_was_unsaved_text() {
        let folder = Folder::new("restore");
        let path = folder.file("a.js", "old");
        let clean = Document::open(path.clone()).unwrap();
        let mut edited = Document::open(path.clone()).unwrap();
        edited.text = "mine".into();
        let (clean, edited) = (clean.to_saved(), edited.to_saved());

        fs::write(&path, "new").unwrap();
        let restored = Document::restore(clean.clone());
        assert_eq!(
            (restored.text.as_str(), restored.is_modified()),
            ("new", false)
        );
        let restored = Document::restore(edited);
        assert_eq!(
            (restored.text.as_str(), restored.is_modified()),
            ("mine", true)
        );

        fs::remove_file(&path).unwrap();
        let restored = Document::restore(clean);
        assert_eq!(
            (restored.text.as_str(), restored.is_modified()),
            ("old", true)
        );
    }
}
