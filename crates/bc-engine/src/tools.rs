//! What an agent did with its tools, as the transcript and the permission card
//! show it. The agent's client bounds the sizes before these reach the engine.

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum ToolKind {
    Read,
    Edit,
    Delete,
    Move,
    Search,
    Execute,
    Think,
    Fetch,
    #[default]
    Other,
}

impl ToolKind {
    const ALL: [ToolKind; 9] = [
        Self::Read,
        Self::Edit,
        Self::Delete,
        Self::Move,
        Self::Search,
        Self::Execute,
        Self::Think,
        Self::Fetch,
        Self::Other,
    ];

    pub fn name(self) -> &'static str {
        match self {
            Self::Read => "read",
            Self::Edit => "edit",
            Self::Delete => "delete",
            Self::Move => "move",
            Self::Search => "search",
            Self::Execute => "execute",
            Self::Think => "think",
            Self::Fetch => "fetch",
            Self::Other => "other",
        }
    }

    pub fn parse(name: &str) -> Self {
        Self::ALL
            .into_iter()
            .find(|kind| kind.name() == name)
            .unwrap_or_default()
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum ToolStatus {
    /// Waiting for its input or for permission.
    #[default]
    Pending,
    Running,
    Done,
    Failed,
}

impl ToolStatus {
    const ALL: [ToolStatus; 4] = [Self::Pending, Self::Running, Self::Done, Self::Failed];

    pub fn name(self) -> &'static str {
        match self {
            Self::Pending => "pending",
            Self::Running => "running",
            Self::Done => "done",
            Self::Failed => "failed",
        }
    }

    pub fn parse(name: &str) -> Self {
        Self::ALL
            .into_iter()
            .find(|status| status.name() == name)
            .unwrap_or_default()
    }

    pub fn finished(self) -> bool {
        matches!(self, Self::Done | Self::Failed)
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum ToolContent {
    /// Output or a description from the agent.
    Text(String),
    /// A file change, proposed or made.
    Diff {
        /// Relative to the agent's working folder when inside it.
        path: String,
        /// `None` for a new file.
        old: Option<String>,
        new: String,
    },
}

impl ToolContent {
    /// New content replaces the old. A result without a diff (the error of a
    /// rejected edit, say) keeps the change that was proposed, and no content
    /// leaves what there was.
    pub fn replace(current: &mut Vec<Self>, new: Vec<Self>) {
        if new.is_empty() {
            return;
        }
        if !new.iter().any(|c| matches!(c, Self::Diff { .. })) {
            current.retain(|c| matches!(c, Self::Diff { .. }));
            current.extend(new);
        } else {
            *current = new;
        }
    }
}

/// A snapshot of one tool call; a later one with the same id replaces it.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct ToolCall {
    /// The agent's id, unique within its turn.
    pub id: String,
    pub kind: ToolKind,
    pub status: ToolStatus,
    pub title: String,
    pub content: Vec<ToolContent>,
}

/// Where something happened in a turn: after `at` bytes of the answer, and in
/// `order` among the items at the same byte.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub struct Place {
    pub at: usize,
    pub order: u32,
}
