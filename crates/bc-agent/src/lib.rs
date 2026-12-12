//! ACP v1 over a private stdio connection. One connection per conversation.
use std::{path::PathBuf, sync::Arc, time::Duration};

use acp::schema::ProtocolVersion;
use agent_client_protocol::{
    self as acp, Agent,
    v1::{
        ConnectionTo,
        schema::{
            CancelNotification, ContentBlock, InitializeRequest, NewSessionRequest, PromptRequest,
            RequestPermissionOutcome, RequestPermissionRequest, RequestPermissionResponse,
            SessionId, SessionNotification, SessionUpdate, StopReason, TextContent,
        },
    },
};
use anyhow::{Context, Result, bail, ensure};
use bc_core::{AgentOutcome, RunId};
use bc_engine::{AgentDriver, Event, Launcher, Profile, Prompt};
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

pub struct AcpDriver(pub Arc<dyn Launcher>);

struct AbortOnDrop(tokio::task::JoinHandle<()>);
impl Drop for AbortOnDrop {
    fn drop(&mut self) {
        self.0.abort();
    }
}

type Active = watch::Sender<Option<(SessionId, RunId)>>;
fn current(active: &Active, session: &SessionId) -> Option<RunId> {
    active
        .borrow()
        .as_ref()
        .filter(|(sid, _)| sid == session)
        .map(|(_, run)| *run)
}

impl AgentDriver for AcpDriver {
    fn run(
        &self,
        profile: Profile,
        prompts: mpsc::Receiver<Prompt>,
        events: mpsc::Sender<Event>,
    ) -> BoxFuture<'static, Result<()>> {
        let launcher = self.0.clone();
        Box::pin(async move {
            let process = launcher.launch_temporary(profile)?;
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
            let permissions = (active.clone(), events.clone());
            let client = acp::Client
                .v1()
                .on_receive_notification(
                    async move |note: SessionNotification, _cx| {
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
                    async move |req: RequestPermissionRequest, responder, _cx| {
                        responder.respond(RequestPermissionResponse::new(
                            RequestPermissionOutcome::Cancelled,
                        ))?;
                        if let Some(id) = current(&permissions.0, &req.session_id) {
                            let _ = permissions.1.send(Event::PermissionDenied(id)).await;
                        }
                        Ok(())
                    },
                    acp::on_receive_request!(),
                )
                .connect_with(transport, async move |cx: ConnectionTo<Agent>| {
                    Ok(conversation(cx, cwd, active, prompts, events, profile).await)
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
    configs: Vec<acp::v1::schema::SessionConfigOption>,
    requested: Option<&str>,
) -> Result<Option<String>> {
    use acp::v1::schema::{
        SessionConfigKind, SessionConfigOptionValue, SetSessionConfigOptionRequest,
    };
    let Some(config) = configs.into_iter().find(|c| c.id.0.as_ref() == "model") else {
        ensure!(requested.is_none(), "Agent nie udostępnia wyboru modelu.");
        return Ok(None);
    };
    let SessionConfigKind::Select(select) = config.kind else {
        bail!("Nieobsługiwany format listy modeli.");
    };
    let current = select.current_value.0.as_ref();
    // Kilo can restore its image generator as the default in a new text session.
    let requested = requested
        .or_else(|| (current == "kilo/google/gemini-3-pro-image").then_some("kilo/kilo-auto/free"));
    let Some(target) = requested.filter(|target| *target != current) else {
        return Ok(Some(current.to_owned()));
    };
    use acp::v1::schema::SessionConfigSelectOptions::*;
    let values = match select.options {
        Ungrouped(options) => options,
        Grouped(groups) => groups.into_iter().flat_map(|g| g.options).collect(),
        _ => vec![],
    };
    let selected = values
        .into_iter()
        .find(|o| o.value.0.as_ref() == target)
        .context("Wybrany model nie jest dostępny w tej sesji ACP.")?;
    let request = SetSessionConfigOptionRequest::new(
        session.clone(),
        config.id.clone(),
        SessionConfigOptionValue::ValueId {
            value: selected.value,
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

async fn conversation(
    cx: ConnectionTo<Agent>,
    cwd: PathBuf,
    active: Active,
    mut prompts: mpsc::Receiver<Prompt>,
    events: mpsc::Sender<Event>,
    profile: Profile,
) -> Result<()> {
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
    let session = timeout(
        Duration::from_secs(45),
        cx.send_request(NewSessionRequest::new(cwd)).block_task(),
    )
    .await
    .context("Agent nie otworzył sesji w ciągu 45 s.")?
    .map_err(explain)?;
    let requested = std::env::var(profile.model_env).ok();
    let model = select_model(
        &cx,
        &session.session_id,
        session.config_options.unwrap_or_default(),
        requested.as_deref(),
    )
    .await?;
    let session = session.session_id;
    events.send(Event::Ready(model)).await?;
    while let Some(prompt) = prompts.recv().await {
        let id = prompt.id;
        active.send_replace(Some((session.clone(), id)));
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
            while let Ok(Ok(())) = timeout(Duration::from_secs(120), activity.changed()).await {}
        };
        let result = tokio::select! {
            biased;
            response = &mut response => response,
            _ = idle => bail!("Brak aktywności agenta przez 120 s. Zamknięto połączenie bez ponawiania wiadomości."),
            _ = prompt.cancel => {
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
