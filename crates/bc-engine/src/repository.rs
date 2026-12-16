//! Git for the project in the panel (GIT-07). `bc-platform` implements it with
//! the installed Git. Reading never writes to the repository.
use crate::{EngineHandle, GitMark};
use anyhow::{Result, anyhow};
use bc_i18n::engine as t;
use futures::future::BoxFuture;
use std::{path::PathBuf, sync::Arc};

/// What is compared with what.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum ChangeSource {
    /// The last commit and the files on disk, whatever is in the index.
    #[default]
    Uncommitted,
    /// The commits of the branch that its base does not have.
    Branch,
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
}

impl EngineHandle {
    pub fn with_repository(mut self, repository: Arc<dyn Repository>) -> Self {
        self.repository = Some(repository);
        self
    }

    fn repository_ops(&self) -> Result<Arc<dyn Repository>> {
        self.repository.clone().ok_or_else(|| anyhow!(t::no_git()))
    }

    pub fn changes(
        &self,
        root: PathBuf,
        source: ChangeSource,
    ) -> BoxFuture<'static, Result<Option<Changes>>> {
        let git = self.repository_ops();
        self.on_runtime(Box::pin(async move { git?.changes(root, source).await }))
    }

    pub fn compare(
        &self,
        root: PathBuf,
        source: ChangeSource,
        file: ChangedFile,
    ) -> BoxFuture<'static, Result<Comparison>> {
        let git = self.repository_ops();
        self.on_runtime(Box::pin(
            async move { git?.compare(root, source, file).await },
        ))
    }
}
