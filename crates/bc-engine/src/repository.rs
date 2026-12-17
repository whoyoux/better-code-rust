//! Git for the project in the panel (GIT-07). `bc-platform` implements it with
//! the installed Git. Reading never writes to the repository.
use crate::{EngineHandle, GitMark};
use anyhow::{Result, anyhow};
use bc_i18n::engine as t;
use futures::future::BoxFuture;
use std::{
    path::{Path, PathBuf},
    sync::Arc,
};

/// What is compared with what.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum ChangeSource {
    /// The last commit and the files on disk, whatever is in the index.
    #[default]
    Uncommitted,
    /// The commits of the branch that its base does not have.
    Branch,
    /// From the beginning to the end of a turn (see [`crate::checkpoints`]).
    Turn(bc_core::RunId),
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Changes {
    /// `None` when HEAD is detached.
    pub branch: Option<String>,
    /// What the branch is compared with, when there is something.
    pub base: Option<String>,
    /// Conflicts first, then by path.
    pub files: Vec<ChangedFile>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ChangedFile {
    /// Relative to the folder, separated by `/`.
    pub path: String,
    /// The name before, when the file was renamed or copied.
    pub from: Option<String>,
    pub mark: GitMark,
    /// Added and removed lines, when Git counted them.
    pub lines: Option<(u32, u32)>,
}

/// The two sides of a changed file.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Comparison {
    /// `None` where there is no file. Lines end with `\n`.
    Text {
        old: Option<String>,
        new: Option<String>,
    },
    Binary,
    TooLarge,
    /// A link, or another repository inside this one.
    Other,
}

/// What a push would send.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Outgoing {
    pub branch: String,
    pub remote: String,
    /// The last commit of the branch. A push of another one is refused.
    pub commit: String,
    /// The branch is not on the server yet.
    pub new: bool,
    pub ahead: usize,
    /// Commits only the server has, as of the last time it was asked.
    pub behind: usize,
    /// The first lines of the newest commits, at most five.
    pub subjects: Vec<String>,
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub enum Publishing {
    /// No commit, or no branch.
    #[default]
    Nothing,
    /// There is nowhere to push to.
    NoRemote,
    Ready(Outgoing),
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Branch {
    pub name: String,
    /// The server whose branch it is, when there is no local one.
    pub remote: Option<String>,
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Branches {
    /// `None` when HEAD is detached.
    pub current: Option<String>,
    /// Local ones first, the last used first.
    pub list: Vec<Branch>,
    /// How many folders up the repository begins.
    pub up: usize,
}

pub trait Repository: Send + Sync {
    /// `None` outside a repository, or without Git.
    fn changes(
        &self,
        root: PathBuf,
        source: ChangeSource,
    ) -> BoxFuture<'static, Result<Option<Changes>>>;
    fn compare(
        &self,
        root: PathBuf,
        source: ChangeSource,
        file: ChangedFile,
    ) -> BoxFuture<'static, Result<Comparison>>;
    /// Commits only these files, as they are on disk, and returns the short
    /// name of the commit. The rest of the index stays as it is.
    fn commit(
        &self,
        root: PathBuf,
        files: Vec<ChangedFile>,
        message: String,
    ) -> BoxFuture<'static, Result<String>>;
    fn outgoing(&self, root: PathBuf) -> BoxFuture<'static, Result<Publishing>>;
    /// Sends what the user agreed to. Never forces.
    fn push(&self, root: PathBuf, agreed: Outgoing) -> BoxFuture<'static, Result<()>>;
    fn branches(&self, root: PathBuf) -> BoxFuture<'static, Result<Option<Branches>>>;
    /// Uncommitted changes go along, or Git refuses and nothing changes.
    fn switch(&self, root: PathBuf, branch: Branch) -> BoxFuture<'static, Result<()>>;
    fn create_branch(&self, root: PathBuf, name: String) -> BoxFuture<'static, Result<()>>;
}

impl EngineHandle {
    pub fn with_repository(mut self, repository: Arc<dyn Repository>) -> Self {
        self.repository = Some(repository);
        self
    }

    fn repository_ops(&self, root: &Path) -> Result<Arc<dyn Repository>> {
        self.trusted.check(root)?;
        self.repository.clone().ok_or_else(|| anyhow!(t::no_git()))
    }

    pub fn changes(
        &self,
        root: PathBuf,
        source: ChangeSource,
    ) -> BoxFuture<'static, Result<Option<Changes>>> {
        let git = self.repository_ops(&root);
        self.on_runtime(Box::pin(async move { git?.changes(root, source).await }))
    }

    pub fn compare(
        &self,
        root: PathBuf,
        source: ChangeSource,
        file: ChangedFile,
    ) -> BoxFuture<'static, Result<Comparison>> {
        let git = self.repository_ops(&root);
        self.on_runtime(Box::pin(
            async move { git?.compare(root, source, file).await },
        ))
    }

    /// Runs to the end even if the result is not awaited any more.
    pub fn commit_files(
        &self,
        root: PathBuf,
        files: Vec<ChangedFile>,
        message: String,
    ) -> BoxFuture<'static, Result<String>> {
        let git = self.repository_ops(&root);
        self.on_runtime(Box::pin(
            async move { git?.commit(root, files, message).await },
        ))
    }

    pub fn outgoing(&self, root: PathBuf) -> BoxFuture<'static, Result<Publishing>> {
        let git = self.repository_ops(&root);
        self.on_runtime(Box::pin(async move { git?.outgoing(root).await }))
    }

    /// Runs to the end even if the result is not awaited any more.
    pub fn push(&self, root: PathBuf, agreed: Outgoing) -> BoxFuture<'static, Result<()>> {
        let git = self.repository_ops(&root);
        self.on_runtime(Box::pin(async move { git?.push(root, agreed).await }))
    }

    pub fn branches(&self, root: PathBuf) -> BoxFuture<'static, Result<Option<Branches>>> {
        let git = self.repository_ops(&root);
        self.on_runtime(Box::pin(async move { git?.branches(root).await }))
    }

    /// Runs to the end even if the result is not awaited any more.
    pub fn switch_branch(&self, root: PathBuf, branch: Branch) -> BoxFuture<'static, Result<()>> {
        let git = self.repository_ops(&root);
        self.on_runtime(Box::pin(async move { git?.switch(root, branch).await }))
    }

    /// Runs to the end even if the result is not awaited any more.
    pub fn create_branch(&self, root: PathBuf, name: String) -> BoxFuture<'static, Result<()>> {
        let git = self.repository_ops(&root);
        self.on_runtime(Box::pin(
            async move { git?.create_branch(root, name).await },
        ))
    }
}
