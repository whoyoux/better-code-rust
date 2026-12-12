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
    bc_ui::run(
        bc_app::engine(&runtime, store),
        &bc_agent::PROFILES,
        bc_ui::Startup {
            threads,
            warning,
            default_model,
        },
    );
    Ok(())
}
