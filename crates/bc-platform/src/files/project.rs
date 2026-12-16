//! The file panel's port, on top of [`DocumentService`] and [`crate::git`].
use super::{DocumentService, DocumentWrite, EntryKind, LineEndings};
use anyhow::{Context, Result};
use bc_engine::{
    FileEntry, FileFormat, FileRevision, FileText, FileView, FileWrite, GitMark, GitView,
    LineBreak, ProjectFiles,
};
use bc_i18n::platform as t;
use futures::future::BoxFuture;
use std::path::{Path, PathBuf};

pub struct LocalFiles;

/// Filesystem work runs on a blocking thread, never on the UI or async ones.
async fn blocking<T: Send + 'static>(
    work: impl FnOnce() -> Result<T> + Send + 'static,
) -> Result<T> {
    tokio::task::spawn_blocking(work)
        .await
        .context(t::files_interrupted())?
}

pub(crate) fn list(root: &Path, dir: &Path) -> Result<Vec<FileEntry>> {
    // A chat's own folder appears with its first session.
    if dir.as_os_str().is_empty() && !root.exists() {
        return Ok(Vec::new());
    }
    let service =
        DocumentService::open(root).with_context(|| t::folder_not_opened(root.display()))?;
    let mut entries: Vec<FileEntry> = service
        .list_children(dir)
        .with_context(|| t::folder_not_read(dir.display()))?
        .into_iter()
        .filter(|child| child.name != ".git")
        .filter_map(|child| {
            let directory = match child.kind {
                EntryKind::Directory => true,
                EntryKind::File | EntryKind::Symlink => false,
                EntryKind::Other => return None,
            };
            Some(FileEntry {
                name: child.name.into_string().ok()?,
                directory,
            })
        })
        .collect();
    entries.sort_by_cached_key(|e| (!e.directory, e.name.to_lowercase(), e.name.clone()));
    Ok(entries)
}

pub(crate) fn read(root: &Path, path: &Path) -> Result<FileView> {
    let service =
        DocumentService::open(root).with_context(|| t::folder_not_opened(root.display()))?;
    match service.preview(path) {
        Ok(view) => Ok(view),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(FileView::Missing),
        Err(e) => Err(e).with_context(|| t::file_not_read(path.display())),
    }
}

pub(super) fn text(document: super::TextDocument) -> FileText {
    let (text, line_break) = match document.line_endings {
        LineEndings::CrLf => (document.text.replace("\r\n", "\n"), LineBreak::CrLf),
        LineEndings::Cr => (document.text.replace('\r', "\n"), LineBreak::Cr),
        LineEndings::None | LineEndings::Lf | LineEndings::Mixed => (document.text, LineBreak::Lf),
    };
    FileText {
        text,
        format: FileFormat {
            bom: document.utf8_bom,
            line_break,
        },
        revision: FileRevision(document.revision.hash()),
    }
}

pub(crate) fn write(
    root: &Path,
    path: &Path,
    mut text: String,
    format: FileFormat,
    expected: Option<FileRevision>,
) -> Result<FileWrite> {
    match format.line_break {
        LineBreak::Lf => {}
        LineBreak::CrLf => text = text.replace("\r\n", "\n").replace('\n', "\r\n"),
        LineBreak::Cr => text = text.replace('\n', "\r"),
    }
    if format.bom {
        text.insert(0, '\u{feff}');
    }
    let service =
        DocumentService::open(root).with_context(|| t::folder_not_opened(root.display()))?;
    let written = service
        .write_document(path, text.as_bytes(), expected.as_ref().map(|r| &r.0))
        .with_context(|| t::file_not_saved(path.display()))?;
    Ok(match written {
        DocumentWrite::Saved(hash) => FileWrite::Saved(FileRevision(hash)),
        DocumentWrite::Conflict => FileWrite::Conflict,
    })
}

fn slashed(path: &Path) -> String {
    path.components()
        .map(|part| part.as_os_str().to_string_lossy())
        .collect::<Vec<_>>()
        .join("/")
}

fn mark(entry: &crate::git::Entry) -> GitMark {
    use crate::git::State::*;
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

impl ProjectFiles for LocalFiles {
    fn list(&self, root: PathBuf, dir: PathBuf) -> BoxFuture<'static, Result<Vec<FileEntry>>> {
        Box::pin(blocking(move || list(&root, &dir)))
    }

    fn change(
        &self,
        root: PathBuf,
        path: PathBuf,
        action: bc_engine::FileAction,
    ) -> BoxFuture<'static, Result<()>> {
        Box::pin(blocking(move || {
            DocumentService::open(&root)?.change(&root, &path, action)
        }))
    }

    fn changed(
        &self,
        root: PathBuf,
        path: PathBuf,
        bytes: u64,
        modified: Option<std::time::SystemTime>,
    ) -> BoxFuture<'static, Result<bool>> {
        Box::pin(blocking(move || {
            let service = DocumentService::open(&root)?;
            let (_, stamp) = service.open_file(&super::workspace_relative(&path)?)?;
            Ok(stamp.len != bytes || stamp.modified.map(|m| m.into_std()) != modified)
        }))
    }

    fn read(&self, root: PathBuf, path: PathBuf) -> BoxFuture<'static, Result<FileView>> {
        // Bound simultaneous decoder allocations even during fast keyboard navigation.
        static READS: tokio::sync::Semaphore = tokio::sync::Semaphore::const_new(1);
        Box::pin(async move {
            let permit = READS.acquire().await?;
            blocking(move || {
                let _permit = permit;
                read(&root, &path)
            })
            .await
        })
    }

    fn write(
        &self,
        root: PathBuf,
        path: PathBuf,
        text: String,
        format: FileFormat,
        expected: Option<FileRevision>,
    ) -> BoxFuture<'static, Result<FileWrite>> {
        Box::pin(blocking(move || {
            write(&root, &path, text, format, expected)
        }))
    }

    fn git(&self, root: PathBuf) -> BoxFuture<'static, Result<Option<GitView>>> {
        Box::pin(async move {
            // Without Git the panel simply has no marks.
            if which::which("git").is_err() || !root.is_dir() {
                return Ok(None);
            }
            let Some(status) = crate::git::status(&root).await? else {
                return Ok(None);
            };
            Ok(Some(GitView {
                branch: status.branch,
                changes: status
                    .entries
                    .iter()
                    .map(|entry| (slashed(&entry.path), mark(entry)))
                    .collect(),
            }))
        })
    }

    fn scratch(&self, thread: bc_core::ThreadId) -> Result<PathBuf> {
        crate::scratch_dir(thread)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn open(root: &Path, path: &str) -> FileText {
        match read(root, Path::new(path)).unwrap() {
            FileView::Text(text) => text,
            other => panic!("expected text, got {other:?}"),
        }
    }

    #[test]
    fn saving_keeps_the_bom_and_line_endings() {
        let dir = tempfile::tempdir().unwrap();
        let (root, path) = (dir.path(), Path::new("a.txt"));
        for (before, shown, after) in [
            ("a\nb\n", "a\nb\n", "a\nnew\nb\n"),
            ("a\r\nb\r\n", "a\nb\n", "a\r\nnew\r\nb\r\n"),
            ("\u{feff}a\r\nb", "a\nb", "\u{feff}a\r\nnew\r\nb"),
            ("a\rb\r", "a\nb\n", "a\rnew\rb\r"),
            // Lines of a mixed file stay as they are.
            ("a\nb\r\nc", "a\nb\r\nc", "a\nnew\nb\r\nc"),
        ] {
            std::fs::write(root.join(path), before).unwrap();
            let file = open(root, "a.txt");
            assert_eq!(file.text, shown);
            let text = file.text.replacen("a\n", "a\nnew\n", 1);
            let saved = write(root, path, text.clone(), file.format, Some(file.revision)).unwrap();
            assert_eq!(std::fs::read_to_string(root.join(path)).unwrap(), after);
            // What was written is what is read next.
            let again = open(root, "a.txt");
            assert_eq!(saved, FileWrite::Saved(again.revision));
            assert_eq!((again.text, again.format), (text, file.format));
        }
    }

    #[test]
    fn lists_folders_first_without_git_and_reads_text() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path();
        for folder in [".git", "src", "Docs"] {
            std::fs::create_dir(root.join(folder)).unwrap();
        }
        std::fs::write(root.join("b.txt"), "żółw\n").unwrap();
        std::fs::write(root.join("A.md"), "# a").unwrap();
        std::fs::write(root.join("bin"), [0u8, 159, 146, 150]).unwrap();
        let names: Vec<(String, bool)> = list(root, Path::new(""))
            .unwrap()
            .into_iter()
            .map(|e| (e.name, e.directory))
            .collect();
        assert_eq!(
            names,
            [
                ("Docs".into(), true),
                ("src".into(), true),
                ("A.md".into(), false),
                ("b.txt".into(), false),
                ("bin".into(), false),
            ]
        );
        assert_eq!(open(root, "b.txt").text, "żółw\n");
        assert_eq!(read(root, Path::new("none")).unwrap(), FileView::Missing);
        assert_eq!(read(root, Path::new("bin")).unwrap(), FileView::Binary);
    }

    #[test]
    fn a_folder_not_created_yet_is_empty() {
        let dir = tempfile::tempdir().unwrap();
        assert!(
            list(&dir.path().join("later"), Path::new(""))
                .unwrap()
                .is_empty()
        );
        assert!(list(&dir.path().join("later"), Path::new("sub")).is_err());
    }

    #[test]
    fn paths_outside_the_folder_are_refused() {
        let outer = tempfile::tempdir().unwrap();
        let root = outer.path().join("project");
        std::fs::create_dir(&root).unwrap();
        std::fs::write(outer.path().join("secret.txt"), "no").unwrap();
        assert!(read(&root, Path::new("../secret.txt")).is_err());
        assert!(read(&root, &outer.path().join("secret.txt")).is_err());
        assert!(list(&root, Path::new("..")).is_err());
        #[cfg(unix)]
        {
            std::os::unix::fs::symlink(outer.path(), root.join("link")).unwrap();
            assert!(read(&root, Path::new("link/secret.txt")).is_err());
            assert!(list(&root, Path::new("link")).is_err());
        }
    }
}
