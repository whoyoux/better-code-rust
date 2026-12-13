//! The theme file format (version 1) and `theme_overrides`.
use std::ops::RangeInclusive;

use serde_json::{Map, Value};

use crate::palette::Layer;
use crate::{Color, Diagnostic, ErrorKind, Token, json};

pub const FORMAT_VERSION: u64 = 1;
pub const BUILTIN_DARK: &str = "builtin.dark";
pub const BUILTIN_LIGHT: &str = "builtin.light";

pub(crate) const FONT_SIZES: RangeInclusive<f64> = 8.0..=32.0;
pub(crate) const MAX_NAME_CHARS: usize = 100;
const TYPOGRAPHY_KEYS: [&str; 4] = [
    "font.family",
    "font.size",
    "mono_font.family",
    "mono_font.size",
];

/// One theme document read by the caller.
#[derive(Clone, Debug)]
pub struct Source {
    /// Shown in diagnostics, usually the file name.
    pub name: String,
    pub json: String,
}

impl Source {
    pub fn new(name: impl Into<String>, json: impl Into<String>) -> Self {
        Self {
            name: name.into(),
            json: json.into(),
        }
    }
}

/// Token values from settings, applied on top of the selected theme. Only a
/// completely valid set can be constructed.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Overrides(pub(crate) Layer);

impl Overrides {
    const SOURCE: &'static str = "theme_overrides";

    /// Parses the JSON object stored under `theme_overrides`. Keys are color
    /// token names or typography keys.
    pub fn parse(text: &str) -> Result<Self, Vec<Diagnostic>> {
        let value = json::parse(Self::SOURCE, text).map_err(|e| vec![e])?;
        Self::from_value(&value)
    }

    /// Like [`Overrides::parse`] for already parsed settings. A `Value` can no
    /// longer show duplicated keys.
    pub fn from_value(value: &Value) -> Result<Self, Vec<Diagnostic>> {
        let mut check = Check::new(Self::SOURCE);
        let mut layer = Layer::default();
        if let Some(object) = check.object("", value) {
            for (key, value) in object {
                if TYPOGRAPHY_KEYS.contains(&key.as_str()) {
                    check.typography(key, key, value, &mut layer);
                } else {
                    check.color(key, key, value, &mut layer);
                }
            }
        }
        if check.errors.is_empty() {
            Ok(Self(layer))
        } else {
            Err(check.errors)
        }
    }
}

/// A validated file; its base is not resolved yet.
#[derive(Clone, Debug)]
pub(crate) struct ThemeFile {
    pub source: String,
    pub id: String,
    pub name: String,
    pub extends: String,
    pub layer: Layer,
}

pub(crate) struct Rejected {
    /// Id declared by a rejected file, when it could be read.
    pub id: Option<String>,
    pub diagnostics: Vec<Diagnostic>,
}

pub(crate) fn parse_file(source: &Source) -> Result<ThemeFile, Rejected> {
    let value = json::parse(&source.name, &source.json).map_err(|e| Rejected {
        id: None,
        diagnostics: vec![e],
    })?;
    let mut check = Check::new(&source.name);
    let Some(root) = check.object("", &value) else {
        return Err(Rejected {
            id: None,
            diagnostics: check.errors,
        });
    };
    let declared_id = root.get("id").and_then(Value::as_str);

    // A newer format may rename fields, so report only the version.
    match root.get("version") {
        Some(v) if v.as_u64() == Some(FORMAT_VERSION) => {}
        found => {
            let (kind, message) = match found {
                None => (ErrorKind::MissingField, "Brak pola.".to_owned()),
                Some(v) => (
                    ErrorKind::UnsupportedVersion,
                    format!("Nieobsługiwana wersja {v}; oczekiwano {FORMAT_VERSION}."),
                ),
            };
            check.fail("version", kind, message);
            return Err(Rejected {
                id: declared_id.map(Into::into),
                diagnostics: check.errors,
            });
        }
    }

    for key in root.keys() {
        if !matches!(
            key.as_str(),
            "$schema" | "version" | "id" | "name" | "extends" | "tokens" | "typography"
        ) {
            check.fail(key, ErrorKind::UnknownField, "Nieznane pole.");
        }
    }

    let id = check.string(root, "id");
    if let Some(id) = &id
        && !valid_id(id)
    {
        check.fail(
            "id",
            ErrorKind::InvalidId,
            "Identyfikator ma 1–64 znaki a–z, 0–9, \".\", \"_\" lub \"-\", zaczyna się \
             literą lub cyfrą i nie może zaczynać się od \"builtin.\".",
        );
    }
    let name = check.string(root, "name");
    if let Some(name) = &name
        && !valid_name(name)
    {
        check.fail(
            "name",
            ErrorKind::OutOfRange,
            format!("Nazwa ma 1–{MAX_NAME_CHARS} znaków bez znaków sterujących."),
        );
    }
    let extends = check.string(root, "extends");

    let mut layer = Layer::default();
    if let Some(value) = root.get("tokens")
        && let Some(tokens) = check.object("tokens", value)
    {
        for (key, value) in tokens {
            check.color(&format!("tokens.{key}"), key, value, &mut layer);
        }
    }
    if let Some(value) = root.get("typography")
        && let Some(typography) = check.object("typography", value)
    {
        for (key, value) in typography {
            check.typography(&format!("typography.{key}"), key, value, &mut layer);
        }
    }

    match (id, name, extends) {
        (Some(id), Some(name), Some(extends)) if check.errors.is_empty() => Ok(ThemeFile {
            source: source.name.clone(),
            id,
            name,
            extends,
            layer,
        }),
        (id, ..) => Err(Rejected {
            id,
            diagnostics: check.errors,
        }),
    }
}

fn valid_id(id: &str) -> bool {
    let alphanumeric = |c: u8| c.is_ascii_lowercase() || c.is_ascii_digit();
    id.len() <= 64
        && !id.starts_with("builtin.")
        && id.bytes().next().is_some_and(alphanumeric)
        && id.bytes().all(|c| alphanumeric(c) || b"._-".contains(&c))
}

fn valid_name(name: &str) -> bool {
    !name.trim().is_empty()
        && name.chars().count() <= MAX_NAME_CHARS
        && !name.chars().any(char::is_control)
}

/// Collects every problem of one document instead of stopping at the first.
struct Check<'a> {
    source: &'a str,
    errors: Vec<Diagnostic>,
}

impl<'a> Check<'a> {
    fn new(source: &'a str) -> Self {
        Self {
            source,
            errors: Vec::new(),
        }
    }

    fn fail(&mut self, path: &str, kind: ErrorKind, message: impl Into<String>) {
        self.errors
            .push(Diagnostic::new(self.source, path, kind, message));
    }

    fn object<'v>(&mut self, path: &str, value: &'v Value) -> Option<&'v Map<String, Value>> {
        let object = value.as_object();
        if object.is_none() {
            self.fail(path, ErrorKind::WrongType, "Oczekiwano obiektu JSON.");
        }
        object
    }

    fn string(&mut self, root: &Map<String, Value>, key: &str) -> Option<String> {
        match root.get(key) {
            Some(Value::String(text)) => return Some(text.clone()),
            Some(_) => self.fail(key, ErrorKind::WrongType, "Oczekiwano tekstu."),
            None => self.fail(key, ErrorKind::MissingField, "Brak pola."),
        }
        None
    }

    fn color(&mut self, path: &str, key: &str, value: &Value, layer: &mut Layer) {
        let Some(token) = Token::from_name(key) else {
            return self.fail(path, ErrorKind::UnknownToken, "Nieznany token.");
        };
        match value.as_str().and_then(Color::parse) {
            Some(color) => {
                layer.colors.insert(token, color);
            }
            None => self.fail(
                path,
                ErrorKind::InvalidColor,
                format!("Błędny kolor {value}; użyj #RGB, #RGBA, #RRGGBB lub #RRGGBBAA."),
            ),
        }
    }

    fn typography(&mut self, path: &str, key: &str, value: &Value, layer: &mut Layer) {
        match key {
            "font.family" => self.family(path, value, &mut layer.font_family),
            "mono_font.family" => self.family(path, value, &mut layer.mono_font_family),
            "font.size" => self.size(path, value, &mut layer.font_size),
            "mono_font.size" => self.size(path, value, &mut layer.mono_font_size),
            _ => self.fail(path, ErrorKind::UnknownField, "Nieznane pole."),
        }
    }

    fn family(&mut self, path: &str, value: &Value, target: &mut Option<String>) {
        match value.as_str() {
            Some(text) if valid_name(text) => *target = Some(text.into()),
            Some(_) => self.fail(
                path,
                ErrorKind::OutOfRange,
                format!("Nazwa czcionki ma 1–{MAX_NAME_CHARS} znaków."),
            ),
            None => self.fail(path, ErrorKind::WrongType, "Oczekiwano nazwy czcionki."),
        }
    }

    fn size(&mut self, path: &str, value: &Value, target: &mut Option<f32>) {
        match value.as_f64() {
            Some(number) if FONT_SIZES.contains(&number) => *target = Some(number as f32),
            Some(number) => self.fail(
                path,
                ErrorKind::OutOfRange,
                format!(
                    "Rozmiar {number} poza zakresem {}–{}.",
                    FONT_SIZES.start(),
                    FONT_SIZES.end()
                ),
            ),
            None => self.fail(path, ErrorKind::WrongType, "Oczekiwano liczby."),
        }
    }
}
