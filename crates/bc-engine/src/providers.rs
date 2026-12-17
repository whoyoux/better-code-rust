//! Settings → Providers (PRV-02…06): status, installation, sign-in and the
//! enabled flag of each agent profile. Plan: `docs/T3-FUNKCJE-I-ARCHITEKTURA-RUST.md` §6.15.
//!
//! # API for the settings screen
//!
//! The UI only calls [`EngineHandle`](crate::EngineHandle). Every method runs
//! on the engine runtime and can be awaited on any executor.
//!
//! | Method | Returns | Notes |
//! |---|---|---|
//! | `disabled_providers()` | `Vec<String>` of [`Profile::name`]s | PRV-02. Everything not listed is enabled (the default). |
//! | `set_provider_enabled(name, on)` | `()` | Stored in `state.db`. A disabled profile is never probed, and `connect` refuses a new session for it with a reason as `Event::Disconnected`. Threads and history stay. |
//! | `provider_status(profile, deep)` | [`ProviderStatus`] | PRV-03, PRV-05. `deep: false` is the passive check for the list and background refresh: Node.js, adapter files, the provider's own status command and ACP `initialize`. `deep: true` is the "Sprawdź ponownie" button: it also opens an ACP `session/new` in an empty temporary folder. No prompt is sent either way. |
//! | `install_plan(profile)` | [`InstallPlan`] | PRV-04. Downloads nothing. Show the publisher, every file with its address and checksum, the size, the command if any and the target folder, and install only after the user confirms. Fails with a message when the provider needs Node.js 22+ or npm and it is missing. |
//! | `install(plan)` | [`Installation`] | Streams [`InstallEvent::Stage`] and [`InstallEvent::Output`] and ends with one [`InstallEvent::Finished`]. `cancel()` or dropping it stops the download or npm and removes what it left. Check the status again afterwards. |
//! | `login(profile, method)` | [`LoginOutcome`] | PRV-06. Pass an [`AuthMethod`] from `ProviderStatus::auth_methods` as it is. [`AuthKind::Terminal`] opens a system terminal running exactly `command` (show it first). [`AuthKind::Agent`] asks the adapter (ACP `authenticate`); the agent opens the browser itself and the future resolves when it is done. Then check the status again. |
//! | `logout(profile)` | [`LogoutOutcome`] | Uses the advertised ACP `logout` or the provider's own CLI in a terminal ([`ProviderStatus::logout`]). |
//!
//! All methods return `Result`; `Err` is a Polish message for the user. A
//! terminal sign-in returns as soon as the window opens: check again when the
//! user comes back. API keys use `update_api_key` and the selected adapter's
//! environment, never a command line or an ACP payload. The UI labels
//! profiles itself (e.g. "Claude" for `Claude Code`, §6.15 rule 7).
//!
//! What the adapters advertise (pinned versions, checked on Windows 11):
//! Claude: terminal `claude-ai-login`, `console-login`, ACP `logout`. Codex:
//! agent `chat-gpt`, API key `api-key`, ACP `logout`. Kilo: terminal
//! `kilo-login` (`kilo auth login`), sign-out with `kilo auth logout`.
//!
//! Rules kept by every implementation: credential files and tokens of the
//! providers are never read, copied or stored; status comes from the
//! provider's own tools; names, e-mails and organizations are never parsed,
//! kept or logged; nothing is installed without an explicit call.
use crate::{
    EngineHandle, Millis, Profile,
    secrets::{ApiKey, SecretError, SecretStore},
};
use anyhow::Result;
use bc_i18n::engine as t;
use futures::future::BoxFuture;
use std::path::PathBuf;
use tokio::sync::{mpsc, oneshot};

/// Lowest supported Node.js major version.
pub const NODE_MAJOR: u32 = 22;

impl Profile {
    /// Claude continues the spend of a resumed session only if the previous
    /// process saved its total in the transcript. Otherwise it counts from zero.
    pub(crate) fn cost_may_restart(self) -> bool {
        self.id == "claude"
    }

    /// The reviewed adapters that report subagents as sessions of their own.
    /// Kilo shows them as a tool call.
    pub fn reports_subagents(self) -> bool {
        matches!(self.id, "claude" | "codex")
    }

    /// Child-process credential filtering is specific to the reviewed CLIs.
    /// Recheck shell and MCP environments before allowing another version.
    pub fn supports_api_key_version(self, version: Option<&str>) -> bool {
        match self.api_key_env() {
            Some("ANTHROPIC_API_KEY") => version == Some("0.117.1"),
            Some("KILO_CONFIG_CONTENT") => version == Some("7.8.32"),
            Some(_) => true,
            None => false,
        }
    }

    /// Only known ACP entry points may receive a key. Never use variable
    /// names, commands or provider ids suggested by an ACP message.
    pub fn api_key_env(self) -> Option<&'static str> {
        match (self.id, self.package, self.entry, self.args) {
            (
                "claude",
                "@agentclientprotocol/claude-agent-acp",
                "@agentclientprotocol/claude-agent-acp/dist/index.js",
                [],
            ) => Some("ANTHROPIC_API_KEY"),
            (
                "codex",
                "@agentclientprotocol/codex-acp",
                "@agentclientprotocol/codex-acp/dist/index.js",
                [],
            ) => Some("CODEX_API_KEY"),
            ("kilo", "@kilocode/cli", "@kilocode/cli/bin/kilo", ["acp", "--pure"]) => {
                Some("KILO_CONFIG_CONTENT")
            }
            _ => None,
        }
    }
}

/// A program with arguments, shown to the user before it runs.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct CommandLine {
    pub program: PathBuf,
    pub args: Vec<String>,
    /// Variables set for this command only, as the agent advertised them.
    pub env: Vec<(String, String)>,
    pub cwd: Option<PathBuf>,
}

impl CommandLine {
    /// One line for display and copying, e.g. `KEY=value "C:\Program Files\nodejs\node.exe" script --cli`.
    pub fn display(&self) -> String {
        let quote = |text: &str| {
            if !text.is_empty()
                && text
                    .chars()
                    .all(|c| c.is_ascii_alphanumeric() || "-_./\\:=@+,".contains(c))
            {
                text.to_owned()
            } else {
                format!("\"{text}\"")
            }
        };
        let mut parts: Vec<String> = self
            .env
            .iter()
            .map(|(key, value)| format!("{key}={}", quote(value)))
            .collect();
        parts.push(quote(&self.program.to_string_lossy()));
        parts.extend(self.args.iter().map(|arg| quote(arg)));
        parts.join(" ")
    }
}

/// How the provider's own CLI tells whether the user is signed in. Only the
/// named signal is read; credential files are never opened by us.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct SignInCheck {
    /// Script under the adapter's `node_modules`, run with Node.js.
    pub script: &'static str,
    pub args: &'static [&'static str],
    pub reply: SignInReply,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SignInReply {
    /// Standard output is JSON; only its boolean `loggedIn` field is read.
    JsonLoggedIn,
    /// Exit code 0: signed in. Another code with this text in the output: signed out.
    ExitCode { signed_out: &'static str },
    /// Output lines `N credentials` and `N environment variables` (Kilo): any is signed in.
    CredentialCount,
}

/// What the provider reported about sign-in.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum SignIn {
    In,
    Out,
    /// No unambiguous answer; the reason is for the user.
    Unknown(String),
}

impl SignInReply {
    /// Reads the status command's result. Account details in the output are ignored.
    pub fn read(self, code: Option<i32>, stdout: &str, stderr: &str) -> SignIn {
        let unknown = || {
            SignIn::Unknown(match code {
                Some(code) => t::status_code(code),
                None => t::status_interrupted().into(),
            })
        };
        match self {
            Self::JsonLoggedIn => {
                let logged_in = stdout.lines().find_map(|line| {
                    let line = line.trim();
                    // `"loggedIn": true,` in the CLI's pretty-printed JSON.
                    let rest = line.strip_prefix("\"loggedIn\"")?.trim_start();
                    let value = rest.strip_prefix(':')?.trim().trim_end_matches(',');
                    match value {
                        "true" => Some(true),
                        "false" => Some(false),
                        _ => None,
                    }
                });
                match logged_in {
                    Some(true) => SignIn::In,
                    Some(false) => SignIn::Out,
                    None => unknown(),
                }
            }
            Self::ExitCode { signed_out } => match code {
                Some(0) => SignIn::In,
                Some(_) if stdout.contains(signed_out) || stderr.contains(signed_out) => {
                    SignIn::Out
                }
                _ => unknown(),
            },
            Self::CredentialCount => {
                let counts: Vec<u64> = strip_ansi(stdout)
                    .lines()
                    .filter_map(|line| {
                        let words: Vec<&str> = line.split_whitespace().collect();
                        let count = match words[..] {
                            [.., count, kind] if kind.starts_with("credential") => count,
                            [.., count, "environment", kind] if kind.starts_with("variable") => {
                                count
                            }
                            _ => return None,
                        };
                        count.parse().ok()
                    })
                    .collect();
                match (code, counts.iter().sum::<u64>()) {
                    (Some(0), n) if n > 0 => SignIn::In,
                    (Some(0), _) if !counts.is_empty() => SignIn::Out,
                    _ => unknown(),
                }
            }
        }
    }
}

fn strip_ansi(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    let mut chars = text.chars();
    while let Some(c) = chars.next() {
        if c == '\u{1b}' {
            // CSI sequence: ESC [ parameters final-byte.
            if chars.next() == Some('[') {
                for c in chars.by_ref() {
                    if c.is_ascii_alphabetic() {
                        break;
                    }
                }
            }
        } else {
            out.push(c);
        }
    }
    out
}

/// One way to sign in, as the adapter advertised it in `initialize`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct AuthMethod {
    pub id: String,
    pub name: String,
    pub description: Option<String>,
    pub kind: AuthKind,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum AuthKind {
    /// Run in a visible system terminal by the provider's own CLI. ACP
    /// `authenticate` is never sent for it.
    Terminal(CommandLine),
    /// ACP `authenticate`: the agent runs its own flow (e.g. opens the browser).
    Agent,
    /// Handled by the separate API key field, never an ACP payload.
    ApiKey,
    /// Informational only. Never let an adapter choose where we send a secret.
    EnvVar(Vec<String>),
}

/// How to sign out, if the provider offers a way.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub enum Logout {
    /// The adapter advertised ACP `logout`.
    Acp,
    /// The provider's own CLI, run in a terminal.
    Terminal(CommandLine),
    /// No supported way; the user signs out with the provider's tools.
    #[default]
    Unsupported,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum ProviderState {
    Disabled,
    /// No Node.js 22+. `found`: the version of an older Node.js, if any.
    NodeMissing {
        found: Option<String>,
    },
    NotInstalled,
    NotSignedIn,
    /// Something is wrong or unclear; the reason is for the user.
    NeedsAttention(String),
    Ready,
}

impl ProviderState {
    /// For the log, which never gets a reason or version.
    pub(crate) fn name(&self) -> &'static str {
        match self {
            Self::Disabled => "disabled",
            Self::NodeMissing { found: None } => "node_missing",
            Self::NodeMissing { found: Some(_) } => "node_too_old",
            Self::NotInstalled => "not_installed",
            Self::NotSignedIn => "not_signed_in",
            Self::NeedsAttention(_) => "needs_attention",
            Self::Ready => "ready",
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ProviderStatus {
    /// Presence only. A locked store is distinct from an absent entry.
    pub api_key: Result<bool, SecretError>,
    /// [`Profile::name`].
    pub profile: &'static str,
    pub state: ProviderState,
    /// From the installed `package.json`; never by running the adapter.
    pub adapter_version: Option<String>,
    pub node_version: Option<String>,
    /// The adapter's folder: `agents/v2/<id>` or, from older installs, `agents/v1`.
    pub install_dir: Option<PathBuf>,
    /// Installed by the old shared `install_agents.py` layout (`agents/v1`);
    /// installing again moves the provider to its own folder.
    pub legacy_install: bool,
    pub auth_methods: Vec<AuthMethod>,
    pub logout: Logout,
    /// Whether `session/new` was tried.
    pub deep: bool,
    pub checked_at: Millis,
}

impl ProviderStatus {
    pub fn new(profile: &'static str, state: ProviderState) -> Self {
        Self {
            api_key: Ok(false),
            profile,
            state,
            adapter_version: None,
            node_version: None,
            install_dir: None,
            legacy_install: false,
            auth_methods: Vec::new(),
            logout: Logout::Unsupported,
            deep: false,
            checked_at: crate::store::now(),
        }
    }
}

/// Node.js as found on this machine.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum NodeCheck {
    Found(String),
    TooOld(String),
    Missing,
    /// The provider's own program runs without Node.js.
    NotNeeded,
}

/// Result of an ACP `session/new` in a temporary folder.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum SessionProbe {
    Opened,
    /// ACP `auth_required` (-32000).
    AuthRequired,
    Failed(String),
}

/// What a check found, in the order it is looked at.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Observed {
    pub node: NodeCheck,
    pub installed: bool,
    /// ACP `initialize`: `Err` with the reason when it failed.
    pub initialize: Option<Result<(), String>>,
    pub sign_in: Option<SignIn>,
    pub session: Option<SessionProbe>,
}

impl Observed {
    /// The state to show. "Not signed in" only on a clear signal.
    pub fn state(&self) -> ProviderState {
        match &self.node {
            NodeCheck::Missing => return ProviderState::NodeMissing { found: None },
            NodeCheck::TooOld(version) => {
                return ProviderState::NodeMissing {
                    found: Some(version.clone()),
                };
            }
            NodeCheck::Found(_) | NodeCheck::NotNeeded => {}
        }
        if !self.installed {
            return ProviderState::NotInstalled;
        }
        if let Some(Err(reason)) = &self.initialize {
            return ProviderState::NeedsAttention(reason.clone());
        }
        // Claude opens a session even when signed out, so the provider's own
        // "signed out" wins over an opened session.
        match (&self.session, &self.sign_in) {
            (Some(SessionProbe::AuthRequired), _) | (_, Some(SignIn::Out)) => {
                ProviderState::NotSignedIn
            }
            (Some(SessionProbe::Failed(reason)), _) => {
                ProviderState::NeedsAttention(reason.clone())
            }
            (_, Some(SignIn::In)) | (Some(SessionProbe::Opened), _) => ProviderState::Ready,
            (None, Some(SignIn::Unknown(reason))) => ProviderState::NeedsAttention(reason.clone()),
            (None, None) => ProviderState::NeedsAttention(t::sign_in_unchecked().into()),
        }
    }
}

/// What an installation is for.
#[derive(Clone, Copy, Debug)]
pub enum Installable {
    Provider(Profile),
    /// A language server by its id (PNL-16).
    Language(&'static str),
}

/// Everything an installation downloads and runs. Shown to the user, who has
/// to confirm it before anything is downloaded.
#[derive(Clone, Debug)]
pub struct InstallPlan {
    pub program: Installable,
    pub version: String,
    /// Who made the programs.
    pub publisher: &'static str,
    /// The publisher's page of this version, to compare with.
    pub page: String,
    /// Every file that is downloaded. Nothing else is.
    pub files: Vec<InstallFile>,
    /// Bytes to download, all files together.
    pub size: u64,
    /// `npm ci --ignore-scripts --no-audit --no-fund`, run in the staging
    /// folder. `None`: the files are the provider's own programs.
    pub command: Option<CommandLine>,
    /// Final folder (`agents/v2/<id>`); replaced only after everything succeeded.
    pub target: PathBuf,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct InstallFile {
    pub url: String,
    /// `sha256-<hex>` or npm's `sha512-<base64>`. Checked before the file is used.
    pub checksum: String,
}

impl InstallFile {
    pub fn name(&self) -> &str {
        self.url.rsplit('/').next().unwrap_or(&self.url)
    }
}

/// What a running installation is doing.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum InstallStage {
    Downloading {
        received: u64,
        total: u64,
    },
    Verifying,
    Unpacking,
    /// npm downloads and checks the packages itself.
    Packages,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum InstallEvent {
    Stage(InstallStage),
    /// One line of npm output.
    Output(String),
    /// The last event. `Err` holds a message for the user.
    Finished(Result<(), String>),
}

/// A running installation. Dropping it cancels.
pub struct Installation {
    pub events: mpsc::Receiver<InstallEvent>,
    pub(crate) cancel: Option<oneshot::Sender<()>>,
}

impl Installation {
    /// Stops the download or npm and cleans up; a `Finished(Err)` event follows.
    pub fn cancel(&mut self) {
        if let Some(cancel) = self.cancel.take() {
            let _ = cancel.send(());
        }
    }
}

// Also keeps a closure that reads `events` from capturing only that field, which
// would drop `cancel` and stop the installation as soon as it starts.
impl Drop for Installation {
    fn drop(&mut self) {
        self.cancel();
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum LoginOutcome {
    /// A terminal window runs the command; check the status after the user finishes.
    TerminalOpened(CommandLine),
    /// No terminal could be opened: show the command for the user to run.
    RunYourself(CommandLine),
    /// The agent finished its own sign-in flow.
    Authenticated,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum LogoutOutcome {
    Done,
    TerminalOpened(CommandLine),
    RunYourself(CommandLine),
}

/// Provider management, implemented by the platform layer (`bc-app` wires it).
pub trait Providers: Send + Sync {
    /// Open on a blocking worker, just like lookups and changes.
    fn secret_store(&self) -> Result<std::sync::Arc<dyn SecretStore>, SecretError> {
        Err(SecretError::Unavailable)
    }

    fn status(&self, profile: Profile, deep: bool) -> BoxFuture<'static, ProviderStatus>;
    fn install_plan(&self, profile: Profile) -> Result<InstallPlan>;
    /// Reports stages and npm output to `events`; stops when `cancel` resolves (also when its sender is dropped).
    fn install(
        &self,
        plan: InstallPlan,
        events: mpsc::Sender<InstallEvent>,
        cancel: oneshot::Receiver<()>,
    ) -> BoxFuture<'static, Result<()>>;
    fn login(
        &self,
        profile: Profile,
        method: AuthMethod,
    ) -> BoxFuture<'static, Result<LoginOutcome>>;
    fn logout(&self, profile: Profile) -> BoxFuture<'static, Result<LogoutOutcome>>;
}

impl EngineHandle {
    /// Save a replacement, or remove the provider's entry after confirmation.
    pub fn update_api_key(
        &self,
        profile: Profile,
        key: Option<ApiKey>,
    ) -> BoxFuture<'static, Result<(), SecretError>> {
        let providers = self.providers.clone();
        let task = self.runtime.spawn_blocking(move || {
            let store = providers.ok_or(SecretError::Unavailable)?.secret_store()?;
            match key {
                Some(key) => store.write(profile.id, &key),
                None => store.delete(profile.id),
            }
        });
        Box::pin(async move { task.await.unwrap_or(Err(SecretError::Unavailable)) })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn observed() -> Observed {
        Observed {
            node: NodeCheck::Found("v22.12.0".into()),
            installed: true,
            initialize: Some(Ok(())),
            sign_in: Some(SignIn::In),
            session: None,
        }
    }

    #[test]
    fn node_and_install_come_before_sign_in() {
        let mut o = observed();
        o.node = NodeCheck::TooOld("v20.1.0".into());
        o.installed = false;
        assert_eq!(
            o.state(),
            ProviderState::NodeMissing {
                found: Some("v20.1.0".into())
            }
        );
        o.node = NodeCheck::Missing;
        assert_eq!(o.state(), ProviderState::NodeMissing { found: None });
        o.node = NodeCheck::Found("v24.0.0".into());
        assert_eq!(o.state(), ProviderState::NotInstalled);
        o.node = NodeCheck::NotNeeded;
        assert_eq!(o.state(), ProviderState::NotInstalled);
        o.installed = true;
        o.initialize = Some(Err("Adapter nie odpowiada.".into()));
        assert_eq!(
            o.state(),
            ProviderState::NeedsAttention("Adapter nie odpowiada.".into())
        );
    }

    #[test]
    fn signed_out_only_on_a_clear_signal() {
        let mut o = observed();
        assert_eq!(o.state(), ProviderState::Ready);
        o.sign_in = Some(SignIn::Out);
        assert_eq!(o.state(), ProviderState::NotSignedIn);
        o.sign_in = Some(SignIn::Unknown("kod 3".into()));
        assert_eq!(o.state(), ProviderState::NeedsAttention("kod 3".into()));
        o.sign_in = None;
        assert!(matches!(o.state(), ProviderState::NeedsAttention(_)));
        // An opened session settles an unclear CLI answer, but not a clear "signed out".
        o.sign_in = Some(SignIn::Unknown("kod 3".into()));
        o.session = Some(SessionProbe::Opened);
        assert_eq!(o.state(), ProviderState::Ready);
        o.sign_in = Some(SignIn::Out);
        assert_eq!(o.state(), ProviderState::NotSignedIn);
        o.sign_in = Some(SignIn::In);
        o.session = Some(SessionProbe::AuthRequired);
        assert_eq!(o.state(), ProviderState::NotSignedIn);
        o.session = Some(SessionProbe::Failed("limit".into()));
        assert_eq!(o.state(), ProviderState::NeedsAttention("limit".into()));
    }

    #[test]
    fn reads_claude_json_without_account_fields() {
        let reply = SignInReply::JsonLoggedIn;
        let out = "{\n  \"loggedIn\": true,\n  \"email\": \"x@example.com\"\n}";
        assert_eq!(reply.read(Some(0), out, ""), SignIn::In);
        let out = "{\n  \"loggedIn\": false,\n  \"authMethod\": \"none\"\n}";
        assert_eq!(reply.read(Some(1), out, ""), SignIn::Out);
        assert!(matches!(
            reply.read(Some(1), "crash", ""),
            SignIn::Unknown(_)
        ));
    }

    #[test]
    fn reads_codex_exit_code() {
        let reply = SignInReply::ExitCode {
            signed_out: "Not logged in",
        };
        assert_eq!(
            reply.read(Some(0), "Logged in using ChatGPT", ""),
            SignIn::In
        );
        assert_eq!(
            reply.read(Some(1), "", "WARNING\nNot logged in\n"),
            SignIn::Out
        );
        assert!(matches!(
            reply.read(Some(2), "", "panic"),
            SignIn::Unknown(_)
        ));
        assert!(matches!(reply.read(None, "", ""), SignIn::Unknown(_)));
    }

    #[test]
    fn counts_kilo_credentials_and_environment() {
        let reply = SignInReply::CredentialCount;
        let none = "\u{1b}[0m\r\n\u{1b}[90m┌\u{1b}[39m  Credentials \u{1b}[90m~\\auth.json\n\u{1b}[90m└\u{1b}[39m  0 credentials\n";
        assert_eq!(reply.read(Some(0), none, ""), SignIn::Out);
        let one = "┌  Credentials\n●  Kilo Gateway oauth\n└  1 credentials\n";
        assert_eq!(reply.read(Some(0), one, ""), SignIn::In);
        let env = format!(
            "{none}┌  Environment\n●  OpenRouter OPENROUTER_API_KEY\n└  1 environment variable\n"
        );
        assert_eq!(reply.read(Some(0), &env, ""), SignIn::In);
        assert!(matches!(
            reply.read(Some(0), "usage", ""),
            SignIn::Unknown(_)
        ));
        assert!(matches!(reply.read(Some(1), one, ""), SignIn::Unknown(_)));
    }

    #[test]
    fn command_line_quotes_spaces_and_env() {
        let command = CommandLine {
            program: PathBuf::from(r"C:\Program Files\nodejs\node.exe"),
            args: vec!["index.js".into(), "--cli".into(), "a b".into()],
            env: vec![("KILO_CLIENT".into(), "acp".into())],
            cwd: None,
        };
        assert_eq!(
            command.display(),
            r#"KILO_CLIENT=acp "C:\Program Files\nodejs\node.exe" index.js --cli "a b""#
        );
    }
}
