//! Translate the resolved theme to the same colors in custom views and GPUI controls.
use bc_engine::ColorMode;
use bc_theme::{Appearance, ThemeStore, Token};

use crate::fonts::{self, Defaults};
use gpui_kit::component::{Theme, ThemeMode};
use std::path::Path;

use gpui_kit::{App, Global, Hsla, WindowAppearance, px, rgba};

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
    pub error: Hsla,
    pub error_foreground: Hsla,
    pub warning: Hsla,
    pub warning_foreground: Hsla,
    pub warning_surface: Hsla,
    pub success: Hsla,
    pub success_foreground: Hsla,
    /// Colors of code, by `code::Kind`.
    pub syntax: crate::code::Syntax,
    /// The colors of programs in the terminal.
    pub ansi: [Hsla; 16],
    pub diff_added: Hsla,
    pub diff_removed: Hsla,
    /// Behind the text of an open file.
    pub editor: Hsla,
    pub line_number: Hsla,
    pub active_line_number: Hsla,
}

impl Global for Palette {}

struct Themes(ThemeStore);
impl Global for Themes {}

/// The result of reading the theme files again.
pub struct Reloaded {
    pub themes: ThemeStore,
    /// Messages naming the file and field, shown in Settings.
    pub problems: Vec<String>,
    /// The other settings in the file. `None` keeps the one in effect.
    pub language: Option<bc_i18n::Lang>,
    pub update_mode: Option<bc_engine::UpdateMode>,
    pub notifications: Option<bool>,
    pub notification_titles: Option<bool>,
    pub agents: Option<bc_engine::defaults::UserPicks>,
}

/// Changes of the settings and theme files, for as long as it is kept.
pub struct Watching {
    pub changes: futures::channel::mpsc::UnboundedReceiver<()>,
    pub _guard: Box<dyn std::any::Any + Send>,
}

/// A theme of VS Code that was saved and chosen.
pub struct ImportedTheme {
    pub themes: ThemeStore,
    pub appearance: Appearance,
    pub name: String,
}

/// The files behind the theme picker. The application implements it, so the
/// interface knows no paths. The calls block and run off the UI thread.
pub trait ThemeFiles: Send + Sync {
    /// Reads `settings.json` and the theme files again, starting from
    /// `current`. What is broken is reported and keeps its last good palette.
    fn reload(&self, current: ThemeStore) -> Reloaded;
    /// Tells when to reload. `None` when the system cannot tell.
    fn watch(&self) -> Option<Watching>;
    /// Stores the theme chosen for one appearance, keeping other settings.
    fn save(&self, appearance: Appearance, id: &str) -> Result<(), String>;
    /// Reads a VS Code theme, saves it as one of ours and chooses it. On error
    /// nothing changes.
    fn import(&self, current: ThemeStore, file: &Path) -> Result<ImportedTheme, String>;
}

pub(crate) fn store(cx: &App) -> &ThemeStore {
    &cx.global::<Themes>().0
}

/// Uses `themes` from now on and repaints the window in the current mode.
pub(crate) fn replace(themes: ThemeStore, cx: &mut App) {
    let dark = palette(cx).dark;
    cx.set_global(Themes(themes));
    apply(dark, cx);
}

/// Colors of a theme as it would look, for the picker.
pub(crate) fn preview(themes: &ThemeStore, id: &str) -> Option<Palette> {
    themes.preview(id).ok().map(|source| resolve(&source))
}

pub fn install(themes: &ThemeStore, cx: &mut App) {
    fonts::install(cx);
    cx.set_global(Themes(themes.clone()));
}

pub fn palette(cx: &App) -> &Palette {
    cx.global::<Palette>()
}

fn resolve(source: &bc_theme::Palette) -> Palette {
    let color = |token| rgba(source.color(token).rgba()).into();
    Palette {
        dark: source.appearance() == Appearance::Dark,
        canvas: color(Token::Background),
        sidebar: color(Token::SidebarBackground),
        card: color(Token::PopoverBackground),
        message_surface: color(Token::ChatUserBackground),
        code_background: color(Token::CodeBackground),
        text: color(Token::Foreground),
        text_muted: color(Token::MutedForeground),
        secondary_label: color(Token::TextSecondary),
        border: color(Token::Border),
        input: color(Token::InputBorder),
        control: color(Token::MutedBackground),
        control_hover: color(Token::SecondaryHoverBackground),
        row_hover: color(Token::ListHoverBackground),
        row_selected: color(Token::ListActiveBackground),
        accent: color(Token::PrimaryBackground),
        accent_foreground: color(Token::PrimaryForeground),
        error: color(Token::DangerBackground),
        error_foreground: color(Token::StatusErrorForeground),
        warning: color(Token::WarningBackground),
        warning_foreground: color(Token::StatusWarningForeground),
        warning_surface: color(Token::StatusWarningBackground),
        success: color(Token::SuccessBackground),
        success_foreground: color(Token::StatusSuccessForeground),
        syntax: crate::code::Kind::TOKENS.map(color),
        ansi: [
            Token::AnsiBlack,
            Token::AnsiRed,
            Token::AnsiGreen,
            Token::AnsiYellow,
            Token::AnsiBlue,
            Token::AnsiMagenta,
            Token::AnsiCyan,
            Token::AnsiWhite,
            Token::AnsiBrightBlack,
            Token::AnsiBrightRed,
            Token::AnsiBrightGreen,
            Token::AnsiBrightYellow,
            Token::AnsiBrightBlue,
            Token::AnsiBrightMagenta,
            Token::AnsiBrightCyan,
            Token::AnsiBrightWhite,
        ]
        .map(color),
        diff_added: color(Token::DiffAddedBackground),
        diff_removed: color(Token::DiffRemovedBackground),
        editor: color(Token::EditorBackground),
        line_number: color(Token::EditorLineNumber),
        active_line_number: color(Token::EditorActiveLineNumber),
    }
}

/// Applies the light or dark palette that `mode` asks for, given the system's.
pub fn follow(mode: ColorMode, system: WindowAppearance, cx: &mut App) {
    apply(is_dark(mode, system), cx);
}

fn is_dark(mode: ColorMode, system: WindowAppearance) -> bool {
    match mode {
        ColorMode::System => matches!(
            system,
            WindowAppearance::Dark | WindowAppearance::VibrantDark
        ),
        ColorMode::Light => false,
        ColorMode::Dark => true,
    }
}

pub fn apply(dark: bool, cx: &mut App) {
    let appearance = if dark {
        Appearance::Dark
    } else {
        Appearance::Light
    };
    let source = cx.global::<Themes>().0.palette(appearance).clone();
    Theme::change(
        if dark {
            ThemeMode::Dark
        } else {
            ThemeMode::Light
        },
        None,
        cx,
    );
    let defaults = fonts::defaults(cx).clone();
    Theme::update(cx, |theme| configure(theme, &source, &defaults));
    cx.set_global(resolve(&source));
    crate::code::give(cx);
    cx.refresh_windows();
}

fn configure(t: &mut Theme, source: &bc_theme::Palette, defaults: &Defaults) {
    let fonts = source.typography();
    t.font_family = fonts
        .font_family
        .clone()
        .map(Into::into)
        .unwrap_or_else(|| defaults.sans.clone());
    t.mono_font_family = fonts
        .mono_font_family
        .clone()
        .map(Into::into)
        .unwrap_or_else(|| defaults.mono.clone());
    t.font_size = px(fonts.font_size);
    t.mono_font_size = px(fonts.mono_font_size);
    t.radius = px(8.);
    t.radius_lg = px(12.);
    t.shadow = false;
    let color = |token| Hsla::from(rgba(source.color(token).rgba()));
    t.background = color(Token::Background);
    t.foreground = color(Token::Foreground);
    t.border = color(Token::Border);
    t.input = color(Token::InputBorder);
    t.ring = color(Token::Ring);
    t.caret = color(Token::Caret);
    t.selection = color(Token::SelectionBackground);
    t.title_bar = color(Token::TitleBarBackground);
    t.title_bar_border = color(Token::TitleBarBorder);
    t.window_border = color(Token::WindowBorder);
    t.sidebar = color(Token::SidebarBackground);
    t.sidebar_foreground = color(Token::SidebarForeground);
    t.sidebar_border = color(Token::SidebarBorder);
    t.sidebar_accent = color(Token::SidebarAccentBackground);
    t.sidebar_accent_foreground = color(Token::SidebarAccentForeground);
    t.popover = color(Token::PopoverBackground);
    t.popover_foreground = color(Token::PopoverForeground);
    t.muted = color(Token::MutedBackground);
    t.muted_foreground = color(Token::MutedForeground);
    t.secondary = color(Token::SecondaryBackground);
    t.secondary_hover = color(Token::SecondaryHoverBackground);
    t.secondary_active = color(Token::SecondaryActiveBackground);
    t.secondary_foreground = color(Token::SecondaryForeground);
    t.accent = color(Token::AccentBackground);
    t.accent_foreground = color(Token::AccentForeground);
    t.list_hover = color(Token::ListHoverBackground);
    t.list_active = color(Token::ListActiveBackground);
    t.primary = color(Token::PrimaryBackground);
    t.primary_hover = color(Token::PrimaryHoverBackground);
    t.primary_active = color(Token::PrimaryActiveBackground);
    t.primary_foreground = color(Token::PrimaryForeground);
    t.button_primary = color(Token::ButtonPrimaryBackground);
    t.button_primary_hover = color(Token::ButtonPrimaryHoverBackground);
    t.button_primary_active = color(Token::ButtonPrimaryActiveBackground);
    t.button_primary_foreground = color(Token::ButtonPrimaryForeground);
    t.button_foreground = color(Token::Foreground);
    t.button_secondary_foreground = color(Token::SecondaryForeground);
    t.danger = color(Token::DangerBackground);
    t.danger_hover = t.danger.opacity(0.9);
    t.danger_active = t.danger.opacity(0.8);
    t.button_danger = t.danger.opacity(0.2);
    t.button_danger_hover = t.danger.opacity(0.3);
    t.button_danger_active = t.danger.opacity(0.4);
    t.button_danger_foreground = color(Token::StatusErrorForeground);
    t.danger_foreground = color(Token::DangerForeground);
    t.warning = color(Token::WarningBackground);
    t.success = color(Token::SuccessBackground);
    t.link = color(Token::Link);
    t.link_hover = t.link;
    t.link_active = t.link;
    t.switch = color(Token::Foreground).opacity(0.22);
    t.switch_thumb = color(Token::PrimaryForeground);
    t.scrollbar = color(Token::ScrollbarBackground);
    t.scrollbar_thumb = color(Token::ScrollbarThumb);
    t.scrollbar_thumb_hover = color(Token::ScrollbarThumbHover);
    let editor = &mut std::sync::Arc::make_mut(&mut t.highlight_theme).style;
    editor.editor_background = Some(color(Token::EditorBackground));
    editor.editor_gutter_background = None;
    editor.editor_foreground = Some(color(Token::Foreground));
    editor.editor_active_line = Some(color(Token::EditorActiveLineBackground));
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_the_system_mode_follows_the_system() {
        use WindowAppearance::{Dark, Light, VibrantDark};
        assert!(is_dark(ColorMode::System, VibrantDark));
        assert!(!is_dark(ColorMode::System, Light));
        assert!(!is_dark(ColorMode::Light, Dark));
        assert!(is_dark(ColorMode::Dark, Light));
    }

    #[test]
    fn primary_override_reaches_both_gpui_buttons_and_views() {
        let mut themes = ThemeStore::new();
        themes.set_overrides(
            bc_theme::Overrides::parse(r##"{"primary.background":"#7051d5"}"##).unwrap(),
        );
        for mode in [Appearance::Dark, Appearance::Light] {
            let source = themes.palette(mode);
            let mut theme = Theme::default();
            configure(&mut theme, source, &defaults());
            let expected = Hsla::from(rgba(0x7051d5ff));
            assert_eq!(theme.button_primary, expected);
            assert_eq!(theme.ring, expected);
            assert_eq!(resolve(source).accent, expected);
        }
    }

    fn defaults() -> Defaults {
        Defaults {
            sans: "Inter".into(),
            mono: "Consolas".into(),
        }
    }

    #[test]
    fn t3_defaults_apply_without_theme_fonts() {
        let themes = ThemeStore::new();
        let mut theme = Theme::default();
        configure(&mut theme, themes.palette(Appearance::Dark), &defaults());
        assert_eq!(theme.font_family.as_ref(), "Inter");
        assert_eq!(theme.mono_font_family.as_ref(), "Consolas");
        assert_eq!(theme.font_size, px(14.));
        assert_eq!(theme.mono_font_size, px(13.));
    }
}
