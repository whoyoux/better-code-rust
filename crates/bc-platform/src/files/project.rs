//! The file panel's port, on top of [`DocumentService`] and [`crate::git`].
use super::{DocumentRead, DocumentService, EntryKind};
use anyhow::{Context, Result};
use bc_engine::{FileEntry, FileView, GitMark, GitView, ProjectFiles};
use futures::future::BoxFuture;
use std::path::{Path, PathBuf};

pub struct LocalFiles;

/// Filesystem work runs on a blocking thread, never on the UI or async ones.
async fn blocking<T: Send + 'static>(
    work: impl FnOnce() -> Result<T> + Send + 'static,
) -> Result<T> {
    tokio::task::spawn_blocking(work)
        .await
        .context("Odczyt plików został przerwany.")?
}

pub(crate) fn list(root: &Path, dir: &Path) -> Result<Vec<FileEntry>> {
    // A chat's own folder appears with its first session.
    if dir.as_os_str().is_empty() && !root.exists() {
        return Ok(Vec::new());
    }
    let service = DocumentService::open(root)
        .with_context(|| format!("Nie można otworzyć folderu {}.", root.display()))?;
    let mut entries: Vec<FileEntry> = service
        .list_children(dir)
        .with_context(|| format!("Nie można odczytać folderu {}.", dir.display()))?
        .into_iter()
        .filter(|child| child.name != ".git")
        .filter_map(|child| {
            let directory = match child.kind {
                EntryKind::Directory => true,
                EntryKind::File | EntryKind::Symlink => false,
                EntryKind::Other => return None,
            };
            Some(FileEntry {
                name: child.name.to_string_lossy().into_owned(),
                directory,
            })
        })
        .collect();
    entries.sort_by_cached_key(|e| (!e.directory, e.name.to_lowercase(), e.name.clone()));
    Ok(entries)
}

pub(crate) fn read(root: &Path, path: &Path) -> Result<FileView> {
    let service = DocumentService::open(root)
        .with_context(|| format!("Nie można otworzyć folderu {}.", root.display()))?;
    Ok(
        match service
            .read_document(path)
            .with_context(|| format!("Nie można odczytać pliku {}.", path.display()))?
        {
            DocumentRead::Text(document) => FileView::Text(document.text),
            DocumentRead::BinaryOrUnsupportedEncoding => FileView::Binary,
            DocumentRead::TooLarge => FileView::TooLarge,
        },
    )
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

    fn read(&self, root: PathBuf, path: PathBuf) -> BoxFuture<'static, Result<FileView>> {
        Box::pin(blocking(move || read(&root, &path)))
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
        assert_eq!(
            read(root, Path::new("b.txt")).unwrap(),
            FileView::Text("żółw\n".into())
        );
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
