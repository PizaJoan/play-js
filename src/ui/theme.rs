//! The themes, as plain data. `look` hands them to the toolkit.

use std::borrow::Cow;
use std::str::FromStr;

use gpui_kit::{Fill, Hsla, rgb};
use rust_runjs::output::{Atom, SpanKind};
use serde::{Deserialize, Deserializer, de::Error as _};

use super::highlight::Token;

/// `0xRRGGBB`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Color(pub u32);

impl Color {
    fn channels(self) -> [u8; 3] {
        let [_, r, g, b] = self.0.to_be_bytes();
        [r, g, b]
    }

    fn luminance(self) -> f64 {
        let [r, g, b] = self.channels().map(|channel| {
            let channel = f64::from(channel) / 255.0;
            if channel <= 0.03928 {
                channel / 12.92
            } else {
                ((channel + 0.055) / 1.055).powf(2.4)
            }
        });
        0.2126 * r + 0.7152 * g + 0.0722 * b
    }

    /// The contrast ratio of WCAG, from 1 to 21.
    pub fn contrast(self, other: Self) -> f64 {
        let (a, b) = (self.luminance() + 0.05, other.luminance() + 0.05);
        a.max(b) / a.min(b)
    }

    /// `share` of `other`, from 0 to 1, and the rest of `self`.
    fn mix(self, other: Self, share: f64) -> Self {
        let [a, b] = [self.channels(), other.channels()];
        let channel = |index: usize| {
            let (from, to) = (f64::from(a[index]), f64::from(b[index]));
            (from + (to - from) * share).round() as u8
        };
        Self(u32::from_be_bytes([0, channel(0), channel(1), channel(2)]))
    }

    pub fn alpha(self, alpha: f32) -> Hsla {
        Hsla::from(self).alpha(alpha)
    }
}

impl From<Color> for Hsla {
    fn from(color: Color) -> Self {
        rgb(color.0).into()
    }
}

impl From<Color> for Fill {
    fn from(color: Color) -> Self {
        Hsla::from(color).into()
    }
}

impl std::fmt::Display for Color {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "#{:06X}", self.0)
    }
}

impl FromStr for Color {
    type Err = String;

    fn from_str(text: &str) -> Result<Self, String> {
        let digits = text.strip_prefix('#').unwrap_or_default();
        let digits = match digits.len() {
            3 => digits.chars().flat_map(|digit| [digit, digit]).collect(),
            _ => digits.to_owned(),
        };
        let is_hex = digits.len() == 6 && digits.bytes().all(|digit| digit.is_ascii_hexdigit());
        let number = is_hex.then(|| u32::from_str_radix(&digits, 16).ok());
        let wrong = || format!("{text:?} is not a colour like \"#1C2321\"");
        number.flatten().map(Self).ok_or_else(wrong)
    }
}

impl<'de> Deserialize<'de> for Color {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        let text = String::deserialize(deserializer)?;
        text.parse().map_err(D::Error::custom)
    }
}

/// Defines a set of colours, and one where each of them is optional, which is what a theme file
/// holds.
macro_rules! colors {
    ($(#[$about:meta])* $name:ident, $overrides:ident { $($(#[$doc:meta])* $field:ident,)+ }) => {
        $(#[$about])*
        #[derive(Debug, Clone, PartialEq, Eq)]
        pub struct $name {
            $($(#[$doc])* pub $field: Color,)+
        }

        #[derive(Debug, Default, Deserialize)]
        #[serde(default, deny_unknown_fields)]
        pub struct $overrides {
            $($field: Option<Color>,)+
        }

        impl $name {
            pub fn with(&self, overrides: &$overrides) -> Self {
                Self { $($field: overrides.$field.unwrap_or(self.$field),)+ }
            }

            pub fn named(&self) -> Vec<(&'static str, Color)> {
                vec![$((stringify!($field), self.$field),)+]
            }
        }
    };
}

colors! {
    Palette, PaletteOverrides {
        /// The sidebar, and what shows between the sheets.
        ground,
        /// The editor, the results and the dialogs.
        sheet,
        /// Under the pointer, the line of the caret, and quiet buttons.
        hover,
        /// Selected text, and a line and its result while one of them is pointed at.
        linked,
        /// Separates areas. Not used for anything one can operate.
        edge,
        /// Edges of controls.
        outline,
        ink,
        dim,
        /// The Run button and other things that are on.
        accent,
        on_accent,
        /// Links and the ring around what has the focus.
        link,
        warn,
        warn_fill,
        error,
        error_fill,
    }
}

colors! {
    /// The colours of code. Comments and punctuation use [`Palette::dim`].
    Syntax, SyntaxOverrides {
        keyword,
        string,
        number,
        function,
        property,
        regex,
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Theme {
    pub name: Cow<'static, str>,
    pub dark: bool,
    pub palette: Palette,
    pub syntax: Syntax,
}

pub struct SyntaxTheme {
    pub name: &'static str,
    pub syntax: Syntax,
}

pub const DEFAULT_LIGHT: &str = "Tile";
pub const DEFAULT_DARK: &str = "Basalt";

pub static BUILT_IN: &[Theme] = &[
    Theme {
        name: Cow::Borrowed(DEFAULT_LIGHT),
        dark: false,
        palette: Palette {
            ground: Color(0xE6E9EB),
            sheet: Color(0xFFFFFF),
            hover: Color(0xF0F2F3),
            linked: Color(0xFFF3A6),
            edge: Color(0xCDD3D6),
            outline: Color(0x6F7A7E),
            ink: Color(0x1C2321),
            dim: Color(0x56605D),
            accent: Color(0xF7DF1E),
            on_accent: Color(0x1C2321),
            link: Color(0x7A5900),
            warn: Color(0x754600),
            warn_fill: Color(0xFFF0C9),
            error: Color(0xA01D15),
            error_fill: Color(0xFCE8E4),
        },
        syntax: Syntax {
            keyword: Color(0x1F5FA8),
            string: Color(0x2C6A1E),
            number: Color(0xA33A00),
            function: Color(0x6B4E00),
            property: Color(0x35524C),
            regex: Color(0x8F214A),
        },
    },
    Theme {
        name: Cow::Borrowed("Coral"),
        dark: false,
        palette: Palette {
            ground: Color(0xFFD3C4),
            sheet: Color(0xFFFFFF),
            hover: Color(0xFFF0EB),
            linked: Color(0xFFE0D5),
            edge: Color(0xF2B8A5),
            outline: Color(0x94614F),
            ink: Color(0x2B1712),
            dim: Color(0x6E5048),
            accent: Color(0xC93600),
            on_accent: Color(0xFFFFFF),
            link: Color(0xB02F00),
            warn: Color(0x754600),
            warn_fill: Color(0xFFF0C9),
            error: Color(0xA3121F),
            error_fill: Color(0xFFE3E3),
        },
        syntax: Syntax {
            keyword: Color(0x8A1C5C),
            string: Color(0x1F6650),
            number: Color(0xA83200),
            function: Color(0x5B4A9C),
            property: Color(0x4A3A60),
            regex: Color(0x0F5F78),
        },
    },
    Theme {
        name: Cow::Borrowed(DEFAULT_DARK),
        dark: true,
        palette: Palette {
            ground: Color(0x151819),
            sheet: Color(0x1F2324),
            hover: Color(0x2A2F30),
            linked: Color(0x39401F),
            edge: Color(0x3A4142),
            outline: Color(0x7F8B87),
            ink: Color(0xECEFEC),
            dim: Color(0xA7B1AD),
            accent: Color(0xF7DF1E),
            on_accent: Color(0x1C2321),
            link: Color(0xF7DF1E),
            warn: Color(0xFFC766),
            warn_fill: Color(0x3A3019),
            error: Color(0xFFA79A),
            error_fill: Color(0x3A2524),
        },
        syntax: Syntax {
            keyword: Color(0x8FBDF5),
            string: Color(0xB5D98A),
            number: Color(0xFFA37A),
            function: Color(0xF2DC7C),
            property: Color(0xC9D6D2),
            regex: Color(0xF0A8C4),
        },
    },
    Theme {
        name: Cow::Borrowed("Harbor"),
        dark: true,
        palette: Palette {
            ground: Color(0x0E1F35),
            sheet: Color(0x152A44),
            hover: Color(0x1E3754),
            linked: Color(0x27476B),
            edge: Color(0x33506F),
            outline: Color(0x7C95B3),
            ink: Color(0xEAF1F9),
            dim: Color(0xA9BCD0),
            accent: Color(0x5FB0FF),
            on_accent: Color(0x0B1B2E),
            link: Color(0x8AC6FF),
            warn: Color(0xFFCF7D),
            warn_fill: Color(0x3B3826),
            error: Color(0xFFB4AA),
            error_fill: Color(0x43283A),
        },
        syntax: Syntax {
            keyword: Color(0x8CC4FF),
            string: Color(0xA9DFC0),
            number: Color(0xFFB792),
            function: Color(0xF3DC8F),
            property: Color(0xCFE0F0),
            regex: Color(0xF6B8D2),
        },
    },
    Theme {
        name: Cow::Borrowed("Slate"),
        dark: true,
        palette: Palette {
            ground: Color(0x151B1A),
            sheet: Color(0x1D2523),
            hover: Color(0x2A3532),
            linked: Color(0x2E3F3B),
            edge: Color(0x3A4743),
            outline: Color(0x7D8C86),
            ink: Color(0xE8ECE6),
            dim: Color(0xA9B6B0),
            accent: Color(0x86D0C6),
            on_accent: Color(0x151B1A),
            link: Color(0x86D0C6),
            warn: Color(0xF2C46D),
            warn_fill: Color(0x322F1F),
            error: Color(0xFFA79A),
            error_fill: Color(0x3A2524),
        },
        syntax: Syntax {
            keyword: Color(0x9CC2F0),
            string: Color(0xBAD698),
            number: Color(0xEBC08A),
            function: Color(0xEBDC9C),
            property: Color(0xC4DAD6),
            regex: Color(0xEBAEC0),
        },
    },
    Theme {
        name: Cow::Borrowed("Contrast"),
        dark: true,
        palette: Palette {
            ground: Color(0x000000),
            sheet: Color(0x000000),
            hover: Color(0x1F1F1F),
            linked: Color(0x003A5C),
            edge: Color(0x9A9A9A),
            outline: Color(0xB4B4B4),
            ink: Color(0xFFFFFF),
            dim: Color(0xD6D6D6),
            accent: Color(0xFFE600),
            on_accent: Color(0x000000),
            link: Color(0xFFE600),
            warn: Color(0xFFD24D),
            warn_fill: Color(0x332600),
            error: Color(0xFFA296),
            error_fill: Color(0x3D0B06),
        },
        syntax: Syntax {
            keyword: Color(0x7FD4FF),
            string: Color(0x9CFF9C),
            number: Color(0xFFB38A),
            function: Color(0xFFE97A),
            property: Color(0xE8E8E8),
            regex: Color(0xFFB0DA),
        },
    },
];

/// Code colours that can replace those of any dark theme.
pub static DARK_SYNTAX: &[SyntaxTheme] = &[
    SyntaxTheme {
        name: "Dracula",
        syntax: Syntax {
            keyword: Color(0xFF79C6),
            string: Color(0xF1FA8C),
            number: Color(0xBD93F9),
            function: Color(0x50FA7B),
            property: Color(0x8BE9FD),
            regex: Color(0xFFB86C),
        },
    },
    SyntaxTheme {
        name: "Nord",
        syntax: Syntax {
            keyword: Color(0x81A1C1),
            string: Color(0xA3BE8C),
            number: Color(0xB48EAD),
            function: Color(0x88C0D0),
            property: Color(0xD8DEE9),
            regex: Color(0xEBCB8B),
        },
    },
    SyntaxTheme {
        name: "Tokyo Night",
        syntax: Syntax {
            keyword: Color(0xBB9AF7),
            string: Color(0x9ECE6A),
            number: Color(0xFF9E64),
            function: Color(0x7AA2F7),
            property: Color(0x73DACA),
            regex: Color(0xB4F9F8),
        },
    },
    SyntaxTheme {
        name: "Catppuccin Mocha",
        syntax: Syntax {
            keyword: Color(0xCBA6F7),
            string: Color(0xA6E3A1),
            number: Color(0xFAB387),
            function: Color(0x89B4FA),
            property: Color(0xB4BEFE),
            regex: Color(0xF5C2E7),
        },
    },
    SyntaxTheme {
        name: "One Dark",
        syntax: Syntax {
            keyword: Color(0xC678DD),
            string: Color(0x98C379),
            number: Color(0xD19A66),
            function: Color(0x61AFEF),
            property: Color(0xE06C75),
            regex: Color(0x56B6C2),
        },
    },
    SyntaxTheme {
        name: "Gruvbox",
        syntax: Syntax {
            keyword: Color(0xFB4934),
            string: Color(0xB8BB26),
            number: Color(0xD3869B),
            function: Color(0x8EC07C),
            property: Color(0x83A598),
            regex: Color(0xFE8019),
        },
    },
    SyntaxTheme {
        name: "Rosé Pine",
        syntax: Syntax {
            keyword: Color(0x31748F),
            string: Color(0xF6C177),
            number: Color(0xEB6F92),
            function: Color(0xEBBCBA),
            property: Color(0x9CCFD8),
            regex: Color(0xC4A7E7),
        },
    },
    SyntaxTheme {
        name: "Night Owl",
        syntax: Syntax {
            keyword: Color(0xC792EA),
            string: Color(0xECC48D),
            number: Color(0xF78C6C),
            function: Color(0x82AAFF),
            property: Color(0x7FDBCA),
            regex: Color(0x5CA7E4),
        },
    },
];

/// What text needs to be readable, by WCAG AA.
const READABLE: f64 = 4.5;

impl Palette {
    /// Everything that code and results are drawn on.
    fn fills(&self) -> [Color; 5] {
        [
            self.sheet,
            self.hover,
            self.linked,
            self.warn_fill,
            self.error_fill,
        ]
    }

    /// The nearest colour to `color` that can be read on all of [`Palette::fills`].
    fn readable(&self, color: Color) -> Color {
        let passes = |candidate: Color| {
            let mut fills = self.fills().into_iter();
            fills.all(|fill| candidate.contrast(fill) >= READABLE)
        };
        let steps = (0..=50).map(|step| color.mix(self.ink, f64::from(step) / 50.0));
        steps
            .into_iter()
            .find(|step| passes(*step))
            .unwrap_or(self.ink)
    }
}

impl SyntaxTheme {
    /// These colours were made for one background each, so on another some are too dark to read.
    /// Those move towards the ink of the theme, and only as far as they have to.
    pub fn on(&self, palette: &Palette) -> Syntax {
        let Syntax {
            keyword,
            string,
            number,
            function,
            property,
            regex,
        } = self.syntax;
        Syntax {
            keyword: palette.readable(keyword),
            string: palette.readable(string),
            number: palette.readable(number),
            function: palette.readable(function),
            property: palette.readable(property),
            regex: palette.readable(regex),
        }
    }
}

impl Theme {
    pub fn token(&self, token: Token) -> Color {
        let Self {
            palette, syntax, ..
        } = self;
        match token {
            Token::Plain => palette.ink,
            Token::Comment => palette.dim,
            Token::String => syntax.string,
            Token::Number | Token::Constant => syntax.number,
            Token::Regex => syntax.regex,
            Token::Keyword => syntax.keyword,
            Token::Function => syntax.function,
            Token::Property => syntax.property,
        }
    }

    pub fn span(&self, kind: SpanKind) -> Color {
        let Self {
            palette, syntax, ..
        } = self;
        match kind {
            SpanKind::String => syntax.string,
            SpanKind::Atom(Atom::Number | Atom::Bool | Atom::Nullish) => syntax.number,
            SpanKind::Atom(Atom::Function) => syntax.function,
            SpanKind::Atom(Atom::Symbol | Atom::RegExp) => syntax.regex,
            SpanKind::Atom(Atom::Date) | SpanKind::Label => syntax.keyword,
            SpanKind::Atom(Atom::Note) | SpanKind::Punctuation => palette.dim,
            SpanKind::Key => syntax.property,
            SpanKind::Error => palette.error,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn colours_are_written_as_in_css() {
        assert_eq!("#1C2321".parse(), Ok(Color(0x1C2321)));
        assert_eq!("#fa0".parse(), Ok(Color(0xFFAA00)));
        for wrong in ["1C2321", "#1C232", "#GG0000", "#+12345", "red", ""] {
            assert!(wrong.parse::<Color>().is_err(), "{wrong}");
        }
        assert_eq!(Color(0x00AA0F).to_string(), "#00AA0F");
    }

    #[test]
    fn contrast_goes_from_1_to_21() {
        let (black, white) = (Color(0), Color(0xFFFFFF));
        assert!((black.contrast(white) - 21.0).abs() < 1e-9);
        assert!((white.contrast(white) - 1.0).abs() < 1e-9);
    }

    #[test]
    fn text_is_readable_on_every_background_it_appears_on() {
        for theme in BUILT_IN {
            let p = &theme.palette;
            let mut inks = vec![
                ("ink", p.ink),
                ("dim", p.dim),
                ("link", p.link),
                ("warn", p.warn),
                ("error", p.error),
            ];
            inks.extend(theme.syntax.named());
            for (ink, text) in inks {
                for fill in p.fills().into_iter().chain([p.ground]) {
                    let ratio = text.contrast(fill);
                    let name = &theme.name;
                    assert!(ratio >= READABLE, "{name}: {ink} on {fill} is {ratio:.2}");
                }
            }
            let ratio = p.on_accent.contrast(p.accent);
            assert!(ratio >= READABLE, "{}: on accent is {ratio:.2}", theme.name);
        }
    }

    #[test]
    fn controls_stand_out_from_what_is_behind_them() {
        for theme in BUILT_IN {
            let p = &theme.palette;
            for (edge, color) in [("outline", p.outline), ("link", p.link)] {
                for fill in [p.ground, p.sheet, p.hover] {
                    let ratio = color.contrast(fill);
                    let name = &theme.name;
                    assert!(ratio >= 3.0, "{name}: {edge} against {fill} is {ratio:.2}");
                }
            }
        }
    }

    #[test]
    fn every_syntax_theme_is_readable_on_every_dark_theme() {
        for theme in BUILT_IN.iter().filter(|theme| theme.dark) {
            for syntax in DARK_SYNTAX {
                for (token, color) in syntax.on(&theme.palette).named() {
                    for fill in theme.palette.fills() {
                        let ratio = color.contrast(fill);
                        assert!(
                            ratio >= READABLE,
                            "{} on {}: {token} on {fill} is {ratio:.2}",
                            syntax.name,
                            theme.name
                        );
                    }
                }
            }
        }
    }

    #[test]
    fn a_colour_that_is_readable_stays_as_it_is() {
        let basalt = BUILT_IN.iter().find(|theme| theme.name == DEFAULT_DARK);
        let dracula = &DARK_SYNTAX[0];
        let on = dracula.on(&basalt.unwrap().palette);
        assert_eq!(on.string, dracula.syntax.string);
        assert_eq!(on.function, dracula.syntax.function);
    }

    #[test]
    fn names_are_unique_and_the_defaults_exist() {
        let names: Vec<_> = BUILT_IN.iter().map(|theme| &*theme.name).collect();
        let unique: std::collections::HashSet<_> = names.iter().collect();
        assert_eq!(unique.len(), names.len());
        let is = |name, dark| BUILT_IN.iter().any(|t| t.name == name && t.dark == dark);
        assert!(is(DEFAULT_LIGHT, false) && is(DEFAULT_DARK, true));
    }
}
