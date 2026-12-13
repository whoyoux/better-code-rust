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
