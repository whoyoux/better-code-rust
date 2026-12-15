//! The themes of VS Code the application contains (SET-09b).
use bc_theme::vscode::{Part, import};
use bc_theme::{Appearance, Color, Source, ThemeStore, Token, parse_json};
use std::collections::BTreeSet;
use std::path::{Path, PathBuf};

const THEMES: [(&str, &str, &str); 10] = [
    (
        "catppuccin-latte",
        "Catppuccin Latte",
        "catppuccin/latte.json",
    ),
    (
        "catppuccin-mocha",
        "Catppuccin Mocha",
        "catppuccin/mocha.json",
    ),
    ("dark-modern", "Dark Modern", "vscode/dark_modern.json"),
    ("dracula", "Dracula", "dracula/dracula.json"),
    ("github-dark", "GitHub Dark", "github/dark-default.json"),
    ("github-light", "GitHub Light", "github/light-default.json"),
    ("light-modern", "Light Modern", "vscode/light_modern.json"),
    ("nord", "Nord", "nord/nord-color-theme.json"),
    (
        "one-dark-pro",
        "One Dark Pro",
        "one-dark-pro/OneDark-Pro.json",
    ),
    (
        "tokyo-night",
        "Tokyo Night",
        "tokyo-night/tokyo-night-color-theme.json",
    ),
];

fn folder() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("themes")
}

fn read(path: &Path) -> String {
    std::fs::read_to_string(path)
        .unwrap_or_else(|e| panic!("{}: {e}", path.display()))
        .replace('\r', "")
}

/// The theme in our format, under its own id and the name shown in Settings.
fn converted(id: &str, name: &str, original: &str) -> String {
    let mut file = folder().join("vscode").join(original);
    let mut parts = Vec::new();
    loop {
        let part = Part::parse(original, &read(&file)).expect("a theme");
        let include = part.include().map(|next| file.with_file_name(next));
        parts.push(part);
        match include {
            Some(next) => file = next,
            None => break,
        }
    }
    let theme = import(&parts, name).expect("a theme");
    let json = theme.json.replacen(
        &format!("\"id\": \"{}\"", theme.id),
        &format!("\"id\": \"{id}\""),
        1,
    );
    json.replacen(
        &format!("\"name\": \"{}\"", theme.name),
        &format!("\"name\": \"{name}\""),
        1,
    )
}

/// After a change of the import or of an original run this with
/// `BC_WRITE_THEMES=1` and look at the result in the window.
#[test]
fn the_bundled_themes_are_what_the_import_gives() {
    let mut outdated = Vec::new();
    for (id, name, original) in THEMES {
        let json = converted(id, name, original);
        let path = folder().join("builtin").join(format!("{id}.json"));
        if std::env::var_os("BC_WRITE_THEMES").is_some() {
            std::fs::write(&path, &json).expect("the theme is written");
        }
        // Another crate in the build can change the order of the fields.
        let value = |text: &str| parse_json(id, text).expect("JSON");
        if value(&read(&path)) != value(&json) {
            outdated.push(id);
        }
        // A copy works as a theme of the user.
        let problems = ThemeStore::new().reload([Source::new(id, json)]);
        assert!(problems.is_empty(), "{problems:?}");
    }
    assert!(outdated.is_empty(), "outdated: {outdated:?}");
}

#[test]
fn every_bundled_theme_can_be_chosen_and_extended() {
    let mut store = ThemeStore::new();
    let names: BTreeSet<_> = store
        .themes()
        .map(|info| (info.id.clone(), info.name.clone()))
        .collect();
    assert_eq!(names.len(), 2 + THEMES.len());
    for (id, name, _) in THEMES {
        assert!(names.contains(&(format!("builtin.{id}"), name.into())));
    }
    store
        .select(Appearance::Dark, "builtin.nord")
        .expect("a dark theme");
    store
        .select(Appearance::Light, "builtin.catppuccin-latte")
        .expect("a light theme");
    let nord = store.palette(Appearance::Dark).clone();
    let mine = r##"{"version":1,"id":"mine","name":"Mine","extends":"builtin.nord",
        "tokens":{"foreground":"#ffffff"}}"##;
    assert!(store.reload([Source::new("mine.json", mine)]).is_empty());
    let mine = store.preview("mine").expect("a theme");
    assert_eq!(mine.color(Token::Foreground).to_string(), "#ffffff");
    assert_eq!(
        mine.color(Token::SidebarBackground),
        nord.color(Token::SidebarBackground)
    );
}

fn channels(color: Color) -> [f64; 4] {
    color
        .rgba()
        .to_be_bytes()
        .map(|byte| f64::from(byte) / 255.)
}

fn over(top: Color, below: [f64; 4]) -> [f64; 4] {
    let [r, g, b, a] = channels(top);
    let mix = |t: f64, b: f64| t * a + b * (1. - a);
    [mix(r, below[0]), mix(g, below[1]), mix(b, below[2]), 1.]
}

/// WCAG 2 contrast ratio.
fn contrast(a: [f64; 4], b: [f64; 4]) -> f64 {
    let luminance = |color: [f64; 4]| {
        let [r, g, b, _] = color.map(|c| {
            if c <= 0.04045 {
                c / 12.92
            } else {
                ((c + 0.055) / 1.055).powf(2.4)
            }
        });
        0.2126 * r + 0.7152 * g + 0.0722 * b
    };
    let (a, b) = (luminance(a), luminance(b));
    (a.max(b) + 0.05) / (a.min(b) + 0.05)
}

#[test]
fn text_is_readable_in_every_bundled_theme() {
    use Token::*;
    let pairs = [
        (Foreground, Background, 4.5),
        (Foreground, SidebarBackground, 4.5),
        (Foreground, PopoverBackground, 4.5),
        (Foreground, ChatUserBackground, 4.5),
        (Foreground, EditorBackground, 4.5),
        (MutedForeground, Background, 3.),
        (TextSecondary, SidebarBackground, 3.),
        (PrimaryForeground, PrimaryBackground, 3.),
        (StatusErrorForeground, Background, 3.),
        (StatusWarningForeground, StatusWarningBackground, 3.),
        (StatusSuccessForeground, Background, 3.),
        // The authors choose these: the green of Catppuccin Latte has 2.75.
        (SyntaxKeyword, CodeBackground, 2.5),
        (SyntaxString, CodeBackground, 2.5),
        (SyntaxFunction, CodeBackground, 2.5),
        (Foreground, DiffAddedBackground, 4.5),
        (Foreground, DiffRemovedBackground, 4.5),
    ];
    let store = ThemeStore::new();
    let mut weak = Vec::new();
    for info in store.themes() {
        let palette = store.preview(&info.id).expect("a theme");
        let canvas = channels(palette.color(Background));
        for (text, behind, least) in pairs {
            let behind_color = over(palette.color(behind), canvas);
            let ratio = contrast(over(palette.color(text), behind_color), behind_color);
            if ratio < least {
                weak.push(format!(
                    "{}: {} on {} is {ratio:.2}",
                    info.id,
                    text.name(),
                    behind.name()
                ));
            }
        }
    }
    assert!(weak.is_empty(), "{}", weak.join("\n"));
}

#[test]
fn the_originals_come_with_their_licenses() {
    let text = read(&folder().join("vscode/LICENSES.txt"));
    let listed = read(&folder().join("vscode/README.md"));
    for (_, _, original) in THEMES {
        assert!(listed.contains(&format!("`{original}`")), "{original}");
    }
    let projects = std::fs::read_dir(folder().join("vscode"))
        .expect("the originals")
        .filter(|entry| entry.as_ref().is_ok_and(|e| e.path().is_dir()))
        .count();
    assert_eq!(
        text.matches("Permission is hereby granted").count(),
        projects
    );
}
