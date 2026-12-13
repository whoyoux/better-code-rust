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
    AgentDriver, Command, Event, Launcher, PermissionKind, PermissionOption, PermissionRequest,
    Picks, Profile, Ready, SessionOptions, SessionPlan, Setting, SignInCheck, SignInReply,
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
        id: "claude",
        package: "@agentclientprotocol/claude-agent-acp",
        model_env: "BETTER_CODE_CLAUDE_MODEL",
        entry: "@agentclientprotocol/claude-agent-acp/dist/index.js",
        args: &[],
        env: &[],
        stdin_keepalive: false,
        // `claude auth status --json` through the adapter's own Claude Code.
        sign_in: SignInCheck {
            script: "@agentclientprotocol/claude-agent-acp/dist/index.js",
            args: &["--cli", "auth", "status", "--json"],
            reply: SignInReply::JsonLoggedIn,
        },
        cli_logout: &[],
    },
    Profile {
        name: "Codex",
        id: "codex",
        package: "@agentclientprotocol/codex-acp",
        model_env: "BETTER_CODE_CODEX_MODEL",
        entry: "@agentclientprotocol/codex-acp/dist/index.js",
        args: &[],
        env: &[],
        stdin_keepalive: false,
        // The Codex CLI the adapter depends on.
        sign_in: SignInCheck {
            script: "@openai/codex/bin/codex.js",
            args: &["login", "status"],
            reply: SignInReply::ExitCode {
                signed_out: "Not logged in",
            },
        },
        cli_logout: &[],
    },
    Profile {
        name: "Kilo Code",
        id: "kilo",
        package: "@kilocode/cli",
        model_env: "BETTER_CODE_KILO_MODEL",
        entry: "@kilocode/cli/bin/kilo",
        args: &["acp", "--pure"],
        // Hide Kilo's own question tool: it waits for an answer ACP cannot deliver
        // (same fix as T3 Code, pingdotgg/t3code#40123).
        env: &[("KILO_CLIENT", "acp")],
        // On Windows each Kilo LLM step spawns `git config` with the ACP stdin pipe
        // inherited; the child blocks until the next stdin line (Kilo-Org/kilocode#10768).
        stdin_keepalive: true,
        sign_in: SignInCheck {
            script: "@kilocode/cli/bin/kilo",
            args: &["auth", "list"],
            reply: SignInReply::CredentialCount,
        },
        // Kilo advertises no ACP `logout`; its CLI asks which provider to sign out.
        cli_logout: &["auth", "logout"],
    },
];

pub mod auth;
mod keepalive;
mod options;
mod transcript;
mod usage;
use options::Controls;
use transcript::Transcript;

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
            let process = launcher.launch_session(profile, &plan.workdir).await?;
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
            let quota = usage::Quota::new(events.clone());
            let pushed = quota.clone();
            let chunks = (active.clone(), events.clone());
            // The open session and how its settings are set, for setting
            // notifications that arrive outside a turn.
            let opened: Opened = Arc::default();
            let settings_watch = opened.clone();
            let permissions = Permissions {
                active: active.clone(),
                events: events.clone(),
                waiting: Arc::default(),
                next: Arc::new(AtomicU64::new(1)),
            };
            let waiting = permissions.waiting.clone();
            let turns = Turns::new(std::sync::Mutex::new(Transcript::new(&cwd)));
            let heard = turns.clone();
            let asked = turns.clone();
            let client = acp::Client
                .v1()
                .on_receive_notification(
                    async move |note: SessionNotification, _cx| {
                        let switched = settings_watch
                            .lock()
                            .unwrap()
                            .as_ref()
                            .filter(|(session, _)| *session == note.session_id)
                            .map(|(_, controls)| controls.switched(&note.update))
                            .unwrap_or_default();
                        if !switched.is_empty() {
                            for (setting, value) in switched {
                                let _ = chunks.1.send(Event::Changed(setting, value)).await;
                            }
                            return Ok(());
                        }
                        let Some(id) = current(&chunks.0, &note.session_id) else {
                            // Context changes and autonomous activity can arrive between prompts.
                            // Ignore history replay before session/load has completed.
                            let opened = settings_watch
                                .lock()
                                .unwrap()
                                .as_ref()
                                .is_some_and(|(session, _)| *session == note.session_id);
                            if opened && let SessionUpdate::UsageUpdate(update) = note.update {
                                let _ = chunks
                                    .1
                                    .send(Event::Usage(None, usage::context(update)))
                                    .await;
                            }
                            return Ok(());
                        };
                        chunks.0.send_modify(|_| {});
                        let event = {
                            let mut turn = heard.lock().unwrap();
                            match note.update {
                                SessionUpdate::UsageUpdate(update) => {
                                    Some(Event::Usage(Some(id), usage::context(update)))
                                }
                                SessionUpdate::AgentMessageChunk(chunk) => {
                                    turn.text(chunk).map(|text| Event::Text(id, text))
                                }
                                SessionUpdate::ToolCall(call) => {
                                    turn.start(call).map(|call| Event::Tool(id, call))
                                }
                                SessionUpdate::ToolCallUpdate(update) => {
                                    turn.update(update).map(|call| Event::Tool(id, call))
                                }
                                _ => None,
                            }
                        };
                        if let Some(event) = event {
                            let _ = chunks.1.send(event).await;
                        }
                        Ok(())
                    },
                    acp::on_receive_notification!(),
                )
                .on_receive_notification(
                    async move |note: acp::v1::schema::QuotaStatusUpdateNotification, _cx| {
                        pushed.pushed(note.pools).await;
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
                        let options = permission_options(&req);
                        let (title, content, row) = asked.lock().unwrap().asked(req.tool_call);
                        let title = title.unwrap_or_else(|| "Użycie narzędzia".to_owned());
                        let (request, answer) = PermissionRequest::new(id, title, options);
                        let request = request.with_content(content);
                        if let Some(row) = row {
                            let _ = permissions.events.send(Event::Tool(run, row)).await;
                        }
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
                            turns,
                            quota,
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

/// The agent's human-readable message (e.g. "usage limit reached"), never the
/// raw `data` payload, with anything that looks like a credential masked.
fn readable(error: &acp::Error) -> String {
    let message: String = error
        .message
        .chars()
        .filter(|c| !c.is_control())
        .take(300)
        .collect();
    redact(message.trim())
}

/// Usage, spend and rate limits of the account.
fn is_limit(error: &acp::Error) -> bool {
    // ACP's own code for an exceeded quota; other agents only say so.
    let message = error.message.to_lowercase();
    i32::from(error.code) == -32003
        || ["usage limit", "rate limit", "spend limit", "quota exceeded"]
            .iter()
            .any(|phrase| message.contains(phrase))
}

pub(crate) fn explain(error: acp::Error) -> anyhow::Error {
    let hint = if is_limit(&error) {
        ""
    } else {
        " Sprawdź logowanie i dostęp do modelu w CLI agenta."
    };
    anyhow::anyhow!(
        "Błąd ACP ({}): {}.{hint}",
        error.code,
        readable(&error).trim_end_matches('.')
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

/// Applies the thread's model, effort and mode before the first prompt, in
/// that order (effort levels can depend on the model). A choice the agent no
/// longer offers is skipped, and the UI shows what is in effect; a refused
/// change ends the session before any prompt reaches the agent.
async fn apply_picks(
    cx: &ConnectionTo<Agent>,
    session: &SessionId,
    controls: &mut Controls,
    options: &mut SessionOptions,
    mut picks: Picks,
    profile: Profile,
) -> Result<()> {
    if picks.model.is_none() {
        // A model set for this agent in the environment must exist.
        if let Ok(model) = std::env::var(profile.model_env) {
            ensure!(
                options
                    .model
                    .as_ref()
                    .is_some_and(|m| m.get(&model).is_some()),
                "Wybrany model nie jest dostępny w tej sesji ACP."
            );
            picks.model = Some(model);
        } else if options
            .model
            .as_ref()
            .is_some_and(|m| m.current == "kilo/google/gemini-3-pro-image")
        {
            // Kilo can restore its image generator as the default in a new text session.
            picks.model = Some("kilo/kilo-auto/free".into());
        }
    }
    for setting in Setting::ALL {
        let Some(wanted) = picks.get(setting) else {
            continue;
        };
        let Some(choices) = options.get(setting) else {
            continue;
        };
        if choices.current == wanted || choices.get(wanted).is_none() {
            continue;
        }
        controls
            .set(cx, session, options, setting, wanted)
            .await
            .with_context(|| match setting {
                Setting::Mode => "Nie udało się włączyć wybranego trybu agenta.",
                Setting::Model => "Nie udało się wybrać modelu.",
                Setting::Effort => "Nie udało się ustawić poziomu rozumowania.",
            })?;
    }
    Ok(())
}

/// What `session/new` or `session/load` reported about the session.
struct Opening {
    session: SessionId,
    configs: Vec<SessionConfigOption>,
    modes: Option<SessionModeState>,
}

type Opened = Arc<std::sync::Mutex<Option<(SessionId, Controls)>>>;

/// What the agent has reported in the turn in flight.
type Turns = Arc<std::sync::Mutex<Transcript>>;

/// State shared with the connection's handlers.
struct Links {
    active: Active,
    waiting: Arc<AtomicUsize>,
    opened: Opened,
    turns: Turns,
    quota: usage::Quota,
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
        turns,
        quota,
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
    let quota = init.agent_capabilities.quota.is_some().then_some(quota);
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
    let (mut controls, mut options) = options::read(&opening.configs, opening.modes.as_ref());
    apply_picks(
        &cx,
        &session,
        &mut controls,
        &mut options,
        plan.picks,
        profile,
    )
    .await?;
    *opened.lock().unwrap() = Some((session.clone(), controls.clone()));
    events
        .send(Event::Ready(Ready {
            session: session.0.to_string(),
            resumed,
            options: options.clone(),
        }))
        .await?;
    if let Some(quota) = &quota {
        quota.refresh(&cx);
    }
    while let Some(command) = commands.recv().await {
        let prompt = match command {
            Command::Prompt(prompt) => prompt,
            Command::Set(setting, wanted) => {
                let event = match controls
                    .set(&cx, &session, &mut options, setting, &wanted)
                    .await
                {
                    Ok(()) => Event::Options(options.clone()),
                    Err(error) => Event::ChangeFailed(setting, format!("{error:#}")),
                };
                // Updates from the agent are read with the options it now has.
                *opened.lock().unwrap() = Some((session.clone(), controls.clone()));
                events.send(event).await?;
                continue;
            }
        };
        let id = prompt.id;
        turns.lock().unwrap().next_turn();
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
                    // A question to the user may wait as long as the user does,
                    // and a command (a build, tests) may run silently; Stop ends both.
                    Err(_)
                        if waiting.load(Ordering::Acquire) > 0
                            || turns.lock().unwrap().tool_running() => {}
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
        let outcome = match result {
            Ok(response) => {
                if let Some(update) = response.usage.and_then(usage::tokens) {
                    events.send(Event::Usage(Some(id), update)).await?;
                }
                match response.stop_reason {
                    StopReason::EndTurn => AgentOutcome::Completed,
                    StopReason::Cancelled => AgentOutcome::Cancelled,
                    _ => AgentOutcome::Failed,
                }
            }
            // The account ran out, not the connection: end the turn and keep
            // the session. Codex also streams the message, so show it once.
            Err(error) if is_limit(&error) => {
                let text = {
                    let turn = turns.lock().unwrap();
                    let gap = if turn.said().is_empty() { "" } else { "\n\n" };
                    (!turn.said().contains(error.message.trim()))
                        .then(|| format!("{gap}{}", readable(&error)))
                };
                if let Some(text) = text {
                    events.send(Event::Text(id, text)).await?;
                }
                AgentOutcome::Failed
            }
            Err(error) => return Err(explain(error)),
        };
        events.send(Event::Finished(id, outcome)).await?;
        if let Some(quota) = &quota {
            quota.refresh(&cx);
        }
    }
    Ok(())
}
