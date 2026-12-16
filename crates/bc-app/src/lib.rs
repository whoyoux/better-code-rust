use bc_engine::{EngineHandle, Launcher, MemoryStore, StateStore};
use bc_i18n::app as t;
use std::sync::Arc;

pub mod logs;
pub mod providers;

pub fn engine(runtime: &tokio::runtime::Runtime, store: Arc<dyn StateStore>) -> EngineHandle {
    let launcher: Arc<dyn Launcher> = Arc::new(bc_platform::LocalLauncher);
    let engine = EngineHandle::new(
        runtime.handle().clone(),
        Arc::new(bc_agent::AcpDriver(launcher.clone())),
        store,
    )
    .with_providers(Arc::new(providers::LocalProviders(launcher)))
    .with_files(Arc::new(bc_platform::files::LocalFiles))
    .with_repository(Arc::new(bc_platform::git::LocalGit))
    .with_checkpoints(Arc::new(bc_platform::git::LocalGit))
    .with_languages(Arc::new(bc_platform::lsp::LocalLanguages))
    .with_terminals(Arc::new(bc_platform::terminal::LocalTerminals));
    match attachments() {
        Ok(attachments) => engine.with_attachments(Arc::new(attachments)),
        Err(error) => {
            tracing::warn!(
                event = "attachments.unavailable",
                kind = bc_engine::error::class(&error)
            );
            engine
        }
    }
}

/// Where attached images are kept.
pub fn attachments() -> anyhow::Result<bc_platform::attachments::LocalAttachments> {
    let data = bc_platform::data_dir()?;
    Ok(bc_platform::attachments::LocalAttachments::new(&data))
}

/// The user's database, or an in-memory store with a warning to show when it
/// cannot be opened (e.g. another instance holds it). Never a silent fallback.
pub fn open_store() -> (Arc<dyn StateStore>, Option<String>) {
    match bc_platform::data_dir().and_then(|dir| bc_store::SqliteStore::open(&dir)) {
        Ok(store) => (Arc::new(store), None),
        Err(error) => (
            Arc::new(MemoryStore::default()),
            Some(t::chats_not_saved(&error)),
        ),
    }
}
