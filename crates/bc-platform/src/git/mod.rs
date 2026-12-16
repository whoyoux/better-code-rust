//! Git status of a project folder (GIT-01), read from the installed Git CLI.
//!
//! [`status`] never writes to the repository: it runs with
//! `--no-optional-locks`, so a background refresh does not take `index.lock`
//! away from the user or an agent.

mod branches;
mod changes;
mod checkpoints;
mod publish;
pub use branches::{branches, create, switch};
pub use changes::{LocalGit, changes, compare};
pub(crate) use changes::{mark, slashed};
pub use publish::{commit, outgoing, push};

use crate::providers::hidden;
use anyhow::{Context, Result, bail, ensure};
use bc_i18n::platform as t;
use process_wrap::tokio::CommandWrap;
use std::path::{Path, PathBuf};
use std::process::{Output, Stdio};
use std::time::Duration;

const TIMEOUT: Duration = Duration::from_secs(30);

/// Variables that would point Git at another repository than the folder's own.
const REDIRECTS: [&str; 6] = [
    "GIT_DIR",
    "GIT_WORK_TREE",
    "GIT_COMMON_DIR",
    "GIT_INDEX_FILE",
    "GIT_OBJECT_DIRECTORY",
    "GIT_NAMESPACE",
];

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Status {
    /// The current branch, or `None` when HEAD is detached.
    pub branch: Option<String>,
    /// The commit at HEAD, or `None` before the first commit.
    pub commit: Option<String>,
    pub upstream: Option<Upstream>,
    /// Changes inside the folder, one entry per path, untracked files listed
    /// one by one.
    pub entries: Vec<Entry>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Upstream {
    pub name: String,
    /// Commits ahead and behind. `None` when they cannot be counted, e.g. the
    /// upstream branch was deleted.
    pub ahead_behind: Option<(u64, u64)>,
}

/// One changed path. Both paths are relative to the folder given to [`status`].
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Entry {
    pub path: PathBuf,
    /// Where a renamed or copied file came from.
    pub original_path: Option<PathBuf>,
    /// The index compared with HEAD; for a conflict, "our" side.
    pub index: State,
    /// The working tree compared with the index; for a conflict, "their" side.
    pub worktree: State,
    /// An unresolved merge conflict.
    pub conflicted: bool,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum State {
    Unmodified,
    Modified,
    TypeChanged,
    Added,
    Deleted,
    Renamed,
    Copied,
    Unmerged,
    Untracked,
}

/// Status of the work tree that contains `directory`, limited to that folder.
/// `Ok(None)` when the folder is not in a Git repository.
///
/// A file moved into or out of the folder shows as added or deleted.
/// Dropping the future kills Git.
pub async fn status(directory: &Path) -> Result<Option<Status>> {
    ensure!(directory.is_dir(), t::folder_missing(directory.display()));
    let git = which::which("git").context(t::git_missing())?;

    let Some(prefix) = locate(&git, directory).await? else {
        return Ok(None);
    };
    let output = run(
        &git,
        directory,
        &[
            "status",
            "--porcelain=v2",
            "-z",
            "--branch",
            // Stated explicitly, so user configuration cannot change them.
            "--ahead-behind",
            "--renames",
            "--untracked-files=all",
            "--",
            ".",
        ],
    )
    .await?;
    if !output.status.success() {
        return Err(failure(&output));
    }
    parse(&output.stdout, &prefix).map(Some)
}

/// The folder's path from the root of its repository, where the paths Git
/// prints begin: empty or ending with `/`. `None` outside a repository.
async fn locate(git: &Path, directory: &Path) -> Result<Option<Vec<u8>>> {
    let mut prefix = run(git, directory, &["rev-parse", "--show-prefix"]).await?;
    if !prefix.status.success() {
        if String::from_utf8_lossy(&prefix.stderr).contains("not a git repository") {
            return Ok(None);
        }
        return Err(failure(&prefix));
    }
    if prefix.stdout.ends_with(b"\n") {
        prefix.stdout.pop();
    }
    Ok(Some(prefix.stdout))
}

async fn run(git: &Path, directory: &Path, args: &[&str]) -> Result<Output> {
    let mut command = CommandWrap::with_new(git, |cmd| {
        cmd.args(["--no-optional-locks", "-c", "core.fsmonitor=false"])
            .args(args)
            .current_dir(directory)
            // `status` recognises "not a git repository" by its English text.
            .env("LC_ALL", "C")
            .stdin(Stdio::null())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped());
        for name in REDIRECTS {
            cmd.env_remove(name);
        }
    });
    hidden(&mut command);
    let child = command.spawn().context(t::git_not_started())?;
    tokio::time::timeout(TIMEOUT, Box::into_pin(child.wait_with_output()))
        .await
        .context(t::git_timeout())?
        .context(t::git_output())
}

fn failure(output: &Output) -> anyhow::Error {
    anyhow::anyhow!(t::git_failed(
        String::from_utf8_lossy(&output.stderr).trim()
    ))
}

/// Parses `git status --porcelain=v2 -z --branch`. `prefix` is the folder's
/// path from the repository root, empty or ending with `/`.
fn parse(output: &[u8], prefix: &[u8]) -> Result<Status> {
    let mut status = Status::default();
    let mut records = output.split(|&b| b == 0).filter(|r| !r.is_empty());
    while let Some(record) = records.next() {
        match record[0] {
            b'#' => header(&mut status, &String::from_utf8_lossy(record))?,
            b'?' => status.entries.push(Entry {
                path: relative(record.get(2..).context(t::git_format())?, prefix)?,
                original_path: None,
                index: State::Unmodified,
                worktree: State::Untracked,
                conflicted: false,
            }),
            kind @ (b'1' | b'2' | b'u') => {
                // Space-separated fields before the path, which may itself
                // contain spaces.
                let fields = match kind {
                    b'1' => 8,
                    b'2' => 9,
                    _ => 10,
                };
                let mut parts = record.splitn(fields + 1, |&b| b == b' ');
                let xy = parts.nth(1).context(t::git_format())?;
                let &[index, worktree] = xy else {
                    bail!(t::git_format());
                };
                let path = parts.nth(fields - 2).context(t::git_format())?;
                // With `-z` a rename's source is the following record.
                let original_path = match kind {
                    b'2' => Some(relative(records.next().context(t::git_format())?, prefix)?),
                    _ => None,
                };
                status.entries.push(Entry {
                    path: relative(path, prefix)?,
                    original_path,
                    index: state(index)?,
                    worktree: state(worktree)?,
                    conflicted: kind == b'u',
                });
            }
            _ => bail!(t::git_format()),
        }
    }
    Ok(status)
}

fn header(status: &mut Status, line: &str) -> Result<()> {
    let Some((name, value)) = line.strip_prefix("# ").and_then(|l| l.split_once(' ')) else {
        return Ok(());
    };
    match name {
        "branch.oid" if value != "(initial)" => status.commit = Some(value.into()),
        "branch.head" if value != "(detached)" => status.branch = Some(value.into()),
        "branch.upstream" => {
            status.upstream = Some(Upstream {
                name: value.into(),
                ahead_behind: None,
            });
        }
        "branch.ab" => {
            let counts = value.split_once(' ').and_then(|(ahead, behind)| {
                Some((
                    ahead.strip_prefix('+')?.parse().ok()?,
                    behind.strip_prefix('-')?.parse().ok()?,
                ))
            });
            status
                .upstream
                .as_mut()
                .context(t::git_format())?
                .ahead_behind = Some(counts.context(t::git_format())?);
        }
        // Git may add headers; they are safe to skip.
        _ => {}
    }
    Ok(())
}

fn state(code: u8) -> Result<State> {
    Ok(match code {
        b'.' => State::Unmodified,
        b'M' => State::Modified,
        b'T' => State::TypeChanged,
        b'A' => State::Added,
        b'D' => State::Deleted,
        b'R' => State::Renamed,
        b'C' => State::Copied,
        b'U' => State::Unmerged,
        _ => bail!(t::git_format()),
    })
}

fn relative(path: &[u8], prefix: &[u8]) -> Result<PathBuf> {
    let path = path.strip_prefix(prefix).context(t::git_format())?;
    ensure!(!path.is_empty(), t::git_format());
    Ok(os_path(path))
}

/// Unix file names are bytes and are kept exactly.
#[cfg(unix)]
fn os_path(bytes: &[u8]) -> PathBuf {
    use std::os::unix::ffi::OsStrExt;
    std::ffi::OsStr::from_bytes(bytes).into()
}

/// Git for Windows writes paths as UTF-8.
#[cfg(not(unix))]
fn os_path(bytes: &[u8]) -> PathBuf {
    String::from_utf8_lossy(bytes).into_owned().into()
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs;
    use std::process::Command;
    use tempfile::TempDir;

    /// Setup commands for disposable repositories, without the user's config.
    pub(super) fn git(directory: &Path, args: &[&str]) -> Output {
        let mut command = Command::new(which::which("git").unwrap());
        command
            .args([
                "-c",
                "user.name=Test",
                "-c",
                "user.email=test@example.invalid",
            ])
            .args(["-c", "commit.gpgsign=false", "-c", "core.autocrlf=false"])
            .args(args)
            .current_dir(directory)
            .env("GIT_CONFIG_GLOBAL", directory.join("no-such-config"))
            .env("GIT_CONFIG_NOSYSTEM", "1");
        for name in REDIRECTS {
            command.env_remove(name);
        }
        command.output().unwrap()
    }

    pub(super) fn ok(directory: &Path, args: &[&str]) {
        let output = git(directory, args);
        assert!(
            output.status.success(),
            "git {args:?}: {}",
            String::from_utf8_lossy(&output.stderr)
        );
    }

    pub(super) fn write(root: &Path, path: &str, text: &str) {
        let path = root.join(path);
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        fs::write(path, text).unwrap();
    }

    pub(super) fn repository() -> TempDir {
        let dir = tempfile::tempdir().unwrap();
        ok(dir.path(), &["init", "--quiet", "--initial-branch=main"]);
        dir
    }

    pub(super) fn commit(root: &Path) {
        ok(root, &["add", "--all"]);
        ok(root, &["commit", "--quiet", "-m", "test"]);
    }

    async fn read(directory: &Path) -> Status {
        status(directory).await.unwrap().expect("a repository")
    }

    #[track_caller]
    fn entry<'a>(status: &'a Status, path: &str) -> &'a Entry {
        status
            .entries
            .iter()
            .find(|e| e.path == Path::new(path))
            .unwrap_or_else(|| panic!("no {path} in {:?}", status.entries))
    }

    #[track_caller]
    fn assert_states(status: &Status, path: &str, index: State, worktree: State) {
        let entry = entry(status, path);
        assert_eq!((entry.index, entry.worktree), (index, worktree), "{path}");
    }

    #[tokio::test]
    async fn outside_a_repository() {
        let dir = tempfile::tempdir().unwrap();
        assert_eq!(status(dir.path()).await.unwrap(), None);
        assert!(status(&dir.path().join("missing")).await.is_err());
    }

    #[tokio::test]
    async fn new_files_before_the_first_commit() {
        let repo = repository();
        let root = repo.path();
        assert_eq!(
            read(root).await,
            Status {
                branch: Some("main".into()),
                ..Status::default()
            }
        );

        write(root, "nowy plik.txt", "a");
        write(root, "zażółć/gęślą jaźń 日本.txt", "b");
        let status = read(root).await;
        assert_eq!(status.commit, None);
        assert_eq!(status.entries.len(), 2);
        assert_states(
            &status,
            "nowy plik.txt",
            State::Unmodified,
            State::Untracked,
        );
        assert_states(
            &status,
            "zażółć/gęślą jaźń 日本.txt",
            State::Unmodified,
            State::Untracked,
        );
    }

    #[tokio::test]
    async fn changes_in_and_outside_the_index() {
        let repo = repository();
        let root = repo.path();
        for name in ["staged", "unstaged", "both", "gone", "removed"] {
            write(root, name, "one\n");
        }
        commit(root);

        write(root, "staged", "two\n");
        write(root, "both", "two\n");
        write(root, "added", "new\n");
        ok(root, &["add", "staged", "both", "added"]);
        write(root, "both", "three\n");
        write(root, "unstaged", "two\n");
        fs::remove_file(root.join("gone")).unwrap();
        ok(root, &["rm", "--quiet", "removed"]);

        let status = read(root).await;
        assert_eq!(status.commit.as_ref().map(String::len), Some(40));
        assert_eq!(status.entries.len(), 6);
        assert_states(&status, "staged", State::Modified, State::Unmodified);
        assert_states(&status, "unstaged", State::Unmodified, State::Modified);
        assert_states(&status, "both", State::Modified, State::Modified);
        assert_states(&status, "added", State::Added, State::Unmodified);
        assert_states(&status, "gone", State::Unmodified, State::Deleted);
        assert_states(&status, "removed", State::Deleted, State::Unmodified);
    }

    #[tokio::test]
    async fn rename_with_spaces_and_unicode() {
        let repo = repository();
        let root = repo.path();
        write(root, "stara nazwa ą.txt", "content that stays the same\n");
        commit(root);
        // Configuration must not turn a rename into an add and a delete.
        ok(root, &["config", "status.renames", "false"]);
        ok(root, &["mv", "stara nazwa ą.txt", "nowa  nazwa ź.txt"]);
        write(root, "other", "");

        let status = read(root).await;
        assert_eq!(status.entries.len(), 2);
        let renamed = entry(&status, "nowa  nazwa ź.txt");
        assert_eq!(
            renamed.original_path.as_deref(),
            Some(Path::new("stara nazwa ą.txt"))
        );
        assert_eq!(renamed.index, State::Renamed);
        // The record after a rename's two paths is still read.
        assert_states(&status, "other", State::Unmodified, State::Untracked);
    }

    #[tokio::test]
    async fn folder_inside_a_repository() {
        let repo = repository();
        let root = repo.path();
        write(root, "apps [1] ą/demo/inside", "one\n");
        write(
            root,
            "apps [1] ą/demo/moves out",
            "moves out of the folder\n",
        );
        write(root, "moves in", "moves into the folder\n");
        write(root, "outside", "one\n");
        commit(root);

        write(root, "apps [1] ą/demo/inside", "two\n");
        write(root, "apps [1] ą/demo/sub/new", "");
        write(root, "outside", "two\n");
        ok(root, &["mv", "moves in", "apps [1] ą/demo/moved in"]);
        ok(root, &["mv", "apps [1] ą/demo/moves out", "moved out"]);

        let status = read(&root.join("apps [1] ą").join("demo")).await;
        assert_eq!(status.entries.len(), 4, "{:?}", status.entries);
        assert_states(&status, "inside", State::Unmodified, State::Modified);
        assert_states(&status, "sub/new", State::Unmodified, State::Untracked);
        assert_states(&status, "moved in", State::Added, State::Unmodified);
        assert_states(&status, "moves out", State::Deleted, State::Unmodified);
    }

    /// Windows accepts a path typed in another case than the one on disk.
    #[cfg(windows)]
    #[tokio::test]
    async fn folder_spelled_in_another_case() {
        let repo = repository();
        let root = repo.path();
        write(root, "Folder/File", "one\n");
        commit(root);
        write(root, "Folder/File", "two\n");

        let status = read(&root.join("fOLDER")).await;
        assert_states(&status, "File", State::Unmodified, State::Modified);
    }

    #[tokio::test]
    async fn conflict_detached_head_and_upstream() {
        let repo = repository();
        let root = repo.path();
        write(root, "file", "base\n");
        commit(root);
        ok(root, &["branch", "other"]);
        write(root, "file", "ours\n");
        commit(root);
        ok(root, &["switch", "--quiet", "other"]);
        write(root, "file", "theirs\n");
        commit(root);
        ok(root, &["branch", "--set-upstream-to=main"]);
        assert_eq!(
            read(root).await.upstream,
            Some(Upstream {
                name: "main".into(),
                ahead_behind: Some((1, 1)),
            })
        );

        assert!(!git(root, &["merge", "main"]).status.success());
        let status = read(root).await;
        assert!(entry(&status, "file").conflicted);
        assert_states(&status, "file", State::Unmerged, State::Unmerged);

        ok(root, &["merge", "--abort"]);
        ok(root, &["switch", "--quiet", "--detach"]);
        let status = read(root).await;
        assert_eq!(status.branch, None);
        assert_eq!(status.upstream, None);
        assert!(status.commit.is_some());
    }

    #[test]
    fn rejects_truncated_output() {
        assert!(parse(b"2 R. N... 100644 100644 100644 a a R100 new\0", b"").is_err());
        assert!(parse(b"1 M. N... 100644\0", b"").is_err());
        assert!(parse(b"? elsewhere\0", b"folder/").is_err());
        assert!(parse(b"x\0", b"").is_err());
    }
}
