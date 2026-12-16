//! Branches: the list, switching and creating (GIT-14). `git switch` carries
//! uncommitted changes along or refuses; it is never told to drop them.
use super::{changes::ask, failure, locate, publish::write, run};
use anyhow::{Context, Result, bail, ensure};
use bc_engine::{Branch, Branches};
use bc_i18n::platform as t;
use std::{collections::HashSet, path::Path};

/// A repository of many years may have thousands of old branches.
const MOST: usize = 2_000;

/// Local branches, and those on the server that have no local one, the last
/// used first. `None` outside a repository.
pub async fn branches(directory: &Path) -> Result<Option<Branches>> {
    let Ok(git) = which::which("git") else {
        return Ok(None);
    };
    if !directory.is_dir() || locate(&git, directory).await?.is_none() {
        return Ok(None);
    }
    let count = format!("--count={MOST}");
    let output = run(
        &git,
        directory,
        &[
            "for-each-ref",
            "--sort=-committerdate",
            &count,
            "--format=%(refname)%00%(symref)",
            "refs/heads",
            "refs/remotes",
        ],
    )
    .await?;
    ensure!(output.status.success(), failure(&output));
    let output = String::from_utf8_lossy(&output.stdout).into_owned();
    let mut list = Vec::new();
    let mut remote = Vec::new();
    for line in output.lines() {
        let (name, link) = line.split_once('\0').context(t::git_format())?;
        if let Some(name) = name.strip_prefix("refs/heads/") {
            list.push(Branch {
                name: name.to_owned(),
                remote: None,
            });
        } else if let Some((server, name)) = name
            .strip_prefix("refs/remotes/")
            .and_then(|name| name.split_once('/'))
            // `origin/HEAD` is another name of a branch.
            && link.is_empty()
        {
            remote.push(Branch {
                name: name.to_owned(),
                remote: Some(server.to_owned()),
            });
        }
    }
    let local: HashSet<String> = list.iter().map(|branch| branch.name.clone()).collect();
    remote.retain(|branch| !local.contains(&branch.name));
    list.extend(remote);
    let up = ask(&git, directory, &["rev-parse", "--show-cdup"]).await?;
    Ok(Some(Branches {
        current: super::changes::branch(&git, directory).await?,
        list,
        up: up.map_or(0, |up| up.matches("..").count()),
    }))
}

/// The files Git names in a refusal, between its first line and its advice.
fn named(text: &str) -> Vec<String> {
    text.lines()
        .filter_map(|line| line.strip_prefix('\t'))
        .map(|line| line.trim().to_owned())
        .collect()
}

async fn go(git: &Path, directory: &Path, args: &[&str], target: &str) -> Result<()> {
    let before = super::changes::branch(git, directory).await?;
    let args = [&["switch", "--quiet", "--no-force"], args].concat();
    let done = write(git, directory, &args, &[]).await?;
    // A `post-checkout` hook can fail after Git has switched.
    let now = super::changes::branch(git, directory).await?;
    if done.success || (now != before && now.as_deref() == Some(target)) {
        return Ok(());
    }
    let text = done.text;
    if text.contains("would be overwritten") {
        let files = named(&text);
        let mut shown = files.iter().take(8).cloned().collect::<Vec<_>>();
        if files.len() > shown.len() {
            shown.push("…".into());
        }
        bail!(t::git_switch_changes(target, shown.join("\n")));
    }
    if text.contains("cannot switch branch while") || text.contains("resolve your current index") {
        bail!(t::git_in_progress());
    }
    if text.contains("already used by worktree") || text.contains("already checked out at") {
        bail!(t::git_branch_elsewhere(target));
    }
    if text.contains("already exists") {
        bail!(t::git_branch_exists(target));
    }
    bail!(t::git_switch_refused(text));
}

/// Goes to a branch from the list. One that is only on the server gets a
/// local branch that follows it.
pub async fn switch(directory: &Path, branch: &Branch) -> Result<()> {
    let git = which::which("git").context(t::git_missing())?;
    match &branch.remote {
        None => {
            let args = ["--no-guess", branch.name.as_str()];
            go(&git, directory, &args, &branch.name).await
        }
        Some(remote) => {
            let from = format!("{remote}/{}", branch.name);
            let args = ["--create", &branch.name, "--track", &from];
            go(&git, directory, &args, &branch.name).await
        }
    }
}

/// Creates a branch here and goes to it.
pub async fn create(directory: &Path, name: &str) -> Result<()> {
    let git = which::which("git").context(t::git_missing())?;
    let reference = format!("refs/heads/{name}");
    let check = run(&git, directory, &["check-ref-format", &reference]).await?;
    ensure!(
        check.status.success() && !name.starts_with('-') && name != "HEAD",
        t::git_branch_name(name)
    );
    go(&git, directory, &["--no-track", "--create", name], name).await
}

#[cfg(test)]
mod tests {
    use super::super::tests::{commit, git, ok, repository, write as put};
    use super::*;
    use std::fs;

    fn local(name: &str) -> Branch {
        Branch {
            name: name.into(),
            remote: None,
        }
    }

    async fn current(root: &Path) -> Option<String> {
        branches(root).await.unwrap().unwrap().current
    }

    #[tokio::test]
    async fn changes_go_along_or_stop_the_switch() {
        let dir = repository();
        let root = dir.path();
        put(root, "shared", "main\n");
        put(root, "same", "same\n");
        commit(root);
        create(root, "praca/ż").await.unwrap();
        put(root, "shared", "work\n");
        put(root, "only here", "work\n");
        commit(root);
        assert_eq!(current(root).await.as_deref(), Some("praca/ż"));

        // What does not collide goes along, also what is in the index.
        put(root, "same", "not committed\n");
        ok(root, &["add", "same"]);
        switch(root, &local("main")).await.unwrap();
        assert_eq!(current(root).await.as_deref(), Some("main"));
        assert_eq!(
            fs::read_to_string(root.join("same")).unwrap(),
            "not committed\n"
        );
        assert!(!root.join("only here").exists());

        // What collides stops it, and nothing is lost.
        put(root, "shared", "not committed\n");
        put(root, "only here", "not in Git\n");
        let before = git(root, &["status", "--porcelain"]).stdout;
        let error = switch(root, &local("praca/ż"))
            .await
            .unwrap_err()
            .to_string();
        assert!(error.contains("shared"), "{error}");
        ok(root, &["checkout", "--quiet", "shared"]);
        let error = switch(root, &local("praca/ż"))
            .await
            .unwrap_err()
            .to_string();
        assert!(error.contains("only here"), "{error}");
        put(root, "shared", "not committed\n");
        assert_eq!(git(root, &["status", "--porcelain"]).stdout, before);
        assert_eq!(
            fs::read_to_string(root.join("only here")).unwrap(),
            "not in Git\n"
        );
        assert_eq!(current(root).await.as_deref(), Some("main"));

        // A new branch begins here, with all changes.
        create(root, "new").await.unwrap();
        assert_eq!(git(root, &["status", "--porcelain"]).stdout, before);
    }

    #[tokio::test]
    async fn names_that_cannot_be() {
        let dir = repository();
        let root = dir.path();
        // Before the first commit, too.
        create(root, "start").await.unwrap();
        put(root, "a", "a\n");
        commit(root);
        for name in ["", "a b", "-x", "a..b", "x.lock", "HEAD", "a:b"] {
            let error = create(root, name).await.unwrap_err();
            assert_eq!(error.to_string(), t::git_branch_name(name));
        }
        let error = create(root, "start").await.unwrap_err();
        assert_eq!(error.to_string(), t::git_branch_exists("start"));
        assert!(switch(root, &local("missing")).await.is_err());
        assert_eq!(current(root).await.as_deref(), Some("start"));
    }

    #[tokio::test]
    async fn branches_of_the_server_and_of_other_folders() {
        let server = repository();
        put(server.path(), "a", "a\n");
        commit(server.path());
        ok(server.path(), &["branch", "feature/x"]);
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path().join("clone");
        let url = server.path().to_str().unwrap();
        ok(dir.path(), &["clone", "--quiet", url, "clone"]);
        fs::create_dir_all(root.join("in/side")).unwrap();
        let found = branches(&root.join("in/side")).await.unwrap().unwrap();
        assert_eq!(found.up, 2);
        assert_eq!(found.current.as_deref(), Some("main"));
        let remote = Branch {
            name: "feature/x".into(),
            remote: Some("origin".into()),
        };
        assert_eq!(found.list, [local("main"), remote.clone()]);
        switch(&root, &remote).await.unwrap();
        let upstream = git(&root, &["rev-parse", "--abbrev-ref", "@{upstream}"]);
        assert_eq!(upstream.stdout, b"origin/feature/x\n");
        let found = branches(&root).await.unwrap().unwrap();
        assert_eq!(found.list.len(), 2);

        // A branch that another work tree uses.
        ok(&root, &["worktree", "add", "--quiet", "../other", "main"]);
        let error = switch(&root, &local("main")).await.unwrap_err();
        assert_eq!(error.to_string(), t::git_branch_elsewhere("main"));
    }

    #[tokio::test]
    async fn a_merge_is_finished_first() {
        let dir = repository();
        let root = dir.path();
        put(root, "a", "base\n");
        commit(root);
        ok(root, &["switch", "--quiet", "-c", "other"]);
        put(root, "a", "theirs\n");
        commit(root);
        ok(root, &["switch", "--quiet", "main"]);
        put(root, "a", "ours\n");
        commit(root);
        assert!(!git(root, &["merge", "other"]).status.success());
        let error = switch(root, &local("other")).await.unwrap_err();
        assert_eq!(error.to_string(), t::git_in_progress());
        assert!(
            branches(tempfile::tempdir().unwrap().path())
                .await
                .unwrap()
                .is_none()
        );
    }
}
