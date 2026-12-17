//! AGT-17b: the conversations of subagents, in the store and through the
//! engine with a scripted agent. No accounts and no agent programs.
use anyhow::Result;
use bc_core::{AgentOutcome, RunId, RunStatus, ThreadId};
use bc_engine::{
    AgentDriver, Change, Command, EngineHandle, Event, MemoryStore, Peer, PermissionKind,
    PermissionOption, PermissionRequest, Picks, Profile, Ready, SessionOptions, SessionPlan,
    SignInCheck, SignInReply, StateStore, Subagent, SubagentActivity, SubagentEntry,
    SubagentHistory, SubagentId, SubagentMessage, SubagentState, ThreadInfo, ToolCall, ToolContent,
    ToolKind, ToolStatus, Workdir,
};
use bc_store::SqliteStore;
use futures::{executor::block_on, future::BoxFuture};
use std::{
    io::{BufRead as _, BufReader},
    path::Path,
    process::Stdio,
    sync::Arc,
    time::{Duration, Instant},
};
use tokio::sync::mpsc;

const CHAT: ThreadId = ThreadId(1);

fn block<T>(future: BoxFuture<'static, Result<T>>) -> T {
    block_on(future).unwrap()
}

fn id(name: &str) -> SubagentId {
    SubagentId::new("chat", name)
}

fn subagent(name: &str, parent: Option<&str>, state: SubagentState) -> Subagent {
    Subagent {
        id: id(name),
        parent: parent.map(id),
        run: Some(RunId(10)),
        tool: Some("spawn".into()),
        title: Some(name.into()),
        description: Some("Looks around".into()),
        model: Some("Opus".into()),
        effort: Some("High".into()),
        state,
        error: None,
        can_stop: true,
    }
}

/// What the agent says of a subagent while it loads a conversation.
fn named(name: &str) -> Subagent {
    Subagent {
        run: None,
        tool: None,
        description: None,
        model: None,
        effort: None,
        can_stop: false,
        ..subagent(name, None, SubagentState::Unconfirmed)
    }
}

fn reported(subagent: Subagent, at: i64) -> Change {
    Change::Subagent {
        thread: CHAT,
        subagent: Box::new(subagent),
        at,
    }
}

fn entries(name: &str, entries: Vec<SubagentEntry>, at: i64) -> Change {
    Change::SubagentEntries {
        thread: CHAT,
        subagent: id(name),
        entries,
        at,
    }
}

fn text(text: &str) -> SubagentEntry {
    SubagentEntry::Did(SubagentActivity::Text(text.into()))
}

fn thought(block: u32, text: &str) -> SubagentEntry {
    SubagentEntry::Did(SubagentActivity::Thought(block, text.into()))
}

fn message(name: &str, peer: Option<Peer>, text: &str) -> SubagentEntry {
    SubagentEntry::Did(SubagentActivity::Message(SubagentMessage {
        id: name.into(),
        sent: peer.is_none(),
        peer,
        text: text.into(),
    }))
}

fn call(status: ToolStatus, content: Vec<ToolContent>) -> ToolCall {
    ToolCall {
        id: "tool".into(),
        kind: ToolKind::Edit,
        status,
        title: "Edit ą.rs".into(),
        content,
    }
}

fn tool(call: ToolCall) -> SubagentEntry {
    SubagentEntry::Did(SubagentActivity::Tool(call))
}

fn started(prompt: &str) -> Change {
    Change::StartRun {
        thread: Box::new(ThreadInfo {
            id: CHAT,
            profile: "Claude Code".into(),
            title: prompt.into(),
            name: None,
            pinned: None,
            updated_at: 1,
            project: None,
            agent_session: None,
            context: None,
            picks: Picks::default(),
        }),
        run: RunId(10),
        prompt: prompt.into(),
        attachments: Vec::new(),
    }
}

/// A conversation with everything in it, one commit after another.
fn conversation() -> Vec<Vec<Change>> {
    let diff = ToolContent::Diff {
        path: "ą.rs".into(),
        old: Some("a".into()),
        new: "b".into(),
    };
    let asked = |id, title: &str, question| SubagentEntry::Asked {
        run: RunId(10),
        id,
        title: title.into(),
        question,
    };
    let answered = |id, label: &str| SubagentEntry::Answered {
        run: RunId(10),
        id,
        choice: Some((label.into(), true)),
    };
    let main = Some(Peer::Main);
    vec![
        // Can be named before the chat is stored.
        vec![reported(subagent("a", None, SubagentState::Running), 100)],
        vec![started("Ask the helpers")],
        vec![entries(
            "a",
            vec![
                message("task", main.clone(), "Find"),
                thought(0, "Hm"),
                text("Zażółć "),
                tool(call(ToolStatus::Running, vec![diff])),
                thought(1, "so"),
                text("gęślą"),
            ],
            110,
        )],
        vec![
            entries(
                "a",
                vec![
                    thought(1, " far"),
                    message("task", main, "Find the bug"),
                    message("b", Some(Peer::Subagent(id("a1"))), "Look"),
                    message("note", None, ""),
                    asked(1, "Run `cargo test`", false),
                    asked(2, "Which cache?", true),
                    asked(3, "Run `rm`", false),
                ],
                120,
            ),
            reported(subagent("a1", Some("a"), SubagentState::Waiting), 120),
        ],
        vec![entries(
            "a",
            vec![
                answered(1, "Allow"),
                answered(2, "Cache: Redis"),
                // The first update after a load: an id and a state.
                tool(ToolCall {
                    id: "tool".into(),
                    status: ToolStatus::Done,
                    ..ToolCall::default()
                }),
                text(" jaźń\n"),
            ],
            130,
        )],
    ]
}

async fn all(store: &dyn StateStore) -> Vec<SubagentHistory> {
    let mut all = Vec::new();
    for known in store.subagents(CHAT).await.unwrap() {
        let history = store.subagent_history(CHAT, known.info.id.clone());
        let history = history.await.unwrap().unwrap();
        assert_eq!(history.subagent, known, "the list and the conversation");
        all.push(history);
    }
    all
}

#[test]
fn a_conversation_survives_a_restart_and_both_stores_agree() {
    let dir = tempfile::tempdir().unwrap();
    let store = SqliteStore::open(dir.path()).unwrap();
    let memory = MemoryStore::default();
    for changes in conversation() {
        block(store.commit(changes.clone()));
        block(memory.commit(changes));
    }
    let history = block_on(all(&store));
    assert_eq!(history, block_on(all(&memory)));
    let a = &history[0];
    assert_eq!(a.answer, "Zażółć gęślą jaźń\n");
    assert!(!a.subagent.info.can_stop, "only the session can say so");
    assert_eq!(a.subagent.started_at, Some(100));
    assert_eq!((a.subagent.ended_at, a.subagent.thoughts), (None, 2));
    assert_eq!(a.messages[0].message.text, "Find the bug");
    assert_eq!(a.messages[1].message.peer, Some(Peer::Subagent(id("a1"))));
    assert_eq!(a.thoughts[1].text, "so far");
    // In bytes. The tool and the reasoning after it are at the same one.
    let at = "Zażółć ".len();
    assert_eq!((a.tools[0].place.at, a.thoughts[1].place.at), (at, at));
    assert!(a.tools[0].place < a.thoughts[1].place);
    assert_eq!(a.messages[0].place.at, 0);
    assert_eq!(a.tools[0].call.title, "Edit ą.rs");
    assert_eq!(a.tools[0].call.kind, ToolKind::Edit);
    assert_eq!(a.tools[0].call.status, ToolStatus::Done);
    assert_eq!(a.tools[0].call.content.len(), 1);
    let requests = a.requests.iter().map(|asked| &asked.request);
    let choices: Vec<_> = requests.map(|request| request.choice.clone()).collect();
    assert_eq!(
        choices,
        [
            Some(("Allow".into(), true)),
            Some(("Cache: Redis".into(), true)),
            None
        ]
    );
    assert!(a.requests[1].request.question);
    let a1 = &history[1].subagent.info;
    assert_eq!(a1.parent, Some(id("a")));
    assert_eq!(
        (a1.run, a1.tool.as_deref()),
        (Some(RunId(10)), Some("spawn"))
    );

    // Both were at work, and nothing says how far they came after that.
    drop(store);
    let store = SqliteStore::open(dir.path()).unwrap();
    block(memory.commit(vec![Change::InterruptSubagents(CHAT)]));
    let restored = block_on(all(&store));
    assert_eq!(restored, block_on(all(&memory)));
    for (known, seen) in restored.iter().zip([130, 120]) {
        assert_eq!(known.subagent.info.state, SubagentState::Interrupted);
        assert_eq!(known.subagent.ended_at, Some(seen));
    }
    assert_eq!(restored[0].answer, a.answer);
}

#[test]
fn naming_a_subagent_again_keeps_its_origin_and_result() {
    let dir = tempfile::tempdir().unwrap();
    let store = SqliteStore::open(dir.path()).unwrap();
    let memory = MemoryStore::default();
    let failed = Subagent {
        error: Some("Refused".into()),
        ..subagent("a", None, SubagentState::Idle(Some(AgentOutcome::Failed)))
    };
    let later = Subagent {
        run: Some(RunId(11)),
        tool: Some("wait".into()),
        title: Some("Renamed".into()),
        ..subagent("a", None, SubagentState::Running)
    };
    let both = |change: Change| {
        block(store.commit(vec![change.clone()]));
        block(memory.commit(vec![change]));
        let mut known = block(store.subagents(CHAT));
        assert_eq!(known, block(memory.subagents(CHAT)));
        assert_eq!(known.len(), 1, "no duplicates");
        known.remove(0)
    };
    both(reported(subagent("a", None, SubagentState::Running), 1));
    let ended = both(reported(failed, 5));
    assert_eq!((ended.started_at, ended.ended_at), (Some(1), Some(5)));
    for at in [6, 7] {
        let known = both(reported(named("a"), at));
        assert_eq!(known, ended, "a load says nothing new");
    }
    let known = both(reported(later, 8));
    assert_eq!((known.started_at, known.ended_at), (Some(8), None));
    assert_eq!(known.info.run, Some(RunId(10)));
    assert_eq!(known.info.tool.as_deref(), Some("spawn"));
    assert_eq!(known.info.title.as_deref(), Some("Renamed"));
    assert_eq!(known.info.state, SubagentState::Running);
    assert_eq!(known.info.error, None);
    // Stopped, and the agent has not said what became of it.
    let known = both(reported(named("a"), 9));
    assert_eq!(known.info.state, SubagentState::Unconfirmed);
    assert_eq!(known.ended_at, Some(9));
    // The same id in another chat is another subagent.
    both(Change::Subagent {
        thread: ThreadId(2),
        subagent: Box::new(named("a")),
        at: 10,
    });
    let unknown = entries("b", vec![text("?")], 11);
    assert!(block_on(store.commit(vec![unknown.clone()])).is_err());
    assert!(block_on(memory.commit(vec![unknown])).is_err());
}

#[test]
fn conversations_and_replays_are_kept_apart_in_both_stores() {
    let dir = tempfile::tempdir().unwrap();
    let store = SqliteStore::open(dir.path()).unwrap();
    let memory = MemoryStore::default();
    let commit = |change: Change| {
        block(store.commit(vec![change.clone()]));
        block(memory.commit(vec![change]));
        let known = block_on(all(&store));
        assert_eq!(known, block_on(all(&memory)));
        known
    };
    let new = SubagentId::new("new", "a");
    let running = subagent("a", None, SubagentState::Running);
    commit(reported(running.clone(), 1));
    commit(entries("a", vec![text("old")], 2));
    commit(reported(
        Subagent {
            id: new.clone(),
            parent: Some(SubagentId::new("new", "p")),
            ..running
        },
        3,
    ));
    let peer = Some(Peer::Subagent(SubagentId::new("new", "p")));
    let known = commit(Change::SubagentEntries {
        thread: CHAT,
        subagent: new.clone(),
        entries: vec![text("new"), message("m", peer.clone(), "Look")],
        at: 4,
    });
    assert_eq!((&*known[0].answer, &*known[1].answer), ("old", "new"));
    assert_eq!(known[1].messages[0].message.peer, peer);

    let replay = |entries| Change::SubagentReplay {
        thread: CHAT,
        subagent: new.clone(),
        entries,
        at: 5,
    };
    let done = call(ToolStatus::Done, vec![ToolContent::Text("ok".into())]);
    for told in ["first", "second"] {
        let told = vec![text(told), thought(0, "Hm"), tool(done.clone())];
        commit(replay(told));
    }
    let known = commit(replay(vec![text("third"), tool(done.clone())]));
    assert_eq!(known.len(), 2, "it is no subagent of its own");
    assert_eq!((&known[0].apart, &*known[1].answer), (&None, "new"));
    let apart = known[1].apart.as_ref().unwrap();
    assert_eq!((&*apart.answer, apart.thoughts.len()), ("third", 0));
    assert_eq!(apart.tools[0].call, done);
    // One item, also when the other account has the same id.
    for store in [&store as &dyn StateStore, &memory] {
        let tool = store.subagent_tool(CHAT, new.clone(), "tool".into());
        assert_eq!(block(tool), None);
        let message = store.subagent_message(CHAT, new.clone(), "m".into());
        assert_eq!(block(message).unwrap().text, "Look");
        let other = store.subagent_message(CHAT, id("a"), "m".into());
        assert_eq!(block(other), None);
    }
    assert_eq!(commit(replay(Vec::new()))[1].apart, None);
}

#[test]
fn only_work_without_an_end_is_interrupted() {
    let dir = tempfile::tempdir().unwrap();
    let store = SqliteStore::open(dir.path()).unwrap();
    let memory = MemoryStore::default();
    let stopped = |name| subagent(name, None, SubagentState::Unconfirmed);
    for change in [
        reported(subagent("stopped", None, SubagentState::Running), 1),
        reported(stopped("stopped"), 2),
        entries("stopped", vec![text("late")], 3),
        reported(subagent("waiting", None, SubagentState::Waiting), 4),
        reported(stopped("named"), 5),
        reported(subagent("idle", None, SubagentState::Idle(None)), 6),
    ] {
        block(store.commit(vec![change.clone()]));
        block(memory.commit(vec![change]));
    }
    drop(store);
    let store = SqliteStore::open(dir.path()).unwrap();
    block(memory.commit(vec![Change::InterruptSubagents(CHAT)]));
    let known = block(store.subagents(CHAT));
    assert_eq!(known, block(memory.subagents(CHAT)));
    let ends: Vec<_> = known.iter().map(|k| (k.info.state, k.ended_at)).collect();
    assert_eq!(
        ends,
        [
            (SubagentState::Interrupted, Some(2)),
            (SubagentState::Interrupted, Some(4)),
            (SubagentState::Unconfirmed, None),
            (SubagentState::Idle(None), None),
        ]
    );
}

#[test]
fn lists_and_searches_of_chats_leave_subagents_out() {
    let dir = tempfile::tempdir().unwrap();
    let store = SqliteStore::open(dir.path()).unwrap();
    for changes in conversation() {
        block(store.commit(changes));
    }
    block(store.commit(vec![
        Change::AppendText {
            run: RunId(10),
            text: "The helpers are done".into(),
        },
        Change::FinishRun {
            run: RunId(10),
            status: RunStatus::Finished(AgentOutcome::Completed),
            at: 200,
        },
    ]));
    assert_eq!(block(store.threads()).len(), 1);
    assert_eq!(block(store.history(CHAT)).len(), 1);
    assert_eq!(block(store.prompts(CHAT)), ["Ask the helpers"]);
    assert_eq!(block(store.search("helpers".into())).len(), 1);
    for word in ["gęślą", "bug", "far", "cargo"] {
        assert!(block(store.search(word.into())).is_empty(), "{word}");
        assert!(block(store.find(CHAT, vec![word.into()])).is_empty());
    }
}

/// An agent that does what the function says.
struct Script<F>(F);

impl<F> AgentDriver for Script<F>
where
    F: Fn(mpsc::Receiver<Command>, mpsc::Sender<Event>) -> BoxFuture<'static, Result<()>>
        + Send
        + Sync,
{
    fn run(
        &self,
        _: Profile,
        _: SessionPlan,
        commands: mpsc::Receiver<Command>,
        events: mpsc::Sender<Event>,
    ) -> BoxFuture<'static, Result<()>> {
        (self.0)(commands, events)
    }
}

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

/// Opens the session and returns the turn of the first prompt.
async fn first_turn(commands: &mut mpsc::Receiver<Command>, events: &mpsc::Sender<Event>) -> RunId {
    let ready = Ready {
        session: "chat".into(),
        resumed: false,
        images: false,
        options: SessionOptions::default(),
    };
    events.send(Event::Ready(ready)).await.unwrap();
    let Some(Command::Prompt(prompt)) = commands.recv().await else {
        panic!("no prompt");
    };
    events.send(Event::Started(prompt.id)).await.unwrap();
    prompt.id
}

fn open(
    store: Arc<SqliteStore>,
    driver: impl AgentDriver + 'static,
) -> (bc_engine::Session, mpsc::Receiver<Event>) {
    let engine = EngineHandle::new(tokio::runtime::Handle::current(), Arc::new(driver), store);
    let plan = SessionPlan {
        workdir: Workdir::Scratch(CHAT),
        resume: None,
        picks: Picks::default(),
    };
    engine.connect(CHAT, PROFILE, plan)
}

const KILLED: &str = "BC_TEST_KILLED_DIR";

/// A subagent that asks for permission while its command runs, and talks on.
async fn endless(mut commands: mpsc::Receiver<Command>, events: mpsc::Sender<Event>) -> Result<()> {
    let run = first_turn(&mut commands, &events).await;
    let half = vec![ToolContent::Text("half".into())];
    let allow = PermissionOption {
        id: "allow".into(),
        label: "Allow".into(),
        kind: PermissionKind::AllowOnce,
    };
    let (request, _answer) = PermissionRequest::new(1, "Run".into(), vec![allow]);
    let half = SubagentActivity::Tool(call(ToolStatus::Running, half));
    for event in [
        Event::Subagent(subagent("done", None, SubagentState::Idle(None))),
        Event::Subagent(subagent("stopped", None, SubagentState::Running)),
        Event::Subagent(subagent("stopped", None, SubagentState::Unconfirmed)),
        Event::Subagent(subagent("named", None, SubagentState::Unconfirmed)),
        Event::Subagent(subagent("a", None, SubagentState::Running)),
        Event::SubagentActivity(id("a"), half),
        Event::PermissionRequested(run, request.from_subagent(Some(id("a")))),
    ] {
        events.send(event).await?;
    }
    loop {
        let more = SubagentActivity::Text("word ".into());
        events.send(Event::SubagentActivity(id("a"), more)).await?;
        tokio::time::sleep(Duration::from_millis(1)).await;
    }
}

/// Run by the test below in a process of its own, which is killed.
#[test]
#[ignore = "started by a_killed_process_leaves_its_subagents_interrupted"]
fn a_process_to_be_killed() {
    let Some(dir) = std::env::var_os(KILLED) else {
        return;
    };
    // A regression that prevents the first flush must not leave the parent
    // waiting on stdout forever. This watchdog runs only in the test child.
    std::thread::spawn(|| {
        std::thread::sleep(Duration::from_secs(30));
        std::process::exit(1);
    });
    let runtime = tokio::runtime::Runtime::new().unwrap();
    runtime.block_on(async {
        let store = Arc::new(SqliteStore::open(Path::new(&dir)).unwrap());
        let script = Script(|commands, events| Box::pin(endless(commands, events)) as _);
        let (mut session, mut events) = open(store.clone(), script);
        session.send("go".into()).unwrap();
        while events.recv().await.is_some() {
            let known = store.subagent_history(CHAT, id("a")).await.unwrap();
            if known.is_some_and(|known| known.answer.len() > 20) {
                println!("at work");
            }
        }
    });
}

#[test]
fn a_killed_process_leaves_its_subagents_interrupted() {
    let dir = tempfile::tempdir().unwrap();
    let mut process = std::process::Command::new(std::env::current_exe().unwrap())
        .args(["a_process_to_be_killed", "--exact", "--ignored"])
        .arg("--nocapture")
        .env(KILLED, dir.path())
        .stdout(Stdio::piped())
        .spawn()
        .unwrap();
    let mut lines = BufReader::new(process.stdout.take().unwrap()).lines();
    let at_work = lines.any(|line| line.is_ok_and(|line| line.contains("at work")));
    process.kill().unwrap();
    process.wait().unwrap();
    assert!(at_work, "it ended by itself");

    let store = SqliteStore::open(dir.path()).unwrap();
    let known = block(store.subagents(CHAT));
    let states: Vec<_> = known.iter().map(|known| known.info.state).collect();
    assert_eq!(
        states,
        [
            SubagentState::Idle(None),
            SubagentState::Interrupted,
            SubagentState::Unconfirmed,
            SubagentState::Interrupted,
        ]
    );
    let a = block(store.subagent_history(CHAT, id("a"))).unwrap();
    assert!(a.subagent.started_at <= a.subagent.ended_at);
    assert!(a.answer.starts_with("word word"));
    assert_eq!(a.tools[0].call.status, ToolStatus::Failed);
    assert_eq!(a.tools[0].call.content, [ToolContent::Text("half".into())]);
    assert_eq!(a.requests[0].request.choice, None);
    assert_eq!(block(store.history(CHAT))[0].status, RunStatus::Interrupted);
}

/// The window has to learn of it, and the state of the work still has to end.
#[tokio::test]
async fn an_agent_lost_while_the_store_refuses_text_is_still_interrupted() {
    let dir = tempfile::tempdir().unwrap();
    let store = Arc::new(SqliteStore::open(dir.path()).unwrap());
    let database = dir.path().join("state.db");
    let reader = store.clone();
    let script = Script(move |mut commands, events| {
        let (database, store) = (database.clone(), reader.clone());
        Box::pin(async move {
            first_turn(&mut commands, &events).await;
            let say =
                |text: &str| Event::SubagentActivity(id("a"), SubagentActivity::Text(text.into()));
            let new = subagent("a", None, SubagentState::Running);
            events.send(Event::Subagent(new)).await?;
            events.send(say("stored")).await?;
            while store
                .subagent_history(CHAT, id("a"))
                .await?
                .is_none_or(|a| a.answer.is_empty())
            {
                tokio::time::sleep(Duration::from_millis(5)).await;
            }
            rusqlite::Connection::open(database)?.execute_batch(
                "CREATE TRIGGER full BEFORE UPDATE OF answer ON subagents
                 BEGIN SELECT RAISE(ABORT, 'disk full'); END;",
            )?;
            events.send(say(" and lost")).await?;
            Ok(())
        }) as _
    });
    let (mut session, mut events) = open(store.clone(), script);
    session.send("go".into()).unwrap();
    let reason = loop {
        if let Event::Disconnected(reason) = events.recv().await.unwrap() {
            break reason;
        }
    };
    assert!(reason.contains("disk full"), "{reason}");
    let a = all(&*store).await.remove(0);
    assert_eq!(a.answer, "stored");
    assert_eq!(a.subagent.info.state, SubagentState::Interrupted);
}

/// What a load tells, through the engine into the database.
#[tokio::test]
async fn a_replay_fills_an_empty_database_once() {
    let dir = tempfile::tempdir().unwrap();
    let store = Arc::new(SqliteStore::open(dir.path()).unwrap());
    let done = call(ToolStatus::Done, vec![ToolContent::Text("ok".into())]);
    let replay = vec![
        message("task", Some(Peer::Main), "Find"),
        thought(0, "Hm"),
        text("Zażółć"),
        tool(done),
        text("\n\ngęślą"),
    ];
    let mut first = None;
    for load in 0..3 {
        let replay = replay.clone();
        let script = Script(move |mut commands, events: mpsc::Sender<Event>| {
            let replay = replay.clone();
            Box::pin(async move {
                events.send(Event::Subagent(named("a"))).await?;
                let told = Event::SubagentReplayed(id("a"), replay);
                events.send(told).await?;
                first_turn(&mut commands, &events).await;
                Ok(())
            }) as _
        });
        let (session, mut events) = open(store.clone(), script);
        let mut news = 0;
        loop {
            match events.recv().await.unwrap() {
                Event::SubagentReplayed(_, told) => {
                    assert!(told.is_empty());
                    news += 1;
                }
                Event::Ready(_) => break,
                _ => {}
            }
        }
        drop(session);
        assert_eq!(news, usize::from(load == 0), "only the first tells news");
        let known = all(&*store).await.remove(0);
        assert_eq!(known.answer, "Zażółć\n\ngęślą");
        assert_eq!(known.tools[0].place.at, "Zażółć".len());
        assert_eq!(*first.get_or_insert(known.clone()), known);
    }
}

const PIECES: usize = 5_000;
const STEPS: usize = 100;

/// Writes text, now and then a big state of a tool call, and rarely waits for
/// the user, which is stored at once.
async fn author(name: String, events: mpsc::Sender<Event>) {
    let new = Event::Subagent(subagent(&name, None, SubagentState::Running));
    events.send(new).await.unwrap();
    for piece in 0..PIECES {
        let pause = piece % 10 == 0;
        let what = if pause {
            SubagentActivity::Tool(ToolCall {
                id: format!("t{}", piece / 500),
                ..call(
                    ToolStatus::Running,
                    vec![ToolContent::Text("x".repeat(8_000))],
                )
            })
        } else {
            SubagentActivity::Text(format!("{piece} "))
        };
        events
            .send(Event::SubagentActivity(id(&name), what))
            .await
            .unwrap();
        if piece % 100 == 50 {
            for state in [SubagentState::Waiting, SubagentState::Running] {
                let changed = Event::Subagent(subagent(&name, None, state));
                events.send(changed).await.unwrap();
            }
        }
        if pause {
            tokio::time::sleep(Duration::from_millis(2)).await;
        }
    }
}

/// How long the parent waits for each of its tool calls to be stored and
/// shown while this many subagents write.
async fn waits(authors: usize) -> Vec<Duration> {
    let dir = tempfile::tempdir().unwrap();
    let store = Arc::new(SqliteStore::open(dir.path()).unwrap());
    let clock = Instant::now();
    let script = Script(move |mut commands, events| {
        Box::pin(async move {
            let run = first_turn(&mut commands, &events).await;
            let writers: Vec<_> = (0..authors)
                .map(|n| tokio::spawn(author(format!("a{n}"), events.clone())))
                .collect();
            let mut together = 0;
            for step in 0..STEPS {
                tokio::time::sleep(Duration::from_millis(10)).await;
                together += usize::from(writers.iter().any(|writer| !writer.is_finished()));
                let call = ToolCall {
                    id: step.to_string(),
                    title: clock.elapsed().as_micros().to_string(),
                    ..ToolCall::default()
                };
                events.send(Event::Tool(run, call)).await?;
            }
            assert!(authors == 0 || together > STEPS / 2, "nothing was measured");
            for writer in writers {
                writer.await?;
            }
            let end = Event::Finished(run, AgentOutcome::Completed);
            events.send(end).await?;
            std::future::pending().await
        }) as _
    });
    let (mut session, mut events) = open(store.clone(), script);
    session.send("go".into()).unwrap();
    let mut waits = Vec::new();
    loop {
        match events.recv().await.unwrap() {
            Event::Tool(_, call) => {
                let sent = Duration::from_micros(call.title.parse().unwrap());
                waits.push(clock.elapsed() - sent);
            }
            Event::Finished(..) => break,
            Event::Disconnected(reason) => panic!("{reason}"),
            _ => {}
        }
    }
    assert_eq!(store.history(CHAT).await.unwrap()[0].tools.len(), STEPS);
    // Closing the chat stores what is still on its way.
    drop((session, events));
    let pieces = (0..PIECES).filter(|piece| piece % 10 != 0);
    let pieces: String = pieces.map(|piece| format!("{piece} ")).collect();
    let deadline = Instant::now() + Duration::from_secs(10);
    // Close can commit between the list and the individual reads in all().
    // Compare them only once the interruption has been committed.
    loop {
        let rows = store.subagents(CHAT).await.unwrap();
        if rows.len() == authors
            && rows
                .iter()
                .all(|row| row.info.state == SubagentState::Interrupted)
        {
            break;
        }
        assert!(Instant::now() < deadline, "the end was not stored");
        tokio::time::sleep(Duration::from_millis(5)).await;
    }
    let known = all(&*store).await;
    assert_eq!(known.len(), authors);
    for known in known {
        assert!(known.answer == pieces, "lost or repeated text");
        assert_eq!(known.tools.len(), PIECES / 500);
    }
    waits.sort();
    waits
}

#[tokio::test(flavor = "multi_thread")]
async fn ten_writing_subagents_do_not_hold_up_their_parent() {
    for authors in [0, 10] {
        let started = Instant::now();
        let waits = waits(authors).await;
        let (median, high) = (waits[STEPS / 2], waits[STEPS * 95 / 100]);
        println!(
            "{authors} subagents: the parent waits {median:?}, 95% {high:?}, at most {:?}; \
             all in {:?}",
            waits[STEPS - 1],
            started.elapsed()
        );
        // Far from what is measured, for a busy machine.
        assert!(median < Duration::from_millis(250), "{waits:?}");
        assert!(high < Duration::from_secs(1), "{waits:?}");
    }
}
