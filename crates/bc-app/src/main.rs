#![cfg_attr(all(windows, not(debug_assertions)), windows_subsystem = "windows")]

fn main() -> anyhow::Result<()> {
    let runtime = tokio::runtime::Runtime::new()?;
    bc_ui::run(bc_app::engine(&runtime), &bc_agent::PROFILES);
    Ok(())
}
