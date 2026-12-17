//! AGT-17a: subagents as sessions of their own.
use super::*;
use bc_engine::{
    Peer, Subagent, SubagentActivity as Activity, SubagentId, SubagentMessage, SubagentState,
};

fn id(name: &str) -> SubagentId {
    SubagentId(name.into())
}

impl TestChat {
    async fn update(&mut self, session: &str, update: Value) {
        self.send(json!({"jsonrpc":"2.0","method":"session/update",
            "params":{"sessionId":session,"update":update}}))
            .await;
    }

    /// `subagent_update` of `child` with these fields.
    async fn report(&mut self, parent: &str, child: &str, mut fields: Value) {
        fields["sessionUpdate"] = json!("subagent_update");
        fields["sessionId"] = json!(child);
        self.update(parent, fields).await;
    }

    async fn say(&mut self, session: &str, text: &str) {
        self.update(
            session,
            json!({"sessionUpdate":"agent_message_chunk",
                "content":{"type":"text","text":text}}),
        )
        .await;
    }

    async fn subagent(&mut self) -> Subagent {
        match self.event().await {
            Event::Subagent(subagent) => subagent,
            other => panic!("expected a subagent, got {other:?}"),
        }
    }

    async fn activity(&mut self, child: &str) -> Activity {
        match self.event().await {
            Event::SubagentActivity(of, activity) if of == id(child) => activity,
            other => panic!("expected activity of {child}, got {other:?}"),
        }
    }

    /// Announces a working subagent that can be stopped.
    async fn started(&mut self, parent: &str, child: &str) -> Subagent {
        let fields =
            json!({"title":child,"capabilities":{"cancel":{}},"state":{"state":"running"}});
        self.report(parent, child, fields).await;
        self.subagent().await
    }

    async fn ended(&mut self, parent: &str, child: &str, reason: &str) -> Subagent {
        let state = json!({"state":{"state":"idle","stopReason":reason}});
        self.report(parent, child, state).await;
        self.subagent().await
    }

    async fn request_in(&mut self, session: &str, method: &str, mut params: Value) -> Value {
        params["sessionId"] = json!(session);
        self.send(json!({"jsonrpc":"2.0","id":98,"method":method,"params":params}))
            .await;
        let reply = self.read().await;
        assert_eq!(reply["id"], 98, "{reply}");
        reply
    }

    async fn outcome(&mut self, rpc: u64) -> Value {
        let reply = self.read().await;
        assert_eq!(reply["id"], rpc, "{reply}");
        reply["result"]["outcome"].clone()
    }
}

fn idle(outcome: AgentOutcome) -> SubagentState {
    SubagentState::Idle(Some(outcome))
}

fn message(text: &str) -> Value {
    json!({"sessionUpdate":"session_message","messageId":"task","senderSessionId":"chat",
        "recipientSessionId":"a","content":[{"type":"text","text":text}]})
}

#[tokio::test]
async fn three_at_once_keep_their_own_conversations() {
    let mut chat = TestChat::new();
    let prompt = start_turn(&mut chat).await;
    let run = chat.session.current().unwrap().id;
    chat.say("chat", "Before").await;
    assert_eq!(text(&mut chat).await, "Before");
    for name in ["a", "b", "c"] {
        let one = chat.started("chat", name).await;
        assert_eq!((one.id, one.parent, one.run), (id(name), None, Some(run)));
        assert_eq!(one.title.as_deref(), Some(name));
        assert!(one.can_stop && one.state == SubagentState::Running);
    }
    // The same ids of tools and messages in every session, interleaved.
    for status in ["in_progress", "completed"] {
        for name in ["a", "b", "c"] {
            chat.say(name, &format!("{name} {status}")).await;
            let Activity::Text(said) = chat.activity(name).await else {
                panic!("expected text");
            };
            assert_eq!(said.trim_start(), format!("{name} {status}"));
            let call = json!({"sessionUpdate":"tool_call","toolCallId":"t1",
                "title":name,"kind":"execute","status":status});
            chat.update(name, call).await;
            assert!(matches!(chat.activity(name).await,
                Activity::Tool(call) if call.title == name && call.id == "t1"));
        }
    }
    chat.update(
        "b",
        json!({"sessionUpdate":"agent_thought_chunk","content":{"type":"text","text":"Hm"}}),
    )
    .await;
    assert_eq!(chat.activity("b").await, Activity::Thought(0, "Hm".into()));
    for name in ["c", "a", "b"] {
        let done = chat.ended("chat", name, "end_turn").await;
        assert_eq!(done.state, idle(AgentOutcome::Completed));
    }
    chat.say("chat", "After").await;
    assert_eq!(text(&mut chat).await, "\n\nAfter");
    finish_turn(&mut chat, &prompt, "end_turn", AgentOutcome::Completed).await;
    let stored = chat.stored_run(run).await;
    assert_eq!(stored.answer, "Before\n\nAfter");
    assert!(stored.tools.is_empty() && stored.thoughts.is_empty());
}

#[tokio::test]
async fn a_task_and_the_subagents_own_messages_are_told_apart() {
    let mut chat = TestChat::new();
    start_turn(&mut chat).await;
    chat.started("chat", "a").await;
    chat.started("chat", "b").await;
    chat.update("a", message("Find the bug")).await;
    let mut task = SubagentMessage {
        id: "task".into(),
        sent: false,
        peer: Some(Peer::Main),
        text: "Find the bug".into(),
    };
    assert_eq!(chat.activity("a").await, Activity::Message(task.clone()));
    // A patch keeps what it does not name; a chunk adds to the same message.
    chat.update(
        "a",
        json!({"sessionUpdate":"session_message_chunk","messageId":"task",
            "content":{"type":"text","text":" in a.rs"}}),
    )
    .await;
    task.text = "Find the bug in a.rs".into();
    assert_eq!(chat.activity("a").await, Activity::Message(task));
    for (peer, known) in [("b", Some(Peer::Subagent(id("b")))), ("stranger", None)] {
        chat.update(
            "a",
            json!({"sessionUpdate":"session_message","messageId":peer,"senderSessionId":"a",
                "recipientSessionId":peer,"content":[{"type":"text","text":"Look"}]}),
        )
        .await;
        let sent = SubagentMessage {
            id: peer.into(),
            sent: true,
            peer: known,
            text: "Look".into(),
        };
        assert_eq!(chat.activity("a").await, Activity::Message(sent));
    }
}

#[tokio::test]
async fn a_subagent_of_a_subagent_is_linked_to_the_tool_that_started_it() {
    let mut chat = TestChat::new();
    let prompt = start_turn(&mut chat).await;
    let spawn = |child: &str| {
        json!({"sessionUpdate":"tool_call","toolCallId":"spawn","title":"Start","kind":"other",
            "status":"completed","content":[{"type":"session","sessionId":child}]})
    };
    chat.started("chat", "a").await;
    chat.update("chat", spawn("a")).await;
    assert_eq!(tool(&mut chat).await.id, "spawn");
    assert_eq!(chat.subagent().await.tool.as_deref(), Some("spawn"));
    // The tool can come first.
    chat.update("a", spawn("a1")).await;
    assert!(matches!(chat.activity("a").await, Activity::Tool(_)));
    let nested = chat.started("a", "a1").await;
    assert_eq!(nested.parent, Some(id("a")));
    assert_eq!(nested.tool.as_deref(), Some("spawn"));
    chat.say("a1", "Deep").await;
    assert_eq!(chat.activity("a1").await, Activity::Text("Deep".into()));
    // Nobody takes it over, and nobody is their own parent.
    for (parent, child) in [("chat", "a1"), ("a1", "a"), ("a1", "a1"), ("a", "chat")] {
        chat.report(parent, child, json!({"title":"stolen"})).await;
    }
    assert_eq!(
        chat.ended("a", "a1", "end_turn").await.title.as_deref(),
        Some("a1")
    );
    chat.ended("chat", "a", "end_turn").await;
    finish_turn(&mut chat, &prompt, "end_turn", AgentOutcome::Completed).await;
}

#[tokio::test]
async fn updates_that_overtake_the_announcement_wait_for_it() {
    let mut chat = TestChat::new();
    start_turn(&mut chat).await;
    chat.say("a1", "deep").await;
    chat.say("a", "one").await;
    chat.report("a", "a1", json!({"title":"nested"})).await;
    chat.say("a", " two").await;
    chat.say("nobody", "never shown").await;
    chat.report("chat", "a", json!({"title":"first"})).await;
    assert_eq!(chat.subagent().await.title.as_deref(), Some("first"));
    assert_eq!(chat.activity("a").await, Activity::Text("one".into()));
    let nested = chat.subagent().await;
    assert_eq!((nested.id, nested.parent), (id("a1"), Some(id("a"))));
    assert_eq!(nested.state, SubagentState::Unconfirmed);
    assert_eq!(chat.activity("a1").await, Activity::Text("deep".into()));
    assert_eq!(chat.activity("a").await, Activity::Text("\n\n two".into()));
    // What waits for an announcement that never comes is bounded.
    for n in 0..400 {
        chat.say("late", &format!("{n} ")).await;
    }
    chat.report("chat", "late", json!({})).await;
    chat.subagent().await;
    chat.say("chat", "end").await;
    let mut kept = 0;
    while let Event::SubagentActivity(..) = chat.event().await {
        kept += 1;
    }
    assert_eq!(kept, 255, "256 with the one of `nobody`");
}

#[tokio::test]
async fn a_subagent_asks_for_permission_and_answers() {
    let mut chat = TestChat::new();
    let prompt = start_turn(&mut chat).await;
    let run = chat.session.current().unwrap().id;
    chat.started("chat", "a").await;
    let call = json!({"sessionUpdate":"tool_call","toolCallId":"tool","title":"Run",
        "kind":"execute","status":"pending"});
    chat.update("a", call).await;
    chat.activity("a").await;
    ask_permission(&mut chat, 5, "a").await;
    // The request names the command, so the row in the subagent changes.
    assert!(matches!(chat.activity("a").await,
        Activity::Tool(call) if call.title == "Run `cargo test`"));
    let request = requested(&mut chat).await;
    assert_eq!(request.subagent, Some(id("a")));
    elicit(&mut chat, 6, "a", one_question()).await;
    let asked = question(&mut chat).await;
    assert_eq!(asked.subagent, Some(id("a")));
    // One of the main agent is not mixed with them.
    ask_permission(&mut chat, 7, "chat").await;
    let own = requested(&mut chat).await;
    assert_eq!(own.subagent, None);
    assert!(request.answer("allow"));
    assert_eq!(chat.outcome(5).await["optionId"], "allow");
    assert!(
        matches!(chat.event().await, Event::PermissionResolved(of, n, Some(_))
        if of == run && n == request.id)
    );
    assert!(asked.answer(answers([("question_0", Answer::Text("Redis".into()))])));
    assert_eq!(chat.read().await["result"]["action"], "accept");
    assert!(matches!(
        chat.event().await,
        Event::QuestionResolved(_, _, Some(_))
    ));
    assert!(own.answer("reject"));
    assert_eq!(chat.outcome(7).await["optionId"], "reject");
    chat.event().await;
    chat.ended("chat", "a", "end_turn").await;
    finish_turn(&mut chat, &prompt, "end_turn", AgentOutcome::Completed).await;
    let choices: Vec<_> = chat
        .stored_run(run)
        .await
        .permissions
        .into_iter()
        .map(|p| p.choice.unwrap())
        .collect();
    assert_eq!(
        choices,
        [
            ("Allow".into(), true),
            ("Cache: Redis".into(), true),
            ("Reject".into(), false)
        ]
    );
}

#[tokio::test]
async fn a_failed_subagent_says_why_and_the_turn_goes_on() {
    let mut chat = TestChat::new();
    let prompt = start_turn(&mut chat).await;
    chat.started("chat", "a").await;
    chat.report(
        "chat",
        "a",
        json!({"state":{"state":"idle","stopReason":"error","error":{"code":-32000,
            "message":"Refused with key sk-fake-0123","data":{"secret":"payload"}}}}),
    )
    .await;
    let failed = chat.subagent().await;
    assert_eq!(failed.state, idle(AgentOutcome::Failed));
    assert_eq!(failed.error.as_deref(), Some("Refused with key ***"));
    // Work on a new task replaces the old result.
    chat.report("chat", "a", json!({"state":{"state":"requires_action"}}))
        .await;
    let again = chat.subagent().await;
    assert_eq!((again.state, again.error), (SubagentState::Waiting, None));
    for state in [json!({"state":"unknown"}), json!({"state":"_resting"})] {
        chat.report("chat", "a", json!({"state":{"state":"running"}}))
            .await;
        chat.subagent().await;
        chat.report("chat", "a", json!({"state":state})).await;
        assert_eq!(chat.subagent().await.state, SubagentState::Unconfirmed);
    }
    let refused = chat.ended("chat", "a", "refusal").await;
    assert_eq!(refused.state, idle(AgentOutcome::Failed));
    finish_turn(&mut chat, &prompt, "end_turn", AgentOutcome::Completed).await;
}

#[tokio::test]
async fn one_subagent_can_be_stopped_during_the_turn() {
    let mut chat = TestChat::project_peer();
    let prompt = start_turn(&mut chat).await;
    for name in ["a", "b", "fixed"] {
        chat.started("chat", name).await;
    }
    chat.report("chat", "fixed", json!({"capabilities":{}}))
        .await;
    assert!(!chat.subagent().await.can_stop);
    ask_permission(&mut chat, 5, "a").await;
    let of_a = requested(&mut chat).await;
    ask_permission(&mut chat, 6, "b").await;
    let of_b = requested(&mut chat).await;
    // The agent does not let these be stopped, so it is not asked to.
    chat.session.stop_subagent(id("fixed")).unwrap();
    chat.session.stop_subagent(id("nobody")).unwrap();
    chat.session.stop_subagent(id("a")).unwrap();
    let (mut cancel, mut reply) = (None, None);
    for _ in 0..2 {
        let message = chat.read().await;
        if message["method"] == "session/cancel" {
            cancel = Some(message);
        } else {
            reply = Some(message);
        }
    }
    assert_eq!(cancel.unwrap()["params"]["sessionId"], "a");
    let reply = reply.unwrap();
    assert_eq!(reply["id"], 5);
    assert_eq!(reply["result"]["outcome"]["outcome"], "cancelled");
    assert!(matches!(chat.event().await, Event::PermissionResolved(_, n, None) if n == of_a.id));
    // Until it confirms, it may not ask or touch anything.
    ask_permission(&mut chat, 7, "a").await;
    assert_eq!(chat.outcome(7).await["outcome"], "cancelled");
    let file = chat.files.path().join("late");
    let write = json!({"path":file,"content":"x"});
    let refused = chat.request_in("a", "fs/write_text_file", write).await;
    assert!(refused["error"].is_object() && !file.exists());
    let stopped = chat.ended("chat", "a", "cancelled").await;
    assert_eq!(stopped.state, idle(AgentOutcome::Cancelled));
    ask_permission(&mut chat, 9, "a").await;
    assert_eq!(chat.outcome(9).await["outcome"], "cancelled");
    // Its parent can give it more work, and the others never stopped.
    chat.started("chat", "a").await;
    ask_permission(&mut chat, 8, "a").await;
    assert!(requested(&mut chat).await.answer("allow"));
    assert_eq!(chat.outcome(8).await["optionId"], "allow");
    chat.event().await;
    assert!(of_b.answer("allow"));
    assert_eq!(chat.outcome(6).await["optionId"], "allow");
    chat.event().await;
    assert!(chat.session.busy());
    finish_turn(&mut chat, &prompt, "end_turn", AgentOutcome::Completed).await;
}

#[tokio::test]
async fn stop_ends_the_turn_and_the_requests_of_the_subagents_it_stops() {
    let mut chat = TestChat::new();
    let prompt = start_turn(&mut chat).await;
    for name in ["a", "background"] {
        chat.started("chat", name).await;
    }
    ask_permission(&mut chat, 5, "a").await;
    let stopped = requested(&mut chat).await;
    ask_permission(&mut chat, 6, "background").await;
    let kept = requested(&mut chat).await;
    chat.session.stop();
    let cancel = chat.read().await;
    assert_eq!(cancel["method"], "session/cancel");
    assert_eq!(cancel["params"]["sessionId"], "chat");
    chat.ended("chat", "a", "cancelled").await;
    assert_eq!(chat.outcome(5).await["outcome"], "cancelled");
    assert!(matches!(chat.event().await, Event::PermissionResolved(_, n, None) if n == stopped.id));
    finish_turn(&mut chat, &prompt, "cancelled", AgentOutcome::Cancelled).await;
    // The agent said nothing about this one, so it still waits.
    assert!(kept.answer("allow"));
    assert_eq!(chat.outcome(6).await["optionId"], "allow");
    assert!(matches!(chat.event().await, Event::PermissionResolved(_, n, Some(_)) if n == kept.id));
}

#[tokio::test]
async fn work_goes_on_after_the_turn() {
    let mut chat = TestChat::new();
    let prompt = start_turn(&mut chat).await;
    let first = chat.session.current().unwrap().id;
    chat.say("chat", "Started it.").await;
    text(&mut chat).await;
    chat.started("chat", "a").await;
    finish_turn(&mut chat, &prompt, "end_turn", AgentOutcome::Completed).await;

    chat.say("a", "Still here").await;
    assert_eq!(
        chat.activity("a").await,
        Activity::Text("Still here".into())
    );
    ask_permission(&mut chat, 5, "a").await;
    let request = requested(&mut chat).await;
    // A new turn does not answer for the subagent.
    chat.session.send("second".into()).unwrap();
    let prompt = chat.read().await;
    assert!(matches!(chat.event().await, Event::Started(_)));
    finish_turn(
        &mut chat,
        &prompt["id"],
        "end_turn",
        AgentOutcome::Completed,
    )
    .await;
    assert!(request.answer("allow"));
    assert_eq!(chat.outcome(5).await["optionId"], "allow");
    assert!(matches!(chat.event().await, Event::PermissionResolved(of, _, Some(_)) if of == first));
    let stored = chat.stored_run(first).await;
    assert_eq!(stored.answer, "Started it.");
    assert_eq!(
        stored.permissions[0].choice,
        Some(("Allow".into(), true)),
        "kept with the turn that shows it"
    );

    // The main agent takes the result up without being asked.
    let second = chat.session.current().unwrap().id;
    chat.ended("chat", "a", "end_turn").await;
    chat.say("chat", "It is done.").await;
    assert_eq!(text(&mut chat).await, "It is done.");
    chat.update(
        "chat",
        json!({"sessionUpdate":"tool_call","toolCallId":"r","title":"Read","kind":"read",
            "status":"completed"}),
    )
    .await;
    tool(&mut chat).await;
    ask_permission(&mut chat, 6, "chat").await;
    assert!(requested(&mut chat).await.answer("allow"));
    assert_eq!(chat.outcome(6).await["optionId"], "allow");
    assert!(
        matches!(chat.event().await, Event::PermissionResolved(of, _, Some(_)) if of == second)
    );
    // Stored before the next message, with the turn it followed.
    chat.session.send("third".into()).unwrap();
    assert_eq!(chat.read().await["method"], "session/prompt");
    let stored = chat.stored_run(second).await;
    assert_eq!(stored.answer, "It is done.");
    assert_eq!((stored.tools.len(), stored.permissions.len()), (1, 1));
    assert_eq!(
        stored.status,
        RunStatus::Finished(AgentOutcome::Completed),
        "still a finished turn"
    );
}

#[tokio::test]
async fn a_subagent_can_be_stopped_after_the_turn() {
    let mut chat = TestChat::new();
    let prompt = start_turn(&mut chat).await;
    chat.started("chat", "a").await;
    finish_turn(&mut chat, &prompt, "end_turn", AgentOutcome::Completed).await;
    chat.session.stop_subagent(id("a")).unwrap();
    let cancel = chat.read().await;
    assert_eq!(cancel["method"], "session/cancel");
    assert_eq!(cancel["params"]["sessionId"], "a");
    assert_eq!(
        chat.ended("chat", "a", "cancelled").await.state,
        idle(AgentOutcome::Cancelled)
    );
}

#[tokio::test(start_paused = true)]
async fn a_silent_subagent_does_not_trip_the_idle_watchdog() {
    let mut chat = TestChat::new();
    let prompt = start_turn(&mut chat).await;
    chat.started("chat", "a").await;
    tokio::time::sleep(Duration::from_secs(600)).await;
    chat.ended("chat", "a", "end_turn").await;
    chat.say("a", "late").await;
    chat.activity("a").await;
    tokio::time::sleep(Duration::from_secs(100)).await;
    chat.say("a", "later").await;
    chat.activity("a").await;
    tokio::time::sleep(Duration::from_secs(100)).await;
    finish_turn(&mut chat, &prompt, "end_turn", AgentOutcome::Completed).await;
}

/// A profile that does not know subagents, with an agent that reports them.
#[tokio::test]
async fn without_the_capability_everything_is_as_before() {
    let thread = EngineHandle::new_thread_id();
    let mut chat = TestChat::open_with(
        PROFILES[2],
        MemoryStore::default(),
        thread,
        None,
        Picks::default(),
        |_| Workdir::Scratch(thread),
    );
    // `start_session` checks that Kilo is not told about them.
    let prompt = start_turn(&mut chat).await;
    let row = json!({"sessionUpdate":"tool_call","toolCallId":"task","title":"Explore",
        "kind":"think","status":"in_progress","content":[{"type":"session","sessionId":"a"}]});
    chat.report("chat", "a", json!({"state":{"state":"running"}}))
        .await;
    chat.say("a", "hidden").await;
    chat.update("chat", row).await;
    assert_eq!(tool(&mut chat).await.title, "Explore");
    ask_permission(&mut chat, 5, "a").await;
    assert_eq!(chat.outcome(5).await["outcome"], "cancelled");
    finish_turn(&mut chat, &prompt, "end_turn", AgentOutcome::Completed).await;
    chat.say("chat", "late").await;
    ask_permission(&mut chat, 6, "chat").await;
    assert_eq!(chat.outcome(6).await["outcome"], "cancelled");
    assert!(chat.events.try_recv().is_err());
}

/// The capability alone changes nothing for an agent that never uses it.
#[tokio::test]
async fn an_agent_without_subagents_is_silent_between_turns() {
    let mut chat = TestChat::new();
    let prompt = start_turn(&mut chat).await;
    let run = chat.session.current().unwrap().id;
    finish_turn(&mut chat, &prompt, "end_turn", AgentOutcome::Completed).await;
    chat.say("chat", "late").await;
    ask_permission(&mut chat, 5, "chat").await;
    assert_eq!(chat.outcome(5).await["outcome"], "cancelled");
    assert!(chat.events.try_recv().is_err());
    assert_eq!(chat.stored_run(run).await.answer, "");
}

#[tokio::test]
async fn side_by_side_agents_do_not_overwrite_each_others_files() {
    let mut chat = TestChat::project_peer();
    let prompt = start_turn(&mut chat).await;
    for name in ["a", "b"] {
        chat.started("chat", name).await;
    }
    let path = chat.files.path().join("file");
    std::fs::write(&path, "one").unwrap();
    let read = json!({"path":path});
    for name in ["a", "b"] {
        let read = chat
            .request_in(name, "fs/read_text_file", read.clone())
            .await;
        assert_eq!(read["result"]["content"], "one", "{read}");
    }
    let write = |text: &str| json!({"path":path,"content":text});
    let wrote = chat
        .request_in("a", "fs/write_text_file", write("by a"))
        .await;
    assert!(wrote["result"].is_object(), "{wrote}");
    // `b` has not seen that, and the main agent has not read the file at all.
    for session in ["b", "chat"] {
        let stale = chat
            .request_in(session, "fs/write_text_file", write("lost"))
            .await;
        assert!(stale["error"].is_object(), "{stale}");
    }
    chat.request_in("b", "fs/read_text_file", read).await;
    let wrote = chat
        .request_in("b", "fs/write_text_file", write("by b"))
        .await;
    assert!(wrote["result"].is_object(), "{wrote}");
    assert_eq!(std::fs::read_to_string(&path).unwrap(), "by b");

    // Also after the turn, but never outside the project.
    finish_turn(&mut chat, &prompt, "end_turn", AgentOutcome::Completed).await;
    let new = json!({"path":chat.files.path().join("new"),"content":"x"});
    let wrote = chat.request_in("a", "fs/write_text_file", new).await;
    assert!(wrote["result"].is_object(), "{wrote}");
    let other = tempfile::tempdir().unwrap();
    let cwd = json!({"cwd":other.path()});
    chat.report("chat", "a", cwd).await;
    let outside = json!({"path":other.path().join("new"),"content":"x"});
    for (session, params) in [
        ("a", outside),
        ("stranger", json!({"path":path,"content":"x"})),
    ] {
        let refused = chat.request_in(session, "fs/write_text_file", params).await;
        assert!(refused["error"].is_object(), "{refused}");
    }
    let command = json!({"command":"node","args":["-v"]});
    let refused = chat.request_in("a", "terminal/create", command).await;
    assert!(refused["error"].is_object(), "{refused}");
}

#[tokio::test]
async fn a_subagent_runs_commands_in_its_own_folder() {
    let mut chat = TestChat::project_peer();
    start_turn(&mut chat).await;
    let folder = chat.files.path().join("worktree");
    std::fs::create_dir(&folder).unwrap();
    chat.report("chat", "a", json!({"cwd":folder})).await;
    chat.subagent().await;
    // A subagent of it inherits the folder.
    chat.started("a", "a1").await;
    let command = json!({"command":"node",
        "args":["-e","process.stdout.write(require('path').basename(process.cwd()))"]});
    let made = chat.request_in("a1", "terminal/create", command).await;
    let terminal = json!({"terminalId":made["result"]["terminalId"]});
    let exit = chat
        .request_in("a1", "terminal/wait_for_exit", terminal.clone())
        .await;
    assert_eq!(exit["result"]["exitCode"], 0, "{exit}");
    // A terminal belongs to the session that opened it.
    for method in ["terminal/output", "terminal/kill", "terminal/release"] {
        for session in ["chat", "a"] {
            let refused = chat.request_in(session, method, terminal.clone()).await;
            assert!(refused["error"].is_object(), "{method} {refused}");
        }
    }
    let output = chat.request_in("a1", "terminal/output", terminal).await;
    assert_eq!(output["result"]["output"], "worktree", "{output}");
}

#[tokio::test]
async fn a_loaded_conversation_names_its_subagents_without_their_old_state() {
    let mut chat = TestChat::resuming(Some("saved"));
    init_with(&mut chat, true).await;
    let load = chat.read().await;
    assert_eq!(load["method"], "session/load");
    for (parent, child) in [("saved", "a"), ("a", "a1")] {
        let fields = json!({"title":child,"capabilities":{"cancel":{}},
            "state":{"state":"running"}});
        chat.report(parent, child, fields).await;
        chat.say(child, "old").await;
    }
    chat.say("unannounced", "old").await;
    chat.send(json!({"jsonrpc":"2.0","id":load["id"],"result":{}}))
        .await;
    for name in ["a", "a1"] {
        let old = chat.subagent().await;
        assert_eq!((old.id, old.title.as_deref()), (id(name), Some(name)));
        assert_eq!((old.run, old.can_stop), (None, false));
        assert_eq!(old.state, SubagentState::Unconfirmed);
    }
    assert!(ready(&mut chat).await.resumed);
    // Only what the agent says now counts. The announcement is not repeated.
    chat.session.stop_subagent(id("a")).unwrap();
    chat.session.send("go on".into()).unwrap();
    assert_eq!(chat.read().await["method"], "session/prompt");
    chat.event().await;
    chat.report("a", "a1", json!({"state":{"state":"running"}}))
        .await;
    let live = chat.subagent().await;
    assert_eq!((live.id, live.state), (id("a1"), SubagentState::Running));
    chat.say("a1", "new").await;
    assert_eq!(chat.activity("a1").await, Activity::Text("new".into()));
}

#[tokio::test]
async fn a_failed_load_forgets_the_subagents_it_named() {
    let mut chat = TestChat::resuming(Some("saved"));
    init_with(&mut chat, true).await;
    let load = chat.read().await;
    chat.report("saved", "a", json!({"title":"gone"})).await;
    chat.send(json!({"jsonrpc":"2.0","id":load["id"],
        "error":{"code":-32002,"message":"Unknown session"}}))
        .await;
    let new = chat.read().await;
    chat.send(json!({"jsonrpc":"2.0","id":new["id"],"result":{"sessionId":"chat"}}))
        .await;
    assert!(!ready(&mut chat).await.resumed);
    chat.session.send("first".into()).unwrap();
    chat.read().await;
    chat.event().await;
    ask_permission(&mut chat, 5, "a").await;
    assert_eq!(chat.outcome(5).await["outcome"], "cancelled");
}

#[tokio::test]
async fn the_model_and_effort_of_a_subagent_do_not_change_the_chat() {
    let mut chat = TestChat::new();
    start_turn(&mut chat).await;
    chat.started("chat", "a").await;
    let option = |id: &str, category: &str, name: &str| {
        json!({"id":id,"category":category,"name":id,"type":"select","currentValue":"v",
            "options":[{"value":"v","name":name}]})
    };
    let options = [
        option("model", "model", "Haiku 5.5"),
        option("effort", "thought_level", "Low"),
    ];
    for _ in 0..2 {
        let update = json!({"sessionUpdate":"config_option_update","configOptions":options});
        chat.update("a", update).await;
    }
    chat.update(
        "a",
        json!({"sessionUpdate":"available_commands_update",
            "availableCommands":[{"name":"x","description":"x"}]}),
    )
    .await;
    let named = chat.subagent().await;
    assert_eq!(named.model.as_deref(), Some("Haiku 5.5"));
    assert_eq!(named.effort.as_deref(), Some("Low"));
    chat.ended("chat", "a", "end_turn").await;
}

#[tokio::test]
async fn codex_stops_background_work_without_cancelling_the_child() {
    let thread = EngineHandle::new_thread_id();
    let mut chat = TestChat::open_with(
        PROFILES[1],
        MemoryStore::default(),
        thread,
        None,
        Picks::default(),
        |_| Workdir::Scratch(thread),
    );
    let prompt = start_turn(&mut chat).await;
    chat.started("chat", "a").await;
    finish_turn(&mut chat, &prompt, "end_turn", AgentOutcome::Completed).await;
    elicit(&mut chat, 3, "chat", one_question()).await;
    let parent = question(&mut chat).await;
    ask_permission(&mut chat, 4, "a").await;
    let child = requested(&mut chat).await;
    chat.session.stop();
    let mut frames = [chat.read().await, chat.read().await];
    frames.sort_by_key(|frame| frame.get("method").is_some());
    assert_eq!(frames[0]["id"], 3);
    assert_eq!(frames[0]["result"]["action"], "cancel");
    assert_eq!(frames[1]["method"], "session/cancel");
    assert_eq!(frames[1]["params"]["sessionId"], "chat");
    assert!(matches!(chat.event().await, Event::QuestionResolved(_, n, None) if n == parent.id));
    ask_permission(&mut chat, 5, "chat").await;
    assert_eq!(chat.outcome(5).await["outcome"], "cancelled");
    assert!(child.answer("allow"));
    assert_eq!(chat.outcome(4).await["optionId"], "allow");
    assert!(matches!(
        chat.event().await,
        Event::PermissionResolved(_, _, Some(_))
    ));
    assert_eq!(
        chat.session.current().unwrap().status,
        RunStatus::Finished(AgentOutcome::Completed)
    );
}

#[tokio::test]
async fn a_child_inherits_the_current_roots_and_can_clear_the_additional_ones() {
    let mut chat = TestChat::project_peer();
    start_turn(&mut chat).await;
    let cwd = chat.files.path().join("child");
    let extra = chat.files.path().join("extra");
    std::fs::create_dir(&cwd).unwrap();
    std::fs::create_dir(&extra).unwrap();
    chat.report(
        "chat",
        "a",
        json!({"cwd": cwd,"additionalDirectories":[extra]}),
    )
    .await;
    chat.subagent().await;
    chat.started("a", "nested").await;
    let write = |path| json!({"path":path,"content":"ok"});
    for folder in [&cwd, &extra] {
        let reply = chat
            .request_in("nested", "fs/write_text_file", write(folder.join("new")))
            .await;
        assert!(reply["result"].is_object(), "{reply}");
    }
    chat.report("a", "nested", json!({"additionalDirectories":[]}))
        .await;
    for folder in [chat.files.path().to_path_buf(), extra.clone()] {
        let reply = chat
            .request_in("nested", "fs/write_text_file", write(folder.join("no")))
            .await;
        assert!(reply["error"].is_object(), "{reply}");
        assert!(!folder.join("no").exists());
        let reply = chat
            .request_in(
                "nested",
                "terminal/create",
                json!({"command":"node","args":["-v"],"cwd":folder}),
            )
            .await;
        assert!(reply["error"].is_object(), "{reply}");
    }
    chat.report("a", "nested", json!({"additionalDirectories":null}))
        .await;
    chat.report("chat", "a", json!({"cwd":null})).await;
    for folder in [chat.files.path().to_path_buf(), extra] {
        let reply = chat
            .request_in("nested", "fs/write_text_file", write(folder.join("now")))
            .await;
        assert!(reply["result"].is_object(), "{reply}");
    }
}

#[tokio::test]
async fn a_long_chain_of_early_announcements_is_delivered_parent_first() {
    let mut chat = TestChat::new();
    start_turn(&mut chat).await;
    chat.say("255", "last").await;
    for n in (1..=255).rev() {
        chat.report(&(n - 1).to_string(), &n.to_string(), json!({}))
            .await;
    }
    chat.report("chat", "0", json!({})).await;
    for n in 0..=255 {
        assert_eq!(chat.subagent().await.id, id(&n.to_string()));
    }
    assert_eq!(chat.activity("255").await, Activity::Text("last".into()));
}
