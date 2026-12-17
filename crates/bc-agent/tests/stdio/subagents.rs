//! AGT-17a: subagents as sessions of their own.
use super::*;
use bc_engine::{
    Peer, Subagent, SubagentActivity as Activity, SubagentHistory, SubagentId, SubagentMessage,
    SubagentState,
};

fn id(name: &str) -> SubagentId {
    SubagentId::new("chat", name)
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

    async fn denied(&mut self, child: &str, path: &std::path::Path) {
        for (method, params) in [
            ("fs/read_text_file", json!({"path":path})),
            (
                "fs/write_text_file",
                json!({"path":path,"content":"denied"}),
            ),
            ("terminal/create", json!({"command":"node","args":["-v"]})),
        ] {
            let reply = self.request_in(child, method, params).await;
            assert!(reply["error"].is_object(), "{method} {reply}");
        }
        ask_permission(self, 96, child).await;
        assert_eq!(self.outcome(96).await["outcome"], "cancelled");
        elicit(self, 97, child, one_question()).await;
        assert_eq!(self.read().await["result"]["action"], "cancel");
    }

    async fn outcome(&mut self, rpc: u64) -> Value {
        let reply = self.read().await;
        assert_eq!(reply["id"], rpc, "{reply}");
        reply["result"]["outcome"].clone()
    }
}

/// A subagent of another conversation than `chat`.
fn of(chat: &str, name: &str) -> SubagentId {
    SubagentId::new(chat, name)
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
    assert_eq!(chat.subagent().await.state, SubagentState::Unconfirmed);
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
async fn stop_ends_descendant_work_without_adapter_confirmation() {
    let mut chat = TestChat::project_peer();
    let first = start_turn(&mut chat).await;
    chat.started("chat", "background").await;
    chat.started("chat", "reused").await;
    chat.ended("chat", "reused", "end_turn").await;
    finish_turn(&mut chat, &first, "end_turn", AgentOutcome::Completed).await;
    ask_permission(&mut chat, 4, "background").await;
    let kept = requested(&mut chat).await;

    chat.session.send("second".into()).unwrap();
    let prompt = chat.prompted("second").await;
    chat.started("chat", "reused").await;
    chat.started("reused", "nested").await;
    chat.started("background", "independent").await;
    ask_permission(&mut chat, 5, "reused").await;
    let stopped = requested(&mut chat).await;
    elicit(&mut chat, 6, "nested", one_question()).await;
    let form = question(&mut chat).await;
    chat.session.stop();
    let mut frames = [chat.read().await, chat.read().await, chat.read().await];
    frames.sort_by_key(|frame| frame["id"].as_u64().unwrap_or_default());
    assert_eq!(frames[0]["method"], "session/cancel");
    assert_eq!(frames[0]["params"]["sessionId"], "chat");
    assert_eq!(frames[1]["result"]["outcome"]["outcome"], "cancelled");
    assert_eq!(frames[2]["result"]["action"], "cancel");
    let mut children = Vec::new();
    let mut resolved = Vec::new();
    for _ in 0..4 {
        match chat.event().await {
            Event::Subagent(child) if child.state == SubagentState::Unconfirmed => {
                children.push(child.id)
            }
            Event::PermissionResolved(_, n, None) | Event::QuestionResolved(_, n, None) => {
                resolved.push(n)
            }
            event => panic!("unexpected {event:?}"),
        }
    }
    children.sort();
    assert_eq!(children, [id("nested"), id("reused")]);
    assert!(resolved.contains(&stopped.id) && resolved.contains(&form.id));
    assert!(!stopped.answer("allow") && !form.answer(Reply::Skipped));
    let path = chat.files.path().join("denied");
    std::fs::write(&path, "original").unwrap();
    chat.denied("nested", &path).await;
    finish_turn(&mut chat, &prompt, "cancelled", AgentOutcome::Cancelled).await;
    assert!(chat.session.subagents_working());
    assert!(kept.answer("allow"));
    assert_eq!(chat.outcome(4).await["optionId"], "allow");
    assert!(matches!(
        chat.event().await,
        Event::PermissionResolved(_, _, Some(_))
    ));
    ask_permission(&mut chat, 7, "independent").await;
    assert!(requested(&mut chat).await.answer("allow"));
    assert_eq!(chat.outcome(7).await["optionId"], "allow");
    chat.event().await;

    chat.session.send("third".into()).unwrap();
    chat.prompted("third").await;
    chat.report("chat", "reused", json!({"title":"renamed"}))
        .await;
    chat.subagent().await;
    chat.denied("reused", &path).await;
    chat.denied("nested", &path).await;
    chat.started("chat", "reused").await;
    let read = chat
        .request_in("reused", "fs/read_text_file", json!({"path":path}))
        .await;
    assert_eq!(read["result"]["content"], "original");
}

#[tokio::test]
async fn every_idle_state_expires_requests_until_explicit_new_work() {
    let mut chat = TestChat::project_peer();
    start_turn(&mut chat).await;
    let path = chat.files.path().join("readable");
    std::fs::write(&path, "original").unwrap();
    for state in [
        json!({"state":"idle","stopReason":"end_turn"}),
        json!({"state":"idle","stopReason":"error","error":{"code":-32000,"message":"Failed"}}),
        json!({"state":"idle","stopReason":"cancelled"}),
        json!({"state":"idle"}),
    ] {
        chat.started("chat", "a").await;
        ask_permission(&mut chat, 5, "a").await;
        let old = requested(&mut chat).await;
        elicit(&mut chat, 6, "a", one_question()).await;
        let form = question(&mut chat).await;
        chat.report("chat", "a", json!({"state":state})).await;
        let mut replies = [chat.read().await, chat.read().await];
        replies.sort_by_key(|r| r["id"].as_u64());
        assert_eq!(replies[0]["result"]["outcome"]["outcome"], "cancelled");
        assert_eq!(replies[1]["result"]["action"], "cancel");
        for _ in 0..3 {
            match chat.event().await {
                Event::Subagent(child) => assert!(matches!(child.state, SubagentState::Idle(_))),
                Event::QuestionResolved(_, _, None) | Event::PermissionResolved(_, _, None) => {}
                event => panic!("unexpected {event:?}"),
            }
        }
        assert!(!chat.session.subagents_working());
        assert!(!old.answer("allow") && !form.answer(Reply::Skipped));
        chat.report("chat", "a", json!({"title":"updated"})).await;
        chat.subagent().await;
        chat.denied("a", &path).await;
    }
}

#[tokio::test]
async fn stopping_a_child_releases_its_terminal_and_wakes_its_waiter_only() {
    let mut chat = TestChat::project_peer();
    start_turn(&mut chat).await;
    let command = json!({"command":"node","args":["-e","setTimeout(()=>{},60000)"]});
    chat.started("chat", "a").await;
    chat.started("chat", "b").await;
    let a = chat
        .request_in("a", "terminal/create", command.clone())
        .await;
    let b = chat.request_in("b", "terminal/create", command).await;
    let a = a["result"]["terminalId"].as_str().unwrap();
    let b = b["result"]["terminalId"].as_str().unwrap();
    chat.send(
        json!({"jsonrpc":"2.0","id":9,"method":"terminal/wait_for_exit",
        "params":{"sessionId":"a","terminalId":a}}),
    )
    .await;
    // A round trip ensures the waiter has been registered.
    chat.say("b", "ready").await;
    chat.activity("b").await;
    chat.session.stop_subagent(id("a")).unwrap();
    let mut frames = [chat.read().await, chat.read().await];
    frames.sort_by_key(|frame| frame.get("method").is_some());
    assert_eq!(frames[0]["id"], 9);
    assert!(frames[0]["result"].is_object(), "{}", frames[0]);
    assert_eq!(frames[1]["params"]["sessionId"], "a");
    assert_eq!(chat.subagent().await.state, SubagentState::Unconfirmed);
    assert!(chat.session.subagents_working());
    chat.ended("chat", "a", "cancelled").await;
    chat.started("chat", "a").await;
    let gone = chat
        .request_in("a", "terminal/output", json!({"terminalId":a}))
        .await;
    assert!(gone["error"].is_object());
    let live = chat
        .request_in("b", "terminal/output", json!({"terminalId":b}))
        .await;
    assert!(live["result"].is_object() && live["result"]["exitStatus"].is_null());
    chat.request_in("b", "terminal/release", json!({"terminalId":b}))
        .await;
}

/// What the agent sent before it took the cancel is not a new assignment.
#[tokio::test]
async fn a_working_state_that_crosses_stop_does_not_start_the_child_again() {
    let mut chat = TestChat::project_peer();
    let prompt = start_turn(&mut chat).await;
    let path = chat.files.path().join("file");
    std::fs::write(&path, "original").unwrap();
    let running = json!({"state":{"state":"running"}});
    chat.started("chat", "a").await;
    chat.session.stop_subagent(id("a")).unwrap();
    assert_eq!(chat.read().await["method"], "session/cancel");
    assert_eq!(chat.subagent().await.state, SubagentState::Unconfirmed);
    chat.report("chat", "a", running.clone()).await;
    chat.denied("a", &path).await;
    assert!(!chat.session.subagents_working());
    // `unknown` also answers the cancel, when the agent lost sight of it.
    chat.report(
        "chat",
        "a",
        json!({"title":"b","state":{"state":"unknown"}}),
    )
    .await;
    assert_eq!(chat.subagent().await.title.as_deref(), Some("b"));
    chat.denied("a", &path).await;
    chat.report("chat", "a", running.clone()).await;
    assert_eq!(chat.subagent().await.state, SubagentState::Running);

    // The same for Stop of the turn, also for a child nobody knew before it.
    chat.session.stop();
    assert_eq!(chat.read().await["method"], "session/cancel");
    assert_eq!(chat.subagent().await.state, SubagentState::Unconfirmed);
    chat.report("chat", "a", running.clone()).await;
    let new = chat.started("chat", "new").await;
    assert_eq!(new.state, SubagentState::Unconfirmed);
    finish_turn(&mut chat, &prompt, "cancelled", AgentOutcome::Cancelled).await;
    chat.report("chat", "a", running.clone()).await;
    for child in ["a", "new"] {
        chat.denied(child, &path).await;
    }
    assert!(!chat.session.subagents_working());
    // In the next turn it can only be new work.
    chat.session.send("second".into()).unwrap();
    chat.prompted("second").await;
    chat.report("chat", "a", running).await;
    assert_eq!(chat.subagent().await.state, SubagentState::Running);
    let read = json!({"path":path});
    let reply = chat.request_in("a", "fs/read_text_file", read).await;
    assert_eq!(reply["result"]["content"], "original");
}

#[tokio::test]
async fn new_work_under_an_idle_parent_belongs_to_the_turn_it_begins_in() {
    let mut chat = TestChat::new();
    let prompt = start_turn(&mut chat).await;
    chat.started("chat", "a").await;
    chat.started("a", "nested").await;
    chat.ended("a", "nested", "end_turn").await;
    chat.ended("chat", "a", "end_turn").await;
    finish_turn(&mut chat, &prompt, "end_turn", AgentOutcome::Completed).await;
    chat.session.send("second".into()).unwrap();
    chat.prompted("second").await;
    // The parent is reported only after it.
    chat.started("a", "nested").await;
    chat.session.stop();
    assert_eq!(chat.read().await["method"], "session/cancel");
    let stopped = chat.subagent().await;
    assert_eq!(
        (stopped.id, stopped.state),
        (id("nested"), SubagentState::Unconfirmed)
    );
    ask_permission(&mut chat, 5, "nested").await;
    assert_eq!(chat.outcome(5).await["outcome"], "cancelled");
}

#[tokio::test]
async fn late_additions_are_taken_for_the_last_finished_turn_only() {
    let mut chat = TestChat::new();
    let mut prompt = start_turn(&mut chat).await;
    let first = chat.session.current().unwrap().id;
    chat.started("chat", "a").await;
    finish_turn(&mut chat, &prompt, "end_turn", AgentOutcome::Completed).await;
    let late = |run| {
        [
            Event::Text(run, "late".into()),
            Event::Thought(run, 0, "late".into()),
            Event::Tool(run, Default::default()),
        ]
    };
    // The window has begun the next turn, the agent has not heard of it.
    let second = chat.session.send("second".into()).unwrap();
    for event in late(first).iter().chain(&late(second)) {
        assert!(chat.session.apply(event), "{event:?}");
    }
    prompt = chat.prompted("second").await;
    finish_turn(&mut chat, &prompt, "end_turn", AgentOutcome::Completed).await;
    chat.session.send("third".into()).unwrap();
    for event in late(first) {
        assert!(!chat.session.apply(&event), "{event:?}");
    }
    assert!(late(second).iter().all(|event| chat.session.apply(event)));
    assert!(!chat.session.apply(&Event::Started(second)));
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

    assert!(chat.session.subagents_working());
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
    assert!(!chat.session.subagents_working());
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
    assert_eq!(chat.subagent().await.state, SubagentState::Unconfirmed);
    assert!(!chat.session.subagents_working());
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
        let named = (old.id, old.title.as_deref());
        assert_eq!(named, (of("saved", name), Some(name)));
        assert_eq!((old.run, old.can_stop), (None, false));
        assert_eq!(old.state, SubagentState::Unconfirmed);
        // The store knew nothing of it.
        assert!(matches!(chat.event().await,
            Event::SubagentReplayed(of, told) if of.session == name.into() && told.is_empty()));
    }
    assert!(ready(&mut chat).await.resumed);
    // Only what the agent says now counts. The announcement is not repeated.
    chat.session.stop_subagent(of("saved", "a")).unwrap();
    chat.session.send("go on".into()).unwrap();
    assert_eq!(chat.read().await["method"], "session/prompt");
    chat.event().await;
    chat.report("a", "a1", json!({"state":{"state":"running"}}))
        .await;
    let live = chat.subagent().await;
    let expected = (of("saved", "a1"), SubagentState::Running);
    assert_eq!((live.id, live.state), expected);
    chat.say("a1", "new").await;
    let new = Activity::Text("\n\nnew".into());
    assert!(matches!(chat.event().await,
        Event::SubagentActivity(id, said) if id == expected.0 && said == new));
}

#[tokio::test]
async fn after_a_load_a_child_may_do_nothing_until_it_is_reported_again() {
    let thread = EngineHandle::new_thread_id();
    let mut chat = TestChat::open_in(
        MemoryStore::default(),
        thread,
        Some("saved"),
        Picks::default(),
        |folder| Workdir::Project(folder.to_path_buf()),
    );
    let root = chat.files.path().to_path_buf();
    for folder in ["own", "extra"] {
        std::fs::create_dir(root.join(folder)).unwrap();
        std::fs::write(root.join(folder).join("file"), folder).unwrap();
    }
    init_with(&mut chat, true).await;
    let load = chat.read().await;
    let fields = json!({"title":"a","cwd":root.join("own"),
        "additionalDirectories":[root.join("extra")],
        "capabilities":{"cancel":{}},"state":{"state":"running"}});
    chat.report("saved", "a", fields).await;
    chat.report("a", "a1", json!({"state":{"state":"running"}}))
        .await;
    chat.send(json!({"jsonrpc":"2.0","id":load["id"],"result":{}}))
        .await;
    chat.subagent().await;
    chat.subagent().await;
    ready(&mut chat).await;
    let own = root.join("own").join("file");
    for turn in [false, true] {
        if turn {
            chat.session.send("go on".into()).unwrap();
            chat.prompted("go on").await;
        }
        for child in ["a", "a1"] {
            chat.denied(child, &own).await;
        }
    }
    // A sparse update confirms the child, not more folders than it named.
    chat.report("a", "a1", json!({"state":{"state":"running"}}))
        .await;
    chat.subagent().await;
    let read = |path: &std::path::Path| json!({"path":path});
    let reply = chat.request_in("a1", "fs/read_text_file", read(&own)).await;
    assert_eq!(reply["result"]["content"], "own", "{reply}");
    std::fs::write(root.join("outside"), "x").unwrap();
    for path in [root.join("outside"), root.join("extra").join("file")] {
        let reply = chat
            .request_in("a1", "fs/read_text_file", read(&path))
            .await;
        assert!(reply["error"].is_object(), "{reply}");
    }
    // Its parent has still not been heard of.
    chat.denied("a", &own).await;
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

#[tokio::test]
async fn a_child_announced_after_a_confirmed_stop_waits_for_the_next_turn() {
    let mut chat = TestChat::project_peer();
    let prompt = start_turn(&mut chat).await;
    let path = chat.files.path().join("file");
    std::fs::write(&path, "original").unwrap();
    let read = json!({"path":path});
    chat.started("chat", "older").await;
    finish_turn(&mut chat, &prompt, "end_turn", AgentOutcome::Completed).await;

    chat.session.send("second".into()).unwrap();
    let prompt = chat.prompted("second").await;
    chat.session.stop();
    assert_eq!(chat.read().await["method"], "session/cancel");
    finish_turn(&mut chat, &prompt, "cancelled", AgentOutcome::Cancelled).await;
    // Sent by the stopped turn, and only now heard of.
    let late = chat.started("chat", "late").await;
    assert_eq!(late.state, SubagentState::Unconfirmed);
    let nested = chat.started("late", "nested").await;
    assert_eq!(nested.state, SubagentState::Unconfirmed);
    for child in ["late", "nested"] {
        chat.denied(child, &path).await;
    }
    // Older work goes on, with what it starts.
    let helper = chat.started("older", "helper").await;
    assert_eq!(helper.state, SubagentState::Running);
    for child in ["older", "helper"] {
        let reply = chat
            .request_in(child, "fs/read_text_file", read.clone())
            .await;
        assert_eq!(reply["result"]["content"], "original", "{child} {reply}");
    }
    chat.ended("older", "helper", "end_turn").await;
    chat.ended("chat", "older", "end_turn").await;
    assert!(!chat.session.subagents_working());

    chat.session.send("third".into()).unwrap();
    let prompt = chat.prompted("third").await;
    let again = chat.started("chat", "late").await;
    assert_eq!(again.state, SubagentState::Running);
    let reply = chat
        .request_in("late", "fs/read_text_file", read.clone())
        .await;
    assert_eq!(reply["result"]["content"], "original", "{reply}");
    finish_turn(&mut chat, &prompt, "end_turn", AgentOutcome::Completed).await;

    // The same for what the main agent does between turns.
    chat.session.stop();
    assert_eq!(chat.read().await["method"], "session/cancel");
    let new = chat.started("chat", "new").await;
    assert_eq!(new.state, SubagentState::Unconfirmed);
    chat.denied("new", &path).await;
    let reply = chat.request_in("late", "fs/read_text_file", read).await;
    assert_eq!(reply["result"]["content"], "original", "{reply}");
}

impl TestChat {
    /// A command of the main agent that runs until it is stopped.
    async fn command(&mut self) -> Value {
        let command = json!({"command":"node","args":["-e","setInterval(()=>{},1000)"]});
        let made = self.request("terminal/create", command).await;
        assert!(made["result"]["terminalId"].is_string(), "{made}");
        json!({"terminalId":made["result"]["terminalId"]})
    }

    /// Stops the main agent, which waits for this command.
    async fn stop_waiting(&mut self, terminal: &Value) {
        let mut params = terminal.clone();
        params["sessionId"] = json!("chat");
        self.send(
            json!({"jsonrpc":"2.0","id":9,"method":"terminal/wait_for_exit",
            "params":params}),
        )
        .await;
        // A round trip ensures the waiter has been registered.
        self.request("terminal/output", terminal.clone()).await;
        self.session.stop();
        let mut frames = [self.read().await, self.read().await];
        frames.sort_by_key(|frame| frame.get("method").is_some());
        assert_eq!(frames[0]["id"], 9);
        assert!(frames[0]["result"].is_object(), "{}", frames[0]);
        assert_eq!(frames[1]["method"], "session/cancel");
    }
}

#[tokio::test]
async fn stop_ends_the_commands_of_the_stopped_work_only() {
    let mut chat = TestChat::project_peer();
    let prompt = start_turn(&mut chat).await;
    let older = chat.command().await;
    chat.started("chat", "a").await;
    finish_turn(&mut chat, &prompt, "end_turn", AgentOutcome::Completed).await;

    chat.session.send("second".into()).unwrap();
    let prompt = chat.prompted("second").await;
    let stopped = chat.command().await;
    chat.stop_waiting(&stopped).await;
    finish_turn(&mut chat, &prompt, "cancelled", AgentOutcome::Cancelled).await;

    chat.session.send("third".into()).unwrap();
    let prompt = chat.prompted("third").await;
    let gone = chat.request("terminal/output", stopped).await;
    assert!(gone["error"].is_object(), "{gone}");
    finish_turn(&mut chat, &prompt, "end_turn", AgentOutcome::Completed).await;

    // Opened without a prompt, by an agent whose subagents still work.
    let background = chat.command().await;
    chat.stop_waiting(&background).await;
    chat.session.send("fourth".into()).unwrap();
    chat.prompted("fourth").await;
    let gone = chat.request("terminal/output", background).await;
    assert!(gone["error"].is_object(), "{gone}");
    let live = chat.request("terminal/output", older.clone()).await;
    assert!(live["result"].is_object(), "{live}");
    assert!(live["result"]["exitStatus"].is_null(), "{live}");
    chat.request("terminal/release", older).await;
}

/// A loaded child is named again before it is said to work. Stop of the turn
/// in which it begins must reach it, and only that one.
#[tokio::test]
async fn the_first_work_after_a_load_belongs_to_the_turn_it_begins_in() {
    let mut chat = TestChat::resuming(Some("chat"));
    init_with(&mut chat, true).await;
    let load = chat.read().await;
    for child in ["first", "second", "before"] {
        chat.report("chat", child, json!({"title":"old"})).await;
    }
    chat.send(json!({"jsonrpc":"2.0","id":load["id"],"result":{}}))
        .await;
    for _ in 0..3 {
        chat.subagent().await;
    }
    ready(&mut chat).await;
    chat.report("chat", "first", json!({"title":"new"})).await;
    chat.subagent().await;
    chat.started("chat", "before").await;
    for (turn, child) in ["first", "second"].into_iter().enumerate() {
        chat.session.send(child.into()).unwrap();
        let prompt = chat.prompted(child).await;
        if turn == 0 {
            // Not known to work, so Stop says nothing about it below.
            chat.report("chat", "second", json!({"title":"new"})).await;
            chat.subagent().await;
            chat.started("chat", "first").await;
        } else {
            // Work from before the first prompt is not taken over by a turn.
            for state in ["requires_action", "running"] {
                chat.report("chat", "before", json!({"state":{"state":state}}))
                    .await;
                chat.subagent().await;
            }
            chat.started("chat", "second").await;
        }
        ask_permission(&mut chat, 5, child).await;
        let request = requested(&mut chat).await;
        chat.session.stop();
        let mut frames = [chat.read().await, chat.read().await];
        frames.sort_by_key(|frame| frame.get("method").is_some());
        assert_eq!(frames[0]["result"]["outcome"]["outcome"], "cancelled");
        assert_eq!(frames[1]["method"], "session/cancel");
        let stopped = chat.subagent().await;
        assert_eq!(
            (stopped.id, stopped.state),
            (id(child), SubagentState::Unconfirmed)
        );
        assert!(matches!(chat.event().await,
            Event::PermissionResolved(_, n, None) if n == request.id));
        finish_turn(&mut chat, &prompt, "cancelled", AgentOutcome::Cancelled).await;
        ask_permission(&mut chat, 6, "before").await;
        assert!(requested(&mut chat).await.answer("allow"));
        assert_eq!(chat.outcome(6).await["optionId"], "allow");
        chat.event().await;
    }
}

/// A chat without a turn in progress can be closed at any time. Time is
/// paused, so nothing here waits for the periodic write.
#[tokio::test(start_paused = true)]
async fn what_is_added_after_the_turn_is_stored_before_it_is_shown() {
    let mut chat = TestChat::new();
    let prompt = start_turn(&mut chat).await;
    let run = chat.session.current().unwrap().id;
    chat.started("chat", "a").await;
    finish_turn(&mut chat, &prompt, "end_turn", AgentOutcome::Completed).await;
    let mut answer = String::new();
    for part in ["It ", "is done."] {
        chat.say("chat", part).await;
        answer += &text(&mut chat).await;
        assert_eq!(chat.stored_run(run).await.answer, answer);
    }
    let mut reasoning = String::new();
    for part in ["Now ", "the rest"] {
        chat.send(thought(part)).await;
        reasoning += &thinking(&mut chat).await.1;
        assert_eq!(chat.stored_run(run).await.thoughts[0].text, reasoning);
    }
    let call = json!({"sessionUpdate":"tool_call","toolCallId":"t","title":"Build",
        "kind":"execute","status":"in_progress"});
    chat.update("chat", call).await;
    tool(&mut chat).await;
    let output = json!({"sessionUpdate":"tool_call_update","toolCallId":"t",
        "content":[{"type":"content","content":{"type":"text","text":"half"}}]});
    chat.update("chat", output).await;
    let shown = tool(&mut chat).await;
    assert_eq!(shown.content, [ToolContent::Text("half".into())]);
    assert_eq!(chat.stored_run(run).await.tools[0].call, shown);
    chat.say("chat", " Bye.").await;
    answer += &text(&mut chat).await;
    let (store, thread) = (chat.store.clone(), chat.thread);
    drop(chat);
    assert_eq!(store.history(thread).await.unwrap()[0].answer, answer);
}

impl TestChat {
    async fn history_of(&self, child: &str) -> SubagentHistory {
        self.history(id(child)).await
    }

    async fn history(&self, child: SubagentId) -> SubagentHistory {
        let history = self.engine.subagent_history(self.thread, child);
        history.await.unwrap().expect("a stored subagent")
    }

    /// Opens the chat again, as after a restart. The agent repeats this of `a`
    /// while it loads the conversation.
    async fn again(self, replay: &[Value]) -> Self {
        let (store, thread) = (self.store.clone(), self.thread);
        drop(self);
        let mut chat = Self::open(store, thread, Some("chat"), Picks::default());
        init_with(&mut chat, true).await;
        let load = chat.read().await;
        assert_eq!(load["method"], "session/load");
        chat.report("chat", "a", json!({})).await;
        for update in replay {
            chat.update("a", update.clone()).await;
        }
        chat.send(json!({"jsonrpc":"2.0","id":load["id"],"result":{}}))
            .await;
        while !matches!(chat.event().await, Event::Ready(_)) {}
        chat
    }
}

fn thought_by(text: &str) -> Value {
    json!({"sessionUpdate":"agent_thought_chunk","content":{"type":"text","text":text}})
}

/// AGT-17b: the agent replays everything, and the store has it already.
#[tokio::test]
async fn a_loaded_subagent_goes_on_where_it_was_without_duplicates() {
    let mut chat = TestChat::new();
    let prompt = start_turn(&mut chat).await;
    let run = chat.session.current().unwrap().id;
    let call = json!({"sessionUpdate":"tool_call","toolCallId":"tool","title":"Run",
        "kind":"execute","status":"in_progress"});
    chat.started("chat", "a").await;
    chat.started("a", "a1").await;
    let before = [message("Find the bug"), thought_by("Hm"), call.clone()];
    for update in &before {
        chat.update("a", update.clone()).await;
        chat.activity("a").await;
    }
    chat.say("a", "Found.").await;
    chat.activity("a").await;
    ask_permission(&mut chat, 5, "a").await;
    chat.activity("a").await;
    assert!(requested(&mut chat).await.answer("allow"));
    chat.outcome(5).await;
    chat.event().await;
    elicit(&mut chat, 6, "a", one_question()).await;
    let reply = answers([("question_0", Answer::Text("Redis".into()))]);
    assert!(question(&mut chat).await.answer(reply));
    chat.read().await;
    chat.event().await;
    // A secret is asked for, never given and so never stored.
    let secret = json!({"type":"object","properties":{
        "api_key":{"type":"string","title":"API key"}}});
    elicit(&mut chat, 7, "a", secret).await;
    let asked = question(&mut chat).await;
    assert!(asked.secret);
    ask_permission(&mut chat, 8, "a").await;
    let lost = requested(&mut chat).await;
    chat.ended("a", "a1", "end_turn").await;
    let (store, thread) = (chat.store.clone(), chat.thread);
    drop((chat, prompt));

    let mut chat = TestChat::open(store, thread, Some("chat"), Picks::default());
    init_with(&mut chat, true).await;
    let load = chat.read().await;
    let old = chat.history_of("a").await;
    assert_eq!(old.subagent.info.state, SubagentState::Interrupted);
    assert!(!lost.answer("allow"), "nobody waits for it");
    for (parent, child) in [("chat", "a"), ("a", "a1")] {
        chat.report(parent, child, json!({"state":{"state":"running"}}))
            .await;
    }
    for update in before {
        chat.update("a", update).await;
    }
    chat.say("a", "Found.").await;
    chat.send(json!({"jsonrpc":"2.0","id":load["id"],"result":{}}))
        .await;
    for _ in 0..2 {
        assert_eq!(chat.subagent().await.state, SubagentState::Unconfirmed);
    }
    assert!(ready(&mut chat).await.resumed);
    assert_eq!(chat.history_of("a").await, old, "the replay added nothing");
    assert_eq!(old.answer, "Found.");
    assert_eq!(old.subagent.info.run, Some(run));
    assert_eq!(old.messages.len(), 1);
    assert_eq!((old.thoughts.len(), old.tools.len()), (1, 1));
    assert_eq!(old.tools[0].call.status, ToolStatus::Failed);
    let choices = old.requests.iter().map(|r| r.request.choice.clone());
    assert_eq!(
        choices.collect::<Vec<_>>(),
        [
            Some(("Allow".into(), true)),
            Some(("Cache: Redis".into(), true)),
            None,
            None
        ]
    );
    let known = chat.engine.subagents(thread).await.unwrap();
    let known: Vec<_> = known.into_iter().map(|known| known.info).collect();
    assert_eq!(known.len(), 2);
    assert_eq!(known[1].parent, Some(id("a")));
    assert_eq!(known[1].state, idle(AgentOutcome::Completed));
    assert!(known.iter().all(|known| !known.can_stop));

    // New work continues the same conversation.
    chat.session.send("go on".into()).unwrap();
    let prompt = chat.prompted("go on").await;
    chat.started("chat", "a").await;
    chat.update("a", thought_by("Now")).await;
    assert_eq!(
        chat.activity("a").await,
        Activity::Thought(1, "Now".into()),
        "a new block"
    );
    chat.say("a", "Fixed").await;
    assert_eq!(
        chat.activity("a").await,
        Activity::Text("\n\nFixed".into()),
        "a new paragraph"
    );
    chat.say("a", " it.").await;
    chat.activity("a").await;
    // Both name only what changed.
    let more = json!({"sessionUpdate":"session_message_chunk","messageId":"task",
        "content":{"type":"text","text":" and fix it"}});
    chat.update("a", more).await;
    chat.activity("a").await;
    let done = json!({"sessionUpdate":"tool_call_update","toolCallId":"tool",
        "status":"completed"});
    chat.update("a", done).await;
    chat.activity("a").await;
    ask_permission(&mut chat, 5, "a").await;
    chat.activity("a").await;
    let again = requested(&mut chat).await;
    assert_eq!(again.id, old.requests[0].request.id, "numbers begin again");
    assert!(again.answer("reject"));
    chat.outcome(5).await;
    chat.event().await;
    chat.ended("chat", "a", "end_turn").await;
    finish_turn(&mut chat, &prompt, "end_turn", AgentOutcome::Completed).await;

    let new = chat.history_of("a").await;
    assert_eq!(new.answer, "Found.\n\nFixed it.");
    assert_eq!(new.messages.len(), 1);
    assert_eq!(new.messages[0].message.text, "Find the bug and fix it");
    assert_eq!(new.messages[0].message.peer, Some(Peer::Main));
    assert_eq!(new.messages[0].place, old.messages[0].place);
    assert_eq!(new.thoughts[0], old.thoughts[0]);
    assert_eq!(new.thoughts.len(), 2);
    assert_eq!(new.tools.len(), 1);
    assert_eq!(new.tools[0].place, old.tools[0].place);
    assert_eq!(new.tools[0].call.status, ToolStatus::Done);
    assert_eq!(new.tools[0].call.title, "Run `cargo test`");
    assert_eq!(new.requests.len(), 5);
    assert_eq!(new.requests[..4], old.requests[..]);
    assert_eq!(
        new.requests[4].request.choice,
        Some(("Reject".into(), false))
    );
    assert_eq!(new.subagent.info.run, Some(run), "where it was started");
    assert_eq!(new.subagent.info.state, idle(AgentOutcome::Completed));
}

/// The application goes on, so no restart is there to notice it.
#[tokio::test]
async fn a_lost_agent_leaves_its_subagents_interrupted() {
    let mut chat = TestChat::new();
    start_turn(&mut chat).await;
    chat.started("chat", "a").await;
    chat.started("chat", "b").await;
    chat.ended("chat", "b", "cancelled").await;
    chat.say("a", "Half").await;
    chat.activity("a").await;
    let (gone, _) = tokio::io::duplex(1);
    chat.peer = BufReader::new(gone);
    while !matches!(chat.event().await, Event::Disconnected(_)) {}
    let a = chat.history_of("a").await;
    assert_eq!(a.answer, "Half");
    assert_eq!(a.subagent.info.state, SubagentState::Interrupted);
    let b = chat.history_of("b").await.subagent;
    assert_eq!(b.info.state, idle(AgentOutcome::Cancelled));
    assert!(b.started_at <= b.ended_at && b.ended_at.is_some());
}

fn said(text: &str) -> Value {
    json!({"sessionUpdate":"agent_message_chunk","content":{"type":"text","text":text}})
}

/// Codex streams the output of a command like this.
fn streamed(output: &str) -> Value {
    json!({"sessionUpdate":"tool_call_update","toolCallId":"tool",
        "_meta":{"terminal_output_delta":{"data":output}}})
}

/// A chat that could not be loaded goes on in a new conversation, whose agent
/// can name its subagents as before.
#[tokio::test]
async fn the_same_child_id_in_a_new_conversation_is_another_subagent() {
    let mut chat = TestChat::new();
    start_turn(&mut chat).await;
    chat.started("chat", "a").await;
    chat.update("a", message("Old task")).await;
    chat.activity("a").await;
    chat.say("a", "Old").await;
    chat.activity("a").await;
    let (store, thread) = (chat.store.clone(), chat.thread);
    drop(chat);

    let mut chat = TestChat::open(store, thread, Some("chat"), Picks::default());
    init_with(&mut chat, true).await;
    let load = chat.read().await;
    chat.report("chat", "a", json!({"title":"never loaded"}))
        .await;
    chat.send(json!({"jsonrpc":"2.0","id":load["id"],
        "error":{"code":-32002,"message":"Unknown session"}}))
        .await;
    let new = chat.read().await;
    assert_eq!(new["method"], "session/new");
    chat.send(json!({"jsonrpc":"2.0","id":new["id"],"result":{"sessionId":"new"}}))
        .await;
    assert!(!ready(&mut chat).await.resumed);
    let old = chat.history_of("a").await;
    chat.session.send("again".into()).unwrap();
    chat.prompted("again").await;
    let started = chat.started("new", "a").await;
    assert_eq!(started.id, of("new", "a"));
    chat.started("a", "a1").await;
    chat.update("a", message("New task")).await;
    chat.event().await;
    chat.say("a", "New").await;
    chat.event().await;
    chat.ended("a", "a1", "end_turn").await;

    // The old one is gone, whoever has its session now.
    chat.session.stop_subagent(id("a")).unwrap();
    ask_permission(&mut chat, 5, "a").await;
    assert_eq!(requested(&mut chat).await.subagent, Some(of("new", "a")));
    chat.session.stop_subagent(of("new", "a")).unwrap();
    let mut frames = [chat.read().await, chat.read().await];
    frames.sort_by_key(|frame| frame.get("method").is_some());
    assert_eq!(frames[0]["id"], 5);
    assert_eq!(frames[1]["method"], "session/cancel");
    assert_eq!(frames[1]["params"]["sessionId"], "a");
    chat.ended("new", "a", "cancelled").await;

    assert_eq!(chat.history_of("a").await, old, "still there to read");
    assert_eq!((&*old.answer, old.messages.len()), ("Old", 1));
    assert_eq!(old.messages[0].message.text, "Old task");
    assert_eq!(old.subagent.info.state, SubagentState::Interrupted);
    let known = chat.engine.subagents(thread).await.unwrap();
    let known: Vec<_> = known.into_iter().map(|known| known.info).collect();
    let ids: Vec<_> = known.iter().map(|known| known.id.clone()).collect();
    assert_eq!(ids, [id("a"), of("new", "a"), of("new", "a1")]);
    assert_eq!(known[2].parent, Some(of("new", "a")));
    let new = chat.history(of("new", "a")).await;
    assert_eq!(new.answer, "New");
    assert_eq!(new.messages[0].message.text, "New task");
}

#[tokio::test]
async fn a_load_restores_what_was_never_stored_once() {
    let whole = [
        message("Find the bug"),
        thought_by("Hm"),
        said("Looking"),
        json!({"sessionUpdate":"tool_call","toolCallId":"tool","title":"Edit","kind":"edit",
            "status":"completed","content":[{"type":"diff","path":"a.rs","newText":"x"}]}),
        said("Fixed it."),
        thought_by("Good"),
        said("Bye."),
    ];
    // Nothing is stored, as before the migration.
    let mut chat = TestChat::new().again(&whole).await;
    let all = chat.history_of("a").await;
    assert_eq!(all.answer, "Looking\n\nFixed it.\n\nBye.");
    assert_eq!(all.messages[0].message.text, "Find the bug");
    let thoughts: Vec<_> = all.thoughts.iter().map(|t| &*t.text).collect();
    assert_eq!(thoughts, ["Hm", "Good"]);
    assert_eq!(all.tools[0].call.status, ToolStatus::Done);
    assert_eq!(all.tools[0].place.at, "Looking".len());
    assert!(matches!(
        all.tools[0].call.content[..],
        [ToolContent::Diff { .. }]
    ));
    assert_eq!(all.apart, None);
    // New work goes on after it, and the next load knows of both.
    chat.session.send("go on".into()).unwrap();
    chat.prompted("go on").await;
    chat.started("chat", "a").await;
    chat.say("a", "More").await;
    assert_eq!(chat.activity("a").await, Activity::Text("\n\nMore".into()));
    let more = [&whole[..], &[said(" "), thought_by("?"), said("More")]].concat();
    for _ in 0..2 {
        chat = chat.again(&more).await;
        let now = chat.history_of("a").await;
        assert_eq!(now.answer, "Looking\n\nFixed it.\n\nBye.\n\nMore");
        assert_eq!((now.messages.len(), now.tools.len()), (1, 1));
        // Reasoning nobody saw, between two stored texts.
        assert_eq!(now.thoughts, all.thoughts);
        let apart = now.apart.expect("the agent's own account");
        assert_eq!(apart.thoughts.len(), 3);
        assert_eq!(
            apart.answer.trim_end(),
            "Looking\n\nFixed it.\n\nBye. \n\nMore"
        );
    }
    // An agent that tells less again takes nothing away.
    let chat = chat.again(&[]).await;
    assert!(chat.history_of("a").await.answer.ends_with("Bye.\n\nMore"));
}

#[tokio::test]
async fn a_load_restores_the_end_that_was_not_written() {
    let mut chat = TestChat::new();
    start_turn(&mut chat).await;
    chat.started("chat", "a").await;
    let call = |status: &str, output: &str| {
        json!({"sessionUpdate":"tool_call","toolCallId":"tool","title":"Run","kind":"execute",
            "status":status,"content":[{"type":"content","content":{"type":"text","text":output}}]})
    };
    for update in [said("Wait"), call("in_progress", "ha")] {
        chat.update("a", update).await;
        chat.activity("a").await;
    }
    let told = [said("Wait"), call("completed", "half"), said("Done.")];
    let mut first = None;
    for _ in 0..2 {
        chat = chat.again(&told).await;
        let now = chat.history_of("a").await;
        assert_eq!(now.answer, "Wait\n\nDone.");
        assert_eq!(now.tools.len(), 1);
        assert_eq!(now.tools[0].call.status, ToolStatus::Done);
        assert_eq!(
            now.tools[0].call.content,
            [ToolContent::Text("half".into())]
        );
        assert_eq!(now.apart, None);
        assert_eq!(*first.get_or_insert(now.clone()), now);
    }
}

/// The driver knows nothing of what these are about; the store does.
#[tokio::test]
async fn sparse_updates_after_a_load_keep_what_they_do_not_name() {
    let mut chat = TestChat::new();
    start_turn(&mut chat).await;
    chat.started("chat", "a").await;
    chat.started("chat", "b").await;
    let sent = json!({"sessionUpdate":"session_message","messageId":"sent","senderSessionId":"a",
        "recipientSessionId":"b","content":[{"type":"text","text":"Look"}]});
    let edit = json!({"sessionUpdate":"tool_call","toolCallId":"tool","title":"Edit","kind":"edit",
        "status":"completed","content":[{"type":"diff","path":"a.rs","newText":"x"}]});
    for update in [message("Find"), sent, edit] {
        chat.update("a", update).await;
        chat.activity("a").await;
    }
    let mut chat = chat.again(&[]).await;
    let chunk = |id: &str, text: &str| {
        json!({"sessionUpdate":"session_message_chunk","messageId":id,
            "content":{"type":"text","text":text}})
    };
    let mut task = SubagentMessage {
        id: "task".into(),
        sent: false,
        peer: Some(Peer::Main),
        text: "Find".into(),
    };
    for more in [" the", " bug"] {
        chat.update("a", chunk("task", more)).await;
        task.text += more;
        assert_eq!(chat.activity("a").await, Activity::Message(task.clone()));
    }
    chat.update("a", chunk("sent", " here")).await;
    let sent = SubagentMessage {
        id: "sent".into(),
        sent: true,
        peer: Some(Peer::Subagent(id("b"))),
        text: "Look here".into(),
    };
    assert_eq!(chat.activity("a").await, Activity::Message(sent.clone()));

    let diff = chat.history_of("a").await.tools[0].call.content.clone();
    let title = json!({"sessionUpdate":"tool_call_update","toolCallId":"tool","title":"Edit a.rs"});
    chat.update("a", title).await;
    let mut call = ToolCall {
        id: "tool".into(),
        kind: ToolKind::Edit,
        status: ToolStatus::Done,
        title: "Edit a.rs".into(),
        content: diff.clone(),
    };
    assert_eq!(chat.activity("a").await, Activity::Tool(call.clone()));
    for (output, shown) in [("sa", "sa"), ("ved", "saved")] {
        chat.update("a", streamed(output)).await;
        call.content = [&diff[..], &[ToolContent::Text(shown.into())]].concat();
        assert_eq!(chat.activity("a").await, Activity::Tool(call.clone()));
    }
    // One that really is new begins with nothing.
    let new = json!({"sessionUpdate":"tool_call_update","toolCallId":"new","title":"New"});
    chat.update("a", new).await;
    assert!(matches!(chat.activity("a").await, Activity::Tool(new)
        if new.title == "New" && new.status == ToolStatus::Pending && new.content.is_empty()));

    let chat = chat.again(&[]).await;
    let stored = chat.history_of("a").await;
    assert_eq!(stored.messages[0].message, task);
    assert_eq!(stored.messages[1].message, sent);
    assert_eq!(stored.tools[0].call, call);
    assert_eq!((stored.messages.len(), stored.tools.len()), (2, 2));
}

/// A driver lets go of finished calls when a new turn begins.
#[tokio::test]
async fn a_late_update_of_an_old_call_keeps_the_rest_of_it() {
    let mut chat = TestChat::new();
    let prompt = start_turn(&mut chat).await;
    chat.started("chat", "a").await;
    let call = json!({"sessionUpdate":"tool_call","toolCallId":"tool","title":"Run",
        "kind":"execute","status":"completed",
        "content":[{"type":"content","content":{"type":"text","text":"ok"}}]});
    chat.update("a", call).await;
    chat.activity("a").await;
    chat.ended("chat", "a", "end_turn").await;
    finish_turn(&mut chat, &prompt, "end_turn", AgentOutcome::Completed).await;
    chat.session.send("second".into()).unwrap();
    chat.prompted("second").await;
    let title = json!({"sessionUpdate":"tool_call_update","toolCallId":"tool","title":"Ran"});
    chat.update("a", title).await;
    let Activity::Tool(shown) = chat.activity("a").await else {
        panic!("expected a tool call");
    };
    assert_eq!((&*shown.title, shown.status), ("Ran", ToolStatus::Done));
    assert_eq!(shown.content, [ToolContent::Text("ok".into())]);
    assert_eq!(chat.history_of("a").await.tools[0].call, shown);
}

/// Stop of one subagent also ends what it was about to start.
#[tokio::test]
async fn what_a_stopped_child_started_before_it_heard_may_do_nothing() {
    let mut chat = TestChat::project_peer();
    let prompt = start_turn(&mut chat).await;
    let path = chat.files.path().join("file");
    std::fs::write(&path, "original").unwrap();
    for child in ["a", "b"] {
        chat.started("chat", child).await;
    }
    chat.started("a", "resting").await;
    chat.ended("a", "resting", "end_turn").await;
    chat.session.stop_subagent(id("a")).unwrap();
    assert_eq!(chat.read().await["params"]["sessionId"], "a");
    assert_eq!(chat.subagent().await.state, SubagentState::Unconfirmed);

    // Also when its parent was at rest, and deeper.
    for (parent, late) in [("a", "late"), ("late", "deep"), ("resting", "under")] {
        let late = chat.started(parent, late).await;
        assert_eq!(late.state, SubagentState::Unconfirmed, "{:?}", late.id);
    }
    for child in ["late", "deep", "under"] {
        chat.denied(child, &path).await;
    }
    // The parent confirms. What it sent before can still be on its way.
    chat.ended("chat", "a", "cancelled").await;
    let later = chat.started("a", "later").await;
    assert_eq!(later.state, SubagentState::Unconfirmed);
    for child in ["late", "later"] {
        chat.denied(child, &path).await;
    }
    assert_eq!(std::fs::read_to_string(&path).unwrap(), "original");
    // Nobody stopped the other one.
    let other = chat.started("b", "b1").await;
    assert_eq!(other.state, SubagentState::Running);
    let read = json!({"path":path});
    for child in ["b", "b1"] {
        let reply = chat
            .request_in(child, "fs/read_text_file", read.clone())
            .await;
        assert_eq!(reply["result"]["content"], "original", "{reply}");
    }
    // New work of the parent is confirmed, and so is what it starts then.
    chat.started("chat", "a").await;
    let new = chat.started("a", "new").await;
    assert_eq!(new.state, SubagentState::Running);
    let reply = chat
        .request_in("new", "fs/read_text_file", read.clone())
        .await;
    assert_eq!(reply["result"]["content"], "original", "{reply}");
    // The old ones first have to end.
    chat.report("a", "late", json!({"state":{"state":"running"}}))
        .await;
    chat.denied("late", &path).await;
    chat.ended("a", "late", "cancelled").await;
    chat.started("a", "late").await;
    let reply = chat.request_in("late", "fs/read_text_file", read).await;
    assert_eq!(reply["result"]["content"], "original", "{reply}");
    finish_turn(&mut chat, &prompt, "end_turn", AgentOutcome::Completed).await;
}

/// The same after the agent is gone as after a restart.
#[tokio::test]
async fn a_stop_nobody_confirmed_is_an_interruption() {
    let mut chat = TestChat::new();
    start_turn(&mut chat).await;
    chat.started("chat", "a").await;
    chat.report("chat", "b", json!({"title":"only named"}))
        .await;
    chat.subagent().await;
    chat.session.stop_subagent(id("a")).unwrap();
    chat.read().await;
    assert_eq!(chat.subagent().await.state, SubagentState::Unconfirmed);
    let chat = chat.again(&[]).await;
    let a = chat.history_of("a").await.subagent;
    assert_eq!(a.info.state, SubagentState::Interrupted);
    assert!(a.ended_at.is_some());
    let b = chat.history_of("b").await.subagent;
    assert_eq!(b.info.state, SubagentState::Unconfirmed);
    assert_eq!((b.started_at, b.ended_at), (None, None));
}
