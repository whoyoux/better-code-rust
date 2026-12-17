#![cfg_attr(all(windows, not(debug_assertions)), windows_subsystem = "windows")]

use bc_app::logs::Logs;
use bc_engine::{DisabledReason, MemoryStore, StateStore, UpdateError, Updates};
use bc_i18n::app as t;
use bc_platform::updates::{StartupAction, begin_startup};
use bc_store::SqliteStore;
use std::{path::PathBuf, sync::Arc};
use tracing::{error, info, warn};

mod desktop;
mod project;
mod settings;
mod themes;
mod watch;

fn main() -> anyhow::Result<()> {
    // The helper that reads an iOS simulator is this same program. It has
    // nothing to do with the data, the logs and the updates.
    #[cfg(target_os = "macos")]
    {
        let mut arguments = std::env::args_os().skip(1);
        if arguments
            .next()
            .is_some_and(|one| one == bc_devices::HELPER)
        {
            bc_devices::run_helper(arguments);
        }
    }
    // Velopack's install and uninstall hooks may exit here, before any window
    // and before the log creates its folder.
    let first_run = bc_platform::updates::run_installer_hooks();
    let log_dir = bc_platform::logs_dir().ok();
    let logs = log_dir.clone().map(bc_app::logs::start);
    info!(
        event = "app.started",
        version = env!("CARGO_PKG_VERSION"),
        os = std::env::consts::OS,
        arch = std::env::consts::ARCH
    );
    let result = run(log_dir, logs.clone(), first_run);
    match &result {
        Ok(()) => info!(event = "app.stopped"),
        Err(error) => error!(event = "app.failed", kind = class(error)),
    }
    if let Some(logs) = &logs {
        logs.flush();
    }
    let Err(error) = result else {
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

/// The error's class for the log.
fn class(error: &anyhow::Error) -> &'static str {
    if error.is::<bc_store::AlreadyRunning>() {
        "already_running"
    } else {
        bc_engine::error::class(error)
    }
}

fn run(log_dir: Option<PathBuf>, logs: Option<Logs>, first_run: bool) -> anyhow::Result<()> {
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
            Err(error) => Err(error.context(t::update_needs_repair())),
            Ok(StartupAction::Restarting) => return Ok(()),
            Ok(StartupAction::Continue {
                confirmation: pending,
                warning: message,
            }) => {
                confirmation = pending;
                warning = message;
                if confirmation.is_some() {
                    info!(event = "update.trial");
                }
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
            error!(event = "store.unavailable", kind = class(&error));
            warning = Some(t::chats_not_saved(&error));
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
        warning = Some(t::update_not_installed().into());
    }
    // A trial must not acknowledge a version that cannot read the user's data.
    let trial = confirmation.is_some();
    let threads = startup_read(
        runtime.block_on(store.threads()),
        trial,
        &mut warning,
        t::read_chats(),
    )?;
    let default_model = startup_read(
        runtime.block_on(store.default_model()),
        trial,
        &mut warning,
        t::read_last_model(),
    )?;
    let drafts = startup_read(
        runtime.block_on(store.drafts()),
        trial,
        &mut warning,
        t::read_drafts(),
    )?;
    let unsaved = startup_read(
        runtime.block_on(store.unsaved_files()),
        trial,
        &mut warning,
        t::read_drafts(),
    )?;
    let trusted = startup_read(
        runtime.block_on(store.trusted_folders()),
        trial,
        &mut warning,
        t::read_trusted(),
    )?;
    let disabled_providers = startup_read(
        runtime.block_on(store.disabled_providers()),
        trial,
        &mut warning,
        t::read_providers(),
    )?;
    let choice_names = startup_read(
        runtime.block_on(store.choice_names()),
        trial,
        &mut warning,
        t::read_names(),
    )?;
    let color_mode = startup_read(
        runtime.block_on(store.color_mode()),
        trial,
        &mut warning,
        t::read_color_mode(),
    )?;
    let files_width = startup_read(
        runtime.block_on(store.files_width()),
        trial,
        &mut warning,
        t::read_files_width(),
    )?;
    // Copies left by discarded drafts. A trial database may yet be dropped.
    if !trial
        && let Some(sqlite) = &sqlite
        && let (Ok(used), Ok(attachments)) = (sqlite.copies_in_use(), bc_app::attachments())
    {
        let _ = attachments.retain(&used);
    }
    let confirm_startup = confirmation.map(|pending| {
        let sqlite = sqlite.clone().expect("trial database");
        Box::new(move || {
            pending
                .confirm(|| sqlite.confirm_update())
                .map_err(|error| {
                    error!(event = "update.trial_failed", kind = class(&error));
                    let mut failure =
                        trial_failure(&error).unwrap_or_else(|| bc_ui::StartupFailure {
                            message: t::update_unconfirmed().into(),
                            detail: format!("{error:#}"),
                        });
                    // This process still holds the database.
                    failure.message += t::close_first();
                    failure
                })
        }) as Box<dyn FnOnce() -> Result<(), bc_ui::StartupFailure>>
    });
    let config = bc_platform::config_dir().ok();
    let mut settings_problem = None;
    let settings = match config.as_deref().map(settings::read) {
        None => settings::Settings::default(),
        Some(Ok(settings)) => settings,
        Some(Err(error)) => {
            warn!(event = "settings.not_read", kind = class(&error));
            let problem = t::settings_not_read(&error);
            settings_problem = Some(problem.clone());
            warning.get_or_insert(problem);
            settings::Settings::default()
        }
    };
    let (themes, theme_problems) = match &config {
        Some(dir) => themes::load(dir, &settings),
        None => Default::default(),
    };
    if let Some(problem) = settings.problems.iter().chain(&theme_problems).next() {
        warn!(event = "settings.wrong_field");
        settings_problem = Some(problem.clone());
        warning.get_or_insert_with(|| problem.clone());
    }
    if let Some(dir) = &config
        && let Err(error) = settings::write_schemas(dir, &themes)
    {
        // Only editors miss them.
        warn!(event = "settings.no_schema", kind = class(&error));
    }
    let theme_files = config.clone().map(|dir| {
        std::sync::Arc::new(themes::ConfigThemes(dir)) as std::sync::Arc<dyn bc_ui::ThemeFiles>
    });
    let agent_settings = config.clone().map(|dir| {
        std::sync::Arc::new(project::ConfigAgents(dir)) as std::sync::Arc<dyn bc_ui::AgentSettings>
    });
    let agents = settings.agents.clone().unwrap_or_default();
    let mode = settings.update_mode.unwrap_or_default();
    let coordinator = if sqlite.is_some() {
        bc_platform::updates::start(version, mode, runtime.handle())
    } else {
        Updates::disabled(DisabledReason::NoDataDirectory)
    };
    let save_language = config.clone().map(|dir| {
        std::sync::Arc::new(move |lang| {
            settings::save_language(&dir, lang).map_err(|error| format!("{error:#}"))
        }) as bc_ui::SaveLanguage
    });
    let save_notifications = config.clone().map(|dir| {
        std::sync::Arc::new(move |wanted| {
            settings::save_notifications(&dir, wanted).map_err(|error| format!("{error:#}"))
        }) as bc_ui::SaveNotifications
    });
    let usual = bc_ui::Notifications::default();
    let notifications = bc_ui::Notifications {
        enabled: settings.notifications.unwrap_or(usual.enabled),
        chat_titles: settings.notification_titles.unwrap_or(usual.chat_titles),
    };
    let desktop = config
        .as_deref()
        .and_then(|dir| desktop::offer(dir, first_run));
    let updates = bc_ui::AppUpdates {
        updates: coordinator.clone(),
        version,
        save_mode: config.map(|dir| {
            std::sync::Arc::new(move |mode| {
                settings::save_update_mode(&dir, mode).map_err(|error| format!("{error:#}"))
            }) as bc_ui::SaveMode
        }),
    };
    let engine = bc_app::engine(&runtime, store).with_trusted(trusted);
    let shutdown = move || -> anyhow::Result<()> {
        bc_platform::terminal::close_all();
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
            settings_problem,
            save_language,
            notifications,
            save_notifications,
            agents,
            agent_settings,
            app_id: bc_platform::updates::app_user_model_id(),
            log_dir,
            desktop,
            threads,
            drafts,
            unsaved,
            warning,
            default_model,
            disabled_providers,
            choice_names,
            color_mode,
            files_width,
            devices: bc_platform::devices(),
            updates,
            confirm_startup,
            #[cfg(target_os = "macos")]
            on_terminate: Some(Box::new(move || {
                if let Err(error) = shutdown() {
                    error!(event = "app.shutdown_failed", kind = class(&error));
                    eprintln!("{}", t::update_not_handed(&error));
                }
                info!(event = "app.stopped");
                if let Some(logs) = logs {
                    logs.flush();
                }
            })),
        },
    );
    #[cfg(not(target_os = "macos"))]
    {
        drop(logs);
        shutdown()?;
    }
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
            error!(event = "store.not_read", kind = class(&error));
            warning.get_or_insert_with(|| t::not_read(label, &error));
            Ok(T::default())
        }
    }
}
