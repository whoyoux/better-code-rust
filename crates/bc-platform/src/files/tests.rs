use super::*;
use anyhow::Result;
use bc_engine::{FileView, Replacement, files::replace_all};
use futures::future::BoxFuture;
use std::fs;
use tempfile::tempdir;

fn read_text(service: &DocumentService, path: &str) -> TextDocument {
    match service.read_document(Path::new(path)).unwrap() {
        DocumentRead::Text(document) => document,
        other => panic!("expected text, got {other:?}"),
    }
}

#[test]
fn lists_direct_children_in_each_workspace() {
    let first = tempdir().unwrap();
    let second = tempdir().unwrap();
    fs::create_dir(first.path().join("folder")).unwrap();
    fs::write(first.path().join("file.txt"), "first").unwrap();
    fs::write(first.path().join("folder/nested.txt"), "nested").unwrap();
    fs::write(second.path().join("file.txt"), "second").unwrap();
    let first = DocumentService::open(first.path()).unwrap();
    let second = DocumentService::open(second.path()).unwrap();

    assert_eq!(
        first.list_children(Path::new("")).unwrap(),
        [
            DirectoryChild {
                name: "file.txt".into(),
                kind: EntryKind::File,
            },
            DirectoryChild {
                name: "folder".into(),
                kind: EntryKind::Directory,
            },
        ]
    );
    assert_eq!(
        first.list_children(Path::new("folder")).unwrap(),
        [DirectoryChild {
            name: "nested.txt".into(),
            kind: EntryKind::File,
        }]
    );
    assert_eq!(second.list_children(Path::new("")).unwrap().len(), 1);
    assert_eq!(read_text(&first, "file.txt").text, "first");
    assert_eq!(read_text(&second, "file.txt").text, "second");
}

#[test]
fn preserves_utf8_bom_and_original_line_endings() {
    let root = tempdir().unwrap();
    let service = DocumentService::open(root.path()).unwrap();
    for (on_disk, text, bom, endings) in [
        ("", "", false, LineEndings::None),
        ("ą\n", "ą\n", false, LineEndings::Lf),
        ("a\rb\r", "a\rb\r", false, LineEndings::Cr),
        ("a\r\nb\r\n", "a\r\nb\r\n", false, LineEndings::CrLf),
        (
            "\u{feff}ą\r\nb\nc\r",
            "ą\r\nb\nc\r",
            true,
            LineEndings::Mixed,
        ),
    ] {
        fs::write(root.path().join("file.txt"), on_disk).unwrap();
        let document = read_text(&service, "file.txt");
        assert_eq!(document.text, text);
        assert_eq!(document.utf8_bom, bom);
        assert_eq!(document.line_endings, endings);
    }
}

#[test]
fn reports_binary_oversized_and_access_failures_separately() {
    let root = tempdir().unwrap();
    let service = DocumentService::open(root.path()).unwrap();
    let path = Path::new("file.bin");
    let absolute = root.path().join(path);
    for bytes in [&b"valid UTF-8\0"[..], &b"\xff\xfeh\0"[..], &b"a\x01b"[..]] {
        fs::write(&absolute, bytes).unwrap();
        assert_eq!(
            service.read_document(path).unwrap(),
            DocumentRead::BinaryOrUnsupportedEncoding,
        );
    }
    fs::write(&absolute, vec![b'a'; MAX_DOCUMENT_BYTES as usize]).unwrap();
    assert_eq!(
        read_text(&service, "file.bin").text.len() as u64,
        MAX_DOCUMENT_BYTES
    );
    fs::OpenOptions::new()
        .write(true)
        .open(&absolute)
        .unwrap()
        .set_len(MAX_DOCUMENT_BYTES + 1)
        .unwrap();
    assert_eq!(service.read_document(path).unwrap(), DocumentRead::TooLarge);
    assert_eq!(
        service
            .read_document(Path::new("missing"))
            .unwrap_err()
            .kind(),
        io::ErrorKind::NotFound
    );
    assert_eq!(
        service.read_document(Path::new("")).unwrap_err().kind(),
        io::ErrorKind::IsADirectory
    );
}

#[test]
fn detects_same_length_changes_even_if_mtime_is_preserved() {
    let root = tempdir().unwrap();
    let service = DocumentService::open(root.path()).unwrap();
    let path = Path::new("file.txt");
    let absolute = root.path().join(path);
    fs::write(&absolute, "before").unwrap();
    let original_time = fs::metadata(&absolute).unwrap().modified().unwrap();
    let revision = read_text(&service, "file.txt").revision;
    assert_eq!(
        service.check_revision(path, &revision).unwrap(),
        RevisionStatus::Current
    );

    fs::write(&absolute, "change").unwrap();
    fs::OpenOptions::new()
        .write(true)
        .open(&absolute)
        .unwrap()
        .set_modified(original_time)
        .unwrap();
    assert_eq!(
        fs::metadata(&absolute).unwrap().modified().unwrap(),
        original_time
    );
    assert_eq!(
        service.check_revision(path, &revision).unwrap(),
        RevisionStatus::Changed
    );

    let revision = read_text(&service, "file.txt").revision;
    let old_name = root.path().join("old.txt");
    fs::rename(&absolute, &old_name).unwrap();
    fs::write(&absolute, "change").unwrap();
    assert_eq!(
        service.check_revision(path, &revision).unwrap(),
        RevisionStatus::Changed
    );

    fs::remove_file(absolute).unwrap();
    assert_eq!(
        service.check_revision(path, &revision).unwrap(),
        RevisionStatus::Changed
    );
}

#[test]
fn rejects_traversal_and_revisions_from_another_document() {
    let first = tempdir().unwrap();
    let second = tempdir().unwrap();
    for root in [&first, &second] {
        fs::write(root.path().join("file.txt"), "text").unwrap();
        fs::write(root.path().join("copy.txt"), "text").unwrap();
    }
    let service = DocumentService::open(first.path()).unwrap();
    let another = DocumentService::open(second.path()).unwrap();
    let revision = read_text(&service, "file.txt").revision;
    for path in [
        Path::new("../file.txt"),
        Path::new("x/../file.txt"),
        &second.path().join("file.txt"),
    ] {
        assert_eq!(
            service.read_document(path).unwrap_err().kind(),
            io::ErrorKind::InvalidInput
        );
        assert_eq!(
            service.list_children(path).unwrap_err().kind(),
            io::ErrorKind::InvalidInput
        );
    }
    for (workspace, path) in [(&service, "copy.txt"), (&another, "file.txt")] {
        assert_eq!(
            workspace
                .check_revision(Path::new(path), &revision)
                .unwrap_err()
                .kind(),
            io::ErrorKind::InvalidInput
        );
    }
}

fn hash(service: &DocumentService, path: &str) -> ContentHash {
    read_text(service, path).revision.hash()
}

fn names(service: &DocumentService) -> Vec<OsString> {
    let children = service.list_children(Path::new("")).unwrap();
    children.into_iter().map(|child| child.name).collect()
}

#[test]
fn replaces_only_the_expected_contents() {
    let root = tempdir().unwrap();
    let service = DocumentService::open(root.path()).unwrap();
    let path = Path::new("folder/file.txt");
    let absolute = root.path().join(path);
    fs::create_dir(root.path().join("folder")).unwrap();
    fs::write(&absolute, "one").unwrap();
    let one = hash(&service, "folder/file.txt");

    let saved = service.write_document(path, b"two", Some(&one)).unwrap();
    let two = hash(&service, "folder/file.txt");
    assert_eq!(saved, DocumentWrite::Saved(two));
    assert_eq!(fs::read_to_string(&absolute).unwrap(), "two");

    // Somebody else wrote: an old revision touches nothing.
    fs::write(&absolute, "theirs").unwrap();
    for old in [&one, &two] {
        assert_eq!(
            service.write_document(path, b"mine", Some(old)).unwrap(),
            DocumentWrite::Conflict
        );
    }
    assert_eq!(fs::read_to_string(&absolute).unwrap(), "theirs");
    // The same contents again are no conflict, whoever wrote them.
    fs::remove_file(&absolute).unwrap();
    fs::write(&absolute, "two").unwrap();
    assert!(matches!(
        service.write_document(path, b"mine", Some(&two)).unwrap(),
        DocumentWrite::Saved(_)
    ));

    // A deleted file does not come back by itself, only when asked for.
    fs::remove_file(&absolute).unwrap();
    let mine = Sha256::digest(b"mine").into();
    assert_eq!(
        service.write_document(path, b"x", Some(&mine)).unwrap(),
        DocumentWrite::Conflict
    );
    assert!(!absolute.exists());
    service.write_document(path, b"new", None).unwrap();
    assert_eq!(fs::read_to_string(&absolute).unwrap(), "new");
    assert_eq!(
        service.write_document(path, b"newer", None).unwrap(),
        DocumentWrite::Conflict
    );
    assert_eq!(fs::read_to_string(&absolute).unwrap(), "new");
    let left = service.list_children(Path::new("folder")).unwrap();
    assert_eq!(left.len(), 1, "{left:?}");
}

#[test]
fn a_failed_write_leaves_the_file_and_nothing_else() {
    let root = tempdir().unwrap();
    let service = DocumentService::open(root.path()).unwrap();
    let absolute = root.path().join("file.txt");
    fs::write(&absolute, "before").unwrap();
    let before = hash(&service, "file.txt");
    let path = Path::new("file.txt");

    let large = vec![b'a'; MAX_DOCUMENT_BYTES as usize + 1];
    let error = service.write_document(path, &large, Some(&before));
    assert_eq!(error.unwrap_err().kind(), io::ErrorKind::FileTooLarge);

    // The folder would allow replacing a read-only file.
    let mut permissions = fs::metadata(&absolute).unwrap().permissions();
    let writable = permissions.clone();
    permissions.set_readonly(true);
    fs::set_permissions(&absolute, permissions).unwrap();
    let error = service.write_document(path, b"after", Some(&before));
    assert_eq!(error.unwrap_err().kind(), io::ErrorKind::PermissionDenied);
    fs::set_permissions(&absolute, writable).unwrap();

    for outside in ["../file.txt", ""] {
        assert!(
            service
                .write_document(Path::new(outside), b"after", Some(&before))
                .is_err()
        );
    }
    assert_eq!(fs::read_to_string(&absolute).unwrap(), "before");
    assert_eq!(names(&service), ["file.txt"]);
}

#[cfg(unix)]
#[test]
fn saving_keeps_permissions_and_refuses_links() {
    use std::os::unix::fs::{PermissionsExt, symlink};

    let root = tempdir().unwrap();
    let outside = tempdir().unwrap();
    let service = DocumentService::open(root.path()).unwrap();
    let absolute = root.path().join("run.sh");
    for mode in [0o755, 0o600, 0o640] {
        fs::write(&absolute, "before").unwrap();
        fs::set_permissions(&absolute, fs::Permissions::from_mode(mode)).unwrap();
        let before = hash(&service, "run.sh");
        service
            .write_document(Path::new("run.sh"), b"after", Some(&before))
            .unwrap();
        let after = fs::metadata(&absolute).unwrap().permissions().mode();
        assert_eq!(after & 0o777, mode);
    }

    let secret = outside.path().join("file.txt");
    fs::write(&secret, "outside").unwrap();
    symlink(&secret, root.path().join("linked-file")).unwrap();
    symlink(outside.path(), root.path().join("linked-dir")).unwrap();
    let known = Sha256::digest(b"outside").into();
    for path in ["linked-file", "linked-dir/file.txt"] {
        for expected in [Some(&known), None] {
            let written = service.write_document(Path::new(path), b"changed", expected);
            assert!(!matches!(written, Ok(DocumentWrite::Saved(_))), "{path}");
        }
    }
    assert_eq!(fs::read_to_string(&secret).unwrap(), "outside");
}

#[cfg(target_os = "macos")]
#[test]
fn saving_keeps_extended_attributes() {
    use std::process::Command;

    let root = tempdir().unwrap();
    let service = DocumentService::open(root.path()).unwrap();
    let absolute = root.path().join("file.txt");
    fs::write(&absolute, "before").unwrap();
    let xattr = |args: &[&str]| {
        let mut command = Command::new("/usr/bin/xattr");
        command.args(args).arg(&absolute).output().unwrap()
    };
    assert!(xattr(&["-w", "com.example.note", "kept"]).status.success());
    let before = hash(&service, "file.txt");
    service
        .write_document(Path::new("file.txt"), b"after", Some(&before))
        .unwrap();
    let note = xattr(&["-p", "com.example.note"]).stdout;
    assert_eq!(String::from_utf8_lossy(&note).trim(), "kept");
}

#[cfg(unix)]
#[test]
fn rejects_symlink_targets_and_special_files() {
    use std::os::unix::fs::symlink;
    use std::os::unix::net::UnixListener;

    let root = tempdir().unwrap();
    let outside = tempdir().unwrap();
    fs::write(outside.path().join("file.txt"), "outside").unwrap();
    symlink(outside.path(), root.path().join("linked-dir")).unwrap();
    symlink(
        outside.path().join("file.txt"),
        root.path().join("linked-file"),
    )
    .unwrap();
    let _socket = UnixListener::bind(root.path().join("socket")).unwrap();
    let service = DocumentService::open(root.path()).unwrap();

    for path in ["linked-dir/file.txt", "linked-file", "socket"] {
        assert!(
            service.read_document(Path::new(path)).is_err(),
            "opened {path}"
        );
    }
    assert!(service.list_children(Path::new("linked-dir")).is_err());
    let entries = service.list_children(Path::new("")).unwrap();
    assert!(entries.contains(&DirectoryChild {
        name: "linked-dir".into(),
        kind: EntryKind::Symlink
    }));
}

// APFS rejects invalid UTF-8 before the service ever sees the path.
#[cfg(target_os = "linux")]
#[test]
fn preserves_non_utf8_names() {
    use std::os::unix::ffi::OsStringExt;
    let root = tempdir().unwrap();
    let name = OsString::from_vec(b"nonutf\xff.txt".to_vec());
    fs::write(root.path().join(&name), "accessible").unwrap();
    let service = DocumentService::open(root.path()).unwrap();
    let entries = service.list_children(Path::new("")).unwrap();
    assert!(entries.contains(&DirectoryChild {
        name: name.clone(),
        kind: EntryKind::File
    }));
    assert!(matches!(
        service.read_document(Path::new(&name)),
        Ok(DocumentRead::Text(_))
    ));
}

#[cfg(windows)]
#[test]
fn rejects_windows_junctions_and_alternate_streams() {
    use std::process::Command;

    let root = tempdir().unwrap();
    let outside = tempdir().unwrap();
    fs::write(outside.path().join("file.txt"), "outside").unwrap();
    let junction = root.path().join("junction");
    let output = Command::new("powershell.exe")
        .args([
            "-NoProfile",
            "-NonInteractive",
            "-Command",
            "New-Item -ErrorAction Stop -ItemType Junction -Path $env:BC_TEST_JUNCTION -Target $env:BC_TEST_TARGET | Out-Null",
        ])
        .env("BC_TEST_JUNCTION", &junction)
        .env("BC_TEST_TARGET", outside.path())
        .output()
        .unwrap();
    assert!(
        output.status.success(),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
    let service = DocumentService::open(root.path()).unwrap();

    assert!(service.list_children(Path::new("junction")).is_err());
    assert!(
        service
            .read_document(Path::new("junction/file.txt"))
            .is_err()
    );
    assert_eq!(
        service
            .read_document(Path::new("file.txt:stream"))
            .unwrap_err()
            .kind(),
        io::ErrorKind::InvalidInput
    );
    assert_eq!(
        service
            .read_document(Path::new(r"prefix\C:other.txt"))
            .unwrap_err()
            .kind(),
        io::ErrorKind::InvalidInput
    );
    fs::remove_dir(junction).unwrap();
    assert!(outside.path().join("file.txt").is_file());
}

/// Writes over `b.ts` just before we do.
struct Neighbour(LocalFiles);

impl bc_engine::ProjectFiles for Neighbour {
    fn open_pdf(
        &self,
        _: PathBuf,
        _: PathBuf,
        _: Option<String>,
    ) -> BoxFuture<'static, anyhow::Result<bc_engine::pdf::PdfOpen>> {
        unreachable!()
    }
    fn all(&self, _: PathBuf) -> BoxFuture<'static, Result<Vec<String>>> {
        unreachable!()
    }
    fn list(
        &self,
        root: PathBuf,
        dir: PathBuf,
    ) -> BoxFuture<'static, Result<Vec<bc_engine::FileEntry>>> {
        self.0.list(root, dir)
    }
    fn change(
        &self,
        root: PathBuf,
        path: PathBuf,
        action: bc_engine::FileAction,
    ) -> BoxFuture<'static, Result<()>> {
        self.0.change(root, path, action)
    }
    fn changed(
        &self,
        root: PathBuf,
        path: PathBuf,
        bytes: u64,
        modified: Option<std::time::SystemTime>,
    ) -> BoxFuture<'static, Result<bool>> {
        self.0.changed(root, path, bytes, modified)
    }
    fn read(&self, root: PathBuf, path: PathBuf) -> BoxFuture<'static, Result<FileView>> {
        self.0.read(root, path)
    }
    fn write(
        &self,
        root: PathBuf,
        path: PathBuf,
        text: String,
        format: bc_engine::FileFormat,
        expected: Option<bc_engine::FileRevision>,
    ) -> BoxFuture<'static, Result<bc_engine::FileWrite>> {
        if path == Path::new("b.ts") {
            fs::write(root.join(&path), "theirs").unwrap();
        }
        self.0.write(root, path, text, format, expected)
    }
    fn git(&self, root: PathBuf) -> BoxFuture<'static, Result<Option<bc_engine::GitView>>> {
        self.0.git(root)
    }
    fn scratch(&self, thread: bc_core::ThreadId) -> Result<PathBuf> {
        self.0.scratch(thread)
    }
}

#[tokio::test]
async fn a_change_in_many_files_is_whole_or_none() {
    let dir = tempdir().unwrap();
    let root = dir.path().canonicalize().unwrap();
    let put = |name: &str, text: &str| fs::write(root.join(name), text).unwrap();
    let get = |name: &str| fs::read_to_string(root.join(name)).unwrap();
    let reset = || {
        put("a.ts", "\u{feff}area();\r\nżółw\r\n");
        put("b.ts", "area\n");
        put("c.ts", "area\n");
    };
    let change = |name: &str, old: &str, new: &str| Replacement {
        path: name.into(),
        old: old.into(),
        new: new.into(),
    };
    let changes = vec![
        change("a.ts", "area();\nżółw\n", "pole();\nżółw\n"),
        change("b.ts", "area\n", "pole\n"),
        change("c.ts", "area\n", "pole\n"),
    ];

    // The ends of lines and the mark at the beginning stay.
    reset();
    let files = LocalFiles;
    let done = replace_all(&files, root.clone(), changes.clone()).await;
    assert_eq!(done, Ok(()));
    assert_eq!(get("a.ts"), "\u{feff}pole();\r\nżółw\r\n");
    assert_eq!(
        (get("b.ts"), get("c.ts")),
        ("pole\n".into(), "pole\n".into())
    );

    // One file is not as it was shown: none is written.
    reset();
    put("c.ts", "other\n");
    let failed = replace_all(&files, root.clone(), changes.clone()).await;
    let failed = failed.unwrap_err();
    assert_eq!((failed.path, failed.error), ("c.ts".into(), None));
    assert_eq!(get("a.ts"), "\u{feff}area();\r\nżółw\r\n");

    // It changes at the last moment: the one before gets its text back.
    reset();
    let failed = replace_all(&Neighbour(files), root.clone(), changes).await;
    let failed = failed.unwrap_err();
    assert_eq!(failed.path, Path::new("b.ts"));
    assert!(failed.left.is_empty());
    assert_eq!(get("a.ts"), "\u{feff}area();\r\nżółw\r\n");
    assert_eq!(
        (get("b.ts"), get("c.ts")),
        ("theirs".into(), "area\n".into())
    );
}
