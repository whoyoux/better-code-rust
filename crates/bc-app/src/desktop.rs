//! The question about a desktop shortcut in `settings.json` (DSK-03o):
//! `{"desktop_shortcut": "ask" | "answered"}`. Whether there is a shortcut
//! only the desktop knows, so it is not saved.
use anyhow::Result;
use bc_platform::desktop_shortcut::DesktopShortcut;
use std::path::{Path, PathBuf};
use std::sync::Arc;

const KEY: &str = "desktop_shortcut";

/// Whether to ask now. The question waits for an answer also after a restart,
/// and never comes back once it has one. Who only updates is not asked.
fn pending(config: &Path, first_run: bool) -> Result<bool> {
    let settings = crate::themes::read_settings(config)?;
    let saved = settings
        .as_ref()
        .and_then(|settings| settings.get(KEY)?.as_str());
    match saved {
        Some("ask") => Ok(true),
        Some(_) => Ok(false),
        None if first_run => {
            save(config, "ask")?;
            Ok(true)
        }
        None => Ok(false),
    }
}

fn save(config: &Path, state: &str) -> Result<()> {
    crate::themes::update_settings(config, |settings| {
        settings[KEY] = state.into();
        Ok(())
    })
}

struct Installed {
    shortcut: DesktopShortcut,
    config: PathBuf,
}

impl bc_ui::DesktopShortcut for Installed {
    fn exists(&self) -> bool {
        self.shortcut.exists()
    }

    fn set(&self, wanted: bool) -> Result<(), String> {
        let done = if wanted {
            self.shortcut.add()
        } else {
            self.shortcut.remove()
        };
        done.map_err(|error| format!("{error:#}"))
    }

    fn answered(&self) -> Result<(), String> {
        save(&self.config, "answered").map_err(|error| format!("{error:#}"))
    }
}

/// `None` hides the question and the option: on macOS and for the ZIP.
pub fn offer(config: &Path, first_run: bool) -> Option<bc_ui::DesktopOffer> {
    let shortcut = DesktopShortcut::of_installation()?;
    // An unreadable file is reported with the theme. Do not nag then.
    let ask = pending(config, first_run).unwrap_or(false) && !shortcut.exists();
    Some(bc_ui::DesktopOffer {
        shortcut: Arc::new(Installed {
            shortcut,
            config: config.into(),
        }),
        ask,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn asks_after_an_installation_until_the_answer_and_never_again() -> Result<()> {
        let config = tempfile::tempdir()?;
        let root = config.path();
        // An update, or the first version with the question.
        assert!(!pending(root, false)?);
        assert!(!root.join("settings.json").exists());
        assert!(pending(root, true)?);
        // Closed without an answer.
        assert!(pending(root, false)?);
        save(root, "answered")?;
        assert!(!pending(root, false)?);
        // Installed again.
        assert!(!pending(root, true)?);
        Ok(())
    }

    #[test]
    fn keeps_other_settings_and_a_broken_file() -> Result<()> {
        let config = tempfile::tempdir()?;
        let path = config.path().join("settings.json");
        std::fs::write(&path, r#"{"language":"pl"}"#)?;
        assert!(pending(config.path(), true)?);
        let saved = bc_theme::parse_json("t", &std::fs::read_to_string(&path)?)?;
        assert_eq!(saved["language"], "pl");
        std::fs::write(&path, "{broken")?;
        assert!(pending(config.path(), true).is_err());
        assert_eq!(std::fs::read_to_string(&path)?, "{broken");
        Ok(())
    }
}
