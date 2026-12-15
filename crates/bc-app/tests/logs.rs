//! DIA-01: a whole conversation full of secrets, with the real log of the
//! process. The folder holds what happened, and nothing of what was said.
use bc_core::{AgentOutcome, ThreadId};
use bc_engine::{
    AgentDriver, Command, EngineHandle, Event, MemoryStore, PermissionRequest, Picks, Profile,
    Ready, SessionOptions, SessionPlan, ToolCall, ToolContent, ToolKind, ToolStatus, Workdir,
};
use futures::future::BoxFuture;
use std::{sync::Arc, time::Duration};
use tokio::sync::mpsc;

const KEY: &str = "sk-fake-0123456789abcdef";
const TOKEN: &str = "fake-token-4f3e2d1c0b9a";
const PROMPT: &str = "Rename invoice module";
const ANSWER: &str = "Renamed, see ledger";
const SESSION: &str = "agent-session-7";
const FAILURE: &str = "gateway refused";

/// Answers one message, quoting the secrets everywhere, and then fails.
struct Talkative;

impl AgentDriver for Talkative {
    fn run(
        &self,
        _: Profile,
        _: SessionPlan,
        mut commands: mpsc::Receiver<Command>,
        events: mpsc::Sender<Event>,
    ) -> BoxFuture<'static, anyhow::Result<()>> {
        Box::pin(async move {
            events
                .send(Event::Ready(Ready {
                    session: SESSION.into(),
                    resumed: false,
                    images: false,
                    options: SessionOptions::default(),
                }))
                .await?;
            while let Some(command) = commands.recv().await {
                let Command::Prompt(prompt) = command else {
                    continue;
                };
                // What the ACP library does at its trace points.
                tracing::info!(target: "agent_client_protocol", raw = %prompt.text, "{}", prompt.text);
                let run = prompt.id;
                let tool = ToolCall {
                    id: "t1".into(),
                    title: format!("curl -H {TOKEN}"),
                    kind: ToolKind::Execute,
                    status: ToolStatus::Done,
                    content: vec![ToolContent::Text(KEY.into())],
                };
                let (question, _answer) = PermissionRequest::new(1, PROMPT.into(), Vec::new());
                for event in [
                    Event::Started(run),
                    Event::Thought(run, 0, format!("{ANSWER} {KEY}")),
                    Event::Text(run, format!("{ANSWER} {TOKEN}")),
                    Event::Tool(run, tool),
                    Event::PermissionRequested(run, question),
                    Event::PermissionResolved(run, 1, None),
                    Event::Finished(run, AgentOutcome::Completed),
                ] {
                    events.send(event).await?;
                }
                anyhow::bail!("{FAILURE} {TOKEN} {PROMPT}");
            }
            Ok(())
        })
    }
}

#[test]
fn a_conversation_leaves_only_events_in_the_log() {
    let dir = tempfile::tempdir().unwrap();
    let folder = dir.path().join("logs");
    let logs = bc_app::logs::start(folder.clone());
    let runtime = tokio::runtime::Runtime::new().unwrap();
    let thread = ThreadId(0xabc);
    runtime.block_on(async {
        let engine = EngineHandle::new(
            runtime.handle().clone(),
            Arc::new(Talkative),
            Arc::new(MemoryStore::default()),
        );
        let plan = SessionPlan {
            workdir: Workdir::Scratch(thread),
            resume: None,
            picks: Picks::default(),
        };
        let (mut session, mut events) = engine.connect(thread, bc_agent::PROFILES[2], plan);
        session
            .send(format!("{PROMPT}. Key {KEY}, token {TOKEN}"))
            .unwrap();
        let mut said = String::new();
        loop {
            let event = tokio::time::timeout(Duration::from_secs(10), events.recv())
                .await
                .unwrap()
                .expect("an event");
            session.apply(&event);
            match event {
                Event::Text(_, text) => said += &text,
                Event::Disconnected(reason) => {
                    assert!(reason.contains(FAILURE));
                    break;
                }
                _ => {}
            }
        }
        // The secrets really went through the engine.
        assert!(said.contains(TOKEN));
    });
    drop(runtime);
    let crashed = std::thread::spawn(|| panic!("{PROMPT} {KEY}")).join();
    assert!(crashed.is_err());
    logs.flush();

    let mut text = String::new();
    for file in std::fs::read_dir(&folder).unwrap() {
        text += &std::fs::read_to_string(file.unwrap().path()).unwrap();
    }
    for secret in [KEY, TOKEN, PROMPT, ANSWER, SESSION, FAILURE] {
        for word in secret.split(' ') {
            assert!(!text.contains(word), "{word} in:\n{text}");
        }
    }
    let id = format!("thread={:032x}", thread.0);
    for event in [
        format!("event=session.opening provider=kilo {id} resumed=false"),
        format!("event=session.ready provider=kilo {id} resumed=false"),
        format!("event=turn.started provider=kilo {id} run="),
        format!("event=turn.finished outcome=completed {id} run="),
        format!("event=session.failed kind=other provider=kilo {id}"),
        format!("event=session.closed provider=kilo {id}"),
        "event=app.panicked at=logs.rs:".into(),
    ] {
        assert!(text.contains(&event), "no {event} in:\n{text}");
    }
}
