//! Tells when `settings.json` or a theme file changed (SET-03). Editors often
//! write a new file and put it in place of the old one, so the folder is
//! watched and not the files.
use futures::channel::mpsc::{UnboundedReceiver, unbounded};
use notify::{EventKind, RecursiveMode, Watcher, event::ModifyKind};
use std::path::Path;

/// Whether the settings or the themes may be different after a change of
/// `path`. The schemas and temporary files of editors do not count.
fn counts(path: &Path) -> bool {
    let name = |path: &Path| {
        let name = path.file_name().unwrap_or_default();
        name.to_string_lossy().into_owned()
    };
    let within = path.parent().map(name);
    name(path) == "settings.json"
        || name(path) == "themes"
        || within.as_deref() == Some("themes") && path.extension().is_some_and(|e| e == "json")
}

/// The folder must exist. Ends when the second value is dropped.
pub fn watch(config: &Path) -> notify::Result<(UnboundedReceiver<()>, impl Send + use<>)> {
    let (changed, changes) = unbounded();
    let mut watcher = notify::recommended_watcher(move |event: notify::Result<notify::Event>| {
        // After an error, such as too many events, anything may have changed.
        let counts = event.is_err()
            || event.is_ok_and(|event| {
                let read = matches!(
                    event.kind,
                    EventKind::Access(_) | EventKind::Modify(ModifyKind::Metadata(_))
                );
                event.need_rescan() || !read && event.paths.iter().any(|path| counts(path))
            });
        if counts {
            let _ = changed.unbounded_send(());
        }
    })?;
    watcher.watch(config, RecursiveMode::Recursive)?;
    Ok((changes, watcher))
}

#[cfg(test)]
mod tests {
    use super::*;
    use futures::StreamExt;
    use std::{fs, time::Duration};

    #[test]
    fn only_settings_and_theme_files_count() {
        for (path, expected) in [
            ("config/settings.json", true),
            ("config/themes", true),
            ("config/themes/plum.json", true),
            ("config/settings.schema.json", false),
            ("config/settings.json.tmp", false),
            ("config/.tmp8sj2", false),
            ("config/themes/plum.json~", false),
        ] {
            assert_eq!(counts(Path::new(path)), expected, "{path}");
        }
    }

    #[tokio::test]
    async fn every_way_of_saving_is_seen() {
        let root = tempfile::tempdir().unwrap();
        let config = root.path().canonicalize().unwrap();
        let settings = config.join("settings.json");
        fs::write(&settings, "{}").unwrap();
        let (mut changes, _watcher) = watch(&config).unwrap();
        let mut seen = async |what: &str| {
            let first = tokio::time::timeout(Duration::from_secs(20), changes.next());
            assert!(first.await.unwrap().is_some(), "{what}");
            // The rest of the same change.
            loop {
                let more = tokio::time::timeout(Duration::from_millis(700), changes.next());
                if more.await.is_err() {
                    break;
                }
            }
        };
        // FSEvents may still tell about the file made above.
        tokio::time::sleep(Duration::from_millis(500)).await;
        fs::write(&settings, r#"{"language":"pl"}"#).unwrap();
        seen("written in place").await;
        crate::settings::write(&config, &settings, b"{}").unwrap();
        seen("replaced").await;
        fs::create_dir(config.join("themes")).unwrap();
        seen("a new folder").await;
        fs::write(config.join("themes/plum.json"), "{}").unwrap();
        seen("a new theme").await;
        fs::remove_file(&settings).unwrap();
        seen("removed").await;
    }
}
