//! Sign-in over ACP (PRV-05, PRV-06): the methods `initialize` advertises, a
//! trial `session/new`, `authenticate` and `logout`. Each call uses its own
//! short-lived adapter process and never sends a prompt. Tokens and codes stay
//! with the agent; account details in replies are never read.
use std::{path::Path, time::Duration};

use agent_client_protocol::{
    self as acp, Agent, ErrorCode, UntypedMessage,
    v1::{
        ConnectionTo,
        schema::{AuthenticateRequest, NewSessionRequest},
    },
};
use anyhow::{Context, Result, bail};
use bc_engine::{
    AuthKind, AuthMethod, CommandLine, Launcher, Profile, Workdir, providers::SessionProbe,
};
use serde_json::{Value, json};
use tokio::time::timeout;
use tokio_util::compat::{TokioAsyncReadCompatExt, TokioAsyncWriteCompatExt};

/// What the adapter reported in `initialize` (and `session/new` when asked).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Inspection {
    pub methods: Vec<AuthMethod>,
    /// The adapter advertised ACP `logout` (`agentCapabilities.auth.logout`).
    pub logout: bool,
    pub quota: bool,
    pub session: Option<SessionProbe>,
}

enum Action {
    Inspect { deep: bool },
    Authenticate(String),
    Logout,
}

enum Reply {
    Inspected(Value, Option<SessionProbe>),
    Done,
    NotOffered,
}

fn offers_logout(init: &Value) -> bool {
    init.pointer("/agentCapabilities/auth/logout")
        .is_some_and(Value::is_object)
}

#[test]
fn codex_key_is_never_an_interactive_account_method() {
    let profile = crate::PROFILES
        .iter()
        .copied()
        .find(|p| p.id == "codex")
        .unwrap();
    let init = json!({"authMethods":[
        {"id":"api-key","_meta":{"api-key":{"provider":"openai"}}},
        {"id":"api-key","type":"agent"}
    ]});
    let methods = methods(&init, profile, &CommandLine::default());
    assert_eq!(methods.len(), 2);
    assert!(methods.iter().all(|m| m.kind == AuthKind::ApiKey));
}

/// Client capabilities that make adapters list their terminal sign-in:
/// ACP `auth.terminal` (Claude) and the older `_meta["terminal-auth"]` (Kilo).
fn initialize_params() -> Value {
    json!({
        "protocolVersion": 1,
        "clientCapabilities": {
            "fs": {"readTextFile": false, "writeTextFile": false},
            "terminal": false,
            "auth": {"terminal": true},
            "_meta": {"terminal-auth": true}
        },
        "clientInfo": {"name": "better-code", "version": env!("CARGO_PKG_VERSION")}
    })
}

/// Starts the adapter in `folder`, asks `initialize`, reads the sign-in
/// methods, and with `deep` tries `session/new`. `adapter` is the command
/// that starts the adapter (Node.js and its script), for terminal methods.
pub async fn inspect(
    launcher: &dyn Launcher,
    profile: Profile,
    adapter: &CommandLine,
    folder: &Path,
    deep: bool,
) -> Result<Inspection> {
    let Reply::Inspected(init, session) =
        run(launcher, profile, folder, Action::Inspect { deep }).await?
    else {
        bail!("Nieoczekiwana odpowiedź adaptera.");
    };
    Ok(Inspection {
        methods: methods(&init, profile, adapter),
        logout: offers_logout(&init),
        quota: init
            .pointer("/agentCapabilities/quota")
            .is_some_and(Value::is_object),
        session,
    })
}

/// ACP `authenticate` for an [`AuthKind::Agent`] method. The agent runs its
/// own flow (for Codex: the browser) and answers when it is finished.
pub async fn authenticate(
    launcher: &dyn Launcher,
    profile: Profile,
    folder: &Path,
    method: &str,
) -> Result<()> {
    if method == "api-key" {
        bail!("Użyj pola „Klucz API” w ustawieniach dostawcy.");
    }
    run(
        launcher,
        profile,
        folder,
        Action::Authenticate(method.into()),
    )
    .await?;
    Ok(())
}

/// ACP `logout`, sent only when the adapter advertises it. `Ok(false)`: not offered.
pub async fn logout(launcher: &dyn Launcher, profile: Profile, folder: &Path) -> Result<bool> {
    Ok(matches!(
        run(launcher, profile, folder, Action::Logout).await?,
        Reply::Done
    ))
}

async fn run(
    launcher: &dyn Launcher,
    profile: Profile,
    folder: &Path,
    action: Action,
) -> Result<Reply> {
    let workdir = Workdir::Project(folder.to_path_buf());
    let process = if matches!(action, Action::Inspect { deep: true }) {
        launcher.launch_session(profile, &workdir).await?
    } else {
        launcher.launch(profile, &workdir)?
    };
    let cwd = process.directory;
    let transport = acp::ByteStreams::new(process.input.compat_write(), process.output.compat());
    let client = acp::Client
        .v1()
        .connect_with(transport, async move |cx: ConnectionTo<Agent>| {
            Ok(talk(&cx, &cwd, action).await)
        });
    let mut exit = process.exit;
    let result = tokio::select! {
        status = &mut exit => bail!("Adapter {} zakończył pracę ({}).", profile.name, status?),
        result = client => result.map_err(|_| anyhow::anyhow!("Utracono połączenie ACP z {}.", profile.name))?,
    };
    // The adapter ends when its input closes. Waiting lets the caller remove
    // its working folder, which Windows keeps locked while the process runs.
    let _ = timeout(Duration::from_secs(5), exit).await;
    result
}

async fn talk(cx: &ConnectionTo<Agent>, cwd: &Path, action: Action) -> Result<Reply> {
    let init = timeout(
        Duration::from_secs(30),
        cx.send_request(UntypedMessage::new("initialize", initialize_params())?)
            .block_task(),
    )
    .await
    .context("Adapter nie odpowiedział na initialize w ciągu 30 s.")?
    .map_err(crate::explain)?;
    match action {
        Action::Inspect { deep } => {
            let session = if deep {
                let opened = timeout(
                    Duration::from_secs(45),
                    cx.send_request(NewSessionRequest::new(cwd.to_path_buf()))
                        .block_task(),
                )
                .await;
                Some(match opened {
                    Err(_) => SessionProbe::Failed("Agent nie otworzył sesji w ciągu 45 s.".into()),
                    Ok(Ok(_)) => SessionProbe::Opened,
                    Ok(Err(error)) if error.code == ErrorCode::AUTH_REQUIRED => {
                        SessionProbe::AuthRequired
                    }
                    Ok(Err(error)) => SessionProbe::Failed(format!("{:#}", crate::explain(error))),
                })
            } else {
                None
            };
            Ok(Reply::Inspected(init, session))
        }
        Action::Authenticate(method) => {
            // The user may take a while in the browser.
            timeout(
                Duration::from_secs(600),
                cx.send_request(AuthenticateRequest::new(method))
                    .block_task(),
            )
            .await
            .context("Logowanie nie zakończyło się w ciągu 10 minut.")?
            .map_err(crate::explain)?;
            Ok(Reply::Done)
        }
        Action::Logout if !offers_logout(&init) => Ok(Reply::NotOffered),
        Action::Logout => {
            timeout(
                Duration::from_secs(30),
                cx.send_request(UntypedMessage::new("logout", json!({}))?)
                    .block_task(),
            )
            .await
            .context("Adapter nie potwierdził wylogowania w ciągu 30 s.")?
            .map_err(crate::explain)?;
            Ok(Reply::Done)
        }
    }
}

/// The sign-in methods in an `initialize` result. A terminal method runs the
/// adapter's own command with its arguments (ACP `auth.terminal`); the older
/// `_meta["terminal-auth"]` form gives arguments for the adapter's script,
/// whatever program name it reports. Unknown kinds are left out.
pub fn methods(init: &Value, profile: Profile, adapter: &CommandLine) -> Vec<AuthMethod> {
    let text = |value: &Value, key: &str| value.get(key).and_then(Value::as_str).map(str::to_owned);
    let strings = |value: Option<&Value>| -> Vec<String> {
        value
            .and_then(Value::as_array)
            .map(|items| {
                items
                    .iter()
                    .filter_map(|item| item.as_str().map(str::to_owned))
                    .collect()
            })
            .unwrap_or_default()
    };
    let Some(list) = init.get("authMethods").and_then(Value::as_array) else {
        return Vec::new();
    };
    list.iter()
        .filter_map(|method| {
            let id = text(method, "id")?;
            let name = text(method, "name").unwrap_or_else(|| id.clone());
            let meta = method.get("_meta");
            let kind = match method.get("type").and_then(Value::as_str) {
                Some("terminal") => {
                    let mut command = adapter.clone();
                    command
                        .args
                        .extend(profile.args.iter().map(|a| a.to_string()));
                    command.args.extend(strings(method.get("args")));
                    command.env.extend(
                        profile
                            .env
                            .iter()
                            .map(|(k, v)| (k.to_string(), v.to_string())),
                    );
                    if let Some(env) = method.get("env").and_then(Value::as_object) {
                        let mut env: Vec<_> = env
                            .iter()
                            .filter_map(|(k, v)| Some((k.clone(), v.as_str()?.to_owned())))
                            .collect();
                        env.sort();
                        command.env.extend(env);
                    }
                    AuthKind::Terminal(command)
                }
                Some("env_var") => AuthKind::EnvVar(
                    method
                        .get("vars")
                        .and_then(Value::as_array)
                        .map(|vars| vars.iter().filter_map(|v| text(v, "name")).collect())
                        .unwrap_or_default(),
                ),
                None | Some("agent") => {
                    let legacy = meta.and_then(|m| m.get("terminal-auth"));
                    if let Some(args) = legacy.map(|t| strings(t.get("args")))
                        && !args.is_empty()
                    {
                        let mut command = adapter.clone();
                        command.args.extend(args);
                        AuthKind::Terminal(command)
                    } else if id == "api-key" || meta.and_then(|m| m.get("api-key")).is_some() {
                        AuthKind::ApiKey
                    } else {
                        AuthKind::Agent
                    }
                }
                Some(_) => return None,
            };
            Some(AuthMethod {
                id,
                name,
                description: text(method, "description")
                    .map(|d| d.trim().to_owned())
                    .filter(|d| !d.is_empty()),
                kind,
            })
        })
        .collect()
}
