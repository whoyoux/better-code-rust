use bc_engine::{EngineHandle, Launcher, MemoryStore, StateStore};
use std::sync::Arc;

pub mod providers;

pub fn engine(runtime: &tokio::runtime::Runtime, store: Arc<dyn StateStore>) -> EngineHandle {
    let launcher: Arc<dyn Launcher> = Arc::new(bc_platform::LocalLauncher);
    EngineHandle::new(
        runtime.handle().clone(),
        Arc::new(bc_agent::AcpDriver(launcher.clone())),
        store,
    )
    .with_providers(Arc::new(providers::LocalProviders(launcher)))
    .with_files(Arc::new(bc_platform::files::LocalFiles))
}

/// The user's database, or an in-memory store with a warning to show when it
/// cannot be opened (e.g. another instance holds it). Never a silent fallback.
pub fn open_store() -> (Arc<dyn StateStore>, Option<String>) {
    match bc_platform::data_dir().and_then(|dir| bc_store::SqliteStore::open(&dir)) {
        Ok(store) => (Arc::new(store), None),
        Err(error) => (
            Arc::new(MemoryStore::default()),
            Some(format!(
                "Rozmowy z tego okna nie zostaną zapisane. {error:#}"
            )),
        ),
    }
}
