//! Agents that another agent of the conversation started. Each has a
//! conversation of its own, which the user can read but not write to.
use crate::ToolCall;
use bc_core::{AgentOutcome, RunId};
use std::sync::Arc;

/// The agent's own name for the session of a subagent. Stays the same when
/// the agent loads a saved conversation.
#[derive(Clone, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct SubagentId(pub Arc<str>);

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
}

impl SubagentState {
    pub fn working(self) -> bool {
        matches!(self, Self::Running | Self::Waiting)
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
    /// To append to this block of reasoning. Blocks are numbered from 0.
    Thought(u32, String),
    /// A tool call started or changed. Its id is unique in this subagent only.
    Tool(ToolCall),
}
