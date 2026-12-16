//! What changed in a folder and the two texts of a changed file (GIT-07).
use super::{Entry, State, checkpoints::reference, failure, locate, os_path, run};
use crate::files::{self, MAX_DOCUMENT_BYTES};
use anyhow::{Context, Result, ensure};
use bc_engine::{
    Branch, Branches, ChangeSource, ChangedFile, Changes, Comparison, FileView, GitMark, Outgoing,
    Publishing, Repository,
};
use bc_i18n::platform as t;
use futures::future::BoxFuture;
use std::{
    collections::HashMap,
    path::{Path, PathBuf},
};

/// The installed Git, for the engine.
pub struct LocalGit;

/// Options of every `diff`: no program from the user's configuration runs.
const DIFF: [&str; 7] = [
    "diff",
    "--no-ext-diff",
    "--no-textconv",
    "--no-color",
    "--relative",
    "-M",
    "-z",
];

pub(crate) fn slashed(path: &Path) -> String {
    path.components()
        .map(|part| part.as_os_str().to_string_lossy())
        .collect::<Vec<_>>()
        .join("/")
}

pub(crate) fn mark(entry: &Entry) -> GitMark {
    use State::*;
    if entry.conflicted {
        return GitMark::Conflicted;
    }
    match (entry.index, entry.worktree) {
        (_, Untracked) => GitMark::Untracked,
        (Deleted, _) | (_, Deleted) => GitMark::Deleted,
        (Renamed | Copied, _) => GitMark::Renamed,
        (Added, _) => GitMark::Added,
        _ => GitMark::Modified,
    }
}

/// One line of output, `None` when Git says no.
pub(super) async fn ask(git: &Path, directory: &Path, args: &[&str]) -> Result<Option<String>> {
    let output = run(git, directory, args).await?;
    let text = String::from_utf8_lossy(&output.stdout).trim().to_owned();
    Ok((output.status.success() && !text.is_empty()).then_some(text))
}

/// The branch the work goes back to: the main one of `origin`, or else a local
/// one. Not the current branch itself: `main` is compared with `origin/main`.
async fn base(git: &Path, directory: &Path, branch: Option<&str>) -> Result<Option<String>> {
    let default = [
        "symbolic-ref",
        "--quiet",
        "--short",
        "refs/remotes/origin/HEAD",
    ];
    let default = ask(git, directory, &default).await?;
    let known = ["origin/main", "origin/master", "main", "master"].map(String::from);
    for name in default.into_iter().chain(known) {
        if branch == Some(name.as_str()) {
            continue;
        }
        let reference = if name.contains('/') {
            format!("refs/remotes/{name}^{{commit}}")
        } else {
            format!("refs/heads/{name}^{{commit}}")
        };
        let check = ["rev-parse", "--verify", "--quiet", &reference];
        if ask(git, directory, &check).await?.is_some() {
            return Ok(Some(name));
        }
    }
    Ok(None)
}

/// The base and the commit at which the branch left it.
async fn fork(
    git: &Path,
    directory: &Path,
    branch: Option<&str>,
) -> Result<Option<(String, String)>> {
    let Some(base) = base(git, directory, branch).await? else {
        return Ok(None);
    };
    let commit = ask(git, directory, &["merge-base", "HEAD", &base]).await?;
    Ok(commit.map(|commit| (base, commit)))
}

pub(super) async fn branch(git: &Path, directory: &Path) -> Result<Option<String>> {
    ask(
        git,
        directory,
        &["symbolic-ref", "--quiet", "--short", "HEAD"],
    )
    .await
}

pub(super) async fn diff(git: &Path, directory: &Path, args: &[&str]) -> Result<Vec<u8>> {
    let args: Vec<&str> = DIFF.iter().chain(args).copied().collect();
    let output = run(git, directory, &args).await?;
    ensure!(output.status.success(), failure(&output));
    Ok(output.stdout)
}

/// `--numstat -z`: added and removed lines by the new path.
pub(super) fn counts(output: &[u8]) -> Result<HashMap<String, (u32, u32)>> {
    let mut counts = HashMap::new();
    let mut records = output.split(|&b| b == 0);
    while let Some(record) = records.next().filter(|record| !record.is_empty()) {
        let mut parts = record.splitn(3, |&b| b == b'\t');
        let mut count = || {
            let text = parts.next().context(t::git_format())?;
            // `-` for a binary file.
            Result::<_>::Ok(std::str::from_utf8(text)?.parse::<u32>().ok())
        };
        let (added, removed) = (count()?, count()?);
        let mut path = parts.next().context(t::git_format())?;
        if path.is_empty() {
            // A renamed file: the old path and the new one follow.
            records.next().context(t::git_format())?;
            path = records.next().context(t::git_format())?;
        }
        if let Some(lines) = added.zip(removed) {
            counts.insert(slashed(&os_path(path)), lines);
        }
    }
    Ok(counts)
}

/// `--name-status -z`.
fn names(output: &[u8]) -> Result<Vec<ChangedFile>> {
    let mut files = Vec::new();
    let mut records = output.split(|&b| b == 0);
    while let Some(status) = records.next().filter(|record| !record.is_empty()) {
        let mut path = || {
            let path = records.next().context(t::git_format())?;
            Result::<_>::Ok(slashed(&os_path(path)))
        };
        let first = path()?;
        let (from, path) = match status[0] {
            b'R' | b'C' => (Some(first), path()?),
            _ => (None, first),
        };
        files.push(ChangedFile {
            path,
            from,
            mark: match status[0] {
                b'R' | b'C' => GitMark::Renamed,
                b'A' => GitMark::Added,
                b'D' => GitMark::Deleted,
                b'U' => GitMark::Conflicted,
                _ => GitMark::Modified,
            },
            lines: None,
        });
    }
    Ok(files)
}

/// Every path once: a file taken out of the index and still on disk has two
/// entries, and compared with the last commit it is only modified.
pub(super) fn uncommitted(entries: &[Entry]) -> Vec<ChangedFile> {
    let mut files: Vec<ChangedFile> = Vec::new();
    let mut places = HashMap::new();
    for entry in entries {
        // Added to the index and deleted since: nothing is left of it.
        if entry.index == State::Added && entry.worktree == State::Deleted {
            continue;
        }
        let file = ChangedFile {
            path: slashed(&entry.path),
            from: entry.original_path.as_deref().map(slashed),
            mark: mark(entry),
            lines: None,
        };
        match places.get(&file.path) {
            Some(&place) => {
                let known: &mut ChangedFile = &mut files[place];
                known.mark = GitMark::Modified;
            }
            None => {
                places.insert(file.path.clone(), files.len());
                files.push(file);
            }
        }
    }
    files
}

pub async fn changes(directory: &Path, source: ChangeSource) -> Result<Option<Changes>> {
    let Ok(git) = which::which("git") else {
        return Ok(None);
    };
    if !directory.is_dir() || locate(&git, directory).await?.is_none() {
        return Ok(None);
    }
    let mut found = Changes::default();
    match source {
        ChangeSource::Uncommitted => {
            let Some(status) = super::status(directory).await? else {
                return Ok(None);
            };
            found.files = uncommitted(&status.entries);
            if status.commit.is_some() && !found.files.is_empty() {
                let numbers = diff(&git, directory, &["--numstat", "HEAD", "--", "."]).await?;
                let mut counts = counts(&numbers)?;
                for file in &mut found.files {
                    file.lines = counts.remove(&file.path);
                }
            }
            found.branch = status.branch;
        }
        ChangeSource::Branch => {
            found.branch = branch(&git, directory).await?;
            if let Some((base, commit)) = fork(&git, directory, found.branch.as_deref()).await? {
                let range = [commit.as_str(), "HEAD", "--", "."];
                let with = |option| [&[option], &range[..]].concat();
                found.files = names(&diff(&git, directory, &with("--name-status")).await?)?;
                let mut counts = counts(&diff(&git, directory, &with("--numstat")).await?)?;
                for file in &mut found.files {
                    file.lines = counts.remove(&file.path);
                }
                found.base = Some(base);
            }
        }
        ChangeSource::Turn(run) => {
            found.branch = branch(&git, directory).await?;
            let (before, after) = (reference(run, "before"), reference(run, "after"));
            let range = [before.as_str(), &after, "--", "."];
            let with = |option| [&["--no-renames", option], &range[..]].concat();
            found.files = names(&diff(&git, directory, &with("--name-status")).await?)?;
            let mut counts = counts(&diff(&git, directory, &with("--numstat")).await?)?;
            for file in &mut found.files {
                file.lines = counts.remove(&file.path);
            }
        }
    }
    let order = |file: &ChangedFile| (file.mark != GitMark::Conflicted, file.path.to_lowercase());
    found.files.sort_by_cached_key(order);
    Ok(Some(found))
}

enum Side {
    None,
    Text(String),
    Binary,
    TooLarge,
    Other,
}

/// A file in a commit.
async fn committed(git: &Path, directory: &Path, commit: &str, path: &str) -> Result<Side> {
    // Relative to the folder, whatever the path begins with.
    let name = format!("{commit}:./{path}");
    let Some(kind) = ask(git, directory, &["cat-file", "-t", &name]).await? else {
        return Ok(Side::None);
    };
    if kind != "blob" {
        return Ok(Side::Other);
    }
    let size = ask(git, directory, &["cat-file", "-s", &name]).await?;
    let size: u64 = size.context(t::git_format())?.parse()?;
    if size > MAX_DOCUMENT_BYTES {
        return Ok(Side::TooLarge);
    }
    let output = run(git, directory, &["cat-file", "blob", &name]).await?;
    ensure!(output.status.success(), failure(&output));
    Ok(match String::from_utf8(output.stdout) {
        Ok(text) if !text.contains('\0') => Side::Text(text),
        _ => Side::Binary,
    })
}

/// The file on disk.
async fn present(directory: &Path, path: &str) -> Result<Side> {
    let path: PathBuf = path.split('/').collect();
    let whole = directory.join(&path);
    let folder = directory.to_owned();
    tokio::task::spawn_blocking(move || {
        match std::fs::symlink_metadata(&whole) {
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => return Ok(Side::None),
            Err(error) => return Err(error.into()),
            Ok(found) if !found.is_file() => return Ok(Side::Other),
            Ok(found) if found.len() > MAX_DOCUMENT_BYTES => return Ok(Side::TooLarge),
            Ok(_) => {}
        }
        Ok(match files::read(&folder, &path)? {
            FileView::Text(file) => Side::Text(file.text),
            FileView::Image(image) => match image.source {
                Some(file) => Side::Text(file.text),
                None => Side::Binary,
            },
            FileView::Missing => Side::None,
            FileView::TooLarge => Side::TooLarge,
            FileView::InvalidImage
            | FileView::ImageLimit
            | FileView::Pdf { .. }
            | FileView::Binary => Side::Binary,
        })
    })
    .await
    .context(t::files_interrupted())?
}

pub async fn compare(
    directory: &Path,
    source: ChangeSource,
    file: &ChangedFile,
) -> Result<Comparison> {
    let git = which::which("git").context(t::git_missing())?;
    let before = file.from.as_deref().unwrap_or(&file.path);
    let (old, new) = match source {
        ChangeSource::Uncommitted => (
            committed(&git, directory, "HEAD", before).await?,
            present(directory, &file.path).await?,
        ),
        ChangeSource::Branch => {
            let branch = branch(&git, directory).await?;
            let Some((_, commit)) = fork(&git, directory, branch.as_deref()).await? else {
                return Ok(Comparison::Other);
            };
            (
                committed(&git, directory, &commit, before).await?,
                committed(&git, directory, "HEAD", &file.path).await?,
            )
        }
        ChangeSource::Turn(run) => (
            committed(&git, directory, &reference(run, "before"), &file.path).await?,
            committed(&git, directory, &reference(run, "after"), &file.path).await?,
        ),
    };
    // Git may change the ends of lines between a commit and the disk.
    let text = |side| match side {
        Side::Text(text) => {
            let text = text.strip_prefix('\u{feff}').unwrap_or(&text);
            Some(text.replace("\r\n", "\n"))
        }
        _ => None,
    };
    Ok(match (old, new) {
        (Side::TooLarge, _) | (_, Side::TooLarge) => Comparison::TooLarge,
        (Side::Binary, _) | (_, Side::Binary) => Comparison::Binary,
        (Side::Other, _) | (_, Side::Other) => Comparison::Other,
        (old, new) => Comparison::Text {
            old: text(old),
            new: text(new),
        },
    })
}

impl Repository for LocalGit {
    fn changes(
        &self,
        root: PathBuf,
        source: ChangeSource,
    ) -> BoxFuture<'static, Result<Option<Changes>>> {
        Box::pin(async move { changes(&root, source).await })
    }

    fn compare(
        &self,
        root: PathBuf,
        source: ChangeSource,
        file: ChangedFile,
    ) -> BoxFuture<'static, Result<Comparison>> {
        Box::pin(async move { compare(&root, source, &file).await })
    }

    fn commit(
        &self,
        root: PathBuf,
        files: Vec<ChangedFile>,
        message: String,
    ) -> BoxFuture<'static, Result<String>> {
        Box::pin(async move { super::commit(&root, &files, &message).await })
    }

    fn outgoing(&self, root: PathBuf) -> BoxFuture<'static, Result<Publishing>> {
        Box::pin(async move { super::outgoing(&root).await })
    }

    fn push(&self, root: PathBuf, agreed: Outgoing) -> BoxFuture<'static, Result<()>> {
        Box::pin(async move { super::push(&root, &agreed).await })
    }

    fn branches(&self, root: PathBuf) -> BoxFuture<'static, Result<Option<Branches>>> {
        Box::pin(async move { super::branches(&root).await })
    }

    fn switch(&self, root: PathBuf, branch: Branch) -> BoxFuture<'static, Result<()>> {
        Box::pin(async move { super::switch(&root, &branch).await })
    }

    fn create_branch(&self, root: PathBuf, name: String) -> BoxFuture<'static, Result<()>> {
        Box::pin(async move { super::create(&root, &name).await })
    }
}

#[cfg(test)]
mod tests {
    use super::super::tests::{commit, git, ok, repository, write};
    use super::*;
    use std::fs;

    async fn list(root: &Path, source: ChangeSource) -> Changes {
        changes(root, source).await.unwrap().expect("a repository")
    }

    /// Path, name before, mark and lines.
    type Row<'a> = (&'a str, Option<&'a str>, GitMark, Option<(u32, u32)>);

    fn rows(changes: &Changes) -> Vec<Row<'_>> {
        let files = changes.files.iter();
        files
            .map(|f| (f.path.as_str(), f.from.as_deref(), f.mark, f.lines))
            .collect()
    }

    async fn sides(root: &Path, source: ChangeSource, path: &str) -> Comparison {
        let changes = list(root, source).await;
        let file = changes.files.iter().find(|file| file.path == path);
        compare(root, source, file.unwrap_or_else(|| panic!("no {path}")))
            .await
            .unwrap()
    }

    fn text(old: Option<&str>, new: Option<&str>) -> Comparison {
        Comparison::Text {
            old: old.map(Into::into),
            new: new.map(Into::into),
        }
    }

    #[tokio::test]
    async fn every_kind_of_uncommitted_change() {
        let dir = repository();
        let root = dir.path();
        write(root, "pod/zmieniony ż.rs", "one\ntwo\nthree\n");
        write(root, "pod/usunięty.txt", "gone\n");
        write(root, "pod/stara nazwa.txt", "a\nb\nc\nd\ne\nf\n");
        write(root, "pod/w indeksie.txt", "staged\n");
        write(root, "pod/obraz.bin", "a\0b");
        write(root, "pod/duży.txt", "small\n");
        write(root, "pod/końce.txt", "a\nb\n");
        write(root, "poza.txt", "outside\n");
        commit(root);
        let folder = root.join("pod");
        write(root, "pod/zmieniony ż.rs", "one\n2\nthree\nfour\n");
        fs::remove_file(folder.join("usunięty.txt")).unwrap();
        ok(
            root,
            &["mv", "pod/stara nazwa.txt", "pod/nowa 🦀 nazwa.txt"],
        );
        write(root, "pod/nowa 🦀 nazwa.txt", "a\nb\nc\nd\ne\nF\n");
        // Out of the index, and still on disk with another text.
        ok(root, &["rm", "--quiet", "--cached", "pod/w indeksie.txt"]);
        write(root, "pod/w indeksie.txt", "kept\n");
        write(root, "pod/obraz.bin", "a\0c");
        let large = "x".repeat(MAX_DOCUMENT_BYTES as usize + 1);
        write(root, "pod/duży.txt", &large);
        write(root, "pod/końce.txt", "a\r\nb\r\n");
        write(root, "pod/-nowy", "new\n");
        write(root, "pod/znikł", "");
        ok(root, &["add", "pod/znikł"]);
        fs::remove_file(folder.join("znikł")).unwrap();
        write(root, "poza.txt", "changed outside\n");

        let index = fs::read(root.join(".git/index")).unwrap();
        let source = ChangeSource::Uncommitted;
        let found = list(&folder, source).await;
        assert_eq!(found.branch.as_deref(), Some("main"));
        let found = rows(&found);
        for row in [
            ("-nowy", None, GitMark::Untracked, None),
            ("duży.txt", None, GitMark::Modified, Some((1, 1))),
            ("obraz.bin", None, GitMark::Modified, None),
            ("usunięty.txt", None, GitMark::Deleted, Some((0, 1))),
            ("zmieniony ż.rs", None, GitMark::Modified, Some((2, 1))),
            (
                "nowa 🦀 nazwa.txt",
                Some("stara nazwa.txt"),
                GitMark::Renamed,
                Some((1, 1)),
            ),
        ] {
            assert!(found.contains(&row), "{row:?} in {found:?}");
        }
        assert_eq!(found.len(), 8, "{found:?}");
        let twice = found.iter().find(|row| row.0 == "w indeksie.txt");
        assert_eq!(twice.unwrap().2, GitMark::Modified);

        let side = async |path| sides(&folder, source, path).await;
        assert_eq!(side("-nowy").await, text(None, Some("new\n")));
        assert_eq!(side("usunięty.txt").await, text(Some("gone\n"), None));
        assert_eq!(
            side("w indeksie.txt").await,
            text(Some("staged\n"), Some("kept\n"))
        );
        assert_eq!(
            side("nowa 🦀 nazwa.txt").await,
            text(Some("a\nb\nc\nd\ne\nf\n"), Some("a\nb\nc\nd\ne\nF\n"))
        );
        assert_eq!(side("obraz.bin").await, Comparison::Binary);
        assert_eq!(side("duży.txt").await, Comparison::TooLarge);
        assert_eq!(
            side("końce.txt").await,
            text(Some("a\nb\n"), Some("a\nb\n"))
        );
        // Looking changed nothing.
        assert_eq!(fs::read(root.join(".git/index")).unwrap(), index);
    }

    #[tokio::test]
    async fn before_the_first_commit_and_without_a_repository() {
        let dir = repository();
        write(dir.path(), "a", "new\n");
        ok(dir.path(), &["add", "a"]);
        let found = list(dir.path(), ChangeSource::Uncommitted).await;
        assert_eq!(rows(&found), [("a", None, GitMark::Added, None)]);
        assert_eq!(
            sides(dir.path(), ChangeSource::Uncommitted, "a").await,
            text(None, Some("new\n"))
        );
        let found = list(dir.path(), ChangeSource::Branch).await;
        assert_eq!((found.base, found.files.len()), (None, 0));

        let plain = tempfile::tempdir().unwrap();
        for source in [ChangeSource::Uncommitted, ChangeSource::Branch] {
            assert_eq!(changes(plain.path(), source).await.unwrap(), None);
            let missing = plain.path().join("missing");
            assert_eq!(changes(&missing, source).await.unwrap(), None);
        }
    }

    #[tokio::test]
    async fn a_branch_is_compared_with_where_it_began() {
        let dir = repository();
        let root = dir.path();
        write(root, "a", "base\n");
        write(root, "old", "1\n2\n3\n4\n5\n");
        commit(root);
        ok(root, &["switch", "--quiet", "-c", "praca"]);
        write(root, "a", "branch\n");
        write(root, "nowy ż", "new\n");
        ok(root, &["mv", "old", "new"]);
        commit(root);
        // The base goes on, and something is not committed.
        ok(root, &["switch", "--quiet", "main"]);
        write(root, "later", "main\n");
        commit(root);
        ok(root, &["switch", "--quiet", "praca"]);
        write(root, "a", "not committed\n");

        let source = ChangeSource::Branch;
        let found = list(root, source).await;
        assert_eq!(
            (found.branch.as_deref(), found.base.as_deref()),
            (Some("praca"), Some("main"))
        );
        assert_eq!(
            rows(&found),
            [
                ("a", None, GitMark::Modified, Some((1, 1))),
                ("new", Some("old"), GitMark::Renamed, Some((0, 0))),
                ("nowy ż", None, GitMark::Added, Some((1, 0))),
            ]
        );
        assert_eq!(
            sides(root, source, "a").await,
            text(Some("base\n"), Some("branch\n"))
        );

        // The main branch itself is compared with the one on the server.
        ok(root, &["switch", "--quiet", "--discard-changes", "main"]);
        assert_eq!(list(root, source).await.base, None);
        ok(root, &["update-ref", "refs/remotes/origin/main", "main~1"]);
        let found = list(root, source).await;
        assert_eq!(found.base.as_deref(), Some("origin/main"));
        assert_eq!(
            rows(&found),
            [("later", None, GitMark::Added, Some((1, 0)))]
        );
    }

    #[tokio::test]
    async fn a_conflict_is_first_and_shows_both_texts() {
        let dir = repository();
        let root = dir.path();
        write(root, "a", "a\n");
        write(root, "z", "base\n");
        commit(root);
        ok(root, &["switch", "--quiet", "-c", "other"]);
        write(root, "z", "theirs\n");
        commit(root);
        ok(root, &["switch", "--quiet", "main"]);
        write(root, "z", "ours\n");
        commit(root);
        assert!(!git(root, &["merge", "other"]).status.success());
        write(root, "a", "changed\n");
        let found = list(root, ChangeSource::Uncommitted).await;
        let marks: Vec<_> = rows(&found).iter().map(|row| (row.0, row.2)).collect();
        assert_eq!(
            marks,
            [("z", GitMark::Conflicted), ("a", GitMark::Modified)]
        );
        let Comparison::Text { old, new } = sides(root, ChangeSource::Uncommitted, "z").await
        else {
            panic!()
        };
        assert_eq!(old.as_deref(), Some("ours\n"));
        let new = new.unwrap();
        assert!(new.contains("<<<<<<<") && new.contains("theirs"), "{new}");
    }

    #[cfg(unix)]
    #[tokio::test]
    async fn links_and_repositories_inside_are_named_only() {
        let dir = repository();
        let root = dir.path();
        write(root, "a", "a\n");
        commit(root);
        std::os::unix::fs::symlink("/etc/hosts", root.join("link")).unwrap();
        assert_eq!(
            sides(root, ChangeSource::Uncommitted, "link").await,
            Comparison::Other
        );
    }
}
