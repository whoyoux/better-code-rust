//! In-memory single-session engine. The UI never drives a process or protocol directly.
use anyhow::{Result, bail};
use bc_core::{AgentOutcome, Run, RunEvent, RunId, RunStatus};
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

pub struct Process {
    pub directory: PathBuf,
    pub input: Box<dyn AsyncWrite + Unpin + Send>,
    pub output: Box<dyn AsyncRead + Unpin + Send>,
    /// Dropping this future must terminate the child and its process group.
    pub exit: BoxFuture<'static, std::io::Result<ExitStatus>>,
}

pub trait Launcher: Send + Sync {
    fn launch_temporary(&self, profile: Profile) -> Result<Process>;
}

pub struct Prompt {
    pub id: RunId,
    pub text: String,
    pub cancel: oneshot::Receiver<()>,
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

#[derive(Debug)]
pub enum Event {
    Ready(Option<String>),
    Started(RunId),
    Text(RunId, String),
    PermissionRequested(RunId, PermissionRequest),
    /// The agent got an answer (the user's choice, or cancellation) for this request id.
    PermissionResolved(RunId, u64),
    Finished(RunId, AgentOutcome),
    Disconnected(String),
}

pub trait AgentDriver: Send + Sync {
    fn run(
        &self,
        profile: Profile,
        prompts: mpsc::Receiver<Prompt>,
        events: mpsc::Sender<Event>,
    ) -> BoxFuture<'static, Result<()>>;
}

#[derive(Clone)]
pub struct EngineHandle {
    runtime: Handle,
    driver: Arc<dyn AgentDriver>,
}

impl EngineHandle {
    pub fn new(runtime: Handle, driver: Arc<dyn AgentDriver>) -> Self {
        Self { runtime, driver }
    }

    pub fn connect(&self, profile: Profile) -> (Session, mpsc::Receiver<Event>) {
        let (sender, prompts) = mpsc::channel(1);
        let (events, receiver) = mpsc::channel(128);
        let driver = self.driver.clone();
        let task = self.runtime.spawn(async move {
            if let Err(error) = driver.run(profile, prompts, events.clone()).await {
                let _ = events.send(Event::Disconnected(format!("{error:#}"))).await;
            }
        });
        (
            Session {
                task,
                sender,
                pending: None,
                cancel: None,
                run: None,
                ready: false,
                closed: false,
            },
            receiver,
        )
    }
}

/// One session owns one process and at most one active turn.
pub struct Session {
    task: JoinHandle<()>,
    sender: mpsc::Sender<Prompt>,
    pending: Option<Prompt>,
    cancel: Option<oneshot::Sender<()>>,
    run: Option<Run>,
    ready: bool,
    closed: bool,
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

    pub fn send(&mut self, text: String) -> Result<RunId> {
        if self.closed || self.busy() || text.trim().is_empty() {
            bail!("Nie można wysłać wiadomości w tej sesji.");
        }
        let id = RunId(self.run.map_or(1, |run| run.id.0 + 1));
        let (cancel, receiver) = oneshot::channel();
        let prompt = Prompt {
            id,
            text,
            cancel: receiver,
        };
        if self.ready {
            self.sender
                .try_send(prompt)
                .map_err(|_| anyhow::anyhow!("Agent jest niedostępny."))?;
        } else {
            self.pending = Some(prompt);
        }
        self.cancel = Some(cancel);
        self.run = Some(Run {
            id,
            status: RunStatus::Running,
        });
        Ok(id)
    }

    pub fn stop(&mut self) {
        let Some(run) = self.run else { return };
        let Some(next) = run.transition(run.id, RunEvent::CancelRequested) else {
            return;
        };
        self.run = Some(next);
        if self.pending.take().is_some() {
            // The first prompt has never left this process.
            self.apply(&Event::Finished(run.id, AgentOutcome::Cancelled));
        } else if let Some(cancel) = self.cancel.take() {
            let _ = cancel.send(());
        }
    }

    /// Reject events from an earlier turn or a dead connection.
    pub fn apply(&mut self, event: &Event) -> bool {
        if self.closed {
            return false;
        }
        match event {
            Event::Ready(_) => {
                self.ready = true;
                if let Some(prompt) = self.pending.take() {
                    let _ = self.sender.try_send(prompt);
                }
            }
            Event::Started(id)
            | Event::Text(id, _)
            | Event::PermissionRequested(id, _)
            | Event::PermissionResolved(id, _) => {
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
            Event::Disconnected(_) => {
                self.closed = true;
                self.ready = false;
                self.pending = None;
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
