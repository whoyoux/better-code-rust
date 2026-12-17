//! Sessions, turns and their persistence. The UI never drives a process or protocol directly.
pub mod attachments;
pub mod checkpoints;
mod children;
pub mod defaults;
pub mod error;
pub mod files;
pub mod language;
pub mod pdf;
pub mod providers;
mod pump;
pub mod question;
mod queue;
mod replay;
pub mod repository;
pub mod search;
pub mod secrets;
pub mod store;
pub mod subagent;
pub mod terminal;
mod tools;
mod trust;
pub mod updates;
pub mod usage;

use anyhow::{Result, bail};
use bc_core::{AgentOutcome, Run, RunEvent, RunId, RunStatus, ThreadId};
use bc_i18n::engine as t;
use futures::future::BoxFuture;
use queue::Control;
use std::{
    fmt,
    path::PathBuf,
    process::ExitStatus,
    sync::{
        Arc, Mutex,
        atomic::{AtomicBool, Ordering},
    },
    time::Instant,
};
use tokio::{
    io::{AsyncRead, AsyncWrite},
    runtime::Handle,
    sync::{mpsc, oneshot},
    task::JoinHandle,
};
use tracing::{info, warn};

pub use attachments::{Attachment, Attachments, Content, ImageKind, Source};
pub use checkpoints::{Checkpoint, Checkpoints, Interrupted, Kept, Obstacle, Planned, UndoPlan};
pub use files::{
    FileAction, FileEntry, FileFormat, FileRevision, FileText, FileView, FileWrite, GitMark,
    GitView, LineBreak, NotReplaced, PreviewFrame, PreviewImage, ProjectFiles, Replacement,
};
pub use language::{
    CodeCommand, CodeDocument, CodePhase, CodeProblems, CodeProject, CodeReply, CodeText,
    LanguageStatus, Languages, NoAnswer,
};
pub use providers::{
    AuthKind, AuthMethod, CommandLine, InstallEvent, InstallFile, InstallPlan, InstallStage,
    Installable, Installation, LoginOutcome, Logout, LogoutOutcome, ProviderState, ProviderStatus,
    Providers, SignInCheck, SignInReply,
};
pub use queue::{PauseReason, Queue, QueueChange, QueueReply, QueuedMessage};
pub use repository::{
    Branch, Branches, ChangeSource, ChangedFile, Changes, Comparison, Outgoing, Publishing,
    Repository,
};
pub use store::{
    Change, ChoiceName, ColorMode, Draft, MemoryStore, Millis, ModelCatalog, ModelPreference,
    StateStore, StoredPermission, StoredRun, StoredThought, StoredTool, ThreadInfo, UnsavedFile,
};
pub use subagent::{
    MessagePatch, Party, Peer, StoredMessage, StoredSubagent, Subagent, SubagentActivity,
    SubagentEntry, SubagentHistory, SubagentId, SubagentMessage, SubagentPatch, SubagentReplay,
    SubagentRequest, SubagentState, ToolPatch,
};
pub use terminal::{Terminal, Terminals};
pub use tools::{Place, ToolCall, ToolContent, ToolKind, ToolStatus};
pub use updates::{
    DisabledReason, DownloadEvent, ReadyUpdate, Schedule, UpdateError, UpdateMode, UpdatePhase,
    UpdateSource, UpdateState, UpdateSummary, Updates,
};

/// A session setting the agent offers as a list of choices.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub enum Setting {
    /// Permission or work mode (ACP config option category `mode`).
    Mode,
    Model,
    /// Reasoning effort (category `thought_level`).
    Effort,
}

impl Setting {
    pub const ALL: [Setting; 3] = [Setting::Model, Setting::Effort, Setting::Mode];
}

/// A value chosen per thread for each setting, by the agent's id.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Picks {
    pub mode: Option<String>,
    pub model: Option<String>,
    pub effort: Option<String>,
}

impl Picks {
    pub fn get(&self, setting: Setting) -> Option<&str> {
        match setting {
            Setting::Mode => self.mode.as_deref(),
            Setting::Model => self.model.as_deref(),
            Setting::Effort => self.effort.as_deref(),
        }
    }

    pub fn set(&mut self, setting: Setting, value: Option<String>) {
        *match setting {
            Setting::Mode => &mut self.mode,
            Setting::Model => &mut self.model,
            Setting::Effort => &mut self.effort,
        } = value;
    }
}

#[derive(Clone, Copy, Debug)]
pub struct Profile {
    /// Stored with every thread; never renamed. The UI shows its own label.
    pub name: &'static str,
    /// Folder name of its own adapter install (`agents/v2/<id>`).
    pub id: &'static str,
    /// npm package of the adapter, whose `package.json` gives the version.
    pub package: &'static str,
    pub model_env: &'static str,
    /// Script under `node_modules` that serves ACP.
    pub entry: &'static str,
    pub args: &'static [&'static str],
    /// Extra environment for this agent's process only.
    pub env: &'static [(&'static str, &'static str)],
    /// Write blank keepalive lines to stdin during a turn (Windows pipe workaround).
    pub stdin_keepalive: bool,
    /// The provider's own passive sign-in status command.
    pub sign_in: SignInCheck,
    /// Arguments to `entry` that sign out in a terminal, when the adapter
    /// offers no ACP `logout`. Empty: none.
    pub cli_logout: &'static [&'static str],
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
    /// Settings to switch to once the session is open, if the agent offers them.
    pub picks: Picks,
}

/// One choice of a setting, as the agent names it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Choice {
    pub id: String,
    pub name: String,
    pub description: Option<String>,
    /// The agent's own group heading, if it groups the list.
    pub group: Option<String>,
}

/// The agent's choices for one setting and the one in effect. Nothing is
/// emulated: the agent applies a mode and still asks for permission where
/// its mode says so.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Choices {
    pub current: String,
    pub choices: Vec<Choice>,
}

impl Choices {
    pub fn get(&self, id: &str) -> Option<&Choice> {
        self.choices.iter().find(|choice| choice.id == id)
    }
    /// The display name of a choice, or its id when the agent does not list it.
    pub fn name_of<'a>(&'a self, id: &'a str) -> &'a str {
        self.get(id).map_or(id, |choice| &choice.name)
    }
}

/// A command the agent runs when a message begins with `/` and its name.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct AgentCommand {
    /// Without the slash.
    pub name: String,
    pub description: String,
    /// What may follow the name, in the agent's words.
    pub hint: Option<String>,
}

/// What the open session offers for each setting.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct SessionOptions {
    pub mode: Option<Choices>,
    pub model: Option<Choices>,
    pub effort: Option<Choices>,
}

impl SessionOptions {
    pub fn get(&self, setting: Setting) -> Option<&Choices> {
        match setting {
            Setting::Mode => self.mode.as_ref(),
            Setting::Model => self.model.as_ref(),
            Setting::Effort => self.effort.as_ref(),
        }
    }

    pub fn get_mut(&mut self, setting: Setting) -> &mut Option<Choices> {
        match setting {
            Setting::Mode => &mut self.mode,
            Setting::Model => &mut self.model,
            Setting::Effort => &mut self.effort,
        }
    }

    /// The model in effect, if the agent reports one.
    pub fn model(&self) -> Option<&str> {
        self.model.as_ref().map(|m| m.current.as_str())
    }

    /// The value in effect for each setting.
    pub fn current(&self) -> Picks {
        let mut picks = Picks::default();
        for setting in Setting::ALL {
            picks.set(setting, self.get(setting).map(|c| c.current.clone()));
        }
        picks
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

    /// Conversations and explicit session probes may use a stored key.
    /// Passive inspection and account login/logout always use plain launch.
    fn launch_session(
        &self,
        profile: Profile,
        workdir: &Workdir,
    ) -> BoxFuture<'static, Result<Process>> {
        Box::pin(std::future::ready(self.launch(profile, workdir)))
    }
}

pub struct Prompt {
    pub id: RunId,
    pub text: String,
    pub attachments: Vec<Attachment>,
    /// The attachments as the agent gets them; filled just before sending.
    pub content: Vec<Content>,
    pub cancel: oneshot::Receiver<()>,
}

/// What a session asks of its agent, one at a time.
pub enum Command {
    /// Only between turns, as is `Set`.
    Prompt(Prompt),
    Set(Setting, String),
    /// Ends the work of one subagent, at any time. Nothing happens if the
    /// agent does not allow it; otherwise its next state confirms it.
    StopSubagent(SubagentId),
    /// Cancel autonomous work of the parent after this prompt ended.
    StopBackground(RunId),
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
    /// The change or details the user is asked to approve.
    pub content: Vec<ToolContent>,
    /// The tool's input, bounded and ready to show, for a call that has no
    /// content. Only the open card holds it; it is never stored.
    pub arguments: Option<String>,
    /// Who asks, `None` for the main agent. Such a request can outlast the turn.
    pub subagent: Option<SubagentId>,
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
            content: Vec::new(),
            arguments: None,
            subagent: None,
            reply: Arc::new(Mutex::new(Some(reply))),
        };
        (request, answer)
    }

    pub fn with_content(mut self, content: Vec<ToolContent>) -> Self {
        self.content = content;
        self
    }

    pub fn with_arguments(mut self, arguments: Option<String>) -> Self {
        self.arguments = arguments;
        self
    }

    pub fn from_subagent(mut self, subagent: Option<SubagentId>) -> Self {
        self.subagent = subagent;
        self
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
    /// The agent's session id, stored to resume the thread later.
    pub session: String,
    /// True when the agent loaded the saved session with its earlier turns.
    pub resumed: bool,
    /// The agent takes images in a message.
    pub images: bool,
    pub options: SessionOptions,
}

impl Ready {
    /// The model in effect, if the agent reports one.
    pub fn model(&self) -> Option<&str> {
        self.options.model()
    }
}

#[derive(Debug)]
pub enum Event {
    Ready(Ready),
    Started(RunId),
    Text(RunId, String),
    /// Reasoning the agent shows, to append to this block of the turn. Blocks
    /// are numbered from 0; a new one takes its place in the answer.
    Thought(RunId, u32, String),
    /// Between turns only the session's context and spend can change.
    Usage(Option<RunId>, usage::UsageUpdate),
    Quota(usage::QuotaSource, Vec<usage::QuotaWindow>),
    /// A tool call started or changed. Of the turn that started it, which can
    /// be the one before when its result comes late.
    Tool(RunId, ToolCall),
    PermissionRequested(RunId, PermissionRequest),
    /// The agent got an answer for this request id: the chosen option id, or
    /// `None` when it was cancelled.
    PermissionResolved(RunId, u64, Option<String>),
    QuestionAsked(RunId, question::AgentQuestion),
    /// The agent got this reply, or `None` when the question was cancelled.
    QuestionResolved(RunId, u64, Option<question::Reply>),
    /// After it, an agent with subagents can still add to this turn until the
    /// next one begins: text, reasoning, tools and requests.
    Finished(RunId, AgentOutcome),
    /// A subagent was started or changed, also between turns. Comes before
    /// anything else about it. A loaded conversation lists its subagents before
    /// `Ready`. After `Disconnected` no state is confirmed.
    Subagent(Subagent),
    /// Part of a subagent's own conversation, also between turns.
    SubagentActivity(SubagentId, SubagentActivity),
    /// The same from a driver that may not know the whole message or tool call.
    /// The window gets a `SubagentActivity` instead.
    SubagentPatched(SubagentId, SubagentPatch),
    /// A driver sends what a loaded conversation says the subagent did before,
    /// after naming it. The window gets this, empty, only when the stored
    /// conversation has changed by it and has to be read again.
    SubagentReplayed(SubagentId, Vec<SubagentEntry>),
    /// The answer to [`Session::read_subagent`]. The conversation has everything
    /// that was told of the subagent before this event and nothing after it.
    /// `None` for an unknown subagent; an error is for the user.
    SubagentRead(SubagentId, Result<Option<Box<SubagentHistory>>, String>),
    /// What the turn changed in the project. Follows its end.
    Checkpoint(Checkpoint),
    /// The queue was paused or resumed, or could not go on.
    Queue(Queue),
    /// The next queued message became a turn; it is already stored.
    Dequeued(QueuedMessage, Queue),
    /// An attachment could not be sent; the reason is for the user. The agent
    /// got nothing. The turn named here is undone and its message goes back
    /// to the composer; without one the message is still first in the queue.
    NotSent(Option<RunId>, String),
    /// Everything the session offers after a change we asked for (a new
    /// model can bring other effort levels).
    Options(SessionOptions),
    /// An updated session catalog, e.g. a new model list. A user-requested
    /// change stays pending until its own result arrives.
    Offered(SessionOptions),
    /// The value now in effect after the agent switched it itself.
    Changed(Setting, String),
    /// The commands the agent takes now, instead of the earlier ones. Can come
    /// before `Ready`.
    Commands(Vec<AgentCommand>),
    /// A requested change did not happen; the reason is for the user.
    ChangeFailed(Setting, String),
    Disconnected(String),
}

pub trait AgentDriver: Send + Sync {
    fn run_with_buffers(
        &self,
        profile: Profile,
        plan: SessionPlan,
        commands: mpsc::Receiver<Command>,
        events: mpsc::Sender<Event>,
        _buffers: EditorBuffers,
    ) -> BoxFuture<'static, Result<()>> {
        self.run(profile, plan, commands, events)
    }

    fn run(
        &self,
        profile: Profile,
        plan: SessionPlan,
        commands: mpsc::Receiver<Command>,
        events: mpsc::Sender<Event>,
    ) -> BoxFuture<'static, Result<()>>;
}

/// Text visible to this engine's agents, independent of recovery writes.
#[derive(Clone, Default)]
pub struct EditorBuffers(Arc<std::sync::Mutex<std::collections::HashMap<PathBuf, Arc<str>>>>);

impl EditorBuffers {
    pub fn get(&self, path: &std::path::Path) -> Option<Arc<str>> {
        self.0.lock().unwrap().get(path).cloned()
    }
    pub fn update(&self, path: PathBuf, text: Option<String>) {
        let mut files = self.0.lock().unwrap();
        if let Some(text) = text {
            files.insert(path, text.into());
        } else {
            files.remove(&path);
        }
    }
}

#[derive(Clone)]
pub struct EngineHandle {
    pub buffers: EditorBuffers,
    runtime: Handle,
    driver: Arc<dyn AgentDriver>,
    store: Arc<dyn StateStore>,
    providers: Option<Arc<dyn Providers>>,
    files: Option<Arc<dyn ProjectFiles>>,
    repository: Option<Arc<dyn Repository>>,
    checkpoints: Option<Arc<dyn Checkpoints>>,
    saved: checkpoints::Saved,
    attachments: Option<Arc<dyn Attachments>>,
    languages: Option<Arc<dyn Languages>>,
    terminals: Option<Arc<dyn Terminals>>,
    trusted: trust::Trusted,
    /// Set when the application quits: no queue starts another turn.
    closing: Arc<AtomicBool>,
}

impl EngineHandle {
    pub fn new(runtime: Handle, driver: Arc<dyn AgentDriver>, store: Arc<dyn StateStore>) -> Self {
        Self {
            runtime,
            driver,
            store,
            providers: None,
            files: None,
            repository: None,
            checkpoints: None,
            saved: Default::default(),
            buffers: Default::default(),
            attachments: None,
            languages: None,
            terminals: None,
            trusted: Default::default(),
            closing: Arc::default(),
        }
    }

    /// Adds the read-only file panel (see [`files`]).
    pub fn with_files(mut self, files: Arc<dyn ProjectFiles>) -> Self {
        self.files = Some(files);
        self
    }

    /// Adds files and images in messages (see [`attachments`]).
    pub fn with_attachments(mut self, attachments: Arc<dyn Attachments>) -> Self {
        self.attachments = Some(attachments);
        self
    }

    fn attachment_ops(&self) -> Result<Arc<dyn Attachments>> {
        self.attachments
            .clone()
            .ok_or_else(|| anyhow::anyhow!(t::no_attachments()))
    }

    /// Prepares a file the user chose for a message.
    pub fn attach_file(&self, path: PathBuf) -> BoxFuture<'static, Result<Attachment>> {
        let ops = self.attachment_ops();
        self.on_runtime(Box::pin(async move { ops?.add_file(path).await }))
    }

    /// Prepares a pasted image for a message.
    pub fn attach_image(&self, bytes: Vec<u8>) -> BoxFuture<'static, Result<Attachment>> {
        let ops = self.attachment_ops();
        self.on_runtime(Box::pin(async move { ops?.add_image(bytes).await }))
    }

    /// Keeps a long text as a file for a message.
    pub fn attach_text(&self, text: String) -> BoxFuture<'static, Result<Attachment>> {
        let ops = self.attachment_ops();
        self.on_runtime(Box::pin(async move { ops?.add_text(text).await }))
    }

    /// The small image to show for an attachment; `None` for other files.
    pub fn thumbnail(&self, attachment: &Attachment) -> Option<PathBuf> {
        let Source::Image { sha256, .. } = &attachment.source else {
            return None;
        };
        Some(self.attachments.as_ref()?.thumbnail(sha256))
    }

    fn file_ops(&self) -> Result<Arc<dyn ProjectFiles>> {
        self.files
            .clone()
            .ok_or_else(|| anyhow::anyhow!(t::no_file_panel()))
    }

    /// The folder the agent of a chat works in.
    pub fn folder(&self, workdir: &Workdir) -> Result<PathBuf> {
        match workdir {
            Workdir::Project(path) => Ok(path.clone()),
            Workdir::Scratch(thread) => {
                let folder = self.file_ops()?.scratch(*thread)?;
                // Made by the application.
                self.trusted.add(folder.clone());
                Ok(folder)
            }
        }
    }

    pub fn list_files(
        &self,
        root: PathBuf,
        dir: PathBuf,
    ) -> BoxFuture<'static, Result<Vec<FileEntry>>> {
        let files = self.file_ops();
        self.on_runtime(Box::pin(async move { files?.list(root, dir).await }))
    }

    /// Every file of a project, to name one in a message.
    pub fn all_files(&self, root: PathBuf) -> BoxFuture<'static, Result<Vec<String>>> {
        let files = self.file_ops();
        self.on_runtime(Box::pin(async move { files?.all(root).await }))
    }

    pub fn change_file(
        &self,
        root: PathBuf,
        path: PathBuf,
        action: FileAction,
    ) -> BoxFuture<'static, Result<()>> {
        let files = self.file_ops();
        if !matches!(action, FileAction::Inspect) {
            self.saved.add(&root, &path);
        }
        match &action {
            FileAction::Rename(name) => self.saved.add(&root, &path.with_file_name(name)),
            FileAction::CreateFile(name) => self.saved.add(&root, &path.join(name)),
            _ => {}
        }
        self.on_runtime(Box::pin(
            async move { files?.change(root, path, action).await },
        ))
    }

    pub fn image_changed(
        &self,
        root: PathBuf,
        path: PathBuf,
        bytes: u64,
        modified: Option<std::time::SystemTime>,
    ) -> BoxFuture<'static, Result<bool>> {
        let files = self.file_ops();
        self.on_runtime(Box::pin(async move {
            files?.changed(root, path, bytes, modified).await
        }))
    }

    pub fn read_file(&self, root: PathBuf, path: PathBuf) -> BoxFuture<'static, Result<FileView>> {
        let files = self.file_ops();
        self.on_runtime(Box::pin(async move { files?.read(root, path).await }))
    }

    /// The password is used once and kept nowhere.
    pub fn open_pdf(
        &self,
        root: PathBuf,
        path: PathBuf,
        password: Option<String>,
    ) -> BoxFuture<'static, Result<pdf::PdfOpen>> {
        let files = self.file_ops();
        self.on_runtime(Box::pin(async move {
            files?.open_pdf(root, path, password).await
        }))
    }

    pub fn write_file(
        &self,
        root: PathBuf,
        path: PathBuf,
        text: String,
        format: FileFormat,
        expected: Option<FileRevision>,
    ) -> BoxFuture<'static, Result<FileWrite>> {
        let files = self.file_ops();
        let saved = self.saved.clone();
        self.on_runtime(Box::pin(async move {
            saved.add(&root, &path);
            files?.write(root, path, text, format, expected).await
        }))
    }

    /// Changes every file or none (see [`files::replace_all`]).
    pub fn replace_files(
        &self,
        root: PathBuf,
        changes: Vec<Replacement>,
    ) -> BoxFuture<'static, Result<Result<(), NotReplaced>>> {
        let files = self.file_ops();
        for change in &changes {
            self.saved.add(&root, &change.path);
        }
        self.on_runtime(Box::pin(async move {
            Ok(files::replace_all(&*files?, root, changes).await)
        }))
    }

    pub fn git_changes(&self, root: PathBuf) -> BoxFuture<'static, Result<Option<GitView>>> {
        if !self.trusted(&root) {
            return Box::pin(std::future::ready(Ok(None)));
        }
        let files = self.file_ops();
        self.on_runtime(Box::pin(async move { files?.git(root).await }))
    }

    /// Adds provider status, installation and sign-in (see [`providers`]).
    pub fn with_providers(mut self, providers: Arc<dyn Providers>) -> Self {
        self.providers = Some(providers);
        self
    }

    fn provider_ops(&self) -> Result<Arc<dyn Providers>> {
        self.providers
            .clone()
            .ok_or_else(|| anyhow::anyhow!(t::no_provider_settings()))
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

    pub fn history_page(
        &self,
        thread: ThreadId,
        span: store::Span,
    ) -> BoxFuture<'static, Result<store::HistoryPage>> {
        self.on_runtime(self.store.history_page(thread, span))
    }

    /// The subagents of a thread, each after the one that started it, also of
    /// earlier conversations of the agent: see [`SubagentId::chat`]. While
    /// they work, what the store has is up to half a second old.
    pub fn subagents(&self, thread: ThreadId) -> BoxFuture<'static, Result<Vec<StoredSubagent>>> {
        self.on_runtime(self.store.subagents(thread))
    }

    /// The conversation of one subagent, `None` if it is unknown.
    pub fn subagent_history(
        &self,
        thread: ThreadId,
        subagent: SubagentId,
    ) -> BoxFuture<'static, Result<Option<SubagentHistory>>> {
        self.on_runtime(self.store.subagent_history(thread, subagent))
    }

    /// What the user wrote last in a thread, the newest first.
    pub fn prompts(&self, thread: ThreadId) -> BoxFuture<'static, Result<Vec<String>>> {
        self.on_runtime(self.store.prompts(thread))
    }

    /// Turns of all chats with the typed words, the latest first.
    pub fn search(&self, typed: String) -> BoxFuture<'static, Result<Vec<search::SearchHit>>> {
        self.on_runtime(self.store.search(typed))
    }

    /// Numbers of the thread's turns that have every folded text of `needles`.
    pub fn find(
        &self,
        thread: ThreadId,
        needles: Vec<String>,
    ) -> BoxFuture<'static, Result<Vec<usize>>> {
        self.on_runtime(self.store.find(thread, needles))
    }

    pub fn remember_model(&self, model: ModelPreference) -> BoxFuture<'static, Result<()>> {
        self.on_runtime(self.store.commit(vec![Change::DefaultModel(model)]))
    }

    pub fn remember_color_mode(&self, mode: ColorMode) -> BoxFuture<'static, Result<()>> {
        self.on_runtime(self.store.commit(vec![Change::ColorMode(mode)]))
    }

    pub fn files_width(&self) -> BoxFuture<'static, Result<Option<u32>>> {
        self.on_runtime(self.store.files_width())
    }

    pub fn remember_files_width(&self, width: u32) -> BoxFuture<'static, Result<()>> {
        self.on_runtime(self.store.commit(vec![Change::FilesWidth(width)]))
    }

    /// Keeps messages that are not sent yet; an empty one is forgotten. The
    /// write is accepted before this returns, also when nobody waits for it.
    pub fn keep_drafts(&self, drafts: Vec<Draft>) -> BoxFuture<'static, Result<()>> {
        let changes = drafts.into_iter().map(Change::Draft).collect();
        self.on_runtime(self.store.commit(changes))
    }

    /// Keeps the text of an open file until it is saved. Like
    /// [`keep_drafts`](Self::keep_drafts) it needs no one to wait.
    pub fn keep_unsaved(&self, file: UnsavedFile) -> BoxFuture<'static, Result<()>> {
        self.on_runtime(self.store.commit(vec![Change::UnsavedFile(file)]))
    }

    pub fn forget_unsaved(&self, root: PathBuf, path: String) -> BoxFuture<'static, Result<()>> {
        self.on_runtime(
            self.store
                .commit(vec![Change::ForgetUnsaved { root, path }]),
        )
    }

    pub fn remember_choice_names(&self, names: Vec<ChoiceName>) -> BoxFuture<'static, Result<()>> {
        let changes = names.into_iter().map(Change::ChoiceName).collect();
        self.on_runtime(self.store.commit(changes))
    }

    /// Last reported quota windows by provider.
    pub fn quotas(&self) -> BoxFuture<'static, Result<usage::Quotas>> {
        self.on_runtime(self.store.quotas())
    }

    /// The model catalogs saved from earlier sessions.
    pub fn model_catalogs(&self) -> BoxFuture<'static, Result<Vec<ModelCatalog>>> {
        self.on_runtime(self.store.model_catalogs())
    }

    pub fn remember_models(&self, catalog: ModelCatalog) -> BoxFuture<'static, Result<()>> {
        self.on_runtime(self.store.commit(vec![Change::ModelCatalog(catalog)]))
    }

    /// Keeps a setting chosen for a saved thread while its agent is not
    /// connected. No-op until the thread exists.
    pub fn remember_pick(
        &self,
        thread: ThreadId,
        setting: Setting,
        value: String,
    ) -> BoxFuture<'static, Result<()>> {
        self.on_runtime(self.store.commit(vec![Change::Remember {
            thread,
            setting,
            value,
        }]))
    }

    /// Profile names the user switched off (PRV-02). All others are enabled.
    pub fn disabled_providers(&self) -> BoxFuture<'static, Result<Vec<String>>> {
        self.on_runtime(self.store.disabled_providers())
    }

    pub fn set_provider_enabled(
        &self,
        profile: &str,
        enabled: bool,
    ) -> BoxFuture<'static, Result<()>> {
        self.on_runtime(self.store.commit(vec![Change::EnableProvider {
            profile: profile.to_owned(),
            enabled,
        }]))
    }

    /// The provider's state. A disabled one is reported as such without any
    /// probe. `deep` also opens an ACP session in an empty temporary folder.
    pub fn provider_status(
        &self,
        profile: Profile,
        deep: bool,
    ) -> BoxFuture<'static, Result<ProviderStatus>> {
        let store = self.store.clone();
        let providers = self.provider_ops();
        self.on_runtime(Box::pin(async move {
            if store
                .disabled_providers()
                .await?
                .iter()
                .any(|p| p == profile.name)
            {
                return Ok(ProviderStatus::new(profile.name, ProviderState::Disabled));
            }
            let started = Instant::now();
            let status = providers?.status(profile, deep).await;
            info!(
                event = "provider.checked",
                provider = profile.id,
                state = status.state.name(),
                deep,
                ms = started.elapsed().as_millis() as u64
            );
            Ok(status)
        }))
    }

    /// Everything [`install`](Self::install) will download and run, to confirm first.
    pub fn install_plan(&self, profile: Profile) -> Result<InstallPlan> {
        self.provider_ops()?.install_plan(profile)
    }

    /// Runs the plan in the background. Keep the returned value while it runs:
    /// dropping it cancels the installation.
    pub fn install(&self, plan: InstallPlan) -> Installation {
        let (events, receiver) = mpsc::channel(256);
        let (cancel, cancelled) = oneshot::channel();
        let (kind, work) = match plan.program {
            Installable::Language(_) => (
                "language",
                self.install_language(plan, events.clone(), cancelled),
            ),
            Installable::Provider(_) => (
                "provider",
                match self.provider_ops() {
                    Ok(providers) => providers.install(plan, events.clone(), cancelled),
                    Err(error) => Box::pin(std::future::ready(Err(error))) as BoxFuture<_>,
                },
            ),
        };
        self.runtime.spawn(async move {
            let result = work.await;
            match &result {
                Ok(()) => info!(event = "program.installed", program = kind),
                Err(error) => warn!(
                    event = "program.install_failed",
                    program = kind,
                    kind = error::class(error)
                ),
            }
            let _ = events
                .send(InstallEvent::Finished(result.map_err(|e| format!("{e:#}"))))
                .await;
        });
        Installation {
            events: receiver,
            cancel: Some(cancel),
        }
    }

    /// Starts one of the advertised sign-in methods (PRV-06). Dropping the
    /// future ends the sign-in, so a page left open can no longer complete it.
    pub fn login(
        &self,
        profile: Profile,
        method: AuthMethod,
    ) -> BoxFuture<'static, Result<LoginOutcome>> {
        let providers = self.provider_ops();
        let mut task = AbortOnDrop(
            self.runtime
                .spawn(async move { providers?.login(profile, method).await }),
        );
        Box::pin(async move {
            let result = (&mut task.0).await?;
            account("provider.sign_in", profile, &result);
            result
        })
    }

    pub fn logout(&self, profile: Profile) -> BoxFuture<'static, Result<LogoutOutcome>> {
        let providers = self.provider_ops();
        self.on_runtime(Box::pin(async move {
            let result = providers?.logout(profile).await;
            account("provider.sign_out", profile, &result);
            result
        }))
    }

    /// The messages waiting in a thread.
    pub fn queue(&self, thread: ThreadId) -> BoxFuture<'static, Result<Queue>> {
        self.on_runtime(self.store.queue(thread))
    }

    /// The queues with messages of all listed threads.
    pub fn queues(&self) -> BoxFuture<'static, Result<Vec<(ThreadId, Queue)>>> {
        self.on_runtime(self.store.queues())
    }

    /// Adds a message at the end of the thread's queue, with or without an open
    /// session. Then call [`Session::check_queue`].
    pub fn enqueue(
        &self,
        thread: ThreadId,
        text: String,
        attachments: Vec<Attachment>,
    ) -> BoxFuture<'static, Result<QueueReply>> {
        self.change_queue(
            thread,
            QueueChange::Add(queue::new_message(text, attachments)),
        )
    }

    /// The new version is sent, or the change is refused because the message is
    /// already on its way.
    pub fn edit_queued(
        &self,
        thread: ThreadId,
        message: QueuedMessage,
    ) -> BoxFuture<'static, Result<QueueReply>> {
        self.change_queue(thread, QueueChange::Edit(message))
    }

    pub fn remove_queued(
        &self,
        thread: ThreadId,
        id: RunId,
    ) -> BoxFuture<'static, Result<QueueReply>> {
        self.change_queue(thread, QueueChange::Remove(id))
    }

    fn change_queue(
        &self,
        thread: ThreadId,
        change: QueueChange,
    ) -> BoxFuture<'static, Result<QueueReply>> {
        if !queue::acceptable(&change) {
            return Box::pin(std::future::ready(Err(anyhow::anyhow!(t::empty_message()))));
        }
        if let QueueChange::Add(message) | QueueChange::Edit(message) = &change
            && let Err(error) = attachments::check(&message.attachments)
        {
            return Box::pin(std::future::ready(Err(error)));
        }
        self.on_runtime(self.store.change_queue(thread, change))
    }

    /// The application is quitting: what still waits stays in the database.
    pub fn stop_queues(&self) {
        self.closing.store(true, Ordering::SeqCst);
    }

    /// Names a chat, or shows its title again.
    pub fn name_thread(
        &self,
        thread: ThreadId,
        name: Option<String>,
    ) -> BoxFuture<'static, Result<()>> {
        self.on_runtime(self.store.commit(vec![Change::NameThread(thread, name)]))
    }

    /// Pins a chat to the top of the list, or lets it go.
    pub fn pin_thread(
        &self,
        thread: ThreadId,
        at: Option<Millis>,
    ) -> BoxFuture<'static, Result<()>> {
        self.on_runtime(self.store.commit(vec![Change::PinThread(thread, at)]))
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
        let (control, controls) = mpsc::unbounded_channel();
        let closing = self.closing.clone();
        let (events, receiver) = mpsc::channel(128);
        let driver = self.driver.clone();
        let store = self.store.clone();
        let attachments = self.attachments.clone();
        let (checkpoints, saved) = (self.checkpoints.clone(), self.saved.clone());
        info!(
            event = "session.opening",
            provider = profile.id,
            thread = thread.0,
            resumed = plan.resume.is_some()
        );
        let buffers = self.buffers.clone();
        let refused = match &plan.workdir {
            Workdir::Project(folder) => self.trusted.check(folder).err(),
            Workdir::Scratch(_) => None,
        };
        let task = self.runtime.spawn(async move {
            if let Some(error) = refused {
                let _ = events.send(Event::Disconnected(error.to_string())).await;
                return;
            }
            // A new session for a disabled provider is refused; its history stays.
            match store.disabled_providers().await {
                Ok(disabled) if disabled.iter().any(|p| p == profile.name) => {
                    let _ = events
                        .send(Event::Disconnected(t::provider_disabled().into()))
                        .await;
                    return;
                }
                Ok(_) => {}
                Err(error) => {
                    let _ = events
                        .send(Event::Disconnected(t::provider_settings_unread(&error)))
                        .await;
                    return;
                }
            }
            let (to_driver, driver_commands) = mpsc::channel(1);
            let (driver_events, from_driver) = mpsc::channel(128);
            let project = match &plan.workdir {
                Workdir::Project(path) => Some(path.clone()),
                Workdir::Scratch(_) => None,
            };
            let run = driver.run_with_buffers(
                profile,
                plan,
                driver_commands,
                driver_events.clone(),
                buffers,
            );
            let agent = AbortOnDrop(tokio::spawn(async move {
                if let Err(error) = run.await {
                    warn!(
                        event = "session.failed",
                        kind = error::class(&error),
                        provider = profile.id,
                        thread = thread.0
                    );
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
                    provider: profile.id,
                    cost_may_restart: profile.cost_may_restart(),
                    project,
                    ui: events,
                    to_driver,
                    closing,
                    attachments,
                    checkpoints,
                    saved,
                },
                prompts,
                controls,
                from_driver,
            )
            .await;
            drop(agent);
        });
        (
            Session {
                task,
                sender,
                control,
                cancel: None,
                run: None,
                ready: false,
                closed: false,
                switching: false,
                delegates: false,
                working_children: Default::default(),
                last_finished: None,
            },
            receiver,
        )
    }
}

fn account<T>(event: &'static str, profile: Profile, result: &Result<T>) {
    info!(
        event,
        provider = profile.id,
        outcome = error::outcome(result),
        kind = result.as_ref().err().map(error::class)
    );
}

struct AbortOnDrop<T = ()>(JoinHandle<T>);
impl<T> Drop for AbortOnDrop<T> {
    fn drop(&mut self) {
        self.0.abort();
    }
}

/// One session owns one process and at most one active turn.
pub struct Session {
    task: JoinHandle<()>,
    sender: mpsc::Sender<Command>,
    control: mpsc::UnboundedSender<Control>,
    cancel: Option<oneshot::Sender<()>>,
    run: Option<Run>,
    ready: bool,
    closed: bool,
    /// A mode change sent to the agent and not yet confirmed or refused.
    switching: bool,
    /// The agent has subagents, so it can also work between turns.
    delegates: bool,
    working_children: std::collections::HashSet<SubagentId>,
    /// The driver can have sent an addition before receiving the next prompt.
    last_finished: Option<RunId>,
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
    /// Work that closing the session would interrupt, independent of whether
    /// the main agent is free to take another prompt.
    pub fn subagents_working(&self) -> bool {
        !self.working_children.is_empty()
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

    /// Asks the agent to change a setting. Only between turns of an open session.
    pub fn set(&mut self, setting: Setting, value: String) -> Result<()> {
        if self.closed || !self.ready || self.busy() || self.switching {
            bail!(t::between_turns());
        }
        self.sender
            .try_send(Command::Set(setting, value))
            .map_err(|_| anyhow::anyhow!(t::agent_unavailable()))?;
        self.switching = true;
        Ok(())
    }

    pub fn send(&mut self, text: String) -> Result<RunId> {
        self.send_with(text, Vec::new())
    }

    pub fn send_with(&mut self, text: String, attachments: Vec<Attachment>) -> Result<RunId> {
        let empty = text.trim().is_empty() && attachments.is_empty();
        if self.closed || self.busy() || self.switching || empty {
            bail!(t::cannot_send());
        }
        attachments::check(&attachments)?;
        let id = RunId(uuid::Uuid::now_v7().as_u128());
        let (cancel, receiver) = oneshot::channel();
        self.sender
            .try_send(Command::Prompt(Prompt {
                id,
                text,
                attachments,
                content: Vec::new(),
                cancel: receiver,
            }))
            .map_err(|_| anyhow::anyhow!(t::agent_unavailable()))?;
        self.cancel = Some(cancel);
        self.run = Some(Run {
            id,
            status: RunStatus::Running,
        });
        Ok(id)
    }

    /// Call after adding to the queue: the turn may have ended meanwhile.
    pub fn check_queue(&self) {
        let _ = self.control.send(Control::Check);
    }

    /// Lets the queue go on once the agent is ready and free.
    pub fn resume_queue(&self) -> Result<()> {
        if self.closed {
            bail!(t::agent_unavailable());
        }
        self.control
            .send(Control::Resume)
            .map_err(|_| anyhow::anyhow!(t::agent_unavailable()))
    }

    /// Stops one subagent and nothing else, also between turns. See
    /// [`Subagent::can_stop`].
    pub fn stop_subagent(&self, id: SubagentId) -> Result<()> {
        if self.closed {
            bail!(t::agent_unavailable());
        }
        self.control
            .send(Control::StopSubagent(id))
            .map_err(|_| anyhow::anyhow!(t::agent_unavailable()))
    }

    /// Reads the conversation of one subagent, at any time. The answer is
    /// [`Event::SubagentRead`]: what the window is told after it goes on
    /// exactly where that conversation ends. After the session is gone
    /// [`EngineHandle::subagent_history`] has all of it.
    pub fn read_subagent(&self, id: SubagentId) -> Result<()> {
        if self.closed {
            bail!(t::agent_unavailable());
        }
        self.control
            .send(Control::ReadSubagent(id))
            .map_err(|_| anyhow::anyhow!(t::agent_unavailable()))
    }

    /// Asks the agent to stop. Also pauses the queue. The turn ends when the agent confirms it
    /// (or at once, by the engine, if the prompt has not been sent yet).
    pub fn stop(&mut self) {
        let Some(run) = self.run else { return };
        let Some(next) = run.transition(run.id, RunEvent::CancelRequested) else {
            if self.delegates && matches!(run.status, RunStatus::Finished(_)) && !self.closed {
                let _ = self.sender.try_send(Command::StopBackground(run.id));
            }
            return;
        };
        self.run = Some(next);
        // First, so the pump knows why the turn ends.
        let _ = self.control.send(Control::Stop(run.id));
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
            // Of any turn, also one before the current one.
            Event::Checkpoint(_) => return true,
            Event::Ready(_) => self.ready = true,
            Event::Started(id) | Event::Usage(Some(id), _) => {
                return self.busy() && self.run.is_some_and(|run| run.id == *id);
            }
            // Also after the end of the turn, when a subagent reports back or
            // a command started in it ends.
            Event::Text(id, _) | Event::Thought(id, ..) | Event::Tool(id, _) => {
                let late = self.delegates || matches!(event, Event::Tool(..));
                return self.busy() && self.run.is_some_and(|run| run.id == *id)
                    || late && self.last_finished == Some(*id);
            }
            // A request of a subagent waits for the user even when the next
            // turn has begun.
            Event::PermissionRequested(id, _)
            | Event::PermissionResolved(id, ..)
            | Event::QuestionAsked(id, _)
            | Event::QuestionResolved(id, ..) => {
                return self.delegates || self.busy() && self.run.is_some_and(|run| run.id == *id);
            }
            Event::Subagent(child) => {
                self.delegates = true;
                if child.state.working() {
                    self.working_children.insert(child.id.clone());
                } else {
                    self.working_children.remove(&child.id);
                }
            }
            Event::SubagentActivity(..)
            | Event::SubagentPatched(..)
            | Event::SubagentReplayed(..)
            | Event::SubagentRead(..) => {}
            Event::Finished(id, outcome) => {
                let Some(next) = self
                    .run
                    .and_then(|r| r.transition(*id, RunEvent::AgentFinished(*outcome)))
                else {
                    return false;
                };
                self.last_finished = Some(*id);
                self.run = Some(next);
                self.cancel = None;
            }
            Event::NotSent(Some(id), _) => {
                if !self.run.is_some_and(|run| run.id == *id) {
                    return false;
                }
                self.run = None;
                self.cancel = None;
            }
            Event::Queue(_) | Event::NotSent(None, _) => {}
            Event::Dequeued(message, _) => {
                // The pump holds the cancel handle of a turn it starts.
                self.cancel = None;
                self.run = Some(Run {
                    id: message.id,
                    status: RunStatus::Running,
                });
            }
            // A session/update may precede the reply and cover unrelated settings.
            // Only our command's response can release the pending switch.
            Event::Offered(_)
            | Event::Changed(..)
            | Event::Commands(_)
            | Event::Quota(..)
            | Event::Usage(None, _) => {}
            Event::Options(_) | Event::ChangeFailed(..) => self.switching = false,
            Event::Disconnected(_) => {
                self.closed = true;
                self.working_children.clear();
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
