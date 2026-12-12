//! A real ACP client with a scripted in-memory peer. No accounts or subprocesses.
use std::{
    sync::{Arc, Mutex},
    time::Duration,
};

use anyhow::Result;
use bc_agent::{AcpDriver, PROFILES};
use bc_core::{AgentOutcome, RunStatus};
use bc_engine::{EngineHandle, Event, Launcher, Process, Profile, Session};
use serde_json::{Value, json};
use tokio::{
    io::{AsyncBufReadExt, AsyncWriteExt, BufReader, DuplexStream},
    runtime::Handle,
    sync::mpsc,
    time::timeout,
};

struct LocalPeer(Mutex<Option<DuplexStream>>);

impl Launcher for LocalPeer {
    fn launch_temporary(&self, _: Profile) -> Result<Process> {
        let (output, input) = tokio::io::split(self.0.lock().unwrap().take().unwrap());
        Ok(Process {
            directory: std::env::temp_dir(),
            input: Box::new(input),
            output: Box::new(output),
            exit: Box::pin(std::future::pending()),
        })
    }
}

struct TestChat {
    session: Session,
    events: mpsc::Receiver<Event>,
    peer: BufReader<DuplexStream>,
}

impl TestChat {
    fn new() -> Self {
        let (client, peer) = tokio::io::duplex(8192);
        let launch = Arc::new(LocalPeer(Mutex::new(Some(client))));
        let engine = EngineHandle::new(Handle::current(), Arc::new(AcpDriver(launch)));
        let (session, events) = engine.connect(Profile {
            model_env: "BC_TEST_UNSET_MODEL",
            ..PROFILES[0]
        });
        Self {
            session,
            events,
            peer: BufReader::new(peer),
        }
    }

    async fn read(&mut self) -> Value {
        let mut line = String::new();
        timeout(Duration::from_secs(3), self.peer.read_line(&mut line))
            .await
            .unwrap()
            .unwrap();
        serde_json::from_str(&line).unwrap()
    }

    async fn send(&mut self, value: Value) {
        self.peer
            .get_mut()
            .write_all(format!("{value}\n").as_bytes())
            .await
            .unwrap();
    }

    async fn event(&mut self) -> Event {
        let event = timeout(Duration::from_secs(3), self.events.recv())
            .await
            .unwrap()
            .unwrap();
        assert!(self.session.apply(&event), "rejected event {event:?}");
        event
    }

    async fn start_session(&mut self, config: Value) {
        let init = self.read().await;
        assert_eq!(init["method"], "initialize");
        self.send(json!({"jsonrpc":"2.0","id":init["id"],"result":{"protocolVersion":1,"agentCapabilities":{}}})).await;
        let new = self.read().await;
        assert_eq!(new["method"], "session/new");
        assert_eq!(new["params"]["mcpServers"], json!([]));
        self.send(json!({"jsonrpc":"2.0","id":new["id"],"result":{"sessionId":"chat","configOptions":config}}))
            .await;
    }

    async fn initialize(&mut self) {
        self.start_session(json!([])).await;
        assert!(matches!(self.event().await, Event::Ready(None)));
    }
}

#[tokio::test]
async fn waits_for_model_confirmation_before_forwarding_first_prompt() {
    let mut chat = TestChat::new();
    chat.session.send("hello".into()).unwrap();
    let mut models = json!([{
        "id":"model", "category":"model", "name":"Model", "type":"select",
        "currentValue":"kilo/google/gemini-3-pro-image",
        "options":[
            {"value":"kilo/google/gemini-3-pro-image","name":"Image"},
            {"value":"kilo/kilo-auto/free","name":"Text"}
        ]
    }]);
    chat.start_session(models.clone()).await;
    let select = chat.read().await;
    assert_eq!(select["method"], "session/set_config_option");
    assert_eq!(select["params"]["value"], "kilo/kilo-auto/free");
    models[0]["currentValue"] = select["params"]["value"].clone();
    chat.send(json!({"jsonrpc":"2.0","id":select["id"],"result":{"configOptions":models}}))
        .await;
    assert!(
        matches!(chat.event().await, Event::Ready(Some(model)) if model == "kilo/kilo-auto/free")
    );
    assert_eq!(chat.read().await["method"], "session/prompt");
}

#[tokio::test]
async fn launch_error_does_not_expose_provider_payload() {
    let mut chat = TestChat::new();
    chat.session.send("hello".into()).unwrap();
    let init = chat.read().await;
    chat.send(json!({"jsonrpc":"2.0","id":init["id"],"error":{"code":-32603,
        "message":"Usage limit reached for key sk-live-1234 (Bearer abcdef) token 9f8e7d6c5b4a39281706f5e4d3c2b1a0.",
        "data":{"detail":"DO_NOT_DISPLAY"}}})).await;
    let Event::Disconnected(reason) = chat.event().await else {
        panic!("expected disconnect");
    };
    assert!(reason.contains("Usage limit reached"), "{reason}");
    for secret in [
        "DO_NOT_DISPLAY",
        "sk-live-1234",
        "abcdef",
        "9f8e7d6c5b4a39281706f5e4d3c2b1a0",
    ] {
        assert!(!reason.contains(secret), "{reason} leaks {secret}");
    }
    assert!(!chat.session.busy());
}

#[tokio::test]
async fn first_turn_can_be_stopped_before_connection_and_replaced() {
    let mut chat = TestChat::new();
    let first = chat.session.send("never sent".into()).unwrap();
    assert!(chat.session.send("duplicate".into()).is_err());
    chat.session.stop();
    assert!(!chat.session.busy());
    let second = chat.session.send("next".into()).unwrap();
    assert!(!chat.session.apply(&Event::Text(first, "stale".into())));
    chat.initialize().await;
    let message = chat.read().await;
    assert_eq!(message["params"]["prompt"][0]["text"], "next");
    assert!(matches!(chat.event().await,Event::Started(id) if id == second));
    chat.send(json!({"jsonrpc":"2.0","id":message["id"],"result":{"stopReason":"end_turn"}}))
        .await;
    assert!(matches!(
        chat.event().await,
        Event::Finished(_, AgentOutcome::Completed)
    ));
    assert!(!chat.session.apply(&Event::Text(second, "late".into())));
}

#[tokio::test]
async fn stream_permission_and_cancel_wait_for_confirmation() {
    let mut chat = TestChat::new();
    chat.initialize().await;
    chat.session.send("first".into()).unwrap();
    let message = chat.read().await;
    assert_eq!(message["method"], "session/prompt");
    assert!(matches!(chat.event().await, Event::Started(_)));
    for session in ["not-this-chat", "chat"] {
        chat.send(json!({"jsonrpc":"2.0","method":"session/update","params":{"sessionId":session,
            "update":{"sessionUpdate":"agent_message_chunk","content":{"type":"text","text":session}}
        }})).await;
    }
    assert!(matches!(chat.event().await,Event::Text(_, text) if text == "chat"));
    chat.send(json!({"jsonrpc":"2.0","id":99,"method":"session/request_permission","params":{
        "sessionId":"chat","toolCall":{"toolCallId":"tool"},"options":[{"optionId":"allow","name":"Allow","kind":"allow_once"}]
    }})).await;
    assert_eq!(
        chat.read().await["result"]["outcome"]["outcome"],
        "cancelled"
    );
    assert!(matches!(chat.event().await, Event::PermissionDenied(_)));
    chat.session.stop();
    chat.session.stop();
    let stop = chat.read().await;
    assert_eq!(stop["method"], "session/cancel");
    assert_eq!(stop["params"]["sessionId"], "chat");
    assert!(chat.session.busy());
    chat.send(json!({"jsonrpc":"2.0","id":message["id"],"result":{"stopReason":"cancelled"}}))
        .await;
    assert!(matches!(
        chat.event().await,
        Event::Finished(_, AgentOutcome::Cancelled)
    ));
    assert!(!chat.session.busy());
}

#[tokio::test]
async fn losing_the_process_during_stop_is_not_a_confirmed_cancel() {
    let mut chat = TestChat::new();
    chat.initialize().await;
    chat.session.send("hello".into()).unwrap();
    assert!(matches!(chat.event().await, Event::Started(_)));
    chat.session.stop();
    chat.peer.get_mut().shutdown().await.unwrap();
    assert!(matches!(chat.event().await, Event::Disconnected(_)));
    assert_eq!(
        chat.session.current().unwrap().status,
        RunStatus::Interrupted
    );
    assert!(chat.session.send("retry".into()).is_err());
}
