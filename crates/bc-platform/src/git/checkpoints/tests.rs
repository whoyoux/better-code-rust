use super::super::{
    LocalGit,
    tests::{commit, git, ok, repository, write},
};
use super::*;
use bc_engine::{ChangeSource, Comparison};
use tempfile::TempDir;

const RUN: RunId = RunId(7);

/// A repository whose files come back byte for byte on every system.
fn project() -> TempDir {
    let dir = repository();
    ok(dir.path(), &["config", "core.autocrlf", "false"]);
    dir
}

fn text(root: &Path, path: &str) -> Option<String> {
    fs::read_to_string(root.join(path)).ok()
}

fn said(root: &Path, args: &[&str]) -> String {
    let output = git(root, args);
    assert!(output.status.success(), "git {args:?}");
    String::from_utf8(output.stdout).unwrap()
}

/// What must never change: the index, the branch and its history.
fn untouched(root: &Path) -> (Vec<u8>, String, String) {
    let index = root.join(".git").join("index");
    (
        fs::read(index).unwrap_or_default(),
        fs::read_to_string(root.join(".git").join("HEAD")).unwrap(),
        said(root, &["for-each-ref", "refs/heads", "refs/tags"]),
    )
}

/// A turn in which `work` is done.
async fn turn(root: &Path, run: RunId, work: impl FnOnce()) -> Checkpoint {
    let state = before(root, run).await.unwrap().expect("a repository");
    work();
    after(root, run, state, &[]).await.unwrap()
}

async fn plan(root: &Path, turn: &Checkpoint) -> UndoPlan {
    LocalGit.plan(root.to_owned(), turn.clone()).await.unwrap()
}

fn paths(plan: &UndoPlan) -> Vec<(&str, GitMark, Option<Obstacle>)> {
    let files = plan.files.iter();
    files
        .map(|f| (f.file.path.as_str(), f.file.mark, f.obstacle))
        .collect()
}

async fn take_back(root: &Path, turn: &Checkpoint, redo: bool) -> Result<()> {
    let plan = plan(root, turn).await;
    let free = plan.files.iter().filter(|file| file.obstacle.is_none());
    let paths: Vec<String> = free.map(|file| file.file.path.clone()).collect();
    undo(root, turn, redo, &paths).await
}

#[tokio::test]
async fn a_turn_is_taken_back_and_brought_back() {
    let dir = project();
    let root = dir.path();
    write(root, "kept.txt", "kept\n");
    write(root, "edited.txt", "one\ntwo\n");
    write(root, "deep/gone.txt", "gone\n");
    commit(root);
    // Work of the user before the turn: staged, not staged and untracked.
    write(root, "staged.txt", "staged\n");
    ok(root, &["add", "staged.txt"]);
    write(root, "edited.txt", "one\nuser\n");
    write(root, "notes [1].txt", "notes\n");
    let known = untouched(root);

    let turn = turn(root, RUN, || {
        write(root, "edited.txt", "one\nuser\nagent\n");
        write(root, "notes [1].txt", "agent\n");
        write(root, "new/deeper/zażółć.txt", "new\n");
        fs::remove_dir_all(root.join("deep")).unwrap();
    })
    .await;
    assert_eq!(turn.files, 4);
    assert_eq!(untouched(root), known);

    let changes = super::super::changes(root, ChangeSource::Turn(RUN)).await;
    let changes = changes.unwrap().unwrap();
    let names: Vec<_> = changes.files.iter().map(|f| (&*f.path, f.lines)).collect();
    assert_eq!(
        names,
        [
            ("deep/gone.txt", Some((0, 1))),
            ("edited.txt", Some((1, 0))),
            ("new/deeper/zażółć.txt", Some((1, 0))),
            ("notes [1].txt", Some((1, 1))),
        ]
    );
    let sides = super::super::compare(root, ChangeSource::Turn(RUN), &changes.files[1]).await;
    assert_eq!(
        sides.unwrap(),
        Comparison::Text {
            old: Some("one\nuser\n".into()),
            new: Some("one\nuser\nagent\n".into()),
        }
    );

    let found = plan(root, &turn).await;
    assert!(!found.redo && !found.head_moved);
    assert_eq!(
        paths(&found),
        [
            ("deep/gone.txt", GitMark::Added, None),
            ("edited.txt", GitMark::Modified, None),
            ("new/deeper/zażółć.txt", GitMark::Deleted, None),
            ("notes [1].txt", GitMark::Modified, None),
        ]
    );
    take_back(root, &turn, false).await.unwrap();
    assert_eq!(text(root, "edited.txt").unwrap(), "one\nuser\n");
    assert_eq!(text(root, "notes [1].txt").unwrap(), "notes\n");
    assert_eq!(text(root, "deep/gone.txt").unwrap(), "gone\n");
    assert!(!root.join("new").exists());
    assert_eq!(text(root, "staged.txt").unwrap(), "staged\n");
    assert_eq!(untouched(root), known);
    assert!(!root.join(".git/better-code/undo").exists());

    // Work after the undo stays when the changes are brought back.
    write(root, "kept.txt", "later\n");
    let found = plan(root, &turn).await;
    assert!(found.redo);
    assert_eq!(found.files.len(), 4);
    take_back(root, &turn, true).await.unwrap();
    assert_eq!(text(root, "edited.txt").unwrap(), "one\nuser\nagent\n");
    assert_eq!(text(root, "new/deeper/zażółć.txt").unwrap(), "new\n");
    assert!(!root.join("deep").exists());
    assert_eq!(text(root, "kept.txt").unwrap(), "later\n");
    assert_eq!(untouched(root), known);
    // And the turn can be taken back again.
    assert!(!plan(root, &turn).await.redo);
    take_back(root, &turn, false).await.unwrap();
    assert_eq!(text(root, "edited.txt").unwrap(), "one\nuser\n");
}

#[tokio::test]
async fn changes_after_the_turn_are_shown_and_kept() {
    let dir = project();
    let root = dir.path();
    for name in ["agent.txt", "both.txt", "staged.txt"] {
        write(root, name, "old\n");
    }
    commit(root);
    let turn = turn(root, RUN, || {
        for name in ["agent.txt", "both.txt", "staged.txt", "new.txt"] {
            write(root, name, "agent\n");
        }
        fs::remove_file(root.join("new.txt")).unwrap();
        write(root, "made.txt", "agent\n");
    })
    .await;
    write(root, "both.txt", "agent\nuser\n");
    write(root, "made.txt", "agent\nuser\n");
    ok(root, &["add", "staged.txt"]);
    let known = untouched(root);
    let found = plan(root, &turn).await;
    assert_eq!(
        paths(&found),
        [
            ("agent.txt", GitMark::Modified, None),
            ("both.txt", GitMark::Modified, Some(Obstacle::Changed)),
            ("made.txt", GitMark::Deleted, Some(Obstacle::Changed)),
            ("staged.txt", GitMark::Modified, Some(Obstacle::Staged)),
        ]
    );
    // The list on screen was older: nothing moves, not even `agent.txt`.
    let all = ["agent.txt", "both.txt"].map(String::from);
    assert!(undo(root, &turn, false, &all).await.is_err());
    assert_eq!(text(root, "agent.txt").unwrap(), "agent\n");
    undo(root, &turn, false, &all[..1]).await.unwrap();
    assert_eq!(text(root, "agent.txt").unwrap(), "old\n");
    assert_eq!(text(root, "both.txt").unwrap(), "agent\nuser\n");
    assert_eq!(text(root, "made.txt").unwrap(), "agent\nuser\n");
    assert_eq!(untouched(root), known);
    // Only what was undone comes back.
    assert_eq!(
        paths(&plan(root, &turn).await),
        [("agent.txt", GitMark::Modified, None)]
    );
}

#[tokio::test]
async fn files_out_of_sight_before_the_turn_are_not_deleted() {
    let dir = project();
    let root = dir.path();
    write(root, ".gitignore", "local.txt\ncache/\n");
    commit(root);
    write(root, "local.txt", "mine\n");
    write(root, "cache/mine.txt", "mine\n");
    write(root, "later.txt", "mine\n");
    write(root, ".env", "TOKEN=1\n");
    write(root, "big.bin", &"x".repeat(LARGEST as usize + 1));
    let turn = turn(root, RUN, || {
        write(root, ".gitignore", "later.txt\n");
        write(root, "made.txt", "agent\n");
        write(root, "big.bin", "small\n");
    })
    .await;
    let left = said(root, &["ls-tree", "-r", "--name-only", &turn.before]);
    assert_eq!(left, ".gitignore\nlater.txt\n");
    let found = plan(root, &turn).await;
    assert_eq!(found.unrecorded, 2);
    let left = Some(Obstacle::Unrecorded);
    assert_eq!(
        paths(&found),
        [
            (".gitignore", GitMark::Modified, None),
            ("big.bin", GitMark::Deleted, left),
            ("cache/mine.txt", GitMark::Deleted, left),
            ("later.txt", GitMark::Added, Some(Obstacle::Changed)),
            ("local.txt", GitMark::Deleted, left),
            ("made.txt", GitMark::Deleted, None),
        ]
    );
    take_back(root, &turn, false).await.unwrap();
    for name in ["local.txt", "cache/mine.txt", "later.txt"] {
        assert_eq!(text(root, name).unwrap(), "mine\n", "{name}");
    }
    assert!(!root.join("made.txt").exists());
}

#[tokio::test]
async fn a_folder_of_a_repository_without_commits() {
    let dir = project();
    let root = dir.path();
    write(root, "outside.txt", "outside\n");
    write(root, "app/a.txt", "a\n");
    let app = root.join("app");
    let turn = turn(&app, RUN, || {
        write(&app, "a.txt", "agent\n");
        write(&app, "b/c.txt", "agent\n");
        write(root, "outside.txt", "elsewhere\n");
    })
    .await;
    assert_eq!(turn.files, 2);
    take_back(&app, &turn, false).await.unwrap();
    assert_eq!(text(root, "app/a.txt").unwrap(), "a\n");
    assert!(!app.join("b").exists());
    assert_eq!(text(root, "outside.txt").unwrap(), "elsewhere\n");
    assert!(!root.join(".git").join("index").exists());
}

#[tokio::test]
async fn a_commit_of_the_agent_stays() {
    let dir = project();
    let root = dir.path();
    write(root, "a.txt", "a\n");
    commit(root);
    let turn = turn(root, RUN, || {
        write(root, "a.txt", "agent\n");
        commit(root);
    })
    .await;
    let known = untouched(root);
    let found = plan(root, &turn).await;
    assert!(found.head_moved);
    take_back(root, &turn, false).await.unwrap();
    assert_eq!(text(root, "a.txt").unwrap(), "a\n");
    assert_eq!(untouched(root), known);
}

#[tokio::test]
async fn a_file_and_a_folder_change_places() {
    let dir = project();
    let root = dir.path();
    write(root, "was-file", "file\n");
    write(root, "was-folder/a.txt", "a\n");
    commit(root);
    let turn = turn(root, RUN, || {
        fs::remove_file(root.join("was-file")).unwrap();
        write(root, "was-file/b.txt", "b\n");
        fs::remove_dir_all(root.join("was-folder")).unwrap();
        write(root, "was-folder", "folder\n");
    })
    .await;
    take_back(root, &turn, false).await.unwrap();
    assert_eq!(text(root, "was-file").unwrap(), "file\n");
    assert_eq!(text(root, "was-folder/a.txt").unwrap(), "a\n");
    take_back(root, &turn, true).await.unwrap();
    assert_eq!(text(root, "was-file/b.txt").unwrap(), "b\n");
    assert_eq!(text(root, "was-folder").unwrap(), "folder\n");
}

#[tokio::test]
async fn line_ends_and_filters() {
    let dir = project();
    let root = dir.path();
    ok(root, &["config", "core.autocrlf", "true"]);
    write(root, "a.txt", "a\r\n");
    write(root, ".gitattributes", "*.big filter=big\n");
    write(root, "b.big", "b\n");
    commit(root);
    let turn = turn(root, RUN, || {
        write(root, "a.txt", "agent\r\n");
        write(root, "b.big", "agent\n");
    })
    .await;
    assert_eq!(
        paths(&plan(root, &turn).await),
        [
            ("a.txt", GitMark::Modified, None),
            ("b.big", GitMark::Modified, Some(Obstacle::Filtered)),
        ]
    );
    take_back(root, &turn, false).await.unwrap();
    assert_eq!(text(root, "a.txt").unwrap(), "a\r\n");
}

#[tokio::test]
async fn hooks_do_not_run_and_no_second_state_replaces_the_first() {
    let dir = project();
    let root = dir.path();
    for hook in ["reference-transaction", "post-index-change"] {
        write(
            root,
            &format!(".git/hooks/{hook}"),
            "#!/bin/sh\necho x >> ran\n",
        );
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt as _;
            let path = root.join(format!(".git/hooks/{hook}"));
            fs::set_permissions(path, fs::Permissions::from_mode(0o755)).unwrap();
        }
    }
    write(root, "a.txt", "a\n");
    let first = before(root, RUN).await.unwrap().unwrap();
    assert!(!root.join("ran").exists());
    let name = reference(RUN, "before");
    assert_eq!(said(root, &["rev-parse", &name]).trim(), first);
    let elsewhere = tempfile::tempdir().unwrap();
    assert_eq!(before(elsewhere.path(), RUN).await.unwrap(), None);
}

/// A turn that changed, made and deleted a file, with an undo of it that was
/// stopped after `moves` files were moved.
async fn stopped(root: &Path, moves: usize) -> Checkpoint {
    write(root, "a.txt", "a\n");
    write(root, "b/b.txt", "b\n");
    commit(root);
    let turn = turn(root, RUN, || {
        write(root, "a.txt", "agent\n");
        fs::remove_dir_all(root.join("b")).unwrap();
        write(root, "c/c.txt", "agent\n");
    })
    .await;
    take_back(root, &turn, false).await.unwrap();
    // The journal as it was, taken apart by hand.
    let git = which::which("git").unwrap();
    let scratch = Scratch::new(&git, root).unwrap();
    scratch.forget(&reference(RUN, "undone")).await.unwrap();
    let (top, folder) = Journal::place(&git, root).await.unwrap();
    let (old, new) = (folder.join("old"), folder.join("new"));
    fs::create_dir_all(&old).unwrap();
    let hash = |path: &str| contents(&root.join(path)).unwrap();
    let (a, b) = (hash("a.txt"), hash("b/b.txt"));
    write(&new, "a.txt", "a\n");
    write(&new, "b/b.txt", "b\n");
    fs::remove_dir_all(root.join("b")).unwrap();
    write(root, "a.txt", "agent\n");
    write(root, "c/c.txt", "agent\n");
    let agent = hash("c/c.txt");
    let step = |path: &str, old: &Option<String>, new: &Option<String>| Step {
        path: path.into(),
        old: old.clone(),
        new: new.clone(),
    };
    let journal = Journal {
        top,
        folder,
        run: RUN,
        redo: false,
        steps: vec![
            step("a.txt", &agent, &a),
            step("b/b.txt", &None, &b),
            step("c/c.txt", &agent, &None),
        ],
    };
    journal.write().unwrap();
    let all = [
        (root.join("a.txt"), old.join("a.txt")),
        (root.join("c/c.txt"), old.join("c/c.txt")),
        (new.join("a.txt"), root.join("a.txt")),
        (new.join("b/b.txt"), root.join("b/b.txt")),
    ];
    for (from, to) in &all[..moves] {
        shift(from, to).unwrap();
    }
    turn
}

#[tokio::test]
async fn an_interrupted_undo_is_finished_or_put_back() {
    for moves in 0..=4 {
        for finish in [true, false] {
            let dir = project();
            let root = dir.path();
            let turn = stopped(root, moves).await;
            let found = LocalGit.interrupted(root.to_owned()).await.unwrap();
            assert_eq!(found.unwrap().files, 3);
            // No other undo may begin.
            let path = ["a.txt".to_owned()];
            assert!(undo(root, &turn, false, &path).await.is_err());
            let kept = settle(root, finish).await.unwrap();
            assert_eq!(kept, Kept::new(), "{moves} {finish}");
            let (a, b, c) = match finish {
                true => ("a\n", Some("b\n"), None),
                false => ("agent\n", None, Some("agent\n")),
            };
            assert_eq!(text(root, "a.txt").as_deref(), Some(a), "{moves} {finish}");
            assert_eq!(text(root, "b/b.txt").as_deref(), b, "{moves} {finish}");
            assert_eq!(text(root, "c/c.txt").as_deref(), c, "{moves} {finish}");
            assert!(interrupted(root).await.unwrap().is_none());
            // The undo is complete for Git too, and goes both ways.
            assert_eq!(plan(root, &turn).await.redo, finish);
            take_back(root, &turn, finish).await.unwrap();
        }
    }
}

#[tokio::test]
async fn work_done_after_an_interruption_stays() {
    for finish in [true, false] {
        let dir = project();
        let root = dir.path();
        stopped(root, 2).await;
        write(root, "a.txt", "user\n");
        let kept = settle(root, finish).await.unwrap();
        assert_eq!(kept, ["a.txt"]);
        assert_eq!(text(root, "a.txt").unwrap(), "user\n");
        assert_eq!(text(root, "c/c.txt").is_some(), !finish);
        // What stood there before is still in the copy.
        let name = format!("{}:a.txt", reference(RUN, "safety"));
        assert_eq!(said(root, &["show", &name]), "agent\n");
    }
}

#[tokio::test]
async fn a_failed_move_puts_everything_back() {
    let dir = project();
    let root = dir.path();
    write(root, "a.txt", "a\n");
    write(root, "b/b.txt", "b\n");
    commit(root);
    let turn = turn(root, RUN, || {
        write(root, "a.txt", "agent\n");
        fs::remove_dir_all(root.join("b")).unwrap();
    })
    .await;
    // `b` is a file now, so `b/b.txt` has no place.
    write(root, "b", "user\n");
    assert!(take_back(root, &turn, false).await.is_err());
    assert_eq!(text(root, "a.txt").unwrap(), "agent\n");
    assert_eq!(text(root, "b").unwrap(), "user\n");
    assert!(interrupted(root).await.unwrap().is_none());
}

#[cfg(unix)]
#[tokio::test]
async fn links_and_programs() {
    use std::os::unix::fs::{PermissionsExt as _, symlink};
    let dir = project();
    let root = dir.path();
    let elsewhere = tempfile::tempdir().unwrap();
    write(root, "run.sh", "#!/bin/sh\n");
    write(root, "folder/a.txt", "a\n");
    symlink("run.sh", root.join("link")).unwrap();
    commit(root);
    let turn = turn(root, RUN, || {
        let program = fs::Permissions::from_mode(0o755);
        fs::set_permissions(root.join("run.sh"), program).unwrap();
        fs::remove_file(root.join("link")).unwrap();
        fs::remove_dir_all(root.join("folder")).unwrap();
    })
    .await;
    assert_eq!(turn.files, 3);
    // Nothing is written through a link to a folder elsewhere.
    symlink(elsewhere.path(), root.join("folder")).unwrap();
    assert!(take_back(root, &turn, false).await.is_err());
    assert_eq!(fs::read_dir(elsewhere.path()).unwrap().count(), 0);
    fs::remove_file(root.join("folder")).unwrap();
    take_back(root, &turn, false).await.unwrap();
    let mode = fs::metadata(root.join("run.sh")).unwrap().permissions();
    assert_eq!(mode.mode() & 0o111, 0);
    let link = fs::read_link(root.join("link")).unwrap();
    assert_eq!(link, Path::new("run.sh"));
}

#[tokio::test]
async fn old_turns_are_forgotten() {
    let dir = project();
    let root = dir.path();
    write(root, "a.txt", "a\n");
    let state = before(root, RUN).await.unwrap().unwrap();
    let mut lines = String::new();
    for run in 100..100 + TURNS as u128 {
        lines += &format!("create {} {state}\n", reference(RunId(run), "before"));
    }
    let git = which::which("git").unwrap();
    let scratch = Scratch::new(&git, root).unwrap();
    let args = ["update-ref", "--stdin"];
    scratch.must(&args, lines.as_bytes()).await.unwrap();
    before(root, RunId(9_999)).await.unwrap().unwrap();
    let names = said(root, &["for-each-ref", "--format=%(refname)", REFS]);
    assert_eq!(names.lines().count(), TURNS);
}

#[test]
fn likely_secrets() {
    for path in [
        ".env",
        "a/.env.local",
        "x.PEM",
        "id_rsa",
        "a/credentials.json",
    ] {
        assert!(secret(path), "{path}");
    }
    for path in [".env.example", "env.ts", "keys.rs", "monkey.txt"] {
        assert!(!secret(path), "{path}");
    }
}

#[tokio::test]
async fn a_turn_without_its_end_gets_it_later() {
    let dir = project();
    let root = dir.path();
    write(root, "kept.txt", "one\n");
    commit(root);
    assert_eq!(recover(root, RUN).await.unwrap(), None);
    let state = before(root, RUN).await.unwrap().unwrap();
    write(root, "kept.txt", "agent\n");
    write(root, "new.txt", "new\n");
    let known = untouched(root);

    let turn = recover(root, RUN).await.unwrap().unwrap();
    assert_eq!((turn.files, turn.late, turn.undone), (2, true, false));
    assert_eq!(turn.before, state);
    assert_eq!(untouched(root), known);
    // Later changes do not get into it, whoever asks again.
    write(root, "later.txt", "later\n");
    let again = recover(root, RUN).await.unwrap().unwrap();
    assert_eq!((again.files, &again.after), (2, &turn.after));
    take_back(root, &turn, false).await.unwrap();
    assert_eq!(text(root, "kept.txt").as_deref(), Some("one\n"));
    assert_eq!(text(root, "new.txt"), None);
    assert_eq!(text(root, "later.txt").as_deref(), Some("later\n"));
    assert!(recover(root, RUN).await.unwrap().unwrap().undone);
}
