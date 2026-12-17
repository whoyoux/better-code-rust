//! Nothing starts in a folder the user does not trust (THR-01b), checked on
//! the engine the application uses.
use bc_engine::{
    ChangeSource, EngineHandle, Event, MemoryStore, Picks, SessionPlan, StateStore, Workdir,
    terminal::Size,
};
use std::{path::Path, sync::Arc, time::Duration};

fn git(folder: &Path, args: &[&str]) {
    let mut git = std::process::Command::new("git");
    let done = git.args(args).current_dir(folder).output().unwrap();
    assert!(done.status.success(), "git {args:?}");
}

#[test]
fn nothing_runs_in_a_folder_before_it_is_trusted() {
    let root = tempfile::tempdir().unwrap();
    let folder = root.path().join("foreign");
    std::fs::create_dir(&folder).unwrap();
    git(&folder, &["init", "--quiet"]);
    std::fs::write(folder.join("a.txt"), "a\n").unwrap();
    let refused = bc_i18n::engine::folder_not_trusted();
    let runtime = tokio::runtime::Runtime::new().unwrap();
    let store = MemoryStore::default();
    runtime.block_on(async {
        // Trust in the folder above says nothing about this one.
        let engine = bc_app::engine(&runtime, Arc::new(store.clone()))
            .with_trusted(vec![root.path().to_owned()]);
        let plan = SessionPlan {
            workdir: Workdir::Project(folder.clone()),
            resume: None,
            picks: Picks::default(),
        };
        let thread = EngineHandle::new_thread_id();
        for profile in bc_agent::PROFILES {
            let (_session, mut events) = engine.connect(thread, profile, plan.clone());
            let first = tokio::time::timeout(Duration::from_secs(10), events.recv());
            match first.await.unwrap() {
                Some(Event::Disconnected(reason)) => assert_eq!(reason, refused),
                other => panic!("the agent started: {other:?}"),
            }
        }
        let size = Size {
            columns: 80,
            rows: 24,
            cell: (8, 16),
        };
        let shell = engine.open_terminal(Workdir::Project(folder.clone()), size);
        assert_eq!(shell.await.err().unwrap().to_string(), refused);
        let server = engine.start_language("typescript", folder.clone());
        assert_eq!(server.err().unwrap().to_string(), refused);
        let changes = engine.changes(folder.clone(), ChangeSource::Uncommitted);
        assert_eq!(changes.await.err().unwrap().to_string(), refused);
        assert!(engine.branches(folder.clone()).await.is_err());
        assert!(engine.interrupted_undo(folder.clone()).await.is_err());
        assert!(engine.git_changes(folder.clone()).await.unwrap().is_none());
        // Its files can be read.
        let files = engine.list_files(folder.clone(), "".into()).await.unwrap();
        assert!(!files.is_empty());

        engine.trust(folder.clone()).await.unwrap();
        assert!(engine.git_changes(folder.clone()).await.unwrap().is_some());
        assert!(engine.branches(folder.clone()).await.unwrap().is_some());
        assert_eq!(
            store.trusted_folders().await.unwrap(),
            std::slice::from_ref(&folder)
        );
    });
}
