//! ACP client requests are scoped to one connection and an agent at work.
use super::{sessions, t};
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

pub(super) fn capabilities(subagents: bool) -> ClientCapabilities {
    ClientCapabilities::new()
        .subagents(subagents.then(SubagentCapabilities::new))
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
    sessions: sessions::Shared,
    root: PathBuf,
    attached: Attached,
    buffers: bc_engine::EditorBuffers,
    /// What each session last read or wrote. Agents that work side by side
    /// must not overwrite what they have not seen.
    revisions: Mutex<HashMap<(SessionId, PathBuf), (ContentHash, bool)>>,
}

/// Open terminals of one agent, and of it with all its subagents.
const TERMINALS: usize = 16;
const ALL_TERMINALS: usize = 64;

pub(super) type Open = HashMap<TerminalId, (SessionId, Command)>;

/// A terminal belongs to the session that opened it.
fn own<'a>(terms: &'a Open, session: &SessionId, id: &TerminalId) -> Result<&'a Command> {
    let term = terms.get(id).filter(|(owner, _)| owner == session);
    let (_, command) = term.ok_or_else(|| anyhow::anyhow!(t::request_denied()))?;
    Ok(command)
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
        sessions: sessions::Shared,
        root: PathBuf,
        attached: Attached,
        buffers: bc_engine::EditorBuffers,
    ) -> Self {
        Self {
            sessions,
            root,
            attached,
            buffers,
            revisions: Mutex::default(),
        }
    }

    /// Capture the assignment before dispatch to a blocking worker. A later
    /// announcement must not authorize an earlier file request.
    pub fn file_access(&self, id: &SessionId) -> Result<sessions::Until> {
        self.sessions
            .lock()
            .unwrap()
            .asker(id)
            .map(|asker| asker.until)
            .ok_or_else(|| anyhow::anyhow!(t::request_denied()))
    }

    fn terminals(&self, id: &SessionId) -> Result<std::sync::MutexGuard<'_, sessions::Sessions>> {
        let sessions = self.sessions.lock().unwrap();
        ensure!(sessions.may_work(id), t::request_denied());
        Ok(sessions)
    }

    /// The project checks below always apply. For children also enforce their
    /// effective roots, without granting access to the parent's external files.
    fn check_file(&self, session: &SessionId, path: &Path, access: sessions::Until) -> Result<()> {
        if let sessions::Until::Work(work) = access {
            ensure!(!work.is_cancelled(), t::request_denied());
        }
        let sessions = self.sessions.lock().unwrap();
        ensure!(sessions.may_work(session), t::request_denied());
        if !sessions.is_main(session) {
            self.relative(path)?;
            let roots = sessions.roots(session);
            ensure!(
                roots
                    .iter()
                    .any(|root| root.is_absolute() && path.starts_with(root)),
                t::request_denied()
            );
        }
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

    pub fn read(
        &self,
        r: ReadTextFileRequest,
        access: sessions::Until,
    ) -> Result<ReadTextFileResponse> {
        let mut revisions = self.revisions.lock().unwrap();
        self.check_file(&r.session_id, &r.path, access)?;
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
            revisions.remove(&(r.session_id, self.relative(&r.path)?.to_owned()));
            text.to_string()
        } else {
            let path = self.relative(&r.path)?;
            let DocumentRead::Text(doc) = DocumentService::open(&self.root)?.read_document(path)?
            else {
                bail!(t::request_denied())
            };
            let key = (r.session_id, path.to_owned());
            revisions.insert(key, (doc.revision.hash(), doc.utf8_bom));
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

    pub fn write(
        &self,
        r: WriteTextFileRequest,
        access: sessions::Until,
    ) -> Result<WriteTextFileResponse> {
        let mut revisions = self.revisions.lock().unwrap();
        self.check_file(&r.session_id, &r.path, access)?;
        let path = self.relative(&r.path)?;
        ensure!(self.buffers.get(&r.path).is_none(), t::file_conflict());
        // Without a prior read only create_new is safe.
        let key = (r.session_id, path.to_owned());
        let mut content = r.content;
        if revisions.get(&key).is_some_and(|(_, bom)| *bom) && !content.starts_with('\u{feff}') {
            content.insert(0, '\u{feff}');
        }
        let result = DocumentService::open(&self.root)?.write_document(
            path,
            content.as_bytes(),
            revisions.get(&key).map(|(hash, _)| hash),
        )?;
        let DocumentWrite::Saved(hash) = result else {
            bail!(t::file_conflict())
        };
        revisions.insert(key, (hash, content.starts_with('\u{feff}')));
        Ok(WriteTextFileResponse::new())
    }

    pub fn create(&self, r: CreateTerminalRequest) -> Result<CreateTerminalResponse> {
        let mut sessions = self.terminals(&r.session_id)?;
        let roots = sessions.roots(&r.session_id);
        let cwd = r.cwd.as_deref().unwrap_or(&roots[0]);
        ensure!(cwd.is_absolute(), t::request_denied());
        let cwd = cwd.canonicalize()?;
        ensure!(
            cwd.starts_with(self.root.canonicalize()?)
                && roots.iter().any(|root| root.is_absolute()
                    && root.canonicalize().is_ok_and(|base| cwd.starts_with(base))),
            t::request_denied()
        );
        let terms = &mut sessions.terminals;
        let own = terms.values().filter(|(owner, _)| *owner == r.session_id);
        ensure!(
            own.count() < TERMINALS && terms.len() < ALL_TERMINALS,
            t::request_denied()
        );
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
        terms.insert(id.clone(), (r.session_id, command));
        Ok(CreateTerminalResponse::new(id))
    }

    pub fn output(&self, r: TerminalOutputRequest) -> Result<TerminalOutputResponse> {
        let sessions = self.terminals(&r.session_id)?;
        let terms = &sessions.terminals;
        let term = own(terms, &r.session_id, &r.terminal_id)?;
        let exit = term.exit.borrow().map(status);
        let (text, truncated) = term.output();
        Ok(TerminalOutputResponse::new(text, truncated).exit_status(exit))
    }

    pub fn kill(&self, r: KillTerminalRequest) -> Result<KillTerminalResponse> {
        let sessions = self.terminals(&r.session_id)?;
        let terms = &sessions.terminals;
        own(terms, &r.session_id, &r.terminal_id)?.kill();
        Ok(KillTerminalResponse::new())
    }

    pub fn release(&self, r: ReleaseTerminalRequest) -> Result<ReleaseTerminalResponse> {
        let mut sessions = self.terminals(&r.session_id)?;
        let terms = &mut sessions.terminals;
        own(terms, &r.session_id, &r.terminal_id)?;
        terms.remove(&r.terminal_id);
        Ok(ReleaseTerminalResponse::new())
    }

    pub fn wait(
        &self,
        r: WaitForTerminalExitRequest,
    ) -> Result<tokio::sync::watch::Receiver<Option<ExitStatus>>> {
        let sessions = self.terminals(&r.session_id)?;
        let terms = &sessions.terminals;
        Ok(own(terms, &r.session_id, &r.terminal_id)?.exit.clone())
    }
}
pub(super) async fn waited(
    mut exit: tokio::sync::watch::Receiver<Option<ExitStatus>>,
) -> Result<WaitForTerminalExitResponse> {
    let result = exit.wait_for(Option::is_some).await?;
    Ok(WaitForTerminalExitResponse::new(status(result.unwrap())))
}
