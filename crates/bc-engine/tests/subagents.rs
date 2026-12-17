//! THR-22b: reading the conversation of a subagent while it goes on.
use anyhow::Result;
use bc_core::AgentOutcome;
use bc_engine::{
    AgentDriver, Command, EngineHandle, Event, MemoryStore, Picks, Profile, Ready, SessionOptions,
    SessionPlan, SignInCheck, SignInReply, Subagent, SubagentActivity, SubagentId, SubagentState,
    ToolCall, Workdir,
};
use futures::future::BoxFuture;
use std::{sync::Arc, time::Duration};
use tokio::{runtime::Handle, sync::mpsc};

const PROFILE: Profile = Profile {
    name: "Claude Code",
    id: "claude",
    package: "none",
    model_env: "BC_TEST_UNSET_MODEL",
    entry: "none",
    args: &[],
    env: &[],
    stdin_keepalive: false,
    sign_in: SignInCheck {
        script: "none",
        args: &[],
        reply: SignInReply::JsonLoggedIn,
    },
    cli_logout: &[],
};

const PIECES: usize = 2_000;

fn id() -> SubagentId {
    SubagentId::new("chat", "a")
}

/// Has one subagent that writes without a break, also between turns.
struct Writer;

impl AgentDriver for Writer {
    fn run(
        &self,
        _: Profile,
        _: SessionPlan,
        _commands: mpsc::Receiver<Command>,
        events: mpsc::Sender<Event>,
    ) -> BoxFuture<'static, Result<()>> {
        Box::pin(async move {
            let ready = Ready {
                session: "chat".into(),
                resumed: false,
                images: false,
                options: SessionOptions::default(),
            };
            events.send(Event::Ready(ready)).await?;
            let mut child = Subagent {
                id: id(),
                parent: None,
                run: None,
                tool: None,
                title: None,
                description: None,
                model: None,
                effort: None,
                state: SubagentState::Running,
                error: None,
                can_stop: false,
            };
            events.send(Event::Subagent(child.clone())).await?;
            for piece in 0..PIECES {
                let did = match piece % 10 {
                    0 => SubagentActivity::Tool(ToolCall {
                        id: piece.to_string(),
                        ..ToolCall::default()
                    }),
                    _ => SubagentActivity::Text(format!("{piece} ")),
                };
                events.send(Event::SubagentActivity(id(), did)).await?;
                if piece % 100 == 0 {
                    tokio::time::sleep(Duration::from_millis(1)).await;
                }
            }
            child.state = SubagentState::Idle(Some(AgentOutcome::Completed));
            events.send(Event::Subagent(child)).await?;
            std::future::pending().await
        })
    }
}

/// What the window has of the conversation.
#[derive(Clone, Debug, Default, PartialEq)]
struct Shown {
    answer: String,
    tools: Vec<String>,
}

#[tokio::test(flavor = "multi_thread")]
async fn a_conversation_read_at_any_time_goes_on_where_it_ends() {
    let engine = EngineHandle::new(
        Handle::current(),
        Arc::new(Writer),
        Arc::new(MemoryStore::default()),
    );
    let thread = EngineHandle::new_thread_id();
    let plan = SessionPlan {
        workdir: Workdir::Scratch(thread),
        resume: None,
        picks: Picks::default(),
    };
    let (mut session, mut events) = engine.connect(thread, PROFILE, plan);
    // Windows opened one after another; each waits for its own answer.
    let mut waiting = 0;
    let mut open: Vec<Shown> = Vec::new();
    let mut told = 0;
    loop {
        let event = events.recv().await.expect("a live session");
        assert!(session.apply(&event));
        match event {
            Event::SubagentActivity(_, did) => {
                for shown in &mut open {
                    match &did {
                        SubagentActivity::Text(text) => shown.answer.push_str(text),
                        SubagentActivity::Tool(call) => shown.tools.push(call.id.clone()),
                        _ => {}
                    }
                }
                told += 1;
                if told % 50 == 0 {
                    session.read_subagent(id()).unwrap();
                    waiting += 1;
                }
            }
            Event::SubagentRead(of, read) => {
                assert_eq!(of, id());
                let history = read.unwrap().expect("a known subagent");
                let tools = history.tools.iter().map(|tool| tool.call.id.clone());
                open.push(Shown {
                    tools: tools.collect(),
                    answer: history.answer,
                });
                waiting -= 1;
            }
            _ => {}
        }
        if told == PIECES && waiting == 0 {
            break;
        }
    }
    assert_eq!(open.len(), PIECES / 50);
    let all = (0..PIECES).filter(|piece| piece % 10 != 0);
    let whole = Shown {
        answer: all.map(|piece| format!("{piece} ")).collect(),
        tools: (0..PIECES).step_by(10).map(|p| p.to_string()).collect(),
    };
    for shown in open {
        assert!(shown == whole, "something is missing or twice");
    }
    // One nobody has named is not there, and the session goes on.
    let unknown = SubagentId::new("chat", "b");
    session.read_subagent(unknown.clone()).unwrap();
    loop {
        if let Event::SubagentRead(of, read) = events.recv().await.expect("a live session") {
            assert_eq!((of, read), (unknown, Ok(None)));
            break;
        }
    }
}
