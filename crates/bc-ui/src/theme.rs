//! App palette in semantic roles (canvas, card, message surface, …), modelled
//! on T3 Code's dark and light tokens. Views read [`Palette`]; [`apply`] also
//! maps it onto GPUI Kit's theme so built-in controls match. A user theme only
//! has to provide another `Palette`.
use gpui_kit::component::{Theme, ThemeMode};
use gpui_kit::{App, Global, Hsla, px, rgb, rgba};

#[derive(Clone, Debug)]
pub struct Palette {
    pub dark: bool,
    /// Window and conversation background.
    pub canvas: Hsla,
    pub sidebar: Hsla,
    /// Composer, cards, popovers.
    pub card: Hsla,
    /// User message bubble.
    pub message_surface: Hsla,
    pub code_background: Hsla,
    pub text: Hsla,
    pub text_muted: Hsla,
    /// Row metadata such as times, a step below muted text.
    pub secondary_label: Hsla,
    pub border: Hsla,
    pub input: Hsla,
    /// Faint fill for chips and quiet controls.
    pub control: Hsla,
    pub control_hover: Hsla,
    pub row_hover: Hsla,
    pub row_selected: Hsla,
    pub accent: Hsla,
    pub accent_foreground: Hsla,
    pub accent_hover: Hsla,
    pub error: Hsla,
    pub error_foreground: Hsla,
    pub warning: Hsla,
    pub warning_foreground: Hsla,
    pub warning_surface: Hsla,
    pub success: Hsla,
    pub success_foreground: Hsla,
}

impl Global for Palette {}

fn hex(value: u32) -> Hsla {
    rgb(value).into()
}

/// White (dark) or black (light) at `percent` opacity.
fn ink(dark: bool, percent: u32) -> Hsla {
    let alpha = percent * 255 / 100;
    rgba(if dark { 0xffffff00 } else { 0x00000000 } | alpha).into()
}

impl Palette {
    /// T3 Code dark: true black canvas, raised `#111` surfaces, hairline borders.
    pub fn dark() -> Self {
        let accent = hex(0x346bf1);
        Self {
            dark: true,
            canvas: hex(0x000000),
            sidebar: hex(0x000000),
            card: hex(0x111111),
            message_surface: hex(0x1e1e1e),
            code_background: hex(0x0f0f0f),
            text: hex(0xf1f3f7),
            text_muted: hex(0xa3a3a3),
            secondary_label: hex(0x8f8f8f),
            border: ink(true, 8),
            input: ink(true, 11),
            control: ink(true, 4),
            control_hover: ink(true, 8),
            row_hover: ink(true, 8),
            row_selected: ink(true, 7),
            accent,
            accent_foreground: hex(0xffffff),
            accent_hover: hex(0x2f60d9),
            error: hex(0xfb4149),
            error_foreground: hex(0xff6467),
            warning: hex(0xfe9a00),
            warning_foreground: hex(0xffb900),
            warning_surface: rgba(0xfe9a0029).into(),
            success: hex(0x00bc7d),
            success_foreground: hex(0x00d492),
        }
    }

    /// T3 Code light: zinc surfaces on a near-white canvas.
    pub fn light() -> Self {
        let accent = hex(0x1b4ed8);
        Self {
            dark: false,
            canvas: hex(0xfcfcfc),
            sidebar: hex(0xfafafa),
            card: hex(0xffffff),
            message_surface: hex(0xebebed),
            code_background: hex(0xf7f7f8),
            text: hex(0x18181b),
            text_muted: hex(0x71717b),
            secondary_label: hex(0x71717b),
            border: hex(0xe4e4e7),
            input: hex(0xd4d4d8),
            control: hex(0xf4f4f5),
            control_hover: hex(0xe4e4e7),
            row_hover: ink(false, 4),
            row_selected: hex(0xffffff),
            accent,
            accent_foreground: hex(0xffffff),
            accent_hover: hex(0x1945c2),
            error: hex(0xfb2c36),
            error_foreground: hex(0xc10007),
            warning: hex(0xfe9a00),
            warning_foreground: hex(0xbb4d00),
            warning_surface: rgba(0xfe9a0014).into(),
            success: hex(0x00bc7d),
            success_foreground: hex(0x007a55),
        }
    }
}

pub fn palette(cx: &App) -> &Palette {
    cx.global::<Palette>()
}

pub fn apply(dark: bool, cx: &mut App) {
    Theme::change(
        if dark {
            ThemeMode::Dark
        } else {
            ThemeMode::Light
        },
        None,
        cx,
    );
    let p = if dark {
        Palette::dark()
    } else {
        Palette::light()
    };
    // `update` (not `global_mut`) so component tokens, such as primary
    // buttons, and the text view defaults follow the new colors.
    Theme::update(cx, |t| {
        t.font_family = if cfg!(target_os = "macos") {
            ".SystemUIFont"
        } else if cfg!(windows) {
            "Segoe UI"
        } else {
            "Inter"
        }
        .into();
        t.mono_font_family = if cfg!(target_os = "macos") {
            "Menlo"
        } else if cfg!(windows) {
            "Consolas"
        } else {
            "DejaVu Sans Mono"
        }
        .into();
        t.font_size = px(14.);
        t.mono_font_size = px(13.);
        t.radius = px(8.);
        t.radius_lg = px(12.);
        t.shadow = false;

        t.background = p.canvas;
        t.foreground = p.text;
        t.border = p.border;
        t.input = p.input;
        t.ring = p.accent;
        t.caret = p.text;
        t.selection = p.accent.opacity(0.35);
        t.title_bar = p.canvas;
        t.title_bar_border = p.border;
        t.window_border = p.border;
        t.sidebar = p.sidebar;
        t.sidebar_foreground = p.text;
        t.sidebar_border = p.border;
        t.sidebar_accent = p.row_selected;
        t.sidebar_accent_foreground = p.text;
        t.popover = p.card;
        t.popover_foreground = p.text;
        t.muted = p.control;
        t.muted_foreground = p.text_muted;
        t.secondary = p.control;
        t.secondary_hover = p.control_hover;
        t.secondary_active = p.control_hover;
        t.secondary_foreground = p.text;
        t.accent = p.control_hover;
        t.accent_foreground = p.text;
        t.list_hover = p.row_hover;
        t.list_active = p.row_selected;
        t.primary = p.accent;
        t.primary_hover = p.accent_hover;
        t.primary_active = p.accent_hover;
        t.primary_foreground = p.accent_foreground;
        t.button_primary = p.accent;
        t.button_primary_hover = p.accent_hover;
        t.button_primary_active = p.accent_hover;
        t.button_primary_foreground = p.accent_foreground;
        t.danger = p.error;
        t.danger_foreground = p.accent_foreground;
        t.warning = p.warning;
        t.success = p.success;
        t.link = p.accent;
        t.scrollbar = gpui_kit::transparent_black();
        t.scrollbar_thumb = ink(dark, 14);
        t.scrollbar_thumb_hover = ink(dark, 24);
    });
    cx.set_global(p);
    cx.refresh_windows();
}
