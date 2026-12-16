//! The folder an agent works in, for the file panel (PNL-05) and its editor
//! (GIT-11). `bc-platform` implements it; every path is relative to the
//! folder and nothing outside it can be listed, read or written.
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
    Text(FileText),
    Image(Box<PreviewImage>),
    /// To be opened with [`ProjectFiles::open_pdf`].
    Pdf {
        bytes: u64,
        modified: Option<std::time::SystemTime>,
    },
    InvalidImage,
    ImageLimit,
    /// Not UTF-8 text.
    Binary,
    TooLarge,
    /// There is no such file.
    Missing,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PreviewImage {
    pub width: u32,
    pub height: u32,
    pub bytes: u64,
    pub modified: Option<std::time::SystemTime>,
    pub frames: Vec<PreviewFrame>,
    pub source: Option<FileText>,
}
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PreviewFrame {
    pub bgra: Vec<u8>,
    pub delay_ms: u32,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct FileText {
    /// Without the BOM. Lines end with `\n` unless the file mixes endings:
    /// such a file is left as it is.
    pub text: String,
    pub format: FileFormat,
    pub revision: FileRevision,
}

/// What [`FileText::text`] leaves out and saving puts back.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct FileFormat {
    pub bom: bool,
    pub line_break: LineBreak,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum LineBreak {
    /// Also a file with mixed endings: the text holds them itself.
    #[default]
    Lf,
    CrLf,
    Cr,
}

/// The contents of a file at one moment, as a hash of its bytes.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct FileRevision(pub [u8; 32]);

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum FileWrite {
    Saved(FileRevision),
    /// The file is not the expected one. Nothing was written.
    Conflict,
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

#[derive(Clone, Debug)]
pub enum FileAction {
    CreateFile(String),
    CreateFolder(String),
    Rename(String),
    Trash,
    Inspect,
}

pub trait ProjectFiles: Send + Sync {
    /// One level of `dir` (relative, empty for the folder itself): folders
    /// first, then files, each by name. Git's own `.git` is left out.
    fn list(&self, root: PathBuf, dir: PathBuf) -> BoxFuture<'static, Result<Vec<FileEntry>>>;
    fn change(
        &self,
        root: PathBuf,
        path: PathBuf,
        action: FileAction,
    ) -> BoxFuture<'static, Result<()>>;
    fn changed(
        &self,
        root: PathBuf,
        path: PathBuf,
        bytes: u64,
        modified: Option<std::time::SystemTime>,
    ) -> BoxFuture<'static, Result<bool>>;
    fn read(&self, root: PathBuf, path: PathBuf) -> BoxFuture<'static, Result<FileView>>;
    fn open_pdf(
        &self,
        root: PathBuf,
        path: PathBuf,
        password: Option<String>,
    ) -> BoxFuture<'static, Result<crate::pdf::PdfOpen>>;
    /// Replaces the file at once and as a whole, if it still is `expected`.
    /// `None` expects no file and creates one.
    fn write(
        &self,
        root: PathBuf,
        path: PathBuf,
        text: String,
        format: FileFormat,
        expected: Option<FileRevision>,
    ) -> BoxFuture<'static, Result<FileWrite>>;
    /// Every file of the project, relative and separated by `/`, without the
    /// ones Git ignores and without links.
    fn all(&self, root: PathBuf) -> BoxFuture<'static, Result<Vec<String>>>;
    /// `None` outside a Git repository or without Git installed.
    fn git(&self, root: PathBuf) -> BoxFuture<'static, Result<Option<GitView>>>;
    /// The folder of a chat without a project; it may not exist yet.
    fn scratch(&self, thread: bc_core::ThreadId) -> Result<PathBuf>;
}

/// One file of a change in many.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Replacement {
    pub path: PathBuf,
    /// The whole text the change is about, as [`FileText::text`] gives it.
    pub old: String,
    pub new: String,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct NotReplaced {
    pub path: PathBuf,
    /// `None` when the file does not hold the old text any more.
    pub error: Option<String>,
    /// Files that could not get their old text back.
    pub left: Vec<PathBuf>,
}

/// Changes every file or none. Nothing is written before all of them were
/// found to hold their old text, and each is checked again while it is
/// replaced. When one fails then, the ones before it get their old text back,
/// unless somebody has changed them in the meantime.
pub async fn replace_all(
    files: &dyn ProjectFiles,
    root: PathBuf,
    changes: Vec<Replacement>,
) -> Result<(), NotReplaced> {
    let not = |change: &Replacement, error| NotReplaced {
        path: change.path.clone(),
        error,
        left: Vec::new(),
    };
    let mut ready = Vec::new();
    for change in &changes {
        match files.read(root.clone(), change.path.clone()).await {
            Ok(FileView::Text(file)) if file.text == change.old => {
                ready.push((change, file.format, file.revision));
            }
            Ok(_) => return Err(not(change, None)),
            Err(error) => return Err(not(change, Some(format!("{error:#}")))),
        }
    }
    let write = |change: &Replacement, text: &str, format, revision| {
        files.write(
            root.clone(),
            change.path.clone(),
            text.to_owned(),
            format,
            Some(revision),
        )
    };
    let mut written = Vec::new();
    for (change, format, revision) in ready {
        let error = match write(change, &change.new, format, revision).await {
            Ok(FileWrite::Saved(revision)) => {
                written.push((change, format, revision));
                continue;
            }
            Ok(FileWrite::Conflict) => None,
            Err(error) => Some(format!("{error:#}")),
        };
        let mut failed = not(change, error);
        for (change, format, revision) in written.into_iter().rev() {
            let back = write(change, &change.old, format, revision).await;
            if !matches!(back, Ok(FileWrite::Saved(_))) {
                failed.left.push(change.path.clone());
            }
        }
        return Err(failed);
    }
    Ok(())
}
