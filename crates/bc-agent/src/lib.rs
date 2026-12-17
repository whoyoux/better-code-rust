//! ACP v1 over a private stdio connection. One connection per conversation.
use bc_i18n::agent as t;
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
            CancelNotification, ContentBlock, CreateElicitationRequest, ImageContent,
            InitializeRequest, LoadSessionRequest, NewSessionRequest, PermissionOptionKind,
            PromptRequest, RequestPermissionOutcome, RequestPermissionRequest,
            RequestPermissionResponse, ResourceLink, SelectedPermissionOutcome, SessionConfigId,
            SessionConfigKind, SessionConfigOption, SessionConfigOptionCategory,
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
    AgentDriver, Command, Content, Event, Launcher, PermissionKind, PermissionOption,
    PermissionRequest, Picks, Profile, Ready, SessionPlan, Setting, SignInCheck, SignInReply,
    SubagentId, SubagentPatch, question::AgentQuestion,
};
use futures::future::BoxFuture;
use tokio::{
    sync::{mpsc, oneshot, watch},
    time::timeout,
};
use tokio_util::compat::{TokioAsyncReadCompatExt, TokioAsyncWriteCompatExt};

mod services;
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
mod patch;
mod question;
mod sessions;
mod transcript;
mod usage;
use options::{Live, Shared};
use sessions::{Sessions, Until};
use transcript::Report;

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

impl Turn {
    /// It is this one, and the user has not stopped it.
    fn goes_on(&self, run: RunId) -> bool {
        self.run == run && !self.cancelled
    }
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

/// Waits for the user's answer. `None` when nobody needs it any more (see
/// [`Until`]) or the agent withdraws the request: ACP wants an answer to each
/// of them too.
async fn decide<T>(
    answer: oneshot::Receiver<T>,
    mut turn: watch::Receiver<Option<Turn>>,
    until: Until,
    withdrawn: acp::RequestCancellation,
) -> Option<T> {
    let over = async {
        match until {
            Until::Turn(run) => {
                let goes_on = |turn: &Turn| turn.goes_on(run);
                let _ = turn.wait_for(|t| !t.as_ref().is_some_and(goes_on)).await;
            }
            Until::Work(work) => work.cancelled().await,
        }
    };
    tokio::select! {
        biased;
        _ = over => None,
        _ = withdrawn.cancelled() => None,
        answer = answer => answer.ok(),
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
        self.run_with_buffers(profile, plan, commands, events, Default::default())
    }
    fn run_with_buffers(
        &self,
        profile: Profile,
        plan: SessionPlan,
        commands: mpsc::Receiver<Command>,
        events: mpsc::Sender<Event>,
        buffers: bc_engine::EditorBuffers,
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
            // The open session and its settings, which the agent can change at
            // any time, also between turns.
            let opened: Shared = Arc::default();
            let settings_watch = opened.clone();
            let permissions = Permissions {
                active: active.clone(),
                events: events.clone(),
                waiting: Arc::default(),
                next: Arc::new(AtomicU64::new(1)),
            };
            let waiting = permissions.waiting.clone();
            let questions = permissions.clone();
            let sessions = sessions::Shared::new(std::sync::Mutex::new(Sessions::new(
                &cwd,
                active.clone(),
                profile.reports_subagents(),
            )));
            let heard = sessions.clone();
            let asked = sessions.clone();
            let questioned = sessions.clone();
            let attached = services::Attached::default();
            let services = Arc::new(services::Services::new(
                sessions.clone(),
                cwd.clone(),
                attached.clone(),
                buffers,
            ));
            let read_service = services.clone();
            let write_service = services.clone();
            let create_service = services.clone();
            let output_service = services.clone();
            let kill_service = services.clone();
            let release_service = services.clone();
            let wait_service = services.clone();
            let client = acp::Client
                .v1()
                .on_receive_notification(
                    async move |mut note: SessionNotification, _cx| {
                        let main = heard.lock().unwrap().is_main(&note.session_id);
                        if main {
                            let update = match note.update {
                                SessionUpdate::AvailableCommandsUpdate(update) => {
                                    // The first list can overtake the reply that names
                                    // the session, and there is only one here.
                                    let commands = options::commands(update.available_commands);
                                    let _ = chunks.1.send(Event::Commands(commands)).await;
                                    return Ok(());
                                }
                                update => update,
                            };
                            let setting = settings_watch
                                .lock()
                                .unwrap()
                                .as_mut()
                                .filter(|live| live.session == note.session_id)
                                .and_then(|live| Some((live.apply(&update)?, live.announced)));
                            if let Some((event, announced)) = setting {
                                // Before `Ready`, its options already carry this.
                                if announced {
                                    let _ = chunks.1.send(event).await;
                                }
                                return Ok(());
                            }
                            if let SessionUpdate::UsageUpdate(update) = update {
                                // Context changes can arrive between prompts. Ignore history
                                // replay before session/load has completed.
                                let turn = current(&chunks.0, &note.session_id);
                                let opened =
                                    settings_watch.lock().unwrap().as_ref().is_some_and(|live| {
                                        live.announced && live.session == note.session_id
                                    });
                                if turn.is_some() {
                                    chunks.0.send_modify(|_| {});
                                }
                                if turn.is_some() || opened {
                                    let usage = Event::Usage(turn, usage::context(update));
                                    let _ = chunks.1.send(usage).await;
                                }
                                return Ok(());
                            }
                            note.update = update;
                        }
                        let Some(told) = heard.lock().unwrap().hear(note) else {
                            return Ok(());
                        };
                        chunks.0.send_modify(|_| {});
                        for event in told {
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
                        let asker = asked.lock().unwrap().asker(&req.session_id);
                        let Some(asker) = asker else {
                            return responder.respond(RequestPermissionResponse::new(
                                RequestPermissionOutcome::Cancelled,
                            ));
                        };
                        let id = permissions.next.fetch_add(1, Ordering::Relaxed);
                        let options = permission_options(&req);
                        let mut tool_call = req.tool_call;
                        let input = tool_call.fields.raw_input.take();
                        let (title, content, row, of) = {
                            let mut sessions = asked.lock().unwrap();
                            let transcript = sessions.transcript(&req.session_id);
                            let (title, content, row) = transcript.asked(tool_call);
                            // The call can be of an earlier turn than the request.
                            let of = row.as_ref().and_then(|row| transcript.run_of(row.id()));
                            (title, content, row, of)
                        };
                        let (run, until) = (asker.run, asker.until);
                        let title = title.unwrap_or_else(|| t::tool_use().to_owned());
                        let (request, answer) = PermissionRequest::new(id, title, options);
                        // Without a diff or text, the input is all there is to judge.
                        let arguments = input
                            .filter(|_| content.is_empty())
                            .and_then(|input| transcript::arguments(&input));
                        let request = request
                            .with_content(content)
                            .with_arguments(arguments)
                            .from_subagent(asker.subagent.clone());
                        if let Some(row) = row {
                            let row = match (row, asker.subagent) {
                                (Report::Call(call), _) => {
                                    Some(Event::Tool(of.unwrap_or(run), call))
                                }
                                (Report::Patch(patch), id) => id.map(|id| {
                                    Event::SubagentPatched(id, SubagentPatch::Tool(patch))
                                }),
                            };
                            if let Some(row) = row {
                                let _ = permissions.events.send(row).await;
                            }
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
                            let turn = permissions.active.subscribe();
                            let withdrawn = responder.cancellation();
                            let chosen = decide(answer, turn, until, withdrawn).await;
                            let outcome = match chosen.clone() {
                                Some(option) => RequestPermissionOutcome::Selected(
                                    SelectedPermissionOutcome::new(option),
                                ),
                                None => RequestPermissionOutcome::Cancelled,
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
                .on_receive_request(
                    async move |req: CreateElicitationRequest, responder, cx| {
                        let asker = question::session(&req)
                            .and_then(|session| questioned.lock().unwrap().asker(session));
                        let Some(asker) = asker else {
                            return responder.respond(question::response(&[], None));
                        };
                        let asked = match question::read(req) {
                            Ok(asked) => asked,
                            Err(error) => return responder.respond_with_error(error),
                        };
                        let id = questions.next.fetch_add(1, Ordering::Relaxed);
                        let (question, answer) =
                            AgentQuestion::new(id, asked.message, asked.fields, asked.secret);
                        let question = question.from_subagent(asker.subagent);
                        let (run, until) = (asker.run, asker.until);
                        let fields = question.fields.clone();
                        let waiting = Waiting::enter(&questions.waiting);
                        let _ = questions
                            .events
                            .send(Event::QuestionAsked(run, question))
                            .await;
                        // As above: the user must not hold up the event loop.
                        let questions = questions.clone();
                        cx.spawn(async move {
                            let turn = questions.active.subscribe();
                            let withdrawn = responder.cancellation();
                            let reply = decide(answer, turn, until, withdrawn).await;
                            let response = question::response(&fields, reply.as_ref());
                            let _ = questions
                                .events
                                .send(Event::QuestionResolved(run, id, reply))
                                .await;
                            drop(waiting);
                            questions.active.send_modify(|_| {});
                            responder.respond(response)
                        })
                    },
                    acp::on_receive_request!(),
                )
                .on_receive_request(
                    async move |req: acp::v1::schema::ReadTextFileRequest, responder, cx| {
                        let access = read_service.file_access(&req.session_id);
                        let read_service = read_service.clone();
                        cx.spawn(async move {
                            let service = read_service.clone();
                            let result =
                                tokio::task::spawn_blocking(move || service.read(req, access?))
                                    .await
                                    .map_err(anyhow::Error::from)
                                    .and_then(|r| r);
                            match result {
                                Ok(value) => responder.respond(value),
                                Err(e) => responder.respond_with_internal_error(e),
                            }
                        })
                    },
                    acp::on_receive_request!(),
                )
                .on_receive_request(
                    async move |req: acp::v1::schema::WriteTextFileRequest, responder, cx| {
                        let access = write_service.file_access(&req.session_id);
                        let write_service = write_service.clone();
                        cx.spawn(async move {
                            let service = write_service.clone();
                            let result =
                                tokio::task::spawn_blocking(move || service.write(req, access?))
                                    .await
                                    .map_err(anyhow::Error::from)
                                    .and_then(|r| r);
                            match result {
                                Ok(value) => responder.respond(value),
                                Err(e) => responder.respond_with_internal_error(e),
                            }
                        })
                    },
                    acp::on_receive_request!(),
                )
                .on_receive_request(
                    async move |req: acp::v1::schema::CreateTerminalRequest, responder, _cx| {
                        let result = create_service.create(req);
                        match result {
                            Ok(value) => responder.respond(value),
                            Err(e) => responder.respond_with_internal_error(e),
                        }
                    },
                    acp::on_receive_request!(),
                )
                .on_receive_request(
                    async move |req: acp::v1::schema::TerminalOutputRequest, responder, _cx| {
                        let result = output_service.output(req);
                        match result {
                            Ok(value) => responder.respond(value),
                            Err(e) => responder.respond_with_internal_error(e),
                        }
                    },
                    acp::on_receive_request!(),
                )
                .on_receive_request(
                    async move |req: acp::v1::schema::KillTerminalRequest, responder, _cx| {
                        let result = kill_service.kill(req);
                        match result {
                            Ok(value) => responder.respond(value),
                            Err(e) => responder.respond_with_internal_error(e),
                        }
                    },
                    acp::on_receive_request!(),
                )
                .on_receive_request(
                    async move |req: acp::v1::schema::ReleaseTerminalRequest, responder, _cx| {
                        let result = release_service.release(req);
                        match result {
                            Ok(value) => responder.respond(value),
                            Err(e) => responder.respond_with_internal_error(e),
                        }
                    },
                    acp::on_receive_request!(),
                )
                .on_receive_request(
                    async move |req: acp::v1::schema::WaitForTerminalExitRequest, responder, cx| {
                        let result = wait_service.wait(req);
                        cx.spawn(async move {
                            let result = match result {
                                Ok(exit) => services::waited(exit).await,
                                Err(e) => Err(e),
                            };
                            match result {
                                Ok(value) => responder.respond(value),
                                Err(e) => responder.respond_with_internal_error(e),
                            }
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
                            sessions,
                            quota,
                            attached,
                        },
                        commands,
                        events,
                        profile,
                    )
                    .await)
                });
            tokio::select! {
                status = process.exit => {
                    let status = status?;
                    tracing::warn!(
                        event = "process.exited",
                        provider = profile.id,
                        code = status.code()
                    );
                    bail!(t::process_exited(profile.name, status))
                }
                result = client => result.map_err(|_| anyhow::anyhow!(t::acp_lost(profile.name)))?,
            }
        })
    }
}

/// The agent's human-readable message (e.g. "usage limit reached"), never the
/// raw `data` payload, with anything that looks like a credential masked.
fn readable(message: &str) -> String {
    let message: String = message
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
    tracing::warn!(event = "acp.error", code = i32::from(error.code));
    let hint = if is_limit(&error) {
        ""
    } else {
        t::check_sign_in()
    };
    anyhow::anyhow!(t::acp_error(
        error.code,
        readable(&error.message).trim_end_matches('.'),
        hint
    ))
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
    opened: &Shared,
    events: &mpsc::Sender<Event>,
    mut picks: Picks,
    profile: Profile,
) -> Result<()> {
    let offered = || {
        let live = opened.lock().unwrap();
        live.as_ref().map(|l| l.options.clone()).unwrap_or_default()
    };
    if picks.model.is_none() {
        let options = offered();
        // A model set for this agent in the environment must exist.
        if let Ok(model) = std::env::var(profile.model_env) {
            ensure!(
                options
                    .model
                    .as_ref()
                    .is_some_and(|m| m.get(&model).is_some()),
                t::model_unavailable()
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
        let options = offered();
        let Some(choices) = options.get(setting) else {
            continue;
        };
        if choices.current == wanted || choices.get(wanted).is_none() {
            continue;
        }
        options::set(cx, opened, events, setting, wanted)
            .await
            .with_context(|| match setting {
                Setting::Mode => t::mode_not_set(),
                Setting::Model => t::model_not_set(),
                Setting::Effort => t::effort_not_set(),
            })?;
    }
    Ok(())
}

/// Handles the reply before ACP dispatches the next message. The timeout
/// covers waiting for the reply, so a reply already being processed cannot
/// also be reported as a timeout.
async fn in_order<Req, T, Handled>(
    cx: &ConnectionTo<Agent>,
    request: Req,
    limit: Duration,
    late: &'static str,
    handle: impl FnOnce(Req::Response) -> Handled,
) -> Result<T>
where
    Req: acp::JsonRpcRequest,
    Handled: Future<Output = Result<T>>,
{
    let prepared = cx.prepare_request(request);
    let cancel = prepared.cancellation_handle();
    let (deliver, response) = oneshot::channel();
    let (ack, handled) = oneshot::channel::<()>();
    prepared
        .on_receiving_result(async move |reply| {
            if deliver.send(reply).is_ok() {
                let _ = handled.await;
            }
            Ok(())
        })
        .map_err(explain)?;
    let reply = match timeout(limit, response).await {
        Ok(reply) => reply.context(t::connection_lost())?,
        Err(_) => {
            let _ = cancel.cancel();
            bail!(late)
        }
    };
    let result = handle(reply.map_err(explain)?).await;
    drop(ack);
    result
}

/// The message first, then its attachments in the user's order.
fn blocks(text: String, content: Vec<Content>) -> Result<Vec<ContentBlock>> {
    use base64::Engine as _;
    let mut blocks = Vec::with_capacity(content.len() + 1);
    if !text.trim().is_empty() {
        blocks.push(ContentBlock::Text(TextContent::new(text)));
    }
    for item in content {
        blocks.push(match item {
            Content::File { name, path, size } => {
                let uri = url::Url::from_file_path(&path)
                    .map_err(|()| anyhow::anyhow!(t::no_file_link(path.display())))?;
                ContentBlock::ResourceLink(ResourceLink::new(name, uri).size(size as i64))
            }
            Content::Image { kind, bytes } => ContentBlock::Image(ImageContent::new(
                base64::engine::general_purpose::STANDARD.encode(bytes),
                kind.mime(),
            )),
        });
    }
    Ok(blocks)
}

/// State shared with the connection's handlers.
struct Links {
    active: Active,
    waiting: Arc<AtomicUsize>,
    opened: Shared,
    sessions: sessions::Shared,
    quota: usage::Quota,
    attached: services::Attached,
}

/// Loads the saved agent session if the agent supports it. Any failure falls
/// back to a new session; the UI tells the user the agent lost the context.
async fn load(
    cx: &ConnectionTo<Agent>,
    cwd: &std::path::Path,
    session: String,
    opened: &Shared,
    sessions: &sessions::Shared,
    events: &mpsc::Sender<Event>,
) -> bool {
    let session = SessionId::new(session);
    let request = LoadSessionRequest::new(session.clone(), cwd.to_path_buf());
    let opened = opened.clone();
    // Replayed history arrives as session updates while no turn is active. That
    // of the main agent is dropped: the transcript comes from our store. What
    // its subagents did is told apart, for the engine to compare.
    sessions.lock().unwrap().loading(session.clone());
    let sessions = sessions.clone();
    in_order(
        cx,
        request,
        Duration::from_secs(45),
        "",
        |loaded| async move {
            let configs = loaded.config_options.unwrap_or_default();
            let live = Live::new(session, &configs, loaded.modes.as_ref());
            *opened.lock().unwrap() = Some(live);
            let subagents = sessions.lock().unwrap().loaded();
            for event in subagents {
                events.send(event).await?;
            }
            Ok(())
        },
    )
    .await
    .is_ok()
}

/// Opens a new agent session in `cwd`.
async fn create(
    cx: &ConnectionTo<Agent>,
    cwd: PathBuf,
    opened: &Shared,
    sessions: &sessions::Shared,
) -> Result<()> {
    let (opened, sessions) = (opened.clone(), sessions.clone());
    in_order(
        cx,
        NewSessionRequest::new(cwd),
        Duration::from_secs(45),
        t::session_timeout(),
        |created| async move {
            let configs = created.config_options.unwrap_or_default();
            let session = created.session_id;
            sessions.lock().unwrap().opened(session.clone());
            let live = Live::new(session, &configs, created.modes.as_ref());
            *opened.lock().unwrap() = Some(live);
            Ok(())
        },
    )
    .await
}

async fn stop_subagent(
    cx: &ConnectionTo<Agent>,
    sessions: &sessions::Shared,
    id: &SubagentId,
    events: &mpsc::Sender<Event>,
) -> Result<()> {
    let stopped = sessions.lock().unwrap().stop(id);
    if let Some((session, event)) = stopped {
        cx.send_notification(CancelNotification::new(session))
            .map_err(explain)?;
        if let Some(event) = event {
            events.send(event).await?;
        }
    }
    Ok(())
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
        sessions,
        quota,
        attached,
    } = links;
    let init = timeout(
        Duration::from_secs(30),
        cx.send_request(
            InitializeRequest::new(ProtocolVersion::V1)
                .client_capabilities(services::capabilities(profile.reports_subagents())),
        )
        .block_task(),
    )
    .await
    .context(t::acp_timeout())?
    .map_err(explain)?;
    ensure!(
        init.protocol_version == ProtocolVersion::V1,
        t::acp_version()
    );
    let quota = init.agent_capabilities.quota.is_some().then_some(quota);
    let resumed = match plan.resume {
        Some(saved) if init.agent_capabilities.load_session => {
            load(&cx, &cwd, saved, &opened, &sessions, &events).await
        }
        _ => false,
    };
    if !resumed {
        create(&cx, cwd, &opened, &sessions).await?;
    }
    apply_picks(&cx, &opened, &events, plan.picks, profile).await?;
    // Queued together with `announced`, so no change can slip between them.
    let ready = events.reserve().await?;
    let session = {
        let mut live = opened.lock().unwrap();
        let live = live.as_mut().context(t::session_closed())?;
        live.announced = true;
        ready.send(Event::Ready(Ready {
            session: live.session.0.to_string(),
            resumed,
            images: init.agent_capabilities.prompt_capabilities.image,
            options: live.options.clone(),
        }));
        live.session.clone()
    };
    if let Some(quota) = &quota {
        quota.refresh(&cx);
    }
    while let Some(command) = commands.recv().await {
        let prompt = match command {
            Command::Prompt(prompt) => prompt,
            Command::Set(setting, wanted) => {
                if let Err(error) = options::set(&cx, &opened, &events, setting, &wanted).await {
                    let reason = format!("{error:#}");
                    events.send(Event::ChangeFailed(setting, reason)).await?;
                }
                continue;
            }
            Command::StopBackground(_) => {
                sessions.lock().unwrap().stop_background();
                cx.send_notification(CancelNotification::new(session.clone()))
                    .map_err(explain)?;
                continue;
            }
            Command::StopSubagent(id) => {
                stop_subagent(&cx, &sessions, &id, &events).await?;
                continue;
            }
        };
        let id = prompt.id;
        sessions.lock().unwrap().begin(id);
        let files = prompt.content.iter().filter_map(|item| match item {
            Content::File { path, .. } => Some(path.clone()),
            Content::Image { .. } => None,
        });
        attached.lock().unwrap().extend(files);
        active.send_replace(Some(Turn {
            session: session.clone(),
            run: id,
            cancelled: false,
        }));
        let response = cx
            .send_request(PromptRequest::new(
                session.clone(),
                blocks(prompt.text, prompt.content)?,
            ))
            .block_task();
        tokio::pin!(response);
        events.send(Event::Started(id)).await?;
        let mut activity = active.subscribe();
        let idle = async {
            loop {
                match timeout(IDLE, activity.changed()).await {
                    Ok(Ok(())) => {}
                    // A question to the user may wait as long as the user does, and a
                    // command (a build, tests) or a subagent may work silently; Stop
                    // ends them.
                    Err(_)
                        if waiting.load(Ordering::Acquire) > 0
                            || sessions.lock().unwrap().busy() => {}
                    _ => break,
                }
            }
        };
        // The engine asks nothing else during a turn.
        let stops = async {
            while let Some(command) = commands.recv().await {
                if let Command::StopSubagent(id) = command {
                    stop_subagent(&cx, &sessions, &id, &events).await?;
                }
            }
            std::future::pending::<Result<()>>().await
        };
        let result = tokio::select! {
            biased;
            response = &mut response => response,
            lost = stops => return lost,
            _ = idle => bail!(t::agent_idle()),
            _ = prompt.cancel => {
                let stopped = sessions.lock().unwrap().stop_turn(id);
                cx.send_notification(CancelNotification::new(session.clone())).map_err(explain)?;
                for event in stopped {
                    events.send(event).await?;
                }
                timeout(Duration::from_secs(10), response).await
                    .context(t::stop_unconfirmed())?
            }
        };
        active.send_replace(None);
        sessions.lock().unwrap().ended();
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
                tracing::warn!(event = "acp.limit", code = i32::from(error.code));
                let text = {
                    let turn = sessions.lock().unwrap();
                    let gap = if turn.said().is_empty() { "" } else { "\n\n" };
                    (!turn.said().contains(error.message.trim()))
                        .then(|| format!("{gap}{}", readable(&error.message)))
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
