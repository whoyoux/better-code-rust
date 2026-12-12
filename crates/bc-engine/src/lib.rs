//! Sessions, turns and their persistence. The UI never drives a process or protocol directly.
mod pump;
pub mod store;

use anyhow::{Result, bail};
use bc_core::{AgentOutcome, Run, RunEvent, RunId, RunStatus, ThreadId};
use futures::future::BoxFuture;
use std::{
    fmt,
    path::PathBuf,
    process::ExitStatus,
    sync::{Arc, Mutex},
};
use tokio::{
    io::{AsyncRead, AsyncWrite},
    runtime::Handle,
    sync::{mpsc, oneshot},
    task::JoinHandle,
};

pub use store::{Change, MemoryStore, Millis, StateStore, StoredPermission, StoredRun, ThreadInfo};

#[derive(Clone, Copy, Debug)]
pub struct Profile {
    pub name: &'static str,
    pub model_env: &'static str,
    pub entry: &'static str,
    pub args: &'static [&'static str],
    /// Extra environment for this agent's process only.
    pub env: &'static [(&'static str, &'static str)],
    /// Write blank keepalive lines to stdin during a turn (Windows pipe workaround).
    pub stdin_keepalive: bool,
}

/// Where an agent works. Scratch directories are owned by the application and
/// persist with the thread, so a later session can load the agent's own history.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Workdir {
    Project(PathBuf),
    Scratch(ThreadId),
}

/// How to open the agent session.
#[derive(Clone, Debug)]
pub struct SessionPlan {
    pub workdir: Workdir,
    /// Agent session id saved for this thread, to `session/load` when supported.
    pub resume: Option<String>,
    /// Mode id to switch to once the session is open, if the agent offers it.
    pub mode: Option<String>,
}

/// One of the agent's own session modes, shown as the agent names it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ModeChoice {
    pub id: String,
    pub name: String,
    pub description: Option<String>,
}

/// The agent's modes (ACP config option of category `mode`, or the older
/// `modes` field) and the one in effect. A mode is never emulated: the agent
/// applies it and still asks for permission where its mode says so.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Modes {
    pub current: String,
    pub choices: Vec<ModeChoice>,
}

impl Modes {
    pub fn get(&self, id: &str) -> Option<&ModeChoice> {
        self.choices.iter().find(|choice| choice.id == id)
    }
}

pub struct Process {
    /// Absolute working directory of the agent.
    pub directory: PathBuf,
    pub input: Box<dyn AsyncWrite + Unpin + Send>,
    pub output: Box<dyn AsyncRead + Unpin + Send>,
    /// Dropping this future must terminate the child and its process group.
    pub exit: BoxFuture<'static, std::io::Result<ExitStatus>>,
}

pub trait Launcher: Send + Sync {
    fn launch(&self, profile: Profile, workdir: &Workdir) -> Result<Process>;
}

pub struct Prompt {
    pub id: RunId,
    pub text: String,
    pub cancel: oneshot::Receiver<()>,
}

/// What a session asks of its agent, one at a time, between turns.
pub enum Command {
    Prompt(Prompt),
    SetMode(String),
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PermissionKind {
    AllowOnce,
    AllowAlways,
    RejectOnce,
    RejectAlways,
    Other,
}

impl PermissionKind {
    pub fn allows(self) -> bool {
        matches!(self, Self::AllowOnce | Self::AllowAlways)
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PermissionOption {
    pub id: String,
    pub label: String,
    pub kind: PermissionKind,
}

/// A tool call waiting for the user's decision. Clones share one reply slot,
/// so only the first answer reaches the agent.
#[derive(Clone)]
pub struct PermissionRequest {
    pub id: u64,
    pub title: String,
    pub options: Vec<PermissionOption>,
    reply: Arc<Mutex<Option<oneshot::Sender<String>>>>,
}

impl PermissionRequest {
    pub fn new(
        id: u64,
        title: String,
        options: Vec<PermissionOption>,
    ) -> (Self, oneshot::Receiver<String>) {
        let (reply, answer) = oneshot::channel();
        let request = Self {
            id,
            title,
            options,
            reply: Arc::new(Mutex::new(Some(reply))),
        };
        (request, answer)
    }

    /// Sends the chosen option. False if it is unknown, already answered or expired.
    pub fn answer(&self, option: &str) -> bool {
        if !self.options.iter().any(|o| o.id == option) {
            return false;
        }
        let reply = self.reply.lock().ok().and_then(|mut slot| slot.take());
        reply.is_some_and(|reply| reply.send(option.to_owned()).is_ok())
    }
}

impl fmt::Debug for PermissionRequest {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("PermissionRequest")
            .field("id", &self.id)
            .field("title", &self.title)
            .field("options", &self.options)
            .finish_non_exhaustive()
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Ready {
    pub model: Option<String>,
    /// The agent's session id, stored to resume the thread later.
    pub session: String,
    /// True when the agent loaded the saved session with its earlier turns.
    pub resumed: bool,
    pub modes: Option<Modes>,
}

#[derive(Debug)]
pub enum Event {
    Ready(Ready),
    Started(RunId),
    Text(RunId, String),
    PermissionRequested(RunId, PermissionRequest),
    /// The agent got an answer for this request id: the chosen option id, or
    /// `None` when it was cancelled.
    PermissionResolved(RunId, u64, Option<String>),
    Finished(RunId, AgentOutcome),
    /// The mode now in effect, after our request or the agent's own switch.
    ModeChanged(String),
    /// A requested mode change did not happen; the reason is for the user.
    ModeFailed(String),
    Disconnected(String),
}

pub trait AgentDriver: Send + Sync {
    fn run(
        &self,
        profile: Profile,
        plan: SessionPlan,
        commands: mpsc::Receiver<Command>,
        events: mpsc::Sender<Event>,
    ) -> BoxFuture<'static, Result<()>>;
}

#[derive(Clone)]
pub struct EngineHandle {
    runtime: Handle,
    driver: Arc<dyn AgentDriver>,
    store: Arc<dyn StateStore>,
}

impl EngineHandle {
    pub fn new(runtime: Handle, driver: Arc<dyn AgentDriver>, store: Arc<dyn StateStore>) -> Self {
        Self {
            runtime,
            driver,
            store,
        }
    }

    pub fn new_thread_id() -> ThreadId {
        ThreadId(uuid::Uuid::now_v7().as_u128())
    }

    /// Runs store work on the engine runtime; the result can be awaited on any executor.
    fn on_runtime<T: Send + 'static>(
        &self,
        work: BoxFuture<'static, Result<T>>,
    ) -> BoxFuture<'static, Result<T>> {
        let task = self.runtime.spawn(work);
        Box::pin(async move { task.await? })
    }

    /// Saved threads, most recent first.
    pub fn threads(&self) -> BoxFuture<'static, Result<Vec<ThreadInfo>>> {
        self.on_runtime(self.store.threads())
    }

    pub fn history(&self, thread: ThreadId) -> BoxFuture<'static, Result<Vec<StoredRun>>> {
        self.on_runtime(self.store.history(thread))
    }

    /// Hides the thread from the list. Its turns stay stored.
    pub fn archive(&self, thread: ThreadId) -> BoxFuture<'static, Result<()>> {
        self.on_runtime(self.store.commit(vec![Change::ArchiveThread(thread)]))
    }

    /// Opens an agent session for `thread`, resuming `plan.resume` if the agent
    /// can. Every prompt is stored before it reaches the agent, so a crash can
    /// never send it twice.
    pub fn connect(
        &self,
        thread: ThreadId,
        profile: Profile,
        plan: SessionPlan,
    ) -> (Session, mpsc::Receiver<Event>) {
        let (sender, prompts) = mpsc::channel(1);
        let (events, receiver) = mpsc::channel(128);
        let driver = self.driver.clone();
        let store = self.store.clone();
        let task = self.runtime.spawn(async move {
            let (to_driver, driver_commands) = mpsc::channel(1);
            let (driver_events, from_driver) = mpsc::channel(128);
            let project = match &plan.workdir {
                Workdir::Project(path) => Some(path.clone()),
                Workdir::Scratch(_) => None,
            };
            let run = driver.run(profile, plan, driver_commands, driver_events.clone());
            let agent = AbortOnDrop(tokio::spawn(async move {
                if let Err(error) = run.await {
                    let _ = driver_events
                        .send(Event::Disconnected(format!("{error:#}")))
                        .await;
                }
            }));
            pump::run(
                pump::Pump {
                    store,
                    thread,
                    profile: profile.name,
                    project,
                    ui: events,
                    to_driver,
                },
                prompts,
                from_driver,
            )
            .await;
            drop(agent);
        });
        (
            Session {
                task,
                sender,
                cancel: None,
                run: None,
                ready: false,
                closed: false,
                switching: false,
            },
            receiver,
        )
    }
}

struct AbortOnDrop(JoinHandle<()>);
impl Drop for AbortOnDrop {
    fn drop(&mut self) {
        self.0.abort();
    }
}

/// One session owns one process and at most one active turn.
pub struct Session {
    task: JoinHandle<()>,
    sender: mpsc::Sender<Command>,
    cancel: Option<oneshot::Sender<()>>,
    run: Option<Run>,
    ready: bool,
    closed: bool,
    /// A mode change sent to the agent and not yet confirmed or refused.
    switching: bool,
}

impl Session {
    pub fn current(&self) -> Option<Run> {
        self.run
    }
    pub fn busy(&self) -> bool {
        matches!(
            self.run.map(|r| r.status),
            Some(RunStatus::Running | RunStatus::Cancelling)
        )
    }
    pub fn ready(&self) -> bool {
        self.ready
    }
    pub fn closed(&self) -> bool {
        self.closed
    }
    pub fn switching(&self) -> bool {
        self.switching
    }

    /// Asks the agent to switch modes. Only between turns of an open session.
    pub fn set_mode(&mut self, mode: String) -> Result<()> {
        if self.closed || !self.ready || self.busy() || self.switching {
            bail!("Tryb można zmienić tylko między turami połączonej sesji.");
        }
        self.sender
            .try_send(Command::SetMode(mode))
            .map_err(|_| anyhow::anyhow!("Agent jest niedostępny."))?;
        self.switching = true;
        Ok(())
    }

    pub fn send(&mut self, text: String) -> Result<RunId> {
        if self.closed || self.busy() || self.switching || text.trim().is_empty() {
            bail!("Nie można wysłać wiadomości w tej sesji.");
        }
        let id = RunId(uuid::Uuid::now_v7().as_u128());
        let (cancel, receiver) = oneshot::channel();
        self.sender
            .try_send(Command::Prompt(Prompt {
                id,
                text,
                cancel: receiver,
            }))
            .map_err(|_| anyhow::anyhow!("Agent jest niedostępny."))?;
        self.cancel = Some(cancel);
        self.run = Some(Run {
            id,
            status: RunStatus::Running,
        });
        Ok(id)
    }

    /// Asks the agent to stop. The turn ends when the agent confirms it
    /// (or at once, by the engine, if the prompt has not been sent yet).
    pub fn stop(&mut self) {
        let Some(run) = self.run else { return };
        let Some(next) = run.transition(run.id, RunEvent::CancelRequested) else {
            return;
        };
        self.run = Some(next);
        if let Some(cancel) = self.cancel.take() {
            let _ = cancel.send(());
        }
    }

    /// Reject events from an earlier turn or a dead connection.
    pub fn apply(&mut self, event: &Event) -> bool {
        if self.closed {
            return false;
        }
        match event {
            Event::Ready(_) => self.ready = true,
            Event::Started(id)
            | Event::Text(id, _)
            | Event::PermissionRequested(id, _)
            | Event::PermissionResolved(id, ..) => {
                return self.busy() && self.run.is_some_and(|run| run.id == *id);
            }
            Event::Finished(id, outcome) => {
                let Some(next) = self
                    .run
                    .and_then(|r| r.transition(*id, RunEvent::AgentFinished(*outcome)))
                else {
                    return false;
                };
                self.run = Some(next);
                self.cancel = None;
            }
            Event::ModeChanged(_) | Event::ModeFailed(_) => self.switching = false,
            Event::Disconnected(_) => {
                self.closed = true;
                self.ready = false;
                self.switching = false;
                self.cancel = None;
                if let Some(run) = self.run {
                    self.run = run.transition(run.id, RunEvent::ProcessLost).or(Some(run));
                }
            }
        }
        true
    }
}

impl Drop for Session {
    fn drop(&mut self) {
        self.task.abort();
    }
}
