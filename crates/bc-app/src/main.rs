#![cfg_attr(all(windows, not(debug_assertions)), windows_subsystem = "windows")]

use bc_engine::{DisabledReason, MemoryStore, StateStore, UpdateError, Updates};
use bc_platform::updates::{StartupAction, begin_startup};
use bc_store::SqliteStore;
use std::sync::Arc;

mod themes;
mod update_mode;

fn main() -> anyhow::Result<()> {
    let Err(error) = run() else {
        return Ok(());
    };
    // `run` has released the database, so the user can start again at once.
    match trial_failure(&error) {
        Some(failure) => bc_ui::show_failure(failure),
        None => Err(error),
    }
}

/// The message for an error that ended the trial start of an update.
fn trial_failure(error: &anyhow::Error) -> Option<bc_ui::StartupFailure> {
    let data = bc_platform::data_dir().ok()?;
    let message = bc_platform::updates::failed_start(&data, env!("CARGO_PKG_VERSION"))?;
    Some(bc_ui::StartupFailure {
        message,
        detail: format!("{error:#}"),
    })
}

fn run() -> anyhow::Result<()> {
    // Velopack's install and uninstall hooks may exit here, before any window.
    bc_platform::updates::run_installer_hooks();
    bc_i18n::set_lang(bc_platform::saved_language());
    let runtime = tokio::runtime::Runtime::new()?;
    // Keep a concrete owner for the shutdown barrier. A fallback window
    // must never update an installation another instance may still be using.
    let version = env!("CARGO_PKG_VERSION");
    let mut confirmation = None;
    let mut warning = None;
    let locked = bc_platform::data_dir().and_then(|dir| {
        let lock = SqliteStore::lock(&dir)?;
        Ok((dir, lock))
    });
    let opened = match locked {
        Ok((dir, lock)) => match begin_startup(&dir, version) {
            Err(error) => {
                Err(error.context("Aktualizacja wymaga naprawy. Dane pozostają na dysku."))
            }
            Ok(StartupAction::Restarting) => return Ok(()),
            Ok(StartupAction::Continue {
                confirmation: pending,
                warning: message,
            }) => {
                confirmation = pending;
                warning = message;
                SqliteStore::open_locked(lock, confirmation.is_some())
            }
        },
        Err(error) => Err(error),
    };
    let (store, sqlite): (Arc<dyn StateStore>, _) = match opened {
        Ok(store) => {
            let store = Arc::new(store);
            (store.clone(), Some(store))
        }
        Err(error) if confirmation.is_some() => return Err(error),
        Err(error) => {
            warning = Some(format!(
                "Rozmowy z tego okna nie zostaną zapisane. {error:#}"
            ));
            (Arc::new(MemoryStore::default()), None)
        }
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
    // A trial must not acknowledge a version that cannot read the user's data.
    let trial = confirmation.is_some();
    let threads = startup_read(
        runtime.block_on(store.threads()),
        trial,
        &mut warning,
        "rozmów",
    )?;
    let default_model = startup_read(
        runtime.block_on(store.default_model()),
        trial,
        &mut warning,
        "ostatniego modelu",
    )?;
    let disabled_providers = startup_read(
        runtime.block_on(store.disabled_providers()),
        trial,
        &mut warning,
        "ustawień dostawców",
    )?;
    let choice_names = startup_read(
        runtime.block_on(store.choice_names()),
        trial,
        &mut warning,
        "nazw ustawień",
    )?;
    let color_mode = startup_read(
        runtime.block_on(store.color_mode()),
        trial,
        &mut warning,
        "trybu kolorów",
    )?;
    let confirm_startup = confirmation.map(|pending| {
        let sqlite = sqlite.clone().expect("trial database");
        Box::new(move || {
            pending
                .confirm(|| sqlite.confirm_update())
                .map_err(|error| {
                    let mut failure =
                        trial_failure(&error).unwrap_or_else(|| bc_ui::StartupFailure {
                            message: "Nie udało się potwierdzić aktualizacji.".into(),
                            detail: format!("{error:#}"),
                        });
                    // This process still holds the database.
                    failure.message += " Najpierw zamknij to okno.";
                    failure
                })
        }) as Box<dyn FnOnce() -> Result<(), bc_ui::StartupFailure>>
    });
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
    let coordinator = if sqlite.is_some() {
        bc_platform::updates::start(version, mode, runtime.handle())
    } else {
        Updates::disabled(DisabledReason::NoDataDirectory)
    };
    let save_language = config.clone().map(|dir| {
        std::sync::Arc::new(move |lang| {
            themes::save_language(&dir, lang).map_err(|error| format!("{error:#}"))
        }) as bc_ui::SaveLanguage
    });
    let updates = bc_ui::AppUpdates {
        updates: coordinator.clone(),
        version,
        save_mode: config.map(|dir| {
            std::sync::Arc::new(move |mode| {
                update_mode::save(&dir, mode).map_err(|error| format!("{error:#}"))
            }) as bc_ui::SaveMode
        }),
    };
    let engine = bc_app::engine(&runtime, store);
    let shutdown = move || -> anyhow::Result<()> {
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
    };
    bc_ui::run(
        engine,
        &bc_agent::PROFILES,
        bc_ui::Startup {
            themes,
            theme_files,
            save_language,
            threads,
            warning,
            default_model,
            disabled_providers,
            choice_names,
            color_mode,
            updates,
            confirm_startup,
            #[cfg(target_os = "macos")]
            on_terminate: Some(Box::new(move || {
                if let Err(error) = shutdown() {
                    eprintln!("Nie udało się przekazać aktualizacji: {error:#}");
                }
            })),
        },
    );
    #[cfg(not(target_os = "macos"))]
    shutdown()?;
    Ok(())
}

fn startup_read<T: Default>(
    result: anyhow::Result<T>,
    trial: bool,
    warning: &mut Option<String>,
    label: &str,
) -> anyhow::Result<T> {
    match result {
        Ok(value) => Ok(value),
        Err(error) if trial => Err(error),
        Err(error) => {
            warning.get_or_insert_with(|| format!("Nie udało się odczytać {label}: {error:#}"));
            Ok(T::default())
        }
    }
}
