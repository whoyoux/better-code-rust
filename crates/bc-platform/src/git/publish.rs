//! Commits of chosen files and pushing them (GIT-12). Both run only when the
//! user clicked, and never with `--force`.
use super::{REDIRECTS, locate, run};
use crate::providers::hidden;
use anyhow::{Context, Result, bail, ensure};
use bc_engine::{ChangedFile, GitMark, Outgoing, Publishing};
use bc_i18n::platform as t;
use process_wrap::tokio::CommandWrap;
use std::{
    collections::BTreeSet,
    io::{Read as _, Seek as _, SeekFrom, Write as _},
    path::Path,
    process::Stdio,
    time::Duration,
};

/// Hooks may run all tests of a project, and a push may send a lot.
const LIMIT: Duration = Duration::from_secs(15 * 60);
/// Bytes shown of what Git and the hooks said: the end tells why.
const SAID: u64 = 4_000;

/// What Git and the hooks said, and whether it worked.
pub(super) struct Done {
    pub(super) success: bool,
    pub(super) text: String,
}

/// Runs a Git command that writes. Its own hooks, signing and credential
/// helpers work as in a terminal, except that nobody can be asked there.
pub(super) async fn write(
    git: &Path,
    directory: &Path,
    args: &[&str],
    paths: &[&str],
) -> Result<Done> {
    // Files, not pipes: a helper that stays in the background would keep a
    // pipe open long after Git ended.
    let mut list = tempfile::tempfile()?;
    for path in paths {
        list.write_all(path.as_bytes())?;
        list.write_all(b"\0")?;
    }
    list.seek(SeekFrom::Start(0))?;
    let mut said = tempfile::tempfile()?;
    let (out, errors) = (said.try_clone()?, said.try_clone()?);
    let mut command = CommandWrap::with_new(git, |cmd| {
        cmd.args(["--literal-pathspecs", "-c", "core.quotePath=false"])
            .args(args)
            .current_dir(directory)
            // English messages, with the encoding of the user's system.
            .env_remove("LC_ALL")
            .env("LC_MESSAGES", "C")
            .env("LANGUAGE", "C")
            .env("GIT_TERMINAL_PROMPT", "0")
            .env("GIT_EDITOR", "true")
            .stdin(Stdio::from(list))
            .stdout(Stdio::from(out))
            .stderr(Stdio::from(errors));
        if let Some(path) = crate::node::wide_path() {
            cmd.env("PATH", path);
        }
        for name in REDIRECTS {
            cmd.env_remove(name);
        }
    });
    hidden(&mut command);
    let mut child = command.spawn().context(t::git_not_started())?;
    let Ok(status) = tokio::time::timeout(LIMIT, child.wait()).await else {
        // Git removes its locks when it is asked to end.
        #[cfg(unix)]
        {
            let _ = child.signal(15);
            let _ = tokio::time::timeout(Duration::from_secs(5), child.wait()).await;
        }
        bail!(t::git_timeout());
    };
    let status = status.context(t::git_output())?;
    let length = said.seek(SeekFrom::End(0))?;
    said.seek(SeekFrom::Start(length.saturating_sub(SAID)))?;
    let mut text = Vec::new();
    said.read_to_end(&mut text)?;
    Ok(Done {
        success: status.success(),
        text: without_secrets(String::from_utf8_lossy(&text).trim()),
    })
}

/// An address may carry a password: `https://name:password@host`.
fn without_secrets(text: &str) -> String {
    let mut parts = text.split("://");
    let mut clean = parts.next().unwrap_or_default().to_owned();
    for part in parts {
        clean.push_str("://");
        let end = part
            .find(|c: char| c.is_whitespace() || matches!(c, '/' | '\'' | '"'))
            .unwrap_or(part.len());
        clean.push_str(match part[..end].rfind('@') {
            Some(at) => &part[at + 1..],
            None => part,
        });
    }
    clean
}

/// One line of output, `None` when Git says no or nothing.
async fn ask(git: &Path, directory: &Path, args: &[&str]) -> Result<Option<String>> {
    super::changes::ask(git, directory, args).await
}

/// A merge or another operation that Git finishes as a whole.
pub(super) async fn in_progress(git: &Path, directory: &Path) -> Result<bool> {
    for name in [
        "MERGE_HEAD",
        "CHERRY_PICK_HEAD",
        "REVERT_HEAD",
        "rebase-merge",
        "rebase-apply",
    ] {
        let path = ask(git, directory, &["rev-parse", "--git-path", name]).await?;
        if path.is_some_and(|path| directory.join(path).exists()) {
            return Ok(true);
        }
    }
    Ok(false)
}

/// Commits `files` as they are on disk and returns the short name of the
/// commit. Whatever else is in the index stays there and out of the commit
/// (`git commit --only`).
pub async fn commit(directory: &Path, files: &[ChangedFile], message: &str) -> Result<String> {
    let git = which::which("git").context(t::git_missing())?;
    let message = message.trim();
    ensure!(!message.is_empty() && !files.is_empty(), t::git_nothing());
    ensure!(
        locate(&git, directory).await?.is_some(),
        t::git_no_repository()
    );
    ensure!(!in_progress(&git, directory).await?, t::git_in_progress());
    // The list on screen may be a moment old.
    let status = super::status(directory).await?.unwrap_or_default();
    ensure!(
        !status.entries.iter().any(|entry| entry.conflicted),
        t::git_in_progress()
    );
    let mut paths = BTreeSet::new();
    for file in files {
        paths.insert(file.path.as_str());
        if file.mark == GitMark::Renamed
            && let Some(from) = &file.from
            // A copy leaves its source alone.
            && !directory.join(from).exists()
        {
            paths.insert(from);
        }
    }
    let paths: Vec<&str> = paths.into_iter().collect();
    // `--only` takes paths that Git knows. New ones are announced first, and
    // taken back if the commit fails.
    let new: Vec<String> = super::changes::uncommitted(&status.entries)
        .into_iter()
        .filter(|file| file.mark == GitMark::Untracked)
        .filter(|file| paths.binary_search(&file.path.as_str()).is_ok())
        .map(|file| file.path)
        .collect();
    let new: Vec<&str> = new.iter().map(String::as_str).collect();
    const LIST: [&str; 2] = ["--pathspec-from-file=-", "--pathspec-file-nul"];
    if !new.is_empty() {
        let args = [&["add", "--intent-to-add"], &LIST[..]].concat();
        let done = write(&git, directory, &args, &new).await?;
        ensure!(done.success, t::git_failed(done.text));
    }
    let message = format!("--message={message}");
    let mut args = vec!["-c", "user.useConfigOnly=true", "commit", "--quiet"];
    args.extend(["--only", message.as_str()]);
    args.extend(LIST);
    let done = write(&git, directory, &args, &paths).await;
    if matches!(&done, Ok(done) if done.success) {
        let name = ask(&git, directory, &["rev-parse", "--short", "HEAD"]).await?;
        return name.context(t::git_format());
    }
    if !new.is_empty() {
        let mut args = vec!["rm", "--cached", "--quiet", "--force", "--ignore-unmatch"];
        args.extend(LIST);
        if !matches!(write(&git, directory, &args, &new).await, Ok(done) if done.success) {
            tracing::warn!(event = "git.intent_to_add_left");
        }
    }
    let text = done?.text;
    let says = |part: &str| text.contains(part);
    if says("tell me who you are") || says("auto-detection is disabled") || says("empty ident") {
        bail!(t::git_no_author());
    }
    if says("nothing to commit") || says("nothing added to commit") || says("no changes added") {
        bail!(t::git_nothing());
    }
    bail!(t::git_commit_refused(text));
}

/// Where `branch` goes: what the user set up, or `origin`, or the only one.
async fn remote(git: &Path, directory: &Path, branch: &str) -> Result<Option<String>> {
    let known = run(git, directory, &["remote"]).await?;
    let known = String::from_utf8_lossy(&known.stdout).into_owned();
    let known: Vec<&str> = known.lines().collect();
    for key in [
        format!("branch.{branch}.pushRemote"),
        "remote.pushDefault".to_owned(),
        format!("branch.{branch}.remote"),
    ] {
        let set = ask(git, directory, &["config", "--get", &key]).await?;
        if let Some(set) = set.filter(|set| known.contains(&set.as_str())) {
            return Ok(Some(set));
        }
    }
    Ok(match known[..] {
        [only] => Some(only.to_owned()),
        _ => known.contains(&"origin").then(|| "origin".to_owned()),
    })
}

/// What a push would send, as far as this computer knows: nothing is asked
/// from the server.
pub async fn outgoing(directory: &Path) -> Result<Publishing> {
    let git = which::which("git").context(t::git_missing())?;
    let Some(branch) = super::changes::branch(&git, directory).await? else {
        return Ok(Publishing::Nothing);
    };
    let head = ["rev-parse", "--verify", "--quiet", "HEAD"];
    let Some(commit) = ask(&git, directory, &head).await? else {
        return Ok(Publishing::Nothing);
    };
    let Some(remote) = remote(&git, directory, &branch).await? else {
        return Ok(Publishing::NoRemote);
    };
    let there = format!("refs/remotes/{remote}/{branch}");
    let check = ["rev-parse", "--verify", "--quiet", &there];
    let new = ask(&git, directory, &check).await?.is_none();
    let elsewhere = format!("--remotes={remote}");
    let without = match new {
        // Commits that came from another branch are already there.
        true => ["--not", &elsewhere],
        false => ["--not", &there],
    };
    let count = async |args: &[&str]| -> Result<usize> {
        let args = [&["rev-list", "--count"], args].concat();
        let count = ask(&git, directory, &args).await?;
        Ok(count.context(t::git_format())?.parse()?)
    };
    let ahead = count(&[&["HEAD"], &without[..]].concat()).await?;
    let behind = match new {
        true => 0,
        false => count(&[&there, "--not", "HEAD"]).await?,
    };
    let mut log = vec!["log", "--format=%s", "--max-count=5", "HEAD"];
    log.extend(without);
    let subjects = run(&git, directory, &log).await?;
    Ok(Publishing::Ready(Outgoing {
        branch,
        remote,
        commit,
        new,
        ahead,
        behind,
        subjects: String::from_utf8_lossy(&subjects.stdout)
            .lines()
            .map(String::from)
            .collect(),
    }))
}

/// Sends the branch to the branch of the same name, if it is still the one
/// the user agreed to.
pub async fn push(directory: &Path, agreed: &Outgoing) -> Result<()> {
    let git = which::which("git").context(t::git_missing())?;
    let Publishing::Ready(now) = outgoing(directory).await? else {
        bail!(t::git_push_changed());
    };
    ensure!(
        (&now.branch, &now.remote, &now.commit) == (&agreed.branch, &agreed.remote, &agreed.commit),
        t::git_push_changed()
    );
    let branch = &agreed.branch;
    let name = format!("refs/heads/{branch}:refs/heads/{branch}");
    let followed = format!("branch.{branch}.merge");
    let follows = ask(&git, directory, &["config", "--get", &followed]).await?;
    let mut args = vec!["push", "--no-force"];
    if follows.is_none() {
        args.push("--set-upstream");
    }
    args.extend(["--", &agreed.remote, &name]);
    let done = write(&git, directory, &args, &[]).await?;
    if done.success {
        return Ok(());
    }
    if ["(fetch first)", "(non-fast-forward)", "(stale info)"]
        .iter()
        .any(|reason| done.text.contains(reason))
    {
        bail!(t::git_push_behind(&agreed.remote, branch));
    }
    bail!(t::git_push_refused(done.text))
}

#[cfg(test)]
mod tests {
    use super::super::tests::{commit as commit_all, git, ok, repository, write as put};
    use super::*;
    use std::fs;
    use std::path::PathBuf;

    /// A repository in which the name of the author is known.
    fn named() -> tempfile::TempDir {
        let dir = repository();
        for (key, value) in [
            ("user.name", "Test"),
            ("user.email", "test@example.invalid"),
            ("commit.gpgSign", "false"),
            ("core.autocrlf", "false"),
            ("core.hooksPath", ".git/hooks"),
        ] {
            ok(dir.path(), &["config", key, value]);
        }
        dir
    }

    fn says(root: &Path, args: &[&str]) -> String {
        let output = git(root, args);
        assert!(output.status.success(), "{args:?}");
        String::from_utf8(output.stdout).unwrap()
    }

    /// The entries of the index, without times.
    fn index(root: &Path) -> String {
        says(root, &["ls-files", "--stage", "-z"])
    }

    async fn pick(root: &Path, paths: &[&str]) -> Vec<ChangedFile> {
        let found = super::super::changes(root, bc_engine::ChangeSource::Uncommitted);
        let files = found.await.unwrap().unwrap().files;
        let picked: Vec<_> = files
            .into_iter()
            .filter(|file| paths.contains(&file.path.as_str()))
            .collect();
        assert_eq!(picked.len(), paths.len());
        picked
    }

    fn hook(root: &Path, name: &str, script: &str) {
        let path: PathBuf = root.join(".git/hooks").join(name);
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        fs::write(&path, format!("#!/bin/sh\n{script}\n")).unwrap();
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt as _;
            fs::set_permissions(&path, fs::Permissions::from_mode(0o755)).unwrap();
        }
    }

    #[tokio::test]
    async fn only_the_chosen_files_are_committed() {
        let dir = named();
        let root = dir.path();
        for name in [
            "edited", "gone", "old name", "staged", "half", "[e]dited", "out",
        ] {
            put(root, name, &format!("{name}\n1\n2\n3\n4\n"));
        }
        commit_all(root);
        put(root, "edited", "new text\n");
        fs::remove_file(root.join("gone")).unwrap();
        ok(root, &["mv", "old name", "nowa ż"]);
        put(root, "staged", "in the index\n");
        put(root, "half", "in the index\n");
        ok(root, &["add", "staged", "half"]);
        put(root, "half", "on the disk\n");
        put(root, "[e]dited", "a name that is a pattern\n");
        put(root, "-new", "new\n");
        put(root, "not chosen", "new\n");
        ok(root, &["rm", "--quiet", "--cached", "out"]);
        put(root, "out", "kept\n");
        let staged = says(root, &["ls-files", "--stage", "staged", "half"]);

        let chosen = ["edited", "gone", "nowa ż", "[e]dited", "-new", "out"];
        let files = pick(root, &chosen).await;
        let name = commit(root, &files, "  Tytuł ż 🦀\n\n# not a comment\n")
            .await
            .unwrap();
        assert!(says(root, &["rev-parse", "HEAD"]).starts_with(&name));
        assert_eq!(
            says(root, &["log", "-1", "--format=%B"]).trim(),
            "Tytuł ż 🦀\n\n# not a comment"
        );
        let names = [
            "-c",
            "core.quotePath=false",
            "show",
            "--format=",
            "--name-status",
        ];
        let names = says(root, &[&names[..], &["--no-renames"]].concat());
        assert_eq!(
            names.lines().collect::<Vec<_>>(),
            [
                "A\t-new",
                "M\t[e]dited",
                "M\tedited",
                "D\tgone",
                "A\tnowa ż",
                "D\told name",
                "M\tout"
            ]
        );
        assert_eq!(says(root, &["show", "HEAD:out"]), "kept\n");
        // What the user put in the index is there and nowhere else.
        assert_eq!(
            says(root, &["ls-files", "--stage", "staged", "half"]),
            staged
        );
        assert_eq!(
            says(root, &["status", "--porcelain"])
                .lines()
                .collect::<Vec<_>>(),
            ["MM half", "M  staged", "?? \"not chosen\""]
        );
    }

    #[tokio::test]
    async fn the_first_commit_from_a_folder_inside() {
        let dir = named();
        let root = dir.path();
        put(root, "part/a", "a\n");
        put(root, "outside", "b\n");
        ok(root, &["add", "outside"]);
        let part = root.join("part");
        commit(&part, &pick(&part, &["a"]).await, "First")
            .await
            .unwrap();
        assert_eq!(
            says(root, &["show", "--format=", "--name-only"]),
            "part/a\n"
        );
        assert_eq!(says(root, &["status", "--porcelain"]), "A  outside\n");
    }

    #[tokio::test]
    async fn a_hook_refuses_and_nothing_changes() {
        for unborn in [false, true] {
            let dir = named();
            let root = dir.path();
            if !unborn {
                put(root, "a", "a\n");
                commit_all(root);
            }
            put(root, "a", "changed\n");
            put(root, "new", "new\n");
            put(root, "staged", "staged\n");
            ok(root, &["add", "staged"]);
            let before = index(root);
            let history = git(root, &["rev-parse", "HEAD"]).stdout;
            hook(root, "pre-commit", "echo 'the tests fail: ż' >&2; exit 1");
            let files = pick(root, &["a", "new"]).await;
            let error = commit(root, &files, "No").await.unwrap_err();
            assert!(error.to_string().contains("the tests fail: ż"), "{error}");
            assert_eq!(index(root), before);
            assert_eq!(git(root, &["rev-parse", "HEAD"]).stdout, history);
            assert_eq!(fs::read_to_string(root.join("new")).unwrap(), "new\n");

            // The hook sees the chosen files and no others.
            hook(root, "pre-commit", "git diff --cached --name-only > seen");
            commit(root, &files, "Yes").await.unwrap();
            assert_eq!(fs::read_to_string(root.join("seen")).unwrap(), "a\nnew\n");
        }
    }

    #[tokio::test]
    async fn no_author_no_message_and_a_merge() {
        let dir = named();
        let root = dir.path();
        put(root, "a", "base\n");
        commit_all(root);
        put(root, "a", "changed\n");
        let files = pick(root, &["a"]).await;
        assert!(commit(root, &files, " \n").await.is_err());
        // Empty names win over those of the user who runs the test.
        ok(root, &["config", "user.name", ""]);
        ok(root, &["config", "user.email", ""]);
        let error = commit(root, &files, "Text").await.unwrap_err();
        assert_eq!(error.to_string(), t::git_no_author());
        ok(root, &["config", "user.name", "Test"]);
        ok(root, &["config", "user.email", "test@example.invalid"]);
        ok(root, &["checkout", "--quiet", "a"]);
        assert_eq!(
            commit(root, &files, "Text").await.unwrap_err().to_string(),
            t::git_nothing()
        );

        ok(root, &["switch", "--quiet", "-c", "other"]);
        put(root, "b", "theirs\n");
        commit_all(root);
        ok(root, &["switch", "--quiet", "main"]);
        put(root, "c", "ours\n");
        commit_all(root);
        ok(root, &["merge", "--no-commit", "--quiet", "other"]);
        put(root, "a", "changed\n");
        let error = commit(root, &files, "Text").await.unwrap_err();
        assert_eq!(error.to_string(), t::git_in_progress());
    }

    /// `named` with one commit, and a bare repository as its `origin`.
    fn with_remote() -> (tempfile::TempDir, tempfile::TempDir) {
        let (dir, server) = (named(), tempfile::tempdir().unwrap());
        ok(server.path(), &["init", "--quiet", "--bare", "-b", "main"]);
        put(dir.path(), "a", "a\n");
        commit_all(dir.path());
        let url = server.path().to_str().unwrap();
        ok(dir.path(), &["remote", "add", "origin", url]);
        (dir, server)
    }

    async fn ready(root: &Path) -> Outgoing {
        match outgoing(root).await.unwrap() {
            Publishing::Ready(outgoing) => outgoing,
            other => panic!("{other:?}"),
        }
    }

    #[tokio::test]
    async fn a_branch_is_pushed_under_its_own_name() {
        let (dir, server) = with_remote();
        let (root, server) = (dir.path(), server.path());
        let first = ready(root).await;
        assert_eq!((first.new, first.ahead, first.behind), (true, 1, 0));
        assert_eq!(
            (first.remote.as_str(), first.branch.as_str()),
            ("origin", "main")
        );
        push(root, &first).await.unwrap();
        let sent = ready(root).await;
        assert_eq!((sent.new, sent.ahead), (false, 0));
        assert_eq!(
            says(root, &["rev-parse", "@{upstream}"]).trim(),
            sent.commit
        );

        // It follows `origin/main`, and still does not go there.
        ok(
            root,
            &["switch", "--quiet", "-c", "praca", "--track", "origin/main"],
        );
        put(root, "a", "b\n");
        commit(root, &pick(root, &["a"]).await, "Second")
            .await
            .unwrap();
        let second = ready(root).await;
        assert_eq!((second.new, second.ahead), (true, 1));
        assert_eq!(second.subjects, ["Second"]);
        push(root, &second).await.unwrap();
        assert_eq!(says(server, &["rev-parse", "praca"]).trim(), second.commit);
        assert_eq!(says(server, &["rev-parse", "main"]).trim(), first.commit);

        // Something new since the user agreed.
        put(root, "a", "c\n");
        let agreed = ready(root).await;
        commit(root, &pick(root, &["a"]).await, "Third")
            .await
            .unwrap();
        let error = push(root, &agreed).await.unwrap_err();
        assert_eq!(error.to_string(), t::git_push_changed());
        assert_eq!(says(server, &["rev-parse", "praca"]).trim(), second.commit);
    }

    #[tokio::test]
    async fn a_refused_push_overwrites_nothing() {
        let (dir, server) = with_remote();
        let (root, server) = (dir.path(), server.path());
        push(root, &ready(root).await).await.unwrap();
        // Someone else pushes.
        let other = tempfile::tempdir().unwrap();
        ok(
            other.path(),
            &["clone", "--quiet", server.to_str().unwrap(), "."],
        );
        put(other.path(), "b", "theirs\n");
        commit_all(other.path());
        ok(other.path(), &["push", "--quiet"]);
        let theirs = says(server, &["rev-parse", "main"]);

        put(root, "a", "ours\n");
        commit(root, &pick(root, &["a"]).await, "Ours")
            .await
            .unwrap();
        // Even when the settings of the repository ask for force.
        ok(
            root,
            &["config", "remote.origin.push", "+refs/heads/*:refs/heads/*"],
        );
        let error = push(root, &ready(root).await).await.unwrap_err();
        assert_eq!(error.to_string(), t::git_push_behind("origin", "main"));
        assert_eq!(says(server, &["rev-parse", "main"]), theirs);

        ok(root, &["fetch", "--quiet"]);
        let found = ready(root).await;
        assert_eq!((found.ahead, found.behind), (1, 1));

        hook(root, "pre-push", "echo 'not on Friday' >&2; exit 1");
        let error = push(root, &found).await.unwrap_err();
        assert!(error.to_string().contains("not on Friday"), "{error}");
    }

    #[tokio::test]
    async fn nothing_to_push_to() {
        let dir = named();
        assert_eq!(outgoing(dir.path()).await.unwrap(), Publishing::Nothing);
        put(dir.path(), "a", "a\n");
        commit_all(dir.path());
        assert_eq!(outgoing(dir.path()).await.unwrap(), Publishing::NoRemote);
        ok(dir.path(), &["switch", "--quiet", "--detach"]);
        assert_eq!(outgoing(dir.path()).await.unwrap(), Publishing::Nothing);
    }

    #[test]
    fn passwords_in_addresses_are_left_out() {
        assert_eq!(
            without_secrets("at 'https://me:p@ss@host/x' and ssh://git@h:22/y, https://h/@z"),
            "at 'https://host/x' and ssh://h:22/y, https://h/@z"
        );
    }
}
