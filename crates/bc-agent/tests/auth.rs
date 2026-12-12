//! Sign-in over ACP with a scripted in-memory peer. No accounts or subprocesses.
use std::{
    path::Path,
    sync::{Arc, Mutex},
    time::Duration,
};

use anyhow::Result;
use bc_agent::{PROFILES, auth};
use bc_engine::{
    AuthKind, AuthMethod, CommandLine, Launcher, Process, Profile, Workdir, providers::SessionProbe,
};
use serde_json::{Value, json};
use tokio::{
    io::{AsyncBufReadExt, AsyncWriteExt, BufReader, DuplexStream},
    time::timeout,
};

struct LocalPeer(Mutex<Option<DuplexStream>>);

impl Launcher for LocalPeer {
    fn launch(&self, _: Profile, workdir: &Workdir) -> Result<Process> {
        let Workdir::Project(directory) = workdir else {
            panic!("probes run in a temporary project folder");
        };
        let (output, input) = tokio::io::split(self.0.lock().unwrap().take().unwrap());
        Ok(Process {
            directory: directory.clone(),
            input: Box::new(input),
            output: Box::new(output),
            exit: Box::pin(std::future::pending()),
        })
    }
}

struct Peer(BufReader<DuplexStream>);

impl Peer {
    fn start() -> (Arc<LocalPeer>, Self) {
        let (client, peer) = tokio::io::duplex(16384);
        (
            Arc::new(LocalPeer(Mutex::new(Some(client)))),
            Self(BufReader::new(peer)),
        )
    }

    async fn read(&mut self) -> Value {
        let mut line = String::new();
        timeout(Duration::from_secs(3), self.0.read_line(&mut line))
            .await
            .unwrap()
            .unwrap();
        serde_json::from_str(&line).unwrap()
    }

    async fn reply(&mut self, request: &Value, result: Value) {
        let message = json!({"jsonrpc":"2.0","id":request["id"],"result":result});
        self.0
            .get_mut()
            .write_all(format!("{message}\n").as_bytes())
            .await
            .unwrap();
    }

    async fn fail(&mut self, request: &Value, code: i32, message: &str) {
        let message =
            json!({"jsonrpc":"2.0","id":request["id"],"error":{"code":code,"message":message}});
        self.0
            .get_mut()
            .write_all(format!("{message}\n").as_bytes())
            .await
            .unwrap();
    }

    /// Answers `initialize` and checks that terminal sign-in was offered.
    async fn initialize(&mut self, methods: Value, auth: Value) {
        let init = self.read().await;
        assert_eq!(init["method"], "initialize");
        assert_eq!(
            init["params"]["clientCapabilities"]["auth"]["terminal"],
            true
        );
        assert_eq!(
            init["params"]["clientCapabilities"]["_meta"]["terminal-auth"],
            true
        );
        self.reply(
            &init,
            json!({"protocolVersion":1,"agentCapabilities":{"auth":auth},"authMethods":methods}),
        )
        .await;
    }
}

fn adapter() -> CommandLine {
    CommandLine {
        program: "node".into(),
        args: vec!["adapter.js".into()],
        ..CommandLine::default()
    }
}

fn folder() -> &'static Path {
    Box::leak(std::env::temp_dir().into_boxed_path())
}

fn kilo() -> Profile {
    PROFILES[2]
}

#[tokio::test(start_paused = true)]
async fn advertised_methods_keep_their_exact_commands() {
    let (launcher, mut peer) = Peer::start();
    let probe = tokio::spawn(async move {
        auth::inspect(&*launcher, kilo(), &adapter(), folder(), false).await
    });
    peer.initialize(
        json!([
            {"id":"claude-ai-login","name":"Claude Subscription","description":"Use Claude subscription ",
             "type":"terminal","args":["--cli","auth","login"],"env":{"B":"2","A":"1"}},
            {"id":"kilo-login","name":"Login with Kilo","description":"Run `kilo auth login` in the terminal",
             "_meta":{"terminal-auth":{"command":"opencode","args":["auth","login"],"label":"Kilo Login"}}},
            {"id":"chat-gpt","name":"ChatGPT"},
            {"id":"api-key","name":"API Key","_meta":{"api-key":{"provider":"openai"}}},
            {"id":"key","name":"Key","type":"env_var","vars":[{"name":"OPENAI_API_KEY"}]},
            {"id":"future","name":"Future","type":"something_new"}
        ]),
        json!({"logout":{}}),
    )
    .await;
    let inspection = probe.await.unwrap().unwrap();
    assert!(inspection.logout);
    assert_eq!(inspection.session, None);
    let command = |args: &[&str], env: &[(&str, &str)]| CommandLine {
        program: "node".into(),
        args: args.iter().map(|a| a.to_string()).collect(),
        env: env
            .iter()
            .map(|(k, v)| (k.to_string(), v.to_string()))
            .collect(),
        cwd: None,
    };
    let method = |id: &str, name: &str, description: Option<&str>, kind| AuthMethod {
        id: id.into(),
        name: name.into(),
        description: description.map(str::to_owned),
        kind,
    };
    assert_eq!(
        inspection.methods,
        [
            // ACP terminal: the agent's own command, its launch arguments, then the method's.
            method(
                "claude-ai-login",
                "Claude Subscription",
                Some("Use Claude subscription"),
                AuthKind::Terminal(command(
                    &["adapter.js", "acp", "--pure", "--cli", "auth", "login"],
                    &[("KILO_CLIENT", "acp"), ("A", "1"), ("B", "2")]
                )),
            ),
            // `_meta.terminal-auth`: its arguments for the adapter's script, not its program name.
            method(
                "kilo-login",
                "Login with Kilo",
                Some("Run `kilo auth login` in the terminal"),
                AuthKind::Terminal(command(&["adapter.js", "auth", "login"], &[])),
            ),
            method("chat-gpt", "ChatGPT", None, AuthKind::Agent),
            method("api-key", "API Key", None, AuthKind::ApiKey),
            method(
                "key",
                "Key",
                None,
                AuthKind::EnvVar(vec!["OPENAI_API_KEY".into()])
            ),
        ]
    );
}

#[tokio::test(start_paused = true)]
async fn deep_check_maps_auth_required_to_signed_out() {
    let (launcher, mut peer) = Peer::start();
    let probe = tokio::spawn(async move {
        auth::inspect(&*launcher, PROFILES[0], &adapter(), folder(), true).await
    });
    peer.initialize(json!([]), json!({})).await;
    let new = peer.read().await;
    assert_eq!(new["method"], "session/new");
    assert_eq!(new["params"]["mcpServers"], json!([]));
    peer.fail(&new, -32000, "Authentication required").await;
    let inspection = probe.await.unwrap().unwrap();
    assert_eq!(inspection.session, Some(SessionProbe::AuthRequired));
    assert!(inspection.methods.is_empty() && !inspection.logout);
}

#[tokio::test(start_paused = true)]
async fn deep_check_reports_other_failures_without_secrets() {
    let (launcher, mut peer) = Peer::start();
    let probe = tokio::spawn(async move {
        auth::inspect(&*launcher, PROFILES[1], &adapter(), folder(), true).await
    });
    peer.initialize(json!([]), json!({})).await;
    let new = peer.read().await;
    peer.fail(&new, -32603, "Quota exceeded for key sk-live-1234")
        .await;
    let Some(SessionProbe::Failed(reason)) = probe.await.unwrap().unwrap().session else {
        panic!("expected a failure");
    };
    assert!(reason.contains("Quota exceeded"), "{reason}");
    assert!(!reason.contains("sk-live-1234"), "{reason}");

    let (launcher, mut peer) = Peer::start();
    let probe = tokio::spawn(async move {
        auth::inspect(&*launcher, PROFILES[1], &adapter(), folder(), true).await
    });
    peer.initialize(json!([]), json!({})).await;
    let new = peer.read().await;
    peer.reply(&new, json!({"sessionId":"probe"})).await;
    assert_eq!(
        probe.await.unwrap().unwrap().session,
        Some(SessionProbe::Opened)
    );
}

#[tokio::test(start_paused = true)]
async fn agent_method_sends_authenticate_with_its_id() {
    let (launcher, mut peer) = Peer::start();
    let login = tokio::spawn(async move {
        auth::authenticate(&*launcher, PROFILES[1], folder(), "chat-gpt").await
    });
    peer.initialize(json!([{"id":"chat-gpt","name":"ChatGPT"}]), json!({}))
        .await;
    let request = peer.read().await;
    assert_eq!(request["method"], "authenticate");
    assert_eq!(request["params"]["methodId"], "chat-gpt");
    peer.reply(&request, json!({})).await;
    login.await.unwrap().unwrap();

    let (launcher, mut peer) = Peer::start();
    let login = tokio::spawn(async move {
        auth::authenticate(&*launcher, PROFILES[1], folder(), "chat-gpt").await
    });
    peer.initialize(json!([]), json!({})).await;
    let request = peer.read().await;
    peer.fail(&request, -32603, "Login cancelled").await;
    let error = login.await.unwrap().unwrap_err();
    assert!(format!("{error:#}").contains("Login cancelled"));
}

#[tokio::test(start_paused = true)]
async fn logout_is_sent_only_when_advertised() {
    let (launcher, mut peer) = Peer::start();
    let logout = tokio::spawn(async move { auth::logout(&*launcher, kilo(), folder()).await });
    peer.initialize(json!([]), json!({})).await;
    assert!(!logout.await.unwrap().unwrap());

    let (launcher, mut peer) = Peer::start();
    let logout = tokio::spawn(async move { auth::logout(&*launcher, PROFILES[0], folder()).await });
    peer.initialize(json!([]), json!({"logout":{}})).await;
    let request = peer.read().await;
    assert_eq!(request["method"], "logout");
    peer.reply(&request, json!({})).await;
    assert!(logout.await.unwrap().unwrap());
}
