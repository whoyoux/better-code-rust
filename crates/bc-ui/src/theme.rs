use gpui_kit::component::{Theme, ThemeMode};
use gpui_kit::{App, rgb};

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
    let color = |night, day| rgb(if dark { night } else { day }).into();
    let t = Theme::global_mut(cx);
    t.background = color(0x15181f, 0xf9fafc);
    t.foreground = color(0xecedf4, 0x202431);
    t.title_bar = color(0x11141a, 0xf1f3f8);
    t.sidebar = t.title_bar;
    t.secondary = color(0x1e222c, 0xffffff);
    t.secondary_hover = color(0x262b38, 0xe9ecf4);
    t.muted_foreground = color(0x9ca5b9, 0x596378);
    t.border = color(0x303645, 0xd7dce7);
    t.title_bar_border = t.border;
    t.primary = color(0xabb9ff, 0x4356bd);
    t.primary_foreground = color(0x141935, 0xffffff);
    t.accent = color(0x282f46, 0xe0e6ff);
    t.accent_foreground = t.primary;
    t.success = color(0x77d4b0, 0x16785a);
    cx.refresh_windows();
}
