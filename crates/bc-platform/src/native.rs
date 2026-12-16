//! The providers' own programs that need no Node.js (PRV-12) and language
//! servers (PNL-16): one archive from the publisher's GitHub release, pinned
//! by version, size and SHA-256.
//! Nothing is downloaded before the user confirmed the plan, and nothing is
//! unpacked before the checksum matched.
use crate::updates::{client, download};
use anyhow::{Context, Result, anyhow, bail, ensure};
use bc_engine::{
    DownloadEvent, InstallEvent, InstallFile, InstallPlan, InstallStage, Installable, UpdateError,
};
use bc_i18n::platform as t;
use sha2::{Digest, Sha256};
use std::{
    fs,
    io::{self, ErrorKind, Read, Write},
    path::{Component, Path, PathBuf},
    sync::{
        Arc,
        atomic::{AtomicBool, Ordering},
    },
};
use tokio::sync::{mpsc, oneshot};
use zip::result::ZipError;

/// Written last into an unpacked program folder.
const RECEIPT: &str = "better-code.json";
/// More than any pinned archive unpacks to.
const UNPACKED_LIMIT: u64 = 2 * 1024 * 1024 * 1024;

/// A pinned archive for this computer.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct Release {
    pub(crate) version: &'static str,
    pub(crate) publisher: &'static str,
    /// Release page; the archive is under `releases/download` of the same project.
    pub(crate) project: &'static str,
    pub(crate) archive: &'static str,
    pub(crate) size: u64,
    pub(crate) sha256: &'static str,
}

impl Release {
    pub(crate) fn page(&self) -> String {
        format!("{}/releases/tag/v{}", self.project, self.version)
    }

    /// What the user confirms before `target` is made.
    pub(crate) fn plan(&self, program: Installable, target: PathBuf) -> InstallPlan {
        InstallPlan {
            program,
            version: self.version.into(),
            publisher: self.publisher,
            page: self.page(),
            files: vec![self.file()],
            size: self.size,
            command: None,
            target,
        }
    }

    pub(crate) fn file(&self) -> InstallFile {
        InstallFile {
            url: format!(
                "{}/releases/download/v{}/{}",
                self.project, self.version, self.archive
            ),
            checksum: format!("sha256-{}", self.sha256),
        }
    }
}

const fn claude(archive: &'static str, size: u64, sha256: &'static str) -> Release {
    Release {
        version: "0.117.1",
        publisher: "Agent Client Protocol, Anthropic",
        project: "https://github.com/agentclientprotocol/claude-agent-acp",
        archive,
        size,
        sha256,
    }
}

const fn kilo(archive: &'static str, size: u64, sha256: &'static str) -> Release {
    Release {
        version: "7.8.32",
        publisher: "Kilo Code",
        project: "https://github.com/Kilo-Org/kilocode",
        archive,
        size,
        sha256,
    }
}

/// The native compiler, which is the language server, too: `tsc --lsp`.
const fn typescript(archive: &'static str, size: u64, sha256: &'static str) -> Release {
    Release {
        version: "7.0.2",
        publisher: "Microsoft",
        project: "https://github.com/microsoft/TypeScript",
        archive,
        size,
        sha256,
    }
}

/// The archive for a computer. `avx2` matters only to Kilo on x86-64, as in
/// the start script of its npm package. Linux keeps using npm.
fn pinned(id: &str, os: &str, arch: &str, avx2: bool) -> Option<Release> {
    Some(match (id, os, arch) {
        ("claude", "macos", "aarch64") => claude(
            "claude-agent-acp-darwin-arm64.zip",
            184_510_405,
            "58480d5aa55e941d2c75f8a7109e86c03fa25538b4cbc9e5639894b48c6f2ce0",
        ),
        ("claude", "macos", "x86_64") => claude(
            "claude-agent-acp-darwin-x64.zip",
            188_559_171,
            "2ce9512cf6ebf5868acf0b71d12438fba4290359bd1a122f966e7a52d8680c4d",
        ),
        ("claude", "windows", "aarch64") => claude(
            "claude-agent-acp-windows-arm64.zip",
            211_002_896,
            "9ba9bfabec43dda29c01d37bd7256072e11ed6b561aac32d9884b942c82d5c92",
        ),
        ("claude", "windows", "x86_64") => claude(
            "claude-agent-acp-windows-x64.zip",
            213_148_264,
            "48d6219e46bfe3e90c9abbbc0ea7576e81d7550c07b2fcf8b6785bc47542e6aa",
        ),
        ("kilo", "macos", "aarch64") => kilo(
            "kilo-darwin-arm64.zip",
            74_581_627,
            "aab60d9e3b9e0e6a67c55e0bc4d044eb4eb14a905991c59f76b64a0a11d44029",
        ),
        ("kilo", "macos", "x86_64") if avx2 => kilo(
            "kilo-darwin-x64.zip",
            76_263_011,
            "0bdd23fd01bf6063d58533d5b2605bfaf039bfb2b65afdfbf5bb9cfdb7737ef0",
        ),
        ("kilo", "macos", "x86_64") => kilo(
            "kilo-darwin-x64-baseline.zip",
            76_263_011,
            "b51f3ac7f2ea02027b82aaf7e8c7af79f03184fb99067b3cedc1b869ada41fc8",
        ),
        ("kilo", "windows", "aarch64") => kilo(
            "kilo-windows-arm64.zip",
            84_106_175,
            "807573802dce0b33231044d31a8178471943533911824a95fbd39ef8faba85f8",
        ),
        ("kilo", "windows", "x86_64") if avx2 => kilo(
            "kilo-windows-x64.zip",
            89_462_922,
            "5efa1066b4667d43aeb6a6719ff9310ada03b793ad9bc20c6bcbdff6affebf72",
        ),
        ("kilo", "windows", "x86_64") => kilo(
            "kilo-windows-x64-baseline.zip",
            89_462_917,
            "4f1f542baa28f21fbb4801dd01be661f4a164c27042c8156b3237ff15c7e4c59",
        ),
        ("typescript", "macos", "aarch64") => typescript(
            "typescript-darwin-arm64.tgz",
            9_270_373,
            "902e2fe1cf0799198ef902c6b8c310a450fef629a6baba41d45641ef75c04ebd",
        ),
        ("typescript", "macos", "x86_64") => typescript(
            "typescript-darwin-x64.tgz",
            10_057_523,
            "eba158cb54050f723d5ff781438f33de5640054440bb4f2bd170cfe9bc2eb551",
        ),
        ("typescript", "windows", "aarch64") => typescript(
            "typescript-win32-arm64.tgz",
            8_900_840,
            "0a73534e6ee50cdbb2a29ac48657ca0ad13cf0f424cf63808e4df7baeb87b8be",
        ),
        ("typescript", "windows", "x86_64") => typescript(
            "typescript-win32-x64.tgz",
            9_776_626,
            "61fc4e141d2bc687db580e71bbfa63b9c209f0310645d82ca1b457eb3a24fd19",
        ),
        _ => return None,
    })
}

/// The provider's own program for this computer, if its publisher makes one.
pub(crate) fn release(id: &str) -> Option<Release> {
    #[cfg(target_arch = "x86_64")]
    let avx2 = std::is_x86_feature_detected!("avx2");
    #[cfg(not(target_arch = "x86_64"))]
    let avx2 = false;
    pinned(id, std::env::consts::OS, std::env::consts::ARCH, avx2)
}

/// The program that serves ACP, or the language server, in an unpacked archive.
pub(crate) fn program(id: &str) -> Option<&'static str> {
    Some(match (id, cfg!(windows)) {
        ("claude", false) => "claude-agent-acp",
        ("claude", true) => "claude-agent-acp.exe",
        ("kilo", false) => "kilo",
        ("kilo", true) => "kilo.exe",
        ("typescript", false) => "lib/tsc",
        ("typescript", true) => "lib/tsc.exe",
        _ => return None,
    })
}

/// Files that must be there besides [`program`].
fn companion(id: &str) -> Option<&'static str> {
    match (id, cfg!(windows)) {
        ("claude", false) => Some("claude"),
        ("claude", true) => Some("claude.exe"),
        _ => None,
    }
}

pub(crate) fn installed_version(root: &Path) -> Option<String> {
    let text = fs::read_to_string(root.join(RECEIPT)).ok()?;
    let json: serde_json::Value = serde_json::from_str(&text).ok()?;
    Some(json.get("version")?.as_str()?.to_owned())
}

/// A file with a message for the user when the download failed.
fn explain(error: UpdateError, file: &InstallFile) -> anyhow::Error {
    let name = file.name().to_owned();
    match error {
        UpdateError::Storage(kind) if kind == ErrorKind::StorageFull.to_string() => no_space(),
        UpdateError::Storage(kind) => anyhow!(t::program_not_saved(name, kind)),
        UpdateError::Verification(_) => anyhow!(t::program_rejected(name)),
        UpdateError::Network(detail) => anyhow!(t::program_not_downloaded(name, detail)),
        UpdateError::RateLimited { .. } => anyhow!(t::program_not_downloaded(name, "HTTP 429")),
    }
}

pub(crate) fn no_space() -> anyhow::Error {
    anyhow!(t::no_disk_space())
}

fn io_error(error: io::Error) -> anyhow::Error {
    if error.kind() == ErrorKind::StorageFull {
        no_space()
    } else {
        anyhow::Error::new(error).context(t::program_not_unpacked())
    }
}

fn zip_error(error: ZipError) -> anyhow::Error {
    match error {
        ZipError::Io(error) => io_error(error),
        error => anyhow::Error::new(error).context(t::program_not_unpacked()),
    }
}

/// Downloads `file` into `downloads`, checks it and unpacks it to `staging`.
/// An interrupted download continues the next time; a cancelled or wrong one
/// is removed.
pub(crate) async fn fetch_and_unpack(
    http: &client::Http,
    id: &str,
    release: &Release,
    file: &InstallFile,
    (downloads, staging): (&Path, &Path),
    events: &mpsc::Sender<InstallEvent>,
    cancel: &mut oneshot::Receiver<()>,
) -> Result<()> {
    let cancelled = || {
        let _ = fs::remove_dir_all(downloads);
        anyhow!(t::install_cancelled())
    };
    let partial = downloads.join(format!("{}-{}.part", release.version, release.archive));
    let offset = prepare(downloads, &partial, release.size).map_err(io_error)?;
    let total = release.size;
    let stage = |stage| {
        let _ = events.try_send(InstallEvent::Stage(stage));
    };
    let progress = |event| {
        if let DownloadEvent::Progress { received } = event {
            stage(InstallStage::Downloading { received, total });
        }
    };
    if offset < total {
        stage(InstallStage::Downloading {
            received: offset,
            total,
        });
        let result = tokio::select! {
            _ = &mut *cancel => return Err(cancelled()),
            result = download::fetch(http, &file.url, &partial, offset, total, &progress) => result,
        };
        result.map_err(|error| explain(error, file))?;
    }

    let _ = events
        .send(InstallEvent::Stage(InstallStage::Verifying))
        .await;
    let stop = Arc::new(AtomicBool::new(false));
    let matches = {
        let (partial, stop) = (partial.clone(), stop.clone());
        let expected = release.sha256;
        work(cancel, &stop.clone(), move || {
            has_checksum(&partial, expected, &stop).map_err(io_error)
        })
        .await
    };
    let matches = match matches {
        Some(matches) => matches?,
        None => return Err(cancelled()),
    };
    if !matches {
        let _ = fs::remove_dir_all(downloads);
        bail!(t::program_rejected(file.name()));
    }

    let _ = events
        .send(InstallEvent::Stage(InstallStage::Unpacking))
        .await;
    let unpacked = {
        let (staging, stop) = (staging.to_owned(), stop.clone());
        work(cancel, &stop.clone(), move || {
            unpack(&partial, &staging, &stop)
        })
        .await
    };
    match unpacked {
        Some(result) => result?,
        None => return Err(cancelled()),
    }
    for name in program(id).into_iter().chain(companion(id)) {
        ensure!(
            staging.join(name).is_file(),
            t::program_incomplete(release.archive, name)
        );
    }
    let receipt = serde_json::json!({
        "version": release.version,
        "source": file.url,
        "sha256": release.sha256,
    });
    fs::write(staging.join(RECEIPT), receipt.to_string()).map_err(io_error)?;
    let _ = fs::remove_dir_all(downloads);
    Ok(())
}

/// Runs `job` on a blocking thread. `None`: cancelled, and the job has ended,
/// so its files can be removed.
async fn work<T: Send + 'static>(
    cancel: &mut oneshot::Receiver<()>,
    stop: &AtomicBool,
    job: impl FnOnce() -> Result<T> + Send + 'static,
) -> Option<Result<T>> {
    let mut job = tokio::task::spawn_blocking(job);
    tokio::select! {
        _ = cancel => {
            stop.store(true, Ordering::Relaxed);
            let _ = job.await;
            None
        }
        result = &mut job => Some(result.unwrap_or_else(|error| Err(error.into()))),
    }
}

/// Bytes of this archive that are already there. Other downloads go.
fn prepare(downloads: &Path, partial: &Path, size: u64) -> io::Result<u64> {
    fs::create_dir_all(downloads)?;
    for entry in fs::read_dir(downloads)? {
        let entry = entry?;
        if entry.path() == partial
            && entry.file_type()?.is_file()
            && entry.metadata()?.len() <= size
        {
            return Ok(entry.metadata()?.len());
        }
        if entry.file_type()?.is_dir() {
            fs::remove_dir_all(entry.path())?;
        } else {
            fs::remove_file(entry.path())?;
        }
    }
    Ok(0)
}

fn interrupted() -> io::Error {
    io::Error::from(ErrorKind::Interrupted)
}

fn has_checksum(path: &Path, expected: &str, stop: &AtomicBool) -> io::Result<bool> {
    let mut file = fs::File::open(path)?;
    let mut hash = Sha256::new();
    let mut buffer = vec![0; 1024 * 1024];
    loop {
        if stop.load(Ordering::Relaxed) {
            return Err(interrupted());
        }
        let read = file.read(&mut buffer)?;
        if read == 0 {
            break;
        }
        hash.update(&buffer[..read]);
    }
    let actual: String = hash.finalize().iter().map(|b| format!("{b:02x}")).collect();
    Ok(actual == expected)
}

/// Unpacks regular files and folders into the new folder `target`. Links,
/// paths that leave `target` and duplicate names are refused.
fn unpack(archive: &Path, target: &Path, stop: &AtomicBool) -> Result<()> {
    let file = io::BufReader::new(fs::File::open(archive).map_err(io_error)?);
    // The download ends with `.part`.
    let name = archive.file_name().unwrap_or_default().to_string_lossy();
    if name.contains(".tgz") {
        return unpack_package(file, target, stop);
    }
    let mut archive = zip::ZipArchive::new(file).map_err(zip_error)?;
    let mut out = Output::new(target, stop)?;
    for index in 0..archive.len() {
        let mut entry = archive.by_index(index).map_err(zip_error)?;
        let name = entry.name().to_owned();
        ensure!(!entry.is_symlink(), t::program_unsafe(name));
        if entry.is_dir() {
            fs::create_dir_all(target.join(inside(&name)?)).map_err(io_error)?;
            continue;
        }
        let executable = entry.unix_mode().is_some_and(|mode| mode & 0o100 != 0);
        out.file(&name, executable, &mut entry)?;
    }
    Ok(())
}

/// An npm package: everything is in its folder `package`, which is left out.
fn unpack_package(file: impl Read, target: &Path, stop: &AtomicBool) -> Result<()> {
    let mut out = Output::new(target, stop)?;
    let mut archive = tar::Archive::new(flate2::read::GzDecoder::new(file));
    for entry in archive.entries().map_err(io_error)? {
        let mut entry = entry.map_err(io_error)?;
        let path = String::from_utf8_lossy(&entry.path_bytes()).into_owned();
        let kind = entry.header().entry_type();
        if kind.is_dir() {
            continue;
        }
        let name = path
            .strip_prefix("package/")
            .filter(|_| kind.is_file())
            .with_context(|| t::program_unsafe(&path))?;
        let executable = entry.header().mode().is_ok_and(|mode| mode & 0o100 != 0);
        out.file(name, executable, &mut entry)?;
    }
    Ok(())
}

/// Files unpacked into a new folder, within [`UNPACKED_LIMIT`].
struct Output<'a> {
    target: &'a Path,
    stop: &'a AtomicBool,
    left: u64,
    buffer: Vec<u8>,
}

impl<'a> Output<'a> {
    fn new(target: &'a Path, stop: &'a AtomicBool) -> Result<Self> {
        if target.exists() {
            fs::remove_dir_all(target).map_err(io_error)?;
        }
        fs::create_dir_all(target).map_err(io_error)?;
        Ok(Self {
            target,
            stop,
            left: UNPACKED_LIMIT,
            buffer: vec![0; 1024 * 1024],
        })
    }

    #[cfg_attr(not(unix), allow(unused_variables))]
    fn file(&mut self, name: &str, executable: bool, entry: &mut impl Read) -> Result<()> {
        let path = self.target.join(inside(name)?);
        if let Some(parent) = path.parent() {
            fs::create_dir_all(parent).map_err(io_error)?;
        }
        let mut options = fs::OpenOptions::new();
        options.write(true).create_new(true);
        #[cfg(unix)]
        {
            use std::os::unix::fs::OpenOptionsExt;
            options.mode(if executable { 0o755 } else { 0o644 });
        }
        let mut output = options.open(&path).map_err(io_error)?;
        loop {
            if self.stop.load(Ordering::Relaxed) {
                return Err(interrupted().into());
            }
            let read = entry.read(&mut self.buffer).map_err(io_error)?;
            if read == 0 {
                return Ok(());
            }
            self.left = self
                .left
                .checked_sub(read as u64)
                .with_context(|| t::program_unsafe(name))?;
            output.write_all(&self.buffer[..read]).map_err(io_error)?;
        }
    }
}

/// The path of an archive entry, if it stays inside the folder on every system.
fn inside(name: &str) -> Result<PathBuf> {
    let plain = !name.is_empty()
        && !name.contains(['\\', ':', '\0'])
        && Path::new(name)
            .components()
            .all(|part| matches!(part, Component::Normal(_)));
    ensure!(plain, t::program_unsafe(name));
    Ok(name.split('/').filter(|part| !part.is_empty()).collect())
}

#[cfg(test)]
#[path = "native_tests.rs"]
mod tests;
