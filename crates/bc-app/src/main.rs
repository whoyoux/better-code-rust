#![cfg_attr(all(windows, not(debug_assertions)), windows_subsystem = "windows")]

fn main() -> anyhow::Result<()> {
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
    bc_ui::run(
        bc_app::engine(&runtime, store),
        &bc_agent::PROFILES,
        bc_ui::Startup {
            threads,
            warning,
            default_model,
            disabled_providers,
        },
    );
    Ok(())
}
