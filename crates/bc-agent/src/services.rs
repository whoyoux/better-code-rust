//! ACP client requests are scoped to one connection and a live prompt.
use super::{Active, t};
use agent_client_protocol::v1::schema::*;
use anyhow::{Result, bail, ensure};
use bc_platform::{
    files::{ContentHash, DocumentRead, DocumentService, DocumentWrite},
    terminal::command::Command,
};
use std::{
    collections::{HashMap, HashSet},
    path::{Path, PathBuf},
    process::ExitStatus,
    sync::{Arc, Mutex},
};

pub(super) fn capabilities() -> ClientCapabilities {
    ClientCapabilities::new()
        .fs(FileSystemCapabilities::new()
            .read_text_file(true)
            .write_text_file(true))
        .terminal(true)
        // No `url`: signing in and secrets stay in the agent's own tools.
        .elicitation(ElicitationCapabilities::new().form(ElicitationFormCapabilities::new()))
}

/// Files the user attached to a message of this session. The agent may read
/// them anywhere, and only them.
pub(super) type Attached = Arc<Mutex<HashSet<PathBuf>>>;

pub(super) struct Services {
    active: Active,
    root: PathBuf,
    attached: Attached,
    buffers: bc_engine::EditorBuffers,
    revisions: Mutex<HashMap<PathBuf, (ContentHash, bool)>>,
    terminals: Mutex<HashMap<TerminalId, Command>>,
}

fn status(s: ExitStatus) -> TerminalExitStatus {
    let result = TerminalExitStatus::new().exit_code(s.code().map(|n| n as u32));
    #[cfg(unix)]
    if let Some(signal) = std::os::unix::process::ExitStatusExt::signal(&s) {
        return result.signal(signal.to_string());
    }
    result
}

impl Services {
    pub fn new(
        active: Active,
        root: PathBuf,
        attached: Attached,
        buffers: bc_engine::EditorBuffers,
    ) -> Self {
        Self {
            active,
            root,
            attached,
            buffers,
            revisions: Mutex::default(),
            terminals: Mutex::default(),
        }
    }

    fn check(&self, id: &SessionId) -> Result<()> {
        ensure!(
            self.active
                .borrow()
                .as_ref()
                .is_some_and(|turn| !turn.cancelled && turn.session == *id),
            t::request_denied()
        );
        Ok(())
    }

    fn relative<'a>(&self, path: &'a Path) -> Result<&'a Path> {
        let relative = path
            .strip_prefix(&self.root)
            .map_err(|_| anyhow::anyhow!(t::request_denied()))?;
        ensure!(
            !relative.as_os_str().is_empty()
                && relative
                    .components()
                    .all(|c| matches!(c, std::path::Component::Normal(_))),
            t::request_denied()
        );
        Ok(relative)
    }

    pub fn read(&self, r: ReadTextFileRequest) -> Result<ReadTextFileResponse> {
        self.check(&r.session_id)?;
        let mut revisions = self.revisions.lock().unwrap();
        let text = if self.relative(&r.path).is_err()
            && self.attached.lock().unwrap().contains(&r.path)
            && let (Some(folder), Some(name)) = (r.path.parent(), r.path.file_name())
        {
            let DocumentRead::Text(doc) =
                DocumentService::open(folder)?.read_document(Path::new(name))?
            else {
                bail!(t::request_denied())
            };
            doc.text
        } else if let Some(text) = self.buffers.get(&r.path) {
            revisions.remove(self.relative(&r.path)?);
            text.to_string()
        } else {
            let path = self.relative(&r.path)?;
            let DocumentRead::Text(doc) = DocumentService::open(&self.root)?.read_document(path)?
            else {
                bail!(t::request_denied())
            };
            revisions.insert(path.to_owned(), (doc.revision.hash(), doc.utf8_bom));
            doc.text
        };
        let start = r.line.unwrap_or(1);
        ensure!(start > 0, t::request_denied());
        Ok(ReadTextFileResponse::new(
            text.split_inclusive('\n')
                .skip(start as usize - 1)
                .take(r.limit.unwrap_or(u32::MAX) as usize)
                .collect::<String>(),
        ))
    }

    pub fn write(&self, r: WriteTextFileRequest) -> Result<WriteTextFileResponse> {
        self.check(&r.session_id)?;
        let path = self.relative(&r.path)?;
        let mut revisions = self.revisions.lock().unwrap();
        ensure!(self.buffers.get(&r.path).is_none(), t::file_conflict());
        // Without a prior read only create_new is safe.
        let mut content = r.content;
        if revisions.get(path).is_some_and(|(_, bom)| *bom) && !content.starts_with('\u{feff}') {
            content.insert(0, '\u{feff}');
        }
        let result = DocumentService::open(&self.root)?.write_document(
            path,
            content.as_bytes(),
            revisions.get(path).map(|(hash, _)| hash),
        )?;
        let DocumentWrite::Saved(hash) = result else {
            bail!(t::file_conflict())
        };
        revisions.insert(path.to_owned(), (hash, content.starts_with('\u{feff}')));
        Ok(WriteTextFileResponse::new())
    }

    pub fn create(&self, r: CreateTerminalRequest) -> Result<CreateTerminalResponse> {
        self.check(&r.session_id)?;
        let cwd = r.cwd.unwrap_or_else(|| self.root.clone()).canonicalize()?;
        ensure!(
            cwd.starts_with(self.root.canonicalize()?),
            t::request_denied()
        );
        let mut terms = self.terminals.lock().unwrap();
        ensure!(terms.len() < 16, t::request_denied());
        let limit = r
            .output_byte_limit
            .unwrap_or(1024 * 1024)
            .min(4 * 1024 * 1024) as usize;
        let command = Command::start(
            &cwd,
            &r.command,
            &r.args,
            r.env.into_iter().map(|v| (v.name, v.value)),
            limit,
        )?;
        static NEXT: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(1);
        let id = TerminalId::new(
            NEXT.fetch_add(1, std::sync::atomic::Ordering::Relaxed)
                .to_string(),
        );
        terms.insert(id.clone(), command);
        Ok(CreateTerminalResponse::new(id))
    }

    pub fn output(&self, r: TerminalOutputRequest) -> Result<TerminalOutputResponse> {
        self.check(&r.session_id)?;
        let terms = self.terminals.lock().unwrap();
        let term = terms
            .get(&r.terminal_id)
            .ok_or_else(|| anyhow::anyhow!(t::request_denied()))?;
        let exit = term.exit.borrow().map(status);
        let (text, truncated) = term.output();
        Ok(TerminalOutputResponse::new(text, truncated).exit_status(exit))
    }

    pub fn kill(&self, r: KillTerminalRequest) -> Result<KillTerminalResponse> {
        self.check(&r.session_id)?;
        let terms = self.terminals.lock().unwrap();
        terms
            .get(&r.terminal_id)
            .ok_or_else(|| anyhow::anyhow!(t::request_denied()))?
            .kill();
        Ok(KillTerminalResponse::new())
    }

    pub fn release(&self, r: ReleaseTerminalRequest) -> Result<ReleaseTerminalResponse> {
        self.check(&r.session_id)?;
        ensure!(
            self.terminals
                .lock()
                .unwrap()
                .remove(&r.terminal_id)
                .is_some(),
            t::request_denied()
        );
        Ok(ReleaseTerminalResponse::new())
    }

    pub fn wait(
        &self,
        r: WaitForTerminalExitRequest,
    ) -> Result<tokio::sync::watch::Receiver<Option<ExitStatus>>> {
        self.check(&r.session_id)?;
        let terms = self.terminals.lock().unwrap();
        Ok(terms
            .get(&r.terminal_id)
            .ok_or_else(|| anyhow::anyhow!(t::request_denied()))?
            .exit
            .clone())
    }
}
pub(super) async fn waited(
    mut exit: tokio::sync::watch::Receiver<Option<ExitStatus>>,
) -> Result<WaitForTerminalExitResponse> {
    let result = exit.wait_for(Option::is_some).await?;
    Ok(WaitForTerminalExitResponse::new(status(result.unwrap())))
}
