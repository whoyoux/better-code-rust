//! Against a local HTTP server with keys generated here. No network access.
use super::*;
use bc_engine::UpdatePhase;
use ring::signature::{Ed25519KeyPair, KeyPair};
use serde_json::json;
use std::fs;
use std::path::Path;
use std::{
    collections::HashMap,
    sync::{Arc, Mutex},
    time::Duration,
};
use tokio::{
    io::{AsyncReadExt, AsyncWriteExt},
    net::TcpListener,
};

const TRIPLE: &str = "x86_64-pc-windows-msvc";
const PACKAGE: &str = "better-code-0.3.0-x86_64-pc-windows-msvc.zip";
const NUPKG: &str = "better-code-0.3.0-x86_64-pc-windows-msvc-full.nupkg";
const INDEX: &str = "releases.x86_64-pc-windows-msvc.json";

#[derive(Clone)]
pub(crate) struct Route {
    status: u16,
    headers: Vec<(&'static str, String)>,
    body: Vec<u8>,
    /// Close the connection after this many body bytes.
    pub(crate) cut: Option<usize>,
}

impl Route {
    pub(crate) fn ok(body: impl Into<Vec<u8>>) -> Self {
        Self {
            status: 200,
            headers: Vec::new(),
            body: body.into(),
            cut: None,
        }
    }
}

/// A request path and its Range header.
type Hit = (String, Option<String>);

#[derive(Clone, Default)]
pub(crate) struct Server {
    pub(crate) base: String,
    routes: Arc<Mutex<HashMap<String, Route>>>,
    /// Each request's path and Range header.
    hits: Arc<Mutex<Vec<Hit>>>,
}

impl Server {
    pub(crate) async fn start() -> Self {
        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let server = Self {
            base: format!("http://{}", listener.local_addr().unwrap()),
            ..Self::default()
        };
        let state = server.clone();
        tokio::spawn(async move {
            while let Ok((stream, _)) = listener.accept().await {
                tokio::spawn(state.clone().serve(stream));
            }
        });
        server
    }

    pub(crate) fn route(&self, path: &str, route: Route) {
        self.routes.lock().unwrap().insert(path.into(), route);
    }

    pub(crate) fn hits(&self, path: &str) -> Vec<Option<String>> {
        let hits = self.hits.lock().unwrap();
        hits.iter()
            .filter(|(p, _)| p == path)
            .map(|(_, r)| r.clone())
            .collect()
    }

    async fn serve(self, mut stream: tokio::net::TcpStream) {
        let mut request = Vec::new();
        let mut buffer = [0; 4096];
        while !request.windows(4).any(|w| w == b"\r\n\r\n") {
            match stream.read(&mut buffer).await {
                Ok(0) | Err(_) => return,
                Ok(n) => request.extend_from_slice(&buffer[..n]),
            }
        }
        let request = String::from_utf8_lossy(&request).into_owned();
        let path = request.split(' ').nth(1).unwrap_or_default().to_owned();
        let range = request.lines().find_map(|line| {
            let (name, value) = line.split_once(':')?;
            name.eq_ignore_ascii_case("range")
                .then(|| value.trim().to_owned())
        });
        self.hits
            .lock()
            .unwrap()
            .push((path.clone(), range.clone()));
        let route = self.routes.lock().unwrap().get(&path).cloned();
        let mut route = route.unwrap_or(Route {
            status: 404,
            ..Route::ok("missing")
        });
        let start = range
            .as_deref()
            .and_then(|r| r.strip_prefix("bytes="))
            .and_then(|r| r.strip_suffix('-'))
            .and_then(|r| r.parse::<usize>().ok());
        if let (200, Some(start)) = (route.status, start) {
            let len = route.body.len();
            if start < len {
                route.status = 206;
                route
                    .headers
                    .push(("content-range", format!("bytes {start}-{}/{len}", len - 1)));
                route.body.drain(..start);
            } else {
                route = Route {
                    status: 416,
                    ..Route::ok("")
                };
            }
        }
        let mut head = format!(
            "HTTP/1.1 {} X\r\ncontent-length: {}\r\nconnection: close\r\n",
            route.status,
            route.body.len()
        );
        for (name, value) in &route.headers {
            head.push_str(&format!("{name}: {value}\r\n"));
        }
        head.push_str("\r\n");
        let body = &route.body[..route.cut.unwrap_or(route.body.len()).min(route.body.len())];
        let _ = stream.write_all(head.as_bytes()).await;
        let _ = stream.write_all(body).await;
        let _ = stream.shutdown().await;
    }
}

fn key(seed: u8) -> Ed25519KeyPair {
    Ed25519KeyPair::from_seed_unchecked(&[seed; 32]).unwrap()
}

fn public(key: &Ed25519KeyPair) -> [u8; 32] {
    key.public_key().as_ref().try_into().unwrap()
}

fn sha256(bytes: &[u8]) -> String {
    hex::encode(ring::digest::digest(&ring::digest::SHA256, bytes))
}

fn package_bytes() -> Vec<u8> {
    (0..300_000u32).map(|i| (i % 251) as u8).collect()
}

/// A published release as `release.yml` and `cargo xtask update-manifest` make it.
struct Published {
    tag: String,
    draft: bool,
    prerelease: bool,
    triple: String,
    package: Vec<u8>,
    signed_size: Option<u64>,
    /// A Velopack package with its index instead of an archive.
    velopack: bool,
}

impl Default for Published {
    fn default() -> Self {
        Self {
            tag: "v0.3.0".into(),
            draft: false,
            prerelease: false,
            triple: TRIPLE.into(),
            package: package_bytes(),
            signed_size: None,
            velopack: false,
        }
    }
}

impl Published {
    fn velopack() -> Self {
        Self {
            velopack: true,
            ..Self::default()
        }
    }

    fn package_name(&self) -> &'static str {
        if self.velopack { NUPKG } else { PACKAGE }
    }

    /// `releases.{channel}.json` as `vpk pack` writes it.
    fn index(&self) -> Vec<u8> {
        serde_json::to_vec(&json!({"Assets": [{
            "PackageId": "better-code",
            "Version": self.tag.trim_start_matches('v'),
            "Type": "Full",
            "FileName": NUPKG,
            "SHA1": "",
            "SHA256": sha256(&self.package).to_uppercase(),
            "Size": self.package.len(),
        }]}))
        .unwrap()
    }

    fn manifest(&self) -> Vec<u8> {
        let size = self.signed_size.unwrap_or(self.package.len() as u64);
        let mut platform = json!({
            "target": { "triple": self.triple, "installation": "archive" },
            "package": { "name": self.package_name(), "size": size, "sha256": sha256(&self.package) },
        });
        if self.velopack {
            let index = self.index();
            platform["target"]["installation"] = "velopack".into();
            platform["index"] =
                json!({ "name": INDEX, "size": index.len(), "sha256": sha256(&index) });
        }
        let mut bytes = serde_json::to_vec_pretty(&json!({
            "schema": 1,
            "product": bc_update::PRODUCT,
            "version": self.tag.trim_start_matches('v'),
            "channel": "stable",
            "tag": self.tag,
            "platforms": [platform],
        }))
        .unwrap();
        bytes.push(b'\n');
        bytes
    }

    fn install(&self, server: &Server, manifest: &[u8], signature: &[u8]) {
        let size = self.signed_size.unwrap_or(self.package.len() as u64);
        let asset = |name: &str, size: usize| {
            json!({
                "name": name,
                "size": size,
                "browser_download_url": format!("{}/download/{name}", server.base),
            })
        };
        let mut release = json!({
            "tag_name": self.tag,
            "draft": self.draft,
            "prerelease": self.prerelease,
            "body": "Poprawki.",
            "assets": [
                asset(self.package_name(), size as usize),
                asset("update-v1.json", manifest.len()),
                asset("update-v1.json.sig", signature.len()),
            ],
        });
        if self.velopack {
            let index = self.index();
            release["assets"]
                .as_array_mut()
                .unwrap()
                .push(asset(INDEX, index.len()));
            server.route(&format!("/download/{INDEX}"), Route::ok(index));
        }
        server.route(
            "/releases/latest",
            Route::ok(serde_json::to_vec(&release).unwrap()),
        );
        server.route("/download/update-v1.json", Route::ok(manifest));
        server.route("/download/update-v1.json.sig", Route::ok(signature));
        server.route(
            &format!("/download/{}", self.package_name()),
            Route::ok(self.package.clone()),
        );
    }

    /// Signed with the trusted test key.
    fn publish(&self, server: &Server) {
        let manifest = self.manifest();
        let signature = key(1).sign(&manifest);
        self.install(server, &manifest, signature.as_ref());
    }
}

struct Fixture {
    server: Server,
    dir: tempfile::TempDir,
}

impl Fixture {
    async fn new() -> Self {
        Self {
            server: Server::start().await,
            dir: tempfile::tempdir().unwrap(),
        }
    }

    fn directory(&self) -> PathBuf {
        self.dir.path().join("data/updates")
    }

    fn config(&self, installation: &str) -> UpdateConfig {
        UpdateConfig {
            installed: Version::new(0, 2, 1),
            trusted_keys: vec![public(&key(1))],
            target: Target {
                triple: TRIPLE.into(),
                installation: installation.into(),
            },
            directory: self.directory(),
            releases_url: format!("{}/releases/latest", self.server.base),
            allow_loopback_http: true,
        }
    }

    fn source(&self) -> GitHubSource {
        GitHubSource::new(self.config(ARCHIVE_INSTALLATION))
    }

    fn velopack_source(&self) -> GitHubSource {
        GitHubSource::new(self.config(VELOPACK_INSTALLATION))
    }

    fn ready_file(&self) -> PathBuf {
        self.directory().join("v0.3.0").join(PACKAGE)
    }

    fn partial_file(&self) -> PathBuf {
        self.directory()
            .join("v0.3.0")
            .join(format!("{PACKAGE}.part"))
    }
}

async fn download(source: &GitHubSource) -> Result<Option<PathBuf>, UpdateError> {
    let Some(offer) = source.check().await? else {
        return Ok(None);
    };
    let events = Mutex::new(Vec::new());
    let record = |event: DownloadEvent| events.lock().unwrap().push(event);
    let path = source.download(&offer, &record).await?;
    let events = events.into_inner().unwrap();
    // Verification is always the last step before a file is reported ready.
    assert_eq!(events.last(), Some(&DownloadEvent::Verifying));
    Ok(Some(path))
}

#[tokio::test]
async fn valid_manifest_and_package_become_ready() {
    let fixture = Fixture::new().await;
    Published::default().publish(&fixture.server);
    let source = fixture.source();
    let offer = source.check().await.unwrap().unwrap();
    let summary = source.summary(&offer);
    assert_eq!(summary.version, "0.3.0");
    assert_eq!(summary.size, package_bytes().len() as u64);
    assert_eq!(summary.notes, "Poprawki.");

    let path = download(&source).await.unwrap().unwrap();
    assert_eq!(path, fixture.ready_file());
    assert_eq!(fs::read(&path).unwrap(), package_bytes());
    assert!(!fixture.partial_file().exists());
    // The signed manifest stays next to the package for the installer.
    let folder = path.parent().unwrap();
    assert_eq!(
        fs::read(folder.join("update-v1.json")).unwrap(),
        Published::default().manifest()
    );
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let mode = fs::metadata(fixture.directory())
            .unwrap()
            .permissions()
            .mode();
        assert_eq!(mode & 0o777, 0o700);
    }

    // A complete file on disk is verified again, not trusted.
    fs::write(&path, b"replaced").unwrap();
    let again = download(&source).await.unwrap().unwrap();
    assert_eq!(fs::read(again).unwrap(), package_bytes());
}

#[tokio::test]
async fn the_coordinator_reaches_ready_with_the_real_source() {
    let fixture = Fixture::new().await;
    Published::default().publish(&fixture.server);
    let schedule = Schedule {
        first_check: Duration::from_millis(10),
        ..Schedule::default()
    };
    let updates = Updates::start(
        fixture.source(),
        UpdateMode::Automatic,
        schedule,
        &tokio::runtime::Handle::current(),
    );
    let mut watcher = updates.subscribe();
    let phase = tokio::time::timeout(Duration::from_secs(20), async {
        loop {
            let phase = watcher.borrow_and_update().phase.clone();
            if matches!(phase, UpdatePhase::Ready(_) | UpdatePhase::Failed { .. }) {
                return phase;
            }
            watcher.changed().await.unwrap();
        }
    })
    .await
    .unwrap();
    let UpdatePhase::Ready(ready) = phase else {
        panic!("{phase:?}")
    };
    assert_eq!(ready.package, fixture.ready_file());
}

#[tokio::test]
async fn changed_manifest_bad_signature_or_other_key_block_ready() {
    let published = Published::default();
    let manifest = published.manifest();
    let mut changed = manifest.clone();
    let at = changed.iter().position(|&b| b == b'3').unwrap();
    changed[at] = b'4';
    let good = key(1).sign(&manifest);
    let other = key(2).sign(&manifest);
    let mut flipped = good.as_ref().to_vec();
    flipped[5] ^= 1;
    for (bytes, signature) in [
        (changed.as_slice(), good.as_ref()),
        (manifest.as_slice(), flipped.as_slice()),
        (manifest.as_slice(), other.as_ref()),
        (manifest.as_slice(), &[0; 64][..]),
        (manifest.as_slice(), &good.as_ref()[..63]),
    ] {
        let fixture = Fixture::new().await;
        published.install(&fixture.server, bytes, signature);
        let error = fixture.source().check().await.err();
        assert!(
            matches!(error, Some(UpdateError::Verification(_))),
            "{error:?}"
        );
        assert!(
            fixture
                .server
                .hits(&format!("/download/{PACKAGE}"))
                .is_empty()
        );
        assert!(!fixture.ready_file().exists());
    }
}

#[tokio::test]
async fn other_platform_older_versions_and_prereleases_are_not_offered() {
    for (published, fetches_manifest) in [
        (
            Published {
                triple: "aarch64-apple-darwin".into(),
                ..Published::default()
            },
            true,
        ),
        (
            Published {
                tag: "v0.2.1".into(),
                ..Published::default()
            },
            false,
        ),
        (
            Published {
                tag: "v0.2.0".into(),
                ..Published::default()
            },
            false,
        ),
        (
            Published {
                tag: "v0.3.0-rc.1".into(),
                ..Published::default()
            },
            false,
        ),
        (
            Published {
                prerelease: true,
                ..Published::default()
            },
            false,
        ),
        (
            Published {
                draft: true,
                ..Published::default()
            },
            false,
        ),
    ] {
        let fixture = Fixture::new().await;
        published.publish(&fixture.server);
        assert!(download(&fixture.source()).await.unwrap().is_none());
        assert_eq!(
            fixture.server.hits("/download/update-v1.json").len(),
            usize::from(fetches_manifest)
        );
        assert!(!fixture.ready_file().exists());
    }

    // A release published without the signing secret is not an update.
    let fixture = Fixture::new().await;
    Published::default().publish(&fixture.server);
    fixture
        .server
        .routes
        .lock()
        .unwrap()
        .remove("/download/update-v1.json.sig");
    let release = fixture.server.routes.lock().unwrap()["/releases/latest"].clone();
    let mut value: Value = serde_json::from_slice(&release.body).unwrap();
    value["assets"].as_array_mut().unwrap().truncate(2);
    fixture.server.route(
        "/releases/latest",
        Route::ok(serde_json::to_vec(&value).unwrap()),
    );
    assert!(download(&fixture.source()).await.unwrap().is_none());
}

#[tokio::test]
async fn changed_truncated_or_oversized_packages_never_become_ready() {
    let route = format!("/download/{PACKAGE}");
    let mut changed = package_bytes();
    changed[1000] ^= 1;
    let mut longer = package_bytes();
    longer.extend_from_slice(b"extra");
    let short = package_bytes()[..1000].to_vec();
    for (served, expect_verification) in [(changed, true), (longer, true), (short, false)] {
        let fixture = Fixture::new().await;
        Published::default().publish(&fixture.server);
        fixture.server.route(&route, Route::ok(served));
        let error = download(&fixture.source()).await.unwrap_err();
        assert_eq!(
            matches!(error, UpdateError::Verification(_)),
            expect_verification,
            "{error:?}"
        );
        assert!(!fixture.ready_file().exists());
    }

    // The signed size limits the download even if GitHub lists a larger file.
    let fixture = Fixture::new().await;
    let published = Published {
        signed_size: Some(1000),
        ..Published::default()
    };
    published.publish(&fixture.server);
    let error = download(&fixture.source()).await.unwrap_err();
    assert!(matches!(error, UpdateError::Verification(_)), "{error:?}");
    assert!(!fixture.ready_file().exists());
    assert!(!fixture.partial_file().exists());
}

#[tokio::test]
async fn interrupted_downloads_resume_and_are_verified_as_a_whole() {
    let fixture = Fixture::new().await;
    Published::default().publish(&fixture.server);
    let route = format!("/download/{PACKAGE}");
    fixture.server.route(
        &route,
        Route {
            cut: Some(100_000),
            ..Route::ok(package_bytes())
        },
    );
    let source = fixture.source();
    let error = download(&source).await.unwrap_err();
    assert!(matches!(error, UpdateError::Network(_)), "{error:?}");
    assert!(!fixture.ready_file().exists());
    let kept = fs::metadata(fixture.partial_file()).unwrap().len();
    assert!(kept > 0 && kept <= 100_000);

    fixture.server.route(&route, Route::ok(package_bytes()));
    let path = download(&source).await.unwrap().unwrap();
    assert_eq!(fs::read(path).unwrap(), package_bytes());
    assert_eq!(
        fixture.server.hits(&route).last().unwrap().as_deref(),
        Some(format!("bytes={kept}-").as_str())
    );

    // A corrupted partial file is caught by the hash of the whole file.
    let fixture = Fixture::new().await;
    Published::default().publish(&fixture.server);
    fs::create_dir_all(fixture.partial_file().parent().unwrap()).unwrap();
    fs::write(fixture.partial_file(), vec![0xff; 5000]).unwrap();
    let error = download(&fixture.source()).await.unwrap_err();
    assert!(matches!(error, UpdateError::Verification(_)), "{error:?}");
    assert!(!fixture.partial_file().exists());
    assert!(!fixture.ready_file().exists());
    // The next attempt starts again from zero.
    let path = download(&fixture.source()).await.unwrap().unwrap();
    assert_eq!(fs::read(path).unwrap(), package_bytes());
}

#[tokio::test]
async fn rate_limits_report_when_to_retry() {
    let fixture = Fixture::new().await;
    let limited = |status, headers: Vec<(&'static str, String)>| Route {
        status,
        headers,
        ..Route::ok("{}")
    };
    for (route, expected) in [
        (
            limited(429, vec![("retry-after", "120".into())]),
            Some(Duration::from_secs(120)),
        ),
        (
            limited(403, vec![("retry-after", "30".into())]),
            Some(Duration::from_secs(30)),
        ),
        (
            limited(403, vec![("x-ratelimit-remaining", "0".into())]),
            None,
        ),
    ] {
        fixture.server.route("/releases/latest", route);
        assert_eq!(
            fixture.source().check().await.err(),
            Some(UpdateError::RateLimited {
                retry_after: expected
            })
        );
    }
    let reset = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap()
        .as_secs()
        + 600;
    fixture.server.route(
        "/releases/latest",
        limited(
            403,
            vec![
                ("x-ratelimit-remaining", "0".into()),
                ("x-ratelimit-reset", reset.to_string()),
            ],
        ),
    );
    let Some(UpdateError::RateLimited {
        retry_after: Some(wait),
    }) = fixture.source().check().await.err()
    else {
        panic!("expected a rate limit");
    };
    assert!(wait > Duration::from_secs(590) && wait <= Duration::from_secs(600));

    // Any other 403 or a server error is an ordinary network failure.
    fixture
        .server
        .route("/releases/latest", limited(403, Vec::new()));
    assert!(matches!(
        fixture.source().check().await,
        Err(UpdateError::Network(_))
    ));
    fixture
        .server
        .route("/releases/latest", limited(404, Vec::new()));
    assert!(matches!(fixture.source().check().await, Ok(None)));
}

#[tokio::test]
async fn redirects_are_followed_but_plain_http_is_refused_in_production() {
    let fixture = Fixture::new().await;
    Published::default().publish(&fixture.server);
    let route = format!("/download/{PACKAGE}");
    let stored = fixture.server.routes.lock().unwrap()[&route].clone();
    fixture.server.route("/cdn/package", stored);
    fixture.server.route(
        &route,
        Route {
            status: 302,
            headers: vec![("location", "/cdn/package".into())],
            ..Route::ok("")
        },
    );
    assert!(download(&fixture.source()).await.unwrap().is_some());

    let mut source = fixture.source();
    source.config.allow_loopback_http = false;
    let error = source.check().await.unwrap_err();
    assert!(matches!(error, UpdateError::Network(ref m) if m.contains("HTTPS")));
    assert!(fixture.server.hits("/releases/latest").len() <= 1);

    // Loopback HTTP is the only exception even in tests.
    let mut remote = fixture.source();
    remote.config.releases_url = "http://example.invalid/releases/latest".into();
    assert!(matches!(
        remote.check().await,
        Err(UpdateError::Network(ref m)) if m.contains("HTTPS")
    ));
}

#[test]
fn only_packaged_builds_check_the_stable_channel_with_the_pinned_key() {
    assert!(!PRODUCTION_KEYS.is_empty());
    assert!(current_target().is_some_and(|t| t.installation == ARCHIVE_INSTALLATION));
    if !is_packaged_build() {
        // Plain `cargo test`: Cargo builds never download anything.
        let expected = DisabledReason::DevelopmentBuild;
        assert_eq!(source_for_this_build("0.2.1").err(), Some(expected));
        let runtime = tokio::runtime::Builder::new_current_thread()
            .build()
            .unwrap();
        let updates = start("0.2.1", UpdateMode::Automatic, runtime.handle());
        assert_eq!(updates.state().phase, UpdatePhase::Disabled(expected));
        return;
    }
    // `cargo xtask release` runs the tests with the release marker. Check the
    // configuration only: `start` would ask GitHub for real.
    let config = production_config("0.2.1").unwrap();
    assert_eq!(config.trusted_keys, PRODUCTION_KEYS);
    assert_eq!(config.releases_url, RELEASES_URL);
    assert!(!config.allow_loopback_http);
    assert_eq!(config.installed, Version::new(0, 2, 1));
    assert!(config.directory.ends_with("updates"));
    assert_eq!(
        production_config("not a version").err(),
        Some(DisabledReason::DevelopmentBuild)
    );
}

/// A Velopack release downloaded and ready, as the installer finds it.
async fn velopack_ready(fixture: &Fixture) -> bc_engine::ReadyUpdate {
    Published::velopack().publish(&fixture.server);
    let source = fixture.velopack_source();
    let offer = source.check().await.unwrap().unwrap();
    let package = source.download(&offer, &|_| {}).await.unwrap();
    bc_engine::ReadyUpdate {
        summary: source.summary(&offer),
        package,
    }
}

#[tokio::test]
async fn velopack_releases_download_the_signed_index_next_to_the_package() {
    let fixture = Fixture::new().await;
    let ready = velopack_ready(&fixture).await;
    let folder = fixture.directory().join("v0.3.0");
    assert_eq!(ready.package, folder.join(NUPKG));
    assert_eq!(
        fs::read(folder.join(INDEX)).unwrap(),
        Published::velopack().index()
    );
    // The installer's check from disk accepts exactly these files.
    let expected = fixture.config(VELOPACK_INSTALLATION).expected();
    let checked = installer::check(&ready, &expected).unwrap();
    assert_eq!(checked.channel, TRIPLE);
    assert_eq!(checked.folder, folder);
    assert_eq!(checked.package, ready.package);
}

#[tokio::test]
async fn a_changed_index_on_the_server_blocks_the_download() {
    let fixture = Fixture::new().await;
    let published = Published::velopack();
    published.publish(&fixture.server);
    let mut index: Value = serde_json::from_slice(&published.index()).unwrap();
    index["Assets"][0]["Version"] = "9.0.0".into();
    fixture.server.route(
        &format!("/download/{INDEX}"),
        Route::ok(serde_json::to_vec(&index).unwrap()),
    );
    let source = fixture.velopack_source();
    let offer = source.check().await.unwrap().unwrap();
    let error = source.download(&offer, &|_| {}).await.unwrap_err();
    assert!(matches!(error, UpdateError::Verification(_)), "{error:?}");
    assert!(!fixture.directory().join("v0.3.0").join(NUPKG).exists());
    assert!(
        fixture
            .server
            .hits(&format!("/download/{NUPKG}"))
            .is_empty()
    );
}

#[tokio::test]
async fn files_changed_after_the_download_block_the_installer() {
    type Edit = fn(&Path);
    let edits: [(&str, Edit); 7] = [
        ("package", |folder| {
            let mut bytes = fs::read(folder.join(NUPKG)).unwrap();
            bytes[10] ^= 1;
            fs::write(folder.join(NUPKG), bytes).unwrap();
        }),
        ("package removed", |folder| {
            fs::remove_file(folder.join(NUPKG)).unwrap()
        }),
        ("index", |folder| {
            let text = fs::read_to_string(folder.join(INDEX)).unwrap();
            fs::write(folder.join(INDEX), text.replace("0.3.0", "0.3.1")).unwrap();
        }),
        ("index removed", |folder| {
            fs::remove_file(folder.join(INDEX)).unwrap()
        }),
        ("manifest", |folder| {
            let path = folder.join("update-v1.json");
            let text = fs::read_to_string(&path).unwrap();
            fs::write(path, text.replace("\"stable\"", "\"stable\" ")).unwrap();
        }),
        ("signature", |folder| {
            let path = folder.join("update-v1.json.sig");
            let mut bytes = fs::read(&path).unwrap();
            bytes[0] ^= 1;
            fs::write(path, bytes).unwrap();
        }),
        ("index replaced by a folder", |folder| {
            fs::remove_file(folder.join(INDEX)).unwrap();
            fs::create_dir(folder.join(INDEX)).unwrap();
        }),
    ];
    for (name, edit) in edits {
        let fixture = Fixture::new().await;
        let ready = velopack_ready(&fixture).await;
        let expected = fixture.config(VELOPACK_INSTALLATION).expected();
        assert!(installer::check(&ready, &expected).is_ok());
        edit(&fixture.directory().join("v0.3.0"));
        let error = installer::check(&ready, &expected).unwrap_err();
        assert!(
            matches!(error, UpdateError::Verification(_)),
            "{name}: {error:?}"
        );
    }

    // Another key, version or target, or a package outside the folder.
    let fixture = Fixture::new().await;
    let ready = velopack_ready(&fixture).await;
    let expected = fixture.config(VELOPACK_INSTALLATION).expected();
    let mut other_key = expected.clone();
    other_key.trusted_keys = vec![public(&key(2))];
    let mut newer = expected.clone();
    newer.installed = Version::new(0, 3, 0);
    let mut archive = expected.clone();
    archive.target.installation = ARCHIVE_INSTALLATION.into();
    for expected in [other_key, newer, archive] {
        assert!(installer::check(&ready, &expected).is_err());
    }
    let mut moved = ready.clone();
    moved.package = fixture.dir.path().join(NUPKG);
    fs::copy(&ready.package, &moved.package).unwrap();
    assert!(installer::check(&moved, &expected).is_err());
    let mut renamed = ready.clone();
    renamed.summary.version = "0.3.1".into();
    assert!(installer::check(&renamed, &expected).is_err());
}

#[test]
fn the_install_folder_never_contains_the_data_folder() {
    // Removing a Velopack installation deletes %LocalAppData%\<pack id>.
    // The data lives in %LocalAppData%\BetterCode\data (see data_dir).
    assert!(!bc_update::VELOPACK_PACK_ID.eq_ignore_ascii_case("BetterCode"));
    if !cfg!(windows) || std::env::var_os("BETTER_CODE_DATA_DIR").is_some() {
        return;
    }
    let data = crate::data_dir().unwrap();
    let local = directories::BaseDirs::new()
        .unwrap()
        .data_local_dir()
        .to_owned();
    let install = local.join(bc_update::VELOPACK_PACK_ID);
    let lower = |p: &Path| p.to_string_lossy().to_lowercase();
    assert!(!lower(&data).starts_with(&lower(&install)));
}

/// Stage N from a signed release by tag, then simulate an offline N+1.
async fn staged_recovery(fixture: &Fixture) -> installer::Expected {
    let mut config = fixture.config(VELOPACK_INSTALLATION);
    config.installed = Version::new(0, 3, 0);
    Published::velopack().publish(&fixture.server);
    {
        let mut routes = fixture.server.routes.lock().unwrap();
        let release = routes.remove("/releases/latest").unwrap();
        routes.insert("/releases/tags/v0.3.0".into(), release);
    }
    recovery::cache_previous(&config).await.unwrap();
    let data = fixture.dir.path().join("data");
    fs::write(data.join("state.db"), b"last completed turn").unwrap();
    let next = Version::new(0, 4, 0);
    recovery::stage(&config.expected(), &next).unwrap();
    fixture.server.routes.lock().unwrap().clear();
    config.installed = next;
    config.expected()
}

fn trial(data: &Path, expected: &installer::Expected) -> Confirmation {
    let StartupAction::Continue {
        confirmation: Some(token),
        ..
    } = recovery::begin(data, expected, |_| panic!("unexpected downgrade")).unwrap()
    else {
        panic!("expected trial start")
    };
    token
}

#[tokio::test]
async fn two_failed_starts_restore_the_signed_package_offline_and_block_it_from_repeating() {
    let fixture = Fixture::new().await;
    let mut expected = staged_recovery(&fixture).await;
    let data = fixture.dir.path().join("data");
    let failed = |version| recovery::failed_start(&data, version);
    assert_eq!(failed("0.4.0"), None);
    drop(trial(&data, &expected));
    assert_eq!(failed("0.4.0"), Some(recovery::failure_message("0.4.0", 1)));
    assert_eq!(failed("0.3.0"), None);
    fs::write(data.join("update-trial.db"), b"incompatible migration").unwrap();
    drop(trial(&data, &expected));
    assert_eq!(failed("0.4.0"), Some(recovery::failure_message("0.4.0", 2)));
    let mut launched = false;
    let action = recovery::begin(&data, &expected, |checked| {
        assert_eq!(checked.verified.version(), &Version::new(0, 3, 0));
        assert_eq!(fs::read(&checked.package)?, package_bytes());
        assert_eq!(fs::read(data.join("state.db"))?, b"last completed turn");
        launched = true;
        Ok(())
    })
    .unwrap();
    assert!(launched && matches!(action, StartupAction::Restarting));
    assert!(recovery::blocked(&expected.directory, &expected.installed).unwrap());
    expected.installed = Version::new(0, 3, 0);
    assert!(matches!(
        recovery::begin(&data, &expected, |_| panic!()).unwrap(),
        StartupAction::Continue {
            confirmation: None,
            warning: Some(_)
        }
    ));
    assert!(!data.join("recovery/attempt.json").exists());
    Published {
        tag: "v0.4.0".into(),
        ..Published::velopack()
    }
    .publish(&fixture.server);
    let source = fixture.velopack_source();
    assert!(source.check().await.unwrap().is_none());
}

#[tokio::test]
async fn rollback_refuses_changed_user_data_or_replaced_package() {
    let fixture = Fixture::new().await;
    let expected = staged_recovery(&fixture).await;
    let data = fixture.dir.path().join("data");
    drop(trial(&data, &expected));
    drop(trial(&data, &expected));
    let db = data.join("state.db");
    fs::write(&db, b"new data").unwrap();
    assert!(recovery::begin(&data, &expected, |_| panic!()).is_err());
    assert_eq!(fs::read(&db).unwrap(), b"new data");
    assert_eq!(
        fs::read(data.join("recovery/snapshot.db")).unwrap(),
        b"last completed turn"
    );
    fs::write(&db, b"last completed turn").unwrap();
    fs::write(
        data.join("recovery/packages/v0.3.0").join(NUPKG),
        b"changed",
    )
    .unwrap();
    assert!(recovery::begin(&data, &expected, |_| panic!()).is_err());
    assert!(data.join("recovery/attempt.json").is_file());
}

#[tokio::test]
async fn a_crash_after_atomic_promotion_never_rolls_back_migrated_data() {
    let fixture = Fixture::new().await;
    let expected = staged_recovery(&fixture).await;
    let data = fixture.dir.path().join("data");
    let token = trial(&data, &expected);
    let copy = data.join("update-trial.db");
    fs::write(&copy, b"migrated").unwrap();
    assert!(
        token
            .confirm(|| {
                fs::rename(copy, data.join("state.db"))?;
                anyhow::bail!("interrupted after rename")
            })
            .is_err()
    );
    assert!(matches!(
        recovery::begin(&data, &expected, |_| panic!()).unwrap(),
        StartupAction::Continue {
            confirmation: None,
            warning: None
        }
    ));
    assert_eq!(fs::read(data.join("state.db")).unwrap(), b"migrated");
    assert!(!data.join("recovery/attempt.json").exists());
}

#[path = "launch_tests.rs"]
mod launch_tests;

/// Only the updater is a stub. Exercise the real SDK's FileSource, choice of
/// update/downgrade, private copy and command line, including paths with spaces.
#[cfg(any(target_os = "linux", target_os = "macos"))]
#[tokio::test]
async fn unix_installer_hands_off_verified_updates_and_offline_rollbacks() {
    use std::os::unix::fs::PermissionsExt;
    use velopack::locator::VelopackLocatorConfig;
    for rollback in [false, true] {
        let fixture = Fixture::new().await;
        let ready = velopack_ready(&fixture).await;
        let mut expected = fixture.config(VELOPACK_INSTALLATION).expected();
        let checked = installer::check(&ready, &expected).unwrap();
        if rollback {
            expected.installed = Version::new(0, 4, 0);
        }
        let bin = fixture.dir.path().join("Better Code");
        let updater = bin.join("Update");
        let manifest = bin.join("sq.version");
        let cache = fixture.dir.path().join("private cache");
        fs::create_dir(&bin).unwrap();
        fs::write(&manifest, format!(
            "<package><metadata><id>better-code</id><version>{}</version><channel>{TRIPLE}</channel></metadata></package>",
            expected.installed
        )).unwrap();
        fs::write(
            &updater,
            "#!/bin/sh\nprintf '%s\\n' \"$@\" > args.tmp && mv args.tmp args\n",
        )
        .unwrap();
        fs::set_permissions(&updater, fs::Permissions::from_mode(0o755)).unwrap();
        let config = VelopackLocatorConfig {
            RootAppDir: bin.clone(),
            CurrentBinaryDir: bin.clone(),
            ManifestPath: manifest,
            UpdateExePath: updater,
            PackagesDir: cache.clone(),
            IsPortable: true,
        };
        let installer = installer::VelopackInstaller { expected };
        assert!(
            installer
                .apply_package(&checked, rollback, !rollback, Some(config.clone()))
                .is_err()
        );
        installer
            .apply_package(&checked, rollback, rollback, Some(config))
            .unwrap();
        let args = tokio::time::timeout(Duration::from_secs(5), async {
            loop {
                if let Ok(args) = fs::read_to_string(bin.join("args")) {
                    break args;
                }
                tokio::time::sleep(Duration::from_millis(10)).await;
            }
        })
        .await
        .unwrap();
        let copy = cache.join(NUPKG);
        assert_eq!(fs::read(&copy).unwrap(), package_bytes());
        assert_eq!(
            args,
            format!(
                "apply\n--package\n{}\n--waitPid\n{}\n{}--root\n{}\n--packageDir\n{}\n",
                copy.display(),
                std::process::id(),
                if rollback {
                    ""
                } else {
                    "--silent\n--norestart\n"
                },
                bin.display(),
                cache.display()
            )
        );
    }
}
