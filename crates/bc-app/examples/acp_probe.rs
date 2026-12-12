//! Explicit live test. No prompt or paid inference by default.
use anyhow::{Result, bail, ensure};
use bc_core::AgentOutcome;
use bc_engine::{EngineHandle, Event, Profile};
use std::time::Duration;

fn main() -> Result<()> {
    let runtime = tokio::runtime::Runtime::new()?;
    let engine = bc_app::engine(&runtime);
    let mut args = std::env::args().skip(1);
    let filter = args.next().unwrap_or_else(|| "all".to_owned());
    let mode = args.next();
    ensure!(
        matches!(mode.as_deref(), None | Some("--live" | "--cancel")),
        "Expected --live or --cancel"
    );
    let profiles = bc_agent::PROFILES
        .into_iter()
        .filter(|p| filter == "all" || p.name.eq_ignore_ascii_case(&filter));
    let mut passed = 0;
    let mut failed = 0;
    for profile in profiles {
        println!("{} ...", profile.name);
        let result = runtime.block_on(async {
            tokio::time::timeout(
                Duration::from_secs(120),
                check(&engine, profile, mode.as_deref()),
            )
            .await
        });
        match result {
            Ok(Ok(())) => passed += 1,
            Ok(Err(err)) => {
                eprintln!("{err:#}");
                failed += 1;
            }
            Err(_) => {
                eprintln!("Timeout");
                failed += 1;
            }
        }
    }
    ensure!(
        passed > 0 && failed == 0,
        "{passed} passed, {failed} failed"
    );
    Ok(())
}

async fn check(engine: &EngineHandle, profile: Profile, mode: Option<&str>) -> Result<()> {
    let (mut session, mut events) = engine.connect(profile);
    let mut received_text = false;
    let mut stopping = mode == Some("--cancel");
    while let Some(event) = events.recv().await {
        if !session.apply(&event) {
            continue;
        }
        match event {
            Event::Ready(model) => {
                if let Some(model) = model {
                    println!("  Model: {model}");
                }
                println!("  ACP v1 initialize + session/new OK");
                if mode.is_none() {
                    return Ok(());
                }
                session.send("Reply with just OK. Do not call tools.".into())?;
            }
            Event::Started(_) if stopping => {
                tokio::time::sleep(Duration::from_millis(300)).await;
                session.stop();
            }
            Event::Text(_, text) => received_text |= !text.trim().is_empty(),
            Event::Finished(_, AgentOutcome::Completed) if !stopping => {
                ensure!(received_text, "No response text");
                println!("  session/prompt + text + end_turn OK");
                stopping = true;
                session.send("Count from 1 to 50 in words. Do not call tools.".into())?;
            }
            Event::Finished(_, AgentOutcome::Cancelled) if stopping => {
                println!("  session/cancel + cancelled OK");
                return Ok(());
            }
            Event::Finished(_, outcome) => bail!("Unexpected stop reason {outcome:?}"),
            Event::Disconnected(reason) => bail!("{reason}"),
            _ => {}
        }
    }
    bail!("Lost event stream")
}
