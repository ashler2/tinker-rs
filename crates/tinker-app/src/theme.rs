//! Design tokens (`design/iteration-2/NOTES.md`) and their mapping onto the gpui-kit theme.

use gpui_kit::assets::IconName;
use gpui_kit::component::highlighter::{HighlightTheme, SyntaxColors};
use gpui_kit::component::{Icon, Theme, ThemeMode};
use gpui_kit::*;
use tinker_core::storage::ThemeChoice;

pub const UI_TEXT: Pixels = px(13.);
pub const META_TEXT: Pixels = px(12.);
pub const HEADER_HEIGHT: Pixels = px(40.);
pub const STATUS_HEIGHT: Pixels = px(24.);
pub const PANE_HEADER: Pixels = px(32.);
pub const HEADER_ICON: Pixels = px(16.);
pub const ICON: Pixels = px(14.);
/// Room for the macOS traffic lights in the transparent titlebar.
pub const TRAFFIC_LIGHT_INSET: Pixels = px(78.);
pub const RADIUS: Pixels = px(6.);
pub const RADIUS_POPOVER: Pixels = px(10.);

/// One appearance's colours.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Palette {
    pub dark: bool,
    pub bg: Hsla,
    pub surface: Hsla,
    pub surface_2: Hsla,
    pub surface_3: Hsla,
    pub border: Hsla,
    pub border_strong: Hsla,
    pub fg: Hsla,
    pub muted: Hsla,
    pub subtle: Hsla,
    pub accent: Hsla,
    pub accent_line: Hsla,
    pub sel: Hsla,
    pub ok: Hsla,
    pub warn: Hsla,
    pub warn_bg: Hsla,
    pub danger: Hsla,
    pub danger_fill: Hsla,
    pub danger_bg: Hsla,
    pub staging: Hsla,
    pub staging_bg: Hsla,
    pub prod: Hsla,
    pub prod_bg: Hsla,
    pub v_num: Hsla,
    pub v_bool: Hsla,
    pub v_null: Hsla,
    pub syn_kw: Hsla,
    pub syn_cls: Hsla,
    pub syn_str: Hsla,
    pub syn_num: Hsla,
    /// Dims the window behind the palette and dialogs.
    pub scrim: Hsla,
}

fn hex(value: u32) -> Hsla {
    rgb(value).into()
}

impl Palette {
    pub fn dark() -> Self {
        let accent = hex(0x6d5ce8);
        let danger = hex(0xf85149);
        let warn = hex(0xd29922);
        let staging = hex(0x2bb3a3);
        Self {
            dark: true,
            bg: hex(0x0f1012),
            surface: hex(0x15161a),
            surface_2: hex(0x1a1b20),
            surface_3: hex(0x25262c),
            border: hex(0x26272e),
            border_strong: hex(0x3a3b45),
            fg: hex(0xe7e7ea),
            muted: hex(0xa0a0aa),
            subtle: hex(0x888892),
            accent,
            accent_line: hex(0x9d8fff),
            sel: accent.opacity(0.24),
            ok: hex(0x3fb950),
            warn,
            warn_bg: warn.opacity(0.13),
            danger,
            danger_fill: hex(0xc93c37),
            danger_bg: danger.opacity(0.12),
            staging,
            staging_bg: staging.opacity(0.15),
            prod: danger,
            prod_bg: danger.opacity(0.16),
            v_num: hex(0x79c0ff),
            v_bool: hex(0xe59bd7),
            v_null: hex(0xa0a0aa),
            syn_kw: hex(0xe59bd7),
            syn_cls: hex(0xe8c07a),
            syn_str: hex(0x9ad48a),
            syn_num: hex(0x79c0ff),
            scrim: hsla(0., 0., 0., 0.55),
        }
    }

    pub fn light() -> Self {
        let accent = hex(0x5b4bdb);
        let danger = hex(0xcf222e);
        let warn = hex(0x9a6700);
        let staging = hex(0x0f7b70);
        Self {
            dark: false,
            bg: hex(0xffffff),
            surface: hex(0xf6f6f8),
            surface_2: hex(0xf1f1f4),
            surface_3: hex(0xe6e6eb),
            border: hex(0xdfdfe5),
            border_strong: hex(0xc4c4cc),
            fg: hex(0x1b1b1f),
            muted: hex(0x5c5c66),
            subtle: hex(0x6c6c76),
            accent,
            accent_line: accent,
            sel: accent.opacity(0.14),
            ok: hex(0x1a7f37),
            warn,
            warn_bg: warn.opacity(0.10),
            danger,
            danger_fill: danger,
            danger_bg: danger.opacity(0.08),
            staging,
            staging_bg: staging.opacity(0.12),
            prod: danger,
            prod_bg: danger.opacity(0.10),
            v_num: hex(0x0b5cad),
            v_bool: hex(0xa3307e),
            v_null: hex(0x5c5c66),
            syn_kw: hex(0xa3307e),
            syn_cls: hex(0x8a5a00),
            syn_str: hex(0x1a7f37),
            syn_num: hex(0x0b5cad),
            scrim: Rgba {
                r: 20. / 255.,
                g: 20. / 255.,
                b: 30. / 255.,
                a: 0.32,
            }
            .into(),
        }
    }
}

/// Both palettes; [`Tokens::for_choice`] picks one for the theme setting and OS appearance.
pub struct Tokens {
    pub dark: Palette,
    pub light: Palette,
}

impl Tokens {
    pub fn new() -> Self {
        Self {
            dark: Palette::dark(),
            light: Palette::light(),
        }
    }

    pub fn for_choice(&self, choice: ThemeChoice, appearance: WindowAppearance) -> &Palette {
        if is_dark(choice, appearance) {
            &self.dark
        } else {
            &self.light
        }
    }
}

impl Default for Tokens {
    fn default() -> Self {
        Self::new()
    }
}

/// Colour of a result value: strings in the text colour, numbers, bools and null tinted.
pub fn value_color(node: &tinker_core::protocol::Node, palette: &Palette) -> Hsla {
    tone_color(crate::value_tree::tone(node), palette)
}

pub fn tone_color(tone: crate::value_tree::Tone, palette: &Palette) -> Hsla {
    use crate::value_tree::Tone;
    match tone {
        Tone::Str | Tone::Other => palette.fg,
        Tone::Num => palette.v_num,
        Tone::Bool => palette.v_bool,
        Tone::Null => palette.v_null,
    }
}

fn css(color: Hsla) -> String {
    let c = Rgba::from(color);
    let byte = |v: f32| (v * 255.).round() as u8;
    format!(
        "#{:02x}{:02x}{:02x}{:02x}",
        byte(c.r),
        byte(c.g),
        byte(c.b),
        byte(c.a)
    )
}

/// The editor's syntax colours: the frames' `--syn-*` hues, punctuation muted, the rest plain.
pub fn syntax_colors(p: &Palette) -> SyntaxColors {
    let plain = serde_json::json!({ "color": css(p.fg) });
    let muted = serde_json::json!({ "color": css(p.muted) });
    let kw = serde_json::json!({ "color": css(p.syn_kw) });
    let cls = serde_json::json!({ "color": css(p.syn_cls) });
    let string = serde_json::json!({ "color": css(p.syn_str) });
    let num = serde_json::json!({ "color": css(p.syn_num) });
    let comment = serde_json::json!({ "color": css(p.subtle), "font_style": "italic" });
    serde_json::from_value(serde_json::json!({
        "attribute": cls,
        "boolean": num,
        "comment": comment,
        "comment.doc": comment,
        "constant": num,
        "constructor": cls,
        "embedded": plain,
        "enum": cls,
        "function": plain,
        "keyword": kw,
        "label": plain,
        "number": num,
        "operator": muted,
        "preproc": muted,
        "property": plain,
        "punctuation": muted,
        "punctuation.bracket": muted,
        "punctuation.delimiter": muted,
        "punctuation.special": muted,
        "string": string,
        "string.escape": kw,
        "string.regex": string,
        "string.special": string,
        "string.special.symbol": string,
        "tag": muted,
        "type": cls,
        "variable": plain,
        "variable.special": kw,
        "variant": cls,
    }))
    .expect("syntax colours deserialize")
}

pub fn highlight_theme(p: &Palette) -> HighlightTheme {
    let base = if p.dark {
        HighlightTheme::default_dark()
    } else {
        HighlightTheme::default_light()
    };
    let mut theme = (*base).clone();
    theme.style.syntax = syntax_colors(p);
    theme
}

pub fn icon(name: IconName, size: Pixels) -> Icon {
    Icon::new(name).size(size).flex_shrink_0()
}

pub fn is_dark(choice: ThemeChoice, appearance: WindowAppearance) -> bool {
    match choice {
        ThemeChoice::Light => false,
        ThemeChoice::Dark => true,
        ThemeChoice::System => matches!(
            appearance,
            WindowAppearance::Dark | WindowAppearance::VibrantDark
        ),
    }
}

/// The palette in use, rebuilt by [`apply`].
pub struct ActiveTokens {
    pub choice: ThemeChoice,
    pub palette: Palette,
}

impl Global for ActiveTokens {}

/// The palette in use (dark before [`apply`] has run).
pub fn tokens(cx: &App) -> Palette {
    cx.try_global::<ActiveTokens>()
        .map_or_else(Palette::dark, |t| t.palette)
}

pub fn choice(cx: &App) -> ThemeChoice {
    cx.try_global::<ActiveTokens>()
        .map_or(ThemeChoice::System, |t| t.choice)
}

/// Applies `choice` (against the window's appearance) to the gpui-kit theme and [`tokens`].
pub fn apply(choice: ThemeChoice, mono_font_size: f32, window: &mut Window, cx: &mut App) {
    let palette = *Tokens::new().for_choice(choice, window.appearance());
    let mode = if palette.dark {
        ThemeMode::Dark
    } else {
        ThemeMode::Light
    };
    Theme::change(mode, Some(window), cx);
    Theme::update(cx, |theme| {
        theme.font_size = UI_TEXT;
        theme.mono_font_size = px(mono_font_size);
        theme.radius = RADIUS;
        theme.radius_lg = RADIUS_POPOVER;
        let p = palette;
        let c = &mut theme.colors;
        c.background = p.bg;
        c.foreground = p.fg;
        c.border = p.border;
        c.input = p.border_strong;
        c.muted = p.surface_2;
        c.muted_foreground = p.muted;
        c.title_bar = p.surface;
        c.title_bar_border = p.border;
        c.status_bar = p.surface;
        c.status_bar_border = p.border;
        c.tab_bar = p.surface;
        c.popover = p.surface;
        c.popover_foreground = p.fg;
        c.accent = p.surface_3;
        c.accent_foreground = p.fg;
        c.secondary = p.surface_2;
        c.secondary_hover = p.surface_3;
        c.secondary_active = p.surface_3;
        c.secondary_foreground = p.fg;
        c.primary = p.accent;
        c.primary_hover = p.accent.opacity(0.9);
        c.primary_active = p.accent.opacity(0.8);
        c.primary_foreground = hex(0xffffff);
        c.button_primary = p.accent;
        c.button_primary_hover = p.accent.opacity(0.9);
        c.button_primary_active = p.accent.opacity(0.8);
        c.button_primary_foreground = hex(0xffffff);
        c.ring = p.accent_line;
        c.caret = p.accent_line;
        c.selection = p.sel;
        c.list_active = p.sel;
        c.list_active_border = p.accent_line;
        c.list_hover = p.surface_3;
        c.success = p.ok;
        c.warning = p.warn;
        c.danger = p.danger_fill;
        c.table_head = p.surface_2;
        c.table_head_foreground = p.muted;
        c.table_row_border = p.border;
        theme.highlight_theme = std::sync::Arc::new(highlight_theme(&p));
        c.overlay = p.scrim;
    });
    cx.set_global(ActiveTokens { choice, palette });
}

#[cfg(test)]
mod tests {
    use super::{Palette, Tokens};
    use gpui_kit::WindowAppearance;
    use tinker_core::storage::ThemeChoice;

    #[test]
    fn light_and_dark_override_the_os() {
        let tokens = Tokens::new();
        for appearance in [WindowAppearance::Dark, WindowAppearance::Light] {
            assert_eq!(
                tokens.for_choice(ThemeChoice::Light, appearance),
                &tokens.light
            );
            assert_eq!(
                tokens.for_choice(ThemeChoice::Dark, appearance),
                &tokens.dark
            );
        }
        assert_eq!(
            tokens.for_choice(ThemeChoice::System, WindowAppearance::VibrantDark),
            &tokens.dark
        );
        assert_eq!(
            tokens.for_choice(ThemeChoice::System, WindowAppearance::Light),
            &tokens.light
        );
    }

    #[test]
    fn value_colours_tint_only_numbers_bools_and_null() {
        use super::value_color;
        use tinker_core::protocol::Node;
        let p = Palette::dark();
        let string = Node::String {
            v: "x".into(),
            len: 1,
            truncated: false,
        };
        assert_eq!(value_color(&string, &p), p.fg);
        assert_eq!(value_color(&Node::Int { v: 1 }, &p), p.v_num);
        assert_eq!(value_color(&Node::Float { v: "1.5".into() }, &p), p.v_num);
        assert_eq!(value_color(&Node::Bool { v: true }, &p), p.v_bool);
        assert_eq!(value_color(&Node::Null, &p), p.v_null);
    }

    #[test]
    fn syntax_colours_cover_the_php_captures() {
        for p in [Palette::dark(), Palette::light()] {
            let colors = super::syntax_colors(&p);
            for capture in [
                "keyword",
                "type",
                "constructor",
                "string",
                "number",
                "constant.builtin",
                "comment",
                "function.method",
                "variable",
                "operator",
                "punctuation.delimiter",
            ] {
                assert!(
                    colors.style(capture).and_then(|s| s.color).is_some(),
                    "{capture}"
                );
            }
            assert_ne!(colors.style("type"), colors.style("string"));
        }
    }

    #[test]
    fn light_staging_and_number_hues_differ() {
        let light = Palette::light();
        assert_ne!(light.staging, light.v_num);
        assert_eq!(light.prod, light.danger);
    }
}
