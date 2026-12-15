#![cfg_attr(all(windows, not(debug_assertions)), windows_subsystem = "windows")]

#[cfg(windows)]
fn main() -> anyhow::Result<()> {
    bc_i18n::set_lang(bc_platform::saved_language());
    bc_platform::updates::start_windows_ui(env!("CARGO_PKG_VERSION"), bc_store::SqliteStore::lock)
}

#[cfg(not(windows))]
fn main() {}
