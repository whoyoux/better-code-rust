//! Messages waiting for the end of a turn (CMP-07). The store owns the queue:
//! one writer orders every edit, removal and send, so an edit either reaches
//! the message before it is sent or is refused. The pump takes the next
//! message, the UI only shows snapshots.
use crate::{Attachment, SubagentId};
use bc_core::RunId;
use bc_i18n::engine as t;
use std::fmt;

/// Why nothing is sent until the user resumes the queue.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PauseReason {
    Stopped,
    /// The turn failed, was refused or ran into the account's limit.
    Failed,
    /// The next message has an attachment that cannot be sent.
    Attachment,
    /// The connection ended, so the result of the last turn may be unknown.
    Disconnected,
    Restarted,
    ProviderDisabled,
    Archived,
}

impl PauseReason {
    const ALL: [Self; 7] = [
        Self::Stopped,
        Self::Failed,
        Self::Attachment,
        Self::Disconnected,
        Self::Restarted,
        Self::ProviderDisabled,
        Self::Archived,
    ];

    /// The name stored in the database.
    pub fn name(self) -> &'static str {
        match self {
            Self::Stopped => "stopped",
            Self::Failed => "failed",
            Self::Attachment => "attachment",
            Self::Disconnected => "disconnected",
            Self::Restarted => "restarted",
            Self::ProviderDisabled => "provider_disabled",
            Self::Archived => "archived",
        }
    }

    /// An unknown reason still keeps the queue paused.
    pub fn parse(name: &str) -> Self {
        Self::ALL
            .into_iter()
            .find(|reason| reason.name() == name)
            .unwrap_or(Self::Disconnected)
    }
}

impl fmt::Display for PauseReason {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(match self {
            Self::Stopped => t::answer_stopped(),
            Self::Failed => t::answer_failed(),
            Self::Attachment => t::attachment_not_sent(),
            Self::Disconnected => t::connection_lost(),
            Self::Restarted => t::app_restarted(),
            Self::ProviderDisabled => t::provider_off(),
            Self::Archived => t::was_archived(),
        })
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct QueuedMessage {
    /// Becomes the id of the turn, which can be started only once.
    pub id: RunId,
    pub text: String,
    pub attachments: Vec<Attachment>,
}

/// The queue of one thread after some change.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Queue {
    /// Grows with every change; tells the newer of two snapshots.
    pub revision: i64,
    /// Kept also while the queue is empty, so a message added just after a
    /// failed turn waits too. Sending a message directly clears it.
    pub paused: Option<PauseReason>,
    /// Oldest first.
    pub messages: Vec<QueuedMessage>,
}

impl Queue {
    /// The next message goes out without the user doing anything.
    pub fn live(&self) -> bool {
        !self.messages.is_empty() && self.paused.is_none()
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum QueueChange {
    /// Adds a message at the end. Refused when the thread is not stored.
    Add(QueuedMessage),
    /// Replaces the text and the attachments. Refused when the message has
    /// already been sent or removed.
    Edit(QueuedMessage),
    /// Refused when the message has already been sent or removed.
    Remove(RunId),
    /// Keeps an earlier reason.
    Pause(PauseReason),
    Resume,
}

/// What became of a [`QueueChange`]. A refusal changes nothing.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct QueueReply {
    pub accepted: bool,
    pub queue: Queue,
}

/// What a session asks of its pump besides commands, also during a turn.
pub(crate) enum Control {
    /// A message was added: send it if the agent is free.
    Check,
    Resume,
    /// The user stopped this turn.
    Stop(RunId),
    StopSubagent(SubagentId),
    ReadSubagent(SubagentId),
}

pub(crate) fn new_message(text: String, attachments: Vec<Attachment>) -> QueuedMessage {
    QueuedMessage {
        id: RunId(uuid::Uuid::now_v7().as_u128()),
        text,
        attachments,
    }
}

/// Blank messages never enter the queue.
pub(crate) fn acceptable(change: &QueueChange) -> bool {
    match change {
        QueueChange::Add(message) | QueueChange::Edit(message) => {
            !message.text.trim().is_empty() || !message.attachments.is_empty()
        }
        _ => true,
    }
}
