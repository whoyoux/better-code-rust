//! `--usage`: capabilities and measurement types only. No account keys.
//! Sends two prompts only if the installed entry matches the bundled offline fixture.
//! `--usage-live <model> [effort] [resume]`: one real turn with exactly this model,
//! then the numbers Better Code received. Needs isolated directories. May cost money.
//! `resume` continues the provider's latest saved thread.
//! Explicit live test. No prompt or paid inference by default.
//! `--live`: prompt, then stop a second prompt. `--cancel`: stop the first prompt.
//! Set `BETTER_CODE_DATA_DIR` to store the turns in that directory's SQLite database.
//! `--permission`: read a file outside the session directory, approving the first "allow" option.
//! `--resume`: one turn, reconnect with `session/load`, check the agent remembers it.
//! `--settings` (or `--modes`): list the agent's modes, models and effort levels,
//! switch each and back, then open a session with other ones. No prompt.
//! `--providers`: Node.js, adapter version, sign-in state and the advertised sign-in
//! methods. `--providers-deep` also opens a session. Neither signs in nor prompts.
//! `--install`: download and install the pinned adapter into `BETTER_CODE_AGENTS_DIR`
//! (required, so the user's adapters are never replaced by a probe).
//! Agents work in a temporary project folder, never in the user's data directory.
use anyhow::{Result, bail, ensure};
use bc_core::AgentOutcome;
use bc_engine::{
    AuthKind, EngineHandle, Event, InstallEvent, Logout, Picks, Profile, ProviderState, Ready,
    Session, SessionPlan, Setting, Workdir,
};
use std::time::Duration;
use tokio::sync::mpsc;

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
    let mut args = std::env::args().skip(1);
    let filter = args.next().unwrap_or_else(|| "all".to_owned());
    let mode = args.next();
    let live_usage = mode.as_deref() == Some("--usage-live");
    let (model, effort, again) = (args.next(), args.next(), args.next());
    ensure!(
        !live_usage || (model.is_some() && filter != "all"),
        "--usage-live needs one provider and a model"
    );
    let engine = if live_usage || mode.as_deref() == Some("--usage") {
        ensure!(
            std::env::var_os("BETTER_CODE_DATA_DIR").is_some()
                && std::env::var_os("BETTER_CODE_AGENTS_DIR").is_some(),
            "--usage(-live) needs isolated BETTER_CODE_DATA_DIR and BETTER_CODE_AGENTS_DIR"
        );
        EngineHandle::new(
            runtime.handle().clone(),
            std::sync::Arc::new(bc_agent::AcpDriver(std::sync::Arc::new(PlainLauncher))),
            store,
        )
    } else {
        bc_app::engine(&runtime, store)
    };
    ensure!(
        matches!(
            mode.as_deref(),
            None | Some(
                "--live"
                    | "--usage"
                    | "--usage-live"
                    | "--cancel"
                    | "--permission"
                    | "--resume"
                    | "--modes"
                    | "--settings"
                    | "--providers"
                    | "--providers-deep"
                    | "--install"
            )
        ),
        "Expected --usage, --usage-live, --live, --cancel, --permission, --resume, --settings, --providers(-deep) or --install"
    );
    ensure!(
        mode.as_deref() != Some("--install")
            || std::env::var_os("BETTER_CODE_AGENTS_DIR").is_some(),
        "--install needs BETTER_CODE_AGENTS_DIR"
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
                Duration::from_secs(match mode.as_deref() {
                    Some("--permission" | "--resume" | "--usage-live") => 300,
                    Some("--install") => 900,
                    _ => 120,
                }),
                async {
                    let folder = tempfile::tempdir()?;
                    let folder = folder.path().canonicalize()?;
                    engine.trust(folder.clone()).await?;
                    let workdir = Workdir::Project(folder);
                    if mode.as_deref() == Some("--usage") {
                        usage(&engine, profile, workdir).await
                    } else if live_usage {
                        let picks = Picks {
                            mode: None,
                            model: model.clone(),
                            effort: effort.clone(),
                        };
                        usage_live(&engine, profile, workdir, picks, again.is_some()).await
                    } else if mode.as_deref() == Some("--install") {
                        install(&engine, profile).await
                    } else if let Some(deep) = mode.as_deref().and_then(|m| match m {
                        "--providers" => Some(false),
                        "--providers-deep" => Some(true),
                        _ => None,
                    }) {
                        providers(&engine, profile, deep).await
                    } else if mode.as_deref() == Some("--resume") {
                        resume(&engine, profile, workdir).await
                    } else if matches!(mode.as_deref(), Some("--modes" | "--settings")) {
                        settings(&engine, profile, workdir).await
                    } else {
                        check(&engine, profile, workdir, mode.as_deref()).await
                    }
                },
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

async fn install(engine: &EngineHandle, profile: Profile) -> Result<()> {
    let plan = engine.install_plan(profile)?;
    println!(
        "  {} files, {} bytes, to {}",
        plan.files.len(),
        plan.size,
        plan.target.display()
    );
    let mut stage = None;
    let mut installation = engine.install(plan);
    while let Some(event) = installation.events.recv().await {
        match event {
            InstallEvent::Stage(next) => {
                let kind = std::mem::discriminant(&next);
                if stage != Some(kind) {
                    println!("  {next:?}");
                    stage = Some(kind);
                }
            }
            InstallEvent::Output(line) => println!("  | {line}"),
            InstallEvent::Finished(result) => {
                return result.map_err(anyhow::Error::msg);
            }
        }
    }
    bail!("Lost install events")
}

async fn providers(engine: &EngineHandle, profile: Profile, deep: bool) -> Result<()> {
    let status = engine.provider_status(profile, deep).await?;
    println!("  state: {:?}", status.state);
    println!(
        "  adapter {} · Node.js {} · {}{}",
        status.adapter_version.as_deref().unwrap_or("-"),
        status.node_version.as_deref().unwrap_or("-"),
        status
            .install_dir
            .as_deref()
            .map_or("-".into(), |dir| dir.display().to_string()),
        if status.legacy_install { " (v1)" } else { "" },
    );
    for method in &status.auth_methods {
        let how = match &method.kind {
            AuthKind::Terminal(command) => format!("terminal: {}", command.display()),
            AuthKind::Agent => "agent (ACP authenticate)".into(),
            AuthKind::ApiKey => "api key".into(),
            AuthKind::EnvVar(vars) => format!("env: {}", vars.join(", ")),
        };
        println!("  sign-in {} \"{}\": {how}", method.id, method.name);
    }
    println!(
        "  sign-out: {}",
        match &status.logout {
            Logout::Acp => "ACP logout".into(),
            Logout::Terminal(command) => format!("terminal: {}", command.display()),
            Logout::Unsupported => "-".into(),
        }
    );
    ensure!(
        matches!(
            status.state,
            ProviderState::Ready | ProviderState::NotSignedIn
        ),
        "{:?}",
        status.state
    );
    Ok(())
}

/// Sends one prompt and returns the session info and the full answer.
async fn turn(
    session: &mut Session,
    events: &mut mpsc::Receiver<Event>,
    text: &str,
) -> Result<(Ready, String)> {
    let mut ready = None;
    let mut answer = String::new();
    while let Some(event) = events.recv().await {
        if !session.apply(&event) {
            continue;
        }
        match event {
            Event::Ready(info) => {
                ready = Some(info);
                session.send(text.into())?;
            }
            Event::Text(_, chunk) => answer.push_str(&chunk),
            Event::Finished(_, AgentOutcome::Completed) => {
                return Ok((ready.unwrap(), answer));
            }
            Event::Finished(_, outcome) => bail!("Unexpected stop reason {outcome:?}"),
            Event::Disconnected(reason) => bail!("{reason}"),
            _ => {}
        }
    }
    bail!("Lost event stream")
}

async fn resume(engine: &EngineHandle, profile: Profile, workdir: Workdir) -> Result<()> {
    let thread = EngineHandle::new_thread_id();
    let plan = |resume| SessionPlan {
        workdir: workdir.clone(),
        resume,
        picks: Picks::default(),
    };
    let (mut first, mut events) = engine.connect(thread, profile, plan(None));
    let (ready, _) = turn(
        &mut first,
        &mut events,
        "Remember the code word PINEAPPLE-42. Reply with just OK. Do not call tools.",
    )
    .await?;
    println!("  first session {} OK", ready.session);
    drop(first);
    let (mut second, mut events) = engine.connect(thread, profile, plan(Some(ready.session)));
    let (ready, answer) = turn(
        &mut second,
        &mut events,
        "What code word did I ask you to remember? Reply with just the word. Do not call tools.",
    )
    .await?;
    ensure!(
        ready.resumed,
        "Agent opened a new session instead of loading"
    );
    ensure!(
        answer.contains("PINEAPPLE-42"),
        "Agent lost the context: {answer:?}"
    );
    println!("  session/load + earlier context OK");
    Ok(())
}

/// Next event the session accepts.
async fn next(session: &mut Session, events: &mut mpsc::Receiver<Event>) -> Result<Event> {
    while let Some(event) = events.recv().await {
        if session.apply(&event) {
            if matches!(event, Event::Quota(..) | Event::Usage(..)) {
                continue;
            }
            if let Event::Disconnected(reason) = &event {
                bail!("{reason}");
            }
            return Ok(event);
        }
    }
    bail!("Lost event stream")
}

async fn settings(engine: &EngineHandle, profile: Profile, workdir: Workdir) -> Result<()> {
    let plan = |picks| SessionPlan {
        workdir: workdir.clone(),
        resume: None,
        picks,
    };
    let (mut session, mut events) = engine.connect(
        EngineHandle::new_thread_id(),
        profile,
        plan(Picks::default()),
    );
    let Event::Ready(ready) = next(&mut session, &mut events).await? else {
        bail!("Expected ready");
    };
    let mut options = ready.options;
    let mut others = Picks::default();
    for setting in Setting::ALL {
        let Some(list) = options.get(setting).cloned() else {
            println!("  WARN: agent offers no {setting:?}");
            continue;
        };
        println!("  {setting:?}: {} choices", list.choices.len());
        for choice in list.choices.iter().take(8) {
            let mark = if choice.id == list.current { "*" } else { " " };
            println!(
                "  {mark} {} ({}){}{}",
                choice.name,
                choice.id,
                choice
                    .group
                    .as_deref()
                    .map(|g| format!(" [{g}]"))
                    .unwrap_or_default(),
                choice
                    .description
                    .as_deref()
                    .map(|d| format!(": {d}"))
                    .unwrap_or_default(),
            );
        }
        let Some(other) = list
            .choices
            .iter()
            .find(|c| c.id != list.current)
            .map(|c| c.id.clone())
        else {
            println!("  only one {setting:?}");
            continue;
        };
        for wanted in [other.clone(), list.current.clone()] {
            if options
                .get(setting)
                .is_some_and(|l| l.get(&wanted).is_none())
            {
                // Codex lists the model from its config.toml only until another is chosen.
                println!("  WARN: {setting:?} {wanted} is no longer offered after the switch");
                continue;
            }
            session.set(setting, wanted.clone())?;
            loop {
                match next(&mut session, &mut events).await? {
                    Event::Options(new) => {
                        let current = new.get(setting).map(|c| c.current.clone());
                        ensure!(
                            current.as_deref() == Some(wanted.as_str()),
                            "{setting:?} is {current:?}"
                        );
                        options = new;
                        break;
                    }
                    Event::Changed(..) => {}
                    Event::ChangeFailed(_, reason) => bail!("set {wanted}: {reason}"),
                    other => bail!("Unexpected {other:?}"),
                }
            }
            println!("  {setting:?} switched to {wanted} OK");
        }
        // Effort levels depend on the model; keep the default model's one.
        others.set(setting, Some(other));
    }
    drop(session);
    let (mut session, mut events) =
        engine.connect(EngineHandle::new_thread_id(), profile, plan(others.clone()));
    loop {
        match next(&mut session, &mut events).await? {
            Event::Ready(ready) => {
                let current = ready.options.current();
                for setting in [Setting::Model, Setting::Mode] {
                    ensure!(
                        current.get(setting) == others.get(setting),
                        "New session opened with {setting:?} {:?}",
                        current.get(setting)
                    );
                }
                println!("  new session opened with {others:?}: {current:?} OK");
                return Ok(());
            }
            Event::Changed(..) => {}
            other => bail!("Unexpected {other:?}"),
        }
    }
}

async fn check(
    engine: &EngineHandle,
    profile: Profile,
    workdir: Workdir,
    mode: Option<&str>,
) -> Result<()> {
    let plan = SessionPlan {
        workdir,
        resume: None,
        picks: Picks::default(),
    };
    let (mut session, mut events) = engine.connect(EngineHandle::new_thread_id(), profile, plan);
    let mut received_text = false;
    let mut stopping = mode == Some("--cancel");
    let permission = mode == Some("--permission");
    let (mut asked, mut resolved) = (0, 0);
    while let Some(event) = events.recv().await {
        if !session.apply(&event) {
            continue;
        }
        match event {
            Event::Ready(ready) => {
                if let Some(model) = ready.model() {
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

// The usage probe must never request the user's stored key.
struct PlainLauncher;
impl bc_engine::Launcher for PlainLauncher {
    fn launch(&self, profile: Profile, workdir: &Workdir) -> Result<bc_engine::Process> {
        bc_platform::LocalLauncher.launch(profile, workdir)
    }
}

async fn usage(engine: &EngineHandle, profile: Profile, workdir: Workdir) -> Result<()> {
    let Some(adapter) = bc_platform::providers::find_adapter(profile)? else {
        bail!("adapter missing");
    };
    let fixture = std::fs::read(adapter.entry(profile))?
        == include_bytes!("../../../scripts/tests/mock-acp.cjs");
    let Workdir::Project(path) = &workdir else {
        unreachable!()
    };
    let info = bc_agent::auth::inspect(&PlainLauncher, profile, &Default::default(), path, false)
        .await
        .map_err(|_| anyhow::anyhow!("initialize failed"))?;
    println!("  quota capability: {}", info.quota);
    let (mut session, mut events) = engine.connect(
        EngineHandle::new_thread_id(),
        profile,
        SessionPlan {
            workdir,
            resume: None,
            picks: Picks::default(),
        },
    );
    let mut turns = 0;
    let mut opened = false;
    loop {
        let duration = Duration::from_secs(if opened { 10 } else { 85 });
        let Ok(Some(event)) = tokio::time::timeout(duration, events.recv()).await else {
            ensure!(opened && !fixture, "usage probe timed out");
            println!("  no further usage events");
            break;
        };
        if !session.apply(&event) {
            continue;
        }
        match event {
            Event::Ready(_) => {
                opened = true;
                println!("  session/new OK");
                if fixture {
                    session.send("Sprawdź działanie atrapy.".into())?;
                } else if !info.quota {
                    break;
                }
            }
            Event::Quota(source, windows) => {
                println!("  quota {source:?}, measurements: {}", !windows.is_empty());
                if !fixture && opened || turns == 2 {
                    break;
                }
            }
            Event::Usage(_, update) => {
                if update.context.is_some() {
                    println!("  usage_update, cost: {}", update.session_cost.is_some());
                }
                if let Some(t) = update.run.tokens {
                    println!(
                        "  session/prompt usage, cache read: {}, write: {}",
                        t.cache_read.is_some(),
                        t.cache_write.is_some()
                    );
                }
            }
            Event::Finished(_, AgentOutcome::Completed) => {
                turns += 1;
                if turns == 1 {
                    session.send("Powtórz próbę.".into())?;
                }
            }
            Event::Disconnected(_) => {
                ensure!(!fixture, "fixture disconnected");
                println!("  session unavailable");
                break;
            }
            _ => {}
        }
    }
    Ok(())
}

/// One prompt on the user's own sign-in. Prints measurements, never the answer.
async fn usage_live(
    engine: &EngineHandle,
    profile: Profile,
    workdir: Workdir,
    picks: Picks,
    again: bool,
) -> Result<()> {
    let mut thread = EngineHandle::new_thread_id();
    let mut plan = SessionPlan {
        workdir,
        resume: None,
        picks: picks.clone(),
    };
    if again {
        let saved = engine.threads().await?;
        let Some(saved) = saved.into_iter().find(|t| t.profile == profile.name) else {
            bail!("no saved thread");
        };
        let (Some(project), Some(resume)) = (saved.project, saved.agent_session) else {
            bail!("the saved thread cannot be resumed");
        };
        // Agents find a session by its folder; the first run's was temporary.
        std::fs::create_dir_all(&project)?;
        engine.trust(project.clone()).await?;
        thread = saved.id;
        plan.workdir = Workdir::Project(project);
        plan.resume = Some(resume);
    }
    let (mut session, mut events) = engine.connect(thread, profile, plan);
    let mut finished = false;
    let mut answer = String::new();
    loop {
        // After the turn, wait only for the refreshed limits.
        let wait = Duration::from_secs(if finished { 12 } else { 110 });
        let Ok(Some(event)) = tokio::time::timeout(wait, events.recv()).await else {
            ensure!(finished, "no answer");
            return Ok(());
        };
        if !session.apply(&event) {
            continue;
        }
        match event {
            Event::Ready(ready) => {
                let current = ready.options.current();
                // Never spend on a model other than the requested one.
                ensure!(current.model == picks.model, "model is {:?}", current.model);
                ensure!(ready.resumed == again, "resumed: {}", ready.resumed);
                println!("  model {:?}, effort {:?}", current.model, current.effort);
                session.send("Odpowiedz samym OK. Nie używaj narzędzi.".into())?;
            }
            Event::Quota(source, windows) => {
                println!("  quota {source:?}, after turn: {finished}");
                for w in windows {
                    let percent = f64::from(w.basis_points) / 100.;
                    println!("    {percent}% {:?} reset {:?}", w.window, w.resets_at);
                }
            }
            Event::Usage(_, update) => println!("  {update:?}"),
            Event::PermissionRequested(..) => bail!("unexpected tool use"),
            Event::Finished(_, outcome) => {
                println!("  finished: {outcome:?}");
                // A failed turn carries the limit message, not an answer.
                if outcome == AgentOutcome::Failed {
                    println!("  {}", answer.trim());
                }
                finished = true;
            }
            Event::Text(_, chunk) => answer.push_str(&chunk),
            Event::Disconnected(reason) => bail!("{reason}"),
            _ => {}
        }
    }
}
