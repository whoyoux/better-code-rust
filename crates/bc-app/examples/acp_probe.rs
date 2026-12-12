//! Explicit live test. No prompt or paid inference by default.
//! `--live`: prompt, then stop a second prompt. `--cancel`: stop the first prompt.
//! Set `BETTER_CODE_DATA_DIR` to store the turns in that directory's SQLite database.
//! `--permission`: read a file outside the session directory, approving the first "allow" option.
use anyhow::{Result, bail, ensure};
use bc_core::AgentOutcome;
use bc_engine::{EngineHandle, Event, Profile};
use std::time::Duration;

fn main() -> Result<()> {
    let runtime = tokio::runtime::Runtime::new()?;
    // Never touches the user's history unless a data directory is given explicitly.
    let store: std::sync::Arc<dyn bc_engine::StateStore> =
        if std::env::var_os("BETTER_CODE_DATA_DIR").is_some() {
            let (store, warning) = bc_app::open_store();
            ensure!(warning.is_none(), "{}", warning.unwrap_or_default());
            store
        } else {
            std::sync::Arc::new(bc_engine::MemoryStore::default())
        };
    let engine = bc_app::engine(&runtime, store);
    let mut args = std::env::args().skip(1);
    let filter = args.next().unwrap_or_else(|| "all".to_owned());
    let mode = args.next();
    ensure!(
        matches!(
            mode.as_deref(),
            None | Some("--live" | "--cancel" | "--permission")
        ),
        "Expected --live, --cancel or --permission"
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
                Duration::from_secs(if mode.as_deref() == Some("--permission") {
                    300
                } else {
                    120
                }),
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
    let (mut session, mut events) = engine.connect(EngineHandle::new_thread_id(), profile);
    let mut received_text = false;
    let mut stopping = mode == Some("--cancel");
    let permission = mode == Some("--permission");
    let (mut asked, mut resolved) = (0, 0);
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
                session.send(if permission {
                    // Outside the session directory, so agents ask before reading it.
                    let readme = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
                        .join("../../README.md")
                        .canonicalize()?;
                    format!(
                        "Use your file read tool to read {} and reply with just its first \
                         heading.",
                        readme.display()
                    )
                } else {
                    "Reply with just OK. Do not call tools.".into()
                })?;
            }
            Event::PermissionRequested(_, request) => {
                asked += 1;
                let labels: Vec<_> = request.options.iter().map(|o| o.label.as_str()).collect();
                println!("  Permission: {} {labels:?}", request.title);
                let allow = request.options.iter().find(|o| o.kind.allows());
                ensure!(
                    allow.is_some_and(|o| request.answer(&o.id)),
                    "No allow option"
                );
            }
            Event::PermissionResolved(..) => resolved += 1,
            Event::Finished(_, AgentOutcome::Completed) if permission => {
                if asked == 0 {
                    println!("  WARN: agent did not ask for permission (auto-approved)");
                } else {
                    ensure!(asked == resolved, "{asked} asked, {resolved} resolved");
                    println!("  session/request_permission + allow + end_turn OK");
                }
                return Ok(());
            }
            Event::Started(_) if stopping => {
                tokio::time::sleep(Duration::from_millis(300)).await;
                session.stop();
            }
            Event::Text(_, text) => {
                if permission {
                    print!("{text}");
                }
                received_text |= !text.trim().is_empty();
            }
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
