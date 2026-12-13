#![cfg_attr(all(windows, not(debug_assertions)), windows_subsystem = "windows")]

use bc_engine::{DisabledReason, MemoryStore, StateStore, UpdateError, Updates};
use bc_store::SqliteStore;
use std::sync::Arc;

mod themes;
mod update_mode;

fn main() -> anyhow::Result<()> {
    // Velopack's install and uninstall hooks may exit here, before any window.
    bc_platform::updates::run_installer_hooks();
    let runtime = tokio::runtime::Runtime::new()?;
    // Keep a concrete owner for the shutdown barrier. A fallback window
    // must never update an installation another instance may still be using.
    let (store, sqlite, mut warning): (Arc<dyn StateStore>, _, _) =
        match bc_platform::data_dir().and_then(|dir| SqliteStore::open(&dir)) {
            Ok(store) => {
                let store = Arc::new(store);
                (store.clone(), Some(store), None)
            }
            Err(error) => (
                Arc::new(MemoryStore::default()),
                None,
                Some(format!(
                    "Rozmowy z tego okna nie zostaną zapisane. {error:#}"
                )),
            ),
        };
    let failed = bc_platform::data_dir()
        .ok()
        .map(|dir| dir.join("update-failed"));
    if sqlite.is_some()
        && failed
            .as_ref()
            .is_some_and(|path| std::fs::remove_file(path).is_ok())
    {
        warning = Some("Nie udało się zainstalować aktualizacji przy ostatnim wyjściu. Sprawdź aktualizacje ponownie w ustawieniach.".into());
    }
    let threads = runtime.block_on(store.threads()).unwrap_or_else(|error| {
        warning.get_or_insert(format!("Nie udało się wczytać rozmów: {error:#}"));
        Vec::new()
    });
    let default_model = runtime
        .block_on(store.default_model())
        .unwrap_or_else(|error| {
            warning.get_or_insert(format!(
                "Nie udało się odczytać ostatniego modelu: {error:#}"
            ));
            None
        });
    let disabled_providers = runtime
        .block_on(store.disabled_providers())
        .unwrap_or_else(|error| {
            warning.get_or_insert(format!(
                "Nie udało się odczytać ustawień dostawców: {error:#}"
            ));
            Vec::new()
        });
    // Only labels: without them the UI shows the agents' own ids.
    let choice_names = runtime.block_on(store.choice_names()).unwrap_or_default();
    let color_mode = runtime.block_on(store.color_mode()).unwrap_or_default();
    let themes = bc_platform::config_dir()
        .and_then(|dir| themes::load(&dir))
        .unwrap_or_else(|error| {
            warning.get_or_insert(format!("Nie udało się wczytać motywu. {error:#}"));
            bc_theme::ThemeStore::new()
        });
    let theme_files = bc_platform::config_dir().ok().map(|dir| {
        std::sync::Arc::new(themes::ConfigThemes(dir)) as std::sync::Arc<dyn bc_ui::ThemeFiles>
    });
    let config = bc_platform::config_dir().ok();
    let mode = config
        .as_deref()
        .map(update_mode::load)
        .transpose()
        .unwrap_or_else(|error| {
            warning.get_or_insert(format!("Ustawienia aktualizacji: {error:#}"));
            None
        })
        .unwrap_or_default();
    let version = env!("CARGO_PKG_VERSION");
    let coordinator = if sqlite.is_some() {
        bc_platform::updates::start(version, mode, runtime.handle())
    } else {
        Updates::disabled(DisabledReason::NoDataDirectory)
    };
    let updates = bc_ui::AppUpdates {
        updates: coordinator.clone(),
        version,
        save_mode: config.map(|dir| {
            std::sync::Arc::new(move |mode| {
                update_mode::save(&dir, mode).map_err(|error| format!("{error:#}"))
            }) as bc_ui::SaveMode
        }),
    };
    bc_ui::run(
        bc_app::engine(&runtime, store),
        &bc_agent::PROFILES,
        bc_ui::Startup {
            themes,
            theme_files,
            threads,
            warning,
            default_model,
            disabled_providers,
            choice_names,
            color_mode,
            updates,
        },
    );
    // GPUI has released the sessions. Join the runtime (including ACP
    // drivers and their child guards) before closing the writer queue.
    drop(runtime);
    if let Some(sqlite) = sqlite {
        coordinator
            .install_on_exit(|| {
                sqlite
                    .close_for_update()
                    .map_err(|error| UpdateError::Storage(format!("{error:#}")))
            })
            .inspect_err(|_| {
                // The window is gone and release builds have no console.
                if let Some(path) = failed {
                    let _ = std::fs::File::create_new(path);
                }
            })?;
    }
    Ok(())
}
