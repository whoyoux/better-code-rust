//! Read the user's configuration before launching GPUI, never from a project.
use anyhow::{Context, Result, ensure};
use bc_theme::{Appearance, Overrides, Source, ThemeStore};
use std::fs;
use std::io::{ErrorKind, Read};
use std::path::Path;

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

pub fn load(config: &Path) -> Result<ThemeStore> {
    let mut themes = ThemeStore::new();
    let path = config.join("settings.json");
    match fs::symlink_metadata(&path) {
        Err(err) if err.kind() == ErrorKind::NotFound => return Ok(themes),
        other => ensure!(other?.is_file(), "Oczekiwano pliku settings.json."),
    }
    let settings = bc_theme::parse_json("settings.json", &read(&path)?)?;
    ensure!(settings.is_object(), "settings.json musi zawierać obiekt.");
    if let Some(selected) = settings.get("theme") {
        ensure!(selected.is_object(), "Pole theme musi zawierać obiekt.");
        let mut files = Vec::new();
        let dir = config.join("themes");
        if dir.try_exists()? {
            for item in fs::read_dir(dir)? {
                let item = item?;
                let path = item.path();
                if path.extension().is_some_and(|ext| ext == "json") && item.file_type()?.is_file()
                {
                    ensure!(files.len() < MAX_THEMES, "Przekroczono limit 128 motywów.");
                    let name = item.file_name().to_string_lossy().into_owned();
                    let json = read(&path).with_context(|| name.clone())?;
                    files.push(Source::new(name, json));
                }
            }
        }
        let problems = themes.reload(files);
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
    if let Some(value) = settings.get("theme_overrides") {
        themes.set_overrides(Overrides::from_value(value).map_err(|errors| {
            errors
                .into_iter()
                .next()
                .map(anyhow::Error::new)
                .unwrap_or_else(|| anyhow::anyhow!("Błędne pole theme_overrides."))
        })?);
    }
    Ok(themes)
}

#[cfg(test)]
mod tests {
    use super::*;
    use bc_theme::Token;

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
}
