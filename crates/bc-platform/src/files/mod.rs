//! Read-only access to the selected workspace. Run filesystem operations off the UI thread.

use cap_fs_ext::{DirExt, FollowSymlinks, MetadataExt, OpenOptionsFollowExt, OpenOptionsSyncExt};
use cap_std::fs::{Dir, File, Metadata, OpenOptions};
use cap_std::{ambient_authority, time::SystemTime};
use sha2::{Digest, Sha256};
use std::ffi::OsString;
use std::io::{self, Read};
use std::path::{Component, Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};

/// Maximum size of a document, including its UTF-8 BOM if present.
pub const MAX_DOCUMENT_BYTES: u64 = 2 * 1024 * 1024;

mod project;
pub use project::LocalFiles;

static NEXT_WORKSPACE_ID: AtomicU64 = AtomicU64::new(1);

/// An open handle to a caller-selected workspace. Each instance scopes its own revisions.
#[derive(Debug)]
pub struct DocumentService {
    root: Dir,
    workspace_id: u64,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum EntryKind {
    Directory,
    File,
    Symlink,
    Other,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DirectoryChild {
    pub name: OsString,
    pub kind: EntryKind,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum LineEndings {
    None,
    Lf,
    CrLf,
    Cr,
    Mixed,
}

#[derive(Debug, PartialEq, Eq)]
pub struct TextDocument {
    /// UTF-8 text with its original line endings and without the BOM.
    pub text: String,
    pub utf8_bom: bool,
    pub line_endings: LineEndings,
    pub revision: DocumentRevision,
}

#[derive(Debug, PartialEq, Eq)]
pub enum DocumentRead {
    Text(TextDocument),
    BinaryOrUnsupportedEncoding,
    TooLarge,
}

/// An opaque revision of a text document on disk, valid for this workspace and path.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DocumentRevision {
    workspace_id: u64,
    path: PathBuf,
    stamp: FileStamp,
    hash: [u8; 32],
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum RevisionStatus {
    Current,
    Changed,
}

impl DocumentService {
    /// Opens a workspace chosen by the caller. The path must be absolute.
    pub fn open(root: &Path) -> io::Result<Self> {
        if !root.is_absolute() {
            return Err(io::Error::new(
                io::ErrorKind::InvalidInput,
                "the workspace root must be absolute",
            ));
        }
        let root = Dir::open_ambient_dir(root, ambient_authority())?;
        Ok(Self {
            root,
            workspace_id: NEXT_WORKSPACE_ID.fetch_add(1, Ordering::Relaxed),
        })
    }

    /// Lists one level of a workspace-relative directory. Use an empty path for the root.
    pub fn list_children(&self, path: &Path) -> io::Result<Vec<DirectoryChild>> {
        let path = workspace_relative(path)?;
        let directory = self.open_directory(&path)?;
        let mut children = Vec::new();
        for entry in directory.entries()? {
            let entry = entry?;
            let file_type = entry.file_type()?;
            let kind = if file_type.is_dir() {
                EntryKind::Directory
            } else if file_type.is_file() {
                EntryKind::File
            } else if file_type.is_symlink() {
                EntryKind::Symlink
            } else {
                EntryKind::Other
            };
            children.push(DirectoryChild {
                name: entry.file_name(),
                kind,
            });
        }
        children.sort_unstable_by(|a, b| a.name.cmp(&b.name));
        Ok(children)
    }

    /// Reads a regular file at a workspace-relative path. Descendant symlinks are not followed.
    pub fn read_document(&self, path: &Path) -> io::Result<DocumentRead> {
        self.read_relative(workspace_relative(path)?)
    }

    /// Rereads the file to check whether a revision still describes the current document.
    pub fn check_revision(
        &self,
        path: &Path,
        expected: &DocumentRevision,
    ) -> io::Result<RevisionStatus> {
        let path = workspace_relative(path)?;
        if expected.workspace_id != self.workspace_id || expected.path != path {
            return Err(io::Error::new(
                io::ErrorKind::InvalidInput,
                "the revision belongs to another document",
            ));
        }
        match self.read_relative(path) {
            Ok(DocumentRead::Text(document)) if document.revision == *expected => {
                Ok(RevisionStatus::Current)
            }
            Ok(_) => Ok(RevisionStatus::Changed),
            Err(error)
                if matches!(
                    error.kind(),
                    io::ErrorKind::NotFound
                        | io::ErrorKind::IsADirectory
                        | io::ErrorKind::NotADirectory
                ) =>
            {
                Ok(RevisionStatus::Changed)
            }
            Err(error) => Err(error),
        }
    }

    fn read_relative(&self, path: PathBuf) -> io::Result<DocumentRead> {
        let (mut file, before) = self.open_file(&path)?;
        if before.len > MAX_DOCUMENT_BYTES {
            return Ok(DocumentRead::TooLarge);
        }

        let mut bytes = Vec::new();
        // Keep the bound even if a writer appends after the metadata check.
        (&mut file)
            .take(MAX_DOCUMENT_BYTES + 1)
            .read_to_end(&mut bytes)?;
        if bytes.len() as u64 > MAX_DOCUMENT_BYTES {
            return Ok(DocumentRead::TooLarge);
        }

        let after = FileStamp::from_metadata(&file.metadata()?);
        let (_, current) = self.open_file(&path)?;
        if before != after || after != current || after.len != bytes.len() as u64 {
            return Err(io::Error::new(
                io::ErrorKind::Interrupted,
                "the document changed while it was being read",
            ));
        }

        let hash = Sha256::digest(&bytes).into();
        let Ok(mut text) = String::from_utf8(bytes) else {
            return Ok(DocumentRead::BinaryOrUnsupportedEncoding);
        };
        if text
            .bytes()
            .any(|byte| matches!(byte, 0..=8 | 14..=31 | 127))
        {
            return Ok(DocumentRead::BinaryOrUnsupportedEncoding);
        }
        let utf8_bom = text.starts_with('\u{feff}');
        if utf8_bom {
            text.drain(..'\u{feff}'.len_utf8());
        }
        Ok(DocumentRead::Text(TextDocument {
            line_endings: line_endings(&text),
            text,
            utf8_bom,
            revision: DocumentRevision {
                workspace_id: self.workspace_id,
                path,
                stamp: after,
                hash,
            },
        }))
    }

    fn open_directory(&self, path: &Path) -> io::Result<Dir> {
        let mut directory = self.root.try_clone()?;
        // Open one component at a time so no-follow applies to every descendant.
        for name in path {
            directory = open_child_directory(&directory, name.as_ref())?;
        }
        Ok(directory)
    }

    fn open_file(&self, path: &Path) -> io::Result<(File, FileStamp)> {
        let name = path.file_name().ok_or_else(|| not_regular_file(true))?;
        let parent = self.open_directory(path.parent().unwrap_or_else(|| Path::new("")))?;
        let metadata = parent.symlink_metadata(name)?;
        if !metadata.is_file() {
            return Err(not_regular_file(metadata.is_dir()));
        }
        // A nonblocking open and a handle-based type check also cover a file swapped after stat.
        let mut options = OpenOptions::new();
        options.read(true).follow(FollowSymlinks::No).nonblock(true);
        let file = parent.open_with(name, &options)?;
        #[cfg(windows)]
        let file = {
            let file = file.into_std();
            reject_reparse_point(&file)?;
            File::from_std(file)
        };
        let metadata = file.metadata()?;
        if !metadata.is_file() {
            return Err(not_regular_file(metadata.is_dir()));
        }
        Ok((file, FileStamp::from_metadata(&metadata)))
    }
}

fn open_child_directory(parent: &Dir, name: &Path) -> io::Result<Dir> {
    let child = parent.open_dir_nofollow(name)?;
    #[cfg(windows)]
    let child = {
        let file = child.into_std_file();
        reject_reparse_point(&file)?;
        Dir::from_std_file(file)
    };
    Ok(child)
}

#[cfg(windows)]
fn reject_reparse_point(file: &std::fs::File) -> io::Result<()> {
    use std::os::windows::fs::MetadataExt as _;

    const FILE_ATTRIBUTE_REPARSE_POINT: u32 = 0x400;
    if file.metadata()?.file_attributes() & FILE_ATTRIBUTE_REPARSE_POINT != 0 {
        return Err(io::Error::new(
            io::ErrorKind::PermissionDenied,
            "workspace paths cannot use reparse points",
        ));
    }
    Ok(())
}

fn workspace_relative(path: &Path) -> io::Result<PathBuf> {
    let invalid_path = || {
        io::Error::new(
            io::ErrorKind::InvalidInput,
            "expected a valid workspace-relative path without parent components",
        )
    };
    let mut relative = PathBuf::new();
    for component in path.components() {
        match component {
            Component::CurDir => (),
            Component::Normal(name) => {
                let bytes = name.as_encoded_bytes();
                if bytes.contains(&0) || (cfg!(windows) && bytes.contains(&b':')) {
                    return Err(invalid_path());
                }
                relative.push(name);
            }
            _ => return Err(invalid_path()),
        }
    }
    Ok(relative)
}

fn not_regular_file(directory: bool) -> io::Error {
    let kind = if directory {
        io::ErrorKind::IsADirectory
    } else {
        io::ErrorKind::InvalidInput
    };
    io::Error::new(kind, "the path must name a regular file")
}

#[derive(Debug, Clone, PartialEq, Eq)]
struct FileStamp {
    device: u64,
    file: u64,
    len: u64,
    modified: Option<SystemTime>,
}

impl FileStamp {
    fn from_metadata(metadata: &Metadata) -> Self {
        Self {
            device: metadata.dev(),
            file: metadata.ino(),
            len: metadata.len(),
            modified: metadata.modified().ok(),
        }
    }
}

fn line_endings(text: &str) -> LineEndings {
    let mut result = LineEndings::None;
    let mut bytes = text.bytes().peekable();
    while let Some(byte) = bytes.next() {
        let ending = match byte {
            b'\r' if bytes.next_if_eq(&b'\n').is_some() => LineEndings::CrLf,
            b'\r' => LineEndings::Cr,
            b'\n' => LineEndings::Lf,
            _ => continue,
        };
        if result != LineEndings::None && result != ending {
            return LineEndings::Mixed;
        }
        result = ending;
    }
    result
}

#[cfg(test)]
mod tests;
