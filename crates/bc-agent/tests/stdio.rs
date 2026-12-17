//! A real ACP client with a scripted in-memory peer. No accounts or subprocesses.
use std::{
    sync::{Arc, Mutex},
    time::Duration,
};

use anyhow::Result;
use bc_agent::{AcpDriver, PROFILES};
use bc_core::{AgentOutcome, RunId, RunStatus};
use bc_engine::{
    Attachment, Change, EngineHandle, Event, Launcher, MemoryStore, PauseReason, PermissionRequest,
    Picks, Place, Process, Profile, Queue, QueueReply, QueuedMessage, Ready, Session, SessionPlan,
    Setting, StateStore, StoredRun, ToolCall, ToolContent, ToolKind, ToolStatus, Workdir,
    question::{AgentQuestion, Answer, Reply},
    usage::Cost,
};
use serde_json::{Value, json};
use tokio::{
    io::{AsyncBufReadExt, AsyncWriteExt, BufReader, DuplexStream},
    runtime::Handle,
    sync::mpsc,
    time::timeout,
};

#[path = "stdio/subagents.rs"]
mod subagents;

struct LocalPeer(Mutex<Option<DuplexStream>>);

impl Launcher for LocalPeer {
    fn launch(&self, _: Profile, workdir: &Workdir) -> Result<Process> {
        let (output, input) = tokio::io::split(self.0.lock().unwrap().take().unwrap());
        Ok(Process {
            directory: match workdir {
                Workdir::Project(p) => p.clone(),
                _ => std::env::temp_dir(),
            },
            input: Box::new(input),
            output: Box::new(output),
            exit: Box::pin(std::future::pending()),
        })
    }
}

struct TestChat {
    profile: Profile,
    engine: EngineHandle,
    store: MemoryStore,
    thread: bc_core::ThreadId,
    session: Session,
    events: mpsc::Receiver<Event>,
    peer: BufReader<DuplexStream>,
    /// The user's files; the application's copies are in `data`.
    files: tempfile::TempDir,
}

async fn read_message(peer: &mut BufReader<DuplexStream>, keepalive: bool) -> Value {
    let mut line = String::new();
    loop {
        line.clear();
        assert_ne!(
            peer.read_line(&mut line).await.unwrap(),
            0,
            "ACP peer closed"
        );
        // Kilo on Windows receives a blank line while a turn is active.
        if !keepalive || line != "\n" {
            return serde_json::from_str(&line).unwrap();
        }
    }
}

#[tokio::test]
async fn kilo_keepalives_between_messages_are_not_json() {
    let (mut client, stream) = tokio::io::duplex(128);
    let mut peer = BufReader::new(stream);
    client.write_all(b"1\n\n\n2\n").await.unwrap();
    assert_eq!(read_message(&mut peer, true).await, 1);
    assert_eq!(read_message(&mut peer, true).await, 2);
}

impl TestChat {
    fn new() -> Self {
        Self::resuming(None)
    }

    fn resuming(resume: Option<&str>) -> Self {
        Self::planned(resume, Picks::default())
    }

    fn planned(resume: Option<&str>, picks: Picks) -> Self {
        let thread = EngineHandle::new_thread_id();
        Self::open(MemoryStore::default(), thread, resume, picks)
    }

    /// A session for `thread` kept in `store`, as after a restart.
    fn open(
        store: MemoryStore,
        thread: bc_core::ThreadId,
        resume: Option<&str>,
        picks: Picks,
    ) -> Self {
        Self::open_in(store, thread, resume, picks, |_| Workdir::Scratch(thread))
    }

    fn open_in(
        store: MemoryStore,
        thread: bc_core::ThreadId,
        resume: Option<&str>,
        picks: Picks,
        workdir: impl FnOnce(&std::path::Path) -> Workdir,
    ) -> Self {
        Self::open_with(PROFILES[0], store, thread, resume, picks, workdir)
    }

    fn open_with(
        profile: Profile,
        store: MemoryStore,
        thread: bc_core::ThreadId,
        resume: Option<&str>,
        picks: Picks,
        workdir: impl FnOnce(&std::path::Path) -> Workdir,
    ) -> Self {
        let profile = Profile {
            model_env: "BC_TEST_UNSET_MODEL",
            ..profile
        };
        let (client, peer) = tokio::io::duplex(8192);
        let launch = Arc::new(LocalPeer(Mutex::new(Some(client))));
        let files = tempfile::tempdir().unwrap();
        let copies = bc_platform::attachments::LocalAttachments::new(&files.path().join("data"));
        let engine = EngineHandle::new(
            Handle::current(),
            Arc::new(AcpDriver(launch)),
            Arc::new(store.clone()),
        )
        .with_attachments(Arc::new(copies))
        .with_files(Arc::new(bc_platform::files::LocalFiles))
        .with_checkpoints(Arc::new(bc_platform::git::LocalGit));
        let workdir = workdir(files.path());
        if let Workdir::Project(folder) = &workdir {
            drop(engine.trust(folder.clone()));
        }
        let (session, events) = engine.connect(
            thread,
            profile,
            SessionPlan {
                workdir,
                resume: resume.map(str::to_owned),
                picks,
            },
        );
        Self {
            profile,
            engine,
            store,
            thread,
            session,
            events,
            peer: BufReader::new(peer),
            files,
        }
    }

    async fn read(&mut self) -> Value {
        let read = read_message(&mut self.peer, self.profile.stdin_keepalive);
        timeout(Duration::from_secs(30), read).await.unwrap()
    }

    async fn send(&mut self, value: Value) {
        self.peer
            .get_mut()
            .write_all(format!("{value}\n").as_bytes())
            .await
            .unwrap();
    }

    async fn event(&mut self) -> Event {
        let event = timeout(Duration::from_secs(30), self.events.recv())
            .await
            .unwrap()
            .unwrap();
        assert!(self.session.apply(&event), "rejected event {event:?}");
        event
    }

    async fn stored(&self) -> Vec<StoredRun> {
        self.store.history(self.thread).await.unwrap()
    }

    async fn stored_run(&self, id: RunId) -> StoredRun {
        let runs = self.stored().await;
        runs.into_iter()
            .find(|run| run.id == id)
            .expect("stored run")
    }

    async fn start_session(&mut self, config: Value) {
        self.start_with(config, json!({})).await;
    }

    async fn start_with(&mut self, config: Value, capabilities: Value) {
        let init = self.read().await;
        assert_eq!(init["method"], "initialize");
        let caps = &init["params"]["clientCapabilities"];
        assert_eq!(caps["fs"]["readTextFile"], true);
        assert_eq!(caps["fs"]["writeTextFile"], true);
        assert_eq!(caps["terminal"], true);
        assert_eq!(caps["elicitation"], json!({"form": {}}));
        let reports = matches!(self.profile.id, "claude" | "codex");
        assert_eq!(caps.get("subagents"), reports.then_some(&json!({})));
        self.send(json!({"jsonrpc":"2.0","id":init["id"],"result":{"protocolVersion":1,"agentCapabilities":capabilities}})).await;
        let new = self.read().await;
        assert_eq!(new["method"], "session/new");
        assert_eq!(new["params"]["mcpServers"], json!([]));
        self.send(json!({"jsonrpc":"2.0","id":new["id"],"result":{"sessionId":"chat","configOptions":config}}))
            .await;
    }

    async fn initialize(&mut self) {
        self.start_session(json!([])).await;
        assert!(matches!(
            self.event().await,
            Event::Ready(ready) if ready.model().is_none() && !ready.resumed
        ));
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
        matches!(chat.event().await, Event::Ready(ready) if ready.model() == Some("kilo/kilo-auto/free"))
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
    assert!(matches!(
        chat.event().await,
        Event::Finished(id, AgentOutcome::Cancelled) if id == first
    ));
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
    let stored = chat.stored().await;
    assert_eq!(
        stored.len(),
        2,
        "both prompts are kept, the first as cancelled"
    );
    assert_eq!(stored[0].prompt, "never sent");
    assert_eq!(
        stored[0].status,
        RunStatus::Finished(AgentOutcome::Cancelled)
    );
    assert_eq!(
        stored[1].status,
        RunStatus::Finished(AgentOutcome::Completed)
    );
}

#[tokio::test]
async fn nothing_reaches_the_agent_without_a_saved_prompt() {
    let mut chat = TestChat::new();
    chat.initialize().await;
    chat.store.fail_commits();
    chat.session.send("hello".into()).unwrap();
    let Event::Disconnected(reason) = chat.event().await else {
        panic!("expected disconnect");
    };
    assert!(reason.contains("Could not save"), "{reason}");
    let mut line = String::new();
    let read = timeout(Duration::from_millis(200), chat.peer.read_line(&mut line)).await;
    assert!(
        !matches!(read, Ok(Ok(n)) if n > 0),
        "agent received a prompt: {line}"
    );
}

async fn ask_permission(chat: &mut TestChat, rpc: u64, session: &str) {
    chat.send(
        json!({"jsonrpc":"2.0","id":rpc,"method":"session/request_permission","params":{
            "sessionId":session,"toolCall":{"toolCallId":"tool","title":"Run `cargo test`"},
            "options":[
                {"optionId":"allow","name":"Allow","kind":"allow_once"},
                {"optionId":"reject","name":"Reject","kind":"reject_once"}
            ]
        }}),
    )
    .await;
}

async fn requested(chat: &mut TestChat) -> PermissionRequest {
    match chat.event().await {
        Event::PermissionRequested(_, request) => request,
        other => panic!("expected permission request, got {other:?}"),
    }
}

/// Starts a turn and returns the JSON-RPC id of its `session/prompt`.
async fn start_turn(chat: &mut TestChat) -> Value {
    chat.initialize().await;
    chat.session.send("first".into()).unwrap();
    let message = chat.read().await;
    assert_eq!(message["method"], "session/prompt");
    assert!(matches!(chat.event().await, Event::Started(_)));
    message["id"].clone()
}

async fn finish_turn(chat: &mut TestChat, prompt: &Value, reason: &str, outcome: AgentOutcome) {
    chat.send(json!({"jsonrpc":"2.0","id":prompt,"result":{"stopReason":reason}}))
        .await;
    assert!(matches!(chat.event().await, Event::Finished(_, o) if o == outcome));
    assert!(!chat.session.busy());
}

#[tokio::test]
async fn chunks_from_other_sessions_are_ignored() {
    let mut chat = TestChat::new();
    let prompt = start_turn(&mut chat).await;
    for session in ["not-this-chat", "chat"] {
        chat.send(json!({"jsonrpc":"2.0","method":"session/update","params":{"sessionId":session,
            "update":{"sessionUpdate":"agent_message_chunk","content":{"type":"text","text":session}}
        }})).await;
    }
    assert!(matches!(chat.event().await,Event::Text(_, text) if text == "chat"));
    finish_turn(&mut chat, &prompt, "end_turn", AgentOutcome::Completed).await;
}

#[tokio::test]
async fn approved_permission_reaches_the_agent_once() {
    let mut chat = TestChat::new();
    let prompt = start_turn(&mut chat).await;
    ask_permission(&mut chat, 99, "chat").await;
    let request = requested(&mut chat).await;
    assert_eq!(request.title, "Run `cargo test`");
    assert_eq!(request.options.len(), 2);
    assert!(request.options[0].kind.allows() && !request.options[1].kind.allows());
    assert!(!request.answer("not-an-option"));
    assert!(request.clone().answer("allow"));
    assert!(!request.answer("reject"), "second answer must be ignored");
    let reply = chat.read().await;
    assert_eq!(reply["id"], 99);
    assert_eq!(
        reply["result"]["outcome"],
        json!({"outcome":"selected","optionId":"allow"})
    );
    assert!(matches!(
        chat.event().await,
        Event::PermissionResolved(_, id, Some(option)) if id == request.id && option == "allow"
    ));
    chat.send(json!({"jsonrpc":"2.0","method":"session/update","params":{"sessionId":"chat",
        "update":{"sessionUpdate":"agent_message_chunk","content":{"type":"text","text":"Tests pass."}}
    }})).await;
    assert!(matches!(chat.event().await, Event::Text(..)));
    finish_turn(&mut chat, &prompt, "end_turn", AgentOutcome::Completed).await;
    let run = chat.stored().await.remove(0);
    assert_eq!(run.prompt, "first");
    assert_eq!(run.answer, "Tests pass.");
    assert_eq!(run.permissions.len(), 1);
    assert_eq!(run.permissions[0].title, "Run `cargo test`");
    assert_eq!(run.permissions[0].choice, Some(("Allow".into(), true)));
}

#[tokio::test]
async fn rejected_permission_is_sent_as_selected_option() {
    let mut chat = TestChat::new();
    let prompt = start_turn(&mut chat).await;
    ask_permission(&mut chat, 7, "chat").await;
    assert!(requested(&mut chat).await.answer("reject"));
    assert_eq!(chat.read().await["result"]["outcome"]["optionId"], "reject");
    assert!(matches!(chat.event().await, Event::PermissionResolved(..)));
    finish_turn(&mut chat, &prompt, "end_turn", AgentOutcome::Completed).await;
}

#[tokio::test]
async fn permission_outside_the_turn_is_cancelled_without_asking() {
    let mut chat = TestChat::new();
    let prompt = start_turn(&mut chat).await;
    ask_permission(&mut chat, 5, "not-this-chat").await;
    let reply = chat.read().await;
    assert_eq!(reply["id"], 5);
    assert_eq!(reply["result"]["outcome"]["outcome"], "cancelled");
    assert!(
        chat.events.try_recv().is_err(),
        "the user must not be asked"
    );
    finish_turn(&mut chat, &prompt, "end_turn", AgentOutcome::Completed).await;
}

#[tokio::test]
async fn stop_cancels_a_pending_permission_and_waits_for_confirmation() {
    let mut chat = TestChat::new();
    let prompt = start_turn(&mut chat).await;
    ask_permission(&mut chat, 99, "chat").await;
    let request = requested(&mut chat).await;
    chat.session.stop();
    chat.session.stop();
    // `session/cancel` and the cancelled permission answer may arrive in any order.
    let (mut cancel, mut reply) = (None, None);
    for _ in 0..2 {
        let message = chat.read().await;
        if message["method"] == "session/cancel" {
            cancel = Some(message);
        } else {
            reply = Some(message);
        }
    }
    assert_eq!(cancel.unwrap()["params"]["sessionId"], "chat");
    let reply = reply.unwrap();
    assert_eq!(reply["id"], 99);
    assert_eq!(reply["result"]["outcome"]["outcome"], "cancelled");
    assert!(matches!(
        chat.event().await,
        Event::PermissionResolved(_, _, None)
    ));
    assert!(
        !request.answer("allow"),
        "a late click must not reach the agent"
    );
    assert!(chat.session.busy());
    ask_permission(&mut chat, 100, "chat").await;
    assert_eq!(
        chat.read().await["result"]["outcome"]["outcome"],
        "cancelled",
        "requests after stop are cancelled at once"
    );
    finish_turn(&mut chat, &prompt, "cancelled", AgentOutcome::Cancelled).await;
}

#[tokio::test(start_paused = true)]
async fn idle_watchdog_waits_for_the_user() {
    let mut chat = TestChat::new();
    let prompt = start_turn(&mut chat).await;
    ask_permission(&mut chat, 99, "chat").await;
    let request = requested(&mut chat).await;
    tokio::time::sleep(Duration::from_secs(600)).await;
    assert!(chat.events.try_recv().is_err(), "nothing may end the turn");
    assert!(request.answer("allow"));
    assert_eq!(chat.read().await["id"], 99);
    assert!(matches!(chat.event().await, Event::PermissionResolved(..)));
    finish_turn(&mut chat, &prompt, "end_turn", AgentOutcome::Completed).await;
}

/// The form the Claude adapter sends for one question.
fn one_question() -> Value {
    json!({"type":"object","properties":{
        "question_0":{"type":"string","title":"Cache","oneOf":[
            {"const":"Redis","title":"Redis","description":"A server of its own"},
            {"const":"Memory","title":"Memory"}]},
        "question_0_custom":{"type":"string","title":"Other","description":"Type your own answer"}
    }})
}

async fn elicit(chat: &mut TestChat, rpc: u64, session: &str, schema: Value) {
    chat.send(
        json!({"jsonrpc":"2.0","id":rpc,"method":"elicitation/create","params":{
            "mode":"form","sessionId":session,"toolCallId":"tool","message":"Which cache?",
            "requestedSchema":schema
        }}),
    )
    .await;
}

async fn question(chat: &mut TestChat) -> AgentQuestion {
    match chat.event().await {
        Event::QuestionAsked(_, question) => question,
        other => panic!("expected a question, got {other:?}"),
    }
}

fn answers<const N: usize>(list: [(&str, Answer); N]) -> Reply {
    Reply::Answers(list.map(|(id, a)| (id.to_owned(), a)).into())
}

#[tokio::test]
async fn an_answer_reaches_the_agent_and_the_history() {
    let mut chat = TestChat::new();
    let prompt = start_turn(&mut chat).await;
    elicit(&mut chat, 99, "chat", one_question()).await;
    let asked = question(&mut chat).await;
    assert_eq!(asked.message, "Which cache?");
    assert_eq!(
        asked.fields.len(),
        1,
        "the custom answer belongs to the choice"
    );
    assert_eq!(asked.fields[0].own.as_deref(), Some("question_0_custom"));
    let text = |text: &str| Answer::Text(text.into());
    assert!(!asked.answer(answers([("question_0", text("Disk"))])));
    assert!(asked.answer(answers([
        ("question_0", text("Redis")),
        ("question_0_custom", text("version 8")),
    ])));
    let reply = chat.read().await;
    assert_eq!(reply["id"], 99);
    assert_eq!(
        reply["result"],
        json!({"action":"accept","content":{"question_0":"Redis","question_0_custom":"version 8"}})
    );
    assert!(matches!(
        chat.event().await,
        Event::QuestionResolved(_, id, Some(Reply::Answers(_))) if id == asked.id
    ));
    finish_turn(&mut chat, &prompt, "end_turn", AgentOutcome::Completed).await;
    let stored = &chat.stored().await[0].permissions[0];
    assert!(stored.question);
    assert_eq!(stored.title, "Which cache?");
    assert_eq!(
        stored.choice,
        Some(("Cache: Redis, version 8".into(), true))
    );
}

#[tokio::test]
async fn every_kind_of_field_is_answered_in_the_order_of_the_required_ones() {
    let mut chat = TestChat::new();
    let prompt = start_turn(&mut chat).await;
    // As the Codex adapter sends it: the user's own words need the last option.
    let schema = json!({"type":"object","required":["z_store","a_port"],"properties":{
        "a_port":{"type":"integer","minimum":1,"maximum":65535,"default":8080},
        "b_parts":{"type":"array","items":{"type":"string","enum":["api","web"]},"maxItems":2},
        "c_ratio":{"type":"number"},
        "d_tests":{"type":"boolean","title":"Tests"},
        "e_later":{"type":"something new"},
        "z_store":{"type":"string","title":"Where to keep it?","oneOf":[
            {"const":"disk","title":"Disk"},
            {"const":"None of the above","title":"None of the above"}]},
        "z_store_note":{"type":"string","title":"Additional answer or note"}
    }});
    elicit(&mut chat, 99, "chat", schema).await;
    let asked = question(&mut chat).await;
    let ids: Vec<&str> = asked.fields.iter().map(|f| f.id.as_str()).collect();
    assert_eq!(ids, ["z_store", "a_port", "b_parts", "c_ratio", "d_tests"]);
    assert!(asked.answer(answers([
        ("z_store_note", Answer::Text("in memory".into())),
        ("a_port", Answer::Whole(80)),
        ("b_parts", Answer::Many(vec!["api".into(), "web".into()])),
        ("c_ratio", Answer::Number(0.5)),
        ("d_tests", Answer::Flag(false)),
    ])));
    assert_eq!(
        chat.read().await["result"]["content"],
        json!({"z_store":"None of the above","z_store_note":"in memory","a_port":80,
            "b_parts":["api","web"],"c_ratio":0.5,"d_tests":false})
    );
    assert!(matches!(chat.event().await, Event::QuestionResolved(..)));
    finish_turn(&mut chat, &prompt, "end_turn", AgentOutcome::Completed).await;
}

#[tokio::test]
async fn a_skipped_question_is_declined_and_the_turn_goes_on() {
    let mut chat = TestChat::new();
    let prompt = start_turn(&mut chat).await;
    elicit(&mut chat, 7, "chat", one_question()).await;
    assert!(question(&mut chat).await.answer(Reply::Skipped));
    assert_eq!(chat.read().await["result"], json!({"action":"decline"}));
    assert!(matches!(
        chat.event().await,
        Event::QuestionResolved(_, _, Some(Reply::Skipped))
    ));
    finish_turn(&mut chat, &prompt, "end_turn", AgentOutcome::Completed).await;
    let stored = &chat.stored().await[0].permissions[0];
    assert_eq!(stored.choice, Some((String::new(), false)));
}

#[tokio::test]
async fn stop_cancels_an_open_question() {
    let mut chat = TestChat::new();
    let prompt = start_turn(&mut chat).await;
    elicit(&mut chat, 99, "chat", one_question()).await;
    let asked = question(&mut chat).await;
    chat.session.stop();
    let messages = [chat.read().await, chat.read().await];
    assert!(messages.iter().any(|m| m["method"] == "session/cancel"));
    let reply = messages.iter().find(|m| m["id"] == 99).unwrap();
    assert_eq!(reply["result"], json!({"action":"cancel"}));
    assert!(matches!(
        chat.event().await,
        Event::QuestionResolved(_, _, None)
    ));
    assert!(!asked.answer(Reply::Skipped), "a late click reaches nobody");
    elicit(&mut chat, 100, "chat", one_question()).await;
    assert_eq!(chat.read().await["result"]["action"], "cancel");
    finish_turn(&mut chat, &prompt, "cancelled", AgentOutcome::Cancelled).await;
    assert_eq!(chat.stored().await[0].permissions[0].choice, None);
}

#[tokio::test]
async fn the_agent_can_withdraw_what_it_asked() {
    let mut chat = TestChat::new();
    let prompt = start_turn(&mut chat).await;
    let withdraw =
        |id: u64| json!({"jsonrpc":"2.0","method":"$/cancel_request","params":{"requestId":id}});
    elicit(&mut chat, 99, "chat", one_question()).await;
    question(&mut chat).await;
    chat.send(withdraw(99)).await;
    assert_eq!(chat.read().await["result"]["action"], "cancel");
    assert!(matches!(
        chat.event().await,
        Event::QuestionResolved(_, _, None)
    ));
    ask_permission(&mut chat, 100, "chat").await;
    requested(&mut chat).await;
    chat.send(withdraw(100)).await;
    let reply = chat.read().await;
    assert_eq!(reply["result"]["outcome"]["outcome"], "cancelled");
    assert!(matches!(
        chat.event().await,
        Event::PermissionResolved(_, _, None)
    ));
    finish_turn(&mut chat, &prompt, "end_turn", AgentOutcome::Completed).await;
}

#[tokio::test]
async fn a_question_for_a_secret_shows_no_field_and_takes_no_answer() {
    let mut chat = TestChat::new();
    let prompt = start_turn(&mut chat).await;
    let forms = [
        json!({"db":{"type":"string","title":"Password?","_meta":{"codex":{"isSecret":true}}}}),
        json!({"user":{"type":"string"},"api_key":{"type":"string"}}),
    ];
    for properties in forms {
        let schema = json!({"type":"object","properties":properties});
        elicit(&mut chat, 5, "chat", schema).await;
        let asked = question(&mut chat).await;
        assert!(asked.secret && asked.fields.is_empty());
        assert!(!asked.answer(answers([("db", Answer::Text("x".into()))])));
        assert!(asked.answer(Reply::Skipped));
        assert_eq!(chat.read().await["result"], json!({"action":"decline"}));
        assert!(matches!(chat.event().await, Event::QuestionResolved(..)));
    }
    finish_turn(&mut chat, &prompt, "end_turn", AgentOutcome::Completed).await;
}

#[tokio::test]
async fn questions_the_client_cannot_show_never_reach_the_user() {
    let mut chat = TestChat::new();
    let prompt = start_turn(&mut chat).await;
    elicit(&mut chat, 1, "not-this-chat", one_question()).await;
    assert_eq!(chat.read().await["result"]["action"], "cancel");
    chat.send(
        json!({"jsonrpc":"2.0","id":2,"method":"elicitation/create","params":{
            "mode":"url","sessionId":"chat","message":"Sign in","elicitationId":"e",
            "url":"https://example.com"
        }}),
    )
    .await;
    assert_eq!(chat.read().await["result"]["action"], "cancel");
    let unknown = json!({"type":"object","required":["a"],"properties":{"a":{"type":"later"}}});
    elicit(&mut chat, 3, "chat", unknown).await;
    assert_eq!(chat.read().await["error"]["code"], -32602);
    assert!(chat.events.try_recv().is_err());
    finish_turn(&mut chat, &prompt, "end_turn", AgentOutcome::Completed).await;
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
    let run = chat.session.current().unwrap();
    assert_eq!(run.status, RunStatus::Interrupted);
    assert_eq!(chat.stored_run(run.id).await.status, RunStatus::Interrupted);
    assert!(chat.session.send("retry".into()).is_err());
}

async fn init_with(chat: &mut TestChat, load_session: bool) {
    let init = chat.read().await;
    assert_eq!(init["method"], "initialize");
    chat.send(
        json!({"jsonrpc":"2.0","id":init["id"],"result":{"protocolVersion":1,
        "agentCapabilities":{"loadSession":load_session}}}),
    )
    .await;
}

async fn ready(chat: &mut TestChat) -> Ready {
    match chat.event().await {
        Event::Ready(ready) => ready,
        other => panic!("expected ready, got {other:?}"),
    }
}

#[tokio::test]
async fn a_saved_session_is_loaded_and_its_replay_ignored() {
    let mut chat = TestChat::resuming(Some("saved-1"));
    chat.session.send("continue".into()).unwrap();
    init_with(&mut chat, true).await;
    let load = chat.read().await;
    assert_eq!(load["method"], "session/load");
    assert_eq!(load["params"]["sessionId"], "saved-1");
    // History replay before the response must not reach the new turn.
    chat.send(json!({"jsonrpc":"2.0","method":"session/update","params":{"sessionId":"saved-1",
        "update":{"sessionUpdate":"agent_message_chunk","content":{"type":"text","text":"old answer"}}
    }})).await;
    chat.send(json!({"jsonrpc":"2.0","id":load["id"],"result":{}}))
        .await;
    let ready = ready(&mut chat).await;
    assert!(ready.resumed);
    assert_eq!(ready.session, "saved-1");
    let prompt = chat.read().await;
    assert_eq!(prompt["method"], "session/prompt");
    assert_eq!(prompt["params"]["sessionId"], "saved-1");
    assert!(matches!(chat.event().await, Event::Started(_)));
    finish_turn(
        &mut chat,
        &prompt["id"],
        "end_turn",
        AgentOutcome::Completed,
    )
    .await;
    assert_eq!(
        chat.stored().await[0].answer,
        "",
        "replayed text was stored"
    );
    let threads = chat.store.threads().await.unwrap();
    assert_eq!(threads[0].agent_session.as_deref(), Some("saved-1"));
}

#[tokio::test]
async fn without_load_support_a_new_session_is_opened_and_remembered() {
    let mut chat = TestChat::resuming(Some("saved-1"));
    chat.session.send("hello".into()).unwrap();
    init_with(&mut chat, false).await;
    let new = chat.read().await;
    assert_eq!(new["method"], "session/new");
    chat.send(json!({"jsonrpc":"2.0","id":new["id"],"result":{"sessionId":"fresh-2"}}))
        .await;
    let ready = ready(&mut chat).await;
    assert!(!ready.resumed);
    assert_eq!(ready.session, "fresh-2");
    let prompt = chat.read().await;
    assert!(matches!(chat.event().await, Event::Started(_)));
    finish_turn(
        &mut chat,
        &prompt["id"],
        "end_turn",
        AgentOutcome::Completed,
    )
    .await;
    let threads = chat.store.threads().await.unwrap();
    assert_eq!(threads[0].agent_session.as_deref(), Some("fresh-2"));
}

#[tokio::test]
async fn a_failed_load_falls_back_to_a_new_session() {
    let mut chat = TestChat::resuming(Some("gone"));
    init_with(&mut chat, true).await;
    let load = chat.read().await;
    assert_eq!(load["method"], "session/load");
    chat.send(json!({"jsonrpc":"2.0","id":load["id"],"error":{"code":-32002,"message":"Session not found"}}))
        .await;
    let new = chat.read().await;
    assert_eq!(new["method"], "session/new");
    chat.send(json!({"jsonrpc":"2.0","id":new["id"],"result":{"sessionId":"fresh"}}))
        .await;
    assert!(!ready(&mut chat).await.resumed);
}

fn mode(id: &str) -> Picks {
    Picks {
        mode: Some(id.into()),
        ..Picks::default()
    }
}

fn mode_config(current: &str) -> Value {
    json!([{
        "id":"mode", "category":"mode", "name":"Mode", "type":"select",
        "currentValue":current,
        "options":[
            {"value":"default","name":"Manual","description":"Always ask before making changes"},
            {"value":"acceptEdits","name":"Accept edits"},
            {"value":"auto","name":"Auto"}
        ]
    }])
}

#[tokio::test]
async fn the_threads_mode_is_applied_before_the_first_prompt() {
    let mut chat = TestChat::planned(None, mode("default"));
    chat.session.send("hello".into()).unwrap();
    chat.start_session(mode_config("auto")).await;
    let set = chat.read().await;
    assert_eq!(set["method"], "session/set_config_option");
    assert_eq!(set["params"]["configId"], "mode");
    assert_eq!(set["params"]["value"], "default");
    chat.send(
        json!({"jsonrpc":"2.0","id":set["id"],"result":{"configOptions":mode_config("default")}}),
    )
    .await;
    let ready = ready(&mut chat).await;
    let modes = ready.options.mode.expect("modes");
    assert_eq!(modes.current, "default");
    assert_eq!(modes.choices.len(), 3);
    assert_eq!(
        modes.get("default").unwrap().description.as_deref(),
        Some("Always ask before making changes")
    );
    assert_eq!(chat.read().await["method"], "session/prompt");
    let threads = chat.store.threads().await.unwrap();
    assert_eq!(threads[0].picks.mode.as_deref(), Some("default"));
}

#[tokio::test]
async fn a_mode_the_agent_no_longer_offers_is_not_requested() {
    let mut chat = TestChat::planned(None, mode("gone"));
    chat.session.send("hello".into()).unwrap();
    chat.start_session(mode_config("auto")).await;
    assert_eq!(ready(&mut chat).await.options.mode.unwrap().current, "auto");
    assert_eq!(chat.read().await["method"], "session/prompt");
}

#[tokio::test]
async fn a_refused_initial_mode_closes_the_session_before_the_prompt() {
    let mut chat = TestChat::planned(None, mode("default"));
    chat.session.send("hello".into()).unwrap();
    chat.start_session(mode_config("auto")).await;
    let set = chat.read().await;
    chat.send(json!({"jsonrpc":"2.0","id":set["id"],"error":{"code":-32603,"message":"nope"}}))
        .await;
    assert!(matches!(chat.event().await, Event::Disconnected(reason) if reason.contains("mode")));
    let run = chat.stored().await.remove(0);
    assert_eq!(run.status, RunStatus::Interrupted);
}

#[tokio::test]
async fn modes_switch_between_turns_and_are_remembered() {
    let mut chat = TestChat::new();
    chat.start_session(mode_config("auto")).await;
    assert!(ready(&mut chat).await.options.mode.is_some());
    chat.session.send("first".into()).unwrap();
    let prompt = chat.read().await;
    assert!(matches!(chat.event().await, Event::Started(_)));
    assert!(
        chat.session.set(Setting::Mode, "default".into()).is_err(),
        "not during a turn"
    );
    finish_turn(
        &mut chat,
        &prompt["id"],
        "end_turn",
        AgentOutcome::Completed,
    )
    .await;

    chat.session
        .set(Setting::Mode, "acceptEdits".into())
        .unwrap();
    assert!(chat.session.send("too early".into()).is_err());
    let set = chat.read().await;
    assert_eq!(set["method"], "session/set_config_option");
    assert_eq!(set["params"]["value"], "acceptEdits");
    chat.send(json!({"jsonrpc":"2.0","id":set["id"],"result":{"configOptions":mode_config("acceptEdits")}}))
        .await;
    assert!(
        matches!(chat.event().await, Event::Options(o) if o.mode.as_ref().unwrap().current == "acceptEdits")
    );
    assert!(!chat.session.switching());
    let threads = chat.store.threads().await.unwrap();
    assert_eq!(threads[0].picks.mode.as_deref(), Some("acceptEdits"));

    chat.session.set(Setting::Mode, "default".into()).unwrap();
    let set = chat.read().await;
    chat.send(json!({"jsonrpc":"2.0","id":set["id"],"error":{"code":-32603,"message":"nope"}}))
        .await;
    assert!(matches!(
        chat.event().await,
        Event::ChangeFailed(Setting::Mode, _)
    ));
    assert!(chat.session.send("still works".into()).is_ok());
    assert_eq!(chat.read().await["method"], "session/prompt");
}

#[tokio::test]
async fn legacy_modes_are_used_without_a_mode_option() {
    let mut chat = TestChat::new();
    let init = chat.read().await;
    chat.send(json!({"jsonrpc":"2.0","id":init["id"],"result":{"protocolVersion":1,"agentCapabilities":{}}}))
        .await;
    let new = chat.read().await;
    chat.send(json!({"jsonrpc":"2.0","id":new["id"],"result":{"sessionId":"chat","modes":{
        "currentModeId":"agent",
        "availableModes":[{"id":"read-only","name":"Read-only"},{"id":"agent","name":"Auto review"}]
    }}}))
    .await;
    assert_eq!(
        ready(&mut chat).await.options.mode.unwrap().current,
        "agent"
    );
    chat.session.set(Setting::Mode, "read-only".into()).unwrap();
    let set = chat.read().await;
    assert_eq!(set["method"], "session/set_mode");
    assert_eq!(set["params"]["modeId"], "read-only");
    chat.send(json!({"jsonrpc":"2.0","id":set["id"],"result":{}}))
        .await;
    assert!(
        matches!(chat.event().await, Event::Options(o) if o.mode.as_ref().unwrap().current == "read-only")
    );
    chat.send(offer(mode_config("auto"))).await;
    assert!(
        matches!(chat.event().await, Event::Offered(o) if o.current().mode.as_deref() == Some("auto"))
    );
    chat.send(offer(model_config("fast", "low"))).await;
    assert!(
        matches!(chat.event().await, Event::Offered(o) if o.current().mode.as_deref() == Some("read-only"))
    );
}

#[tokio::test]
async fn the_agent_switching_modes_itself_is_reported() {
    let mut chat = TestChat::new();
    chat.start_session(mode_config("auto")).await;
    ready(&mut chat).await;
    for session in ["not-this-chat", "chat"] {
        chat.send(
            json!({"jsonrpc":"2.0","method":"session/update","params":{"sessionId":session,
                "update":{"sessionUpdate":"current_mode_update","currentModeId":session}
            }}),
        )
        .await;
    }
    assert!(matches!(chat.event().await, Event::Changed(Setting::Mode, mode) if mode == "chat"));
}

/// A model list and the effort levels the current model offers.
fn model_config(model: &str, effort: &str) -> Value {
    let models = json!({"id":"model", "category":"model", "name":"Model", "type":"select",
        "currentValue":model,
        "options":[{"group":"anthropic","name":"Anthropic","options":[
            {"value":"fast","name":"Fast"},{"value":"deep","name":"Deep"},
            {"value":"plain","name":"Plain"}]}]});
    let levels: &[&str] = match model {
        // Like Kilo: a model without effort levels has no effort option.
        "plain" => return json!([models]),
        "fast" => &["low", "high"],
        _ => &["low", "medium", "high", "max"],
    };
    json!([
        models,
        {"id":"effort", "category":"thought_level", "name":"Effort", "type":"select",
         "currentValue":effort,
         "options":levels.iter().map(|l| json!({"value":l,"name":l})).collect::<Vec<_>>()}
    ])
}

#[tokio::test]
async fn setting_notifications_do_not_acknowledge_a_pending_model_request() {
    let mut chat = TestChat::new();
    chat.start_session(model_config("fast", "low")).await;
    ready(&mut chat).await;
    chat.session.set(Setting::Model, "deep".into()).unwrap();
    let set = chat.read().await;
    // Agents can announce an updated list of settings before replying to the request.
    chat.send(json!({"jsonrpc":"2.0","method":"session/update","params":{"sessionId":"chat",
        "update":{"sessionUpdate":"config_option_update","configOptions":model_config("fast", "high")}
    }})).await;
    assert!(
        matches!(chat.event().await, Event::Offered(o) if o.current().effort.as_deref() == Some("high"))
    );
    assert!(chat.session.switching());
    assert!(chat.session.set(Setting::Model, "fast".into()).is_err());
    chat.send(json!({"jsonrpc":"2.0","id":set["id"],"result":{"configOptions":model_config("deep", "high")}}))
        .await;
    assert!(matches!(chat.event().await, Event::Options(o) if o.model() == Some("deep")));
    assert!(!chat.session.switching());
}

/// The models of `model_config` and one the agent added later.
fn extended_config(model: &str) -> Value {
    let mut config = model_config(model, "low");
    config[0]["options"][0]["options"]
        .as_array_mut()
        .unwrap()
        .push(json!({"value":"new","name":"New"}));
    config
}

fn offer(config: Value) -> Value {
    update(json!({"sessionUpdate":"config_option_update","configOptions":config}))
}

fn offers_new_model(event: Event) -> bool {
    matches!(event, Event::Offered(o) if o.model.as_ref().is_some_and(|m| m.get("new").is_some()))
}

#[tokio::test]
async fn a_model_list_the_agent_sends_later_is_offered_and_usable() {
    let mut chat = TestChat::new();
    chat.start_session(model_config("fast", "low")).await;
    ready(&mut chat).await;
    // An unchanged or unreadable list says nothing.
    chat.send(offer(model_config("fast", "low"))).await;
    chat.send(offer(json!([]))).await;
    chat.send(offer(extended_config("fast"))).await;
    assert!(offers_new_model(chat.event().await));
    assert!(!chat.session.switching());
    let catalog = &chat.store.model_catalogs().await.unwrap()[0];
    assert!(catalog.models.iter().any(|model| model.id == "new"));

    // A snapshot can drop the model control without erasing the saved catalog.
    let effort_only = json!([model_config("fast", "low")[1]]);
    chat.send(offer(effort_only)).await;
    assert!(matches!(chat.event().await, Event::Offered(o) if o.model.is_none()));
    assert_eq!(&chat.store.model_catalogs().await.unwrap()[0], catalog);

    chat.send(offer(extended_config("fast"))).await;
    assert!(offers_new_model(chat.event().await));
    chat.session.set(Setting::Model, "new".into()).unwrap();
    let set = chat.read().await;
    assert_eq!(set["params"]["value"], "new");
    chat.send(
        json!({"jsonrpc":"2.0","id":set["id"],"result":{"configOptions":extended_config("new")}}),
    )
    .await;
    assert!(matches!(chat.event().await, Event::Options(o) if o.model() == Some("new")));
}

#[tokio::test]
async fn a_new_list_keeps_the_users_change_pending_and_events_stay_in_order() {
    let mut chat = TestChat::new();
    chat.start_session(model_config("fast", "low")).await;
    ready(&mut chat).await;
    chat.session.set(Setting::Model, "deep".into()).unwrap();
    let set = chat.read().await;
    // Even an announcement of the requested value is not the command's reply.
    chat.send(offer(extended_config("deep"))).await;
    let update = chat.event().await;
    assert!(matches!(&update, Event::Offered(o) if o.model() == Some("deep")));
    assert!(offers_new_model(update));
    assert!(chat.session.switching());
    // The reply and a newer list in one write: the list must come last.
    let reply = json!({"jsonrpc":"2.0","id":set["id"],"result":{"configOptions":model_config("deep", "low")}});
    let after = offer(extended_config("deep"));
    chat.peer
        .get_mut()
        .write_all(format!("{reply}\n{after}\n").as_bytes())
        .await
        .unwrap();
    assert!(matches!(chat.event().await, Event::Options(o) if o.model() == Some("deep")));
    assert!(!chat.session.switching());
    assert!(offers_new_model(chat.event().await));
    let catalog = &chat.store.model_catalogs().await.unwrap()[0];
    assert!(catalog.models.iter().any(|model| model.id == "new"));
}

#[tokio::test]
async fn a_list_sent_while_the_session_opens_is_part_of_ready() {
    let picks = Picks {
        model: Some("deep".into()),
        ..Picks::default()
    };
    let mut chat = TestChat::planned(None, picks);
    chat.start_session(model_config("fast", "low")).await;
    let set = chat.read().await;
    // Before Ready: not an event of its own, `ready` would reject it.
    chat.send(offer(extended_config("fast"))).await;
    chat.send(json!({"jsonrpc":"2.0","id":set["id"],"result":{"configOptions":model_config("deep", "low")}}))
        .await;
    chat.send(offer(extended_config("deep"))).await;
    // Ready may already be on its way when the update arrives.
    let ready = ready(&mut chat).await;
    if ready.options.model.unwrap().get("new").is_none() {
        assert!(offers_new_model(chat.event().await));
    }
}

#[tokio::test(start_paused = true)]
async fn silent_model_request_times_out_and_can_be_retried() {
    let mut chat = TestChat::new();
    chat.start_session(model_config("fast", "low")).await;
    ready(&mut chat).await;
    chat.session.set(Setting::Model, "deep".into()).unwrap();
    let unanswered = chat.read().await;
    tokio::time::sleep(Duration::from_secs(11)).await;
    assert!(matches!(
        chat.event().await,
        Event::ChangeFailed(Setting::Model, _)
    ));
    assert!(!chat.session.switching());
    let cancelled = chat.read().await;
    assert_eq!(cancelled["method"], "$/cancel_request");
    assert_eq!(cancelled["params"]["requestId"], unanswered["id"]);
    chat.session.set(Setting::Model, "plain".into()).unwrap();
    let retry = chat.read().await;
    assert_eq!(retry["method"], "session/set_config_option");
    chat.send(json!({"jsonrpc":"2.0","id":retry["id"],"result":{"configOptions":model_config("plain", "")}}))
        .await;
    assert!(matches!(chat.event().await, Event::Options(o) if o.model() == Some("plain")));
}

#[tokio::test]
async fn effort_disappears_and_returns_with_the_model() {
    let mut chat = TestChat::new();
    chat.start_session(model_config("plain", "")).await;
    assert!(ready(&mut chat).await.options.effort.is_none());
    chat.session.set(Setting::Model, "fast".into()).unwrap();
    let set = chat.read().await;
    chat.send(json!({"jsonrpc":"2.0","id":set["id"],"result":{"configOptions":model_config("fast", "low")}}))
        .await;
    assert!(matches!(chat.event().await, Event::Options(o) if o.effort.is_some()));
    chat.session.set(Setting::Effort, "high".into()).unwrap();
    let set = chat.read().await;
    assert_eq!(set["params"]["configId"], "effort");
    chat.send(json!({"jsonrpc":"2.0","id":set["id"],"result":{"configOptions":model_config("fast", "high")}}))
        .await;
    assert!(matches!(chat.event().await, Event::Options(_)));
    chat.session.set(Setting::Model, "plain".into()).unwrap();
    let set = chat.read().await;
    chat.send(json!({"jsonrpc":"2.0","id":set["id"],"result":{"configOptions":model_config("plain", "")}}))
        .await;
    assert!(matches!(chat.event().await, Event::Options(o) if o.effort.is_none()));
    chat.session.set(Setting::Effort, "high".into()).unwrap();
    assert!(matches!(
        chat.event().await,
        Event::ChangeFailed(Setting::Effort, _)
    ));
}

#[tokio::test]
async fn a_new_model_brings_its_effort_levels_and_both_are_remembered() {
    let mut chat = TestChat::new();
    chat.start_session(model_config("fast", "low")).await;
    let ready = ready(&mut chat).await;
    assert_eq!(ready.model(), Some("fast"));
    let models = ready.options.model.unwrap();
    assert_eq!(
        models.get("deep").unwrap().group.as_deref(),
        Some("Anthropic")
    );
    assert_eq!(ready.options.effort.unwrap().choices.len(), 2);

    chat.session.set(Setting::Model, "deep".into()).unwrap();
    let set = chat.read().await;
    assert_eq!(set["params"]["configId"], "model");
    assert_eq!(set["params"]["value"], "deep");
    chat.send(json!({"jsonrpc":"2.0","id":set["id"],"result":{"configOptions":model_config("deep", "medium")}}))
        .await;
    let Event::Options(options) = chat.event().await else {
        panic!("expected the new options");
    };
    assert_eq!(options.model(), Some("deep"));
    let effort = options.effort.unwrap();
    assert_eq!(
        (effort.current.as_str(), effort.choices.len()),
        ("medium", 4)
    );

    chat.session.set(Setting::Effort, "max".into()).unwrap();
    let set = chat.read().await;
    assert_eq!(set["params"]["configId"], "effort");
    chat.send(json!({"jsonrpc":"2.0","id":set["id"],"result":{"configOptions":model_config("deep", "max")}}))
        .await;
    assert!(
        matches!(chat.event().await, Event::Options(o) if o.effort.as_ref().unwrap().current == "max")
    );
    // The thread is saved with its first message, with the settings in effect.
    chat.session.send("hello".into()).unwrap();
    assert_eq!(chat.read().await["method"], "session/prompt");
    let threads = chat.store.threads().await.unwrap();
    assert_eq!(threads[0].picks.model.as_deref(), Some("deep"));
    assert_eq!(threads[0].picks.effort.as_deref(), Some("max"));
}

#[tokio::test]
async fn a_threads_model_is_applied_before_its_effort() {
    let picks = Picks {
        model: Some("deep".into()),
        effort: Some("max".into()),
        mode: None,
    };
    let mut chat = TestChat::planned(None, picks);
    chat.session.send("hello".into()).unwrap();
    chat.start_session(model_config("fast", "low")).await;
    let set = chat.read().await;
    assert_eq!(set["params"]["configId"], "model");
    chat.send(json!({"jsonrpc":"2.0","id":set["id"],"result":{"configOptions":model_config("deep", "medium")}}))
        .await;
    // "max" exists only for the new model.
    let set = chat.read().await;
    assert_eq!(set["params"]["configId"], "effort");
    assert_eq!(set["params"]["value"], "max");
    chat.send(json!({"jsonrpc":"2.0","id":set["id"],"result":{"configOptions":model_config("deep", "max")}}))
        .await;
    let ready = ready(&mut chat).await;
    assert_eq!(
        ready.options.current(),
        Picks {
            model: Some("deep".into()),
            effort: Some("max".into()),
            mode: None,
        }
    );
    assert_eq!(chat.read().await["method"], "session/prompt");
}

#[tokio::test]
async fn an_effort_the_model_does_not_offer_is_skipped() {
    let picks = Picks {
        effort: Some("max".into()),
        ..Picks::default()
    };
    let mut chat = TestChat::planned(None, picks);
    chat.session.send("hello".into()).unwrap();
    chat.start_session(model_config("fast", "low")).await;
    assert_eq!(
        ready(&mut chat).await.options.effort.unwrap().current,
        "low"
    );
    assert_eq!(chat.read().await["method"], "session/prompt");
}

#[tokio::test]
async fn settings_cannot_change_before_the_session_is_ready() {
    let mut chat = TestChat::new();
    assert!(chat.session.set(Setting::Model, "deep".into()).is_err());
    chat.start_session(model_config("fast", "low")).await;
    ready(&mut chat).await;
    assert!(chat.session.set(Setting::Model, "nope".into()).is_ok());
    // An unknown value is refused without asking the agent.
    assert!(matches!(
        chat.event().await,
        Event::ChangeFailed(Setting::Model, _)
    ));
    assert!(chat.session.send("hello".into()).is_ok());
    assert_eq!(chat.read().await["method"], "session/prompt");
}

fn chunk(text: &str) -> Value {
    json!({"jsonrpc":"2.0","method":"session/update","params":{"sessionId":"chat",
        "update":{"sessionUpdate":"agent_message_chunk","content":{"type":"text","text":text}}}})
}

/// Codex streams the limit message and then fails the prompt with code -32003.
#[tokio::test]
async fn a_limit_error_ends_the_turn_and_keeps_the_session() {
    let message = "You've hit your usage limit. Try again later.";
    for (streamed, expected) in [
        (Some(format!("{message}\n\n")), format!("{message}\n\n")),
        (Some("Part".to_owned()), format!("Part\n\n{message}")),
        (None, message.to_owned()),
    ] {
        let mut chat = TestChat::new();
        let prompt = start_turn(&mut chat).await;
        if let Some(streamed) = &streamed {
            chat.send(chunk(streamed)).await;
            assert!(matches!(chat.event().await, Event::Text(..)));
        }
        chat.send(json!({"jsonrpc":"2.0","id":prompt,
            "error":{"code":-32003,"message":message,"data":{"detail":"DO_NOT_DISPLAY"}}}))
            .await;
        if expected.len() > streamed.as_deref().map_or(0, str::len) {
            assert!(matches!(chat.event().await, Event::Text(..)));
        }
        assert!(matches!(
            chat.event().await,
            Event::Finished(_, AgentOutcome::Failed)
        ));
        let run = chat.stored().await.remove(0);
        assert_eq!(run.answer, expected);
        assert_eq!(run.status, RunStatus::Finished(AgentOutcome::Failed));

        chat.session.send("again".into()).unwrap();
        let next = chat.read().await;
        assert_eq!(next["method"], "session/prompt", "same connection");
    }
}

fn update(update: Value) -> Value {
    json!({"jsonrpc":"2.0","method":"session/update","params":{"sessionId":"chat","update":update}})
}

async fn text(chat: &mut TestChat) -> String {
    match chat.event().await {
        Event::Text(_, text) => text,
        other => panic!("expected text, got {other:?}"),
    }
}

async fn tool(chat: &mut TestChat) -> ToolCall {
    match chat.event().await {
        Event::Tool(_, call) => call,
        other => panic!("expected a tool call, got {other:?}"),
    }
}

fn thought(text: &str) -> Value {
    update(json!({"sessionUpdate":"agent_thought_chunk","content":{"type":"text","text":text}}))
}

async fn thinking(chat: &mut TestChat) -> (u32, String) {
    match chat.event().await {
        Event::Thought(_, block, text) => (block, text),
        other => panic!("expected reasoning, got {other:?}"),
    }
}

#[tokio::test]
async fn reasoning_keeps_its_place_between_text_and_tools() {
    let mut chat = TestChat::new();
    let prompt = start_turn(&mut chat).await;
    // A provider that hides its reasoning sends an empty one: no block.
    chat.send(thought("")).await;
    chat.send(thought("\n")).await;
    chat.send(thought("\nFind ")).await;
    chat.send(thought("the cause.")).await;
    assert_eq!(thinking(&mut chat).await, (0, "Find ".into()));
    assert_eq!(thinking(&mut chat).await, (0, "the cause.".into()));
    chat.send(chunk("Found.")).await;
    assert_eq!(text(&mut chat).await, "Found.");
    chat.send(thought("Now fix it.")).await;
    assert_eq!(thinking(&mut chat).await, (1, "Now fix it.".into()));
    chat.send(update(
        json!({"sessionUpdate":"tool_call","toolCallId":"w","title":"Write a.rs",
        "kind":"edit","status":"pending"}),
    ))
    .await;
    tool(&mut chat).await;
    // A finished tool is no new item: the reasoning after it is one block.
    chat.send(thought("Check ")).await;
    chat.send(update(
        json!({"sessionUpdate":"tool_call_update","toolCallId":"w","status":"completed"}),
    ))
    .await;
    chat.send(thought("it.")).await;
    assert_eq!(thinking(&mut chat).await, (2, "Check ".into()));
    tool(&mut chat).await;
    assert_eq!(thinking(&mut chat).await, (2, "it.".into()));
    chat.send(chunk("Done.")).await;
    assert_eq!(text(&mut chat).await, "\n\nDone.");
    finish_turn(&mut chat, &prompt, "end_turn", AgentOutcome::Completed).await;

    let run = chat.stored().await.remove(0);
    assert_eq!(run.answer, "Found.\n\nDone.");
    let at = "Found.".len();
    let stored: Vec<_> = run
        .thoughts
        .iter()
        .map(|t| (t.id, t.text.as_str(), t.place))
        .collect();
    assert_eq!(
        stored,
        [
            (0, "Find the cause.", Place { at: 0, order: 0 }),
            (1, "Now fix it.", Place { at, order: 1 }),
            (2, "Check it.", Place { at, order: 3 }),
        ]
    );
    assert_eq!(run.tools[0].place, Place { at, order: 2 });

    // The next turn counts its blocks from the start again.
    chat.session.send("again".into()).unwrap();
    let next = chat.read().await;
    assert!(matches!(chat.event().await, Event::Started(_)));
    chat.send(thought(&"ą".repeat(40_000))).await;
    let (block, long) = thinking(&mut chat).await;
    assert_eq!(block, 0);
    assert!(long.len() < 65 * 1024, "bounded: {}", long.len());
    chat.send(thought("too much")).await;
    finish_turn(&mut chat, &next["id"], "end_turn", AgentOutcome::Completed).await;
    let run = chat.stored().await.remove(1);
    assert_eq!((run.thoughts.len(), run.answer.as_str()), (1, ""));
    assert_eq!(run.thoughts[0].text, long);
}

#[tokio::test]
async fn tool_calls_split_the_answer_and_keep_their_place() {
    let mut chat = TestChat::new();
    let prompt = start_turn(&mut chat).await;
    chat.send(chunk("Tworzę pliki.")).await;
    assert_eq!(text(&mut chat).await, "Tworzę pliki.");
    chat.send(update(
        json!({"sessionUpdate":"tool_call","toolCallId":"w","title":"Write todo.js",
        "kind":"edit","status":"pending"}),
    ))
    .await;
    let call = tool(&mut chat).await;
    assert_eq!(
        (call.kind, call.status, call.content.len()),
        (ToolKind::Edit, ToolStatus::Pending, 0)
    );

    // The permission request adds the change the user is asked to approve.
    let file = std::env::temp_dir().join("todo.js");
    chat.send(
        json!({"jsonrpc":"2.0","id":7,"method":"session/request_permission","params":{
            "sessionId":"chat",
            "toolCall":{"toolCallId":"w","content":[
                {"type":"diff","path":file,"oldText":null,"newText":"let a = 1;\n"}]},
            "options":[{"optionId":"allow","name":"Allow","kind":"allow_once"}]
        }}),
    )
    .await;
    let proposed = ToolContent::Diff {
        path: "todo.js".into(),
        old: None,
        new: "let a = 1;\n".into(),
    };
    assert_eq!(tool(&mut chat).await.content, vec![proposed.clone()]);
    let request = requested(&mut chat).await;
    assert_eq!(request.title, "Write todo.js");
    assert_eq!(request.content, vec![proposed.clone()]);
    assert_eq!(request.arguments, None);
    assert!(request.answer("allow"));
    assert_eq!(chat.read().await["id"], 7);
    assert!(matches!(chat.event().await, Event::PermissionResolved(..)));

    // A result without a diff keeps the proposed change.
    chat.send(update(
        json!({"sessionUpdate":"tool_call_update","toolCallId":"w",
        "status":"completed",
        "content":[{"type":"content","content":{"type":"text","text":"```\nzapisano\n```"}}]}),
    ))
    .await;
    let done = tool(&mut chat).await;
    assert_eq!(done.status, ToolStatus::Done);
    assert_eq!(
        done.content,
        vec![proposed, ToolContent::Text("zapisano".into())]
    );

    chat.send(chunk("Aplikacja ")).await;
    chat.send(chunk("działa.")).await;
    assert_eq!(text(&mut chat).await, "\n\nAplikacja ");
    assert_eq!(text(&mut chat).await, "działa.");
    finish_turn(&mut chat, &prompt, "end_turn", AgentOutcome::Completed).await;

    let run = chat.stored().await.remove(0);
    assert_eq!(run.answer, "Tworzę pliki.\n\nAplikacja działa.");
    let at = "Tworzę pliki.".len();
    assert_eq!(run.tools.len(), 1);
    assert_eq!(run.tools[0].call, done);
    assert_eq!(run.tools[0].place, Place { at, order: 0 });
    assert_eq!(run.permissions[0].place, Place { at, order: 1 });
}

/// Also without subagents: a command can end after the turn that started it.
#[tokio::test]
async fn a_late_tool_result_belongs_to_the_turn_that_started_the_tool() {
    let mut chat = TestChat::new();
    let call = |id: &str, title: &str| {
        update(
            json!({"sessionUpdate":"tool_call","toolCallId":id,"title":title,
            "kind":"execute","status":"in_progress"}),
        )
    };
    let done = |id: &str| {
        update(json!({"sessionUpdate":"tool_call_update","toolCallId":id,"status":"completed"}))
    };
    let prompt = start_turn(&mut chat).await;
    let first = chat.session.current().unwrap().id;
    for (id, title) in [("late", "Build"), ("reused", "Old"), ("asked", "Deploy")] {
        chat.send(call(id, title)).await;
        tool(&mut chat).await;
    }
    finish_turn(&mut chat, &prompt, "end_turn", AgentOutcome::Completed).await;

    let second = chat.session.send("second".into()).unwrap();
    let prompt = chat.read().await["id"].clone();
    assert!(matches!(chat.event().await, Event::Started(_)));
    let of = async |chat: &mut TestChat| match chat.event().await {
        Event::Tool(run, call) => (run, call.title, call.status),
        other => panic!("expected a tool call, got {other:?}"),
    };
    chat.send(chunk("One ")).await;
    text(&mut chat).await;
    chat.send(done("late")).await;
    assert_eq!(
        of(&mut chat).await,
        (first, "Build".into(), ToolStatus::Done)
    );
    // It does not break the text of this turn.
    chat.send(chunk("two")).await;
    assert_eq!(text(&mut chat).await, "two");
    // The same id in a new call.
    chat.send(call("reused", "New")).await;
    assert_eq!(
        of(&mut chat).await,
        (second, "New".into(), ToolStatus::Running)
    );
    chat.send(done("reused")).await;
    assert_eq!(
        of(&mut chat).await,
        (second, "New".into(), ToolStatus::Done)
    );
    // What a request adds to the old call stays with it too.
    chat.send(
        json!({"jsonrpc":"2.0","id":7,"method":"session/request_permission","params":{
            "sessionId":"chat","toolCall":{"toolCallId":"asked","title":"Deploy now"},
            "options":[{"optionId":"allow","name":"Allow","kind":"allow_once"}]}}),
    )
    .await;
    assert_eq!(
        of(&mut chat).await,
        (first, "Deploy now".into(), ToolStatus::Running)
    );
    assert!(requested(&mut chat).await.answer("allow"));
    assert_eq!(chat.read().await["id"], 7);
    chat.event().await;
    finish_turn(&mut chat, &prompt, "end_turn", AgentOutcome::Completed).await;

    let stored = async |chat: &TestChat, run| {
        let tools = chat.stored_run(run).await.tools;
        let tools = tools.into_iter().map(|t| (t.call.title, t.call.status));
        tools.collect::<Vec<_>>()
    };
    assert_eq!(
        stored(&chat, first).await,
        [
            ("Build".into(), ToolStatus::Done),
            ("Old".into(), ToolStatus::Running),
            ("Deploy now".into(), ToolStatus::Running)
        ]
    );
    assert_eq!(
        stored(&chat, second).await,
        [("New".into(), ToolStatus::Done)]
    );
}

/// Kilo reports a written file with a patch beside the content and names the
/// tool by its path, outside a repository without the leading slash.
#[tokio::test]
async fn a_kilo_write_is_shown_as_a_diff() {
    let mut chat = TestChat::new();
    let prompt = start_turn(&mut chat).await;
    let file = std::env::temp_dir().join("kilo.txt");
    let file = file.to_str().unwrap();
    let patch = format!(
        "Index: {file}\n=====\n--- {file}\n+++ {file}\n@@ -0,0 +1,1 @@\n+alfa\n\\ No newline at end of file\n"
    );
    for (id, title) in [("a", file), ("b", file.trim_start_matches('/'))] {
        chat.send(update(
            json!({"sessionUpdate":"tool_call","toolCallId":id,"title":"write",
            "kind":"edit","status":"pending","rawInput":{}}),
        ))
        .await;
        assert_eq!(tool(&mut chat).await.title, "write");
        chat.send(update(
            json!({"sessionUpdate":"tool_call_update","toolCallId":id,
            "status":"completed","title":title,
            "content":[{"type":"content","content":{"type":"text","text":"Wrote file."}}],
            "rawOutput":{"output":"Wrote file.","metadata":{"diff":patch}}}),
        ))
        .await;
        let done = tool(&mut chat).await;
        assert_eq!(done.title, "kilo.txt");
        assert_eq!(
            done.content,
            vec![
                ToolContent::Diff {
                    path: "kilo.txt".into(),
                    old: None,
                    new: "alfa\n".into(),
                },
                ToolContent::Text("Wrote file.".into())
            ]
        );
    }
    finish_turn(&mut chat, &prompt, "end_turn", AgentOutcome::Completed).await;
}

#[tokio::test]
async fn a_tool_without_content_asks_with_its_arguments_and_does_not_store_them() {
    let mut chat = TestChat::new();
    let prompt = start_turn(&mut chat).await;
    chat.send(
        json!({"jsonrpc":"2.0","id":7,"method":"session/request_permission","params":{
            "sessionId":"chat",
            "toolCall":{"toolCallId":"m","title":"mcp__tracker__create_issue",
                "rawInput":{"body":"x".repeat(100_000),"title":"only-in-memory"}},
            "options":[{"optionId":"allow","name":"Allow","kind":"allow_once"}]
        }}),
    )
    .await;
    let request = requested(&mut chat).await;
    assert_eq!(request.content, vec![]);
    let arguments = request.arguments.clone().expect("arguments");
    assert!(
        arguments.contains(r#""title": "only-in-memory""#),
        "{arguments}"
    );
    assert!(arguments.contains("(shortened)") && arguments.len() < 4 * 1024 + 100);
    assert!(request.answer("allow"));
    assert_eq!(chat.read().await["id"], 7);
    assert!(matches!(chat.event().await, Event::PermissionResolved(..)));
    finish_turn(&mut chat, &prompt, "end_turn", AgentOutcome::Completed).await;

    let run = chat.stored().await.remove(0);
    assert_eq!(run.permissions.len(), 1);
    assert!(!format!("{run:?}").contains("only-in-memory"));
}

/// Codex streams command output in `_meta`, not in the content.
#[tokio::test]
async fn streamed_command_output_is_collected() {
    let mut chat = TestChat::new();
    let prompt = start_turn(&mut chat).await;
    chat.send(update(
        json!({"sessionUpdate":"tool_call","toolCallId":"c","title":"npm test",
        "kind":"execute","status":"in_progress",
        "content":[{"type":"terminal","terminalId":"c"}]}),
    ))
    .await;
    assert_eq!(tool(&mut chat).await.status, ToolStatus::Running);
    for data in ["ok 1\n", "ok 2\n"] {
        chat.send(update(
            json!({"sessionUpdate":"tool_call_update","toolCallId":"c",
            "_meta":{"terminal_output_delta":{"data":data,"terminal_id":"c"}}}),
        ))
        .await;
        tool(&mut chat).await;
    }
    finish_turn(&mut chat, &prompt, "end_turn", AgentOutcome::Completed).await;
    let run = chat.stored().await.remove(0);
    assert_eq!(
        run.tools[0].call.content,
        vec![ToolContent::Text("ok 1\nok 2\n".into())]
    );
}

#[tokio::test]
async fn two_messages_do_not_run_together() {
    let mut chat = TestChat::new();
    let prompt = start_turn(&mut chat).await;
    for (message, part) in [("1", "Pierwsza."), ("2", "Druga.")] {
        chat.send(update(
            json!({"sessionUpdate":"agent_message_chunk","messageId":message,
            "content":{"type":"text","text":part}}),
        ))
        .await;
    }
    assert_eq!(text(&mut chat).await, "Pierwsza.");
    assert_eq!(text(&mut chat).await, "\n\nDruga.");
    finish_turn(&mut chat, &prompt, "end_turn", AgentOutcome::Completed).await;
}

/// Time is paused: the runtime jumps to the next timer whenever it is idle.
#[tokio::test(start_paused = true)]
async fn a_silent_command_does_not_trip_the_idle_watchdog() {
    let mut chat = TestChat::new();
    let prompt = start_turn(&mut chat).await;
    chat.send(update(
        json!({"sessionUpdate":"tool_call","toolCallId":"b","title":"cargo build",
        "kind":"execute","status":"in_progress"}),
    ))
    .await;
    assert_eq!(tool(&mut chat).await.status, ToolStatus::Running);
    tokio::time::sleep(Duration::from_secs(600)).await;
    chat.send(update(
        json!({"sessionUpdate":"tool_call_update","toolCallId":"b","status":"completed"}),
    ))
    .await;
    assert_eq!(tool(&mut chat).await.status, ToolStatus::Done);
    finish_turn(&mut chat, &prompt, "end_turn", AgentOutcome::Completed).await;
}

#[tokio::test(start_paused = true)]
async fn a_tool_of_the_turn_before_does_not_keep_a_silent_one_alive() {
    let mut chat = TestChat::new();
    let prompt = start_turn(&mut chat).await;
    chat.send(update(
        json!({"sessionUpdate":"tool_call","toolCallId":"b","title":"cargo build",
        "kind":"execute","status":"in_progress"}),
    ))
    .await;
    tool(&mut chat).await;
    finish_turn(&mut chat, &prompt, "end_turn", AgentOutcome::Completed).await;
    chat.session.send("second".into()).unwrap();
    chat.prompted("second").await;
    tokio::time::sleep(Duration::from_secs(150)).await;
    assert!(matches!(chat.event().await, Event::Disconnected(_)));
}

#[tokio::test(start_paused = true)]
async fn a_silent_agent_is_still_disconnected() {
    let mut chat = TestChat::new();
    start_turn(&mut chat).await;
    // A finished tool does not keep the turn alive.
    chat.send(update(
        json!({"sessionUpdate":"tool_call","toolCallId":"r","title":"Read a.rs",
        "kind":"read","status":"completed"}),
    ))
    .await;
    tool(&mut chat).await;
    tokio::time::sleep(Duration::from_secs(150)).await;
    let Event::Disconnected(reason) = chat.event().await else {
        panic!("expected disconnect");
    };
    assert!(reason.contains("No activity"), "{reason}");
}

#[tokio::test]
async fn context_without_spend_and_per_turn_costs_and_tokens_are_distinct() {
    let mut chat = TestChat::new();
    chat.initialize().await;
    for (spend, expected) in [
        (Some(0.013), Some(13000)),
        (Some(0.021), Some(8000)),
        (Some(0.021), Some(0)),
        (None, None),
    ] {
        let run = chat.session.send("hello".into()).unwrap();
        let request = chat.read().await;
        // No quota capability: neither opening nor the previous turn asked for it.
        assert_eq!(request["method"], "session/prompt");
        assert!(matches!(chat.event().await, Event::Started(_)));
        chat.send(update(
            json!({"sessionUpdate":"usage_update","used":50000,"size":200000}),
        ))
        .await;
        let Event::Usage(_, data) = chat.event().await else {
            panic!()
        };
        assert_eq!(data.context.unwrap().used, 50000);
        assert!(data.run.cost.is_none());
        if let Some(amount) = spend {
            chat.send(update(
                json!({"sessionUpdate":"usage_update","used":53000,"size":200000,
                "cost":{"amount":amount,"currency":"USD"}}),
            ))
            .await;
            let Event::Usage(_, data) = chat.event().await else {
                panic!()
            };
            assert_eq!(data.run.cost.unwrap().currency, "USD");
        }
        chat.send(
            json!({"jsonrpc":"2.0","id":request["id"],"result":{"stopReason":"end_turn",
            "usage":{"totalTokens":1320,"inputTokens":1200,"outputTokens":120,
                "cachedReadTokens":900,"cachedWriteTokens":6,"thoughtTokens":8}}}),
        )
        .await;
        let Event::Usage(_, data) = chat.event().await else {
            panic!()
        };
        assert_eq!(data.run.cost.as_ref().map(|c| c.micros), expected);
        assert!(matches!(
            chat.event().await,
            Event::Finished(_, AgentOutcome::Completed)
        ));
        let saved = chat.stored_run(run).await;
        assert_eq!(saved.usage, data.run);
        assert_eq!(
            saved.usage.tokens,
            Some(bc_engine::usage::Tokens {
                total: 1320,
                input: 1200,
                output: 120,
                cache_read: Some(900),
                cache_write: Some(6),
                thought: Some(8)
            })
        );
        let context = chat.store.threads().await.unwrap()[0].context.unwrap();
        assert_eq!(context.size, 200000);
        assert_eq!(context.used, if spend.is_some() { 53000 } else { 50000 });
    }
}

async fn quota_chat() -> (TestChat, Value) {
    let mut chat = TestChat::new();
    let init = chat.read().await;
    chat.send(json!({"jsonrpc":"2.0","id":init["id"],"result":{
        "protocolVersion":1,"agentCapabilities":{"quota":{}}}}))
        .await;
    let new = chat.read().await;
    assert_eq!(new["method"], "session/new");
    chat.send(json!({"jsonrpc":"2.0","id":new["id"],"result":{"sessionId":"chat"}}))
        .await;
    ready(&mut chat).await;
    let request = chat.read().await;
    assert_eq!(request["method"], "quota/status");
    (chat, request["id"].clone())
}

#[tokio::test]
async fn quota_push_replaces_all_windows_and_discards_labels_and_stale_replies() {
    use bc_engine::usage::{QuotaSource, QuotaWindow};
    let (mut chat, id) = quota_chat().await;
    chat.send(json!({"jsonrpc":"2.0","method":"quota/status_update","params":{
        "pools":[{"poolId":"private","label":"private","meters":[
            {"meterId":"private","label":"private","usedPercent":74.5,"window":"PT5H","resetsAt":"2030-01-01T10:00:00.000Z"},
            {"meterId":"other","used":20,"limit":100,"window":"private","resetsAt":"private"},
            {"meterId":"unmeasured","window":"P7D"}]}]}})).await;
    let Event::Quota(QuotaSource::Update, windows) = chat.event().await else {
        panic!()
    };
    assert_eq!(
        windows,
        vec![
            QuotaWindow {
                basis_points: 7450,
                window: Some("PT5H".into()),
                resets_at: Some("2030-01-01T10:00:00.000Z".into())
            },
            QuotaWindow {
                basis_points: 2000,
                window: None,
                resets_at: None
            },
        ]
    );
    assert_eq!(
        chat.store.quotas().await.unwrap()[PROFILES[0].name],
        windows
    );
    chat.send(json!({"jsonrpc":"2.0","id":id,"result":{"pools":[]}}))
        .await;
    chat.session.send("next".into()).unwrap();
    let prompt = chat.read().await;
    assert_eq!(prompt["method"], "session/prompt");
    assert!(matches!(chat.event().await, Event::Started(_)));
    finish_turn(
        &mut chat,
        &prompt["id"],
        "end_turn",
        AgentOutcome::Completed,
    )
    .await;
    let request = chat.read().await;
    assert_eq!(request["method"], "quota/status");
    chat.send(json!({"jsonrpc":"2.0","id":request["id"],"result":{"pools":[]}}))
        .await;
    assert!(
        matches!(chat.event().await, Event::Quota(QuotaSource::Status,windows) if windows.is_empty())
    );
    assert!(chat.store.quotas().await.unwrap().is_empty());
}

#[tokio::test(start_paused = true)]
async fn quota_failure_and_timeout_never_block_a_prompt() {
    let (mut chat, id) = quota_chat().await;
    chat.session.send("first".into()).unwrap();
    let prompt = chat.read().await;
    assert_eq!(prompt["method"], "session/prompt");
    assert!(matches!(chat.event().await, Event::Started(_)));
    chat.send(json!({"jsonrpc":"2.0","id":id,"error":{"code":-32601,"message":"unavailable"}}))
        .await;
    finish_turn(
        &mut chat,
        &prompt["id"],
        "end_turn",
        AgentOutcome::Completed,
    )
    .await;
    let pending = chat.read().await;
    assert_eq!(pending["method"], "quota/status");
    tokio::time::advance(Duration::from_secs(10)).await;
    let cancelled = chat.read().await;
    assert_eq!(cancelled["method"], "$/cancel_request");
    assert_eq!(cancelled["params"]["requestId"], pending["id"]);
    chat.session.send("second".into()).unwrap();
    let prompt = chat.read().await;
    assert_eq!(prompt["method"], "session/prompt");
    assert!(matches!(chat.event().await, Event::Started(_)));
    finish_turn(
        &mut chat,
        &prompt["id"],
        "end_turn",
        AgentOutcome::Completed,
    )
    .await;
    assert_eq!(chat.read().await["method"], "quota/status");
}

#[tokio::test]
async fn idle_usage_sets_the_next_baseline_without_rewriting_the_previous_run() {
    let mut chat = TestChat::new();
    let first = start_turn(&mut chat).await;
    finish_turn(&mut chat, &first, "end_turn", AgentOutcome::Completed).await;
    let snapshot = |amount| {
        update(json!({"sessionUpdate":"usage_update","used":100,"size":400,
        "cost":{"amount":amount,"currency":"USD"}}))
    };
    chat.send(snapshot(0.7)).await;
    assert!(matches!(chat.event().await, Event::Usage(None, _)));
    assert!(chat.stored().await[0].usage.cost.is_none());
    assert_eq!(
        chat.store.threads().await.unwrap()[0].context.unwrap().used,
        100
    );
    chat.session.send("again".into()).unwrap();
    let prompt = chat.read().await;
    assert!(matches!(chat.event().await, Event::Started(_)));
    chat.send(snapshot(0.9)).await;
    let Event::Usage(Some(_), update) = chat.event().await else {
        panic!()
    };
    assert_eq!(update.run.cost.unwrap().micros, 200000);
    finish_turn(
        &mut chat,
        &prompt["id"],
        "end_turn",
        AgentOutcome::Completed,
    )
    .await;
    assert_eq!(
        chat.stored().await[1].usage.cost.as_ref().unwrap().micros,
        200000
    );
}

#[tokio::test]
async fn claude_spend_that_restarts_after_a_resume_belongs_to_the_new_turn() {
    for (amount, expected) in [(0.005179, Some(5179)), (0.02, None)] {
        let mut chat = TestChat::resuming(Some("chat"));
        chat.session.send("again".into()).unwrap();
        init_with(&mut chat, true).await;
        let load = chat.read().await;
        assert_eq!(load["method"], "session/load");
        // What the previous process left: the session and its last reading.
        let bound = Change::BindSession {
            thread: chat.thread,
            session: "chat".into(),
        };
        let saved = Change::SessionUsage {
            thread: chat.thread,
            context: None,
            session_cost: Some(Cost {
                micros: 8764,
                currency: "USD".into(),
            }),
        };
        chat.store.commit(vec![bound, saved]).await.unwrap();
        chat.send(json!({"jsonrpc":"2.0","id":load["id"],"result":{}}))
            .await;
        assert!(ready(&mut chat).await.resumed);
        assert_eq!(chat.read().await["method"], "session/prompt");
        assert!(matches!(chat.event().await, Event::Started(_)));
        chat.send(update(
            json!({"sessionUpdate":"usage_update","used":100,"size":400,
            "cost":{"amount":amount,"currency":"USD"}}),
        ))
        .await;
        let Event::Usage(Some(_), update) = chat.event().await else {
            panic!()
        };
        assert_eq!(update.run.cost.map(|cost| cost.micros), expected);
    }
}

fn reworded(message: &QueuedMessage, text: &str) -> QueuedMessage {
    QueuedMessage {
        text: text.into(),
        ..message.clone()
    }
}

impl TestChat {
    async fn enqueue(&mut self, text: &str) -> QueueReply {
        let reply = self
            .engine
            .enqueue(self.thread, text.into(), Vec::new())
            .await
            .unwrap();
        self.session.check_queue();
        reply
    }

    async fn queue(&self) -> Queue {
        self.engine.queue(self.thread).await.unwrap()
    }

    /// The next turn comes from the queue and reaches the agent with `text`.
    /// Returns its JSON-RPC id.
    async fn dequeued(&mut self, text: &str) -> Value {
        match self.event().await {
            Event::Dequeued(message, _) => assert_eq!(message.text, text),
            other => panic!("expected {text} from the queue, got {other:?}"),
        }
        self.prompted(text).await
    }

    async fn prompted(&mut self, text: &str) -> Value {
        let prompt = self.read().await;
        assert_eq!(prompt["method"], "session/prompt");
        assert_eq!(prompt["params"]["prompt"][0]["text"], text);
        assert!(matches!(self.event().await, Event::Started(_)));
        prompt["id"].clone()
    }

    async fn paused(&mut self, reason: PauseReason) {
        match self.event().await {
            Event::Queue(queue) => assert_eq!(queue.paused, Some(reason)),
            other => panic!("expected a paused queue, got {other:?}"),
        }
    }

    async fn resume(&mut self) {
        self.session.resume_queue().unwrap();
        assert!(matches!(self.event().await, Event::Queue(queue) if queue.live()));
    }

    /// The agent gets nothing and the window hears nothing.
    async fn silent(&mut self) {
        let mut line = String::new();
        tokio::select! {
            _ = tokio::time::sleep(Duration::from_millis(100)) => {}
            _ = self.peer.read_line(&mut line) => panic!("unexpected {line:?}"),
            event = self.events.recv() => panic!("unexpected {event:?}"),
        }
    }
}

#[tokio::test]
async fn queued_messages_go_out_once_and_in_order() {
    let mut chat = TestChat::new();
    let mut prompt = start_turn(&mut chat).await;
    for text in ["a", "b", "c", "d"] {
        assert!(chat.enqueue(text).await.accepted);
    }
    assert!(
        chat.engine
            .enqueue(chat.thread, "  \n".into(), Vec::new())
            .await
            .is_err()
    );
    let waiting = chat.queue().await.messages;
    let edit = chat
        .engine
        .edit_queued(chat.thread, reworded(&waiting[1], "b, changed"));
    assert!(edit.await.unwrap().accepted);
    let remove = chat.engine.remove_queued(chat.thread, waiting[2].id);
    assert!(remove.await.unwrap().accepted);
    chat.silent().await;
    for text in ["a", "b, changed", "d"] {
        finish_turn(&mut chat, &prompt, "end_turn", AgentOutcome::Completed).await;
        prompt = chat.dequeued(text).await;
        assert!(chat.session.busy());
    }
    let late = chat
        .engine
        .edit_queued(chat.thread, reworded(&waiting[3], "too late"));
    assert!(!late.await.unwrap().accepted);
    finish_turn(&mut chat, &prompt, "end_turn", AgentOutcome::Completed).await;
    chat.silent().await;
    let runs = chat.stored().await;
    let prompts: Vec<_> = runs.iter().map(|run| &*run.prompt).collect();
    assert_eq!(prompts, ["first", "a", "b, changed", "d"]);
    assert!(
        runs.iter()
            .all(|run| run.status == RunStatus::Finished(AgentOutcome::Completed))
    );
}

#[tokio::test]
async fn a_message_added_just_after_the_turn_is_still_sent() {
    let mut chat = TestChat::new();
    let prompt = start_turn(&mut chat).await;
    finish_turn(&mut chat, &prompt, "end_turn", AgentOutcome::Completed).await;
    chat.enqueue("late").await;
    chat.dequeued("late").await;
}

#[tokio::test]
async fn stop_and_failures_pause_the_queue_until_it_is_resumed() {
    for (reason, outcome, pause) in [
        ("cancelled", AgentOutcome::Cancelled, PauseReason::Stopped),
        ("refusal", AgentOutcome::Failed, PauseReason::Failed),
        ("max_tokens", AgentOutcome::Failed, PauseReason::Failed),
    ] {
        let mut chat = TestChat::new();
        let prompt = start_turn(&mut chat).await;
        chat.enqueue("next").await;
        finish_turn(&mut chat, &prompt, reason, outcome).await;
        chat.paused(pause).await;
        chat.enqueue("after").await;
        chat.paused(pause).await;
        chat.silent().await;
        assert_eq!(chat.queue().await.messages.len(), 2);
        chat.resume().await;
        let prompt = chat.dequeued("next").await;
        finish_turn(&mut chat, &prompt, "end_turn", AgentOutcome::Completed).await;
        chat.dequeued("after").await;
    }
}

#[tokio::test]
async fn an_account_limit_pauses_the_queue() {
    let mut chat = TestChat::new();
    let prompt = start_turn(&mut chat).await;
    chat.enqueue("next").await;
    chat.send(json!({"jsonrpc":"2.0","id":prompt,
        "error":{"code":-32003,"message":"You've hit your usage limit."}}))
        .await;
    assert!(matches!(chat.event().await, Event::Text(..)));
    assert!(matches!(
        chat.event().await,
        Event::Finished(_, AgentOutcome::Failed)
    ));
    chat.paused(PauseReason::Failed).await;
    chat.silent().await;
}

#[tokio::test]
async fn stop_works_on_a_queued_turn_and_wins_over_a_completed_one() {
    let mut chat = TestChat::new();
    let prompt = start_turn(&mut chat).await;
    for text in ["a", "b", "c"] {
        chat.enqueue(text).await;
    }
    finish_turn(&mut chat, &prompt, "end_turn", AgentOutcome::Completed).await;
    let prompt = chat.dequeued("a").await;
    chat.session.stop();
    assert_eq!(chat.read().await["method"], "session/cancel");
    finish_turn(&mut chat, &prompt, "cancelled", AgentOutcome::Cancelled).await;
    chat.paused(PauseReason::Stopped).await;
    chat.resume().await;
    let prompt = chat.dequeued("b").await;
    // The agent finished although the user had stopped it.
    chat.session.stop();
    assert_eq!(chat.read().await["method"], "session/cancel");
    finish_turn(&mut chat, &prompt, "end_turn", AgentOutcome::Completed).await;
    chat.paused(PauseReason::Stopped).await;
    chat.silent().await;
    assert_eq!(chat.queue().await.messages[0].text, "c");
}

#[tokio::test]
async fn a_stop_that_comes_after_the_turn_holds_the_next_message() {
    let mut chat = TestChat::new();
    let prompt = start_turn(&mut chat).await;
    chat.enqueue("next").await;
    chat.send(json!({"jsonrpc":"2.0","id":prompt,"result":{"stopReason":"end_turn"}}))
        .await;
    // The window has not seen the end of the first turn yet.
    let sent = chat.read().await;
    assert_eq!(sent["params"]["prompt"][0]["text"], "next");
    chat.session.stop();
    assert_eq!(chat.read().await["method"], "session/cancel");
    assert!(matches!(chat.event().await, Event::Finished(..)));
    assert!(matches!(chat.event().await, Event::Dequeued(..)));
}

#[tokio::test]
async fn a_lost_agent_leaves_the_queue_to_the_next_session() {
    let mut chat = TestChat::new();
    start_turn(&mut chat).await;
    chat.enqueue("next").await;
    let (store, thread) = (chat.store.clone(), chat.thread);
    chat.peer = BufReader::new(tokio::io::duplex(1).0);
    chat.paused(PauseReason::Disconnected).await;
    assert!(matches!(chat.event().await, Event::Disconnected(_)));
    assert!(chat.session.resume_queue().is_err());

    let mut chat = TestChat::open(store, thread, None, Picks::default());
    chat.paused(PauseReason::Disconnected).await;
    chat.initialize().await;
    chat.silent().await;
    chat.resume().await;
    chat.dequeued("next").await;
    let runs = chat.stored().await;
    assert_eq!(runs.len(), 2);
    assert_eq!(runs[0].status, RunStatus::Interrupted);
}

#[tokio::test]
async fn opening_a_session_never_sends_and_resume_waits_for_the_agent() {
    let mut chat = TestChat::new();
    start_turn(&mut chat).await;
    chat.enqueue("next").await;
    // The window and its pump are gone with the queue still running.
    let (store, thread) = (chat.store.clone(), chat.thread);
    drop(chat);
    assert!(store.queue(thread).await.unwrap().live());
    let mut chat = TestChat::open(store, thread, None, Picks::default());
    chat.paused(PauseReason::Disconnected).await;
    chat.resume().await;
    chat.initialize().await;
    chat.dequeued("next").await;
    assert_eq!(chat.stored().await.len(), 2);
}

#[tokio::test]
async fn a_failed_write_keeps_the_message_from_the_agent() {
    let mut chat = TestChat::new();
    let prompt = start_turn(&mut chat).await;
    finish_turn(&mut chat, &prompt, "end_turn", AgentOutcome::Completed).await;
    let added = chat
        .engine
        .enqueue(chat.thread, "next".into(), Vec::new())
        .await;
    assert!(added.unwrap().accepted);
    chat.store.fail_commits();
    chat.session.check_queue();
    assert!(matches!(chat.event().await, Event::Disconnected(reason) if reason.contains("save")));
    let mut line = String::new();
    let read = timeout(Duration::from_millis(100), chat.peer.read_line(&mut line)).await;
    assert!(!matches!(read, Ok(Ok(n)) if n > 0), "agent got {line}");
    assert_eq!(chat.queue().await.messages[0].text, "next");
    assert_eq!(chat.stored().await.len(), 1);
}

#[tokio::test]
async fn a_pending_permission_holds_the_queue() {
    let mut chat = TestChat::new();
    let prompt = start_turn(&mut chat).await;
    chat.enqueue("next").await;
    ask_permission(&mut chat, 90, "chat").await;
    let request = requested(&mut chat).await;
    chat.session.check_queue();
    chat.silent().await;
    assert!(request.answer("allow"));
    assert_eq!(chat.read().await["id"], 90);
    assert!(matches!(chat.event().await, Event::PermissionResolved(..)));
    chat.silent().await;
    finish_turn(&mut chat, &prompt, "end_turn", AgentOutcome::Completed).await;
    chat.dequeued("next").await;
}

#[tokio::test]
async fn queues_of_two_threads_do_not_affect_each_other() {
    let mut one = TestChat::new();
    let thread = EngineHandle::new_thread_id();
    let mut two = TestChat::open(one.store.clone(), thread, None, Picks::default());
    let first = start_turn(&mut one).await;
    let second = start_turn(&mut two).await;
    one.enqueue("for one").await;
    two.enqueue("for two").await;
    finish_turn(&mut one, &first, "cancelled", AgentOutcome::Cancelled).await;
    one.paused(PauseReason::Stopped).await;
    two.silent().await;
    finish_turn(&mut two, &second, "end_turn", AgentOutcome::Completed).await;
    two.dequeued("for two").await;
    one.silent().await;
    assert_eq!(one.queue().await.messages[0].text, "for one");
}

#[tokio::test]
async fn quitting_sends_nothing_more() {
    let mut chat = TestChat::new();
    let prompt = start_turn(&mut chat).await;
    chat.enqueue("next").await;
    chat.engine.stop_queues();
    finish_turn(&mut chat, &prompt, "end_turn", AgentOutcome::Completed).await;
    chat.silent().await;
    assert_eq!(chat.queue().await.messages[0].text, "next");
}

#[tokio::test]
async fn a_queued_message_uses_the_settings_chosen_before_it_is_sent() {
    let mut chat = TestChat::new();
    chat.start_session(model_config("fast", "high")).await;
    assert!(matches!(chat.event().await, Event::Ready(_)));
    chat.session.send("first".into()).unwrap();
    let prompt = chat.prompted("first").await;
    chat.enqueue("next").await;
    finish_turn(&mut chat, &prompt, "cancelled", AgentOutcome::Cancelled).await;
    chat.paused(PauseReason::Stopped).await;
    chat.session.set(Setting::Model, "deep".into()).unwrap();
    chat.session.resume_queue().unwrap();
    let change = chat.read().await;
    assert_eq!(change["method"], "session/set_config_option");
    assert_eq!(change["params"]["value"], "deep");
    chat.send(json!({"jsonrpc":"2.0","id":change["id"],
        "result":{"configOptions":model_config("deep", "high")}}))
        .await;
    let sent = chat.read().await;
    assert_eq!(sent["params"]["prompt"][0]["text"], "next");
}

/// One black pixel, and the same in base64.
const PNG: &[u8] = &[
    137, 80, 78, 71, 13, 10, 26, 10, 0, 0, 0, 13, 73, 72, 68, 82, 0, 0, 0, 1, 0, 0, 0, 1, 8, 0, 0,
    0, 0, 58, 126, 155, 85, 0, 0, 0, 10, 73, 68, 65, 84, 120, 156, 99, 96, 0, 0, 0, 2, 0, 1, 72,
    175, 164, 113, 0, 0, 0, 0, 73, 69, 78, 68, 174, 66, 96, 130,
];
const PNG_BASE64: &str =
    "iVBORw0KGgoAAAANSUhEUgAAAAEAAAABCAAAAAA6fptVAAAACklEQVR4nGNgAAAAAgABSK+kcQAAAABJRU5ErkJggg==";

impl TestChat {
    async fn attach(&self, name: &str, bytes: &[u8]) -> Attachment {
        let path = self.files.path().join(name);
        std::fs::write(&path, bytes).unwrap();
        self.engine.attach_file(path).await.unwrap()
    }

    fn delete(&self, name: &str) {
        std::fs::remove_file(self.files.path().join(name)).unwrap();
    }

    async fn initialize_with_images(&mut self) {
        let images = json!({"promptCapabilities":{"image":true}});
        self.start_with(json!([]), images).await;
        assert!(matches!(self.event().await, Event::Ready(ready) if ready.images));
    }

    async fn enqueue_with(&mut self, text: &str, attachments: Vec<Attachment>) {
        let reply = self.engine.enqueue(self.thread, text.into(), attachments);
        assert!(reply.await.unwrap().accepted);
        self.session.check_queue();
    }

    async fn not_sent(&mut self, run: Option<RunId>, name: &str) {
        match self.event().await {
            Event::NotSent(id, reason) => {
                assert_eq!(id, run);
                assert!(reason.contains(name), "{reason}");
            }
            other => panic!("expected a message that was not sent, got {other:?}"),
        }
    }
}

fn is_link(block: &Value, name: &str) {
    assert_eq!(block["type"], "resource_link", "{block}");
    assert_eq!(block["name"], name);
    let path = url::Url::parse(block["uri"].as_str().unwrap()).unwrap();
    let path = path.to_file_path().unwrap();
    assert_eq!(path.file_name().unwrap(), name);
    assert!(path.is_file(), "the link leads to the user's own file");
}

#[tokio::test]
async fn the_agent_gets_exactly_the_chosen_files() {
    let mut chat = TestChat::new();
    chat.initialize_with_images().await;
    chat.attach("not chosen.txt", b"no").await;
    let chosen = vec![
        chat.attach("za\u{17c}\u{f3}\u{142}\u{107} #1.txt", b"hello")
            .await,
        chat.attach("shot.png", PNG).await,
    ];
    // The image was copied, so it does not need the original any more.
    chat.delete("shot.png");
    let run = chat
        .session
        .send_with("look".into(), chosen.clone())
        .unwrap();
    let sent = chat.read().await;
    let blocks = sent["params"]["prompt"].as_array().unwrap();
    assert_eq!(blocks.len(), 3);
    assert_eq!(blocks[0], json!({"type":"text","text":"look"}));
    is_link(&blocks[1], &chosen[0].name);
    assert_eq!(blocks[1]["size"], 5);
    assert_eq!(blocks[2]["type"], "image");
    assert_eq!(blocks[2]["mimeType"], "image/png");
    assert_eq!(blocks[2]["data"], PNG_BASE64);
    assert_eq!(chat.stored_run(run).await.attachments, chosen);
}

#[tokio::test]
async fn a_message_can_be_only_attachments() {
    let mut chat = TestChat::new();
    chat.initialize().await;
    assert!(chat.session.send_with(" ".into(), Vec::new()).is_err());
    let file = chat.attach("a.txt", b"a").await;
    assert!(
        chat.session
            .send_with("".into(), vec![file.clone(); 101])
            .is_err(),
        "over the limit"
    );
    chat.session.send_with("".into(), vec![file]).unwrap();
    let sent = chat.read().await;
    assert_eq!(sent["params"]["prompt"].as_array().unwrap().len(), 1);
    is_link(&sent["params"]["prompt"][0], "a.txt");
    assert_eq!(chat.store.threads().await.unwrap()[0].title, "a.txt");
}

#[tokio::test]
async fn an_image_for_an_agent_without_images_goes_back_to_the_user() {
    let mut chat = TestChat::new();
    let image = chat.attach("shot.png", PNG).await;
    // Sent before anyone knows what the agent takes.
    let run = chat.session.send_with("look".into(), vec![image]).unwrap();
    chat.initialize().await;
    chat.not_sent(Some(run), "shot.png").await;
    assert!(!chat.session.busy());
    assert!(chat.store.threads().await.unwrap().is_empty());
    chat.silent().await;
    // The session still works and the thread can be resumed later.
    chat.session.send("without it".into()).unwrap();
    chat.prompted("without it").await;
    let threads = chat.store.threads().await.unwrap();
    assert_eq!(threads[0].agent_session.as_deref(), Some("chat"));
}

#[tokio::test]
async fn a_file_that_disappeared_stops_the_whole_message() {
    let mut chat = TestChat::new();
    chat.initialize().await;
    let files = vec![
        chat.attach("kept.txt", b"a").await,
        chat.attach("gone.txt", b"b").await,
    ];
    chat.delete("gone.txt");
    let run = chat.session.send_with("look".into(), files).unwrap();
    chat.not_sent(Some(run), "gone.txt").await;
    chat.silent().await;
    assert!(chat.stored().await.is_empty());
}

#[tokio::test]
async fn a_queued_message_with_a_missing_file_waits_for_the_user() {
    let mut chat = TestChat::new();
    let prompt = start_turn(&mut chat).await;
    let files = vec![
        chat.attach("kept.txt", b"a").await,
        chat.attach("gone.txt", b"b").await,
    ];
    chat.enqueue_with("look", files).await;
    chat.enqueue("after").await;
    chat.delete("gone.txt");
    finish_turn(&mut chat, &prompt, "end_turn", AgentOutcome::Completed).await;
    chat.paused(PauseReason::Attachment).await;
    chat.not_sent(None, "gone.txt").await;
    chat.silent().await;
    let mut first = chat.queue().await.messages[0].clone();
    assert_eq!((&*first.text, first.attachments.len()), ("look", 2));
    // Resuming tries again; without the file the message goes out.
    chat.resume().await;
    chat.paused(PauseReason::Attachment).await;
    chat.not_sent(None, "gone.txt").await;
    first.attachments.pop();
    let edit = chat.engine.edit_queued(chat.thread, first);
    assert!(edit.await.unwrap().accepted);
    chat.resume().await;
    let Event::Dequeued(message, _) = chat.event().await else {
        panic!("expected the edited message");
    };
    let sent = chat.read().await;
    is_link(&sent["params"]["prompt"][1], "kept.txt");
    assert_eq!(sent["params"]["prompt"].as_array().unwrap().len(), 2);
    let stored = chat.stored_run(message.id).await;
    assert_eq!(stored.attachments, message.attachments);
    assert_eq!(chat.queue().await.messages.len(), 1);
}

#[tokio::test]
async fn queued_attachments_are_sent_after_a_restart() {
    let mut chat = TestChat::new();
    start_turn(&mut chat).await;
    let file = chat.attach("a.txt", b"a").await;
    chat.enqueue_with("", vec![file]).await;
    let mut next = TestChat::open(
        chat.store.clone(),
        chat.thread,
        Some("chat"),
        Picks::default(),
    );
    drop(chat.session);
    match next.event().await {
        Event::Queue(queue) => assert!(queue.paused.is_some()),
        other => panic!("expected a paused queue, got {other:?}"),
    }
    next.initialize().await;
    next.silent().await;
    next.resume().await;
    assert!(matches!(next.event().await, Event::Dequeued(..)));
    let sent = next.read().await;
    is_link(&sent["params"]["prompt"][0], "a.txt");
}

/// A turn in a Git repository is recorded before the agent gets it and after
/// its end, before the queue goes on, and can be taken back.
#[tokio::test]
async fn every_turn_records_what_it_changed() {
    let git = |root: &std::path::Path, args: &[&str]| {
        let mut git = std::process::Command::new("git");
        let done = git.args(args).current_dir(root).output().unwrap();
        assert!(done.status.success(), "git {args:?}");
    };
    let mut chat = TestChat::open_in(
        MemoryStore::default(),
        EngineHandle::new_thread_id(),
        None,
        Picks::default(),
        |files| {
            let root = files.join("project");
            std::fs::create_dir(&root).unwrap();
            git(&root, &["init", "--quiet"]);
            git(&root, &["config", "core.autocrlf", "false"]);
            std::fs::write(root.join("a.txt"), "before\n").unwrap();
            Workdir::Project(root)
        },
    );
    let root = chat.files.path().join("project");
    chat.initialize().await;
    let first = chat.session.send("first".into()).unwrap();
    let prompt = chat.read().await;
    assert_eq!(prompt["method"], "session/prompt");
    chat.enqueue("second").await;
    std::fs::write(root.join("a.txt"), "agent\n").unwrap();
    // The user saves a file in the meantime.
    let format = bc_engine::FileFormat::default();
    chat.engine
        .write_file(
            root.clone(),
            "mine.txt".into(),
            "mine\n".into(),
            format,
            None,
        )
        .await
        .unwrap();
    let end = json!({"stopReason":"end_turn"});
    chat.send(json!({"jsonrpc":"2.0","id":prompt["id"],"result":end.clone()}))
        .await;
    let mut seen = Vec::new();
    let checkpoint = loop {
        match chat.event().await {
            Event::Checkpoint(checkpoint) => break checkpoint,
            event => seen.push(event),
        }
    };
    assert!(
        seen.iter()
            .any(|event| matches!(event, Event::Finished(..)))
    );
    assert!(
        !seen
            .iter()
            .any(|event| matches!(event, Event::Dequeued(..)))
    );
    assert_eq!((checkpoint.run, checkpoint.files), (first, 2));
    let stored = chat.stored_run(first).await;
    assert_eq!(stored.checkpoint, Some(checkpoint.clone()));

    // The second turn changes nothing.
    let prompt = chat.read().await;
    assert_eq!(prompt["params"]["prompt"][0]["text"], "second");
    chat.send(json!({"jsonrpc":"2.0","id":prompt["id"],"result":end}))
        .await;
    loop {
        if let Event::Checkpoint(second) = chat.event().await {
            assert_ne!(second.run, first);
            assert_eq!(second.files, 0);
            break;
        }
    }

    let plan = chat.engine.undo_plan(root.clone(), checkpoint.clone());
    let files = plan.await.unwrap().files;
    let files: Vec<_> = files.iter().map(|f| (&*f.file.path, f.edited)).collect();
    assert_eq!(files, [("a.txt", false), ("mine.txt", true)]);
    let paths = vec!["a.txt".to_owned()];
    chat.engine
        .undo_turn(root.clone(), checkpoint.clone(), false, paths)
        .await
        .unwrap();
    let text = |name: &str| std::fs::read_to_string(root.join(name)).unwrap();
    assert_eq!(text("a.txt"), "before\n");
    assert_eq!(text("mine.txt"), "mine\n");
    let undone = |run: StoredRun| run.checkpoint.unwrap().undone;
    assert!(undone(chat.stored_run(first).await));
    // The database forgot it: Git knows.
    let lost = Change::Undone {
        run: first,
        undone: false,
    };
    chat.store.commit(vec![lost]).await.unwrap();
    let plan = chat.engine.undo_plan(root.clone(), checkpoint);
    assert!(plan.await.unwrap().redo);
    assert!(undone(chat.stored_run(first).await));
}

#[tokio::test]
async fn commands_come_before_the_session_is_ready_and_change_later() {
    let offer = |session: &str, list: Value| {
        json!({"jsonrpc":"2.0","method":"session/update","params":{"sessionId":session,
            "update":{"sessionUpdate":"available_commands_update","availableCommands":list}}})
    };
    let mut chat = TestChat::new();
    let init = chat.read().await;
    chat.send(json!({"jsonrpc":"2.0","id":init["id"],"result":{"protocolVersion":1}}))
        .await;
    let new = chat.read().await;
    // Ahead of the reply that names the session.
    let list = json!([
        {"name":"review","description":"Looks at\nthe changes","input":{"hint":"branch"}},
        {"name":"/compact","description":""},
        {"name":"two words","description":"not usable"},
    ]);
    chat.send(offer("chat", list)).await;
    chat.send(json!({"jsonrpc":"2.0","id":new["id"],"result":{"sessionId":"chat"}}))
        .await;
    let (mut commands, mut opened) = (Vec::new(), false);
    while commands.is_empty() || !opened {
        match chat.event().await {
            Event::Commands(list) => commands = list,
            Event::Ready(_) => opened = true,
            other => panic!("unexpected {other:?}"),
        }
    }
    let seen: Vec<_> = commands
        .iter()
        .map(|c| (&*c.name, &*c.description, c.hint.as_deref()))
        .collect();
    let expected = [
        ("review", "Looks at the changes", Some("branch")),
        ("compact", "", None),
    ];
    assert_eq!(seen, expected);
    chat.send(offer("another", json!([]))).await;
    chat.send(offer("chat", json!([{"name":"deploy","description":"x"}])))
        .await;
    assert!(matches!(chat.event().await, Event::Commands(list) if list[0].name == "deploy"));
    chat.send(offer("chat", json!([]))).await;
    assert!(matches!(chat.event().await, Event::Commands(list) if list.is_empty()));
}

impl TestChat {
    async fn request(&mut self, method: &str, mut params: Value) -> Value {
        params["sessionId"] = json!("chat");
        self.send(json!({"jsonrpc":"2.0","id":99,"method":method,"params":params}))
            .await;
        let reply = self.read().await;
        assert_eq!(reply["id"], 99, "{reply}");
        reply
    }
    fn project_peer() -> Self {
        Self::open_in(
            MemoryStore::default(),
            EngineHandle::new_thread_id(),
            None,
            Picks::default(),
            |p| Workdir::Project(p.to_owned()),
        )
    }
}

#[tokio::test]
async fn client_files_see_edits_and_refuse_stale_or_outside_writes() {
    let mut chat = TestChat::project_peer();
    start_turn(&mut chat).await;
    let path = chat.files.path().join("file");
    std::fs::write(&path, "disk").unwrap();
    chat.engine
        .buffers
        .update(path.clone(), Some("one\ntwo\nthree".into()));
    let read = chat
        .request("fs/read_text_file", json!({"path":path,"line":2,"limit":1}))
        .await;
    assert_eq!(read["result"]["content"], "two\n", "{read}");
    let write = json!({"path":path,"content":"replacement"});
    assert!(chat.request("fs/write_text_file", write.clone()).await["error"].is_object());
    chat.engine.buffers.update(path.clone(), None);
    assert_eq!(
        chat.request("fs/read_text_file", json!({"path":path}))
            .await["result"]["content"],
        "disk"
    );
    std::fs::write(&path, "different").unwrap();
    assert!(chat.request("fs/write_text_file", write.clone()).await["error"].is_object());
    assert_eq!(std::fs::read_to_string(&path).unwrap(), "different");
    chat.request("fs/read_text_file", json!({"path":path}))
        .await;
    assert!(chat.request("fs/write_text_file", write).await["result"].is_object());
    assert_eq!(std::fs::read_to_string(&path).unwrap(), "replacement");
    let other = tempfile::tempdir().unwrap();
    let outside = other.path().join("outside");
    assert!(
        chat.request("fs/write_text_file", json!({"path":outside,"content":"x"}))
            .await["error"]
            .is_object()
    );
    assert!(!outside.exists());
}

#[tokio::test]
async fn an_attached_file_outside_the_project_can_be_read_but_not_written() {
    let mut chat = TestChat::project_peer();
    chat.initialize().await;
    let other = tempfile::tempdir().unwrap();
    let path = std::path::absolute(other.path().join("notes.txt")).unwrap();
    std::fs::write(&path, "one\ntwo").unwrap();
    std::fs::write(other.path().join("next.txt"), "secret").unwrap();
    let file = chat.engine.attach_file(path.clone()).await.unwrap();
    chat.session.send_with("look".into(), vec![file]).unwrap();
    assert_eq!(chat.read().await["method"], "session/prompt");
    assert!(matches!(chat.event().await, Event::Started(_)));
    let read = chat
        .request("fs/read_text_file", json!({"path":path}))
        .await;
    assert_eq!(read["result"]["content"], "one\ntwo", "{read}");
    let next = json!({"path":other.path().join("next.txt")});
    assert!(chat.request("fs/read_text_file", next).await["error"].is_object());
    let write = json!({"path":path,"content":"x"});
    assert!(chat.request("fs/write_text_file", write).await["error"].is_object());
    assert_eq!(std::fs::read_to_string(&path).unwrap(), "one\ntwo");
}

#[tokio::test]
async fn client_terminals_drain_and_stop_with_the_session() {
    let mut chat = TestChat::project_peer();
    start_turn(&mut chat).await;
    let reply=chat.request("terminal/create",json!({"command":"node","args":["-e","process.stdout.write('abcdef')"],"outputByteLimit":3})).await;
    let id = &reply["result"]["terminalId"];
    assert!(id.is_string(), "{reply}");
    let params = json!({"terminalId":id});
    let waited = chat.request("terminal/wait_for_exit", params.clone()).await;
    assert_eq!(waited["result"]["exitCode"], 0, "{waited}");
    let out = chat.request("terminal/output", params.clone()).await;
    assert_eq!(out["result"]["output"], "def", "{out}");
    assert_eq!(out["result"]["truncated"], true);
    chat.request("terminal/release", params.clone()).await;
    assert!(chat.request("terminal/output", params).await["error"].is_object());
    let reply=chat.request("terminal/create",json!({"command":"node","args":["-e","require('fs').writeFileSync('ready',String(process.pid));setInterval(()=>{},1000)"]})).await;
    assert!(reply["result"]["terminalId"].is_string(), "{reply}");
    let ready = chat.files.path().join("ready");
    let pid = timeout(Duration::from_secs(10), async {
        loop {
            if let Some(pid) = std::fs::read_to_string(&ready)
                .ok()
                .and_then(|s| s.parse::<u32>().ok())
            {
                break pid;
            }
            tokio::time::sleep(Duration::from_millis(30)).await;
        }
    })
    .await
    .unwrap();
    drop(chat.session);
    drop(chat.peer);
    timeout(Duration::from_secs(10),async {
        loop {
            let check=std::process::Command::new("node").args(["-e",&format!("try{{process.kill({pid},0)}}catch(e){{process.exit(e.code==='ESRCH'?0:2)}}process.exit(1)")]).status().unwrap();
            if check.success(){break}
            tokio::time::sleep(Duration::from_millis(80)).await;
        }
    }).await.unwrap();
}

#[tokio::test]
async fn client_wait_does_not_block_kill() {
    let mut chat = TestChat::project_peer();
    start_turn(&mut chat).await;
    let reply = chat
        .request(
            "terminal/create",
            json!({
                "command": "node", "args": ["-e", "setInterval(()=>{},1000)"]
            }),
        )
        .await;
    let id = &reply["result"]["terminalId"];
    assert!(id.is_string(), "{reply}");
    for (number, method) in [(1, "terminal/wait_for_exit"), (2, "terminal/kill")] {
        chat.send(json!({"jsonrpc":"2.0","id":number,"method":method,
            "params":{"sessionId":"chat","terminalId":id}}))
            .await;
    }
    let mut replies = [chat.read().await, chat.read().await];
    replies.sort_by_key(|r| r["id"].as_u64());
    for (idx, reply) in replies.iter().enumerate() {
        assert_eq!(reply["id"], idx + 1);
        assert!(reply["result"].is_object(), "{reply}");
    }
}
