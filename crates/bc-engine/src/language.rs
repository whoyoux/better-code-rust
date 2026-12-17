//! Code hints from language servers (PNL-16): types, problems and definitions.
//! `bc-platform/lsp` installs, starts and talks to the servers.
//!
//! The UI starts one [`CodeProject`] per open project and opens its documents
//! there. Everything goes through one ordered channel, so a question is always
//! about the text sent before it. Dropping the project ends its server.
//!
//! The messages keep the types of the Language Server Protocol: the editor
//! takes them as they are. Columns count UTF-16 units.
use crate::{EngineHandle, InstallEvent, InstallPlan};
use anyhow::{Result, anyhow};
use bc_i18n::engine as t;
use futures::future::BoxFuture;
pub use lsp_types as lsp;
use std::{
    collections::BTreeSet,
    fmt,
    path::{Component, Path, PathBuf, Prefix},
    str::FromStr,
    sync::{
        Arc,
        atomic::{AtomicI32, AtomicU64, Ordering},
    },
};
use tokio::sync::{mpsc, oneshot, watch};

/// A server this application knows, on this computer.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct LanguageStatus {
    pub id: &'static str,
    /// The languages, as their users name them.
    pub name: &'static str,
    /// File name extensions it reads, without the dot.
    pub extensions: &'static [&'static str],
    /// The installed version, read from a file; nothing is executed.
    pub installed: Option<String>,
    pub folder: PathBuf,
    /// The name of its licence, and where it is.
    pub license: &'static str,
    pub license_page: &'static str,
}

impl LanguageStatus {
    pub fn reads(&self, path: &str) -> bool {
        let name = path.rsplit(['/', '\\']).next().unwrap_or(path);
        let extension = name.rsplit_once('.').map(|(_, extension)| extension);
        extension.is_some_and(|found| {
            self.extensions
                .iter()
                .any(|e| found.eq_ignore_ascii_case(e))
        })
    }
}

/// What the server of a project does.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum CodePhase {
    Starting,
    Running,
    /// It ended too many times, or never started. The reason is for the user.
    /// Editing goes on without hints.
    Failed(String),
}

/// Makes the text when the server is about to get it, off the UI thread.
pub type CodeText = Box<dyn FnOnce() -> String + Send>;
/// `Err` when there is no answer, or it came too late to be about this text.
pub type CodeReply = Result<serde_json::Value, NoAnswer>;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct NoAnswer;

impl fmt::Display for NoAnswer {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("no answer about this text")
    }
}

impl std::error::Error for NoAnswer {}

/// The problems of one version of a document.
#[derive(Clone, Debug, PartialEq)]
pub struct CodeProblems {
    pub version: i32,
    pub items: Vec<lsp::Diagnostic>,
}

pub enum CodeCommand {
    Open {
        document: u64,
        path: PathBuf,
        text: CodeText,
        problems: mpsc::UnboundedSender<CodeProblems>,
    },
    Change {
        document: u64,
        version: i32,
        text: CodeText,
    },
    Close {
        document: u64,
    },
    Request {
        id: u64,
        document: u64,
        method: &'static str,
        params: serde_json::Value,
        reply: oneshot::Sender<CodeReply>,
    },
    /// The asker is gone.
    Cancel {
        id: u64,
    },
}

/// The server of one project. Dropping it, with its documents, ends the process.
pub struct CodeProject {
    commands: mpsc::UnboundedSender<CodeCommand>,
    phase: watch::Receiver<CodePhase>,
    ids: Arc<AtomicU64>,
}

impl CodeProject {
    pub fn new(
        commands: mpsc::UnboundedSender<CodeCommand>,
        phase: watch::Receiver<CodePhase>,
    ) -> Self {
        Self {
            commands,
            phase,
            ids: Arc::default(),
        }
    }

    pub fn phase(&self) -> watch::Receiver<CodePhase> {
        self.phase.clone()
    }

    /// `path` is absolute. The receiver gets the problems of every version the
    /// server has looked at, without being asked.
    pub fn open(
        &self,
        path: PathBuf,
        text: CodeText,
    ) -> (CodeDocument, mpsc::UnboundedReceiver<CodeProblems>) {
        let document = self.ids.fetch_add(1, Ordering::Relaxed);
        let (problems, receiver) = mpsc::unbounded_channel();
        let _ = self.commands.send(CodeCommand::Open {
            document,
            path,
            text,
            problems,
        });
        let document = CodeDocument {
            id: document,
            version: AtomicI32::new(1),
            commands: self.commands.clone(),
            ids: self.ids.clone(),
        };
        (document, receiver)
    }
}

/// A document the server knows, with the text of the editor. Dropping it
/// gives the file on disk back its word.
pub struct CodeDocument {
    id: u64,
    version: AtomicI32,
    commands: mpsc::UnboundedSender<CodeCommand>,
    ids: Arc<AtomicU64>,
}

impl CodeDocument {
    /// The version of the text given last. The first is 1.
    pub fn version(&self) -> i32 {
        self.version.load(Ordering::Relaxed)
    }

    pub fn change(&self, text: CodeText) {
        let version = self.version.fetch_add(1, Ordering::Relaxed) + 1;
        let _ = self.commands.send(CodeCommand::Change {
            document: self.id,
            version,
            text,
        });
    }

    /// Asks about the text given last. A change before the answer makes it
    /// [`NoAnswer`]; dropping the future tells the server to stop looking.
    pub fn ask<R: lsp::request::Request>(
        &self,
        params: R::Params,
    ) -> impl Future<Output = Result<R::Result>> + use<R> {
        let id = self.ids.fetch_add(1, Ordering::Relaxed);
        let (reply, answer) = oneshot::channel();
        let sent = serde_json::to_value(params).map(|params| {
            let _ = self.commands.send(CodeCommand::Request {
                id,
                document: self.id,
                method: R::METHOD,
                params,
                reply,
            });
        });
        let mut waiting = Waiting {
            id,
            commands: Some(self.commands.clone()),
        };
        async move {
            sent?;
            let answer = answer.await;
            waiting.answered();
            Ok(serde_json::from_value(answer.map_err(|_| NoAnswer)??)?)
        }
    }
}

impl Drop for CodeDocument {
    fn drop(&mut self) {
        let _ = self.commands.send(CodeCommand::Close { document: self.id });
    }
}

struct Waiting {
    id: u64,
    commands: Option<mpsc::UnboundedSender<CodeCommand>>,
}

impl Waiting {
    fn answered(&mut self) {
        self.commands = None;
    }
}

impl Drop for Waiting {
    fn drop(&mut self) {
        if let Some(commands) = &self.commands {
            let _ = commands.send(CodeCommand::Cancel { id: self.id });
        }
    }
}

/// Language servers on this computer, implemented by the platform layer.
pub trait Languages: Send + Sync {
    /// Only servers that can run on this computer.
    fn list(&self) -> Vec<LanguageStatus>;
    fn install_plan(&self, id: &str) -> Result<InstallPlan>;
    fn install(
        &self,
        plan: InstallPlan,
        events: mpsc::Sender<InstallEvent>,
        cancel: oneshot::Receiver<()>,
    ) -> BoxFuture<'static, Result<()>>;
    /// Starts the server for the project in `root`. Called on the runtime.
    fn start(&self, id: &str, root: PathBuf) -> Result<CodeProject>;
}

impl EngineHandle {
    /// Adds code hints (see [`language`](crate::language)).
    pub fn with_languages(mut self, languages: Arc<dyn Languages>) -> Self {
        self.languages = Some(languages);
        self
    }

    fn language_ops(&self) -> Result<Arc<dyn Languages>> {
        self.languages
            .clone()
            .ok_or_else(|| anyhow!(t::no_code_hints()))
    }

    /// The servers for this computer and those the user switched off.
    pub fn languages(&self) -> BoxFuture<'static, Result<(Vec<LanguageStatus>, BTreeSet<String>)>> {
        let languages = self.languages.clone();
        let store = self.store.clone();
        self.on_runtime(Box::pin(async move {
            let found = match languages {
                Some(languages) => tokio::task::spawn_blocking(move || languages.list()).await?,
                None => Vec::new(),
            };
            Ok((found, store.disabled_languages().await?))
        }))
    }

    pub fn set_languages_disabled(&self, off: BTreeSet<String>) -> BoxFuture<'static, Result<()>> {
        self.on_runtime(
            self.store
                .commit(vec![crate::Change::DisabledLanguages(off)]),
        )
    }

    /// Everything [`install`](Self::install) will download, to confirm first.
    pub fn language_plan(&self, id: &str) -> Result<InstallPlan> {
        self.language_ops()?.install_plan(id)
    }

    pub fn start_language(&self, id: &str, root: PathBuf) -> Result<CodeProject> {
        self.trusted.check(&root)?;
        let _runtime = self.runtime.enter();
        self.language_ops()?.start(id, root)
    }

    pub(crate) fn install_language(
        &self,
        plan: InstallPlan,
        events: mpsc::Sender<InstallEvent>,
        cancel: oneshot::Receiver<()>,
    ) -> BoxFuture<'static, Result<()>> {
        match self.language_ops() {
            Ok(languages) => languages.install(plan, events, cancel),
            Err(error) => Box::pin(std::future::ready(Err(error))),
        }
    }
}

/// `file:` address of an absolute path.
pub fn file_uri(path: &Path) -> Result<lsp::Uri> {
    let mut uri = String::from("file://");
    let mut push = |part: &str| {
        uri.push('/');
        for byte in part.bytes() {
            match byte {
                b'a'..=b'z' | b'A'..=b'Z' | b'0'..=b'9' | b'-' | b'.' | b'_' | b'~' => {
                    uri.push(byte as char);
                }
                _ => uri.push_str(&format!("%{byte:02X}")),
            }
        }
    };
    for part in path.components() {
        match part {
            Component::Prefix(prefix) => match prefix.kind() {
                Prefix::Disk(letter) | Prefix::VerbatimDisk(letter) => {
                    push(&format!("{}:", letter.to_ascii_lowercase() as char));
                }
                _ => return Err(anyhow!("a network path has no file address")),
            },
            Component::Normal(name) => push(&name.to_string_lossy()),
            Component::RootDir | Component::CurDir | Component::ParentDir => {}
        }
    }
    lsp::Uri::from_str(&uri).map_err(|error| anyhow!("{error}"))
}

/// The file an address names, if it is a local one.
pub fn uri_file(uri: &lsp::Uri) -> Option<PathBuf> {
    let encoded = uri.as_str().strip_prefix("file:///")?;
    let mut bytes = Vec::with_capacity(encoded.len());
    let mut rest = encoded.bytes();
    while let Some(byte) = rest.next() {
        if byte != b'%' {
            bytes.push(byte);
            continue;
        }
        let (high, low) = (rest.next()? as char, rest.next()? as char);
        bytes.push((high.to_digit(16)? * 16 + low.to_digit(16)?) as u8);
    }
    let path = String::from_utf8(bytes).ok()?;
    Some(if cfg!(windows) {
        path.replace('/', "\\").into()
    } else {
        format!("/{path}").into()
    })
}

/// `path` relative to `root`, separated by `/`, if it is inside.
pub fn inside(root: &Path, path: &Path) -> Option<String> {
    let mut rest = path.components();
    for expected in root.components() {
        let found = rest.next()?;
        let same = match (expected, found) {
            (Component::Prefix(a), Component::Prefix(b)) => {
                a.as_os_str().eq_ignore_ascii_case(b.as_os_str())
            }
            (a, b) => a == b,
        };
        if !same {
            return None;
        }
    }
    let parts: Vec<_> = rest
        .map(|part| part.as_os_str().to_string_lossy().into_owned())
        .collect();
    (!parts.is_empty()).then(|| parts.join("/"))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn file_addresses_keep_every_letter() {
        let root = if cfg!(windows) { r"C:\" } else { "/" };
        let path = Path::new(root).join("moje projekty").join("żółw 🦀#1%.ts");
        let uri = file_uri(&path).unwrap();
        assert!(
            uri.as_str()
                .ends_with("moje%20projekty/%C5%BC%C3%B3%C5%82w%20%F0%9F%A6%80%231%25.ts")
        );
        let back = uri_file(&uri).unwrap();
        assert_eq!(
            inside(Path::new(root), &back),
            inside(Path::new(root), &path)
        );
        assert_eq!(
            uri_file(&lsp::Uri::from_str("https://example.com/a.ts").unwrap()),
            None
        );
        assert_eq!(
            uri_file(&lsp::Uri::from_str("untitled:a.ts").unwrap()),
            None
        );
    }

    #[test]
    fn only_a_file_in_the_folder_is_inside() {
        let root = if cfg!(windows) {
            r"C:\work\app"
        } else {
            "/work/app"
        };
        let root = Path::new(root);
        assert_eq!(
            inside(root, &root.join("src").join("a.ts")).unwrap(),
            "src/a.ts"
        );
        assert_eq!(inside(root, root), None);
        assert_eq!(
            inside(root, &root.with_file_name("app2").join("a.ts")),
            None
        );
        #[cfg(windows)]
        assert_eq!(
            inside(root, Path::new(r"c:\work\app\a.ts")).unwrap(),
            "a.ts"
        );
    }

    #[test]
    fn a_language_is_known_by_the_file_name() {
        let status = LanguageStatus {
            id: "typescript",
            name: "TypeScript",
            extensions: &["ts", "tsx"],
            installed: None,
            folder: PathBuf::new(),
            license: "",
            license_page: "",
        };
        assert!(status.reads("src/a.ts") && status.reads("App.TSX") && status.reads("a.d.ts"));
        assert!(!status.reads("ts") && !status.reads("a.ts/readme") && !status.reads("a.css"));
    }
}
