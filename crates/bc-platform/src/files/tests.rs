use super::*;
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
