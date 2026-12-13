//! Read-only view of the folder an agent works in, for the file panel
//! (PNL-05). `bc-platform` implements it; every path is relative to the
//! folder and nothing outside it can be listed or read.
use anyhow::Result;
use futures::future::BoxFuture;
use std::path::PathBuf;

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct FileEntry {
    pub name: String,
    pub directory: bool,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum FileView {
    Text(String),
    /// Not UTF-8 text.
    Binary,
    TooLarge,
}

/// How Git sees a path in the folder.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum GitMark {
    Modified,
    Added,
    Deleted,
    Renamed,
    Untracked,
    Conflicted,
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct GitView {
    pub branch: Option<String>,
    /// Changed paths, relative to the folder, separated by `/`.
    pub changes: Vec<(String, GitMark)>,
}

pub trait ProjectFiles: Send + Sync {
    /// One level of `dir` (relative, empty for the folder itself): folders
    /// first, then files, each by name. Git's own `.git` is left out.
    fn list(&self, root: PathBuf, dir: PathBuf) -> BoxFuture<'static, Result<Vec<FileEntry>>>;
    fn read(&self, root: PathBuf, path: PathBuf) -> BoxFuture<'static, Result<FileView>>;
    /// `None` outside a Git repository or without Git installed.
    fn git(&self, root: PathBuf) -> BoxFuture<'static, Result<Option<GitView>>>;
    /// The folder of a chat without a project; it may not exist yet.
    fn scratch(&self, thread: bc_core::ThreadId) -> Result<PathBuf>;
}
