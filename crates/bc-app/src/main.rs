#![cfg_attr(all(windows, not(debug_assertions)), windows_subsystem = "windows")]

mod themes;
mod update_mode;

fn main() -> anyhow::Result<()> {
    // Velopack's install and uninstall hooks may exit here, before any window.
    bc_platform::updates::run_installer_hooks();
    let runtime = tokio::runtime::Runtime::new()?;
    let (store, mut warning) = bc_app::open_store();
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
    let updates = bc_ui::AppUpdates {
        // Disabled with a reason in Cargo builds and without a pinned key.
        updates: bc_platform::updates::start(version, mode, runtime.handle()),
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
    Ok(())
}
