//! Access to the files of the selected workspace. Run filesystem operations off the UI thread.

use bc_i18n::platform as t;
use cap_fs_ext::{DirExt, FollowSymlinks, MetadataExt, OpenOptionsFollowExt, OpenOptionsSyncExt};
use cap_std::fs::{Dir, File, Metadata, OpenOptions};
use cap_std::{ambient_authority, time::SystemTime};
use sha2::{Digest, Sha256};
use std::ffi::OsString;
use std::io::{self, Read, Write};
use std::path::{Component, Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};

/// Maximum size of a document, including its UTF-8 BOM if present.
pub const MAX_DOCUMENT_BYTES: u64 = 2 * 1024 * 1024;

mod changes;
mod index;
mod pdf;
mod preview;
mod project;
pub use project::LocalFiles;
pub(crate) use project::read;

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
    hash: ContentHash,
}

/// The hash of all bytes of a file, with its BOM.
pub type ContentHash = [u8; 32];

impl DocumentRevision {
    pub fn hash(&self) -> ContentHash {
        self.hash
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum DocumentWrite {
    Saved(ContentHash),
    /// The file on disk is not the expected one. It was left alone.
    Conflict,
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
                t::root_not_absolute(),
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
                t::foreign_revision(),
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

    /// Replaces the contents of a file that still has the `expected` ones, or
    /// creates it when `None` says there should be no file.
    ///
    /// The new contents go to a copy beside the file, which then takes its
    /// place: a reader sees either the old or the new file, and a failure
    /// leaves the old one. The copy brings the permissions along, on macOS also
    /// extended attributes. Another hard link to the file keeps the old
    /// contents.
    pub fn write_document(
        &self,
        path: &Path,
        contents: &[u8],
        expected: Option<&ContentHash>,
    ) -> io::Result<DocumentWrite> {
        let path = workspace_relative(path)?;
        if contents.len() as u64 > MAX_DOCUMENT_BYTES {
            return Err(io::Error::new(
                io::ErrorKind::FileTooLarge,
                t::document_too_large(),
            ));
        }
        let name = path.file_name().ok_or_else(|| not_regular_file(true))?;
        let folder = path.parent().unwrap_or_else(|| Path::new(""));
        let saved = DocumentWrite::Saved(Sha256::digest(contents).into());
        let mut options = OpenOptions::new();
        options.write(true).follow(FollowSymlinks::No);

        let Some(expected) = expected else {
            let parent = self.open_directory(folder)?;
            let mut file = match parent.open_with(name, options.create_new(true)) {
                Ok(file) => file,
                Err(error) if error.kind() == io::ErrorKind::AlreadyExists => {
                    return Ok(DocumentWrite::Conflict);
                }
                Err(error) => return Err(error),
            };
            if let Err(error) = file.write_all(contents).and_then(|()| file.sync_all()) {
                drop(file);
                let _ = parent.remove_file(name);
                return Err(error);
            }
            return Ok(saved);
        };

        if !self.holds(&path, expected)? {
            return Ok(DocumentWrite::Conflict);
        }
        let parent = self.open_directory(folder)?;
        // Replacing needs no right to the file itself, so ask for it here.
        drop(parent.open_with(name, &options)?);
        let beside = Beside {
            name: format!(".{}.better-code.tmp", uuid::Uuid::now_v7().simple()),
            parent: &parent,
        };
        parent.copy(name, &parent, &beside.name)?;
        let mut file = parent.open_with(&beside.name, options.truncate(true))?;
        file.write_all(contents)?;
        file.sync_all()?;
        drop(file);
        // Writing took a while. From here to the rename only moments pass.
        if !self.holds(&path, expected)? {
            return Ok(DocumentWrite::Conflict);
        }
        parent.rename(&beside.name, &parent, name)?;
        Ok(saved)
    }

    /// Whether the file now has exactly these contents.
    fn holds(&self, path: &Path, expected: &ContentHash) -> io::Result<bool> {
        match self.read_bytes(path) {
            Ok(Some((bytes, _))) => Ok(ContentHash::from(Sha256::digest(&bytes)) == *expected),
            Ok(None) => Ok(false),
            Err(error)
                if matches!(
                    error.kind(),
                    io::ErrorKind::NotFound
                        | io::ErrorKind::IsADirectory
                        | io::ErrorKind::NotADirectory
                        // It changes right now.
                        | io::ErrorKind::Interrupted
                ) =>
            {
                Ok(false)
            }
            Err(error) => Err(error),
        }
    }

    /// `None` when the file is larger than a document can be.
    fn read_bytes(&self, path: &Path) -> io::Result<Option<(Vec<u8>, FileStamp)>> {
        self.read_limited(path, MAX_DOCUMENT_BYTES)
    }

    fn read_limited(&self, path: &Path, limit: u64) -> io::Result<Option<(Vec<u8>, FileStamp)>> {
        let (mut file, before) = self.open_file(path)?;
        if before.len > limit {
            return Ok(None);
        }

        let mut bytes = Vec::new();
        // Keep the bound even if a writer appends after the metadata check.
        (&mut file).take(limit + 1).read_to_end(&mut bytes)?;
        if bytes.len() as u64 > limit {
            return Ok(None);
        }

        let after = FileStamp::from_metadata(&file.metadata()?);
        let (_, current) = self.open_file(path)?;
        if before != after || after != current || after.len != bytes.len() as u64 {
            return Err(io::Error::new(
                io::ErrorKind::Interrupted,
                t::changed_while_read(),
            ));
        }
        Ok(Some((bytes, after)))
    }

    fn read_relative(&self, path: PathBuf) -> io::Result<DocumentRead> {
        let Some((bytes, stamp)) = self.read_bytes(&path)? else {
            return Ok(DocumentRead::TooLarge);
        };
        self.text_document(path, bytes, stamp)
    }
    fn text_document(
        &self,
        path: PathBuf,
        bytes: Vec<u8>,
        stamp: FileStamp,
    ) -> io::Result<DocumentRead> {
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
                stamp,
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

/// The new contents on their way to a file; removed unless they took its place.
struct Beside<'a> {
    name: String,
    parent: &'a Dir,
}

impl Drop for Beside<'_> {
    fn drop(&mut self) {
        let _ = self.parent.remove_file(&self.name);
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
            t::no_reparse_points(),
        ));
    }
    Ok(())
}

fn workspace_relative(path: &Path) -> io::Result<PathBuf> {
    let invalid_path = || io::Error::new(io::ErrorKind::InvalidInput, t::relative_path_expected());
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
    io::Error::new(kind, t::regular_file_expected())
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
