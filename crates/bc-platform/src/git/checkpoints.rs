//! The state of a folder before and after a turn, and taking a turn back
//! (GIT-05, GIT-06, GIT-18).
//!
//! A state is a commit without parents under [`REFS`], built in an index of
//! its own: the user's index, branch and history are never touched. What was
//! left out, and what was ignored at that time, is in the commit's message.
//!
//! An undo first records the present state, then moves files between the
//! folder and a journal inside the Git directory. Every step can be told from
//! what is on disk, so an interrupted undo is finished or put back later.
use super::{
    REDIRECTS,
    changes::{ask, counts, diff, uncommitted},
    failure, locate, os_path,
    publish::in_progress,
    run, slashed,
};
use crate::providers::hidden;
use anyhow::{Context, Result, bail, ensure};
use bc_core::RunId;
use bc_engine::{
    ChangedFile, Checkpoint, Checkpoints, GitMark, Interrupted, Kept, Obstacle, Planned, UndoPlan,
};
use bc_i18n::platform as t;
use futures::future::BoxFuture;
use process_wrap::tokio::CommandWrap;
use serde_json::{Value, json};
use sha2::{Digest as _, Sha256};
use std::{
    collections::{BTreeSet, HashMap, HashSet},
    ffi::OsStr,
    fs,
    io::{self, Read as _, Seek as _, SeekFrom, Write as _},
    path::{Path, PathBuf},
    process::{Output, Stdio},
    sync::{Arc, LazyLock, Mutex},
    time::Duration,
};

const REFS: &str = "refs/better-code/checkpoints";
/// Turns whose states are kept in one repository.
const TURNS: usize = 200;
/// Changed files in one state. More is most likely a missing `.gitignore`.
const FILES: usize = 5_000;
/// The largest file in a state.
const LARGEST: u64 = 10 * 1024 * 1024;
const BYTES: u64 = 200 * 1024 * 1024;
const IGNORED: usize = 10_000;
/// A turn must not wait long for its checkpoint.
const LIMIT: Duration = Duration::from_secs(20);

pub(super) fn reference(run: RunId, state: &str) -> String {
    format!("{REFS}/{:032x}/{state}", run.0)
}

/// One state or undo at a time in a folder.
async fn lock(directory: &Path) -> tokio::sync::OwnedMutexGuard<()> {
    type Locks = Mutex<HashMap<PathBuf, Arc<tokio::sync::Mutex<()>>>>;
    static LOCKS: LazyLock<Locks> = LazyLock::new(Default::default);
    let lock = LOCKS
        .lock()
        .unwrap()
        .entry(directory.into())
        .or_default()
        .clone();
    lock.lock_owned().await
}

/// A temporary index. Git's locks and the empty hooks folder are beside it.
struct Scratch<'a> {
    git: &'a Path,
    directory: &'a Path,
    folder: tempfile::TempDir,
}

impl<'a> Scratch<'a> {
    fn new(git: &'a Path, directory: &'a Path) -> Result<Self> {
        let folder = tempfile::Builder::new().prefix("better-code-").tempdir()?;
        fs::create_dir(folder.path().join("hooks"))?;
        Ok(Self {
            git,
            directory,
            folder,
        })
    }

    async fn run<S: AsRef<OsStr>>(&self, args: &[S], input: &[u8]) -> Result<Output> {
        let mut list = tempfile::tempfile()?;
        list.write_all(input)?;
        list.seek(SeekFrom::Start(0))?;
        let mut hooks = std::ffi::OsString::from("core.hooksPath=");
        hooks.push(self.folder.path().join("hooks"));
        let mut command = CommandWrap::with_new(self.git, |cmd| {
            cmd.args(["--literal-pathspecs", "-c", "core.fsmonitor=false"])
                // Files outside a sparse checkout stay in the state.
                .args(["-c", "core.sparseCheckout=false", "-c"])
                .arg(hooks)
                .args(args)
                .current_dir(self.directory)
                .stdin(Stdio::from(list))
                .stdout(Stdio::piped())
                .stderr(Stdio::piped());
            for name in REDIRECTS {
                cmd.env_remove(name);
            }
            cmd.env("LC_ALL", "C")
                .env("GIT_INDEX_FILE", self.folder.path().join("index"));
            for who in ["AUTHOR", "COMMITTER"] {
                cmd.env(format!("GIT_{who}_NAME"), "Better Code")
                    .env(format!("GIT_{who}_EMAIL"), "better-code@localhost");
            }
        });
        hidden(&mut command);
        let child = command.spawn().context(t::git_not_started())?;
        tokio::time::timeout(super::TIMEOUT, Box::into_pin(child.wait_with_output()))
            .await
            .context(t::git_timeout())?
            .context(t::git_output())
    }

    async fn must<S: AsRef<OsStr>>(&self, args: &[S], input: &[u8]) -> Result<Vec<u8>> {
        let output = self.run(args, input).await?;
        ensure!(output.status.success(), failure(&output));
        Ok(output.stdout)
    }

    async fn line<S: AsRef<OsStr>>(&self, args: &[S], input: &[u8]) -> Result<String> {
        let output = self.must(args, input).await?;
        Ok(String::from_utf8(output)?.trim().to_owned())
    }

    /// Writes the index as a commit without parents.
    async fn keep(&self, note: &Note) -> Result<String> {
        let tree = self.line(&["write-tree"], b"").await?;
        let note = note.write();
        self.line(&["commit-tree", &tree], note.as_bytes()).await
    }

    /// Points a reference at `commit`, unless somebody else moved it.
    async fn point(&self, name: &str, commit: &str) -> Result<()> {
        let check = ["rev-parse", "--verify", "--quiet", name];
        let old = ask(self.git, self.directory, &check).await?;
        // An empty value stands for a reference that must not exist.
        let old = old.unwrap_or_default();
        self.must(&["update-ref", "--no-deref", name, commit, &old], b"")
            .await?;
        Ok(())
    }

    async fn forget(&self, name: &str) -> Result<()> {
        self.must(&["update-ref", "--no-deref", "-d", name], b"")
            .await?;
        Ok(())
    }
}

/// The message of a state's commit. Paths are relative to the folder.
#[derive(Clone, Debug, Default, PartialEq)]
struct Note {
    head: Option<String>,
    /// Changed files that are not in the state.
    left: BTreeSet<String>,
    /// Ignored files and folders (these end with `/`). `None`: too many.
    ignored: Option<BTreeSet<String>>,
    edited: BTreeSet<String>,
}

impl Note {
    fn write(&self) -> String {
        json!({
            "head": self.head,
            "left": self.left,
            "ignored": self.ignored,
            "edited": self.edited,
        })
        .to_string()
    }

    fn read(text: &str) -> Result<Self> {
        let note: Value = serde_json::from_str(text.trim()).context(t::git_format())?;
        let list = |name: &str| -> Option<BTreeSet<String>> {
            let list = note[name].as_array()?.iter();
            Some(list.filter_map(|p| p.as_str().map(String::from)).collect())
        };
        Ok(Self {
            head: note["head"].as_str().map(String::from),
            left: list("left").unwrap_or_default(),
            ignored: list("ignored"),
            edited: list("edited").unwrap_or_default(),
        })
    }

    fn ignored(&self, path: &str) -> bool {
        let Some(ignored) = &self.ignored else {
            return true;
        };
        ignored.contains(path)
            || path
                .match_indices('/')
                .any(|(at, _)| ignored.contains(&path[..=at]))
    }
}

/// An untracked file that likely holds a password or a key. Git would keep a
/// copy of it, readable to everyone who can read the repository.
fn secret(path: &str) -> bool {
    let name = path.rsplit('/').next().unwrap_or(path).to_lowercase();
    let example = [".example", ".sample", ".template"];
    (name == ".env" || name.starts_with(".env.")) && !example.iter().any(|e| name.ends_with(e))
        || [".pem", ".key", ".p12", ".pfx", ".keystore", ".jks"]
            .iter()
            .any(|end| name.ends_with(end))
        || name.starts_with("id_rsa")
        || name.starts_with("id_ed25519")
        || name.starts_with("id_ecdsa")
        || [".npmrc", ".netrc", "credentials.json"].contains(&name.as_str())
}

fn listed<'a>(paths: impl IntoIterator<Item = &'a str>) -> Vec<u8> {
    let mut list = Vec::new();
    for path in paths {
        list.extend(path.as_bytes());
        list.push(0);
    }
    list
}

/// Puts the folder as it is on disk into the index of `scratch`.
async fn gather(scratch: &Scratch<'_>, prefix: &[u8]) -> Result<Note> {
    let (git, directory) = (scratch.git, scratch.directory);
    let args = [
        "status",
        "--porcelain=v2",
        "-z",
        "--branch",
        "--no-renames",
        "--untracked-files=all",
        "--ignored=matching",
        "--",
        ".",
    ];
    let output = run(git, directory, &args).await?;
    ensure!(output.status.success(), failure(&output));
    let mut ignored = BTreeSet::new();
    let mut rest = Vec::new();
    for record in output.stdout.split(|&b| b == 0).filter(|r| !r.is_empty()) {
        if let Some(path) = record.strip_prefix(b"! ") {
            if ignored.len() <= IGNORED {
                let path = path.strip_prefix(prefix).unwrap_or(path);
                ignored.insert(String::from_utf8_lossy(path).into_owned());
            }
        } else {
            rest.extend(record);
            rest.push(0);
        }
    }
    let status = super::parse(&rest, prefix)?;
    let changed = uncommitted(&status.entries);
    ensure!(changed.len() <= FILES, t::checkpoint_too_much());

    let mut note = Note {
        head: status.commit.clone(),
        ignored: (ignored.len() <= IGNORED).then_some(ignored),
        ..Note::default()
    };
    let (mut present, mut gone, mut bytes) = (Vec::new(), Vec::new(), 0);
    for file in &changed {
        let path = file.path.as_str();
        match fs::symlink_metadata(directory.join(path)) {
            Err(error) if error.kind() == io::ErrorKind::NotFound => gone.push(path),
            Err(error) if error.kind() == io::ErrorKind::NotADirectory => gone.push(path),
            // A folder in place of a file. A nested repository has a `/`.
            Ok(found) if found.is_dir() && file.mark == GitMark::Deleted => gone.push(path),
            Ok(found)
                if (found.is_file() || found.is_symlink())
                    && found.len() <= LARGEST
                    && !(file.mark == GitMark::Untracked && secret(path)) =>
            {
                bytes += found.len();
                present.push(path);
            }
            _ => {
                note.left.insert(path.to_owned());
            }
        }
    }
    ensure!(bytes <= BYTES, t::checkpoint_too_much());

    let start = note.head.as_deref().unwrap_or("--empty");
    scratch.must(&["read-tree", start], b"").await?;
    if !gone.is_empty() {
        let args = ["update-index", "--force-remove", "-z", "--stdin"];
        scratch.must(&args, &listed(gone)).await?;
    }
    if !present.is_empty() {
        let args = ["update-index", "--add", "--remove", "-z", "--stdin"];
        scratch.must(&args, &listed(present)).await?;
    }
    Ok(note)
}

async fn commit_of(git: &Path, directory: &Path, name: &str) -> Result<Option<String>> {
    let name = format!("{name}^{{commit}}");
    ask(git, directory, &["rev-parse", "--verify", "--quiet", &name]).await
}

async fn note(git: &Path, directory: &Path, commit: &str) -> Result<Note> {
    let args = ["show", "--no-patch", "--format=%B", commit];
    let output = run(git, directory, &args).await?;
    ensure!(output.status.success(), failure(&output));
    Note::read(&String::from_utf8_lossy(&output.stdout))
}

/// A file that differs between two states.
struct Difference {
    path: String,
    /// Mode and object, `None` where there is no file.
    old: Option<(String, String)>,
    new: Option<(String, String)>,
}

async fn differences(
    git: &Path,
    directory: &Path,
    from: &str,
    to: &str,
) -> Result<Vec<Difference>> {
    let args = [
        "diff",
        "--no-ext-diff",
        "--no-textconv",
        "--relative",
        "--no-renames",
        "--raw",
        "--no-abbrev",
        "-z",
        from,
        to,
        "--",
        ".",
    ];
    let output = run(git, directory, &args).await?;
    ensure!(output.status.success(), failure(&output));
    let mut found = Vec::new();
    let mut records = output.stdout.split(|&b| b == 0);
    while let Some(head) = records.next().filter(|record| !record.is_empty()) {
        // `:old-mode new-mode old-object new-object status`
        let head = std::str::from_utf8(head)?.trim_start_matches(':');
        let fields: Vec<&str> = head.split(' ').collect();
        let &[old, new, before, after, _] = &fields[..] else {
            bail!(t::git_format());
        };
        let side = |mode: &str, object: &str| {
            (!mode.trim_matches('0').is_empty()).then(|| (mode.to_owned(), object.to_owned()))
        };
        found.push(Difference {
            path: slashed(&os_path(records.next().context(t::git_format())?)),
            old: side(old, before),
            new: side(new, after),
        });
    }
    Ok(found)
}

async fn limited<T>(work: impl Future<Output = Result<T>>) -> Result<T> {
    let done = tokio::time::timeout(LIMIT, work).await;
    done.context(t::git_timeout())?
}

async fn before(directory: &Path, run: RunId) -> Result<Option<String>> {
    let Ok(git) = which::which("git") else {
        return Ok(None);
    };
    if !directory.is_dir() {
        return Ok(None);
    }
    let Some(prefix) = locate(&git, directory).await? else {
        return Ok(None);
    };
    let _lock = lock(directory).await;
    let scratch = Scratch::new(&git, directory)?;
    let note = gather(&scratch, &prefix).await?;
    let commit = scratch.keep(&note).await?;
    scratch.point(&reference(run, "before"), &commit).await?;
    if let Err(error) = prune(&scratch).await {
        tracing::warn!(event = "checkpoint.prune_failed", kind = %error);
    }
    Ok(Some(commit))
}

/// Forgets the states of the oldest turns. Git removes their files in time.
async fn prune(scratch: &Scratch<'_>) -> Result<()> {
    let args = [
        "for-each-ref",
        "--sort=-committerdate",
        "--format=%(refname)",
        REFS,
    ];
    let names = String::from_utf8(scratch.must(&args, b"").await?)?;
    let mut turns = HashSet::new();
    let mut old = Vec::new();
    for name in names.lines() {
        let turn = name.rsplit_once('/').map_or(name, |(turn, _)| turn);
        if !turns.contains(turn) && turns.len() >= TURNS {
            old.push(name);
        } else {
            turns.insert(turn);
        }
    }
    for name in old {
        scratch.forget(name).await?;
    }
    Ok(())
}

async fn after(
    directory: &Path,
    run: RunId,
    before: String,
    edited: &[PathBuf],
) -> Result<Checkpoint> {
    let git = which::which("git").context(t::git_missing())?;
    let prefix = locate(&git, directory).await?;
    let prefix = prefix.context(t::git_no_repository())?;
    let _lock = lock(directory).await;
    let scratch = Scratch::new(&git, directory)?;
    let mut note = gather(&scratch, &prefix).await?;
    note.edited = edited.iter().map(|path| slashed(path)).collect();
    let commit = scratch.keep(&note).await?;
    scratch.point(&reference(run, "after"), &commit).await?;
    let files = differences(&git, directory, &before, &commit).await?.len();
    Ok(Checkpoint {
        run,
        before,
        after: commit,
        files,
        undone: false,
        late: false,
    })
}

async fn recover(directory: &Path, run: RunId) -> Result<Option<Checkpoint>> {
    let Ok(git) = which::which("git") else {
        return Ok(None);
    };
    if !directory.is_dir() || locate(&git, directory).await?.is_none() {
        return Ok(None);
    }
    let state = |name| {
        let (git, name) = (&git, reference(run, name));
        async move { commit_of(git, directory, &name).await }
    };
    let Some(before) = state("before").await? else {
        return Ok(None);
    };
    // Recorded, but the database does not know: nothing says what else
    // happened between the two.
    if let Some(known) = state("after").await? {
        let files = differences(&git, directory, &before, &known).await?.len();
        return Ok(Some(Checkpoint {
            run,
            before,
            after: known,
            files,
            undone: state("undone").await?.is_some(),
            late: true,
        }));
    }
    let turn = after(directory, run, before, &[]).await?;
    Ok(Some(Checkpoint { late: true, ..turn }))
}

/// The two states an undo goes between, and whether it is a redo.
async fn direction(
    git: &Path,
    directory: &Path,
    turn: &Checkpoint,
) -> Result<(String, String, bool)> {
    for (state, expected) in [("before", &turn.before), ("after", &turn.after)] {
        let found = commit_of(git, directory, &reference(turn.run, state)).await?;
        ensure!(found.as_ref() == Some(expected), t::checkpoint_missing());
    }
    let undone = commit_of(git, directory, &reference(turn.run, "undone")).await?;
    Ok(match undone {
        Some(undone) => {
            let kept = commit_of(git, directory, &reference(turn.run, "safety")).await?;
            (undone, kept.context(t::checkpoint_missing())?, true)
        }
        None => (turn.after.clone(), turn.before.clone(), false),
    })
}

/// Paths with a filter from `.gitattributes`.
async fn filtered(scratch: &Scratch<'_>, paths: &[&str]) -> Result<HashSet<String>> {
    if paths.is_empty() {
        return Ok(HashSet::new());
    }
    let args = ["check-attr", "-z", "--stdin", "filter"];
    let output = scratch.must(&args, &listed(paths.iter().copied())).await?;
    let fields: Vec<&[u8]> = output.split(|&b| b == 0).collect();
    Ok(fields
        .as_chunks::<3>()
        .0
        .iter()
        .filter(|found| found[2] != b"unspecified" && found[2] != b"unset")
        .map(|found| String::from_utf8_lossy(found[0]).into_owned())
        .collect())
}

/// Compares the two states of a turn with the folder as it is now. The index
/// of `scratch` holds the present state afterwards.
async fn plan_in(
    scratch: &Scratch<'_>,
    prefix: &[u8],
    turn: &Checkpoint,
) -> Result<(UndoPlan, Note, Vec<Difference>)> {
    let (git, directory) = (scratch.git, scratch.directory);
    let (from, to, redo) = direction(git, directory, turn).await?;
    let (old, new) = (
        note(git, directory, &turn.before).await?,
        note(git, directory, &turn.after).await?,
    );
    let present = gather(scratch, prefix).await?;
    // A tree, not a commit: the same state read again adds no object.
    let now = scratch.line(&["write-tree"], b"").await?;
    let moved: HashSet<String> = differences(git, directory, &from, &now)
        .await?
        .into_iter()
        .map(|file| file.path)
        .collect();
    let staged = match &present.head {
        Some(_) => {
            let args = ["--cached", "--no-renames", "--name-only", "--", "."];
            diff(git, directory, &args).await?
        }
        None => {
            let output = run(git, directory, &["ls-files", "-z", "--", "."]).await?;
            ensure!(output.status.success(), failure(&output));
            output.stdout
        }
    };
    let staged: HashSet<String> = staged
        .split(|&b| b == 0)
        .map(|path| slashed(&os_path(path)))
        .collect();
    let mut files = differences(git, directory, &from, &to).await?;
    let left: BTreeSet<&String> = old.left.iter().chain(&new.left).collect();
    let paths: Vec<&str> = files.iter().map(|file| file.path.as_str()).collect();
    let filtered = filtered(scratch, &paths).await?;
    let args = ["--no-renames", "--numstat", &from, &to, "--", "."];
    let mut lines = counts(&diff(git, directory, &args).await?)?;

    let mut plan = UndoPlan {
        redo,
        head_moved: old.head != new.head,
        unrecorded: left.len(),
        files: Vec::with_capacity(files.len()),
    };
    files.sort_by_cached_key(|file| file.path.to_lowercase());
    let mut names: HashMap<String, usize> = HashMap::new();
    for path in files.iter().map(|file| &file.path) {
        if there(&directory.join(path)) {
            *names.entry(path.to_lowercase()).or_default() += 1;
        }
    }
    for file in &files {
        let path = &file.path;
        let module = |side: &Option<(String, String)>| {
            side.as_ref().is_some_and(|(mode, _)| mode == "160000")
        };
        // One file under two names, where the disk ignores the case.
        let twice = names.get(&path.to_lowercase()).is_some_and(|&n| n > 1);
        let obstacle = if module(&file.old) || module(&file.new) || twice {
            Some(Obstacle::Other)
        } else if left.contains(path) || present.left.contains(path) {
            Some(Obstacle::Unrecorded)
        } else if moved.contains(path) {
            Some(Obstacle::Changed)
        } else if file.old.is_some() && file.new.is_none() && !redo && old.ignored(path) {
            // It may have been there before, out of sight.
            Some(Obstacle::Unrecorded)
        } else if file.old.is_none() && there(&directory.join(path)) {
            // On disk, and ignored since.
            Some(Obstacle::Changed)
        } else if staged.contains(path) {
            Some(Obstacle::Staged)
        } else if filtered.contains(path) {
            Some(Obstacle::Filtered)
        } else {
            None
        };
        plan.files.push(Planned {
            file: ChangedFile {
                path: path.clone(),
                from: None,
                mark: match (&file.old, &file.new) {
                    (None, _) => GitMark::Added,
                    (_, None) => GitMark::Deleted,
                    _ => GitMark::Modified,
                },
                lines: lines.remove(path),
            },
            obstacle,
            edited: new.edited.contains(path),
        });
    }
    Ok((plan, present, files))
}

/// A file is there. A case-insensitive disk answers for another name too.
fn there(path: &Path) -> bool {
    fs::symlink_metadata(path).is_ok_and(|found| !found.is_dir())
}

/// What a file holds, with its kind. `None` when there is no file.
fn contents(path: &Path) -> Result<Option<String>> {
    let found = match fs::symlink_metadata(path) {
        Ok(found) => found,
        Err(error)
            if matches!(
                error.kind(),
                io::ErrorKind::NotFound | io::ErrorKind::NotADirectory
            ) =>
        {
            return Ok(None);
        }
        Err(error) => return Err(error.into()),
    };
    let mut hash = Sha256::new();
    if found.is_symlink() {
        hash.update(b"link\0");
        hash.update(fs::read_link(path)?.as_os_str().as_encoded_bytes());
    } else if found.is_file() {
        #[cfg(unix)]
        let program = std::os::unix::fs::PermissionsExt::mode(&found.permissions()) & 0o100 != 0;
        #[cfg(not(unix))]
        let program = false;
        hash.update(if program { b"prog\0" } else { b"file\0" });
        let mut file = fs::File::open(path)?;
        let mut part = vec![0; 64 * 1024];
        loop {
            match file.read(&mut part)? {
                0 => break,
                read => hash.update(&part[..read]),
            }
        }
    } else if found.is_dir() {
        return Ok(None);
    } else {
        return Ok(Some("other".into()));
    }
    let hash = hash.finalize();
    Ok(Some(
        hash.iter().map(|byte| format!("{byte:02x}")).collect(),
    ))
}

/// Moves a file to a name that is free.
fn shift(from: &Path, to: &Path) -> Result<()> {
    let folder = to.parent().context(t::git_format())?;
    fs::create_dir_all(folder)?;
    // An empty folder may be left where a file comes back.
    let _ = fs::remove_dir(to);
    match fs::rename(from, to) {
        Err(error) if error.kind() == io::ErrorKind::CrossesDevices => {}
        done => return Ok(done?),
    }
    // The Git directory is on another disk.
    let found = fs::symlink_metadata(from)?;
    if found.is_symlink() {
        #[cfg(unix)]
        std::os::unix::fs::symlink(fs::read_link(from)?, to)?;
        #[cfg(not(unix))]
        bail!(t::undo_link(from.display()));
    } else {
        let mut copy = tempfile::Builder::new()
            .prefix(".better-code-")
            .tempfile_in(folder)?;
        io::copy(&mut fs::File::open(from)?, &mut copy)?;
        copy.as_file().set_permissions(found.permissions())?;
        copy.as_file().sync_all()?;
        copy.persist_noclobber(to)?;
    }
    Ok(fs::remove_file(from)?)
}

/// Makes `to` hold what `hash` says, from `from`. `false` when neither has
/// it: somebody else was here, and nothing is touched.
fn transfer(from: &Path, to: &Path, hash: &str) -> Result<bool> {
    let source = contents(from)?.as_deref() == Some(hash);
    let target = contents(to)?;
    if target.as_deref() == Some(hash) {
        if source {
            fs::remove_file(from)?;
        }
        return Ok(true);
    }
    // A folder is in the way only if it is not empty; `rename` tells.
    if !source || target.is_some() {
        return Ok(false);
    }
    shift(from, to)?;
    Ok(true)
}

/// A file of an undo, with what it holds before and after. The path is
/// relative to the root of the work tree.
#[derive(Clone, Debug, PartialEq)]
struct Step {
    path: String,
    old: Option<String>,
    new: Option<String>,
}

/// An undo on its way: `old` and `new` hold files under their own paths.
struct Journal {
    /// The root of the work tree.
    top: PathBuf,
    folder: PathBuf,
    run: RunId,
    redo: bool,
    steps: Vec<Step>,
}

impl Journal {
    const PLAN: &str = "plan.json";

    async fn place(git: &Path, directory: &Path) -> Result<(PathBuf, PathBuf)> {
        let up = ask(git, directory, &["rev-parse", "--show-cdup"]).await?;
        let args = ["rev-parse", "--git-path", "better-code/undo"];
        let folder = ask(git, directory, &args).await?.context(t::git_format())?;
        let top = match up {
            Some(up) => directory.join(up).canonicalize()?,
            None => directory.to_owned(),
        };
        Ok((top, directory.join(folder)))
    }

    async fn open(git: &Path, directory: &Path) -> Result<Option<Self>> {
        let (top, folder) = Self::place(git, directory).await?;
        let text = match fs::read_to_string(folder.join(Self::PLAN)) {
            Ok(text) => text,
            Err(error) if error.kind() == io::ErrorKind::NotFound => return Ok(None),
            Err(error) => return Err(error.into()),
        };
        let plan: Value = serde_json::from_str(&text)?;
        let text = |value: &Value| value.as_str().map(String::from);
        let steps = plan["steps"].as_array().context(t::git_format())?.iter();
        Ok(Some(Self {
            top,
            folder,
            run: RunId(u128::from_str_radix(
                plan["run"].as_str().context(t::git_format())?,
                16,
            )?),
            redo: plan["redo"].as_bool().context(t::git_format())?,
            steps: steps
                .map(|step| {
                    Ok(Step {
                        path: text(&step["path"]).context(t::git_format())?,
                        old: text(&step["old"]),
                        new: text(&step["new"]),
                    })
                })
                .collect::<Result<_>>()?,
        }))
    }

    /// Files move only once this is on the disk.
    fn write(&self) -> Result<()> {
        let steps: Vec<Value> = self
            .steps
            .iter()
            .map(|step| json!({"path": step.path, "old": step.old, "new": step.new}))
            .collect();
        let plan = json!({
            "run": format!("{:032x}", self.run.0),
            "redo": self.redo,
            "steps": steps,
        });
        let mut file = tempfile::NamedTempFile::new_in(&self.folder)?;
        file.write_all(plan.to_string().as_bytes())?;
        file.as_file().sync_all()?;
        file.persist(self.folder.join(Self::PLAN))?;
        Ok(())
    }

    fn at(&self, step: &Step) -> Result<(PathBuf, PathBuf, PathBuf)> {
        let path: PathBuf = step.path.split('/').collect();
        // Nothing is written through a link to a folder elsewhere.
        let mut folder = self.top.clone();
        for part in path.parent().into_iter().flat_map(Path::components) {
            folder.push(part);
            let link = fs::symlink_metadata(&folder).is_ok_and(|found| found.is_symlink());
            ensure!(!link, t::undo_link(folder.display()));
        }
        Ok((
            self.top.join(&path),
            self.folder.join("old").join(&path),
            self.folder.join("new").join(&path),
        ))
    }

    /// Both directions can be repeated from any point. Returns what was kept.
    fn move_files(&self, forward: bool) -> Result<Kept> {
        let mut kept = HashSet::new();
        // First everything out of the way: a folder may take a file's place.
        for (first, steps) in [(true, &self.steps), (false, &self.steps)] {
            for step in steps {
                if kept.contains(&step.path) {
                    continue;
                }
                let (here, old, new) = self.at(step)?;
                let done = match (first, forward) {
                    (true, true) => (&step.old, &here, &old),
                    (false, true) => (&step.new, &new, &here),
                    (true, false) => (&step.new, &here, &new),
                    (false, false) => (&step.old, &old, &here),
                };
                if let (Some(hash), from, to) = done
                    && !transfer(from, to, hash)?
                {
                    kept.insert(step.path.clone());
                }
            }
        }
        let stays = |step: &Step| {
            if forward {
                step.new.is_some()
            } else {
                step.old.is_some()
            }
        };
        for step in self.steps.iter().filter(|step| !stays(step)) {
            let mut folder = self.top.join(&step.path);
            // Folders the change had made. Stops at the first one in use.
            while folder.pop() && folder != self.top && fs::remove_dir(&folder).is_ok() {}
        }
        let mut kept: Kept = kept.into_iter().collect();
        kept.sort();
        Ok(kept)
    }

    fn remove(&self) -> Result<()> {
        // Without the plan it is no undo any more, only files to remove.
        fs::remove_file(self.folder.join(Self::PLAN))?;
        Ok(fs::remove_dir_all(&self.folder)?)
    }

    /// Records in Git that the undo (or redo) is done.
    async fn conclude(&self, scratch: &Scratch<'_>, kept: &Kept) -> Result<()> {
        let name = |state| reference(self.run, state);
        if self.redo {
            for state in ["undone", "safety"] {
                if commit_of(scratch.git, scratch.directory, &name(state))
                    .await?
                    .is_some()
                {
                    scratch.forget(&name(state)).await?;
                }
            }
            return Ok(());
        }
        // The state before the undo with the files it changed, and not what
        // somebody else changed meanwhile.
        let target = name("before");
        let safety = name("safety");
        scratch.must(&["read-tree", &safety], b"").await?;
        let done = self.steps.iter().filter(|step| !kept.contains(&step.path));
        let mut gone: BTreeSet<&str> = done.map(|step| step.path.as_str()).collect();
        let mut entries = Vec::new();
        let args = ["ls-tree", "-r", "-z", "--full-tree", &target];
        for found in scratch.must(&args, b"").await?.split(|&b| b == 0) {
            let path = found.splitn(2, |&b| b == b'\t').nth(1);
            let path = path.map(|path| slashed(&os_path(path)));
            if path.is_some_and(|path| gone.remove(path.as_str())) {
                entries.extend(found);
                entries.push(0);
            }
        }
        let none = scratch.line(&["rev-parse", &target], b"").await?.len();
        let mut removed = Vec::new();
        for path in gone {
            removed.extend(format!("0 {}\t{path}\0", "0".repeat(none)).into_bytes());
        }
        // A folder takes a file's place only once the file is gone.
        removed.extend(entries);
        let entries = removed;
        let args = ["update-index", "-z", "--index-info"];
        scratch.must(&args, &entries).await?;
        let note = note(scratch.git, scratch.directory, &safety).await?;
        let commit = scratch.keep(&note).await?;
        scratch.point(&name("undone"), &commit).await
    }
}

async fn undo(directory: &Path, turn: &Checkpoint, redo: bool, paths: &[String]) -> Result<()> {
    let git = which::which("git").context(t::git_missing())?;
    let prefix = locate(&git, directory).await?;
    let prefix = prefix.context(t::git_no_repository())?;
    let _lock = lock(directory).await;
    ensure!(!in_progress(&git, directory).await?, t::git_in_progress());
    let (top, folder) = Journal::place(&git, directory).await?;
    ensure!(!folder.join(Journal::PLAN).exists(), t::undo_interrupted());
    let status = super::status(directory).await?.unwrap_or_default();
    ensure!(
        !status.entries.iter().any(|entry| entry.conflicted),
        t::git_in_progress()
    );

    let whole = |path: &str| format!("{}{path}", slashed_prefix(&prefix));
    // Before the state is recorded, so that a later change is noticed.
    let mut old = HashMap::new();
    for path in paths {
        old.insert(path.as_str(), contents(&directory.join(path))?);
    }
    let scratch = Scratch::new(&git, directory)?;
    let (plan, present, files) = plan_in(&scratch, &prefix, turn).await?;
    ensure!(plan.redo == redo && !paths.is_empty(), t::undo_changed());
    let allowed: HashSet<&str> = plan
        .files
        .iter()
        .filter(|file| file.obstacle.is_none())
        .map(|file| file.file.path.as_str())
        .collect();
    let chosen: HashSet<&str> = paths.iter().map(String::as_str).collect();
    ensure!(chosen.is_subset(&allowed), t::undo_changed());

    // Left by an undo that ended before anything moved.
    if folder.exists() {
        fs::remove_dir_all(&folder)?;
    }
    fs::create_dir_all(folder.join("new"))?;
    // The copy of the present state: never overwritten by a failed redo.
    let copy = reference(turn.run, if redo { "redone" } else { "safety" });
    let now = scratch.keep(&present).await?;
    scratch.point(&copy, &now).await?;
    let (_, to, _) = direction(&git, directory, turn).await?;
    scratch.must(&["read-tree", &to], b"").await?;
    let wanted = files
        .iter()
        .filter(|file| file.new.is_some() && chosen.contains(file.path.as_str()))
        .map(|file| file.path.as_str());
    let wanted: Vec<&str> = wanted.collect();
    let staging = folder.join("new").canonicalize()?;
    if !wanted.is_empty() {
        let mut prefix = std::ffi::OsString::from("--prefix=");
        prefix.push(plain(&staging));
        prefix.push("/");
        let args: [&OsStr; 5] = [
            "checkout-index".as_ref(),
            "--quiet".as_ref(),
            &prefix,
            "-z".as_ref(),
            "--stdin".as_ref(),
        ];
        scratch.must(&args, &listed(wanted.iter().copied())).await?;
    }
    let mut journal = Journal {
        top,
        folder: folder.clone(),
        run: turn.run,
        redo,
        steps: Vec::new(),
    };
    for path in paths {
        let full = whole(path);
        let staged: PathBuf = full.split('/').collect();
        let new = contents(&staging.join(staged))?;
        ensure!(
            new.is_some() == wanted.contains(&path.as_str()),
            t::git_format()
        );
        let old = old.remove(path.as_str()).flatten();
        if old != new {
            let path = full;
            journal.steps.push(Step { path, old, new });
        }
    }
    for step in &journal.steps {
        journal.at(step)?;
    }
    journal.write()?;
    let journal = tokio::task::spawn_blocking(move || {
        let done = journal.move_files(true);
        (journal, done)
    });
    let (journal, done) = journal.await?;
    let error = match done {
        Ok(kept) if kept.is_empty() => {
            journal.conclude(&scratch, &kept).await?;
            return journal.remove();
        }
        Ok(_) => anyhow::anyhow!(t::undo_changed()),
        Err(error) => error,
    };
    // All of them or none.
    journal.move_files(false)?;
    journal.remove()?;
    Err(error)
}

/// Git for Windows does not take the `\\?\` form of a path.
fn plain(path: &Path) -> PathBuf {
    match path.to_str().and_then(|path| path.strip_prefix(r"\\?\")) {
        Some(short) if !short.starts_with("UNC") => short.replace('\\', "/").into(),
        _ => path.to_owned(),
    }
}

fn slashed_prefix(prefix: &[u8]) -> String {
    match slashed(&os_path(prefix)) {
        path if path.is_empty() => path,
        path => format!("{path}/"),
    }
}

async fn interrupted(directory: &Path) -> Result<Option<Journal>> {
    let Ok(git) = which::which("git") else {
        return Ok(None);
    };
    if !directory.is_dir() || locate(&git, directory).await?.is_none() {
        return Ok(None);
    }
    Journal::open(&git, directory).await
}

async fn settle(directory: &Path, finish: bool) -> Result<Kept> {
    let git = which::which("git").context(t::git_missing())?;
    let _lock = lock(directory).await;
    let Some(journal) = interrupted(directory).await? else {
        return Ok(Vec::new());
    };
    let kept = journal.move_files(finish)?;
    if finish {
        let scratch = Scratch::new(&git, directory)?;
        journal.conclude(&scratch, &kept).await?;
    }
    journal.remove()?;
    Ok(kept)
}

impl Checkpoints for super::LocalGit {
    fn before(&self, root: PathBuf, run: RunId) -> BoxFuture<'static, Result<Option<String>>> {
        Box::pin(async move { limited(before(&root, run)).await })
    }

    fn after(
        &self,
        root: PathBuf,
        run: RunId,
        before: String,
        edited: Vec<PathBuf>,
    ) -> BoxFuture<'static, Result<Checkpoint>> {
        Box::pin(async move { limited(after(&root, run, before, &edited)).await })
    }

    fn recover(&self, root: PathBuf, run: RunId) -> BoxFuture<'static, Result<Option<Checkpoint>>> {
        Box::pin(async move { limited(recover(&root, run)).await })
    }

    fn plan(&self, root: PathBuf, turn: Checkpoint) -> BoxFuture<'static, Result<UndoPlan>> {
        Box::pin(async move {
            let git = which::which("git").context(t::git_missing())?;
            let prefix = locate(&git, &root).await?;
            let prefix = prefix.context(t::git_no_repository())?;
            let _lock = lock(&root).await;
            let scratch = Scratch::new(&git, &root)?;
            Ok(plan_in(&scratch, &prefix, &turn).await?.0)
        })
    }

    fn undo(
        &self,
        root: PathBuf,
        turn: Checkpoint,
        redo: bool,
        paths: Vec<String>,
    ) -> BoxFuture<'static, Result<()>> {
        Box::pin(async move { undo(&root, &turn, redo, &paths).await })
    }

    fn interrupted(&self, root: PathBuf) -> BoxFuture<'static, Result<Option<Interrupted>>> {
        Box::pin(async move {
            let found = interrupted(&root).await?;
            Ok(found.map(|journal| Interrupted {
                run: journal.run,
                redo: journal.redo,
                files: journal.steps.len(),
            }))
        })
    }

    fn settle(&self, root: PathBuf, finish: bool) -> BoxFuture<'static, Result<Kept>> {
        Box::pin(async move { settle(&root, finish).await })
    }
}

#[cfg(test)]
mod tests;
