use bc_engine::EngineHandle;
use std::sync::Arc;

pub fn engine(runtime: &tokio::runtime::Runtime) -> EngineHandle {
    EngineHandle::new(
        runtime.handle().clone(),
        Arc::new(bc_agent::AcpDriver(Arc::new(bc_platform::LocalLauncher))),
    )
}
