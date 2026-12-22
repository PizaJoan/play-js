//! The user's own themes: JSON files in a folder.

use std::borrow::Cow;
use std::fmt::Write as _;
use std::path::{Path, PathBuf};
use std::{fs, io};

use serde::Deserialize;

use super::session::{Mode, Settings};
use super::theme::{
    BUILT_IN, DARK_SYNTAX, DEFAULT_DARK, DEFAULT_LIGHT, PaletteOverrides, SyntaxOverrides, Theme,
};

/// What a file holds. A colour that it leaves out is the one of its base.
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct ThemeFile {
    name: String,
    base: String,
    #[serde(default)]
    colors: PaletteOverrides,
    #[serde(default)]
    syntax: SyntaxOverrides,
}

/// Every theme there is to choose from.
pub struct Library {
    pub themes: Vec<Theme>,
    /// Why some files were left out.
    pub problems: Vec<String>,
}

impl Library {
    /// A folder that does not exist has no themes in it.
    pub fn load(folder: Option<&Path>) -> Self {
        let mut library = Self {
            themes: BUILT_IN.to_vec(),
            problems: Vec::new(),
        };
        for path in folder.map(theme_files).unwrap_or_default() {
            if let Err(reason) = library.add(&path) {
                let name = path.file_name().unwrap_or_default().display();
                library.problems.push(format!("{name}: {reason}"));
            }
        }
        library
    }

    fn add(&mut self, path: &Path) -> Result<(), String> {
        let text = fs::read_to_string(path).map_err(|error| error.to_string())?;
        let theme = parse(&text)?;
        if self.themes.iter().any(|other| other.name == theme.name) {
            return Err(format!("another theme is called {:?} too", theme.name));
        }
        self.themes.push(theme);
        Ok(())
    }

    pub fn named(&self, name: &str) -> Option<&Theme> {
        self.themes.iter().find(|theme| theme.name == name)
    }

    /// The theme in use, with the code colours that belong to it.
    pub fn current(&self, settings: &Settings, system_is_dark: bool) -> Theme {
        let dark = match settings.theme {
            Mode::System => system_is_dark,
            Mode::Light => false,
            Mode::Dark => true,
        };
        let (name, default) = if dark {
            (&settings.dark_theme, DEFAULT_DARK)
        } else {
            (&settings.light_theme, DEFAULT_LIGHT)
        };
        let chosen = self.named(name).filter(|theme| theme.dark == dark);
        let theme = chosen.or_else(|| self.named(default));
        let mut theme = theme.expect("the defaults are built in").clone();
        let syntax = DARK_SYNTAX.iter().find(|s| s.name == settings.dark_syntax);
        if let Some(syntax) = syntax.filter(|_| dark) {
            theme.syntax = syntax.on(&theme.palette);
        }
        theme
    }

    /// Writes a file with every colour of `theme` in it, for the user to edit. Returns the name
    /// of the new theme and where it is.
    pub fn copy(&self, theme: &Theme, folder: &Path) -> io::Result<(String, PathBuf)> {
        fs::create_dir_all(folder)?;
        let names = (1..).map(|number| match number {
            1 => format!("{} copy", theme.name),
            _ => format!("{} copy {number}", theme.name),
        });
        let mut free = names.filter_map(|name| {
            let path = folder.join(file_name(&name));
            (self.named(&name).is_none() && !path.exists()).then_some((name, path))
        });
        let (name, path) = free.next().expect("numbers do not run out");
        fs::write(&path, to_json(&name, theme))?;
        Ok((name, path))
    }
}

/// In the order of their names, so that the list does not change between launches.
fn theme_files(folder: &Path) -> Vec<PathBuf> {
    let entries = fs::read_dir(folder).into_iter().flatten().flatten();
    let is_json = |path: &PathBuf| path.extension().is_some_and(|kind| kind == "json");
    let mut paths: Vec<_> = entries.map(|entry| entry.path()).filter(is_json).collect();
    paths.sort();
    paths
}

fn parse(text: &str) -> Result<Theme, String> {
    let file: ThemeFile = serde_json::from_str(text).map_err(|error| error.to_string())?;
    if file.name.trim().is_empty() {
        return Err("the name is empty".to_owned());
    }
    let Some(base) = BUILT_IN.iter().find(|theme| theme.name == file.base) else {
        let names: Vec<_> = BUILT_IN.iter().map(|theme| &*theme.name).collect();
        let names = names.join(", ");
        return Err(format!("there is no base {:?}, only {names}", file.base));
    };
    Ok(Theme {
        name: Cow::Owned(file.name),
        dark: base.dark,
        palette: base.palette.with(&file.colors),
        syntax: base.syntax.with(&file.syntax),
    })
}

fn file_name(theme: &str) -> String {
    let safe = |c: char| if c.is_alphanumeric() { c } else { '-' };
    let name: String = theme.to_lowercase().chars().map(safe).collect();
    format!("{name}.json")
}

/// Written by hand to keep the colours in an order that makes sense.
fn to_json(name: &str, theme: &Theme) -> String {
    let base = BUILT_IN.iter().find(|base| base.name == theme.name);
    let default = if theme.dark {
        DEFAULT_DARK
    } else {
        DEFAULT_LIGHT
    };
    let base = base.map_or(default, |base| &base.name);
    let mut json = format!(
        "{{\n  \"name\": {},\n  \"base\": {},\n",
        serde_json::Value::from(name),
        serde_json::Value::from(base),
    );
    let groups = [
        ("colors", theme.palette.named(), "},"),
        ("syntax", theme.syntax.named(), "}"),
    ];
    for (group, colors, end) in groups {
        let lines: Vec<_> = colors
            .iter()
            .map(|(name, color)| format!("    \"{name}\": \"{color}\""))
            .collect();
        _ = write!(json, "  \"{group}\": {{\n{}\n  {end}\n", lines.join(",\n"));
    }
    json.push_str("}\n");
    json
}

#[cfg(test)]
mod tests {
    use super::super::theme::Color;
    use super::*;

    fn temporary(name: &str) -> PathBuf {
        let folder = std::env::temp_dir();
        folder.join(format!("rust-runjs-{}-{name}", std::process::id()))
    }

    #[test]
    fn a_file_changes_only_what_it_mentions() {
        let theme = parse(
            r##"{ "name": "Mine", "base": "Harbor",
                  "colors": { "sheet": "#101010" }, "syntax": { "string": "#abc" } }"##,
        )
        .unwrap();
        let harbor = BUILT_IN.iter().find(|t| t.name == "Harbor").unwrap();
        assert!(theme.dark);
        assert_eq!(theme.palette.sheet, Color(0x101010));
        assert_eq!(theme.palette.ink, harbor.palette.ink);
        assert_eq!(theme.syntax.string, Color(0xAABBCC));
        assert_eq!(theme.syntax.keyword, harbor.syntax.keyword);
    }

    #[test]
    fn mistakes_in_a_file_are_explained() {
        let reason = |text| parse(text).unwrap_err();
        let typo = reason(r##"{ "name": "a", "base": "Tile", "colors": { "sheat": "#fff" } }"##);
        assert!(typo.contains("sheat"), "{typo}");
        let color = reason(r#"{ "name": "a", "base": "Tile", "colors": { "ink": "red" } }"#);
        assert!(color.contains("red") && color.contains("line 1"), "{color}");
        let base = reason(r#"{ "name": "a", "base": "Tiles" }"#);
        assert!(base.contains("Basalt"), "{base}");
        assert!(reason(r#"{ "name": " ", "base": "Tile" }"#).contains("empty"));
    }

    #[test]
    fn a_copy_loads_as_the_theme_it_came_from() {
        let folder = temporary("themes");
        let library = Library::load(Some(&folder));
        assert_eq!(library.themes.len(), BUILT_IN.len());
        for theme in BUILT_IN {
            library.copy(theme, &folder).unwrap();
        }
        let (second, _) = library.copy(&BUILT_IN[0], &folder).unwrap();
        assert_eq!(second, "Tile copy 2");
        fs::write(folder.join("broken.json"), "{").unwrap();
        fs::write(folder.join("notes.txt"), "not a theme").unwrap();

        let library = Library::load(Some(&folder));
        assert_eq!(library.problems.len(), 1);
        assert!(library.problems[0].starts_with("broken.json: "));
        for theme in BUILT_IN {
            let copy = library.named(&format!("{} copy", theme.name)).unwrap();
            assert_eq!((copy.dark, &copy.palette), (theme.dark, &theme.palette));
            assert_eq!(copy.syntax, theme.syntax);
        }
        fs::remove_dir_all(folder).unwrap();
    }

    #[test]
    fn settings_pick_the_theme() {
        let library = Library::load(None);
        let mut settings = Settings::default();
        let name = |settings: &Settings, dark| library.current(settings, dark).name;
        assert_eq!(name(&settings, false), DEFAULT_LIGHT);
        assert_eq!(name(&settings, true), DEFAULT_DARK);
        settings.theme = Mode::Dark;
        settings.dark_theme = "Harbor".to_owned();
        assert_eq!(name(&settings, false), "Harbor");
        settings.dark_theme = "a theme whose file is gone".to_owned();
        assert_eq!(name(&settings, false), DEFAULT_DARK);
        settings.dark_theme = DEFAULT_LIGHT.to_owned();
        assert_eq!(name(&settings, false), DEFAULT_DARK);
    }

    #[test]
    fn code_colours_can_be_replaced_in_dark_mode_only() {
        let library = Library::load(None);
        let settings = Settings {
            dark_syntax: "Dracula".to_owned(),
            ..Settings::default()
        };
        let [light, dark] = [false, true].map(|dark| library.current(&settings, dark));
        assert_eq!(light, *library.named(DEFAULT_LIGHT).unwrap());
        assert_ne!(dark.syntax, library.named(DEFAULT_DARK).unwrap().syntax);
        assert_eq!(dark.syntax.string, Color(0xF1FA8C));
    }
}
