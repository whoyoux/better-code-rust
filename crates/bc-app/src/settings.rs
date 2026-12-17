//! `settings.json` in the user's configuration folder (SET-02). Only the user
//! and the application change it, never a project. Every field is optional, and
//! a wrong one is reported by its path and left out, while the others apply.
//! Next to it are JSON Schemas, so that an editor can suggest the fields.
use anyhow::{Context, Result, ensure};
use bc_engine::UpdateMode;
use bc_i18n::{Lang, app as t};
use bc_theme::{Appearance, BUILTIN_DARK, BUILTIN_LIGHT, Json, Overrides, ThemeStore};
use bc_ui::Notifications;
use serde_json::json;
use std::{
    fs,
    io::{ErrorKind, Read},
    path::Path,
};

const FILE: &str = "settings.json";
const SCHEMA_FILE: &str = "settings.schema.json";
const THEME_SCHEMA_FILE: &str = "theme.schema.json";
/// Of the format. A later one gets its migration in [`update`].
const VERSION: u64 = 1;
pub(crate) const MAX_FILE_BYTES: u64 = 256 * 1024;

/// A field left out has its default value. A wrong one is `None`: what was in
/// effect stays.
#[derive(Debug, Default)]
pub struct Settings {
    pub language: Option<Lang>,
    /// Ids of the themes for the two appearances; they may not exist.
    pub dark: Option<String>,
    pub light: Option<String>,
    pub overrides: Option<Overrides>,
    pub update_mode: Option<UpdateMode>,
    pub notifications: Option<bool>,
    pub notification_titles: Option<bool>,
    /// What new chats start with. Only wrong fields are left out of it.
    pub agents: Option<bc_engine::defaults::UserPicks>,
    /// Messages naming the file and the field.
    pub problems: Vec<String>,
}

pub(crate) fn mode_name(mode: UpdateMode) -> &'static str {
    match mode {
        UpdateMode::Automatic => "automatic",
        UpdateMode::NotifyOnly => "notify",
        UpdateMode::Manual => "manual",
    }
}

const MODES: [UpdateMode; 3] = [
    UpdateMode::Automatic,
    UpdateMode::NotifyOnly,
    UpdateMode::Manual,
];

/// Collects what is wrong with the fields.
struct Check(Vec<String>);

impl Check {
    fn wrong(&mut self, path: &str, message: &str) {
        self.0.push(format!("{FILE}: {path}: {message}"));
    }

    /// A missing field and `null` both mean the default.
    fn get<'a>(value: &'a Json, key: &str) -> Option<&'a Json> {
        value.get(key).filter(|value| !value.is_null())
    }

    fn object<'a>(&mut self, root: &'a Json, key: &str) -> Option<&'a Json> {
        let value = Self::get(root, key)?;
        if !value.is_object() {
            self.wrong(key, t::object_expected());
            return None;
        }
        Some(value)
    }

    fn text<'a>(&mut self, object: &'a Json, key: &str, path: &str) -> Option<&'a str> {
        let value = Self::get(object, key)?;
        if !value.is_string() {
            self.wrong(path, t::text_expected());
        }
        value.as_str()
    }

    /// One of the known names.
    fn one_of<T: Copy + Default>(
        &mut self,
        (object, key, path): (&Json, &str, &str),
        known: &[T],
        name: fn(T) -> &'static str,
    ) -> Option<T> {
        if Self::get(object, key).is_none() {
            return Some(T::default());
        }
        let text = self.text(object, key, path)?;
        let found = known.iter().copied().find(|one| name(*one) == text);
        if found.is_none() {
            let names: Vec<_> = known.iter().map(|one| name(*one)).collect();
            self.wrong(path, &t::one_of_expected(names.join(", ")));
        }
        found
    }

    fn flag(&mut self, object: &Json, key: &str, path: &str, default: bool) -> Option<bool> {
        let Some(value) = Self::get(object, key) else {
            return Some(default);
        };
        if !value.is_boolean() {
            self.wrong(path, t::flag_expected());
        }
        value.as_bool()
    }

    fn theme(&mut self, theme: Option<&Json>, slot: &str, default: &str) -> Option<String> {
        match theme.filter(|theme| Self::get(theme, slot).is_some()) {
            Some(theme) => self
                .text(theme, slot, &format!("theme.{slot}"))
                .map(Into::into),
            None => Some(default.into()),
        }
    }
}

impl Settings {
    fn parse(root: &Json) -> Self {
        let mut check = Check(Vec::new());
        match Check::get(root, "version") {
            None => {}
            Some(version) if version.as_u64().is_some_and(|v| v > VERSION) => {
                check.wrong("version", &t::settings_newer(version));
            }
            Some(version) if version.as_u64() == Some(VERSION) => {}
            Some(_) => check.wrong("version", &t::version_expected(VERSION)),
        }
        let language = check.one_of((root, "language", "language"), &Lang::ALL, Lang::code);
        let (dark, light) = match check.object(root, "theme") {
            None if Check::get(root, "theme").is_some() => (None, None),
            theme => (
                check.theme(theme, "dark", BUILTIN_DARK),
                check.theme(theme, "light", BUILTIN_LIGHT),
            ),
        };
        let overrides = match Check::get(root, "theme_overrides") {
            None => Some(Overrides::default()),
            Some(value) => match Overrides::from_value(value) {
                Ok(overrides) => Some(overrides),
                Err(errors) => {
                    let errors = errors.iter().map(|error| format!("{FILE}: {error}"));
                    check.0.extend(errors);
                    None
                }
            },
        };
        let update_mode = match check.object(root, "updates") {
            None if Check::get(root, "updates").is_some() => None,
            None => Some(UpdateMode::default()),
            Some(updates) => check.one_of((updates, "mode", "updates.mode"), &MODES, mode_name),
        };
        let default = Notifications::default();
        let (notifications, notification_titles) = match check.object(root, "notifications") {
            None if Check::get(root, "notifications").is_some() => (None, None),
            None => (Some(default.enabled), Some(default.chat_titles)),
            Some(notify) => (
                check.flag(notify, "enabled", "notifications.enabled", default.enabled),
                check.flag(
                    notify,
                    "chat_titles",
                    "notifications.chat_titles",
                    default.chat_titles,
                ),
            ),
        };
        let agents = crate::project::user_picks(root, FILE, &mut check.0);
        Self {
            agents: Some(agents),
            notifications,
            notification_titles,
            language,
            dark,
            light,
            overrides,
            update_mode,
            problems: check.0,
        }
    }
}

/// `None` when the file is larger than `most`.
pub(crate) fn read_up_to(path: &Path, most: u64) -> Result<Option<String>> {
    let mut buffer = Vec::new();
    fs::File::open(path)?
        .take(most + 1)
        .read_to_end(&mut buffer)?;
    if buffer.len() as u64 > most {
        return Ok(None);
    }
    Ok(Some(
        String::from_utf8(buffer).map_err(|_| anyhow::anyhow!(t::file_not_text()))?,
    ))
}

/// The file as an object, or `None` when it does not exist.
pub(crate) fn raw(config: &Path) -> Result<Option<Json>> {
    let path = config.join(FILE);
    match fs::symlink_metadata(&path) {
        Err(err) if err.kind() == ErrorKind::NotFound => return Ok(None),
        other => ensure!(other?.is_file(), t::settings_not_file()),
    }
    let text = read_up_to(&path, MAX_FILE_BYTES)?.with_context(t::file_over_limit)?;
    let settings = bc_theme::parse_json(FILE, &text)?;
    ensure!(settings.is_object(), t::settings_not_object());
    Ok(Some(settings))
}

/// Without a file everything is the default. An error means that the file as a
/// whole cannot be used.
pub fn read(config: &Path) -> Result<Settings> {
    let raw = raw(config)?;
    Ok(Settings::parse(&raw.unwrap_or_else(|| json!({}))))
}

/// Changes the file and keeps every other field, also an unknown one. The file
/// is replaced in one step, a file that cannot be read is never overwritten,
/// and changes from different settings wait for each other.
pub(crate) fn update(config: &Path, change: impl FnOnce(&mut Json) -> Result<()>) -> Result<()> {
    static WRITING: std::sync::Mutex<()> = std::sync::Mutex::new(());
    let _writing = WRITING.lock().unwrap_or_else(|e| e.into_inner());
    fs::create_dir_all(config)?;
    let mut settings = raw(config)?.unwrap_or_else(|| json!({}));
    for (key, value) in [
        ("$schema", json!(format!("./{SCHEMA_FILE}"))),
        ("version", json!(VERSION)),
    ] {
        if settings.get(key).is_none() {
            settings[key] = value;
        }
    }
    change(&mut settings)?;
    write(
        config,
        &config.join(FILE),
        format!("{settings:#}\n").as_bytes(),
    )
}

/// Sets `section.key`. A section of another type is the user's text: it stays.
pub(crate) fn set(config: &Path, section: &'static str, key: &str, value: Json) -> Result<()> {
    update(config, |settings| {
        if let Some(found) = settings.get(section) {
            ensure!(
                found.is_object() || found.is_null(),
                "{FILE}: {section}: {}",
                t::object_expected()
            );
        }
        settings[section][key] = value;
        Ok(())
    })
}

/// Stores the language read by `bc_platform::saved_language`.
pub fn save_language(config: &Path, lang: Lang) -> Result<()> {
    update(config, |settings| {
        settings["language"] = lang.code().into();
        Ok(())
    })
}

/// Stores the mode of Settings → Updates.
pub fn save_update_mode(config: &Path, mode: UpdateMode) -> Result<()> {
    set(config, "updates", "mode", mode_name(mode).into())
}

/// Stores the choice of Settings → General.
pub fn save_notifications(config: &Path, wanted: Notifications) -> Result<()> {
    set(config, "notifications", "enabled", wanted.enabled.into())?;
    set(
        config,
        "notifications",
        "chat_titles",
        wanted.chat_titles.into(),
    )
}

/// Replaces `path` in one step.
pub(crate) fn write(folder: &Path, path: &Path, text: &[u8]) -> Result<()> {
    use std::io::Write;
    let mut file = tempfile::NamedTempFile::new_in(folder)?;
    file.write_all(text)?;
    file.as_file().sync_all()?;
    file.persist(path)?;
    Ok(())
}

/// Suggests the themes there are now, and takes any other.
fn schema(themes: &ThemeStore) -> Json {
    let theme = bc_theme::schema();
    let (tokens, fonts) = (
        &theme["properties"]["tokens"]["properties"],
        &theme["properties"]["typography"]["properties"],
    );
    let mut overrides = tokens.clone();
    for (name, value) in fonts.as_object().into_iter().flatten() {
        overrides[name] = value.clone();
    }
    let ids = |appearance: Appearance| {
        let fitting = themes.themes().filter(|one| one.appearance == appearance);
        let ids: Vec<_> = fitting.map(|one| one.id.as_str()).collect();
        json!({ "type": "string", "examples": ids })
    };
    let section = |properties: Json| json!({ "type": "object", "additionalProperties": false, "properties": properties });
    json!({
        "$schema": "https://json-schema.org/draft/2020-12/schema",
        "title": "Better Code settings",
        "type": "object",
        "additionalProperties": false,
        "properties": {
            "$schema": { "type": "string" },
            "version": { "const": VERSION },
            "language": { "enum": Lang::ALL.map(Lang::code) },
            "theme": section(json!({
                "dark": ids(Appearance::Dark),
                "light": ids(Appearance::Light),
            })),
            "theme_overrides": section(overrides),
            "updates": section(json!({ "mode": { "enum": MODES.map(mode_name) } })),
            "notifications": section(json!({
                "enabled": { "type": "boolean" },
                "chat_titles": { "type": "boolean" },
            })),
            "agents": crate::project::schema(),
            "projects": {
                "type": "object",
                "additionalProperties": section(json!({ "agents": crate::project::schema() })),
            },
            "desktop_shortcut": { "enum": ["ask", "answered"] },
        },
        "$defs": theme["$defs"],
    })
}

/// Puts the schemas of this version into the folder. A file that is already
/// right is left alone.
pub fn write_schemas(config: &Path, themes: &ThemeStore) -> Result<()> {
    fs::create_dir_all(config)?;
    for (name, schema) in [
        (SCHEMA_FILE, schema(themes)),
        (THEME_SCHEMA_FILE, bc_theme::schema()),
    ] {
        let path = config.join(name);
        let text = format!("{schema:#}\n");
        if fs::read(&path).ok().as_deref() != Some(text.as_bytes()) {
            write(config, &path, text.as_bytes())?;
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn written(text: &str) -> Result<(tempfile::TempDir, Settings)> {
        let config = tempfile::tempdir()?;
        fs::write(config.path().join(FILE), text)?;
        let settings = read(config.path())?;
        Ok((config, settings))
    }

    #[test]
    fn a_wrong_field_is_named_and_the_others_apply() -> Result<()> {
        let (_config, settings) = written(
            r##"{
          "version": 1, "language": "pl", "unknown": {"kept": true},
          "theme": {"dark": 7, "light": "paper"},
          "theme_overrides": {"ring": "blue"},
          "updates": {"mode": "daily"}
        }"##,
        )?;
        assert_eq!(settings.language, Some(Lang::Polish));
        assert_eq!(
            (settings.dark, settings.light.as_deref()),
            (None, Some("paper"))
        );
        assert!(settings.overrides.is_none() && settings.update_mode.is_none());
        let starts = [
            "settings.json: theme.dark: ",
            "settings.json: theme_overrides: ring: ",
            "settings.json: updates.mode: ",
        ];
        assert_eq!(
            settings.problems.len(),
            starts.len(),
            "{:?}",
            settings.problems
        );
        for (problem, start) in settings.problems.iter().zip(starts) {
            assert!(problem.starts_with(start), "{problem}");
        }
        assert!(settings.problems[2].contains("automatic, notify, manual"));
        for (text, path) in [
            (r#"{"theme":"x"}"#, "theme"),
            (r#"{"updates":["manual"]}"#, "updates"),
            (r#"{"notifications":false}"#, "notifications"),
            (
                r#"{"notifications":{"enabled":"no"}}"#,
                "notifications.enabled",
            ),
            (r#"{"language":"de"}"#, "language"),
            (r#"{"version":2}"#, "version"),
            (r#"{"version":"1"}"#, "version"),
        ] {
            let problems = written(text)?.1.problems;
            let start = format!("settings.json: {path}: ");
            assert!(
                matches!(&problems[..], [one] if one.starts_with(&start)),
                "{problems:?}"
            );
        }
        assert!(
            written(r#"{"theme":null,"updates":{}}"#)?
                .1
                .problems
                .is_empty()
        );
        Ok(())
    }

    #[test]
    fn saving_keeps_every_other_field_and_tells_editors_the_schema() -> Result<()> {
        let (config, _) = written(r#"{"later":{"a":[1,2]},"updates":{"x":1},"version":9}"#)?;
        let root = config.path();
        for mode in MODES {
            save_update_mode(root, mode)?;
            assert_eq!(read(root)?.update_mode, Some(mode));
        }
        for enabled in [false, true] {
            let wanted = Notifications {
                enabled,
                chat_titles: !enabled,
            };
            save_notifications(root, wanted)?;
            let saved = read(root)?;
            assert_eq!(saved.notifications, Some(enabled));
            assert_eq!(saved.notification_titles, Some(!enabled));
        }
        for lang in Lang::ALL {
            save_language(root, lang)?;
            assert_eq!(read(root)?.language, Some(lang));
        }
        let saved = raw(root)?.context("settings")?;
        assert_eq!(saved["later"], json!({"a": [1, 2]}));
        assert_eq!(saved["updates"], json!({"mode": "manual", "x": 1}));
        assert_eq!(
            (&saved["version"], &saved["$schema"]),
            (&json!(9), &json!("./settings.schema.json"))
        );
        // No temporary file is left behind.
        assert_eq!(fs::read_dir(root)?.count(), 1);
        Ok(())
    }

    #[test]
    fn a_file_that_cannot_be_used_is_never_overwritten() -> Result<()> {
        let config = tempfile::tempdir()?;
        let path = config.path().join(FILE);
        for broken in [
            "{broken",
            "[1]",
            r#"{"a":1,"a":2}"#,
            r#"{"updates":"manual"}"#,
        ] {
            fs::write(&path, broken)?;
            assert!(save_update_mode(config.path(), UpdateMode::Manual).is_err());
            assert_eq!(fs::read_to_string(&path)?, broken);
        }
        fs::write(&path, " ".repeat(MAX_FILE_BYTES as usize) + "{}")?;
        assert!(read(config.path()).is_err());
        Ok(())
    }

    /// What the validator reads is in the schema, and the other way round.
    #[test]
    fn the_schemas_know_every_field_and_theme() -> Result<()> {
        let config = tempfile::tempdir()?;
        write_schemas(config.path(), &ThemeStore::new())?;
        let path = config.path().join(SCHEMA_FILE);
        let before = fs::metadata(&path)?.modified()?;
        write_schemas(config.path(), &ThemeStore::new())?;
        assert_eq!(fs::metadata(&path)?.modified()?, before);
        let schema: Json = serde_json::from_str(&fs::read_to_string(path)?)?;
        let fields = &schema["properties"];
        let dark = fields["theme"]["properties"]["dark"]["examples"].as_array();
        let dark = dark.context("examples")?;
        assert!(dark.contains(&json!("builtin.dark")) && !dark.contains(&json!("builtin.light")));
        assert_eq!(fields["language"]["enum"], json!(["en", "pl"]));
        let overrides = &fields["theme_overrides"]["properties"];
        for token in bc_theme::Token::ALL {
            assert_eq!(overrides[token.name()]["$ref"], "#/$defs/color");
        }
        assert_eq!(overrides["font.size"]["type"], "number");
        assert!(schema["$defs"]["color"].is_object());
        assert!(config.path().join(THEME_SCHEMA_FILE).is_file());
        Ok(())
    }
}
