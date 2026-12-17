//! One turn of an installed agent against a local stand-in of its API, started
//! the same way as in the application. Run by `scripts/agents/instructions-probe.mjs`,
//! which builds the project, the sandbox and the stand-in.
//! `instructions_probe <claude|codex|kilo> <project folder>`; a made-up API key
//! can come as a line on stdin, so no argument or variable ever holds it.
use anyhow::{Context, Result, bail, ensure};
use bc_core::AgentOutcome;
use bc_engine::{
    EngineHandle, Event, Picks, SessionPlan, Workdir,
    secrets::{ApiKey, SecretStore},
};
use std::time::Duration;

fn main() -> Result<()> {
    // Only a debug build with these three keeps keys in memory. Anything else
    // would open the user's keychain.
    ensure!(
        cfg!(debug_assertions)
            && [
                "BETTER_CODE_DATA_DIR",
                "BETTER_CODE_AGENTS_DIR",
                "BC_UI_CAPTURE"
            ]
            .iter()
            .all(|name| std::env::var_os(name).is_some()),
        "Needs a debug build, isolated BETTER_CODE_DATA_DIR and BETTER_CODE_AGENTS_DIR, and BC_UI_CAPTURE"
    );
    let mut args = std::env::args().skip(1);
    let id = args.next().context("Expected an agent")?;
    let folder = std::path::PathBuf::from(args.next().context("Expected a folder")?);
    let profile = bc_agent::PROFILES
        .into_iter()
        .find(|profile| profile.id == id)
        .context("Unknown agent")?;
    let mut key = String::new();
    std::io::stdin().read_line(&mut key)?;
    if !key.trim().is_empty() {
        ensure!(key.starts_with("fake-"), "Only a made-up key");
        let key = ApiKey::new(key.trim().into()).map_err(|_| anyhow::anyhow!("Invalid key"))?;
        bc_platform::secrets::SystemSecretStore::shared()
            .and_then(|store| store.write(profile.id, &key))
            .map_err(|_| anyhow::anyhow!("No store for the key"))?;
    }
    let runtime = tokio::runtime::Runtime::new()?;
    let store = std::sync::Arc::new(bc_engine::MemoryStore::default());
    let engine = bc_app::engine(&runtime, store);
    runtime.block_on(async {
        tokio::time::timeout(Duration::from_secs(90), async {
            engine.trust(folder.clone()).await?;
            let (mut session, mut events) = engine.connect(
                EngineHandle::new_thread_id(),
                profile,
                SessionPlan {
                    workdir: Workdir::Project(folder),
                    resume: None,
                    picks: Picks::default(),
                },
            );
            while let Some(event) = events.recv().await {
                if !session.apply(&event) {
                    continue;
                }
                match event {
                    Event::Ready(ready) => {
                        println!("model {}", ready.model().unwrap_or("-"));
                        // Commands and MCP servers can come a moment later.
                        tokio::time::sleep(Duration::from_secs(3)).await;
                        session.send("PROBE_PROMPT".into())?;
                    }
                    Event::Commands(commands) => {
                        for command in commands {
                            println!("command {}", command.name);
                        }
                    }
                    Event::Finished(_, AgentOutcome::Completed) => return Ok(()),
                    Event::Finished(_, outcome) => bail!("The turn ended with {outcome:?}"),
                    Event::Disconnected(reason) => bail!("{reason}"),
                    _ => {}
                }
            }
            bail!("Lost event stream")
        })
        .await
        .context("Timeout")?
    })
}
