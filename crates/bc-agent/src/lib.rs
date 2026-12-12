//! ACP v1 over a private stdio connection. One connection per conversation.
use std::{
    path::PathBuf,
    sync::{
        Arc,
        atomic::{AtomicU64, AtomicUsize, Ordering},
    },
    time::Duration,
};

use acp::schema::ProtocolVersion;
use agent_client_protocol::{
    self as acp, Agent,
    v1::{
        ConnectionTo,
        schema::{
            CancelNotification, ContentBlock, InitializeRequest, LoadSessionRequest,
            NewSessionRequest, PermissionOptionKind, PromptRequest, RequestPermissionOutcome,
            RequestPermissionRequest, RequestPermissionResponse, SelectedPermissionOutcome,
            SessionConfigId, SessionConfigKind, SessionConfigOption, SessionConfigOptionCategory,
            SessionConfigOptionValue, SessionConfigSelect, SessionConfigSelectOption,
            SessionConfigSelectOptions, SessionId, SessionModeState, SessionNotification,
            SessionUpdate, SetSessionConfigOptionRequest, SetSessionModeRequest, StopReason,
            TextContent,
        },
    },
};
use anyhow::{Context, Result, bail, ensure};
use bc_core::{AgentOutcome, RunId};
use bc_engine::{
    AgentDriver, Command, Event, Launcher, ModeChoice, Modes, PermissionKind, PermissionOption,
    PermissionRequest, Profile, Ready, SessionPlan,
};
use futures::future::BoxFuture;
use tokio::{
    sync::{mpsc, watch},
    time::timeout,
};
use tokio_util::compat::{TokioAsyncReadCompatExt, TokioAsyncWriteCompatExt};

pub const PROFILES: [Profile; 3] = [
    Profile {
        name: "Claude Code",
        model_env: "BETTER_CODE_CLAUDE_MODEL",
        entry: "@agentclientprotocol/claude-agent-acp/dist/index.js",
        args: &[],
        env: &[],
        stdin_keepalive: false,
    },
    Profile {
        name: "Codex",
        model_env: "BETTER_CODE_CODEX_MODEL",
        entry: "@agentclientprotocol/codex-acp/dist/index.js",
        args: &[],
        env: &[],
        stdin_keepalive: false,
    },
    Profile {
        name: "Kilo Code",
        model_env: "BETTER_CODE_KILO_MODEL",
        entry: "@kilocode/cli/bin/kilo",
        args: &["acp", "--pure"],
        // Hide Kilo's own question tool: it waits for an answer ACP cannot deliver
        // (same fix as T3 Code, pingdotgg/t3code#40123).
        env: &[("KILO_CLIENT", "acp")],
        // On Windows each Kilo LLM step spawns `git config` with the ACP stdin pipe
        // inherited; the child blocks until the next stdin line (Kilo-Org/kilocode#10768).
        stdin_keepalive: true,
    },
];

mod keepalive;
mod modes;
use modes::ModeControl;

pub struct AcpDriver(pub Arc<dyn Launcher>);

struct AbortOnDrop(tokio::task::JoinHandle<()>);
impl Drop for AbortOnDrop {
    fn drop(&mut self) {
        self.0.abort();
    }
}

const IDLE: Duration = Duration::from_secs(120);

/// The turn in flight. Every change (including a no-op `send_modify`) counts as
/// agent activity for the idle watchdog.
#[derive(Clone)]
struct Turn {
    session: SessionId,
    run: RunId,
    cancelled: bool,
}

type Active = watch::Sender<Option<Turn>>;
fn current(active: &Active, session: &SessionId) -> Option<RunId> {
    active
        .borrow()
        .as_ref()
        .filter(|turn| turn.session == *session)
        .map(|turn| turn.run)
}

/// Shared by the permission handler and the turn loop.
#[derive(Clone)]
struct Permissions {
    active: Active,
    events: mpsc::Sender<Event>,
    /// Requests waiting for the user; the idle watchdog sleeps while this is non-zero.
    waiting: Arc<AtomicUsize>,
    next: Arc<AtomicU64>,
}

struct Waiting(Arc<AtomicUsize>);
impl Waiting {
    fn enter(count: &Arc<AtomicUsize>) -> Self {
        count.fetch_add(1, Ordering::AcqRel);
        Self(count.clone())
    }
}
impl Drop for Waiting {
    fn drop(&mut self) {
        self.0.fetch_sub(1, Ordering::AcqRel);
    }
}

fn permission_options(request: &RequestPermissionRequest) -> Vec<PermissionOption> {
    request
        .options
        .iter()
        .map(|option| PermissionOption {
            id: option.option_id.0.to_string(),
            label: option.name.clone(),
            kind: match option.kind {
                PermissionOptionKind::AllowOnce => PermissionKind::AllowOnce,
                PermissionOptionKind::AllowAlways => PermissionKind::AllowAlways,
                PermissionOptionKind::RejectOnce => PermissionKind::RejectOnce,
                PermissionOptionKind::RejectAlways => PermissionKind::RejectAlways,
                _ => PermissionKind::Other,
            },
        })
        .collect()
}

/// Waits for the user's choice. Stop or the end of the turn answers `Cancelled`,
/// as ACP requires for every pending request after `session/cancel`.
async fn decide(
    answer: tokio::sync::oneshot::Receiver<String>,
    mut turn: watch::Receiver<Option<Turn>>,
    run: RunId,
) -> RequestPermissionOutcome {
    let over = turn.wait_for(|turn| {
        !turn
            .as_ref()
            .is_some_and(|turn| turn.run == run && !turn.cancelled)
    });
    tokio::select! {
        biased;
        _ = over => RequestPermissionOutcome::Cancelled,
        answer = answer => match answer {
            Ok(option) => RequestPermissionOutcome::Selected(SelectedPermissionOutcome::new(option)),
            Err(_) => RequestPermissionOutcome::Cancelled,
        },
    }
}

impl AgentDriver for AcpDriver {
    fn run(
        &self,
        profile: Profile,
        plan: SessionPlan,
        commands: mpsc::Receiver<Command>,
        events: mpsc::Sender<Event>,
    ) -> BoxFuture<'static, Result<()>> {
        let launcher = self.0.clone();
        Box::pin(async move {
            let process = launcher.launch(profile, &plan.workdir)?;
            let cwd = process.directory;
            let (input, keepalive_lines) = keepalive::LineWriter::spawn(process.input);
            let transport = acp::ByteStreams::new(input.compat_write(), process.output.compat());
            let active = Active::new(None);
            let _keepalive = (profile.stdin_keepalive && cfg!(windows)).then(|| {
                AbortOnDrop(tokio::spawn(keepalive::run(
                    keepalive_lines,
                    active.subscribe(),
                )))
            });
            let chunks = (active.clone(), events.clone());
            // The open session and how its mode is set, for mode notifications
            // that arrive outside a turn.
            let opened: Opened = Arc::default();
            let mode_watch = opened.clone();
            let permissions = Permissions {
                active: active.clone(),
                events: events.clone(),
                waiting: Arc::default(),
                next: Arc::new(AtomicU64::new(1)),
            };
            let waiting = permissions.waiting.clone();
            let client = acp::Client
                .v1()
                .on_receive_notification(
                    async move |note: SessionNotification, _cx| {
                        let switched = mode_watch
                            .lock()
                            .unwrap()
                            .as_ref()
                            .filter(|(session, _)| *session == note.session_id)
                            .and_then(|(_, control)| control.switched(&note.update));
                        if let Some(mode) = switched {
                            let _ = chunks.1.send(Event::ModeChanged(mode)).await;
                            return Ok(());
                        }
                        let Some(id) = current(&chunks.0, &note.session_id) else {
                            return Ok(());
                        };
                        chunks.0.send_modify(|_| {});
                        if let SessionUpdate::AgentMessageChunk(chunk) = note.update
                            && let ContentBlock::Text(text) = chunk.content
                        {
                            let _ = chunks.1.send(Event::Text(id, text.text)).await;
                        }
                        Ok(())
                    },
                    acp::on_receive_notification!(),
                )
                .on_receive_request(
                    async move |req: RequestPermissionRequest, responder, cx| {
                        let live = permissions.active.borrow().as_ref().and_then(|turn| {
                            (turn.session == req.session_id && !turn.cancelled).then_some(turn.run)
                        });
                        let Some(run) = live else {
                            return responder.respond(RequestPermissionResponse::new(
                                RequestPermissionOutcome::Cancelled,
                            ));
                        };
                        let id = permissions.next.fetch_add(1, Ordering::Relaxed);
                        let title = req
                            .tool_call
                            .fields
                            .title
                            .clone()
                            .filter(|title| !title.trim().is_empty())
                            .unwrap_or_else(|| "Użycie narzędzia".to_owned());
                        let (request, answer) =
                            PermissionRequest::new(id, title, permission_options(&req));
                        let waiting = Waiting::enter(&permissions.waiting);
                        let _ = permissions
                            .events
                            .send(Event::PermissionRequested(run, request))
                            .await;
                        // Handlers run on the connection's event loop: never wait for the
                        // user here, or no further messages (cancel, chunks) get through.
                        let permissions = permissions.clone();
                        cx.spawn(async move {
                            let outcome = decide(answer, permissions.active.subscribe(), run).await;
                            let chosen = match &outcome {
                                RequestPermissionOutcome::Selected(selected) => {
                                    Some(selected.option_id.0.to_string())
                                }
                                _ => None,
                            };
                            let _ = permissions
                                .events
                                .send(Event::PermissionResolved(run, id, chosen))
                                .await;
                            drop(waiting);
                            permissions.active.send_modify(|_| {});
                            responder.respond(RequestPermissionResponse::new(outcome))
                        })
                    },
                    acp::on_receive_request!(),
                )
                .connect_with(transport, async move |cx: ConnectionTo<Agent>| {
                    Ok(conversation(
                        cx,
                        cwd,
                        plan,
                        Links {
                            active,
                            waiting,
                            opened,
                        },
                        commands,
                        events,
                        profile,
                    )
                    .await)
                });
            tokio::select! {
                status = process.exit => bail!("Proces {} zakończył pracę ({}).", profile.name, status?),
                result = client => result.map_err(|_| anyhow::anyhow!("Utracono połączenie ACP z {}.", profile.name))?,
            }
        })
    }
}

fn explain(error: acp::Error) -> anyhow::Error {
    // Show the agent's human-readable message (e.g. "usage limit reached"), but never
    // the raw `data` payload, and mask anything that looks like a credential.
    let message: String = error
        .message
        .chars()
        .filter(|c| !c.is_control())
        .take(300)
        .collect();
    anyhow::anyhow!(
        "Błąd ACP ({}): {}. Sprawdź logowanie i dostęp do modelu w CLI agenta.",
        error.code,
        redact(message.trim()).trim_end_matches('.')
    )
}

/// Masks bearer tokens, `sk-`-style keys and long opaque token-like words.
fn redact(text: &str) -> String {
    let mut out = Vec::new();
    let mut after_bearer = false;
    for word in text.split(' ') {
        let core = word.trim_matches(|c: char| !c.is_ascii_alphanumeric() && c != '-' && c != '_');
        let opaque = core.len() >= 24
            && core
                .chars()
                .all(|c| c.is_ascii_alphanumeric() || c == '-' || c == '_')
            && core.chars().any(|c| c.is_ascii_digit());
        let secret = after_bearer || core.starts_with("sk-") || opaque;
        after_bearer = core.eq_ignore_ascii_case("bearer");
        out.push(if secret && !core.is_empty() {
            word.replace(core, "***")
        } else {
            word.to_owned()
        });
    }
    out.join(" ")
}

async fn select_model(
    cx: &ConnectionTo<Agent>,
    session: &SessionId,
    configs: &[SessionConfigOption],
    requested: Option<&str>,
) -> Result<Option<String>> {
    let Some(config) = configs.iter().find(|c| c.id.0.as_ref() == "model") else {
        ensure!(requested.is_none(), "Agent nie udostępnia wyboru modelu.");
        return Ok(None);
    };
    let SessionConfigKind::Select(select) = &config.kind else {
        bail!("Nieobsługiwany format listy modeli.");
    };
    let current = select.current_value.0.as_ref();
    // Kilo can restore its image generator as the default in a new text session.
    let requested = requested
        .or_else(|| (current == "kilo/google/gemini-3-pro-image").then_some("kilo/kilo-auto/free"));
    let Some(target) = requested.filter(|target| *target != current) else {
        return Ok(Some(current.to_owned()));
    };
    let selected = select_values(select)
        .into_iter()
        .find(|o| o.value.0.as_ref() == target)
        .context("Wybrany model nie jest dostępny w tej sesji ACP.")?;
    let request = SetSessionConfigOptionRequest::new(
        session.clone(),
        config.id.clone(),
        SessionConfigOptionValue::ValueId {
            value: selected.value.clone(),
        },
    );
    let confirmed = timeout(
        Duration::from_secs(10),
        cx.send_request(request).block_task(),
    )
    .await
    .context("Nie udało się wybrać modelu.")?
    .map_err(explain)?;
    ensure!(confirmed.config_options.iter().any(|option| option.id == config.id &&
        matches!(&option.kind, SessionConfigKind::Select(select) if select.current_value.0.as_ref() == target)),
        "Agent nie potwierdził zmiany modelu.");
    Ok(Some(target.to_owned()))
}

fn select_values(select: &SessionConfigSelect) -> Vec<&SessionConfigSelectOption> {
    match &select.options {
        SessionConfigSelectOptions::Ungrouped(options) => options.iter().collect(),
        SessionConfigSelectOptions::Grouped(groups) => {
            groups.iter().flat_map(|g| g.options.iter()).collect()
        }
        _ => vec![],
    }
}

/// What `session/new` or `session/load` reported about the session.
struct Opening {
    session: SessionId,
    configs: Vec<SessionConfigOption>,
    modes: Option<SessionModeState>,
}

type Opened = Arc<std::sync::Mutex<Option<(SessionId, ModeControl)>>>;

/// State shared with the connection's handlers.
struct Links {
    active: Active,
    waiting: Arc<AtomicUsize>,
    opened: Opened,
}

/// Loads the saved agent session if the agent supports it. Any failure falls
/// back to a new session; the UI tells the user the agent lost the context.
async fn load(cx: &ConnectionTo<Agent>, cwd: &std::path::Path, session: String) -> Option<Opening> {
    let session = SessionId::new(session);
    let request = LoadSessionRequest::new(session.clone(), cwd.to_path_buf());
    // Replayed history arrives as session updates while no turn is active, so
    // the notification handler drops it: the transcript comes from our store.
    let loaded = timeout(
        Duration::from_secs(45),
        cx.send_request(request).block_task(),
    )
    .await
    .ok()?
    .ok()?;
    Some(Opening {
        session,
        configs: loaded.config_options.unwrap_or_default(),
        modes: loaded.modes,
    })
}

async fn conversation(
    cx: ConnectionTo<Agent>,
    cwd: PathBuf,
    plan: SessionPlan,
    links: Links,
    mut commands: mpsc::Receiver<Command>,
    events: mpsc::Sender<Event>,
    profile: Profile,
) -> Result<()> {
    let Links {
        active,
        waiting,
        opened,
    } = links;
    let init = timeout(
        Duration::from_secs(30),
        cx.send_request(InitializeRequest::new(ProtocolVersion::V1))
            .block_task(),
    )
    .await
    .context("Przekroczono czas inicjalizacji ACP.")?
    .map_err(explain)?;
    ensure!(
        init.protocol_version == ProtocolVersion::V1,
        "Nieobsługiwana wersja ACP."
    );
    let loaded = match plan.resume {
        Some(saved) if init.agent_capabilities.load_session => load(&cx, &cwd, saved).await,
        _ => None,
    };
    let resumed = loaded.is_some();
    let opening = match loaded {
        Some(loaded) => loaded,
        None => {
            let created = timeout(
                Duration::from_secs(45),
                cx.send_request(NewSessionRequest::new(cwd)).block_task(),
            )
            .await
            .context("Agent nie otworzył sesji w ciągu 45 s.")?
            .map_err(explain)?;
            Opening {
                session: created.session_id,
                configs: created.config_options.unwrap_or_default(),
                modes: created.modes,
            }
        }
    };
    let session = opening.session.clone();
    let requested = std::env::var(profile.model_env).ok();
    let model = select_model(&cx, &session, &opening.configs, requested.as_deref()).await?;
    let mut modes = modes::read(&opening.configs, opening.modes.as_ref());
    if let Some((control, known)) = &mut modes {
        // The mode the user chose for this thread. One the agent no longer
        // offers is skipped and the chip shows the agent's actual mode.
        if let Some(wanted) = plan
            .mode
            .filter(|m| *m != known.current && known.get(m).is_some())
        {
            known.current = control
                .set(&cx, &session, &wanted)
                .await
                .context("Nie udało się włączyć wybranego trybu agenta.")?;
        }
        *opened.lock().unwrap() = Some((session.clone(), control.clone()));
    }
    let (control, modes) = modes.unzip();
    events
        .send(Event::Ready(Ready {
            model,
            session: session.0.to_string(),
            resumed,
            modes,
        }))
        .await?;
    while let Some(command) = commands.recv().await {
        let prompt = match command {
            Command::Prompt(prompt) => prompt,
            Command::SetMode(wanted) => {
                let event = match &control {
                    Some(control) => match control.set(&cx, &session, &wanted).await {
                        Ok(mode) => Event::ModeChanged(mode),
                        Err(error) => Event::ModeFailed(format!("{error:#}")),
                    },
                    None => Event::ModeFailed("Agent nie udostępnia trybów.".into()),
                };
                events.send(event).await?;
                continue;
            }
        };
        let id = prompt.id;
        active.send_replace(Some(Turn {
            session: session.clone(),
            run: id,
            cancelled: false,
        }));
        let response = cx
            .send_request(PromptRequest::new(
                session.clone(),
                vec![ContentBlock::Text(TextContent::new(prompt.text))],
            ))
            .block_task();
        tokio::pin!(response);
        events.send(Event::Started(id)).await?;
        let mut activity = active.subscribe();
        let idle = async {
            loop {
                match timeout(IDLE, activity.changed()).await {
                    Ok(Ok(())) => {}
                    // A question to the user may wait as long as the user does.
                    Err(_) if waiting.load(Ordering::Acquire) > 0 => {}
                    _ => break,
                }
            }
        };
        let result = tokio::select! {
            biased;
            response = &mut response => response,
            _ = idle => bail!("Brak aktywności agenta przez 120 s. Zamknięto połączenie bez ponawiania wiadomości."),
            _ = prompt.cancel => {
                active.send_modify(|turn| {
                    if let Some(turn) = turn {
                        turn.cancelled = true;
                    }
                });
                cx.send_notification(CancelNotification::new(session.clone())).map_err(explain)?;
                timeout(Duration::from_secs(10), response).await
                    .context("Agent nie potwierdził zatrzymania. Zamknięto połączenie.")?
            }
        };
        active.send_replace(None);
        let outcome = match result.map_err(explain)?.stop_reason {
            StopReason::EndTurn => AgentOutcome::Completed,
            StopReason::Cancelled => AgentOutcome::Cancelled,
            _ => AgentOutcome::Failed,
        };
        events.send(Event::Finished(id, outcome)).await?;
    }
    Ok(())
}
