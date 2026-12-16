//! Against a local HTTP server with archives made here. No network access.
use super::*;
use crate::updates::tests::{Route, Server};
use std::io::Cursor;
use zip::{ZipWriter, write::SimpleFileOptions};

type Entry<'a> = (&'a str, &'a [u8], u32);

fn archive(entries: &[Entry]) -> Vec<u8> {
    let mut writer = ZipWriter::new(Cursor::new(Vec::new()));
    for (name, bytes, mode) in entries {
        let options = SimpleFileOptions::default().unix_permissions(*mode);
        writer.start_file(*name, options).unwrap();
        writer.write_all(bytes).unwrap();
    }
    writer.finish().unwrap().into_inner()
}

/// Incompressible enough to arrive in several parts.
fn noise() -> Vec<u8> {
    let mut x = 1u32;
    (0..400_000)
        .map(|_| {
            x = x.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
            (x >> 24) as u8
        })
        .collect()
}

fn sum(bytes: &[u8]) -> &'static str {
    let hex: String = Sha256::digest(bytes)
        .iter()
        .map(|b| format!("{b:02x}"))
        .collect();
    hex.leak()
}

struct Trial {
    server: Server,
    release: Release,
    file: InstallFile,
    dir: tempfile::TempDir,
}

impl Trial {
    async fn new(body: &[u8]) -> Self {
        let server = Server::start().await;
        server.route("/kilo.zip", Route::ok(body));
        let release = Release {
            size: body.len() as u64,
            sha256: sum(body),
            ..kilo("kilo.zip", 0, "")
        };
        let file = InstallFile {
            url: format!("{}/kilo.zip", server.base),
            checksum: String::new(),
        };
        Self {
            server,
            release,
            file,
            dir: tempfile::tempdir().unwrap(),
        }
    }

    fn downloads(&self) -> PathBuf {
        self.dir.path().join("kilo.download")
    }

    fn staging(&self) -> PathBuf {
        self.dir.path().join("kilo.staging")
    }

    async fn run(&self) -> Result<Vec<InstallStage>> {
        let (_keep, cancel) = oneshot::channel();
        self.run_until(cancel).await
    }

    async fn run_until(&self, mut cancel: oneshot::Receiver<()>) -> Result<Vec<InstallStage>> {
        let (events, mut stages) = mpsc::channel(1000);
        fetch_and_unpack(
            &client::Http::new(true).unwrap(),
            "kilo",
            &self.release,
            &self.file,
            (&self.downloads(), &self.staging()),
            &events,
            &mut cancel,
        )
        .await?;
        let mut seen = Vec::new();
        while let Ok(InstallEvent::Stage(stage)) = stages.try_recv() {
            seen.push(stage);
        }
        Ok(seen)
    }

    async fn error(&self) -> String {
        format!("{:#}", self.run().await.unwrap_err())
    }
}

fn good() -> Vec<u8> {
    archive(&[
        (program("kilo").unwrap(), &noise(), 0o755),
        ("tree-sitter/tree-sitter.wasm", b"wasm", 0o644),
    ])
}

#[tokio::test]
async fn a_checked_archive_is_unpacked_with_a_receipt() {
    let trial = Trial::new(&good()).await;
    let stages = trial.run().await.unwrap();
    assert!(matches!(
        stages.first(),
        Some(InstallStage::Downloading { received: 0, .. })
    ));
    assert!(stages.ends_with(&[InstallStage::Verifying, InstallStage::Unpacking]));
    let root = trial.staging();
    let program = root.join(program("kilo").unwrap());
    assert_eq!(fs::read(&program).unwrap(), noise());
    assert_eq!(
        fs::read(root.join("tree-sitter/tree-sitter.wasm")).unwrap(),
        b"wasm"
    );
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let mode = fs::metadata(&program).unwrap().permissions().mode();
        assert_eq!(mode & 0o111, 0o111);
    }
    assert_eq!(installed_version(&root).as_deref(), Some("7.8.32"));
    assert!(!trial.downloads().exists());
}

#[tokio::test]
async fn a_wrong_file_is_deleted_before_unpacking_and_the_next_try_works() {
    let trial = Trial::new(&good()).await;
    let mut other = good();
    *other.last_mut().unwrap() ^= 1;
    trial.server.route("/kilo.zip", Route::ok(other));
    let error = trial.error().await;
    assert!(error.contains("checksum is different"), "{error}");
    assert!(!trial.staging().exists() && !trial.downloads().exists());

    trial.server.route("/kilo.zip", Route::ok(good()));
    trial.run().await.unwrap();
}

#[tokio::test]
async fn a_larger_file_than_announced_is_refused() {
    let trial = Trial::new(&good()).await;
    let larger = [good(), vec![0; 10]].concat();
    trial.server.route("/kilo.zip", Route::ok(larger));
    assert!(trial.error().await.contains("not the file the publisher"));
}

#[tokio::test]
async fn an_interrupted_download_continues() {
    let trial = Trial::new(&good()).await;
    let mut cut = Route::ok(good());
    cut.cut = Some(150_000);
    trial.server.route("/kilo.zip", cut);
    let error = trial.error().await;
    assert!(error.contains("Could not download kilo.zip"), "{error}");
    assert!(!trial.staging().exists());

    trial.server.route("/kilo.zip", Route::ok(good()));
    trial.run().await.unwrap();
    let hits = trial.server.hits("/kilo.zip");
    assert_eq!(hits.len(), 2);
    assert!(hits[1].as_deref().unwrap().starts_with("bytes="));
}

#[tokio::test]
async fn no_connection_and_a_missing_file_have_their_own_message() {
    let mut trial = Trial::new(&good()).await;
    trial.file.url = format!("{}/gone.zip", trial.server.base);
    assert!(trial.error().await.contains("HTTP 404"));
    // Nothing listens on this port.
    let free = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    let address = free.local_addr().unwrap();
    drop(free);
    trial.file.url = format!("http://{address}/kilo.zip");
    let error = trial.error().await;
    assert!(error.contains("Check the internet connection"), "{error}");
}

#[tokio::test]
async fn cancelling_removes_everything() {
    let trial = Trial::new(&good()).await;
    let (cancel, cancelled) = oneshot::channel();
    cancel.send(()).unwrap();
    let error = trial.run_until(cancelled).await.unwrap_err();
    assert_eq!(error.to_string(), "Installation cancelled.");
    assert!(!trial.downloads().exists());
}

#[test]
fn a_full_disk_is_named() {
    let file = kilo("kilo.zip", 0, "").file();
    let full = UpdateError::Storage(ErrorKind::StorageFull.to_string());
    for error in [
        explain(full, &file),
        io_error(ErrorKind::StorageFull.into()),
        zip_error(ZipError::Io(ErrorKind::StorageFull.into())),
    ] {
        assert!(error.to_string().contains("not enough disk space"));
    }
}

#[tokio::test]
async fn entries_outside_the_folder_links_and_missing_programs_are_refused() {
    let program = program("kilo").unwrap();
    for (entries, expected) in [
        (
            vec![(program, b"x".as_slice(), 0o755), ("../out", b"x", 0o644)],
            "unexpected entry",
        ),
        (
            vec![("/tmp/out", b"x".as_slice(), 0o644)],
            "unexpected entry",
        ),
        (vec![("C:/out", b"x".as_slice(), 0o644)], "unexpected entry"),
        (
            vec![("a\\..\\out", b"x".as_slice(), 0o644)],
            "unexpected entry",
        ),
        (vec![("readme", b"x".as_slice(), 0o644)], "does not contain"),
    ] {
        let trial = Trial::new(&archive(&entries)).await;
        let error = trial.error().await;
        assert!(error.contains(expected), "{error}");
        assert!(!trial.dir.path().join("out").exists());
    }
    let mut writer = ZipWriter::new(Cursor::new(Vec::new()));
    let options = SimpleFileOptions::default();
    writer.add_symlink(program, "/bin/sh", options).unwrap();
    let trial = Trial::new(&writer.finish().unwrap().into_inner()).await;
    assert!(trial.error().await.contains("unexpected entry"));
}

#[test]
fn every_computer_has_one_pinned_file_of_the_npm_version() {
    let mut sums = std::collections::HashSet::new();
    for id in ["claude", "kilo"] {
        let package = match id {
            "claude" => include_str!("../../../scripts/agents/claude/package.json"),
            _ => include_str!("../../../scripts/agents/kilo/package.json"),
        };
        for os in ["macos", "windows"] {
            for (arch, avx2) in [("aarch64", false), ("x86_64", true), ("x86_64", false)] {
                let release = pinned(id, os, arch, avx2).unwrap();
                // The Linux packages and the reviewed API key handling follow it.
                assert!(package.contains(&format!("\"{}\"", release.version)));
                assert!(release.size > 50_000_000 && release.sha256.len() == 64);
                let file = release.file();
                assert!(file.url.starts_with("https://github.com/"), "{}", file.url);
                assert_eq!(file.name(), release.archive);
                sums.insert(release.sha256);
            }
        }
    }
    // Claude has one file for both kinds of x86-64.
    assert_eq!(sums.len(), 4 + 6);
    assert_eq!(pinned("codex", "macos", "aarch64", false), None);
}

fn package(entries: &[(&str, &[u8], tar::EntryType, u32)]) -> Vec<u8> {
    let gzip = flate2::write::GzEncoder::new(Vec::new(), flate2::Compression::fast());
    let mut writer = tar::Builder::new(gzip);
    for (name, bytes, kind, mode) in entries {
        let mut header = tar::Header::new_gnu();
        // `set_path` refuses the names this test is about.
        header.as_old_mut().name[..name.len()].copy_from_slice(name.as_bytes());
        header.set_entry_type(*kind);
        header.set_size(bytes.len() as u64);
        header.set_mode(*mode);
        header.set_cksum();
        writer.append(&header, *bytes).unwrap();
    }
    writer.into_inner().unwrap().finish().unwrap()
}

#[test]
fn an_npm_package_is_unpacked_without_its_outer_folder() {
    use tar::EntryType::{Regular, Symlink};
    let dir = tempfile::tempdir().unwrap();
    let archive = dir.path().join("7.0.2-typescript.tgz.part");
    let target = dir.path().join("typescript");
    let program = format!("package/{}", program("typescript").unwrap());
    let stop = AtomicBool::new(false);
    let good = package(&[
        (&program, b"program", Regular, 0o755),
        ("package/lib/lib.d.ts", b"types", Regular, 0o644),
    ]);
    fs::write(&archive, good).unwrap();
    unpack(&archive, &target, &stop).unwrap();
    assert_eq!(fs::read(target.join("lib/lib.d.ts")).unwrap(), b"types");
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let mode = |name| {
            fs::metadata(target.join(name))
                .unwrap()
                .permissions()
                .mode()
        };
        assert_eq!(mode("lib/tsc") & 0o111, 0o111);
        assert_eq!(mode("lib/lib.d.ts") & 0o111, 0);
    }

    for (name, kind) in [
        ("package/../../evil", Regular),
        ("/package/evil", Regular),
        ("evil", Regular),
        ("package/link", Symlink),
    ] {
        fs::write(&archive, package(&[(name, b"", kind, 0o644)])).unwrap();
        let error = unpack(&archive, &target, &stop).unwrap_err().to_string();
        assert!(error.contains("unexpected entry"), "{name}: {error}");
        assert!(!dir.path().join("evil").exists());
    }
    stop.store(true, Ordering::Relaxed);
    fs::write(&archive, package(&[("package/a", b"a", Regular, 0o644)])).unwrap();
    assert!(unpack(&archive, &target, &stop).is_err());
}
