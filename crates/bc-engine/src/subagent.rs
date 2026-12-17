//! Agents that another agent of the conversation started. Each has a
//! conversation of its own, which the user can read but not write to.
use crate::{
    Millis, StoredPermission, StoredThought, StoredTool, ToolCall, ToolContent, ToolKind,
    ToolStatus, tools::Place,
};
use bc_core::{AgentOutcome, RunId};
use std::sync::Arc;

/// A subagent of one conversation of the agent. Stays the same when the agent
/// loads that conversation. A chat whose conversation could not be loaded goes
/// on in a new one, where the same `session` is another subagent.
#[derive(Clone, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct SubagentId {
    /// The agent's session of the conversation, the one of [`Ready`](crate::Ready).
    pub chat: Arc<str>,
    /// The agent's session of the subagent.
    pub session: Arc<str>,
}

impl SubagentId {
    pub fn new(chat: impl Into<Arc<str>>, session: impl Into<Arc<str>>) -> Self {
        Self {
            chat: chat.into(),
            session: session.into(),
        }
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum SubagentState {
    /// The agent has not said, or no longer knows. Says nothing about a result.
    #[default]
    Unconfirmed,
    Running,
    /// It cannot go on without the user.
    Waiting,
    /// Not working now, with the result of its last work if the agent gave one.
    /// Its parent can give it more.
    Idle(Option<AgentOutcome>),
    /// It was at work when its session ended, or was told to stop and had not
    /// confirmed it. Only the store says this.
    Interrupted,
}

impl SubagentState {
    const ALL: [Self; 8] = [
        Self::Unconfirmed,
        Self::Running,
        Self::Waiting,
        Self::Idle(None),
        Self::Idle(Some(AgentOutcome::Completed)),
        Self::Idle(Some(AgentOutcome::Cancelled)),
        Self::Idle(Some(AgentOutcome::Failed)),
        Self::Interrupted,
    ];

    pub fn working(self) -> bool {
        matches!(self, Self::Running | Self::Waiting)
    }

    /// Text for the store.
    pub fn name(self) -> &'static str {
        match self {
            Self::Unconfirmed => "unconfirmed",
            Self::Running => "running",
            Self::Waiting => "waiting",
            Self::Idle(None) => "idle",
            Self::Idle(Some(AgentOutcome::Completed)) => "completed",
            Self::Idle(Some(AgentOutcome::Cancelled)) => "cancelled",
            Self::Idle(Some(AgentOutcome::Failed)) => "failed",
            Self::Interrupted => "interrupted",
        }
    }

    pub fn parse(name: &str) -> Self {
        Self::ALL
            .into_iter()
            .find(|state| state.name() == name)
            .unwrap_or_default()
    }
}

/// A snapshot of one subagent; a later one with the same id replaces it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Subagent {
    pub id: SubagentId,
    /// The subagent that started it, `None` for the main agent. Never changes.
    pub parent: Option<SubagentId>,
    /// The turn it was started in. `None` for one from a saved conversation.
    pub run: Option<RunId>,
    /// The parent's tool call that started it. Claude does not show that call.
    pub tool: Option<String>,
    pub title: Option<String>,
    /// Its role. What it was asked to do comes as a [`SubagentMessage`].
    pub description: Option<String>,
    /// The names of its model and reasoning effort, when the agent gave them.
    pub model: Option<String>,
    pub effort: Option<String>,
    pub state: SubagentState,
    /// Why its last work failed, for the user.
    pub error: Option<String>,
    /// [`Session::stop_subagent`](crate::Session::stop_subagent) works.
    pub can_stop: bool,
}

impl Subagent {
    /// Takes a later snapshot. One from after a load knows less than what is
    /// stored: where the subagent came from stays as it was, and the result of
    /// its last work stays until the agent reports something newer.
    pub fn update(&mut self, new: Subagent) {
        self.run = self.run.or(new.run);
        self.tool = self.tool.take().or(new.tool);
        self.title = new.title.or(self.title.take());
        self.description = new.description.or(self.description.take());
        self.model = new.model.or(self.model.take());
        self.effort = new.effort.or(self.effort.take());
        if new.state != SubagentState::Unconfirmed || self.state.working() {
            (self.state, self.error) = (new.state, new.error);
        }
        self.can_stop = new.can_stop;
    }
}

/// Who a subagent exchanged a message with.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Peer {
    Main,
    Subagent(SubagentId),
}

/// A message between a subagent and another agent, in the subagent's
/// conversation. The first one it received is the task it was given. A later
/// snapshot with the same id replaces it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SubagentMessage {
    pub id: String,
    /// The subagent wrote it; otherwise it received it.
    pub sent: bool,
    /// The other side, when the agent named it.
    pub peer: Option<Peer>,
    /// Empty when the agent did not show what it says.
    pub text: String,
}

/// What happens in the conversation of one subagent.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum SubagentActivity {
    Message(SubagentMessage),
    /// To append to its answer.
    Text(String),
    /// To append to this block of reasoning. Blocks are numbered from 0, and
    /// the numbers go on in a later session.
    Thought(u32, String),
    /// A tool call started or changed. Its id is unique in this subagent only.
    Tool(ToolCall),
}

/// Who sent or received a message.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Party {
    /// The subagent in whose conversation the message is.
    Itself,
    /// `None` when the agent did not name it.
    Other(Option<Peer>),
}

/// What the driver has heard of one message. It may not know how the message
/// began, for example after a load, so only what it was told is here. Each one
/// tells everything since the `first`.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct MessagePatch {
    pub id: String,
    /// Begins anew: what is already stored is what it adds to.
    pub first: bool,
    pub sender: Option<Party>,
    pub recipient: Option<Party>,
    /// The text to add to, when the agent told the whole of it.
    pub text: Option<String>,
    pub more: String,
}

impl MessagePatch {
    pub fn apply(self, base: Option<&SubagentMessage>) -> SubagentMessage {
        let (mut sender, mut recipient) = (Party::Other(None), Party::Other(None));
        if let Some(base) = base {
            let other = Party::Other(base.peer.clone());
            (sender, recipient) = match base.sent {
                true => (Party::Itself, other),
                false => (other, Party::Itself),
            };
        }
        sender = self.sender.unwrap_or(sender);
        recipient = self.recipient.unwrap_or(recipient);
        let sent = sender == Party::Itself;
        let peer = match if sent { recipient } else { sender } {
            Party::Itself => None,
            Party::Other(peer) => peer,
        };
        let known = || base.map(|base| base.text.clone()).unwrap_or_default();
        SubagentMessage {
            id: self.id,
            sent,
            peer,
            text: self.text.unwrap_or_else(known) + &self.more,
        }
    }
}

/// The same for a tool call.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct ToolPatch {
    pub id: String,
    pub first: bool,
    pub kind: Option<ToolKind>,
    pub status: Option<ToolStatus>,
    pub title: Option<String>,
    pub content: Option<Vec<ToolContent>>,
    /// Output streamed beside the content.
    pub output: String,
}

impl ToolPatch {
    pub fn apply(self, base: Option<&ToolCall>) -> ToolCall {
        let mut call = base.cloned().unwrap_or_default();
        call.id = self.id;
        call.kind = self.kind.unwrap_or(call.kind);
        call.status = self.status.unwrap_or(call.status);
        call.title = self.title.unwrap_or(call.title);
        ToolContent::replace(&mut call.content, self.content.unwrap_or_default());
        if !self.output.is_empty() {
            call.content.push(ToolContent::Text(self.output));
        }
        call
    }
}

/// Part of a subagent's conversation that only makes sense with what is
/// already known of it. A driver sends it; the window gets the whole, as a
/// [`SubagentActivity`].
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum SubagentPatch {
    Message(MessagePatch),
    Tool(ToolPatch),
}

/// A subagent as the store keeps it, without its conversation.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct StoredSubagent {
    /// `can_stop` is never stored: it holds only in the session that said so.
    pub info: Subagent,
    /// When its last work began and ended, if the application saw it.
    pub started_at: Option<Millis>,
    pub ended_at: Option<Millis>,
    /// How many blocks of reasoning it has.
    pub thoughts: u32,
    /// The last [`ANSWER_END`] characters of its answer, for a line about it.
    pub answer_end: String,
}

/// See [`StoredSubagent::answer_end`].
pub const ANSWER_END: usize = 400;

impl StoredSubagent {
    pub fn new(info: Subagent, at: Millis) -> Self {
        Self {
            started_at: info.state.working().then_some(at),
            info,
            ended_at: None,
            thoughts: 0,
            answer_end: String::new(),
        }
    }

    /// See [`Subagent::update`].
    pub fn update(&mut self, new: Subagent, at: Millis) {
        let worked = self.info.state.working();
        self.info.update(new);
        match (worked, self.info.state.working()) {
            (false, true) => (self.started_at, self.ended_at) = (Some(at), None),
            (true, false) => self.ended_at = Some(at),
            _ => {}
        }
    }

    /// It began work that nobody has seen the end of: it is still at work, or
    /// was stopped and the agent has not confirmed that. One that was only
    /// named has not begun any.
    pub fn unfinished(&self) -> bool {
        self.info.state.working()
            || self.info.state == SubagentState::Unconfirmed && self.started_at.is_some()
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct StoredMessage {
    pub message: SubagentMessage,
    pub place: Place,
}

/// A permission or a question of a subagent. Its turn keeps the same one, with
/// the same number. Without a choice it was cancelled or lost; a stored request
/// can never be answered.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SubagentRequest {
    /// The turn that showed it.
    pub run: RunId,
    pub request: StoredPermission,
}

/// The whole conversation of one subagent. A [`Place`] refers to `answer`,
/// which goes on through all its work.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SubagentHistory {
    pub subagent: StoredSubagent,
    pub answer: String,
    /// These are in the order they first appeared.
    pub messages: Vec<StoredMessage>,
    pub thoughts: Vec<StoredThought>,
    pub tools: Vec<StoredTool>,
    pub requests: Vec<SubagentRequest>,
    /// The same work as the agent told it when it last loaded the conversation.
    /// Only there when the two differ and nobody can tell where the missing
    /// parts belong. To show beside the rest, never mixed with it.
    pub apart: Option<Box<SubagentReplay>>,
}

/// See [`SubagentHistory::apart`], with the same fields.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SubagentReplay {
    pub answer: String,
    pub messages: Vec<StoredMessage>,
    pub thoughts: Vec<StoredThought>,
    pub tools: Vec<StoredTool>,
}

/// Something to add to the stored conversation of a subagent.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum SubagentEntry {
    Did(SubagentActivity),
    /// `question` as in [`StoredPermission`].
    Asked {
        run: RunId,
        id: u64,
        title: String,
        question: bool,
    },
    /// `choice` as in [`StoredPermission`].
    Answered {
        run: RunId,
        id: u64,
        choice: Option<(String, bool)>,
    },
}

/// Adds to entries not stored or sent yet. Pieces of one text become one, and a new
/// snapshot takes the place of the old one.
pub fn join(entries: &mut Vec<SubagentEntry>, new: SubagentActivity) {
    use SubagentActivity::{Message, Text, Thought, Tool};
    use SubagentEntry::Did;
    let known = match &new {
        // Text after anything else begins at a new place.
        Text(_) => entries.last_mut().filter(|e| matches!(e, Did(Text(_)))),
        Thought(block, _) => entries
            .iter_mut()
            .rfind(|e| matches!(e, Did(Thought(known, _)) if known == block)),
        Message(new) => entries
            .iter_mut()
            .rfind(|e| matches!(e, Did(Message(known)) if known.id == new.id)),
        Tool(new) => entries
            .iter_mut()
            .rfind(|e| matches!(e, Did(Tool(known)) if known.id == new.id)),
    };
    match (known, new) {
        (Some(Did(Text(text))), Text(more)) | (Some(Did(Thought(_, text))), Thought(_, more)) => {
            text.push_str(&more)
        }
        (Some(known), new) => *known = Did(new),
        (None, new) => entries.push(Did(new)),
    }
}

/// What an update of a stored tool call leaves as it was. The first one after
/// a load can name the call by its id alone.
pub(crate) fn update_tool(known: &mut ToolCall, new: ToolCall) {
    known.status = new.status;
    if new.kind != ToolKind::Other {
        known.kind = new.kind;
    }
    if !new.title.is_empty() {
        known.title = new.title;
    }
    if !new.content.is_empty() {
        known.content = new.content;
    }
}

/// For [`MemoryStore`](crate::MemoryStore).
impl SubagentHistory {
    pub(crate) fn new(info: Subagent, at: Millis) -> Self {
        Self {
            subagent: StoredSubagent::new(info, at),
            answer: String::new(),
            messages: Vec::new(),
            thoughts: Vec::new(),
            tools: Vec::new(),
            requests: Vec::new(),
            apart: None,
        }
    }

    pub(crate) fn summary(&self) -> StoredSubagent {
        let end = self.answer.char_indices().rev().nth(ANSWER_END - 1);
        let mut subagent = self.subagent.clone();
        subagent.info.can_stop = false;
        subagent.thoughts = self.thoughts.len() as u32;
        subagent.answer_end = self.answer[end.map_or(0, |(at, _)| at)..].to_owned();
        subagent
    }

    pub(crate) fn add(&mut self, entry: SubagentEntry) {
        let items =
            self.messages.len() + self.thoughts.len() + self.tools.len() + self.requests.len();
        let place = Place {
            at: self.answer.len(),
            order: items as u32,
        };
        match entry {
            SubagentEntry::Did(SubagentActivity::Text(text)) => self.answer.push_str(&text),
            SubagentEntry::Did(SubagentActivity::Thought(id, text)) => {
                match self.thoughts.iter_mut().find(|known| known.id == id) {
                    Some(known) => known.text.push_str(&text),
                    None => self.thoughts.push(StoredThought { id, text, place }),
                }
            }
            SubagentEntry::Did(SubagentActivity::Message(message)) => {
                let known = &mut self.messages;
                match known.iter_mut().find(|m| m.message.id == message.id) {
                    Some(known) => known.message = message,
                    None => known.push(StoredMessage { message, place }),
                }
            }
            SubagentEntry::Did(SubagentActivity::Tool(call)) => {
                match self.tools.iter_mut().find(|t| t.call.id == call.id) {
                    Some(known) => update_tool(&mut known.call, call),
                    None => self.tools.push(StoredTool { call, place }),
                }
            }
            SubagentEntry::Asked {
                run,
                id,
                title,
                question,
            } => self.requests.push(SubagentRequest {
                run,
                request: StoredPermission {
                    id,
                    title,
                    choice: None,
                    place,
                    question,
                },
            }),
            SubagentEntry::Answered { run, id, choice } => {
                let mut known = self.requests.iter_mut();
                if let Some(known) = known.find(|r| (r.run, r.request.id) == (run, id)) {
                    known.request.choice = choice;
                }
            }
        }
    }

    /// See [`Change::SubagentReplay`](crate::Change::SubagentReplay).
    pub(crate) fn replay(&self, entries: Vec<SubagentEntry>) -> Option<Box<SubagentReplay>> {
        if entries.is_empty() {
            return None;
        }
        let mut told = Self::new(self.subagent.info.clone(), 0);
        entries.into_iter().for_each(|entry| told.add(entry));
        Some(Box::new(SubagentReplay {
            answer: told.answer,
            messages: told.messages,
            thoughts: told.thoughts,
            tools: told.tools,
        }))
    }

    /// See [`Change::InterruptSubagents`](crate::Change::InterruptSubagents).
    pub(crate) fn interrupt(&mut self, last_seen: Millis) {
        if self.subagent.unfinished() {
            self.subagent.info.state = SubagentState::Interrupted;
            self.subagent.ended_at.get_or_insert(last_seen);
        }
        for tool in &mut self.tools {
            if !tool.call.status.finished() {
                tool.call.status = ToolStatus::Failed;
            }
        }
    }
}
