//! Themes the application contains: its own two and popular ones of VS Code
//! (SET-09b). The latter are written in our format by the test
//! `tests/builtin.rs` from the files in `themes/vscode`.
use std::collections::BTreeMap;
use std::sync::LazyLock;

use crate::palette::Layer;
use crate::store::Resolved;
use crate::theme::{BUILTIN_DARK, BUILTIN_LIGHT, parse_file};
use crate::{Appearance, Source, ThemeInfo};

macro_rules! bundled {
    ($($id:literal)*) => {
        [$(($id, include_str!(concat!("../themes/builtin/", $id, ".json")))),*]
    };
}

/// The id in the file has no `builtin.`, so that a copy of it works as a theme
/// of the user.
const BUNDLED: [(&str, &str); 10] = bundled! {
    "catppuccin-latte" "catppuccin-mocha" "dark-modern" "dracula" "github-dark"
    "github-light" "light-modern" "nord" "one-dark-pro" "tokyo-night"
};

static THEMES: LazyLock<BTreeMap<String, Resolved>> = LazyLock::new(|| {
    let own = [
        (BUILTIN_DARK, "Dark", Appearance::Dark),
        (BUILTIN_LIGHT, "Light", Appearance::Light),
    ]
    .map(|(id, name, appearance)| theme(id, name, appearance, Layer::default()));
    // A test requires that each of them is valid.
    let bundled = BUNDLED.iter().filter_map(|(id, json)| {
        let file = parse_file(&Source::new(*id, *json)).ok()?;
        let appearance = match file.extends.as_str() {
            BUILTIN_LIGHT => Appearance::Light,
            _ => Appearance::Dark,
        };
        let id = format!("builtin.{id}");
        Some(theme(&id, &file.name, appearance, file.layer))
    });
    own.into_iter().chain(bundled).collect()
});

fn theme(id: &str, name: &str, appearance: Appearance, layer: Layer) -> (String, Resolved) {
    let info = ThemeInfo {
        id: id.into(),
        name: name.into(),
        appearance,
        source: None,
    };
    (id.into(), Resolved { info, layer })
}

pub(crate) fn all() -> &'static BTreeMap<String, Resolved> {
    &THEMES
}
