//! Hands the theme, the fonts and the settings about them to the toolkit.

use std::borrow::Cow;
use std::collections::BTreeMap;
use std::rc::Rc;
use std::sync::Arc;

use gpui_kit::base::input::CursorBlink;
use gpui_kit::component::{Theme as Toolkit, ThemeConfig};
use gpui_kit::{App, Font, Pixels, font, px};
use serde_json::json;

use super::session::Settings;
use super::theme::Theme;

/// Both come with the app.
pub const TEXT_FONT: &str = "Red Hat Text";
pub const CODE_FONT: &str = "Red Hat Mono";

pub const TEXT_SIZE: Pixels = px(13.5);
pub const SMALL_TEXT_SIZE: Pixels = px(12.0);

pub fn load_fonts(cx: &App) {
    let fonts: [&'static [u8]; 2] = [
        include_bytes!("../../assets/fonts/RedHatText.ttf"),
        include_bytes!("../../assets/fonts/RedHatMono.ttf"),
    ];
    let loaded = cx.text_system().add_fonts(fonts.map(Cow::Borrowed).into());
    loaded.expect("the fonts in the program are valid");
}

/// The font of the code and the results. Falls back to ours when the chosen one is gone.
pub fn code_font(settings: &Settings) -> Font {
    let name = if settings.code_font.is_empty() {
        CODE_FONT.to_owned()
    } else {
        settings.code_font.clone()
    };
    Font {
        fallbacks: Some(gpui_kit::FontFallbacks::from_fonts(vec![
            CODE_FONT.to_owned(),
        ])),
        ..font(name)
    }
}

pub fn install(theme: &Theme, settings: &Settings, cx: &mut App) {
    let config = Rc::new(config(theme, settings));
    Toolkit::update(cx, |toolkit| {
        toolkit.apply_config(&config);
        // A blinking caret would wake the app twice a second for as long as it is open.
        toolkit.cursor_blink = CursorBlink::steady();
    });
}

/// The toolkit derives the colours that are not here from the ones that are.
fn config(theme: &Theme, settings: &Settings) -> ThemeConfig {
    let p = &theme.palette;
    let color = |color: super::theme::Color| color.to_string();
    let half = |color: super::theme::Color| format!("{color}80");
    let syntax = |token| json!({ "color": color(theme.token(token)) });
    use super::highlight::Token;

    let colors = [
        ("background", color(p.sheet)),
        ("foreground", color(p.ink)),
        ("border", color(p.edge)),
        ("input.border", color(p.outline)),
        ("muted.background", color(p.hover)),
        ("muted.foreground", color(p.dim)),
        ("popover.background", color(p.sheet)),
        ("popover.foreground", color(p.ink)),
        ("accent.background", color(p.hover)),
        ("accent.foreground", color(p.ink)),
        ("primary.background", color(p.accent)),
        ("primary.foreground", color(p.on_accent)),
        ("primary.hover.background", color(p.accent)),
        ("primary.active.background", color(p.accent)),
        ("secondary.background", color(p.hover)),
        ("secondary.foreground", color(p.ink)),
        ("secondary.hover.background", color(p.linked)),
        ("secondary.active.background", color(p.linked)),
        ("danger.background", color(p.error_fill)),
        ("danger.foreground", color(p.error)),
        ("danger.hover.background", color(p.error_fill)),
        ("danger.active.background", color(p.error_fill)),
        ("warning.background", color(p.warn_fill)),
        ("warning.foreground", color(p.warn)),
        ("link", color(p.link)),
        ("ring", color(p.link)),
        ("caret", color(p.ink)),
        ("selection.background", color(p.linked)),
        ("list.active.background", color(p.hover)),
        ("list.active.border", color(p.link)),
        ("list.hover.background", color(p.hover)),
        ("list.highlight.foreground", color(p.link)),
        ("scrollbar.background", "#00000000".to_owned()),
        ("scrollbar.thumb.background", half(p.outline)),
        ("scrollbar.thumb.hover.background", color(p.outline)),
        ("slider.background", color(p.accent)),
        ("switch.background", color(p.outline)),
        ("switch.thumb.background", color(p.sheet)),
        ("title_bar.background", color(p.sheet)),
        ("title_bar.border", color(p.edge)),
        ("drag.border", color(p.link)),
        ("overlay", "#00000066".to_owned()),
        ("window.border", color(p.edge)),
    ];
    let colors: BTreeMap<_, _> = colors.into();
    let config = json!({
        "name": theme.name,
        "mode": if theme.dark { "dark" } else { "light" },
        "font.family": TEXT_FONT,
        "font.size": f32::from(TEXT_SIZE),
        "mono_font.family": code_font(settings).family,
        "mono_font.size": settings.font_size,
        "radius": settings.radius() as usize,
        "radius.lg": (settings.radius() * 1.5) as usize,
        "window.radius": (settings.radius() * 1.5) as usize,
        "shadow": true,
        "colors": colors,
        "highlight": {
            "editor.background": color(p.sheet),
            "editor.foreground": color(p.ink),
            "editor.active_line.background": color(p.hover),
            "editor.line_number": color(p.dim),
            "editor.active_line_number": color(p.ink),
            "syntax": {
                "comment": syntax(Token::Comment),
                "string": syntax(Token::String),
                "string.regex": syntax(Token::Regex),
                "number": syntax(Token::Number),
                "constant": syntax(Token::Constant),
                "keyword": syntax(Token::Keyword),
                "function": syntax(Token::Function),
                "property": syntax(Token::Property),
            },
        },
    });
    serde_json::from_value(config).expect("the names are those of the toolkit")
}

/// The icon of the window. The Windows program gets its own in `build.rs`.
pub fn icon() -> Arc<image::RgbaImage> {
    let png = include_bytes!("../../assets/icon.png");
    let icon = image::load_from_memory_with_format(png, image::ImageFormat::Png);
    Arc::new(icon.expect("the icon is a PNG").into_rgba8())
}

#[cfg(test)]
mod tests {
    use super::super::theme::BUILT_IN;
    use super::*;

    #[test]
    fn the_icon_loads() {
        assert_eq!(icon().dimensions(), (256, 256));
    }

    #[test]
    fn the_toolkit_gets_every_theme() {
        for theme in BUILT_IN {
            let config = config(theme, &Settings::default());
            assert_eq!(config.mode.is_dark(), theme.dark);
            let ink = theme.palette.ink.to_string();
            assert_eq!(config.colors.foreground.as_deref(), Some(&*ink));
            assert!(
                config
                    .highlight
                    .unwrap()
                    .syntax
                    .style("string.regex")
                    .is_some()
            );
        }
    }
}
