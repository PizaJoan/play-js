//! Colours, type sizes and the window icon.

use eframe::egui::{
    Color32, Context, CornerRadius, FontFamily, FontId, IconData, Margin, Shadow, Stroke, Style,
    TextStyle, Theme, Visuals, style::ScrollStyle, vec2,
};
use rust_runjs::output::{Atom, SpanKind};

use super::highlight::Token;

/// A slate board with chalk in the dark theme, paper with coloured pencil in the light one.
pub struct Palette {
    /// Editor and results.
    pub base: Color32,
    /// Tab strip and status bar.
    pub chrome: Color32,
    /// Buttons, menus and windows.
    pub raised: Color32,
    pub hover: Color32,
    /// The caret's line, and the line a hovered result came from.
    pub current_line: Color32,
    pub linked_line: Color32,
    pub selection: Color32,
    pub warn_fill: Color32,
    pub error_fill: Color32,
    /// Separates areas. Not used for anything one can operate.
    pub divider: Color32,
    /// Edges of controls.
    pub outline: Color32,

    pub ink: Color32,
    pub dim: Color32,
    pub accent: Color32,
    pub warn: Color32,
    pub error: Color32,

    keyword: Color32,
    string: Color32,
    number: Color32,
    function: Color32,
    property: Color32,
    regex: Color32,
}

const fn rgb(hex: u32) -> Color32 {
    Color32::from_rgb((hex >> 16) as u8, (hex >> 8) as u8, hex as u8)
}

const DARK: Palette = Palette {
    base: rgb(0x1D2523),
    chrome: rgb(0x151B1A),
    raised: rgb(0x2A3532),
    hover: rgb(0x33403C),
    current_line: rgb(0x242E2B),
    linked_line: rgb(0x2E3F3B),
    selection: rgb(0x2B4542),
    warn_fill: rgb(0x322F1F),
    error_fill: rgb(0x3A2524),
    divider: rgb(0x3A4743),
    outline: rgb(0x7D8C86),

    ink: rgb(0xE8ECE6),
    dim: rgb(0xA9B6B0),
    accent: rgb(0x86D0C6),
    warn: rgb(0xF2C46D),
    error: rgb(0xFFA79A),

    keyword: rgb(0x9CC2F0),
    string: rgb(0xBAD698),
    number: rgb(0xEBC08A),
    function: rgb(0xEBDC9C),
    property: rgb(0xC4DAD6),
    regex: rgb(0xEBAEC0),
};

const LIGHT: Palette = Palette {
    base: rgb(0xFAFBF9),
    chrome: rgb(0xE6EBE7),
    raised: rgb(0xFFFFFF),
    hover: rgb(0xDCE5E0),
    current_line: rgb(0xF0F4F0),
    linked_line: rgb(0xD9EAE5),
    selection: rgb(0xC5E0DB),
    warn_fill: rgb(0xFBF0D3),
    error_fill: rgb(0xFCE8E4),
    divider: rgb(0xC6CFCA),
    outline: rgb(0x74827C),

    ink: rgb(0x1B2321),
    dim: rgb(0x4A5651),
    accent: rgb(0x0A5F5B),
    warn: rgb(0x6B4700),
    error: rgb(0xA01D15),

    keyword: rgb(0x1D4A9E),
    string: rgb(0x33590F),
    number: rgb(0x7A3F00),
    function: rgb(0x5C4700),
    property: rgb(0x1B565C),
    regex: rgb(0x8F214A),
};

impl Palette {
    pub fn of(visuals: &Visuals) -> &'static Self {
        if visuals.dark_mode { &DARK } else { &LIGHT }
    }

    pub fn token(&self, token: Token) -> Color32 {
        match token {
            Token::Plain => self.ink,
            Token::Comment => self.dim,
            Token::String => self.string,
            Token::Number | Token::Constant => self.number,
            Token::Regex => self.regex,
            Token::Keyword => self.keyword,
            Token::Function => self.function,
            Token::Property => self.property,
        }
    }

    pub fn span(&self, kind: SpanKind) -> Color32 {
        match kind {
            SpanKind::String => self.string,
            SpanKind::Atom(Atom::Number | Atom::Bool | Atom::Nullish) => self.number,
            SpanKind::Atom(Atom::Function) => self.function,
            SpanKind::Atom(Atom::Symbol | Atom::RegExp) => self.regex,
            SpanKind::Atom(Atom::Date) | SpanKind::Label => self.keyword,
            SpanKind::Atom(Atom::Note) | SpanKind::Punctuation => self.dim,
            SpanKind::Key => self.property,
            SpanKind::Error => self.error,
        }
    }
}

pub fn code_font(size: f32) -> FontId {
    FontId::monospace(size)
}

/// Shared by the editor and the results so that a result lines up with its code.
pub fn line_height(font_size: f32) -> f32 {
    (font_size * 1.5).round()
}

pub fn install(ctx: &Context, font_size: f32) {
    for (theme, palette) in [(Theme::Dark, &DARK), (Theme::Light, &LIGHT)] {
        ctx.style_mut_of(theme, |style| apply(style, theme, palette, font_size));
    }
}

fn apply(style: &mut Style, theme: Theme, palette: &Palette, font_size: f32) {
    // Past this the tab strip and status bar would crowd out the code.
    let text = (font_size - 1.0).clamp(11.0, 17.0);
    style.text_styles = [
        (TextStyle::Small, FontFamily::Proportional, text - 1.0),
        (TextStyle::Body, FontFamily::Proportional, text),
        (TextStyle::Button, FontFamily::Proportional, text),
        (TextStyle::Heading, FontFamily::Proportional, text + 3.0),
        (TextStyle::Monospace, FontFamily::Monospace, text),
    ]
    .map(|(style, family, size)| (style, FontId::new(size, family)))
    .into();

    let spacing = &mut style.spacing;
    spacing.item_spacing = vec2(8.0, 6.0);
    spacing.button_padding = vec2(9.0, 4.0);
    spacing.interact_size.y = text + 11.0;
    spacing.menu_margin = Margin::same(5);
    spacing.scroll = ScrollStyle::solid();
    spacing.scroll.bar_width = 9.0;
    spacing.scroll.bar_inner_margin = 0.0;
    spacing.scroll.dormant_handle_opacity = 0.6;
    spacing.scroll.active_handle_opacity = 0.8;
    style.animation_time = 0.0;

    let visuals = &mut style.visuals;
    *visuals = theme.default_visuals();
    visuals.panel_fill = palette.base;
    visuals.window_fill = palette.raised;
    visuals.window_stroke = Stroke::new(1.0, palette.outline);
    visuals.window_corner_radius = CornerRadius::same(5);
    visuals.menu_corner_radius = CornerRadius::same(5);
    visuals.popup_shadow = Shadow {
        offset: [0, 3],
        blur: 10,
        spread: 0,
        color: Color32::from_black_alpha(60),
    };
    visuals.window_shadow = visuals.popup_shadow;
    visuals.extreme_bg_color = palette.base;
    visuals.faint_bg_color = palette.current_line;
    visuals.weak_text_color = Some(palette.dim);
    visuals.selection.bg_fill = palette.selection;
    visuals.selection.stroke = Stroke::new(1.5, palette.accent);
    visuals.text_cursor.stroke = Stroke::new(2.0, palette.accent);
    // A blinking caret would wake the app twice a second for as long as it is open.
    visuals.text_cursor.blink = false;

    let widgets = &mut visuals.widgets;
    for (widget, fill, edge) in [
        (&mut widgets.noninteractive, palette.base, palette.divider),
        (&mut widgets.inactive, palette.raised, palette.outline),
        (&mut widgets.hovered, palette.hover, palette.accent),
        (&mut widgets.active, palette.selection, palette.accent),
        (&mut widgets.open, palette.hover, palette.accent),
    ] {
        widget.bg_fill = fill;
        widget.weak_bg_fill = fill;
        widget.bg_stroke = Stroke::new(1.0, edge);
        widget.fg_stroke = Stroke::new(1.0, palette.ink);
        widget.corner_radius = CornerRadius::same(3);
        widget.expansion = 0.0;
    }
    widgets.active.bg_stroke.width = 2.0;
}

/// An equals sign on slate: code on one side, its value on the other.
pub fn icon() -> IconData {
    const SIZE: usize = 64;
    const RADIUS: f32 = 13.0;

    let mut rgba = Vec::with_capacity(SIZE * SIZE * 4);
    for y in 0..SIZE {
        for x in 0..SIZE {
            let corner = |at: usize| {
                let from_centre = (at as f32 + 0.5 - SIZE as f32 / 2.0).abs();
                (from_centre - (SIZE as f32 / 2.0 - RADIUS)).max(0.0)
            };
            let edge = (RADIUS + 0.5 - corner(x).hypot(corner(y))).clamp(0.0, 1.0);
            let bar = (14..50).contains(&x) && ((20..28).contains(&y) || (36..44).contains(&y));
            let [r, g, b, _] = if bar { DARK.accent } else { DARK.raised }.to_array();
            rgba.extend([r, g, b, (edge * 255.0) as u8]);
        }
    }
    IconData {
        rgba,
        width: SIZE as u32,
        height: SIZE as u32,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn luminance(color: Color32) -> f64 {
        let [r, g, b, _] = color.to_array().map(|channel| {
            let channel = f64::from(channel) / 255.0;
            if channel <= 0.03928 {
                channel / 12.92
            } else {
                ((channel + 0.055) / 1.055).powf(2.4)
            }
        });
        0.2126 * r + 0.7152 * g + 0.0722 * b
    }

    fn contrast(a: Color32, b: Color32) -> f64 {
        let (a, b) = (luminance(a) + 0.05, luminance(b) + 0.05);
        a.max(b) / a.min(b)
    }

    #[test]
    fn text_is_readable_on_every_background_it_appears_on() {
        for (theme, p) in [("dark", &DARK), ("light", &LIGHT)] {
            let inks = [
                ("ink", p.ink),
                ("dim", p.dim),
                ("accent", p.accent),
                ("warn", p.warn),
                ("error", p.error),
                ("keyword", p.keyword),
                ("string", p.string),
                ("number", p.number),
                ("function", p.function),
                ("property", p.property),
                ("regex", p.regex),
            ];
            let fills = [
                ("base", p.base),
                ("chrome", p.chrome),
                ("raised", p.raised),
                ("hover", p.hover),
                ("current line", p.current_line),
                ("linked line", p.linked_line),
                ("selection", p.selection),
                ("warn", p.warn_fill),
                ("error", p.error_fill),
            ];
            for (ink, text) in inks {
                for (fill, background) in fills {
                    let ratio = contrast(text, background);
                    assert!(ratio >= 4.5, "{theme}: {ink} on {fill} is {ratio:.2}");
                }
            }
            for (edge, color) in [("outline", p.outline), ("accent", p.accent)] {
                for (fill, background) in
                    [("base", p.base), ("raised", p.raised), ("chrome", p.chrome)]
                {
                    let ratio = contrast(color, background);
                    assert!(ratio >= 3.0, "{theme}: {edge} against {fill} is {ratio:.2}");
                }
            }
        }
    }
}
