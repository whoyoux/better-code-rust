//! The persistence port. `bc-store` implements it with SQLite; tests use [`MemoryStore`].
use crate::{
    queue::{PauseReason, Queue, QueueChange, QueueReply, QueuedMessage},
    search::SearchHit,
    subagent::{
        StoredSubagent, Subagent, SubagentEntry, SubagentHistory, SubagentId, SubagentMessage,
    },
    usage::{ContextWindow, Cost, QuotaWindow, Quotas, RunUsage},
};
use anyhow::{Result, bail};
use bc_core::{AgentOutcome, RunId, RunStatus, ThreadId};
use bc_i18n::engine as t;
use futures::future::BoxFuture;
use std::{
    collections::BTreeSet,
    path::PathBuf,
    sync::{Arc, Mutex},
};

/// Milliseconds since the Unix epoch.
pub type Millis = i64;

pub fn now() -> Millis {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0, |d| d.as_millis() as Millis)
}

/// Last explicit model selection, independent of whether the user sent a prompt.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ModelPreference {
    pub profile: String,
    pub id: String,
    pub label: String,
    /// The effort last in effect with this model, once the agent reported one.
    pub effort: Option<String>,
}

/// Which palette the window uses.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum ColorMode {
    /// Follows the system appearance, also while running.
    #[default]
    System,
    Light,
    Dark,
}

impl ColorMode {
    pub fn name(self) -> &'static str {
        match self {
            Self::System => "system",
            Self::Light => "light",
            Self::Dark => "dark",
        }
    }

    /// An unknown name follows the system.
    pub fn parse(name: &str) -> Self {
        match name {
            "light" => Self::Light,
            "dark" => Self::Dark,
            _ => Self::System,
        }
    }
}

/// The name an agent gave to a choice of one of its settings. Kept so a saved
/// pick reads well before the next session reports the lists again.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ChoiceName {
    pub profile: String,
    pub setting: crate::Setting,
    pub id: String,
    pub name: String,
}

/// The models a provider's last session offered, kept to fill the model menu
/// before the next session reports them.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ModelCatalog {
    pub profile: String,
    /// In the agent's order.
    pub models: Vec<crate::Choice>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ThreadInfo {
    pub id: ThreadId,
    /// Agent profile name, e.g. "Claude Code".
    pub profile: String,
    /// Made from the first message.
    pub title: String,
    /// The user's own name, shown instead of the title.
    pub name: Option<String>,
    /// When the chat was pinned to the top of the list.
    pub pinned: Option<Millis>,
    pub updated_at: Millis,
    /// Project folder; `None` for a chat in its own scratch directory.
    pub project: Option<std::path::PathBuf>,
    /// Last agent session id, set by [`Change::BindSession`].
    pub agent_session: Option<String>,
    pub context: Option<ContextWindow>,
    /// Mode, model and effort last in effect, set by [`Change::Remember`].
    pub picks: crate::Picks,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct StoredPermission {
    pub id: u64,
    pub title: String,
    /// Label of the chosen option and whether it allowed the tool.
    /// `None`: cancelled, or still open when the application stopped.
    /// For a question: the answers, and whether there are any.
    pub choice: Option<(String, bool)>,
    pub place: crate::Place,
    /// The agent asked for an answer, not for permission.
    pub question: bool,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct StoredTool {
    pub call: crate::ToolCall,
    pub place: crate::Place,
}

/// A block of reasoning the agent showed.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct StoredThought {
    /// Its number in the turn, from 0.
    pub id: u32,
    pub text: String,
    pub place: crate::Place,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct StoredRun {
    pub id: RunId,
    pub prompt: String,
    pub attachments: Vec<crate::Attachment>,
    pub answer: String,
    pub usage: RunUsage,
    pub status: RunStatus,
    pub permissions: Vec<StoredPermission>,
    /// In the order they first appeared.
    pub tools: Vec<StoredTool>,
    pub thoughts: Vec<StoredThought>,
    /// What it changed in the project, when that was recorded.
    pub checkpoint: Option<crate::Checkpoint>,
}

/// A message the user has not sent yet (CMP-08). Empty ones are not stored.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Draft {
    /// The chat may have no turn, and so no [`ThreadInfo`], yet.
    pub thread: ThreadId,
    pub profile: String,
    pub project: Option<PathBuf>,
    pub text: String,
    pub attachments: Vec<crate::Attachment>,
    pub updated_at: Millis,
}

impl Draft {
    pub fn empty(&self) -> bool {
        self.text.trim().is_empty() && self.attachments.is_empty()
    }
}

/// The text of an open file that differs from the one on disk (GIT-11b).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct UnsavedFile {
    pub root: PathBuf,
    /// Relative to `root`, separated by `/`.
    pub path: String,
    pub text: String,
    pub format: crate::FileFormat,
    /// The file the text comes from, `None` when there was none.
    pub revision: Option<crate::FileRevision>,
    pub updated_at: Millis,
}

/// Which runs of a thread to read. Runs are numbered from 0, oldest first.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Span {
    /// The last `count` runs, with the totals of the whole thread.
    Latest(usize),
    /// At most `count` runs from number `first`.
    From { first: usize, count: usize },
}

impl Span {
    /// The first run and how many to read from a thread with `total` runs.
    pub fn resolve(self, total: usize) -> (usize, usize) {
        match self {
            Self::Latest(count) => (total.saturating_sub(count), count.min(total)),
            Self::From { first, count } => (first, count.min(total.saturating_sub(first))),
        }
    }
}

/// A stretch of a thread's runs, oldest first.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct HistoryPage {
    /// The number of the first run here.
    pub first: usize,
    pub runs: Vec<StoredRun>,
    /// What all runs of the thread cost, one entry per currency. Only with
    /// [`Span::Latest`].
    pub spent: Vec<Cost>,
}

/// One state change. A batch commits atomically.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Change {
    /// Creates the thread on its first run. Repeating a run id is a no-op,
    /// so a retried command can never queue the prompt twice. The user sent
    /// it, so an empty queue is no longer paused, and the draft it was is gone.
    StartRun {
        thread: Box<ThreadInfo>,
        run: RunId,
        prompt: String,
        attachments: Vec<crate::Attachment>,
    },
    /// Forgets a turn that was never sent, and its thread if nothing else is
    /// in it: the message is back in the composer.
    WithdrawRun(RunId),
    Usage {
        run: RunId,
        usage: RunUsage,
    },
    SessionUsage {
        thread: ThreadId,
        context: Option<ContextWindow>,
        session_cost: Option<Cost>,
    },
    Quota {
        profile: String,
        windows: Vec<QuotaWindow>,
    },
    AppendText {
        run: RunId,
        text: String,
    },
    /// Adds a block of reasoning at the end of the answer so far, or appends
    /// to a known one in place.
    Thought {
        run: RunId,
        id: u32,
        text: String,
    },
    PermissionAsked {
        run: RunId,
        id: u64,
        title: String,
    },
    /// Stored among the permissions; `PermissionAnswered` ends it.
    QuestionAsked {
        run: RunId,
        id: u64,
        message: String,
    },
    /// Adds a tool call at the end of the answer so far, or updates it in place.
    Tool {
        run: RunId,
        call: crate::ToolCall,
    },
    PermissionAnswered {
        run: RunId,
        id: u64,
        choice: Option<(String, bool)>,
    },
    FinishRun {
        run: RunId,
        status: RunStatus,
        at: Millis,
    },
    /// Adds a subagent of this chat, or updates the one with the same id by
    /// the rules of [`StoredSubagent::update`].
    Subagent {
        thread: ThreadId,
        subagent: Box<Subagent>,
        at: Millis,
    },
    /// Adds to the conversation of a stored subagent, in this order.
    SubagentEntries {
        thread: ThreadId,
        subagent: SubagentId,
        entries: Vec<SubagentEntry>,
        at: Millis,
    },
    /// What the agent says a stored subagent did, beside what is stored of it.
    /// Takes the place of the one before; without entries there is none.
    SubagentReplay {
        thread: ThreadId,
        subagent: SubagentId,
        entries: Vec<SubagentEntry>,
        at: Millis,
    },
    /// The session that ran the chat's subagents is gone. Those with
    /// [unfinished](StoredSubagent::unfinished) work are
    /// [`Interrupted`](crate::SubagentState::Interrupted) since it was stopped
    /// or they were last heard of, and unfinished tool calls will have no result.
    InterruptSubagents(ThreadId),
    /// The user's own name of a chat; `None` shows its title again. The first
    /// turn may still be on its way to the store.
    NameThread(ThreadId, Option<String>),
    /// Keeps a chat at the top of the list since then.
    PinThread(ThreadId, Option<Millis>),
    /// What a turn changed in the project.
    Checkpoint(crate::Checkpoint),
    /// The changes of a turn were taken back, or brought back again. No-op
    /// for a turn without a checkpoint.
    Undone {
        run: RunId,
        undone: bool,
    },
    /// Also pauses the thread's queue.
    ArchiveThread(ThreadId),
    /// Commits a pause together with the end of a turn. See [`QueueChange::Pause`].
    PauseQueue(ThreadId, PauseReason),
    /// Replaces the draft of a chat; an empty one forgets it.
    Draft(Draft),
    /// Replaces the kept text of one file.
    UnsavedFile(UnsavedFile),
    /// The text of this file was saved or dropped.
    ForgetUnsaved {
        root: PathBuf,
        path: String,
    },
    /// Programs may run in this folder from now on.
    TrustFolder(PathBuf),
    DefaultModel(ModelPreference),
    ColorMode(ColorMode),
    /// Width of the file panel chosen by the user, in logical pixels.
    FilesWidth(u32),
    /// Replaces the ids of the language servers the user switched off.
    DisabledLanguages(BTreeSet<String>),
    /// Adds or renames a remembered choice name.
    ChoiceName(ChoiceName),
    /// Replaces the saved model catalog of one provider. An empty list
    /// forgets it.
    ModelCatalog(ModelCatalog),
    /// Remembers the agent session to resume. No-op until the thread exists.
    BindSession {
        thread: ThreadId,
        session: String,
    },
    /// Remembers a setting to restore in the next session. No-op until the
    /// thread exists.
    Remember {
        thread: ThreadId,
        setting: crate::Setting,
        value: String,
    },
    /// Switches a provider on or off by profile name (PRV-02).
    EnableProvider {
        profile: String,
        enabled: bool,
    },
}

/// How far back the arrow in an empty composer goes.
pub const PROMPTS: usize = 100;

pub trait StateStore: Send + Sync {
    fn default_model(&self) -> BoxFuture<'static, Result<Option<ModelPreference>>>;
    fn commit(&self, changes: Vec<Change>) -> BoxFuture<'static, Result<()>>;
    /// Threads that are not archived, most recent first.
    fn threads(&self) -> BoxFuture<'static, Result<Vec<ThreadInfo>>>;
    /// Reads part of a thread; an unknown thread is empty.
    fn history_page(&self, thread: ThreadId, span: Span)
    -> BoxFuture<'static, Result<HistoryPage>>;
    /// All runs of a thread, oldest first. For tests: the window reads pages.
    fn history(&self, thread: ThreadId) -> BoxFuture<'static, Result<Vec<StoredRun>>> {
        let page = self.history_page(thread, Span::Latest(usize::MAX));
        Box::pin(async move { Ok(page.await?.runs) })
    }
    /// All subagents of a thread, as they were first named: each after the one
    /// that started it. They appear in no list or search of chats.
    fn subagents(&self, thread: ThreadId) -> BoxFuture<'static, Result<Vec<StoredSubagent>>>;
    /// `None` for an unknown subagent.
    fn subagent_history(
        &self,
        thread: ThreadId,
        subagent: SubagentId,
    ) -> BoxFuture<'static, Result<Option<SubagentHistory>>>;
    /// One tool call of a subagent.
    fn subagent_tool(
        &self,
        thread: ThreadId,
        subagent: SubagentId,
        id: String,
    ) -> BoxFuture<'static, Result<Option<crate::ToolCall>>> {
        let history = self.subagent_history(thread, subagent);
        Box::pin(async move {
            let mut tools = history.await?.into_iter().flat_map(|known| known.tools);
            let found = tools.find(|tool| tool.call.id == id);
            Ok(found.map(|tool| tool.call))
        })
    }
    /// One message in the conversation of a subagent.
    fn subagent_message(
        &self,
        thread: ThreadId,
        subagent: SubagentId,
        id: String,
    ) -> BoxFuture<'static, Result<Option<SubagentMessage>>> {
        let history = self.subagent_history(thread, subagent);
        Box::pin(async move {
            let mut messages = history.await?.into_iter().flat_map(|known| known.messages);
            let found = messages.find(|known| known.message.id == id);
            Ok(found.map(|known| known.message))
        })
    }
    /// The last [`PROMPTS`] different texts the user sent, the newest first.
    fn prompts(&self, thread: ThreadId) -> BoxFuture<'static, Result<Vec<String>>>;
    /// Ended turns of chats that are not archived, with words beginning like
    /// the typed ones; the latest first and a few of each chat.
    fn search(&self, typed: String) -> BoxFuture<'static, Result<Vec<SearchHit>>>;
    /// Numbers of the thread's turns whose question or answer has every one
    /// of the folded `needles`.
    fn find(
        &self,
        thread: ThreadId,
        needles: Vec<String>,
    ) -> BoxFuture<'static, Result<Vec<usize>>>;
    /// The thread's waiting messages; empty for an unknown thread.
    fn queue(&self, thread: ThreadId) -> BoxFuture<'static, Result<Queue>>;
    /// Every queue with messages of the threads that are not archived.
    fn queues(&self) -> BoxFuture<'static, Result<Vec<(ThreadId, Queue)>>>;
    /// A refusal is a reply, not an error.
    fn change_queue(
        &self,
        thread: ThreadId,
        change: QueueChange,
    ) -> BoxFuture<'static, Result<QueueReply>>;
    /// Takes the first message and stores its turn as running, atomically, if
    /// it is still the `expected` one: its attachments have been checked.
    /// `None` when the queue is empty or paused, which it becomes here for an
    /// archived thread or a disabled provider.
    fn start_queued(
        &self,
        thread: ThreadId,
        expected: QueuedMessage,
    ) -> BoxFuture<'static, Result<(Option<QueuedMessage>, Queue)>>;
    fn quotas(&self) -> BoxFuture<'static, Result<Quotas>>;
    fn session_cost(&self, thread: ThreadId) -> BoxFuture<'static, Result<Option<Cost>>>;
    /// Profile names switched off by the user, sorted. Others are enabled.
    fn disabled_providers(&self) -> BoxFuture<'static, Result<Vec<String>>>;
    fn choice_names(&self) -> BoxFuture<'static, Result<Vec<ChoiceName>>>;
    fn color_mode(&self) -> BoxFuture<'static, Result<ColorMode>>;
    /// `None` until the user changes it.
    fn files_width(&self) -> BoxFuture<'static, Result<Option<u32>>>;
    fn disabled_languages(&self) -> BoxFuture<'static, Result<BTreeSet<String>>>;
    /// The saved catalogs, sorted by profile name.
    fn model_catalogs(&self) -> BoxFuture<'static, Result<Vec<ModelCatalog>>>;
    /// Drafts of chats that are not archived, the oldest first.
    fn drafts(&self) -> BoxFuture<'static, Result<Vec<Draft>>>;
    /// Texts that were never saved to their files, the oldest first.
    fn unsaved_files(&self) -> BoxFuture<'static, Result<Vec<UnsavedFile>>>;
    fn trusted_folders(&self) -> BoxFuture<'static, Result<Vec<PathBuf>>>;
}

/// In-process store for tests and tools that must not touch the user's database.
#[derive(Clone, Default)]
pub struct MemoryStore {
    state: Arc<Mutex<Memory>>,
}

#[derive(Clone, Default)]
struct Memory {
    default_model: Option<ModelPreference>,
    names: Vec<ChoiceName>,
    color_mode: ColorMode,
    files_width: Option<u32>,
    disabled_languages: BTreeSet<String>,
    catalogs: std::collections::BTreeMap<String, Vec<crate::Choice>>,
    threads: Vec<(ThreadInfo, bool)>,
    runs: Vec<(ThreadId, StoredRun)>,
    /// With the time each was last heard of.
    subagents: Vec<(ThreadId, SubagentHistory, Millis)>,
    quotas: Quotas,
    costs: std::collections::HashMap<ThreadId, Cost>,
    disabled: Vec<String>,
    queues: std::collections::HashMap<ThreadId, Queue>,
    labels: std::collections::HashMap<ThreadId, (Option<String>, Option<Millis>)>,
    drafts: Vec<Draft>,
    unsaved: Vec<UnsavedFile>,
    trusted: BTreeSet<PathBuf>,
    fail: bool,
}

impl MemoryStore {
    /// Makes every later commit fail, to test that nothing proceeds without a write.
    pub fn fail_commits(&self) {
        self.state.lock().unwrap().fail = true;
    }

    /// The place of an item that happens now.
    fn here(run: &StoredRun) -> crate::Place {
        crate::Place {
            at: run.answer.len(),
            order: (run.permissions.len() + run.tools.len() + run.thoughts.len()) as u32,
        }
    }

    fn started(id: RunId, prompt: String, attachments: Vec<crate::Attachment>) -> StoredRun {
        StoredRun {
            id,
            prompt,
            attachments,
            answer: String::new(),
            usage: RunUsage::default(),
            status: RunStatus::Running,
            permissions: Vec::new(),
            tools: Vec::new(),
            thoughts: Vec::new(),
            checkpoint: None,
        }
    }

    fn pause(memory: &mut Memory, thread: ThreadId, reason: PauseReason) {
        let queue = memory.queues.entry(thread).or_default();
        if queue.paused.is_none() {
            queue.paused = Some(reason);
            queue.revision += 1;
        }
    }

    fn run_mut(memory: &mut Memory, run: RunId) -> Result<&mut StoredRun> {
        match memory.runs.iter_mut().find(|(_, r)| r.id == run) {
            Some((_, run)) => Ok(run),
            None => bail!(t::unknown_turn()),
        }
    }

    fn subagent_mut<'a>(
        memory: &'a mut Memory,
        thread: ThreadId,
        id: &SubagentId,
    ) -> Option<(&'a mut SubagentHistory, &'a mut Millis)> {
        let mut known = memory.subagents.iter_mut();
        let found = known.find(|(t, known, _)| *t == thread && known.subagent.info.id == *id);
        found.map(|(_, known, seen)| (known, seen))
    }
}

impl StateStore for MemoryStore {
    fn default_model(&self) -> BoxFuture<'static, Result<Option<ModelPreference>>> {
        let state = self.state.clone();
        Box::pin(async move { Ok(state.lock().unwrap().default_model.clone()) })
    }

    fn commit(&self, changes: Vec<Change>) -> BoxFuture<'static, Result<()>> {
        let state = self.state.clone();
        Box::pin(async move {
            let mut guard = state.lock().unwrap();
            if guard.fail {
                bail!("writing is off in this test");
            }
            // Apply to a copy so a failing batch leaves no trace, like a transaction.
            let mut memory = guard.clone();
            for change in changes {
                match change {
                    Change::StartRun {
                        thread,
                        run,
                        prompt,
                        attachments,
                    } => {
                        if memory.runs.iter().any(|(_, r)| r.id == run) {
                            continue;
                        }
                        match memory.threads.iter_mut().find(|(t, _)| t.id == thread.id) {
                            Some((known, _)) => known.updated_at = thread.updated_at,
                            None => memory.threads.push((*thread.clone(), false)),
                        }
                        let id = thread.id;
                        memory.drafts.retain(|draft| {
                            draft.thread != id || draft.text.trim() != prompt.trim()
                        });
                        memory
                            .runs
                            .push((id, Self::started(run, prompt, attachments)));
                        if let Some(queue) = memory.queues.get_mut(&id)
                            && queue.messages.is_empty()
                            && queue.paused.take().is_some()
                        {
                            queue.revision += 1;
                        }
                    }
                    Change::WithdrawRun(run) => {
                        let Some(at) = memory.runs.iter().position(|(_, r)| r.id == run) else {
                            continue;
                        };
                        let (thread, _) = memory.runs.remove(at);
                        let used = memory.runs.iter().any(|(t, _)| *t == thread)
                            || memory
                                .queues
                                .get(&thread)
                                .is_some_and(|queue| !queue.messages.is_empty());
                        if !used {
                            memory.threads.retain(|(t, _)| t.id != thread);
                        }
                    }
                    Change::Usage { run, usage } => {
                        Self::run_mut(&mut memory, run)?.usage = usage;
                    }
                    Change::SessionUsage {
                        thread,
                        context,
                        session_cost,
                    } => {
                        if let Some((info, _)) =
                            memory.threads.iter_mut().find(|(t, _)| t.id == thread)
                        {
                            info.context = context.or(info.context);
                            memory.costs.remove(&thread);
                            if let Some(cost) = session_cost {
                                memory.costs.insert(thread, cost);
                            }
                        }
                    }
                    Change::Quota { profile, windows } => {
                        if windows.is_empty() {
                            memory.quotas.remove(&profile);
                        } else {
                            memory.quotas.insert(profile, windows);
                        }
                    }
                    Change::AppendText { run, text } => {
                        Self::run_mut(&mut memory, run)?.answer.push_str(&text)
                    }
                    Change::Thought { run, id, text } => {
                        let run = Self::run_mut(&mut memory, run)?;
                        let place = Self::here(run);
                        match run.thoughts.iter_mut().find(|t| t.id == id) {
                            Some(known) => known.text.push_str(&text),
                            None => run.thoughts.push(StoredThought { id, text, place }),
                        }
                    }
                    Change::PermissionAsked { run, id, title } => {
                        let run = Self::run_mut(&mut memory, run)?;
                        let place = Self::here(run);
                        run.permissions.push(StoredPermission {
                            id,
                            title,
                            choice: None,
                            place,
                            question: false,
                        });
                    }
                    Change::QuestionAsked { run, id, message } => {
                        let run = Self::run_mut(&mut memory, run)?;
                        let place = Self::here(run);
                        run.permissions.push(StoredPermission {
                            id,
                            title: message,
                            choice: None,
                            place,
                            question: true,
                        });
                    }
                    Change::Tool { run, call } => {
                        let run = Self::run_mut(&mut memory, run)?;
                        let place = Self::here(run);
                        match run.tools.iter_mut().find(|t| t.call.id == call.id) {
                            Some(known) => known.call = call,
                            None => run.tools.push(StoredTool { call, place }),
                        }
                    }
                    Change::PermissionAnswered { run, id, choice } => {
                        let run = Self::run_mut(&mut memory, run)?;
                        if let Some(p) = run.permissions.iter_mut().find(|p| p.id == id) {
                            p.choice = choice;
                        }
                    }
                    Change::Checkpoint(checkpoint) => {
                        let run = checkpoint.run;
                        Self::run_mut(&mut memory, run)?.checkpoint = Some(checkpoint);
                    }
                    Change::Undone { run, undone } => {
                        let run = memory.runs.iter_mut().find(|(_, r)| r.id == run);
                        if let Some(known) = run.and_then(|(_, r)| r.checkpoint.as_mut()) {
                            known.undone = undone;
                        }
                    }
                    Change::Subagent {
                        thread,
                        subagent,
                        at,
                    } => match Self::subagent_mut(&mut memory, thread, &subagent.id) {
                        Some((known, seen)) => {
                            known.subagent.update(*subagent, at);
                            *seen = at;
                        }
                        None => {
                            let new = SubagentHistory::new(*subagent, at);
                            memory.subagents.push((thread, new, at));
                        }
                    },
                    Change::SubagentEntries {
                        thread,
                        subagent,
                        entries,
                        at,
                    } => {
                        let Some((known, seen)) =
                            Self::subagent_mut(&mut memory, thread, &subagent)
                        else {
                            bail!(t::unknown_subagent());
                        };
                        entries.into_iter().for_each(|entry| known.add(entry));
                        *seen = at;
                    }
                    Change::SubagentReplay {
                        thread,
                        subagent,
                        entries,
                        ..
                    } => {
                        let Some((known, _)) = Self::subagent_mut(&mut memory, thread, &subagent)
                        else {
                            bail!(t::unknown_subagent());
                        };
                        known.apart = known.replay(entries);
                    }
                    Change::InterruptSubagents(thread) => {
                        let mine = memory.subagents.iter_mut().filter(|(t, ..)| *t == thread);
                        mine.for_each(|(_, known, seen)| known.interrupt(*seen));
                    }
                    Change::FinishRun { run, status, .. } => {
                        Self::run_mut(&mut memory, run)?.status = status
                    }
                    Change::BindSession { thread, session } => {
                        if let Some((known, _)) =
                            memory.threads.iter_mut().find(|(t, _)| t.id == thread)
                        {
                            if known.agent_session.as_ref() != Some(&session) {
                                known.context = None;
                                memory.costs.remove(&thread);
                            }
                            known.agent_session = Some(session);
                        }
                    }
                    Change::Remember {
                        thread,
                        setting,
                        value,
                    } => {
                        if let Some((known, _)) =
                            memory.threads.iter_mut().find(|(t, _)| t.id == thread)
                        {
                            known.picks.set(setting, Some(value));
                        }
                    }
                    Change::Draft(draft) => {
                        memory.drafts.retain(|known| known.thread != draft.thread);
                        if !draft.empty() {
                            memory.drafts.push(draft);
                        }
                    }
                    Change::UnsavedFile(file) => {
                        memory
                            .unsaved
                            .retain(|f| (&f.root, &f.path) != (&file.root, &file.path));
                        memory.unsaved.push(file);
                    }
                    Change::ForgetUnsaved { root, path } => {
                        memory
                            .unsaved
                            .retain(|f| (&f.root, &f.path) != (&root, &path));
                    }
                    Change::TrustFolder(folder) => {
                        memory.trusted.insert(folder);
                    }
                    Change::DefaultModel(model) => memory.default_model = Some(model),
                    Change::ColorMode(mode) => memory.color_mode = mode,
                    Change::FilesWidth(width) => memory.files_width = Some(width),
                    Change::DisabledLanguages(off) => memory.disabled_languages = off,
                    Change::ChoiceName(name) => {
                        memory.names.retain(|known| {
                            (&known.profile, known.setting, &known.id)
                                != (&name.profile, name.setting, &name.id)
                        });
                        memory.names.push(name);
                    }
                    Change::ModelCatalog(catalog) => {
                        if catalog.models.is_empty() {
                            memory.catalogs.remove(&catalog.profile);
                        } else {
                            memory.catalogs.insert(catalog.profile, catalog.models);
                        }
                    }
                    Change::EnableProvider { profile, enabled } => {
                        memory.disabled.retain(|p| *p != profile);
                        if !enabled {
                            memory.disabled.push(profile);
                            memory.disabled.sort();
                        }
                    }
                    Change::ArchiveThread(id) => {
                        if let Some((_, archived)) =
                            memory.threads.iter_mut().find(|(t, _)| t.id == id)
                        {
                            *archived = true;
                        }
                        Self::pause(&mut memory, id, PauseReason::Archived);
                    }
                    Change::NameThread(id, name) => {
                        memory.labels.entry(id).or_default().0 = name;
                    }
                    Change::PinThread(id, at) => {
                        memory.labels.entry(id).or_default().1 = at;
                    }
                    Change::PauseQueue(thread, reason) => Self::pause(&mut memory, thread, reason),
                }
            }
            *guard = memory;
            Ok(())
        })
    }

    fn threads(&self) -> BoxFuture<'static, Result<Vec<ThreadInfo>>> {
        let state = self.state.clone();
        Box::pin(async move {
            let memory = state.lock().unwrap();
            let mut threads: Vec<_> = memory
                .threads
                .iter()
                .filter(|(_, archived)| !archived)
                .map(|(t, _)| {
                    let (name, pinned) = memory.labels.get(&t.id).cloned().unwrap_or_default();
                    ThreadInfo {
                        name,
                        pinned,
                        ..t.clone()
                    }
                })
                .collect();
            threads.sort_by_key(|t| std::cmp::Reverse(t.updated_at));
            Ok(threads)
        })
    }

    fn subagents(&self, thread: ThreadId) -> BoxFuture<'static, Result<Vec<StoredSubagent>>> {
        let state = self.state.clone();
        Box::pin(async move {
            let memory = state.lock().unwrap();
            let mine = memory.subagents.iter().filter(|(t, ..)| *t == thread);
            Ok(mine.map(|(_, known, _)| known.summary()).collect())
        })
    }

    fn subagent_history(
        &self,
        thread: ThreadId,
        subagent: SubagentId,
    ) -> BoxFuture<'static, Result<Option<SubagentHistory>>> {
        let state = self.state.clone();
        Box::pin(async move {
            let mut memory = state.lock().unwrap();
            let known = Self::subagent_mut(&mut memory, thread, &subagent);
            Ok(known.map(|(known, _)| SubagentHistory {
                subagent: known.summary(),
                ..known.clone()
            }))
        })
    }

    fn queue(&self, thread: ThreadId) -> BoxFuture<'static, Result<Queue>> {
        let state = self.state.clone();
        Box::pin(async move {
            let memory = state.lock().unwrap();
            Ok(memory.queues.get(&thread).cloned().unwrap_or_default())
        })
    }

    fn queues(&self) -> BoxFuture<'static, Result<Vec<(ThreadId, Queue)>>> {
        let state = self.state.clone();
        Box::pin(async move {
            let memory = state.lock().unwrap();
            Ok(memory
                .threads
                .iter()
                .filter(|(_, archived)| !archived)
                .filter_map(|(info, _)| Some((info.id, memory.queues.get(&info.id)?.clone())))
                .filter(|(_, queue)| !queue.messages.is_empty())
                .collect())
        })
    }

    fn change_queue(
        &self,
        thread: ThreadId,
        change: QueueChange,
    ) -> BoxFuture<'static, Result<QueueReply>> {
        let state = self.state.clone();
        Box::pin(async move {
            let mut guard = state.lock().unwrap();
            if guard.fail {
                bail!("writing is off in this test");
            }
            let memory = &mut *guard;
            let stored = memory
                .threads
                .iter()
                .any(|(t, archived)| t.id == thread && !archived);
            let queue = memory.queues.entry(thread).or_default();
            let accepted = match change {
                QueueChange::Add(message) => {
                    if stored {
                        queue.messages.push(message);
                    }
                    stored
                }
                QueueChange::Edit(message) => {
                    match queue.messages.iter_mut().find(|m| m.id == message.id) {
                        Some(known) => {
                            *known = message;
                            true
                        }
                        None => false,
                    }
                }
                QueueChange::Remove(id) => {
                    let before = queue.messages.len();
                    queue.messages.retain(|m| m.id != id);
                    queue.messages.len() < before
                }
                QueueChange::Pause(reason) => {
                    queue.paused.get_or_insert(reason);
                    true
                }
                QueueChange::Resume => {
                    queue.paused = None;
                    true
                }
            };
            queue.revision += i64::from(accepted);
            Ok(QueueReply {
                accepted,
                queue: queue.clone(),
            })
        })
    }

    fn start_queued(
        &self,
        thread: ThreadId,
        expected: QueuedMessage,
    ) -> BoxFuture<'static, Result<(Option<QueuedMessage>, Queue)>> {
        let state = self.state.clone();
        Box::pin(async move {
            let mut guard = state.lock().unwrap();
            if guard.fail {
                bail!("writing is off in this test");
            }
            let memory = &mut *guard;
            let live = memory.queues.get(&thread).is_some_and(Queue::live);
            let known = memory.threads.iter_mut().find(|(t, _)| t.id == thread);
            let (true, Some((info, archived))) = (live, known) else {
                let queue = memory.queues.get(&thread).cloned().unwrap_or_default();
                return Ok((None, queue));
            };
            let blocked = if *archived {
                Some(PauseReason::Archived)
            } else if memory.disabled.contains(&info.profile) {
                Some(PauseReason::ProviderDisabled)
            } else {
                info.updated_at = now();
                None
            };
            let queue = memory.queues.entry(thread).or_default();
            queue.revision += 1;
            if blocked.is_some() {
                queue.paused = blocked;
                return Ok((None, queue.clone()));
            }
            if queue.messages.first() != Some(&expected) {
                return Ok((None, queue.clone()));
            }
            let message = queue.messages.remove(0);
            let run = Self::started(
                message.id,
                message.text.clone(),
                message.attachments.clone(),
            );
            memory.runs.push((thread, run));
            Ok((Some(message), queue.clone()))
        })
    }

    fn quotas(&self) -> BoxFuture<'static, Result<Quotas>> {
        let state = self.state.clone();
        Box::pin(async move { Ok(state.lock().unwrap().quotas.clone()) })
    }

    fn session_cost(&self, thread: ThreadId) -> BoxFuture<'static, Result<Option<Cost>>> {
        let state = self.state.clone();
        Box::pin(async move { Ok(state.lock().unwrap().costs.get(&thread).cloned()) })
    }

    fn disabled_providers(&self) -> BoxFuture<'static, Result<Vec<String>>> {
        let state = self.state.clone();
        Box::pin(async move { Ok(state.lock().unwrap().disabled.clone()) })
    }

    fn color_mode(&self) -> BoxFuture<'static, Result<ColorMode>> {
        let state = self.state.clone();
        Box::pin(async move { Ok(state.lock().unwrap().color_mode) })
    }

    fn trusted_folders(&self) -> BoxFuture<'static, Result<Vec<PathBuf>>> {
        let state = self.state.clone();
        Box::pin(async move { Ok(state.lock().unwrap().trusted.iter().cloned().collect()) })
    }

    fn files_width(&self) -> BoxFuture<'static, Result<Option<u32>>> {
        let state = self.state.clone();
        Box::pin(async move { Ok(state.lock().unwrap().files_width) })
    }

    fn disabled_languages(&self) -> BoxFuture<'static, Result<BTreeSet<String>>> {
        let state = self.state.clone();
        Box::pin(async move { Ok(state.lock().unwrap().disabled_languages.clone()) })
    }

    fn model_catalogs(&self) -> BoxFuture<'static, Result<Vec<ModelCatalog>>> {
        let state = self.state.clone();
        Box::pin(async move {
            Ok(state
                .lock()
                .unwrap()
                .catalogs
                .iter()
                .map(|(profile, models)| ModelCatalog {
                    profile: profile.clone(),
                    models: models.clone(),
                })
                .collect())
        })
    }

    fn search(&self, _: String) -> BoxFuture<'static, Result<Vec<SearchHit>>> {
        Box::pin(std::future::ready(Ok(Vec::new())))
    }

    fn find(
        &self,
        thread: ThreadId,
        needles: Vec<String>,
    ) -> BoxFuture<'static, Result<Vec<usize>>> {
        let state = self.state.clone();
        Box::pin(async move {
            let memory = state.lock().unwrap();
            let runs = memory.runs.iter().filter(|(t, _)| *t == thread).enumerate();
            let has = |text: &str| crate::search::matches(text, &needles);
            Ok(runs
                .filter(|(_, (_, run))| has(&run.prompt) || has(&run.answer))
                .map(|(number, _)| number)
                .collect())
        })
    }

    fn prompts(&self, thread: ThreadId) -> BoxFuture<'static, Result<Vec<String>>> {
        let state = self.state.clone();
        Box::pin(async move {
            let memory = state.lock().unwrap();
            let runs = memory.runs.iter().rev().filter(|(t, _)| *t == thread);
            let mut texts: Vec<String> = Vec::new();
            for (_, run) in runs {
                if !run.prompt.is_empty() && !texts.contains(&run.prompt) {
                    texts.push(run.prompt.clone());
                }
            }
            texts.truncate(PROMPTS);
            Ok(texts)
        })
    }

    fn drafts(&self) -> BoxFuture<'static, Result<Vec<Draft>>> {
        let state = self.state.clone();
        Box::pin(async move { Ok(state.lock().unwrap().drafts.clone()) })
    }

    fn unsaved_files(&self) -> BoxFuture<'static, Result<Vec<UnsavedFile>>> {
        let state = self.state.clone();
        Box::pin(async move { Ok(state.lock().unwrap().unsaved.clone()) })
    }

    fn choice_names(&self) -> BoxFuture<'static, Result<Vec<ChoiceName>>> {
        let state = self.state.clone();
        Box::pin(async move { Ok(state.lock().unwrap().names.clone()) })
    }

    fn history_page(
        &self,
        thread: ThreadId,
        span: Span,
    ) -> BoxFuture<'static, Result<HistoryPage>> {
        let state = self.state.clone();
        Box::pin(async move {
            let memory = state.lock().unwrap();
            let runs = memory.runs.iter().filter(|(t, _)| *t == thread);
            let runs: Vec<_> = runs.map(|(_, run)| run).collect();
            let (first, count) = span.resolve(runs.len());
            let mut spent = std::collections::BTreeMap::<&str, i64>::new();
            if matches!(span, Span::Latest(_)) {
                for cost in runs.iter().filter_map(|run| run.usage.cost.as_ref()) {
                    *spent.entry(&cost.currency).or_default() += cost.micros;
                }
            }
            Ok(HistoryPage {
                first,
                runs: runs
                    .iter()
                    .skip(first)
                    .take(count)
                    .copied()
                    .cloned()
                    .collect(),
                spent: spent
                    .into_iter()
                    .map(|(currency, micros)| Cost {
                        micros,
                        currency: currency.into(),
                    })
                    .collect(),
            })
        })
    }
}

/// Text for a stored terminal status, used by the SQLite schema.
pub fn status_name(status: RunStatus) -> &'static str {
    match status {
        RunStatus::Running => "running",
        RunStatus::Cancelling => "cancelling",
        RunStatus::Finished(AgentOutcome::Completed) => "completed",
        RunStatus::Finished(AgentOutcome::Cancelled) => "cancelled",
        RunStatus::Finished(AgentOutcome::Failed) => "failed",
        RunStatus::Interrupted => "interrupted",
    }
}

pub fn parse_status(name: &str) -> Option<RunStatus> {
    Some(match name {
        "running" => RunStatus::Running,
        "cancelling" => RunStatus::Cancelling,
        "completed" => RunStatus::Finished(AgentOutcome::Completed),
        "cancelled" => RunStatus::Finished(AgentOutcome::Cancelled),
        "failed" => RunStatus::Finished(AgentOutcome::Failed),
        "interrupted" => RunStatus::Interrupted,
        _ => return None,
    })
}
