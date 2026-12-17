use super::*;
use bc_core::AgentOutcome;

fn thread(id: u128, title: &str, at: i64) -> ThreadInfo {
    ThreadInfo {
        id: ThreadId(id),
        profile: "Claude Code".into(),
        title: title.into(),
        name: None,
        pinned: None,
        updated_at: at,
        project: None,
        agent_session: None,
        context: None,
        picks: Picks::default(),
    }
}

fn remember(setting: Setting, value: &str) -> Change {
    Change::Remember {
        thread: ThreadId(1),
        setting,
        value: value.into(),
    }
}

fn start(thread_id: u128, run: u128, prompt: &str, at: i64) -> Change {
    Change::StartRun {
        thread: Box::new(thread(thread_id, prompt, at)),
        run: RunId(run),
        prompt: prompt.into(),
        attachments: Vec::new(),
    }
}

fn block<T>(future: BoxFuture<'static, Result<T>>) -> Result<T> {
    futures::executor::block_on(future)
}

#[test]
fn last_model_survives_restart_without_a_thread() {
    let dir = tempfile::tempdir().unwrap();
    let store = SqliteStore::open(dir.path()).unwrap();
    assert_eq!(block(store.default_model()).unwrap(), None);
    let model = ModelPreference {
        profile: "Claude Code".into(),
        id: "opus".into(),
        label: "Opus 5.5".into(),
        effort: Some("high".into()),
    };
    for id in ["sonnet", "opus"] {
        block(store.commit(vec![Change::DefaultModel(ModelPreference {
            id: id.into(),
            ..model.clone()
        })]))
        .unwrap();
    }
    drop(store);
    let reopened = SqliteStore::open(dir.path()).unwrap();
    assert_eq!(block(reopened.default_model()).unwrap(), Some(model));
    assert!(block(reopened.threads()).unwrap().is_empty());
}

#[test]
fn a_turn_round_trips_with_text_and_permissions() {
    let dir = tempfile::tempdir().unwrap();
    let store = SqliteStore::open(dir.path()).unwrap();
    block(store.commit(vec![start(1, 10, "Fix the build", 100)])).unwrap();
    for text in ["Looking", " at it."] {
        block(store.commit(vec![Change::AppendText {
            run: RunId(10),
            text: text.into(),
        }]))
        .unwrap();
    }
    block(store.commit(vec![
        Change::PermissionAsked {
            run: RunId(10),
            id: 1,
            title: "cargo test".into(),
        },
        Change::PermissionAsked {
            run: RunId(10),
            id: 2,
            title: "rm -rf target".into(),
        },
        Change::PermissionAnswered {
            run: RunId(10),
            id: 1,
            choice: Some(("Allow".into(), true)),
        },
        Change::PermissionAnswered {
            run: RunId(10),
            id: 2,
            choice: None,
        },
        Change::QuestionAsked {
            run: RunId(10),
            id: 3,
            message: "Which cache?".into(),
        },
        Change::PermissionAnswered {
            run: RunId(10),
            id: 3,
            choice: Some(("Redis".into(), true)),
        },
        Change::FinishRun {
            run: RunId(10),
            status: RunStatus::Finished(AgentOutcome::Completed),
            at: 200,
        },
    ]))
    .unwrap();
    block(store.commit(vec![start(1, 11, "And now?", 300)])).unwrap();

    assert_eq!(
        block(store.threads()).unwrap(),
        vec![thread(1, "Fix the build", 300)]
    );
    let history = block(store.history(ThreadId(1))).unwrap();
    assert_eq!(history.len(), 2);
    assert_eq!(history[0].answer, "Looking at it.");
    assert_eq!(
        history[0].status,
        RunStatus::Finished(AgentOutcome::Completed)
    );
    assert_eq!(
        history[0].permissions,
        vec![
            StoredPermission {
                id: 1,
                title: "cargo test".into(),
                choice: Some(("Allow".into(), true)),
                place: history[0].permissions[0].place,
                question: false,
            },
            StoredPermission {
                id: 2,
                title: "rm -rf target".into(),
                choice: None,
                place: history[0].permissions[1].place,
                question: false,
            },
            StoredPermission {
                id: 3,
                title: "Which cache?".into(),
                choice: Some(("Redis".into(), true)),
                place: history[0].permissions[2].place,
                question: true,
            },
        ]
    );
    assert_eq!(history[1].prompt, "And now?");
    assert_eq!(history[1].status, RunStatus::Running);
}

#[test]
fn a_repeated_start_is_stored_once() {
    let dir = tempfile::tempdir().unwrap();
    let store = SqliteStore::open(dir.path()).unwrap();
    block(store.commit(vec![start(1, 10, "once", 1)])).unwrap();
    block(store.commit(vec![start(1, 10, "once", 2)])).unwrap();
    assert_eq!(block(store.history(ThreadId(1))).unwrap().len(), 1);
}

#[test]
fn restart_marks_open_runs_interrupted_and_keeps_results() {
    let dir = tempfile::tempdir().unwrap();
    {
        let store = SqliteStore::open(dir.path()).unwrap();
        block(store.commit(vec![
            start(1, 10, "done", 1),
            Change::FinishRun {
                run: RunId(10),
                status: RunStatus::Finished(AgentOutcome::Cancelled),
                at: 2,
            },
            start(1, 11, "in flight", 3),
            Change::AppendText {
                run: RunId(11),
                text: "partial".into(),
            },
        ]))
        .unwrap();
    }
    let store = SqliteStore::open(dir.path()).unwrap();
    let history = block(store.history(ThreadId(1))).unwrap();
    assert_eq!(
        history[0].status,
        RunStatus::Finished(AgentOutcome::Cancelled)
    );
    assert_eq!(history[1].status, RunStatus::Interrupted);
    assert_eq!(history[1].answer, "partial");
}

#[test]
fn a_terminal_status_is_never_overwritten() {
    let dir = tempfile::tempdir().unwrap();
    let store = SqliteStore::open(dir.path()).unwrap();
    let finish = |status| Change::FinishRun {
        run: RunId(10),
        status,
        at: 5,
    };
    block(store.commit(vec![
        start(1, 10, "x", 1),
        finish(RunStatus::Finished(AgentOutcome::Completed)),
        finish(RunStatus::Interrupted),
    ]))
    .unwrap();
    assert_eq!(
        block(store.history(ThreadId(1))).unwrap()[0].status,
        RunStatus::Finished(AgentOutcome::Completed)
    );
    assert!(block(store.commit(vec![finish(RunStatus::Running)])).is_err());
}

#[test]
fn a_failing_batch_leaves_nothing_behind() {
    let dir = tempfile::tempdir().unwrap();
    let store = SqliteStore::open(dir.path()).unwrap();
    let result = block(store.commit(vec![
        start(1, 10, "never", 1),
        Change::AppendText {
            run: RunId(99),
            text: "unknown run".into(),
        },
    ]));
    assert!(result.is_err());
    assert!(block(store.threads()).unwrap().is_empty());
    assert!(block(store.history(ThreadId(1))).unwrap().is_empty());
}

#[test]
fn archived_threads_are_hidden_until_used_again() {
    let dir = tempfile::tempdir().unwrap();
    let store = SqliteStore::open(dir.path()).unwrap();
    block(store.commit(vec![start(1, 10, "a", 1), start(2, 20, "b", 2)])).unwrap();
    block(store.commit(vec![Change::ArchiveThread(ThreadId(2))])).unwrap();
    let titles = |store: &SqliteStore| {
        block(store.threads())
            .unwrap()
            .into_iter()
            .map(|t| t.title)
            .collect::<Vec<_>>()
    };
    assert_eq!(titles(&store), ["a"]);
    block(store.commit(vec![start(2, 21, "again", 3)])).unwrap();
    assert_eq!(titles(&store), ["b", "a"]);
}

#[test]
fn only_one_instance_may_open_a_directory() {
    let dir = tempfile::tempdir().unwrap();
    let first = SqliteStore::open(dir.path()).unwrap();
    let error = SqliteStore::open(dir.path()).err().unwrap();
    assert!(
        error.downcast_ref::<AlreadyRunning>().is_some(),
        "{error:#}"
    );
    drop(first);
    SqliteStore::open(dir.path()).unwrap();
}

#[test]
fn a_newer_schema_is_refused_without_changes() {
    let dir = tempfile::tempdir().unwrap();
    drop(SqliteStore::open(dir.path()).unwrap());
    let db = dir.path().join("state.db");
    Connection::open(&db)
        .unwrap()
        .pragma_update(None, "user_version", SCHEMA + 1)
        .unwrap();
    let error = SqliteStore::open(dir.path()).err().unwrap();
    assert!(format!("{error:#}").contains("newer version"), "{error:#}");
    let version: i32 = Connection::open(&db)
        .unwrap()
        .query_row("PRAGMA user_version", [], |r| r.get(0))
        .unwrap();
    assert_eq!(version, SCHEMA + 1);
}

#[test]
fn project_agent_session_and_settings_are_kept() {
    let dir = tempfile::tempdir().unwrap();
    let store = SqliteStore::open(dir.path()).unwrap();
    let mut info = thread(1, "in a project", 1);
    info.project = Some(PathBuf::from("C:/work/app"));
    block(store.commit(vec![
        // Before the thread exists: ignored, as the engine repeats it later.
        Change::BindSession {
            thread: ThreadId(1),
            session: "early".into(),
        },
        Change::StartRun {
            thread: Box::new(info.clone()),
            run: RunId(10),
            prompt: "hi".into(),
            attachments: Vec::new(),
        },
        Change::BindSession {
            thread: ThreadId(1),
            session: "sess-1".into(),
        },
        remember(Setting::Mode, "default"),
        remember(Setting::Model, "kilo/deepseek/deepseek-v4"),
    ]))
    .unwrap();
    block(store.commit(vec![
        remember(Setting::Mode, "acceptEdits"),
        remember(Setting::Effort, "high"),
    ]))
    .unwrap();
    info.agent_session = Some("sess-1".into());
    info.picks = Picks {
        mode: Some("acceptEdits".into()),
        model: Some("kilo/deepseek/deepseek-v4".into()),
        effort: Some("high".into()),
    };
    assert_eq!(block(store.threads()).unwrap(), vec![info]);
}

#[test]
fn version_1_is_backed_up_and_migrated() {
    let dir = tempfile::tempdir().unwrap();
    let db = dir.path().join("state.db");
    {
        let connection = Connection::open(&db).unwrap();
        connection.execute_batch(MIGRATIONS[0]).unwrap();
        connection.pragma_update(None, "user_version", 1).unwrap();
        connection
            .execute(
                "INSERT INTO threads (id, profile, title, created_at, updated_at)
                 VALUES (?1, 'Codex', 'old', 1, 1)",
                [id_text(7)],
            )
            .unwrap();
    }
    let store = SqliteStore::open(dir.path()).unwrap();
    let threads = block(store.threads()).unwrap();
    assert_eq!(threads.len(), 1);
    assert_eq!(threads[0].title, "old");
    assert_eq!(threads[0].project, None);
    assert_eq!(threads[0].picks, Picks::default());
    let backups: Vec<_> = std::fs::read_dir(dir.path())
        .unwrap()
        .filter_map(|e| e.ok()?.file_name().into_string().ok())
        .filter(|name| name.starts_with("state-v1-"))
        .collect();
    assert_eq!(backups.len(), 1, "{backups:?}");
    let old: i32 = Connection::open(dir.path().join(&backups[0]))
        .unwrap()
        .query_row("PRAGMA user_version", [], |r| r.get(0))
        .unwrap();
    assert_eq!(old, 1);
}

fn catalog(profile: &str, models: &[&str]) -> ModelCatalog {
    ModelCatalog {
        profile: profile.into(),
        models: models
            .iter()
            .map(|id| Choice {
                id: (*id).into(),
                name: id.to_uppercase(),
                description: None,
                group: None,
            })
            .collect(),
    }
}

#[test]
fn version_13_keeps_the_default_model_and_learns_its_effort() {
    let dir = tempfile::tempdir().unwrap();
    {
        let connection = Connection::open(dir.path().join("state.db")).unwrap();
        for sql in &MIGRATIONS[..13] {
            connection.execute_batch(sql).unwrap();
        }
        connection.pragma_update(None, "user_version", 13).unwrap();
        connection
            .execute(
                "INSERT INTO default_model VALUES (1, 'Codex', 'astra', 'Astra')",
                [],
            )
            .unwrap();
    }
    let store = SqliteStore::open(dir.path()).unwrap();
    let mut model = block(store.default_model()).unwrap().unwrap();
    assert_eq!((model.id.as_str(), &model.effort), ("astra", &None));
    model.effort = Some("medium".into());
    block(store.commit(vec![Change::DefaultModel(model.clone())])).unwrap();
    drop(store);
    let reopened = SqliteStore::open(dir.path()).unwrap();
    assert_eq!(block(reopened.default_model()).unwrap(), Some(model));
}

#[test]
fn version_10_is_backed_up_and_gains_an_empty_model_catalog() {
    let dir = tempfile::tempdir().unwrap();
    {
        let connection = Connection::open(dir.path().join("state.db")).unwrap();
        for sql in &MIGRATIONS[..10] {
            connection.execute_batch(sql).unwrap();
        }
        connection.pragma_update(None, "user_version", 10).unwrap();
        connection
            .execute(
                "INSERT INTO default_model VALUES (1, 'Codex', 'astra', 'Astra')",
                [],
            )
            .unwrap();
    }
    let store = SqliteStore::open(dir.path()).unwrap();
    assert_eq!(block(store.default_model()).unwrap().unwrap().id, "astra");
    assert!(block(store.model_catalogs()).unwrap().is_empty());
    let saved = catalog("Codex", &["astra"]);
    block(store.commit(vec![Change::ModelCatalog(saved.clone())])).unwrap();
    assert_eq!(block(store.model_catalogs()).unwrap(), vec![saved]);
    let backup = std::fs::read_dir(dir.path())
        .unwrap()
        .filter_map(|e| e.ok()?.file_name().into_string().ok())
        .find(|name| name.starts_with("state-v10-"))
        .expect("a copy from before the migration");
    let old: i32 = Connection::open(dir.path().join(backup))
        .unwrap()
        .query_row("PRAGMA user_version", [], |r| r.get(0))
        .unwrap();
    assert_eq!(old, 10);
}

#[test]
fn a_model_catalog_survives_restart_with_every_field_in_order() {
    let dir = tempfile::tempdir().unwrap();
    let store = SqliteStore::open(dir.path()).unwrap();
    let mut saved = catalog("Kilo Code", &["z-last", "a-first"]);
    saved.models[0].description = Some("Fast".into());
    saved.models[0].group = Some("Free".into());
    block(store.commit(vec![Change::ModelCatalog(saved.clone())])).unwrap();
    drop(store);
    let reopened = SqliteStore::open(dir.path()).unwrap();
    assert_eq!(block(reopened.model_catalogs()).unwrap(), vec![saved]);
}

#[test]
fn a_newer_catalog_replaces_only_its_own_providers_list() {
    let dir = tempfile::tempdir().unwrap();
    let store = SqliteStore::open(dir.path()).unwrap();
    let save = |list: ModelCatalog| {
        block(store.commit(vec![Change::ModelCatalog(list)])).unwrap();
    };
    // The same model id may be offered by two providers.
    let claude = catalog("Claude Code", &["default", "opus"]);
    save(claude.clone());
    save(catalog("Codex", &["default", "old-1", "old-2"]));
    let codex = catalog("Codex", &["new"]);
    save(codex.clone());
    assert_eq!(
        block(store.model_catalogs()).unwrap(),
        vec![claude.clone(), codex]
    );
    save(catalog("Codex", &[]));
    assert_eq!(block(store.model_catalogs()).unwrap(), vec![claude]);
}

#[test]
fn provider_switches_survive_restart_and_default_to_enabled() {
    let dir = tempfile::tempdir().unwrap();
    let store = SqliteStore::open(dir.path()).unwrap();
    assert!(block(store.disabled_providers()).unwrap().is_empty());
    let switch = |profile: &str, enabled| Change::EnableProvider {
        profile: profile.into(),
        enabled,
    };
    block(store.commit(vec![
        switch("Kilo Code", false),
        switch("Codex", false),
        switch("Claude Code", true),
    ]))
    .unwrap();
    block(store.commit(vec![switch("Codex", true)])).unwrap();
    drop(store);
    let reopened = SqliteStore::open(dir.path()).unwrap();
    assert_eq!(block(reopened.disabled_providers()).unwrap(), ["Kilo Code"]);
}

#[test]
fn choice_names_survive_restart_and_are_renamed_in_place() {
    let dir = tempfile::tempdir().unwrap();
    let store = SqliteStore::open(dir.path()).unwrap();
    let name = |setting, id: &str, name: &str| ChoiceName {
        profile: "Claude Code".into(),
        setting,
        id: id.into(),
        name: name.into(),
    };
    for label in ["Haiku", "Haiku 5.5"] {
        block(store.commit(vec![Change::ChoiceName(name(
            Setting::Model,
            "haiku",
            label,
        ))]))
        .unwrap();
    }
    block(store.commit(vec![Change::ChoiceName(name(
        Setting::Mode,
        "default",
        "Manual",
    ))]))
    .unwrap();
    drop(store);
    let reopened = SqliteStore::open(dir.path()).unwrap();
    let mut names = block(reopened.choice_names()).unwrap();
    names.sort_by(|a, b| a.id.cmp(&b.id));
    assert_eq!(
        names,
        [
            name(Setting::Mode, "default", "Manual"),
            name(Setting::Model, "haiku", "Haiku 5.5")
        ]
    );
}

#[test]
fn the_color_mode_survives_restart_and_defaults_to_the_system() {
    let dir = tempfile::tempdir().unwrap();
    let store = SqliteStore::open(dir.path()).unwrap();
    assert_eq!(block(store.color_mode()).unwrap(), ColorMode::System);
    for mode in [ColorMode::Dark, ColorMode::Light] {
        block(store.commit(vec![Change::ColorMode(mode)])).unwrap();
    }
    drop(store);
    let reopened = SqliteStore::open(dir.path()).unwrap();
    assert_eq!(block(reopened.color_mode()).unwrap(), ColorMode::Light);
}

#[test]
fn the_file_panel_width_survives_restart() {
    let dir = tempfile::tempdir().unwrap();
    let store = SqliteStore::open(dir.path()).unwrap();
    assert_eq!(block(store.files_width()).unwrap(), None);
    for width in [320, 612] {
        block(store.commit(vec![Change::FilesWidth(width)])).unwrap();
    }
    drop(store);
    let reopened = SqliteStore::open(dir.path()).unwrap();
    assert_eq!(block(reopened.files_width()).unwrap(), Some(612));
}

#[test]
fn languages_switched_off_survive_restart() {
    let dir = tempfile::tempdir().unwrap();
    let store = SqliteStore::open(dir.path()).unwrap();
    assert!(block(store.disabled_languages()).unwrap().is_empty());
    let off = std::collections::BTreeSet::from(["rust".to_owned(), "typescript".to_owned()]);
    block(store.commit(vec![Change::DisabledLanguages(off.clone())])).unwrap();
    drop(store);
    let store = SqliteStore::open(dir.path()).unwrap();
    assert_eq!(block(store.disabled_languages()).unwrap(), off);
    block(store.commit(vec![Change::DisabledLanguages(Default::default())])).unwrap();
    assert!(block(store.disabled_languages()).unwrap().is_empty());
}

#[test]
fn tool_calls_keep_their_place_and_take_later_content() {
    use bc_engine::{Place, ToolCall, ToolContent, ToolKind, ToolStatus};
    let dir = tempfile::tempdir().unwrap();
    let call = |status, content| Change::Tool {
        run: RunId(10),
        call: ToolCall {
            id: "t1".into(),
            kind: ToolKind::Edit,
            status,
            title: "Write todo.js".into(),
            content,
        },
    };
    let text = |text: &str| Change::AppendText {
        run: RunId(10),
        text: text.into(),
    };
    let diff = ToolContent::Diff {
        path: "todo.js".into(),
        old: None,
        new: "x = 1\n".into(),
    };
    {
        let store = SqliteStore::open(dir.path()).unwrap();
        block(store.commit(vec![
            start(1, 10, "x", 1),
            // Two bytes per letter: the place counts bytes, not characters.
            text("Zażółć"),
            call(ToolStatus::Pending, vec![]),
            Change::PermissionAsked {
                run: RunId(10),
                id: 1,
                title: "Write todo.js".into(),
            },
            text("Gotowe."),
            call(
                ToolStatus::Done,
                vec![diff.clone(), ToolContent::Text("ok".into())],
            ),
        ]))
        .unwrap();
    }
    let store = SqliteStore::open(dir.path()).unwrap();
    let run = block(store.history(ThreadId(1))).unwrap().remove(0);
    let at = "Zażółć".len();
    assert_eq!(run.tools.len(), 1);
    assert_eq!(run.tools[0].place, Place { at, order: 0 });
    assert_eq!(run.permissions[0].place, Place { at, order: 1 });
    assert_eq!(run.tools[0].call.status, ToolStatus::Done);
    assert_eq!(
        run.tools[0].call.content,
        vec![diff, ToolContent::Text("ok".into())]
    );
}

#[test]
fn version_15_keeps_its_turns_and_takes_reasoning() {
    use bc_engine::Place;
    let dir = tempfile::tempdir().unwrap();
    {
        let connection = Connection::open(dir.path().join("state.db")).unwrap();
        for sql in &MIGRATIONS[..15] {
            connection.execute_batch(sql).unwrap();
        }
        connection.pragma_update(None, "user_version", 15).unwrap();
        connection
            .execute(
                "INSERT INTO threads (id, profile, title, created_at, updated_at)
                 VALUES (?1, 'Codex', 'old', 1, 1)",
                [id_text(1)],
            )
            .unwrap();
        connection
            .execute(
                "INSERT INTO runs (id, thread_id, seq, prompt, answer, status, started_at)
                 VALUES (?2, ?1, 1, 'question', 'answer', 'completed', 1)",
                [id_text(1), id_text(10)],
            )
            .unwrap();
    }
    let thought = |run, id, text: &str| Change::Thought {
        run: RunId(run),
        id,
        text: text.into(),
    };
    {
        let store = SqliteStore::open(dir.path()).unwrap();
        let old = block(store.history(ThreadId(1))).unwrap().remove(0);
        assert_eq!((&*old.answer, old.thoughts.len()), ("answer", 0));
        block(store.commit(vec![
            start(1, 11, "x", 2),
            thought(11, 0, "Find "),
            Change::AppendText {
                run: RunId(11),
                text: "Zażółć".into(),
            },
            thought(11, 1, "Next."),
            // What comes later goes to the block, not to the end.
            thought(11, 0, "it."),
            Change::PermissionAsked {
                run: RunId(11),
                id: 1,
                title: "Write".into(),
            },
        ]))
        .unwrap();
        assert!(block(store.commit(vec![thought(99, 0, "no turn")])).is_err());
    }
    let store = SqliteStore::open(dir.path()).unwrap();
    let run = block(store.history(ThreadId(1))).unwrap().remove(1);
    let at = "Zażółć".len();
    let told: Vec<_> = run.thoughts.iter().map(|t| (&*t.text, t.place)).collect();
    assert_eq!(
        told,
        [
            ("Find it.", Place { at: 0, order: 0 }),
            ("Next.", Place { at, order: 1 }),
        ]
    );
    assert_eq!(run.permissions[0].place, Place { at, order: 2 });
}

#[test]
fn usage_migrates_from_v11_and_survives_restart() -> Result<()> {
    let dir = tempfile::tempdir()?;
    let path = dir.path().join("state.db");
    let db = Connection::open(&path)?;
    for sql in &MIGRATIONS[..11] {
        db.execute_batch(sql)?;
    }
    db.pragma_update(None, "user_version", 11)?;
    db.execute("INSERT INTO threads (id,profile,title,created_at,updated_at) VALUES (?1,'Codex','test',1,1)",[id_text(1)])?;
    db.execute("INSERT INTO runs (id,thread_id,seq,prompt,status,started_at) VALUES (?1,?2,1,'test','completed',1)",[id_text(1),id_text(1)])?;
    drop(db);
    let store = SqliteStore::open(dir.path())?;
    assert_eq!(
        Connection::open(path)?.query_row("PRAGMA user_version", [], |row| row.get::<_, i32>(0))?,
        SCHEMA
    );
    let thread = ThreadId(1);
    assert_eq!(block(store.history(thread))?[0].usage, RunUsage::default());
    assert_eq!(block(store.threads())?[0].context, None);
    assert!(block(store.quotas())?.is_empty());
    let cost = Cost {
        micros: 12345,
        currency: "USD".into(),
    };
    let usage = RunUsage {
        cost: Some(Cost {
            micros: 0,
            ..cost.clone()
        }),
        tokens: Some(Tokens {
            total: 150,
            input: 100,
            output: 50,
            cache_read: Some(20),
            cache_write: Some(1),
            thought: None,
        }),
    };
    let context = Some(ContextWindow {
        used: 53000,
        size: 200000,
    });
    let windows = vec![QuotaWindow {
        basis_points: 2350,
        window: Some("PT5H".into()),
        resets_at: Some("2026-12-15T12:34:56Z".into()),
    }];
    block(store.commit(vec![
        start(1, 2, "new", 2),
        Change::BindSession {
            thread,
            session: "saved".into(),
        },
        Change::Usage {
            run: RunId(2),
            usage: usage.clone(),
        },
        Change::SessionUsage {
            thread,
            context,
            session_cost: Some(cost.clone()),
        },
        Change::FinishRun {
            run: RunId(2),
            status: RunStatus::Finished(AgentOutcome::Completed),
            at: 3,
        },
        Change::Quota {
            profile: "Codex".into(),
            windows: windows.clone(),
        },
        Change::Quota {
            profile: "Claude Code".into(),
            windows: windows.clone(),
        },
        Change::Quota {
            profile: "Codex".into(),
            windows: Vec::new(),
        },
    ]))?;
    drop(store);
    let store = SqliteStore::open(dir.path())?;
    assert_eq!(block(store.history(thread))?[1].usage, usage);
    assert_eq!(block(store.threads())?[0].context, context);
    assert_eq!(
        block(store.quotas())?,
        Quotas::from([("Claude Code".into(), windows)])
    );
    block(store.commit(vec![Change::BindSession {
        thread,
        session: "saved".into(),
    }]))?;
    assert_eq!(block(store.session_cost(thread))?, Some(cost));
    block(store.commit(vec![Change::BindSession {
        thread,
        session: "fresh".into(),
    }]))?;
    assert_eq!(block(store.session_cost(thread))?, None);
    assert_eq!(block(store.threads())?[0].context, None);
    Ok(())
}

#[test]
fn update_handover_waits_for_sessions_and_the_last_queued_commit() {
    use bc_engine::{
        ReadyUpdate, UpdateError, UpdateMode, UpdatePhase, UpdateState, UpdateSummary, Updates,
        updates::{Activity, ApplyOutcome, UpdateInstaller},
    };

    struct Installer(PathBuf);
    impl UpdateInstaller for Installer {
        fn apply(&self, _: &ReadyUpdate, restart: bool) -> Result<(), UpdateError> {
            assert!(restart);
            // The final connection has closed, but a second instance cannot
            // open the store during package verification and hand-over.
            assert!(!self.0.join("state.db-wal").exists());
            assert!(!self.0.join("state.db-shm").exists());
            assert!(matches!(SqliteStore::open(&self.0), Err(e) if e.is::<AlreadyRunning>()));
            // The main file alone must now contain the last turn.
            let snapshot = self.0.join("snapshot");
            std::fs::create_dir(&snapshot).unwrap();
            std::fs::copy(self.0.join("state.db"), snapshot.join("state.db")).unwrap();
            check_turn(&snapshot);
            Ok(())
        }
    }

    fn check_turn(path: &Path) {
        let reopened = SqliteStore::open(path).unwrap();
        let runs = block(reopened.history(ThreadId(1))).unwrap();
        assert_eq!(runs.len(), 1);
        assert_eq!(runs[0].answer, "Final answer");
        assert_eq!(runs[0].status, RunStatus::Finished(AgentOutcome::Completed));
    }

    let dir = tempfile::tempdir().unwrap();
    let store = Arc::new(SqliteStore::open(dir.path()).unwrap());
    block(store.commit(vec![start(1, 10, "Last turn", 100)])).unwrap();
    let updates = Updates::fixed(UpdateState {
        phase: UpdatePhase::Ready(ReadyUpdate {
            summary: UpdateSummary {
                version: "0.3.0".into(),
                tag: "v0.3.0".into(),
                size: 1,
                notes: String::new(),
            },
            package: dir.path().join("package.nupkg"),
        }),
        mode: UpdateMode::Automatic,
        last_checked: None,
        deferred: Vec::new(),
    })
    .with_installer(Arc::new(Installer(dir.path().into())));
    let runtime = tokio::runtime::Runtime::new().unwrap();
    let session = store.clone();
    runtime.spawn(async move {
        std::future::pending::<()>().await;
        drop(session);
    });
    // The writer owns this job even when no UI task awaits its reply.
    drop(store.commit(vec![
        Change::AppendText {
            run: RunId(10),
            text: "Final answer".into(),
        },
        Change::FinishRun {
            run: RunId(10),
            status: RunStatus::Finished(AgentOutcome::Completed),
            at: 200,
        },
    ]));
    assert_eq!(
        updates.request_apply(Activity::default(), true),
        ApplyOutcome::Queued
    );
    assert!(!dir.path().join("snapshot").exists());
    drop(runtime);
    updates
        .install_on_exit(|| {
            store
                .close_for_update()
                .map_err(|error| UpdateError::Storage(error.to_string()))
        })
        .unwrap();
    assert!(dir.path().join("snapshot").is_dir());
    check_turn(dir.path());
}

#[test]
fn a_live_owner_or_failed_write_prevents_update_shutdown() {
    let dir = tempfile::tempdir().unwrap();
    let store = Arc::new(SqliteStore::open(dir.path()).unwrap());
    assert!(store.clone().close_for_update().is_err());
    drop(store.commit(vec![Change::AppendText {
        run: RunId(99),
        text: "unknown turn".into(),
    }]));
    assert!(store.close_for_update().is_err());
}

#[test]
fn a_reader_pinning_the_wal_prevents_handover() {
    let dir = tempfile::tempdir().unwrap();
    let store = Arc::new(SqliteStore::open(dir.path()).unwrap());
    block(store.call(|connection| {
        connection.busy_timeout(std::time::Duration::ZERO)?;
        Ok(())
    }))
    .unwrap();
    let reader = Connection::open(dir.path().join("state.db")).unwrap();
    reader
        .execute_batch("BEGIN; SELECT * FROM threads;")
        .unwrap();
    block(store.commit(vec![start(1, 10, "Last turn", 100)])).unwrap();
    assert!(
        store
            .close_for_update()
            .unwrap_err()
            .to_string()
            .contains("WAL")
    );
    drop(reader);
    let reopened = SqliteStore::open(dir.path()).unwrap();
    assert_eq!(block(reopened.threads()).unwrap().len(), 1);
}

#[test]
fn trial_migrations_are_isolated_until_first_frame() -> Result<()> {
    let dir = tempfile::tempdir()?;
    let db = dir.path().join("state.db");
    let store = Arc::new(SqliteStore::open(dir.path())?);
    block(store.commit(vec![start(1, 10, "Last turn", 100)]))?;
    drop(store.close_for_update()?);
    let original = std::fs::read(&db)?;
    let trial = Arc::new(SqliteStore::open_locked(
        SqliteStore::lock(dir.path())?,
        true,
    )?);
    assert_eq!(block(trial.threads())?.len(), 1);
    assert!(block(trial.commit(vec![start(2, 20, "Premature", 200)])).is_err());
    assert_eq!(std::fs::read(&db)?, original);
    assert!(SqliteStore::lock(dir.path()).is_err());
    assert!(trial.close_for_update().is_err());
    let trial = Arc::new(SqliteStore::open_locked(
        SqliteStore::lock(dir.path())?,
        true,
    )?);
    trial.confirm_update()?;
    assert!(!dir.path().join("update-trial.db").exists());
    block(trial.commit(vec![start(2, 20, "New turn", 200)]))?;
    drop(trial.close_for_update()?);
    let reopened = SqliteStore::open(dir.path())?;
    assert_eq!(block(reopened.threads())?.len(), 2);
    Ok(())
}

fn message(id: u128, text: &str) -> QueuedMessage {
    QueuedMessage {
        id: RunId(id),
        text: text.into(),
        attachments: Vec::new(),
    }
}

/// As the pump does: look at the first message, then take it.
fn take_next(store: &SqliteStore, thread: ThreadId) -> (Option<QueuedMessage>, Queue) {
    let queue = block(store.queue(thread)).unwrap();
    let first = queue.messages.first().cloned();
    block(store.start_queued(thread, first.unwrap_or(message(0, "none")))).unwrap()
}

fn queue_op(store: &SqliteStore, change: QueueChange) -> QueueReply {
    block(store.change_queue(ThreadId(1), change)).unwrap()
}

fn add(store: &SqliteStore, id: u128, text: &str) -> QueueReply {
    queue_op(store, QueueChange::Add(message(id, text)))
}

fn finish(run: u128, status: RunStatus) -> Change {
    Change::FinishRun {
        run: RunId(run),
        status,
        at: 1,
    }
}

#[test]
fn queued_messages_start_once_in_order_and_in_their_latest_version() {
    let dir = tempfile::tempdir().unwrap();
    let store = SqliteStore::open(dir.path()).unwrap();
    // Nothing to attach to yet: refused, and no trace left.
    assert!(!add(&store, 19, "too early").accepted);
    block(store.commit(vec![start(1, 10, "first", 100)])).unwrap();
    for (id, text) in [(20, "a"), (21, "b"), (22, "c"), (23, "d")] {
        assert!(add(&store, id, text).accepted);
    }
    assert!(queue_op(&store, QueueChange::Remove(RunId(21))).accepted);
    let edited = queue_op(&store, QueueChange::Edit(message(22, "c, changed")));
    assert!(edited.accepted);
    assert_eq!(
        edited.queue.messages,
        [
            message(20, "a"),
            message(22, "c, changed"),
            message(23, "d")
        ]
    );
    let mut revision = edited.queue.revision;
    for (id, text) in [(20, "a"), (22, "c, changed"), (23, "d")] {
        let (taken, queue) = take_next(&store, ThreadId(1));
        assert_eq!(taken, Some(message(id, text)));
        assert!(queue.revision > revision);
        revision = queue.revision;
        // Too late to change or remove what is already a turn.
        let late = queue_op(&store, QueueChange::Edit(message(id, "late")));
        assert!(!late.accepted);
        assert!(!queue_op(&store, QueueChange::Remove(RunId(id))).accepted);
    }
    assert_eq!(take_next(&store, ThreadId(1)).0, None);
    let prompts: Vec<_> = block(store.history(ThreadId(1)))
        .unwrap()
        .into_iter()
        .map(|run| run.prompt)
        .collect();
    assert_eq!(prompts, ["first", "a", "c, changed", "d"]);
    // A refusal is no failed write: an update may still close the store.
    Arc::new(store).close_for_update().unwrap();
}

#[test]
fn a_queue_waits_for_the_user_after_a_restart() {
    let dir = tempfile::tempdir().unwrap();
    {
        let store = SqliteStore::open(dir.path()).unwrap();
        block(store.commit(vec![start(1, 10, "first", 100), start(2, 11, "other", 100)])).unwrap();
        add(&store, 20, "a");
        add(&store, 21, "b");
        // The application dies right after taking the first message.
        take_next(&store, ThreadId(1));
    }
    let store = SqliteStore::open(dir.path()).unwrap();
    let queue = block(store.queue(ThreadId(1))).unwrap();
    assert_eq!(queue.paused, Some(PauseReason::Restarted));
    assert_eq!(queue.messages, [message(21, "b")]);
    // The list of threads learns it without opening any of them.
    assert_eq!(block(store.queues()).unwrap(), [(ThreadId(1), queue)]);
    assert_eq!(block(store.queue(ThreadId(2))).unwrap(), Queue::default());
    let runs = block(store.history(ThreadId(1))).unwrap();
    assert_eq!(runs[1].prompt, "a");
    assert_eq!(runs[1].status, RunStatus::Interrupted);
    assert_eq!(take_next(&store, ThreadId(1)).0, None);
    assert!(queue_op(&store, QueueChange::Resume).queue.live());
    let (taken, _) = take_next(&store, ThreadId(1));
    assert_eq!(taken, Some(message(21, "b")));
}

#[test]
fn a_dropped_store_has_closed_the_database_before_the_next_one_opens() {
    let dir = tempfile::tempdir().unwrap();
    for id in 0..50 {
        let store = SqliteStore::open(dir.path()).unwrap();
        // Not awaited: what was accepted is written before the store is gone.
        drop(store.commit(vec![start(id, id, "text", 100)]));
        drop(store);
        // The last connection to close takes the write-ahead log with it.
        assert!(!dir.path().join("state.db-wal").exists());
    }
    let store = SqliteStore::open(dir.path()).unwrap();
    assert_eq!(block(store.history(ThreadId(49))).unwrap().len(), 1);
}

#[test]
fn a_pause_commits_with_the_turn_and_ends_when_the_user_sends() {
    let dir = tempfile::tempdir().unwrap();
    let store = SqliteStore::open(dir.path()).unwrap();
    let stopped = RunStatus::Finished(AgentOutcome::Cancelled);
    block(store.commit(vec![
        start(1, 10, "first", 100),
        finish(10, stopped),
        Change::PauseQueue(ThreadId(1), PauseReason::Stopped),
    ]))
    .unwrap();
    // Sent directly with nothing waiting: the old pause is over.
    block(store.commit(vec![start(1, 11, "second", 200)])).unwrap();
    assert_eq!(block(store.queue(ThreadId(1))).unwrap().paused, None);
    block(store.commit(vec![Change::PauseQueue(ThreadId(1), PauseReason::Failed)])).unwrap();
    // Added just after the failure: it waits, also when another turn starts.
    assert_eq!(
        add(&store, 20, "late").queue.paused,
        Some(PauseReason::Failed)
    );
    block(store.commit(vec![start(1, 12, "third", 300)])).unwrap();
    let queue = queue_op(&store, QueueChange::Pause(PauseReason::Disconnected)).queue;
    assert_eq!(queue.paused, Some(PauseReason::Failed), "the first reason");
}

#[test]
fn archived_threads_and_disabled_providers_send_nothing() {
    let dir = tempfile::tempdir().unwrap();
    let store = SqliteStore::open(dir.path()).unwrap();
    block(store.commit(vec![start(1, 10, "first", 100)])).unwrap();
    add(&store, 20, "a");
    let switch = |enabled| Change::EnableProvider {
        profile: "Claude Code".into(),
        enabled,
    };
    block(store.commit(vec![switch(false)])).unwrap();
    let (taken, queue) = take_next(&store, ThreadId(1));
    assert_eq!(
        (taken, queue.paused),
        (None, Some(PauseReason::ProviderDisabled))
    );
    queue_op(&store, QueueChange::Resume);
    block(store.commit(vec![switch(true), Change::ArchiveThread(ThreadId(1))])).unwrap();
    let queue = block(store.queue(ThreadId(1))).unwrap();
    assert_eq!(queue.paused, Some(PauseReason::Archived));
    queue_op(&store, QueueChange::Resume);
    assert_eq!(take_next(&store, ThreadId(1)).0, None);
    assert!(!add(&store, 21, "b").accepted);
    assert_eq!(block(store.history(ThreadId(1))).unwrap().len(), 1);
}

#[test]
fn a_message_that_cannot_become_a_turn_stays_queued() {
    let dir = tempfile::tempdir().unwrap();
    let store = SqliteStore::open(dir.path()).unwrap();
    block(store.commit(vec![start(1, 10, "first", 100)])).unwrap();
    add(&store, 20, "a");
    block(store.call(|connection| {
        Ok(connection.execute_batch(
            "CREATE TRIGGER full BEFORE INSERT ON runs BEGIN SELECT RAISE(ABORT, 'full'); END",
        )?)
    }))
    .unwrap();
    assert!(block(store.start_queued(ThreadId(1), message(20, "a"))).is_err());
    let queue = block(store.queue(ThreadId(1))).unwrap();
    assert_eq!(queue.messages, [message(20, "a")]);
    assert_eq!(block(store.history(ThreadId(1))).unwrap().len(), 1);
}

#[test]
fn version_12_keeps_its_data_and_gains_an_empty_queue() {
    let dir = tempfile::tempdir().unwrap();
    {
        let connection = Connection::open(dir.path().join("state.db")).unwrap();
        for sql in &MIGRATIONS[..12] {
            connection.execute_batch(sql).unwrap();
        }
        connection.pragma_update(None, "user_version", 12).unwrap();
        connection
            .execute(
                "INSERT INTO threads (id, profile, title, created_at, updated_at, agent_session,
                 context_used, context_size) VALUES (?1, 'Codex', 'old', 1, 1, 'saved', 5, 10)",
                [id_text(1)],
            )
            .unwrap();
        connection
            .execute(
                "INSERT INTO runs (id, thread_id, seq, prompt, answer, status, started_at)
                 VALUES (?1, ?2, 1, 'question', 'answer', 'completed', 1)",
                [id_text(10), id_text(1)],
            )
            .unwrap();
    }
    let store = SqliteStore::open(dir.path()).unwrap();
    let threads = block(store.threads()).unwrap();
    assert_eq!(threads[0].agent_session.as_deref(), Some("saved"));
    assert_eq!(
        threads[0].context,
        Some(ContextWindow { used: 5, size: 10 })
    );
    let runs = block(store.history(ThreadId(1))).unwrap();
    assert_eq!((&*runs[0].prompt, &*runs[0].answer), ("question", "answer"));
    assert_eq!(block(store.queue(ThreadId(1))).unwrap(), Queue::default());
    assert!(add(&store, 20, "a").queue.live());
    let backup = std::fs::read_dir(dir.path())
        .unwrap()
        .filter_map(|e| e.ok()?.file_name().into_string().ok())
        .any(|name| name.starts_with("state-v12-"));
    assert!(backup);
}

fn attachments() -> Vec<Attachment> {
    vec![
        Attachment {
            name: "zażółć.txt".into(),
            size: 5,
            source: Source::File("/tmp/zażółć.txt".into()),
        },
        Attachment {
            name: "shot.webp".into(),
            size: 9,
            source: Source::Image {
                sha256: "ab".repeat(32),
                kind: ImageKind::Webp,
            },
        },
    ]
}

#[test]
fn attachments_go_from_the_queue_to_the_history_and_survive_restarts() {
    let dir = tempfile::tempdir().unwrap();
    let with = |id, text: &str, attachments| QueuedMessage {
        attachments,
        ..message(id, text)
    };
    let sent = with(20, "", attachments());
    {
        let store = SqliteStore::open(dir.path()).unwrap();
        let Change::StartRun { thread, .. } = start(1, 10, "first", 100) else {
            unreachable!()
        };
        block(store.commit(vec![Change::StartRun {
            thread,
            run: RunId(10),
            prompt: "first".into(),
            attachments: attachments(),
        }]))
        .unwrap();
        assert!(queue_op(&store, QueueChange::Add(sent.clone())).accepted);
        let other = with(21, "other", attachments());
        assert!(queue_op(&store, QueueChange::Add(other)).accepted);
        // The second message loses one of them, the third all with itself.
        let edited = with(21, "other", attachments()[1..].to_vec());
        let reply = queue_op(&store, QueueChange::Edit(edited.clone()));
        assert_eq!(reply.queue.messages, [sent.clone(), edited]);
        queue_op(&store, QueueChange::Add(with(22, "x", attachments())));
        queue_op(&store, QueueChange::Remove(RunId(22)));
    }
    let store = SqliteStore::open(dir.path()).unwrap();
    queue_op(&store, QueueChange::Resume);
    // A message checked in an older version is not taken.
    let stale = with(20, "", attachments()[1..].to_vec());
    let (none, queue) = block(store.start_queued(ThreadId(1), stale)).unwrap();
    assert!(none.is_none() && queue.live());
    assert_eq!(take_next(&store, ThreadId(1)).0, Some(sent));
    let runs = block(store.history(ThreadId(1))).unwrap();
    assert_eq!(runs.len(), 2);
    assert!(runs.iter().all(|run| run.attachments == attachments()));
    assert_eq!(store.copies_in_use().unwrap().len(), 1);
    let text = Attachment {
        name: "Pasted text.txt".into(),
        size: 1,
        source: Source::File(format!("/data/attachments/{}.txt", "cd".repeat(32)).into()),
    };
    queue_op(&store, QueueChange::Add(with(23, "", vec![text])));
    assert!(store.copies_in_use().unwrap().contains(&"cd".repeat(32)));
    queue_op(&store, QueueChange::Remove(RunId(23)));
    let rows: i64 = block(store.call(|connection| {
        Ok(connection.query_row("SELECT COUNT(*) FROM attachments", [], |row| row.get(0))?)
    }))
    .unwrap();
    assert_eq!(rows, 5);
}

#[test]
fn a_withdrawn_turn_leaves_no_trace_but_keeps_a_used_thread() {
    let dir = tempfile::tempdir().unwrap();
    let store = SqliteStore::open(dir.path()).unwrap();
    let withdraw = |run| block(store.commit(vec![Change::WithdrawRun(RunId(run))])).unwrap();
    block(store.commit(vec![start(1, 10, "a", 1), start(2, 20, "b", 1)])).unwrap();
    block(store.commit(vec![start(2, 21, "c", 2), start(3, 30, "d", 1)])).unwrap();
    block(store.change_queue(ThreadId(3), QueueChange::Add(message(31, "e")))).unwrap();
    for run in [10, 21, 30, 99] {
        withdraw(run);
    }
    let mut threads: Vec<_> = block(store.threads()).unwrap();
    threads.sort_by_key(|thread| thread.id.0);
    let ids: Vec<_> = threads.iter().map(|thread| thread.id.0).collect();
    assert_eq!(ids, [2, 3]);
    assert_eq!(block(store.history(ThreadId(2))).unwrap().len(), 1);
    assert_eq!(block(store.queue(ThreadId(3))).unwrap().messages.len(), 1);
}

#[test]
fn version_14_keeps_its_messages_and_takes_attachments() {
    let dir = tempfile::tempdir().unwrap();
    {
        let connection = Connection::open(dir.path().join("state.db")).unwrap();
        for sql in &MIGRATIONS[..14] {
            connection.execute_batch(sql).unwrap();
        }
        connection.pragma_update(None, "user_version", 14).unwrap();
        let ids = [id_text(1), id_text(10), id_text(20)];
        for sql in [
            "INSERT INTO threads (id, profile, title, created_at, updated_at)
             VALUES (?1, 'Codex', 'old', 1, 1)",
            "INSERT INTO runs (id, thread_id, seq, prompt, status, started_at)
             VALUES (?2, ?1, 1, 'question', 'completed', 1)",
            "INSERT INTO queued_messages (id, thread_id, seq, text) VALUES (?3, ?1, 1, 'waits')",
        ] {
            let mut insert = connection.prepare(sql).unwrap();
            let used = insert.parameter_count();
            insert
                .execute(rusqlite::params_from_iter(&ids[..used]))
                .unwrap();
        }
    }
    let store = SqliteStore::open(dir.path()).unwrap();
    let runs = block(store.history(ThreadId(1))).unwrap();
    assert_eq!(
        (&*runs[0].prompt, runs[0].attachments.len()),
        ("question", 0)
    );
    let queue = block(store.queue(ThreadId(1))).unwrap();
    assert_eq!(queue.messages, [message(20, "waits")]);
    let edited = QueuedMessage {
        attachments: attachments(),
        ..message(20, "waits")
    };
    assert!(queue_op(&store, QueueChange::Edit(edited)).accepted);
    let backup = std::fs::read_dir(dir.path())
        .unwrap()
        .filter_map(|e| e.ok()?.file_name().into_string().ok())
        .any(|name| name.starts_with("state-v14-"));
    assert!(backup);
}

#[test]
fn long_threads_are_read_in_pages_with_their_numbers_and_total_cost() {
    let dir = tempfile::tempdir().unwrap();
    let store = SqliteStore::open(dir.path()).unwrap();
    let cost = |micros, currency: &str| RunUsage {
        cost: Some(Cost {
            micros,
            currency: currency.into(),
        }),
        tokens: None,
    };
    for run in 0..250u128 {
        let mut changes = vec![
            start(1, run + 1, &format!("Question {run}"), run as i64),
            // Another thread in between must not shift the numbers.
            start(2, run + 1_001, "Elsewhere", run as i64),
            Change::Tool {
                run: RunId(run + 1),
                call: ToolCall {
                    id: "t".into(),
                    kind: ToolKind::Execute,
                    status: ToolStatus::Done,
                    title: format!("Tool {run}"),
                    content: Vec::new(),
                },
            },
        ];
        if run % 2 == 0 {
            changes.push(Change::Usage {
                run: RunId(run + 1),
                usage: cost(10, if run < 100 { "USD" } else { "EUR" }),
            });
        }
        block(store.commit(changes)).unwrap();
    }
    let page = |span| block(store.history_page(ThreadId(1), span)).unwrap();
    let latest = page(Span::Latest(32));
    assert_eq!((latest.first, latest.runs.len()), (218, 32));
    assert_eq!(latest.runs[31].prompt, "Question 249");
    let spent: Vec<_> = latest
        .spent
        .iter()
        .map(|c| (c.micros, &*c.currency))
        .collect();
    assert_eq!(spent, [(750, "EUR"), (500, "USD")]);

    let middle = page(Span::From {
        first: 64,
        count: 32,
    });
    assert_eq!((middle.first, middle.runs.len()), (64, 32));
    assert!(middle.spent.is_empty());
    for (number, run) in (64..).zip(&middle.runs) {
        assert_eq!(run.prompt, format!("Question {number}"));
        assert_eq!(run.tools[0].call.title, format!("Tool {number}"));
    }
    // Past either end, a short thread and an unknown one.
    let from = |first| Span::From { first, count: 32 };
    assert_eq!(page(from(240)).runs.len(), 10);
    assert!(page(from(900)).runs.is_empty());
    assert_eq!(page(Span::Latest(1_000)).runs.len(), 250);
    let unknown = block(store.history_page(ThreadId(9), Span::Latest(32))).unwrap();
    assert_eq!(unknown, HistoryPage::default());
    assert_eq!(block(store.history(ThreadId(1))).unwrap().len(), 250);
}

#[test]
fn version_16_keeps_its_turns_and_takes_checkpoints() {
    let dir = tempfile::tempdir().unwrap();
    {
        let connection = Connection::open(dir.path().join("state.db")).unwrap();
        for sql in &MIGRATIONS[..16] {
            connection.execute_batch(sql).unwrap();
        }
        connection.pragma_update(None, "user_version", 16).unwrap();
        connection
            .execute_batch(&format!(
                "INSERT INTO threads (id, profile, title, created_at, updated_at)
                 VALUES ('{0}', 'Codex', 'old', 1, 1);
                 INSERT INTO runs (id, thread_id, seq, prompt, answer, status, started_at)
                 VALUES ('{1}', '{0}', 1, 'question', 'answer', 'completed', 1);",
                id_text(1),
                id_text(10)
            ))
            .unwrap();
    }
    let turn = Checkpoint {
        run: RunId(11),
        before: "aa".into(),
        after: "bb".into(),
        files: 3,
        undone: false,
        late: true,
    };
    let undone = |run, undone| Change::Undone {
        run: RunId(run),
        undone,
    };
    {
        let store = SqliteStore::open(dir.path()).unwrap();
        block(store.commit(vec![
            start(1, 11, "x", 2),
            Change::Checkpoint(turn.clone()),
            undone(11, true),
            // A turn without a checkpoint.
            undone(10, true),
        ]))
        .unwrap();
    }
    let store = SqliteStore::open(dir.path()).unwrap();
    let runs = block(store.history(ThreadId(1))).unwrap();
    assert_eq!((&*runs[0].answer, &runs[0].checkpoint), ("answer", &None));
    let expected = Checkpoint {
        undone: true,
        ..turn
    };
    assert_eq!(runs[1].checkpoint, Some(expected));
    // A withdrawn turn takes its checkpoint along.
    block(store.commit(vec![Change::WithdrawRun(RunId(11))])).unwrap();
    assert_eq!(block(store.history(ThreadId(1))).unwrap().len(), 1);
}

fn draft(id: u128, text: &str, attachments: Vec<Attachment>) -> Draft {
    Draft {
        thread: ThreadId(id),
        profile: "Claude Code".into(),
        project: Some("/project ą".into()),
        text: text.into(),
        attachments,
        updated_at: id as i64,
    }
}

#[test]
fn version_17_keeps_its_turns_and_takes_drafts_and_unsaved_files() {
    let dir = tempfile::tempdir().unwrap();
    {
        let mut old = Connection::open(dir.path().join("state.db")).unwrap();
        let tx = old.transaction().unwrap();
        for (index, sql) in MIGRATIONS.iter().enumerate().take(17) {
            tx.execute_batch(sql).unwrap();
            tx.pragma_update(None, "user_version", index as i32 + 1)
                .unwrap();
        }
        tx.execute_batch(
            "INSERT INTO threads (id, profile, title, created_at, updated_at)
             VALUES ('00000000000000000000000000000001', 'Claude Code', 'Old', 1, 1);
             INSERT INTO runs (id, thread_id, seq, prompt, answer, status, started_at)
             VALUES ('0000000000000000000000000000000a',
                     '00000000000000000000000000000001', 1, 'Old', 'Kept', 'completed', 1);",
        )
        .unwrap();
        tx.commit().unwrap();
    }
    let store = SqliteStore::open(dir.path()).unwrap();
    assert_eq!(block(store.history(ThreadId(1))).unwrap()[0].answer, "Kept");
    assert!(block(store.drafts()).unwrap().is_empty());
    let drafts = vec![
        draft(1, " Zażółć\ngęślą 🦀 ", attachments()),
        draft(2, "never sent", Vec::new()),
    ];
    let file = UnsavedFile {
        root: "/project ą".into(),
        path: "src/ż.rs".into(),
        text: "fn main() {}\n".into(),
        format: FileFormat {
            bom: true,
            line_break: LineBreak::CrLf,
        },
        revision: Some(FileRevision([7; 32])),
        updated_at: 3,
    };
    let gone = UnsavedFile {
        path: "gone.txt".into(),
        revision: None,
        updated_at: 4,
        ..file.clone()
    };
    let mut changes: Vec<_> = drafts.iter().cloned().map(Change::Draft).collect();
    changes.extend([file.clone(), gone.clone()].map(Change::UnsavedFile));
    block(store.commit(changes)).unwrap();
    drop(store);
    let store = SqliteStore::open(dir.path()).unwrap();
    assert_eq!(block(store.drafts()).unwrap(), drafts);
    assert_eq!(store.copies_in_use().unwrap().len(), 1);
    assert_eq!(
        block(store.unsaved_files()).unwrap(),
        [file.clone(), gone.clone()]
    );
    block(store.commit(vec![Change::ForgetUnsaved {
        root: file.root,
        path: file.path,
    }]))
    .unwrap();
    assert_eq!(block(store.unsaved_files()).unwrap(), [gone]);
}

#[test]
fn sending_forgets_the_draft_it_was_but_not_the_next_one() {
    let dir = tempfile::tempdir().unwrap();
    let store = SqliteStore::open(dir.path()).unwrap();
    let keep = |draft| block(store.commit(vec![Change::Draft(draft)])).unwrap();
    let drafts = || block(store.drafts()).unwrap();

    keep(draft(1, "Hello\n", attachments()));
    block(store.commit(vec![start(1, 10, "Hello", 5)])).unwrap();
    assert!(drafts().is_empty());
    // Its attachments went with it.
    assert!(store.copies_in_use().unwrap().is_empty());

    keep(draft(1, "Next", Vec::new()));
    block(store.commit(vec![start(1, 11, "Sent before", 6)])).unwrap();
    assert_eq!(drafts().len(), 1);
    add(&store, 12, "Next");
    assert!(drafts().is_empty());

    keep(draft(1, "Mine", Vec::new()));
    keep(draft(1, "  ", Vec::new()));
    assert!(drafts().is_empty());

    keep(draft(1, "Archived", Vec::new()));
    block(store.commit(vec![Change::ArchiveThread(ThreadId(1))])).unwrap();
    assert!(drafts().is_empty());
}

#[test]
fn version_21_trusts_the_folders_agents_have_worked_in() {
    let dir = tempfile::tempdir().unwrap();
    {
        let mut old = Connection::open(dir.path().join("state.db")).unwrap();
        let tx = old.transaction().unwrap();
        for (index, sql) in MIGRATIONS.iter().enumerate().take(21) {
            tx.execute_batch(sql).unwrap();
            tx.pragma_update(None, "user_version", index as i32 + 1)
                .unwrap();
        }
        tx.execute_batch(
            "INSERT INTO threads (id, profile, title, created_at, updated_at, project)
             VALUES ('01', 'Claude Code', 'One', 1, 1, '/work/żółw'),
                    ('02', 'Claude Code', 'Two', 1, 1, '/work/żółw'),
                    ('03', 'Claude Code', 'None', 1, 1, NULL);",
        )
        .unwrap();
        tx.commit().unwrap();
    }
    let folders = |store: &SqliteStore| block(store.trusted_folders()).unwrap();
    let store = SqliteStore::open(dir.path()).unwrap();
    assert_eq!(folders(&store), [PathBuf::from("/work/żółw")]);
    for _ in 0..2 {
        block(store.commit(vec![Change::TrustFolder("/other".into())])).unwrap();
    }
    drop(store);
    let store = SqliteStore::open(dir.path()).unwrap();
    assert_eq!(
        folders(&store),
        [PathBuf::from("/other"), PathBuf::from("/work/żółw")]
    );
}

#[test]
fn version_18_keeps_its_chats_and_takes_names_and_pins() {
    let dir = tempfile::tempdir().unwrap();
    {
        let mut old = Connection::open(dir.path().join("state.db")).unwrap();
        let tx = old.transaction().unwrap();
        for (index, sql) in MIGRATIONS.iter().enumerate().take(18) {
            tx.execute_batch(sql).unwrap();
            tx.pragma_update(None, "user_version", index as i32 + 1)
                .unwrap();
        }
        tx.execute_batch(
            "INSERT INTO threads (id, profile, title, created_at, updated_at)
             VALUES ('00000000000000000000000000000001', 'Claude Code', 'Old', 1, 1);",
        )
        .unwrap();
        tx.commit().unwrap();
    }
    let labels = |store: &SqliteStore, id: u128| {
        let threads = block(store.threads()).unwrap();
        let found = threads.into_iter().find(|t| t.id == ThreadId(id)).unwrap();
        (found.title, found.name, found.pinned)
    };
    let store = SqliteStore::open(dir.path()).unwrap();
    assert_eq!(labels(&store, 1), ("Old".into(), None, None));
    let (one, two) = (ThreadId(1), ThreadId(2));
    block(store.commit(vec![
        Change::NameThread(one, Some("Zażółć 🦀".into())),
        Change::PinThread(one, Some(7)),
        // Named before its first turn reached the store.
        Change::NameThread(two, Some("Early".into())),
    ]))
    .unwrap();
    block(store.commit(vec![start(2, 20, "First message", 200)])).unwrap();
    block(store.commit(vec![start(1, 21, "Later message", 300)])).unwrap();
    drop(store);
    let store = SqliteStore::open(dir.path()).unwrap();
    assert_eq!(
        labels(&store, 1),
        ("Old".into(), Some("Zażółć 🦀".into()), Some(7))
    );
    assert_eq!(labels(&store, 2).1.as_deref(), Some("Early"));
    block(store.commit(vec![
        Change::NameThread(one, None),
        Change::PinThread(one, None),
    ]))
    .unwrap();
    assert_eq!(labels(&store, 1), ("Old".into(), None, None));
}

#[test]
fn words_of_old_and_new_turns_are_found_without_case_or_marks() {
    let dir = tempfile::tempdir().unwrap();
    {
        let mut old = Connection::open(dir.path().join("state.db")).unwrap();
        let tx = old.transaction().unwrap();
        for (index, sql) in MIGRATIONS.iter().enumerate().take(19) {
            tx.execute_batch(sql).unwrap();
            tx.pragma_update(None, "user_version", index as i32 + 1)
                .unwrap();
        }
        tx.execute_batch(
            "INSERT INTO threads (id, profile, title, created_at, updated_at)
             VALUES ('00000000000000000000000000000001', 'Claude Code', 'Old', 1, 1);
             WITH RECURSIVE n (i) AS (SELECT 1 UNION ALL SELECT i + 1 FROM n WHERE i < 100)
             INSERT INTO runs (id, thread_id, seq, prompt, answer, status, started_at)
             SELECT printf('%032x', 1000 + i), '00000000000000000000000000000001', i,
                    'Pytanie ' || i, CASE i WHEN 70 THEN 'Tu jest źródło.' ELSE 'Nic' END,
                    CASE i WHEN 100 THEN 'running' ELSE 'completed' END, 1
             FROM n;",
        )
        .unwrap();
        tx.commit().unwrap();
    }
    let store = SqliteStore::open(dir.path()).unwrap();
    let search = |typed: &str| block(store.search(typed.into())).unwrap();
    // Older turns are added in the background; the last one was interrupted.
    let started = std::time::Instant::now();
    while search("pytanie 100").is_empty() {
        assert!(started.elapsed() < std::time::Duration::from_secs(20));
    }
    let hits = search("ZRODL tu");
    assert_eq!(hits.len(), 1);
    assert_eq!((hits[0].thread, hits[0].number), (ThreadId(1), 69));
    assert_eq!(hits[0].snippet.text, "Tu jest źródło.");
    assert_eq!(
        &hits[0].snippet.text[hits[0].snippet.marks[1].clone()],
        "źródł"
    );
    // A few of one chat, the latest first.
    let numbers: Vec<_> = search("pytanie").iter().map(|hit| hit.number).collect();
    assert_eq!(numbers, [99, 98, 97]);
    for nothing in ["", "a", "\"", "* OR", "brak", "nic AND ("] {
        assert!(search(nothing).is_empty(), "{nothing}");
    }

    let end = |run| Change::FinishRun {
        run: RunId(run),
        status: RunStatus::Finished(AgentOutcome::Completed),
        at: 5,
    };
    block(store.commit(vec![
        start(2, 20, "Łódź", 200),
        Change::AppendText {
            run: RunId(20),
            text: "Odpowiedź z kodem foo_bar.".into(),
        },
    ]))
    .unwrap();
    assert!(search("lodz").is_empty());
    block(store.commit(vec![end(20), end(20)])).unwrap();
    assert_eq!(search("lodz").len(), 1);
    assert_eq!(search("odpowiedz bar")[0].thread, ThreadId(2));
    block(store.commit(vec![Change::AppendText {
        run: RunId(20),
        text: " Late report.".into(),
    }]))
    .unwrap();
    assert_eq!(search("late report")[0].run, RunId(20));
    assert_eq!(search("lodz bar").len(), 1);
    block(store.commit(vec![Change::ArchiveThread(ThreadId(2))])).unwrap();
    assert!(search("lodz").is_empty());

    let find = |needle: &str| {
        let needles = vec![bc_engine::search::fold(needle)];
        block(store.find(ThreadId(1), needles)).unwrap()
    };
    assert_eq!(find("RÓDŁO"), [69]);
    assert_eq!(
        find("pytanie 9"),
        [8, 89, 90, 91, 92, 93, 94, 95, 96, 97, 98]
    );
    assert!(find("brak").is_empty());
}

#[test]
fn version_23_keeps_its_turns_and_takes_subagents() {
    let dir = tempfile::tempdir().unwrap();
    {
        let connection = Connection::open(dir.path().join("state.db")).unwrap();
        for sql in &MIGRATIONS[..23] {
            connection.execute_batch(sql).unwrap();
        }
        connection.pragma_update(None, "user_version", 23).unwrap();
        connection
            .execute_batch(&format!(
                "INSERT INTO threads (id, profile, title, created_at, updated_at)
                 VALUES ('{0}', 'Codex', 'old', 1, 1);
                 INSERT INTO runs (id, thread_id, seq, prompt, answer, status, started_at)
                 VALUES ('{1}', '{0}', 1, 'question', 'answer', 'completed', 1);
                 INSERT INTO permissions (run_id, id, title, choice, allowed, position, ord)
                 VALUES ('{1}', 1, 'of a subagent', 'Allow', 1, 0, 0);",
                id_text(1),
                id_text(10)
            ))
            .unwrap();
    }
    let store = SqliteStore::open(dir.path()).unwrap();
    let run = block(store.history(ThreadId(1))).unwrap().remove(0);
    assert_eq!(run.answer, "answer");
    assert_eq!(run.permissions[0].choice, Some(("Allow".into(), true)));
    assert!(block(store.subagents(ThreadId(1))).unwrap().is_empty());
    let child = SubagentId::new("chat", "child");
    let unknown = block(store.subagent_history(ThreadId(1), child.clone()));
    assert_eq!(unknown.unwrap(), None);
    let subagent = bc_engine::Subagent {
        id: child.clone(),
        parent: None,
        run: Some(RunId(10)),
        tool: None,
        title: None,
        description: None,
        model: None,
        effort: None,
        state: Default::default(),
        error: None,
        can_stop: false,
    };
    block(store.commit(vec![Change::Subagent {
        thread: ThreadId(1),
        subagent: Box::new(subagent.clone()),
        at: 5,
    }]))
    .unwrap();
    drop(store);
    let store = SqliteStore::open(dir.path()).unwrap();
    let known = block(store.subagent_history(ThreadId(1), child)).unwrap();
    assert_eq!(known.unwrap().subagent.info, subagent);
    let backups = std::fs::read_dir(dir.path()).unwrap().filter(|entry| {
        let name = entry.as_ref().unwrap().file_name();
        name.to_string_lossy().starts_with("state-v23-")
    });
    assert_eq!(backups.count(), 1);
}
