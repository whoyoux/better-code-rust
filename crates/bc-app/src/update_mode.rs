//! The mode of Settings → Updates in `settings.json`:
//! `{"updates": {"mode": "automatic" | "notify" | "manual"}}`. Only the
//! user's configuration folder, never a project, can change it (§6.14).
use anyhow::{Result, bail, ensure};
use bc_engine::UpdateMode;
use std::path::Path;

fn name(mode: UpdateMode) -> &'static str {
    match mode {
        UpdateMode::Automatic => "automatic",
        UpdateMode::NotifyOnly => "notify",
        UpdateMode::Manual => "manual",
    }
}

/// The saved mode. Missing means automatic; an unreadable value is an error
/// shown to the user, and the default applies.
pub fn load(config: &Path) -> Result<UpdateMode> {
    let Some(settings) = crate::themes::read_settings(config)? else {
        return Ok(UpdateMode::default());
    };
    let Some(updates) = settings.get("updates") else {
        return Ok(UpdateMode::default());
    };
    ensure!(updates.is_object(), "Pole updates musi zawierać obiekt.");
    match updates.get("mode").map(|mode| mode.as_str()) {
        None => Ok(UpdateMode::default()),
        Some(Some("automatic")) => Ok(UpdateMode::Automatic),
        Some(Some("notify")) => Ok(UpdateMode::NotifyOnly),
        Some(Some("manual")) => Ok(UpdateMode::Manual),
        Some(_) => bail!("updates.mode: oczekiwano automatic, notify lub manual."),
    }
}

/// Store `mode` and keep every other field. A file that cannot be read is
/// never overwritten.
pub fn save(config: &Path, mode: UpdateMode) -> Result<()> {
    use std::io::Write;
    std::fs::create_dir_all(config)?;
    let mut settings = match crate::themes::read_settings(config)? {
        Some(settings) => settings,
        None => bc_theme::parse_json("settings.json", "{}")?,
    };
    if let Some(updates) = settings.get("updates") {
        ensure!(
            updates.is_object() || updates.is_null(),
            "Pole updates musi zawierać obiekt."
        );
    }
    settings["updates"]["mode"] = name(mode).into();
    let mut file = tempfile::NamedTempFile::new_in(config)?;
    writeln!(file, "{settings:#}")?;
    file.as_file().sync_all()?;
    file.persist(config.join("settings.json"))?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs;

    #[test]
    fn saves_each_mode_and_keeps_the_theme() -> Result<()> {
        let config = tempfile::tempdir()?;
        let root = config.path();
        assert_eq!(load(root)?, UpdateMode::Automatic);
        fs::write(
            root.join("settings.json"),
            r#"{"theme":{"dark":"builtin.dark"}}"#,
        )?;
        for mode in [
            UpdateMode::NotifyOnly,
            UpdateMode::Manual,
            UpdateMode::Automatic,
        ] {
            save(root, mode)?;
            assert_eq!(load(root)?, mode);
        }
        let text = fs::read_to_string(root.join("settings.json"))?;
        let saved = bc_theme::parse_json("t", &text)?;
        assert_eq!(saved["theme"]["dark"], "builtin.dark");
        assert_eq!(saved["updates"]["mode"], "automatic");
        Ok(())
    }

    #[test]
    fn rejects_unknown_values_without_overwriting_a_broken_file() -> Result<()> {
        let config = tempfile::tempdir()?;
        let path = config.path().join("settings.json");
        for text in [
            r#"{"updates":{"mode":"daily"}}"#,
            r#"{"updates":"manual"}"#,
            r#"{"updates":{"mode":1}}"#,
        ] {
            fs::write(&path, text)?;
            assert!(load(config.path()).is_err(), "{text}");
        }
        fs::write(&path, "{broken")?;
        assert!(save(config.path(), UpdateMode::Manual).is_err());
        assert_eq!(fs::read_to_string(&path)?, "{broken");
        Ok(())
    }
}
