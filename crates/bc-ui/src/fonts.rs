//! Default typography, after T3 Code (`apps/web/src/index.css`):
//!
//! - `--font-sans: -apple-system, BlinkMacSystemFont, "Inter Variable", "Segoe UI", system-ui`.
//!   T3 bundles Inter, so it is the interface font everywhere except macOS.
//! - `--font-mono: ui-monospace, "SF Mono", "SFMono-Regular", Menlo, Consolas, "Liberation Mono", monospace`.
//!
//! GPUI takes one family name, so the code font is the first installed
//! family of that stack. A theme's `font.family` and `mono_font.family` win.
use std::borrow::Cow;

use gpui_kit::{App, Global, SharedString};

/// Inter 4.1 text cut, SIL Open Font License (`fonts/OFL.txt`). The weights
/// are the ones the UI asks for, with italic for Markdown emphasis.
const INTER: [&[u8]; 5] = [
    include_bytes!("../fonts/Inter-Regular.ttf"),
    include_bytes!("../fonts/Inter-Italic.ttf"),
    include_bytes!("../fonts/Inter-Medium.ttf"),
    include_bytes!("../fonts/Inter-SemiBold.ttf"),
    include_bytes!("../fonts/Inter-Bold.ttf"),
];

const SANS: &str = if cfg!(target_os = "macos") {
    ".SystemUIFont"
} else {
    "Inter"
};

const MONO: [&str; 5] = [
    "SF Mono",
    "SFMono-Regular",
    "Menlo",
    "Consolas",
    "Liberation Mono",
];

/// `monospace` of the stack, for systems with none of the named families.
const MONO_FALLBACK: &str = if cfg!(target_os = "macos") {
    "Menlo"
} else if cfg!(windows) {
    "Consolas"
} else {
    "DejaVu Sans Mono"
};

#[derive(Clone)]
pub(crate) struct Defaults {
    pub sans: SharedString,
    pub mono: SharedString,
}

impl Global for Defaults {}

/// Registers the bundled fonts and picks the defaults once per launch.
pub(crate) fn install(cx: &mut App) {
    let fonts = INTER.iter().map(|bytes| Cow::Borrowed(*bytes)).collect();
    let sans = match cx.text_system().add_fonts(fonts) {
        Ok(()) => SANS,
        // Unreachable with valid embedded files; keep a readable system font.
        Err(_) if cfg!(windows) => "Segoe UI",
        Err(_) => SANS,
    };
    let installed = cx.text_system().all_font_names();
    cx.set_global(Defaults {
        sans: sans.into(),
        mono: mono(&installed).into(),
    });
}

pub(crate) fn defaults(cx: &App) -> &Defaults {
    cx.global::<Defaults>()
}

fn mono(installed: &[String]) -> &'static str {
    MONO.into_iter()
        .find(|name| installed.iter().any(|family| family == name))
        .unwrap_or(MONO_FALLBACK)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn names(list: &[&str]) -> Vec<String> {
        list.iter().map(|name| name.to_string()).collect()
    }

    #[test]
    fn code_font_follows_the_t3_stack_order() {
        assert_eq!(mono(&names(&["Consolas", "Menlo"])), "Menlo");
        assert_eq!(mono(&names(&["Arial", "Consolas"])), "Consolas");
        assert_eq!(
            mono(&names(&["DejaVu Sans Mono", "Liberation Mono"])),
            "Liberation Mono"
        );
        assert_eq!(mono(&names(&["SF Mono", "Menlo"])), "SF Mono");
    }

    #[test]
    fn code_font_falls_back_to_the_platform_monospace() {
        assert_eq!(mono(&names(&["Arial"])), MONO_FALLBACK);
    }

    #[test]
    fn bundled_inter_files_are_fonts() {
        for bytes in INTER {
            assert_eq!(&bytes[..4], &[0, 1, 0, 0], "TrueType header");
        }
    }
}
