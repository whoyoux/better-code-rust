//! The theme files in the user's configuration folder, never in a project, and
//! the choice among them in `settings.json`.
use crate::settings::{self, MAX_FILE_BYTES, Settings, read_up_to, write};
use anyhow::{Context, Result, ensure};
use bc_engine::error;
use bc_i18n::app as t;
use bc_theme::{Appearance, BUILTIN_DARK, BUILTIN_LIGHT, Source, ThemeStore, vscode};
use bc_ui::{ImportedTheme, Reloaded, ThemeFiles, Watching};
use std::fs;
use std::io::ErrorKind;
use std::path::{Path, PathBuf};
use tracing::warn;

const MAX_THEMES: usize = 128;
/// The largest theme of VS Code has about 100 KB.
const MAX_VSCODE_BYTES: u64 = 1024 * 1024;
const MAX_INCLUDES: usize = 8;

fn read(path: &Path) -> Result<String> {
    let text = read_up_to(path, MAX_FILE_BYTES)?;
    text.with_context(t::file_over_limit)
}

/// The chosen file of a VS Code theme and the files it includes, one after
/// another. None of them is read from outside the folder of the chosen one.
fn read_vscode(file: &Path) -> Result<Vec<vscode::Part>> {
    let mut path = fs::canonicalize(file)?;
    let folder = path.parent().map(Path::to_owned).unwrap_or_default();
    let mut seen: Vec<PathBuf> = Vec::new();
    let mut parts = Vec::new();
    loop {
        let name = path
            .file_name()
            .unwrap_or_default()
            .to_string_lossy()
            .into_owned();
        ensure!(
            seen.len() <= MAX_INCLUDES && !seen.contains(&path),
            t::include_loop(&name)
        );
        ensure!(
            fs::metadata(&path)?.is_file(),
            t::theme_is_not_a_file(&name)
        );
        let text = read_up_to(&path, MAX_VSCODE_BYTES)
            .with_context(|| name.clone())?
            .with_context(|| t::theme_too_large(&name))?;
        let part = vscode::Part::parse(&name, &text)?;
        let next = part.include().map(|include| {
            // Themes use "/" on every system.
            let next = path.with_file_name("").join(include);
            let next =
                fs::canonicalize(&next).with_context(|| t::include_missing(&name, include))?;
            ensure!(
                next.starts_with(&folder),
                t::include_outside(&name, include)
            );
            Ok(next)
        });
        parts.push(part);
        seen.push(path);
        match next {
            Some(next) => path = next?,
            None => return Ok(parts),
        }
    }
}

/// Turns a theme of VS Code into a file of `themes` and chooses it. Nothing is
/// written before the theme proves usable.
pub fn import(config: &Path, current: ThemeStore, file: &Path) -> Result<ImportedTheme> {
    let parts = read_vscode(file)?;
    let stem = file.file_stem().unwrap_or_default().to_string_lossy();
    let theme = vscode::import(&parts, stem.trim_end_matches("-color-theme"))?;
    let saved = format!("{}.json", theme.id);

    let (mut sources, _, readable) = collect_sources(config);
    ensure!(readable, t::themes_folder_unreadable());
    sources.retain(|source| source.name != saved);
    ensure!(sources.len() < MAX_THEMES, t::too_many_themes());
    sources.push(Source::new(&saved, &theme.json));
    let mut themes = current;
    let problems = themes.reload(sources);
    if let Err(error) = themes.select(theme.appearance, &theme.id) {
        // Another file may already use this identifier.
        let cause = problems.into_iter().find(|problem| problem.source == saved);
        return Err(cause.unwrap_or(error).into());
    }

    let folder = config.join("themes");
    fs::create_dir_all(&folder)?;
    let path = folder.join(&saved);
    let before = fs::read(&path).ok();
    // For an editor, should the user change the colors by hand.
    let mut json = bc_theme::parse_json(&saved, &theme.json)?;
    json["$schema"] = "../theme.schema.json".into();
    write(&folder, &path, format!("{json:#}\n").as_bytes())?;
    if let Err(error) = save_selection(config, theme.appearance, &theme.id) {
        // The old choice stays, and so does what it was made of.
        let _ = match before {
            Some(before) => write(&folder, &path, &before),
            None => fs::remove_file(&path).map_err(Into::into),
        };
        return Err(error);
    }
    Ok(ImportedTheme {
        themes,
        appearance: theme.appearance,
        name: theme.name,
    })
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
            problems.push(t::too_many_themes().into());
            break;
        }
        match read(&path) {
            Ok(json) => files.push(Source::new(name, json)),
            Err(err) => problems.push(format!("{name}: {err}")),
        }
    }
    (files, problems, true)
}

/// The themes for the first window. A broken theme file is a problem only when
/// a theme is chosen; otherwise Settings → Appearance reports it on reload.
pub fn load(config: &Path, settings: &Settings) -> (ThemeStore, Vec<String>) {
    let (themes, mut problems) = apply(config, settings, ThemeStore::new());
    let chosen = |id: &Option<String>, builtin| id.as_deref().is_some_and(|id| id != builtin);
    if !chosen(&settings.dark, BUILTIN_DARK) && !chosen(&settings.light, BUILTIN_LIGHT) {
        problems.clear();
    }
    (themes, problems)
}

/// Applies `settings.json` and the theme files to `current`. Whatever is
/// broken is reported, and the last good palette and selection stay.
pub fn reload(config: &Path, current: ThemeStore) -> Reloaded {
    // The theme files do not depend on a settings file that cannot be read.
    let settings = settings::read(config).unwrap_or_else(|error| Settings {
        problems: vec![format!("{error:#}")],
        ..Settings::default()
    });
    let (themes, mut problems) = apply(config, &settings, current);
    problems.extend(settings.problems);
    Reloaded {
        themes,
        problems,
        language: settings.language,
        update_mode: settings.update_mode,
        notifications: settings.notifications,
        notification_titles: settings.notification_titles,
        agents: settings.agents,
    }
}

fn apply(config: &Path, settings: &Settings, current: ThemeStore) -> (ThemeStore, Vec<String>) {
    let mut themes = current;
    let (files, mut problems, readable) = collect_sources(config);
    if readable {
        problems.extend(themes.reload(files).iter().map(ToString::to_string));
    }
    for (slot, appearance, chosen) in [
        ("dark", Appearance::Dark, &settings.dark),
        ("light", Appearance::Light, &settings.light),
    ] {
        if let Some(id) = chosen
            && let Err(problem) = themes.select(appearance, id)
        {
            problems.push(format!("settings.json: theme.{slot}: {problem}"));
        }
    }
    if let Some(overrides) = &settings.overrides {
        themes.set_overrides(overrides.clone());
    }
    (themes, problems)
}

/// Stores the choice for one appearance.
pub fn save_selection(config: &Path, appearance: Appearance, id: &str) -> Result<()> {
    let slot = match appearance {
        Appearance::Dark => "dark",
        Appearance::Light => "light",
    };
    settings::set(config, "theme", slot, id.into())
}

/// What Settings → Appearance asks of the files in the configuration folder.
pub struct ConfigThemes(pub PathBuf);

impl ThemeFiles for ConfigThemes {
    fn reload(&self, current: ThemeStore) -> Reloaded {
        let reloaded = reload(&self.0, current);
        if let Err(error) = settings::write_schemas(&self.0, &reloaded.themes) {
            warn!(event = "settings.no_schema", kind = error::class(&error));
        }
        reloaded
    }

    fn watch(&self) -> Option<Watching> {
        match crate::watch::watch(&self.0) {
            Ok((changes, guard)) => Some(Watching {
                changes,
                _guard: Box::new(guard),
            }),
            Err(_) => {
                // The button in Settings still works.
                warn!(event = "settings.not_watched");
                None
            }
        }
    }

    fn save(&self, appearance: Appearance, id: &str) -> Result<(), String> {
        save_selection(&self.0, appearance, id).map_err(|err| format!("{err:#}"))
    }

    fn import(&self, current: ThemeStore, file: &Path) -> Result<ImportedTheme, String> {
        import(&self.0, current, file).map_err(|err| format!("{err:#}"))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use bc_theme::Token;

    /// As at the start of the application; nothing may be wrong.
    fn load(config: &Path) -> Result<ThemeStore> {
        let settings = settings::read(config)?;
        let (themes, problems) = super::load(config, &settings);
        ensure!(
            problems.is_empty() && settings.problems.is_empty(),
            "{problems:?}"
        );
        Ok(themes)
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
    fn reports_a_wrong_selection_and_a_repeated_field() -> Result<()> {
        let config = tempfile::tempdir()?;
        let path = config.path().join("settings.json");
        fs::write(&path, r#"{"theme":{"dark":"builtin.light"}}"#)?;
        assert!(load(config.path()).is_err());
        fs::write(
            &path,
            r##"{"theme_overrides":{"ring":"#fff","ring":"#aaa"}}"##,
        )?;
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
        let Reloaded {
            themes, problems, ..
        } = reload(root, ThemeStore::new());
        assert!(problems.is_empty());
        assert!(themes.themes().all(|info| info.source.is_none()));
        fs::create_dir(root.join("themes"))?;
        fs::write(root.join("themes/plum.json"), PLUM)?;
        save_selection(root, Appearance::Dark, "sliwka")?;
        let Reloaded {
            themes, problems, ..
        } = reload(root, themes);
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
        let Reloaded {
            themes, problems, ..
        } = reload(root, ThemeStore::new());
        assert!(problems.is_empty(), "{problems:?}");
        let before = themes.palette(Appearance::Dark).clone();
        assert_ne!(before, *ThemeStore::new().palette(Appearance::Dark));

        fs::write(root.join("themes/plum.json"), "{broken")?;
        let Reloaded {
            themes, problems, ..
        } = reload(root, themes);
        assert!(
            problems.iter().any(|p| p.contains("plum.json")),
            "{problems:?}"
        );
        assert_eq!(*themes.palette(Appearance::Dark), before);

        fs::write(root.join("settings.json"), "{broken")?;
        let Reloaded {
            themes, problems, ..
        } = reload(root, themes);
        assert!(problems.iter().any(|p| p.contains("settings.json")));
        assert_eq!(*themes.palette(Appearance::Dark), before);
        assert_eq!(themes.selected(Appearance::Dark), "sliwka");
        Ok(())
    }

    /// A theme folder next to a file that must never be read.
    fn vscode(files: &[(&str, &str)]) -> Result<tempfile::TempDir> {
        let root = tempfile::tempdir()?;
        fs::create_dir_all(root.path().join("ext/themes"))?;
        for (name, text) in files {
            fs::write(root.path().join("ext/themes").join(name), text)?;
        }
        Ok(root)
    }

    const BASE: &str =
        r##"{"colors":{"editor.background":"#102030","editor.foreground":"#eeeeee"}}"##;

    #[test]
    fn an_imported_theme_applies_and_stays_after_a_restart() -> Result<()> {
        let config = tempfile::tempdir()?;
        let root = config.path();
        fs::write(root.join("settings.json"), r#"{"language":"pl"}"#)?;
        let files = vscode(&[
            ("base.json", BASE),
            (
                "sea.json",
                r##"{
                  // A comment.
                  "name": "Deep Sea", "include": "./base.json",
                  "tokenColors": [{"scope": ["comment",], "settings": {"foreground": "#8090a0"}},],
                }"##,
            ),
        ])?;
        let done = import(root, load(root)?, &files.path().join("ext/themes/sea.json"))?;
        assert_eq!(
            (done.name.as_str(), done.appearance),
            ("Deep Sea", Appearance::Dark)
        );
        for themes in [done.themes, load(root)?] {
            assert_eq!(themes.selected(Appearance::Dark), "vscode.deep-sea");
            let palette = themes.palette(Appearance::Dark);
            assert_eq!(palette.color(Token::Background).rgba(), 0x102030ff);
            assert_eq!(palette.color(Token::SyntaxComment).rgba(), 0x8090a0ff);
        }
        let saved = bc_theme::parse_json("t", &fs::read_to_string(root.join("settings.json"))?)?;
        assert_eq!(saved["language"], "pl");

        // A newer version of the theme takes its place.
        let newer = BASE
            .replace("{\"colors", "{\"name\":\"Deep Sea\",\"colors")
            .replace("102030", "203040");
        let files = vscode(&[("sea.json", &newer)])?;
        let done = import(root, load(root)?, &files.path().join("ext/themes/sea.json"))?;
        let palette = done.themes.palette(Appearance::Dark);
        assert_eq!(palette.color(Token::Background).rgba(), 0x203040ff);
        assert_eq!(fs::read_dir(root.join("themes"))?.count(), 1);
        Ok(())
    }

    #[test]
    fn a_bad_vscode_theme_changes_nothing() -> Result<()> {
        let config = tempfile::tempdir()?;
        let root = config.path();
        let huge = format!("{{{}}}", " ".repeat(MAX_VSCODE_BYTES as usize));
        let files = vscode(&[
            ("broken.json", "{\"colors\": "),
            ("package.json", r#"{"name":"x","version":"1.0.0"}"#),
            ("huge.json", &huge),
            ("loop.json", r#"{"include":"./loop.json"}"#),
            ("missing.json", r#"{"include":"./nothing.json"}"#),
            ("escape.json", r#"{"include":"../../secret.json"}"#),
            ("plist.json", r#"{"colors":{},"tokenColors":"./x.tmTheme"}"#),
        ])?;
        let secret = files.path().join("secret.json");
        fs::write(&secret, BASE)?;
        let absolute = serde_like(&secret);
        fs::write(files.path().join("ext/themes/absolute.json"), absolute)?;
        fs::write(files.path().join("ext/themes/binary.json"), [0xff, 0xfe, 0])?;
        #[cfg(unix)]
        {
            std::os::unix::fs::symlink(&secret, files.path().join("ext/themes/link.json"))?;
            fs::write(
                files.path().join("ext/themes/linked.json"),
                r#"{"include":"link.json"}"#,
            )?;
        }
        for (name, said) in [
            ("broken.json", "line 1"),
            ("package.json", "not a VS Code color theme"),
            ("huge.json", "1 MB"),
            ("loop.json", "includes"),
            ("missing.json", "nothing.json"),
            ("escape.json", "outside"),
            ("absolute.json", "outside"),
            ("plist.json", ".tmTheme"),
            ("binary.json", "binary.json"),
            ("gone.json", ""),
            #[cfg(unix)]
            ("linked.json", "outside"),
        ] {
            let error = import(
                root,
                load(root)?,
                &files.path().join("ext/themes").join(name),
            );
            let error = format!("{:#}", error.err().with_context(|| name)?);
            assert!(error.contains(said), "{name}: {error}");
            assert_eq!(fs::read_dir(root)?.count(), 0, "{name}");
        }

        // A broken settings.json is kept, and no theme is left behind.
        fs::write(root.join("settings.json"), "{broken")?;
        fs::write(files.path().join("ext/themes/good.json"), BASE)?;
        let good = files.path().join("ext/themes/good.json");
        assert!(import(root, ThemeStore::new(), &good).is_err());
        assert_eq!(fs::read_to_string(root.join("settings.json"))?, "{broken");
        assert_eq!(fs::read_dir(root.join("themes"))?.count(), 0);
        Ok(())
    }

    fn serde_like(include: &Path) -> String {
        format!("{{\"include\": {:?}}}", include.to_string_lossy())
    }

    #[test]
    fn unknown_selection_is_reported_and_the_old_theme_stays() -> Result<()> {
        let config = tempfile::tempdir()?;
        let root = config.path();
        fs::write(root.join("settings.json"), r#"{"theme":{"dark":"nope"}}"#)?;
        let Reloaded {
            themes, problems, ..
        } = reload(root, ThemeStore::new());
        assert!(problems.iter().any(|p| p.contains("theme.dark")));
        assert_eq!(
            *themes.palette(Appearance::Dark),
            *ThemeStore::new().palette(Appearance::Dark)
        );
        Ok(())
    }
}
