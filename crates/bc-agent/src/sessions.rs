//! The sessions of one connection: the conversation itself and, under it, the
//! subagents its agent announced. Decides whom an update belongs to and who may
//! ask for something.
//! <https://agentclientprotocol.com/protocol/v1/subagents>
use std::{
    collections::HashMap,
    path::{Path, PathBuf},
    sync::{Arc, Mutex},
};

use agent_client_protocol::{
    schema::MaybeUndefined,
    v1::schema::{
        ContentBlock, IdleStopReason, MessageId, SessionId, SessionMessage, SessionMessageChunk,
        SessionNotification, SessionUpdate, StateUpdate, SubagentUpdate, ToolCallContent,
    },
};
use bc_core::{AgentOutcome, RunId};
use bc_engine::{
    Event, MessagePatch, Party, Peer, Subagent, SubagentActivity, SubagentEntry, SubagentId,
    SubagentPatch, SubagentState, subagent::join,
};
use tokio_util::sync::CancellationToken;

use crate::{
    Active, options, readable, services,
    transcript::{Report, Transcript, keep_start},
};

/// More in one conversation are not followed; their requests are refused.
const SUBAGENTS: usize = 1_000;
/// What may wait for an announcement that never comes.
const HELD: usize = 256;
const HELD_BYTES: usize = 1024 * 1024;
const MESSAGES: usize = 500;
const MESSAGE: usize = 64 * 1024;
const TITLE: usize = 200;
const DESCRIPTION: usize = 2_000;

pub(crate) type Shared = Arc<Mutex<Sessions>>;

/// What the agent told of it in this connection; `None` for what it did not.
#[derive(Default)]
struct Message {
    from: Option<Option<SessionId>>,
    to: Option<Option<SessionId>>,
    text: Option<String>,
    more: String,
    /// Reported before.
    known: bool,
}

struct Child {
    info: Subagent,
    /// Its place in the order of announcements.
    number: usize,
    parent: SessionId,
    /// Where the agent put it, if not in its parent's folder.
    cwd: Option<PathBuf>,
    additional: Option<Vec<PathBuf>>,
    transcript: Transcript,
    messages: HashMap<MessageId, Message>,
    /// What it did before, while the conversation is loading.
    replay: Vec<SubagentEntry>,
    /// The current assignment can be newer than the original announcement.
    work_run: Option<RunId>,
    /// It may work, but the agent has not said that it does since the load.
    /// What it begins belongs to the turn of that time, not to this update.
    unclaimed: bool,
    work: Work,
    /// Stop ended its work, and no new one has begun. What it starts now was
    /// on its way before that, also when it has confirmed the stop.
    revoked: bool,
}

enum Work {
    /// A replay never grants access. Wait for a live announcement.
    Replay,
    Live(CancellationToken),
    /// After Idle, only an explicit working state starts new work.
    Inactive,
    /// The user stopped it and the agent has not confirmed that. A working
    /// state can still be about the stopped work until the next turn.
    Stopped,
}

impl Child {
    fn live(&self) -> bool {
        matches!(self.work, Work::Live(_))
    }

    fn end_work(&mut self, terminals: &mut services::Open) {
        if let Work::Live(token) = std::mem::replace(&mut self.work, Work::Inactive) {
            token.cancel();
            services::close(terminals, |term| term.owner.0 == self.info.id.session);
        }
    }

    fn stop(&mut self, terminals: &mut services::Open) -> Option<Event> {
        self.end_work(terminals);
        self.work = Work::Stopped;
        self.revoked = true;
        // No result until the adapter confirms one. Do not keep the chat
        // working forever if the adapter never sends a final update.
        if self.info.state.working() {
            self.info.state = SubagentState::Unconfirmed;
            return Some(Event::Subagent(self.info.clone()));
        }
        None
    }
}

/// When nobody waits for the answer to a request any more.
pub(crate) enum Until {
    /// This turn ends or is stopped.
    Turn(RunId),
    /// Stop for this session, independent of the lifetime of a prompt.
    Work(CancellationToken),
}

/// Who may ask the user now.
pub(crate) struct Asker {
    /// The turn that shows the request.
    pub run: RunId,
    pub subagent: Option<SubagentId>,
    pub until: Until,
}

pub(crate) struct Sessions {
    active: Active,
    cwd: PathBuf,
    /// The agent was told that we understand subagents.
    enabled: bool,
    main: Option<SessionId>,
    /// `session/load` is replaying what happened before.
    replaying: bool,
    /// The agent has used subagents since the session was opened, so it can
    /// work between turns.
    delegated: bool,
    /// What the main agent does when no prompt is pending. Cancelled by every
    /// Stop until the next turn begins.
    background: CancellationToken,
    /// The latest turn.
    run: Option<RunId>,
    transcript: Transcript,
    children: HashMap<SessionId, Child>,
    /// The same lock guards access checks, command creation and revocation.
    pub(crate) terminals: services::Open,
    /// Updates of sessions nobody has announced yet, oldest first.
    held: Vec<(SessionNotification, usize)>,
    held_bytes: usize,
    /// Tool calls that named a session before it was announced.
    links: HashMap<SessionId, (SessionId, String)>,
}

fn patch<T, U>(slot: &mut Option<U>, new: MaybeUndefined<T>, map: impl FnOnce(T) -> Option<U>) {
    match new {
        MaybeUndefined::Undefined => {}
        MaybeUndefined::Null => *slot = None,
        MaybeUndefined::Value(value) => *slot = map(value),
    }
}

/// Keeps the difference between a field that is empty and one not named.
fn told<T>(slot: &mut Option<Option<T>>, new: MaybeUndefined<T>) {
    match new {
        MaybeUndefined::Undefined => {}
        MaybeUndefined::Null => *slot = Some(None),
        MaybeUndefined::Value(value) => *slot = Some(Some(value)),
    }
}

fn line(text: &str, limit: usize) -> Option<String> {
    let mut line = String::new();
    for word in text.split_whitespace() {
        if !line.is_empty() {
            line.push(' ');
        }
        line.extend(word.chars().take(limit + 1));
        if line.len() > limit
            && let Some((end, _)) = line.char_indices().nth(limit)
        {
            line.truncate(end);
            line.push('…');
            break;
        }
    }
    (!line.is_empty()).then_some(line)
}

fn text_of(content: Vec<ContentBlock>) -> String {
    let texts = content.into_iter().filter_map(|block| match block {
        ContentBlock::Text(text) => Some(text.text),
        _ => None,
    });
    texts.collect()
}

fn state(update: StateUpdate) -> (SubagentState, Option<String>) {
    match update {
        StateUpdate::Running(_) => (SubagentState::Running, None),
        StateUpdate::RequiresAction(_) => (SubagentState::Waiting, None),
        StateUpdate::Idle(idle) => {
            let mut error = None;
            let outcome = idle.stop_reason.and_then(|reason| {
                Some(match reason {
                    IdleStopReason::EndTurn => AgentOutcome::Completed,
                    IdleStopReason::Cancelled => AgentOutcome::Cancelled,
                    IdleStopReason::Error(reason) => {
                        error = reason.error.map(|error| readable(&error.message));
                        AgentOutcome::Failed
                    }
                    IdleStopReason::MaxTokens
                    | IdleStopReason::MaxTurnRequests
                    | IdleStopReason::Refusal => AgentOutcome::Failed,
                    _ => return None,
                })
            });
            let error = error.filter(|error| !error.is_empty());
            (SubagentState::Idle(outcome), error)
        }
        // `unknown`, and states of a later protocol.
        _ => (SubagentState::Unconfirmed, None),
    }
}

/// The sessions a tool call says it works with, and its id.
fn references(update: &SessionUpdate) -> Option<(String, Vec<SessionId>)> {
    let (id, content) = match update {
        SessionUpdate::ToolCall(call) => (&call.tool_call_id, &call.content),
        SessionUpdate::ToolCallUpdate(call) => (&call.tool_call_id, call.fields.content.as_ref()?),
        _ => return None,
    };
    let sessions: Vec<_> = content
        .iter()
        .filter_map(|block| match block {
            ToolCallContent::Session(reference) => Some(reference.session_id.clone()),
            _ => None,
        })
        .collect();
    (!sessions.is_empty()).then(|| (id.0.to_string(), sessions))
}

enum Done {
    Text(String),
    Thought(u32, String),
    Tool(Report),
}

/// What an agent does in its own conversation, main or not.
fn activity(transcript: &mut Transcript, update: SessionUpdate) -> Option<Done> {
    match update {
        SessionUpdate::AgentMessageChunk(chunk) => transcript.text(chunk).map(Done::Text),
        SessionUpdate::AgentThoughtChunk(chunk) => transcript
            .thought(chunk)
            .map(|(block, text)| Done::Thought(block, text)),
        SessionUpdate::ToolCall(call) => transcript.start(call).map(Done::Tool),
        SessionUpdate::ToolCallUpdate(call) => transcript.update(call).map(Done::Tool),
        _ => None,
    }
}

impl Sessions {
    pub(crate) fn new(cwd: &Path, active: Active, enabled: bool) -> Self {
        Self {
            active,
            cwd: cwd.to_path_buf(),
            enabled,
            main: None,
            replaying: false,
            delegated: false,
            background: CancellationToken::new(),
            run: None,
            transcript: Transcript::new(cwd),
            children: HashMap::new(),
            terminals: HashMap::new(),
            held: Vec::new(),
            held_bytes: 0,
            links: HashMap::new(),
        }
    }

    /// The agent opened a new conversation.
    pub(crate) fn opened(&mut self, main: SessionId) {
        *self = Self {
            main: Some(main),
            ..Self::new(&self.cwd, self.active.clone(), self.enabled)
        };
    }

    /// The agent is about to replay a saved conversation.
    pub(crate) fn loading(&mut self, main: SessionId) {
        self.opened(main);
        self.replaying = true;
    }

    /// The replay is over: the subagents it named, each with what it did. What
    /// they were doing then says nothing about now.
    pub(crate) fn loaded(&mut self) -> Vec<Event> {
        self.replaying = false;
        self.held.clear();
        self.held_bytes = 0;
        let mut children: Vec<_> = self.children.values_mut().collect();
        children.sort_by_key(|child| child.number);
        let mut events = Vec::new();
        for child in children {
            child.transcript.replayed();
            child.messages.clear();
            events.push(Event::Subagent(child.info.clone()));
            let replay = std::mem::take(&mut child.replay);
            if !replay.is_empty() {
                events.push(Event::SubagentReplayed(child.info.id.clone(), replay));
            }
            // A folder named only in the replay is no permission to use it.
            // The working one stays, because inheriting could be wider.
            if let Some(additional) = &mut child.additional {
                additional.clear();
            }
        }
        events
    }

    pub(crate) fn begin(&mut self, run: RunId) {
        self.run = Some(run);
        if self.background.is_cancelled() {
            self.background = CancellationToken::new();
        }
        self.transcript.next_turn(run);
        for child in self.children.values_mut() {
            if !child.info.state.working() {
                child.transcript.forget();
            }
            child.revoked = false;
            if matches!(child.work, Work::Stopped) {
                child.work = Work::Inactive;
            }
        }
    }

    /// The turn is over. Later text of the agent is a new paragraph.
    pub(crate) fn ended(&mut self) {
        self.transcript.interrupt();
    }

    /// Between prompts, Stop concerns only what the parent began there.
    pub(crate) fn stop_background(&mut self) {
        self.background.cancel();
        self.close_own(None);
    }

    /// Ends the commands the main agent started in this turn, or between turns.
    fn close_own(&mut self, run: Option<RunId>) {
        let main = self.main.as_ref();
        services::close(&mut self.terminals, |term| {
            main == Some(&term.owner) && term.run == run
        });
    }

    /// During a prompt, Stop revokes every assignment of this turn, including
    /// nested sessions. Work still running from another turn is independent.
    pub(crate) fn stop_turn(&mut self, run: RunId) -> Vec<Event> {
        self.stop_background();
        self.close_own(Some(run));
        self.active.send_modify(|turn| {
            if let Some(turn) = turn {
                turn.cancelled = true;
            }
        });
        self.children
            .values_mut()
            .filter(|child| child.live() && (child.unclaimed || child.work_run == Some(run)))
            .filter_map(|child| child.stop(&mut self.terminals))
            .collect()
    }

    /// The text of the turn so far.
    pub(crate) fn said(&self) -> &str {
        self.transcript.said()
    }

    /// Something that may stay silent for long: a command, or a subagent.
    pub(crate) fn busy(&self) -> bool {
        self.transcript.tool_running() || self.children.values().any(|c| c.info.state.working())
    }

    /// The conversation itself. Any session is, until the agent has named it.
    pub(crate) fn is_main(&self, session: &SessionId) -> bool {
        self.main.as_ref().is_none_or(|main| main == session)
    }

    /// The turn in progress.
    pub(crate) fn turn(&self) -> Option<RunId> {
        self.active.borrow().as_ref().map(|turn| turn.run)
    }

    /// The turn that what the main agent does now belongs to.
    fn main_run(&self) -> Option<RunId> {
        let turn = self.turn();
        turn.or_else(|| self.run.filter(|_| self.delegated))
    }

    /// The events of one update, or `None` if it is not of this conversation
    /// or comes when its agent has nothing to do.
    pub(crate) fn hear(&mut self, note: SessionNotification) -> Option<Vec<Event>> {
        let main = self.main.as_ref()?;
        if main != &note.session_id && !self.children.contains_key(&note.session_id) {
            self.hold(note);
            return None;
        }
        let mut events = Vec::new();
        // Drain nested announcements iteratively. A long chain of children
        // arriving in reverse order must not exhaust the connection stack.
        let mut pending = Vec::new();
        let mut next = Some(note);
        while let Some(note) = next {
            if let SessionUpdate::SubagentUpdate(update) = note.update {
                if self.enabled {
                    let child = update.session_id.clone();
                    let new = !self.children.contains_key(&child);
                    events.extend(self.announce(note.session_id, update));
                    if new && self.children.contains_key(&child) {
                        self.release(&child, &mut pending);
                    }
                }
            } else if !self.replaying {
                self.activity(note, &mut events);
            } else {
                self.recall(note);
            }
            next = pending.pop();
        }
        Some(events)
    }

    /// Puts together what a subagent did before the load. The main agent's own
    /// part is in the store; only the subagents its tools started are noted.
    fn recall(&mut self, note: SessionNotification) {
        let session = note.session_id;
        let links = self.enabled.then(|| references(&note.update)).flatten();
        let done = match self.child_event(&session, note.update) {
            Some(Event::SubagentActivity(_, done)) => Some(done),
            Some(Event::SubagentPatched(_, SubagentPatch::Message(patch))) => {
                Some(SubagentActivity::Message(patch.apply(None)))
            }
            Some(Event::SubagentPatched(_, SubagentPatch::Tool(patch))) => {
                Some(SubagentActivity::Tool(patch.apply(None)))
            }
            _ => None,
        };
        if let (Some(done), Some(child)) = (done, self.children.get_mut(&session)) {
            join(&mut child.replay, done);
        }
        if let Some((tool, sessions)) = links {
            for child in sessions {
                self.link(&session, &tool, child);
            }
        }
    }

    /// Of a session under this conversation.
    fn id_of(&self, session: &SessionId) -> SubagentId {
        let main = self.main.as_ref().unwrap_or(session);
        SubagentId::new(main.0.clone(), session.0.clone())
    }

    fn activity(&mut self, note: SessionNotification, events: &mut Vec<Event>) {
        let main = self.main.as_ref() == Some(&note.session_id);
        let session = note.session_id;
        let links = self.enabled.then(|| references(&note.update)).flatten();
        if main {
            let Some(run) = self.main_run() else { return };
            let done = activity(&mut self.transcript, note.update);
            events.extend(done.and_then(|done| match done {
                Done::Text(text) => Some(Event::Text(run, text)),
                Done::Thought(block, text) => Some(Event::Thought(run, block, text)),
                Done::Tool(Report::Call(call)) => {
                    let run = self.transcript.run_of(&call.id).unwrap_or(run);
                    Some(Event::Tool(run, call))
                }
                // Of subagents only.
                Done::Tool(Report::Patch(_)) => None,
            }));
        } else {
            events.extend(self.child_event(&session, note.update));
        }
        if let Some((tool, sessions)) = links {
            for child in sessions {
                events.extend(self.link(&session, &tool, child));
            }
        }
    }

    fn child_event(&mut self, session: &SessionId, update: SessionUpdate) -> Option<Event> {
        let message = match update {
            SessionUpdate::SessionMessage(message) => self.message(session, message),
            SessionUpdate::SessionMessageChunk(chunk) => self.message_chunk(session, chunk),
            SessionUpdate::ConfigOptionUpdate(update) => {
                let child = self.children.get_mut(session)?;
                let (model, effort) = options::names(&update.config_options);
                if (&child.info.model, &child.info.effort) == (&model, &effort) {
                    return None;
                }
                (child.info.model, child.info.effort) = (model, effort);
                return Some(Event::Subagent(child.info.clone()));
            }
            update => {
                let id = self.id_of(session);
                let child = self.children.get_mut(session)?;
                let done = match activity(&mut child.transcript, update)? {
                    Done::Text(text) => SubagentActivity::Text(text),
                    Done::Thought(block, text) => SubagentActivity::Thought(block, text),
                    Done::Tool(Report::Call(call)) => SubagentActivity::Tool(call),
                    Done::Tool(Report::Patch(patch)) => {
                        return Some(Event::SubagentPatched(id, SubagentPatch::Tool(patch)));
                    }
                };
                return Some(Event::SubagentActivity(id, done));
            }
        };
        message
            .map(|patch| Event::SubagentPatched(self.id_of(session), SubagentPatch::Message(patch)))
    }

    fn hold(&mut self, note: SessionNotification) {
        if !self.enabled || self.held.len() >= HELD {
            return;
        }
        let bytes = serde_json::to_vec(&note).map_or(HELD_BYTES, |json| json.len());
        if self.held_bytes + bytes <= HELD_BYTES {
            self.held_bytes += bytes;
            self.held.push((note, bytes));
        }
    }

    /// What was held for a session that is now known.
    fn release(&mut self, session: &SessionId, pending: &mut Vec<SessionNotification>) {
        let start = pending.len();
        for (note, bytes) in self
            .held
            .extract_if(.., |(note, _)| note.session_id == *session)
        {
            self.held_bytes -= bytes;
            pending.push(note);
        }
        pending[start..].reverse();
    }

    /// Stop ended the work that this session, or one above it, gives out now.
    fn revoked(&self, session: &SessionId) -> bool {
        let mut session = session;
        while let Some(child) = self.children.get(session).filter(|child| !child.live()) {
            if child.revoked {
                return true;
            }
            session = &child.parent;
        }
        false
    }

    /// The first update about a subagent announces it, later ones change it.
    fn announce(&mut self, parent: SessionId, update: SubagentUpdate) -> Option<Event> {
        let id = update.session_id.clone();
        let of_main = self.main.as_ref() == Some(&parent);
        if id == parent || self.main.as_ref() == Some(&id) {
            return None;
        }
        self.delegated |= !self.replaying;
        let known = self.children.contains_key(&id);
        // An older subagent can delegate while the user is on a new turn, and
        // after a Stop that did not concern it.
        let by = self.children.get(&parent).filter(|child| child.live());
        let turn = match by {
            Some(parent) if !parent.unclaimed => parent.work_run,
            _ => self.run,
        };
        // What Stop ended cannot give out work, also once the agent confirmed
        // it: an update sent before that can still be on its way.
        let stopping = by.is_none() && (self.background.is_cancelled() || self.revoked(&parent));
        if !known {
            if self.children.len() >= SUBAGENTS {
                return None;
            }
            let link = self.links.remove(&id);
            let child = Child {
                info: Subagent {
                    id: self.id_of(&id),
                    parent: (!of_main).then(|| self.id_of(&parent)),
                    run: turn.or(self.run),
                    tool: link.filter(|(from, _)| *from == parent).map(|(_, t)| t),
                    title: None,
                    description: None,
                    model: None,
                    effort: None,
                    state: SubagentState::default(),
                    error: None,
                    can_stop: false,
                },
                number: self.children.len(),
                parent: parent.clone(),
                cwd: None,
                additional: None,
                transcript: self.transcript.beside(),
                messages: HashMap::new(),
                replay: Vec::new(),
                work_run: turn,
                unclaimed: false,
                work: Work::Replay,
                revoked: false,
            };
            self.children.insert(id.clone(), child);
            // Starting it can be all there is between two texts of the parent.
            if of_main {
                self.transcript.interrupt();
            } else if let Some(parent) = self.children.get_mut(&parent) {
                parent.transcript.interrupt();
            }
        }
        let replaying = self.replaying;
        let child = self.children.get_mut(&id).filter(|c| c.parent == parent)?;
        let before = child.info.clone();
        patch(&mut child.info.title, update.title, |t| line(&t, TITLE));
        patch(&mut child.info.description, update.description, |t| {
            line(&t, DESCRIPTION)
        });
        // Preserve narrower directories across replay and sparse updates.
        patch(&mut child.cwd, update.cwd, Some);
        patch(&mut child.additional, update.additional_directories, Some);
        if let Some(cwd) = &child.cwd {
            child.transcript.also_in(cwd);
        }
        if !replaying {
            match update.capabilities {
                MaybeUndefined::Undefined => {}
                MaybeUndefined::Null => child.info.can_stop = false,
                MaybeUndefined::Value(can) => child.info.can_stop = can.cancel.is_some(),
            }
            let new = match update.state {
                MaybeUndefined::Undefined => None,
                MaybeUndefined::Null => Some((SubagentState::Unconfirmed, None)),
                MaybeUndefined::Value(new) => Some(state(new)),
            };
            let resumes = new.as_ref().is_some_and(|(state, _)| state.working());
            if let Some((state, error)) = new {
                (child.info.state, child.info.error) = (state, error);
                if !resumes && matches!(child.work, Work::Stopped) {
                    child.work = Work::Inactive;
                }
            }
            if matches!(child.info.state, SubagentState::Idle(_)) {
                child.end_work(&mut self.terminals);
                child.work = Work::Inactive;
            } else if child.live() {
                if resumes && child.unclaimed {
                    child.work_run = turn;
                    child.unclaimed = false;
                }
            } else if stopping || matches!(child.work, Work::Stopped) {
                child.stop(&mut self.terminals);
            } else if resumes || matches!(child.work, Work::Replay) {
                child.work_run = turn;
                // One first named in a turn was started by it.
                child.unclaimed = !resumes && (known || turn.is_none());
                child.work = Work::Live(CancellationToken::new());
                child.revoked = false;
            }
        }
        let changed = !known || child.info != before;
        (changed && !replaying).then(|| Event::Subagent(child.info.clone()))
    }

    /// ACP has no separate spawn id. Use the first reference from the parent
    /// as the best available link. A later one could just be waiting for it.
    fn link(&mut self, from: &SessionId, tool: &str, id: SessionId) -> Option<Event> {
        let Some(child) = self.children.get_mut(&id) else {
            if self.links.len() < HELD {
                let link = || (from.clone(), tool.to_owned());
                self.links.entry(id).or_insert_with(link);
            }
            return None;
        };
        if child.parent != *from || child.info.tool.is_some() {
            return None;
        }
        child.info.tool = Some(tool.to_owned());
        Some(Event::Subagent(child.info.clone()))
    }

    fn message(&mut self, session: &SessionId, update: SessionMessage) -> Option<MessagePatch> {
        self.change_message(session, update.message_id, |message| {
            told(&mut message.from, update.sender_session_id);
            told(&mut message.to, update.recipient_session_id);
            let text = match update.content {
                MaybeUndefined::Undefined => return,
                MaybeUndefined::Null => String::new(),
                MaybeUndefined::Value(content) => keep_start(&text_of(content), MESSAGE),
            };
            message.text = Some(text);
            message.more.clear();
        })
    }

    fn message_chunk(
        &mut self,
        session: &SessionId,
        chunk: SessionMessageChunk,
    ) -> Option<MessagePatch> {
        let more = text_of(vec![chunk.content]);
        self.change_message(session, chunk.message_id, |message| {
            let text = message.text.as_ref().map_or(0, String::len);
            if text + message.more.len() < MESSAGE {
                message.more += &more;
                message.more = keep_start(&message.more, MESSAGE - text);
            }
        })
    }

    fn change_message(
        &mut self,
        session: &SessionId,
        id: MessageId,
        change: impl FnOnce(&mut Message),
    ) -> Option<MessagePatch> {
        let child = self.children.get_mut(session)?;
        if !child.messages.contains_key(&id) {
            if child.messages.len() >= MESSAGES {
                return None;
            }
            child.transcript.interrupt();
        }
        let message = child.messages.entry(id.clone()).or_default();
        change(message);
        let first = !std::mem::replace(&mut message.known, true);
        let (from, to) = (message.from.clone(), message.to.clone());
        let (text, more) = (message.text.clone(), message.more.clone());
        let party = |other: Option<SessionId>| match other {
            Some(other) if other == *session => Party::Itself,
            Some(other) if self.main.as_ref() == Some(&other) => Party::Other(Some(Peer::Main)),
            Some(other) if self.children.contains_key(&other) => {
                Party::Other(Some(Peer::Subagent(self.id_of(&other))))
            }
            _ => Party::Other(None),
        };
        Some(MessagePatch {
            id: id.0.to_string(),
            first,
            sender: from.map(party),
            recipient: to.map(party),
            text,
            more,
        })
    }

    /// Who asks in this session, if it may ask now.
    pub(crate) fn asker(&self, session: &SessionId) -> Option<Asker> {
        if self.main.as_ref()? == session {
            let until = match self.active.borrow().as_ref() {
                Some(turn) if turn.cancelled => return None,
                Some(turn) => Until::Turn(turn.run),
                None if self.background.is_cancelled() => return None,
                None => Until::Work(self.background.clone()),
            };
            return Some(Asker {
                run: self.main_run()?,
                subagent: None,
                until,
            });
        }
        let child = self.children.get(session)?;
        let Work::Live(work) = &child.work else {
            return None;
        };
        Some(Asker {
            run: self.turn().or(self.run)?,
            subagent: Some(child.info.id.clone()),
            until: Until::Work(work.clone()),
        })
    }

    /// Whether what was allowed then still is. A later turn of the same session
    /// does not count.
    pub(crate) fn allows(&self, until: &Until) -> bool {
        match until {
            Until::Turn(run) => {
                let turn = self.active.borrow();
                turn.as_ref().is_some_and(|turn| turn.goes_on(*run))
            }
            Until::Work(work) => !work.is_cancelled(),
        }
    }

    /// The tool calls of a session that [`asker`](Self::asker) knows.
    pub(crate) fn transcript(&mut self, session: &SessionId) -> &mut Transcript {
        match self.children.get_mut(session) {
            Some(child) => &mut child.transcript,
            None => &mut self.transcript,
        }
    }

    /// Files and terminals are for an agent at work, and not after Stop.
    pub(crate) fn may_work(&self, session: &SessionId) -> bool {
        self.asker(session).is_some()
    }

    /// Where the commands of a session run unless it says otherwise.
    fn folder(&self, session: &SessionId) -> &Path {
        let mut session = session;
        // A parent is always announced first, so this ends.
        while let Some(child) = self.children.get(session) {
            if let Some(cwd) = &child.cwd {
                return cwd;
            }
            session = &child.parent;
        }
        &self.cwd
    }

    /// The child may narrow the project scope, but it cannot enlarge it.
    /// Additional directories are inherited independently of the working one.
    pub(crate) fn roots(&self, session: &SessionId) -> Vec<PathBuf> {
        let mut roots = vec![self.folder(session).to_owned()];
        let mut session = session;
        while let Some(child) = self.children.get(session) {
            if let Some(additional) = &child.additional {
                roots.extend(additional.iter().cloned());
                break;
            }
            session = &child.parent;
        }
        roots
    }

    /// The session to cancel, if the agent lets the user stop this subagent.
    /// Its open requests end now. One of an earlier conversation of this chat is
    /// gone, whoever has its session id now.
    pub(crate) fn stop(&mut self, id: &SubagentId) -> Option<(SessionId, Option<Event>)> {
        if self.main.as_ref()?.0 != id.chat {
            return None;
        }
        let session = SessionId::new(id.session.clone());
        let child = self.children.get_mut(&session)?;
        if !child.info.can_stop || !child.live() {
            return None;
        }
        Some((session, child.stop(&mut self.terminals)))
    }
}
