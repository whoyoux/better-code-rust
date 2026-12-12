//! Marks that tell agents and projects apart at a glance: the agent's logo,
//! and for a project its own icon file or a coloured monogram (as in T3 Code).
use crate::theme::Palette;
use gpui_kit::*;
use std::path::{Path, PathBuf};

/// Logo asset and brand colour of an agent profile (`None`: text colour).
fn agent_logo(name: &str, p: &Palette) -> Option<(&'static str, Hsla)> {
    Some(match name {
        "Claude Code" => ("logos/claude.svg", rgb(0xd97757).into()),
        "Codex" => ("logos/openai.svg", p.text),
        "Kilo Code" => (
            "logos/kilo.svg",
            if p.dark { rgb(0xf8f676).into() } else { p.text },
        ),
        _ => return None,
    })
}

pub fn agent_mark(name: &str, size: f32, p: &Palette) -> AnyElement {
    match agent_logo(name, p) {
        Some((path, color)) => svg()
            .path(path)
            .flex_shrink_0()
            .size(px(size))
            .text_color(color)
            .into_any_element(),
        None => div().size(px(size)).into_any_element(),
    }
}

/// Up to two initials: "better-code-rust" → "BC", "website" → "W".
pub fn monogram(name: &str) -> String {
    let mut words: Vec<String> = Vec::new();
    let mut word = String::new();
    let mut previous_lower = false;
    for c in name.chars() {
        let boundary = !c.is_alphanumeric() || (c.is_uppercase() && previous_lower);
        if boundary && !word.is_empty() {
            words.push(std::mem::take(&mut word));
        }
        if c.is_alphanumeric() {
            word.push(c);
        }
        previous_lower = c.is_lowercase();
    }
    if !word.is_empty() {
        words.push(word);
    }
    let initials: String = words
        .iter()
        .take(2)
        .filter_map(|w| w.chars().next())
        .flat_map(char::to_uppercase)
        .collect();
    if initials.is_empty() {
        "?".into()
    } else {
        initials
    }
}

/// Tailwind 400 (dark) and 600 (light) shades, the set T3 Code picks from.
const COLORS: [(u32, u32); 18] = [
    (0x9ca3af, 0x4b5563),
    (0xf87171, 0xdc2626),
    (0xfb923c, 0xea580c),
    (0xfbbf24, 0xd97706),
    (0xfacc15, 0xca8a04),
    (0xa3e635, 0x65a30d),
    (0x4ade80, 0x16a34a),
    (0x34d399, 0x059669),
    (0x2dd4bf, 0x0d9488),
    (0x22d3ee, 0x0891b2),
    (0x38bdf8, 0x0284c7),
    (0x60a5fa, 0x2563eb),
    (0x818cf8, 0x4f46e5),
    (0xa78bfa, 0x7c3aed),
    (0xc084fc, 0x9333ea),
    (0xe879f9, 0xc026d3),
    (0xf472b6, 0xdb2777),
    (0xfb7185, 0xe11d48),
];

/// Stable colour for a project name, so it looks the same every time.
pub fn project_color(name: &str, dark: bool) -> Hsla {
    let seed = name.trim().to_lowercase();
    let seed = if seed.is_empty() {
        "project".into()
    } else {
        seed
    };
    let index = seed
        .chars()
        .fold(0usize, |i, c| (i * 31 + c as usize) % COLORS.len());
    let (light_shade, dark_shade) = (COLORS[index].1, COLORS[index].0);
    rgb(if dark { dark_shade } else { light_shade }).into()
}

/// Icon files a project commonly ships, checked in this order.
const ICON_FILES: [&str; 24] = [
    "favicon.svg",
    "favicon.png",
    "favicon.ico",
    "icon.svg",
    "icon.png",
    "logo.svg",
    "logo.png",
    "public/favicon.svg",
    "public/favicon.png",
    "public/favicon.ico",
    "public/icon.svg",
    "public/icon.png",
    "public/logo.svg",
    "public/logo.png",
    "static/favicon.svg",
    "static/favicon.png",
    "static/favicon.ico",
    "app/icon.svg",
    "app/icon.png",
    "app/favicon.ico",
    "src/app/icon.svg",
    "src/app/icon.png",
    "src/app/favicon.ico",
    "assets/logo.png",
];

/// The project's own icon, if it has a small one in a usual place.
pub fn find_project_icon(project: &Path) -> Option<PathBuf> {
    ICON_FILES.iter().map(|f| project.join(f)).find(|path| {
        std::fs::metadata(path).is_ok_and(|m| m.is_file() && m.len() > 0 && m.len() < 1 << 20)
    })
}

/// Square tile with the project's initials on a tint of its colour.
pub fn monogram_tile(name: &str, size: f32, mono: SharedString, dark: bool) -> Div {
    let color = project_color(name, dark);
    let text = monogram(name);
    let font = if text.chars().count() > 1 {
        size * 0.5
    } else {
        size * 0.62
    };
    div()
        .flex()
        .flex_shrink_0()
        .items_center()
        .justify_center()
        .size(px(size))
        .rounded(px(size * 0.25))
        .bg(color.opacity(if dark { 0.2 } else { 0.14 }))
        .text_color(color)
        .font_family(mono)
        .text_size(px(font))
        .line_height(px(size))
        .font_weight(FontWeight::BOLD)
        .child(text)
}

/// The project's icon file, or its monogram when it has none (or it fails to load).
pub fn project_mark(
    name: &str,
    icon: Option<PathBuf>,
    size: f32,
    mono: SharedString,
    dark: bool,
) -> AnyElement {
    match icon {
        Some(path) => {
            let name = name.to_owned();
            img(path)
                .flex_shrink_0()
                .size(px(size))
                .rounded(px(size * 0.25))
                .object_fit(ObjectFit::Contain)
                .with_fallback(move || {
                    monogram_tile(&name, size, mono.clone(), dark).into_any_element()
                })
                .into_any_element()
        }
        None => monogram_tile(name, size, mono, dark).into_any_element(),
    }
}

#[cfg(test)]
mod tests {
    use super::{monogram, project_color};

    #[test]
    fn monograms() {
        assert_eq!(monogram("better-code-rust"), "BC");
        assert_eq!(monogram("website"), "W");
        assert_eq!(monogram("myApp"), "MA");
        assert_eq!(monogram("zażółć gęślą"), "ZG");
        assert_eq!(monogram("__"), "?");
    }

    #[test]
    fn colours_are_stable() {
        assert_eq!(
            project_color("better-code-rust", true),
            project_color("Better-Code-Rust ", true)
        );
    }
}
