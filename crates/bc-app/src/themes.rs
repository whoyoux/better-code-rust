//! Read the user's configuration before launching GPUI, never from a project.
use anyhow::{Context, Result, ensure};
use bc_theme::{Appearance, Json, Overrides, Source, ThemeStore};
use bc_ui::{Reloaded, ThemeFiles};
use std::fs;
use std::io::{ErrorKind, Read};
use std::path::{Path, PathBuf};

const MAX_FILE_BYTES: u64 = 256 * 1024;
const MAX_THEMES: usize = 128;

fn read(path: &Path) -> Result<String> {
    let mut buffer = String::new();
    fs::File::open(path)?
        .take(MAX_FILE_BYTES + 1)
        .read_to_string(&mut buffer)?;
    ensure!(
        buffer.len() as u64 <= MAX_FILE_BYTES,
        "Plik przekracza 256 KiB."
    );
    Ok(buffer)
}

/// Reads every theme file. A file that cannot be read is reported and left
/// out; the last value is false when the folder itself could not be read.
fn collect_sources(config: &Path) -> (Vec<Source>, Vec<String>, bool) {
    let mut files = Vec::new();
    let mut problems = Vec::new();
    let entries = match fs::read_dir(config.join("themes")) {
        Ok(entries) => entries,
        Err(err) if err.kind() == ErrorKind::NotFound => return (files, problems, true),
        Err(err) => {
            problems.push(format!("themes: {err}"));
            return (files, problems, false);
        }
    };
    for item in entries {
        let item = match item {
            Ok(item) => item,
            Err(err) => {
                problems.push(format!("themes: {err}"));
                return (files, problems, false);
            }
        };
        let path = item.path();
        let name = item.file_name().to_string_lossy().into_owned();
        if !path.extension().is_some_and(|ext| ext == "json")
            || !item.file_type().is_ok_and(|kind| kind.is_file())
        {
            continue;
        }
        if files.len() >= MAX_THEMES {
            problems.push("themes: Przekroczono limit 128 motywów.".into());
            break;
        }
        match read(&path) {
            Ok(json) => files.push(Source::new(name, json)),
            Err(err) => problems.push(format!("{name}: {err}")),
        }
    }
    (files, problems, true)
}

/// `settings.json` as an object, or `None` when the file does not exist.
pub(crate) fn read_settings(config: &Path) -> Result<Option<Json>> {
    let path = config.join("settings.json");
    match fs::symlink_metadata(&path) {
        Err(err) if err.kind() == ErrorKind::NotFound => return Ok(None),
        other => ensure!(other?.is_file(), "Oczekiwano pliku settings.json."),
    }
    let settings = bc_theme::parse_json("settings.json", &read(&path)?)?;
    ensure!(settings.is_object(), "settings.json musi zawierać obiekt.");
    Ok(Some(settings))
}

fn overrides(settings: &Json) -> Result<Overrides> {
    match settings.get("theme_overrides") {
        None => Ok(Overrides::default()),
        Some(value) => Overrides::from_value(value).map_err(|errors| {
            errors
                .into_iter()
                .next()
                .map(anyhow::Error::new)
                .unwrap_or_else(|| anyhow::anyhow!("Błędne pole theme_overrides."))
        }),
    }
}

/// Reads the theme files even when nothing is chosen yet, so that the picker
/// lists them. A broken file only stops the start when a theme is chosen;
/// otherwise Settings → Appearance reports it on reload.
pub fn load(config: &Path) -> Result<ThemeStore> {
    let mut themes = ThemeStore::new();
    let settings = read_settings(config)?;
    let selected = settings.as_ref().and_then(|settings| settings.get("theme"));
    if let Some(selected) = selected {
        ensure!(selected.is_object(), "Pole theme musi zawierać obiekt.");
    }
    let (files, issues, _) = collect_sources(config);
    if selected.is_some()
        && let Some(issue) = issues.into_iter().next()
    {
        anyhow::bail!(issue);
    }
    let problems = themes.reload(files);
    if let Some(selected) = selected {
        for (slot, appearance) in [("dark", Appearance::Dark), ("light", Appearance::Light)] {
            if let Some(value) = selected.get(slot) {
                let id = value
                    .as_str()
                    .with_context(|| format!("Brak identyfikatora theme.{slot}"))?;
                if let Err(error) = themes.select(appearance, id) {
                    return match problems.first() {
                        Some(problem) => {
                            Err(anyhow::Error::new(error).context(problem.to_string()))
                        }
                        None => Err(error.into()),
                    };
                }
            }
        }
    }
    if let Some(settings) = &settings
        && settings.get("theme_overrides").is_some()
    {
        themes.set_overrides(overrides(settings)?);
    }
    Ok(themes)
}

/// Applies `settings.json` and the theme files to `current`. Whatever is
/// broken is reported, and the last good palette and selection stay.
pub fn reload(config: &Path, current: ThemeStore) -> (ThemeStore, Vec<String>) {
    let mut themes = current;
    let (files, mut problems, readable) = collect_sources(config);
    if readable {
        problems.extend(themes.reload(files).iter().map(ToString::to_string));
    }
    let settings = match read_settings(config) {
        Ok(settings) => match settings {
            Some(settings) => settings,
            None => return (themes, problems),
        },
        Err(err) => {
            problems.push(format!("{err:#}"));
            return (themes, problems);
        }
    };
    match settings.get("theme") {
        None => {}
        Some(selected) if selected.is_object() => {
            for (slot, appearance) in [("dark", Appearance::Dark), ("light", Appearance::Light)] {
                let Some(value) = selected.get(slot) else {
                    continue;
                };
                match value.as_str() {
                    Some(id) => {
                        if let Err(problem) = themes.select(appearance, id) {
                            problems.push(format!("settings.json: theme.{slot}: {problem}"));
                        }
                    }
                    None => problems.push(format!(
                        "settings.json: theme.{slot}: Oczekiwano identyfikatora motywu."
                    )),
                }
            }
        }
        Some(_) => problems.push("settings.json: theme: Pole musi zawierać obiekt.".into()),
    }
    match overrides(&settings) {
        Ok(overrides) => themes.set_overrides(overrides),
        Err(err) => problems.push(format!("settings.json: {err:#}")),
    }
    (themes, problems)
}

/// Changes `settings.json` and keeps every other field. The file is replaced
/// in one step, a file that cannot be read is never overwritten, and changes
/// from different settings wait for each other.
pub(crate) fn update_settings(
    config: &Path,
    change: impl FnOnce(&mut Json) -> Result<()>,
) -> Result<()> {
    use std::io::Write;
    static WRITING: std::sync::Mutex<()> = std::sync::Mutex::new(());
    let _writing = WRITING.lock().unwrap_or_else(|e| e.into_inner());
    fs::create_dir_all(config)?;
    let mut settings = match read_settings(config)? {
        Some(settings) => settings,
        None => bc_theme::parse_json("settings.json", "{}")?,
    };
    change(&mut settings)?;
    let mut file = tempfile::NamedTempFile::new_in(config)?;
    writeln!(file, "{settings:#}")?;
    file.as_file().sync_all()?;
    file.persist(config.join("settings.json"))?;
    Ok(())
}

/// Stores the language read by `bc_platform::saved_language`.
pub fn save_language(config: &Path, lang: bc_i18n::Lang) -> Result<()> {
    update_settings(config, |settings| {
        settings["language"] = lang.code().into();
        Ok(())
    })
}

/// Stores the choice for one appearance.
pub fn save_selection(config: &Path, appearance: Appearance, id: &str) -> Result<()> {
    update_settings(config, |settings| {
        if let Some(selected) = settings.get("theme") {
            ensure!(
                selected.is_object() || selected.is_null(),
                "Pole theme musi zawierać obiekt."
            );
        }
        let slot = match appearance {
            Appearance::Dark => "dark",
            Appearance::Light => "light",
        };
        settings["theme"][slot] = id.into();
        Ok(())
    })
}

/// What Settings → Appearance asks of the files in the configuration folder.
pub struct ConfigThemes(pub PathBuf);

impl ThemeFiles for ConfigThemes {
    fn reload(&self, current: ThemeStore) -> Reloaded {
        let (themes, problems) = reload(&self.0, current);
        Reloaded { themes, problems }
    }

    fn save(&self, appearance: Appearance, id: &str) -> Result<(), String> {
        save_selection(&self.0, appearance, id).map_err(|err| format!("{err:#}"))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use bc_theme::Token;

    #[test]
    fn saves_the_language_and_keeps_other_settings() -> Result<()> {
        let config = tempfile::tempdir()?;
        let path = config.path().join("settings.json");
        fs::write(&path, r#"{"theme":{"dark":"builtin.dark"}}"#)?;
        for lang in [bc_i18n::Lang::Polish, bc_i18n::Lang::English] {
            save_language(config.path(), lang)?;
            let saved = bc_theme::parse_json("t", &fs::read_to_string(&path)?)?;
            assert_eq!(saved["language"], lang.code());
            assert_eq!(saved["theme"]["dark"], "builtin.dark");
        }
        fs::write(&path, "{broken")?;
        assert!(save_language(config.path(), bc_i18n::Lang::Polish).is_err());
        assert_eq!(fs::read_to_string(&path)?, "{broken");
        Ok(())
    }

    #[test]
    fn loads_two_slots_and_applies_overrides_last() -> Result<()> {
        let config = tempfile::tempdir()?;
        let root = config.path();
        assert_eq!(load(root)?.selected(Appearance::Dark), "builtin.dark");
        fs::create_dir(root.join("themes"))?;
        fs::write(
            root.join("themes/plum.json"),
            include_str!("../../bc-theme/themes/sliwka.json"),
        )?;
        fs::write(
            root.join("settings.json"),
            r##"{
          "theme":{"dark":"sliwka","light":"builtin.light"},
          "theme_overrides":{"primary.background":"#7051d5"}
        }"##,
        )?;
        let themes = load(root)?;
        let dark = themes.palette(Appearance::Dark);
        assert_eq!(dark.color(Token::Background).rgba(), 0x18151fff);
        assert_eq!(dark.typography().font_size, 15.);
        assert_eq!(themes.selected(Appearance::Light), "builtin.light");
        for mode in [Appearance::Dark, Appearance::Light] {
            assert_eq!(
                themes
                    .palette(mode)
                    .color(Token::ButtonPrimaryBackground)
                    .rgba(),
                0x7051d5ff
            );
        }
        Ok(())
    }

    #[test]
    fn lists_theme_files_before_any_choice() -> Result<()> {
        let config = tempfile::tempdir()?;
        let root = config.path();
        fs::create_dir(root.join("themes"))?;
        fs::write(root.join("themes/plum.json"), PLUM)?;
        fs::write(root.join("themes/broken.json"), "{broken")?;
        let themes = load(root)?;
        assert!(themes.themes().any(|info| info.id == "sliwka"));
        assert_eq!(themes.selected(Appearance::Dark), "builtin.dark");
        fs::write(root.join("settings.json"), r#"{"other":1}"#)?;
        assert!(load(root)?.themes().any(|info| info.id == "sliwka"));
        Ok(())
    }

    #[test]
    fn rejects_invalid_selection_and_oversized_input() -> Result<()> {
        let config = tempfile::tempdir()?;
        let path = config.path().join("settings.json");
        fs::write(&path, r#"{"theme":{"dark":"builtin.light"}}"#)?;
        assert!(load(config.path()).is_err());
        fs::write(
            &path,
            r##"{"theme_overrides":{"ring":"#fff","ring":"#aaa"}}"##,
        )?;
        assert!(load(config.path()).is_err());
        fs::write(path, " ".repeat(MAX_FILE_BYTES as usize) + "{}")?;
        assert!(load(config.path()).is_err());
        Ok(())
    }

    const PLUM: &str = include_str!("../../bc-theme/themes/sliwka.json");

    #[test]
    fn saving_keeps_other_fields_and_creates_missing_files() -> Result<()> {
        let config = tempfile::tempdir()?;
        let root = config.path();
        save_selection(root, Appearance::Dark, "builtin.dark")?;
        let text = fs::read_to_string(root.join("settings.json"))?;
        assert_eq!(
            bc_theme::parse_json("t", &text)?["theme"]["dark"],
            "builtin.dark"
        );
        fs::write(
            root.join("settings.json"),
            r##"{"other":{"a":[1,2]},"theme":{"light":"builtin.light"},"theme_overrides":{"ring":"#fff"}}"##,
        )?;
        save_selection(root, Appearance::Dark, "sliwka")?;
        let saved = bc_theme::parse_json("t", &fs::read_to_string(root.join("settings.json"))?)?;
        assert_eq!(saved["theme"]["dark"], "sliwka");
        assert_eq!(saved["theme"]["light"], "builtin.light");
        assert_eq!(saved["other"]["a"][1], 2);
        assert_eq!(saved["theme_overrides"]["ring"], "#fff");
        // No temporary file is left behind.
        assert_eq!(fs::read_dir(root)?.count(), 1);
        Ok(())
    }

    #[test]
    fn saving_never_overwrites_a_file_it_cannot_read() -> Result<()> {
        let config = tempfile::tempdir()?;
        let path = config.path().join("settings.json");
        for broken in ["{broken", "[1]", r#"{"theme":"x"}"#] {
            fs::write(&path, broken)?;
            assert!(save_selection(config.path(), Appearance::Dark, "sliwka").is_err());
            assert_eq!(fs::read_to_string(&path)?, broken);
        }
        Ok(())
    }

    #[test]
    fn reload_picks_up_new_themes_and_selection() -> Result<()> {
        let config = tempfile::tempdir()?;
        let root = config.path();
        let (themes, problems) = reload(root, ThemeStore::new());
        assert!(problems.is_empty());
        assert_eq!(themes.themes().count(), 2);
        fs::create_dir(root.join("themes"))?;
        fs::write(root.join("themes/plum.json"), PLUM)?;
        save_selection(root, Appearance::Dark, "sliwka")?;
        let (themes, problems) = reload(root, themes);
        assert!(problems.is_empty(), "{problems:?}");
        assert_eq!(themes.selected(Appearance::Dark), "sliwka");
        Ok(())
    }

    #[test]
    fn broken_files_report_problems_and_keep_the_previous_palette() -> Result<()> {
        let config = tempfile::tempdir()?;
        let root = config.path();
        fs::create_dir(root.join("themes"))?;
        fs::write(root.join("themes/plum.json"), PLUM)?;
        save_selection(root, Appearance::Dark, "sliwka")?;
        let (themes, problems) = reload(root, ThemeStore::new());
        assert!(problems.is_empty(), "{problems:?}");
        let before = themes.palette(Appearance::Dark).clone();
        assert_ne!(before, *ThemeStore::new().palette(Appearance::Dark));

        fs::write(root.join("themes/plum.json"), "{broken")?;
        let (themes, problems) = reload(root, themes);
        assert!(
            problems.iter().any(|p| p.contains("plum.json")),
            "{problems:?}"
        );
        assert_eq!(*themes.palette(Appearance::Dark), before);

        fs::write(root.join("settings.json"), "{broken")?;
        let (themes, problems) = reload(root, themes);
        assert!(problems.iter().any(|p| p.contains("settings.json")));
        assert_eq!(*themes.palette(Appearance::Dark), before);
        assert_eq!(themes.selected(Appearance::Dark), "sliwka");
        Ok(())
    }

    #[test]
    fn unknown_selection_is_reported_and_the_old_theme_stays() -> Result<()> {
        let config = tempfile::tempdir()?;
        let root = config.path();
        fs::write(root.join("settings.json"), r#"{"theme":{"dark":"nope"}}"#)?;
        let (themes, problems) = reload(root, ThemeStore::new());
        assert!(problems.iter().any(|p| p.contains("theme.dark")));
        assert_eq!(
            *themes.palette(Appearance::Dark),
            *ThemeStore::new().palette(Appearance::Dark)
        );
        Ok(())
    }
}
