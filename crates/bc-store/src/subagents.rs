//! Conversations of subagents (AGT-17b), apart from the chats they belong to.
use super::{id_text, parse_id, place};
use anyhow::{Context as _, Result};
use bc_core::{RunId, ThreadId};
use bc_engine::{
    Millis, Peer, StoredMessage, StoredPermission, StoredSubagent, StoredThought, StoredTool,
    Subagent, SubagentActivity, SubagentEntry, SubagentHistory, SubagentId, SubagentMessage,
    SubagentRequest, SubagentState, ToolCall, ToolContent, ToolKind, ToolStatus,
    subagent::ANSWER_END,
};
use bc_i18n::store as t;
use rusqlite::{Connection, OptionalExtension as _, Row, Transaction, params};

/// Position and order of an item that happens now in subagent `?1`.
const HERE: &str = "(SELECT octet_length(answer) FROM subagents WHERE id = ?1),
    (SELECT COUNT(*) FROM subagent_messages WHERE subagent = ?1)
        + (SELECT COUNT(*) FROM subagent_thoughts WHERE subagent = ?1)
        + (SELECT COUNT(*) FROM subagent_tools WHERE subagent = ?1)
        + (SELECT COUNT(*) FROM subagent_requests WHERE subagent = ?1)";

/// What [`summary`] reads.
fn columns() -> String {
    format!(
        "session, parent, run_id, tool_id, title, description, model, effort, state, error,
         started_at, ended_at, id, substr(answer, -{ANSWER_END}),
         (SELECT COUNT(*) FROM subagent_thoughts WHERE subagent = subagents.id)"
    )
}

/// The subagent and its row.
fn summary(row: &Row) -> rusqlite::Result<(i64, StoredSubagent)> {
    let id = |text: String| SubagentId(text.into());
    let run: Option<String> = row.get(2)?;
    let info = Subagent {
        id: id(row.get(0)?),
        parent: row.get::<_, Option<String>>(1)?.map(id),
        run: run.map(|run| parse_id(&run).map(RunId)).transpose()?,
        tool: row.get(3)?,
        title: row.get(4)?,
        description: row.get(5)?,
        model: row.get(6)?,
        effort: row.get(7)?,
        state: SubagentState::parse(&row.get::<_, String>(8)?),
        error: row.get(9)?,
        can_stop: false,
    };
    let stored = StoredSubagent {
        info,
        started_at: row.get(10)?,
        ended_at: row.get(11)?,
        answer_end: row.get(13)?,
        thoughts: row.get(14)?,
    };
    Ok((row.get(12)?, stored))
}

fn one(
    connection: &Connection,
    thread: ThreadId,
    id: &SubagentId,
) -> Result<Option<(i64, StoredSubagent)>> {
    let sql = format!(
        "SELECT {} FROM subagents WHERE thread_id = ?1 AND session = ?2",
        columns()
    );
    let mut query = connection.prepare_cached(&sql)?;
    Ok(query
        .query_row(params![id_text(thread.0), &*id.0], summary)
        .optional()?)
}

pub(super) fn store(tx: &Transaction, thread: ThreadId, new: Subagent, at: Millis) -> Result<()> {
    let (row, stored) = match one(tx, thread, &new.id)? {
        Some((row, mut known)) => {
            known.update(new, at);
            (Some(row), known)
        }
        None => (None, StoredSubagent::new(new, at)),
    };
    let info = stored.info;
    // With a row of its own number, the one that is there.
    tx.prepare_cached(
        "INSERT INTO subagents (id, thread_id, session, parent, run_id, tool_id, title,
             description, model, effort, state, error, started_at, ended_at, updated_at)
         VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, ?12, ?13, ?14, ?15)
         ON CONFLICT (id) DO UPDATE SET run_id = ?5, tool_id = ?6, title = ?7,
             description = ?8, model = ?9, effort = ?10, state = ?11, error = ?12,
             started_at = ?13, ended_at = ?14, updated_at = ?15",
    )?
    .execute(params![
        row,
        id_text(thread.0),
        &*info.id.0,
        info.parent.as_ref().map(|parent| &*parent.0),
        info.run.map(|run| id_text(run.0)),
        info.tool,
        info.title,
        info.description,
        info.model,
        info.effort,
        info.state.name(),
        info.error,
        stored.started_at,
        stored.ended_at,
        at
    ])?;
    Ok(())
}

pub(super) fn add(
    tx: &Transaction,
    thread: ThreadId,
    id: &SubagentId,
    entries: Vec<SubagentEntry>,
    at: Millis,
) -> Result<()> {
    let row: i64 = tx
        .prepare_cached(
            "UPDATE subagents SET updated_at = ?3 WHERE thread_id = ?1 AND session = ?2
             RETURNING id",
        )?
        .query_row(params![id_text(thread.0), &*id.0, at], |row| row.get(0))
        .optional()?
        .context(t::unknown_subagent())?;
    for entry in entries {
        add_entry(tx, row, entry)?;
    }
    Ok(())
}

fn add_entry(tx: &Transaction, row: i64, entry: SubagentEntry) -> Result<()> {
    match entry {
        SubagentEntry::Did(SubagentActivity::Text(text)) => {
            tx.prepare_cached("UPDATE subagents SET answer = answer || ?2 WHERE id = ?1")?
                .execute(params![row, text])?;
        }
        SubagentEntry::Did(SubagentActivity::Thought(id, text)) => {
            tx.prepare_cached(&format!(
                "INSERT INTO subagent_thoughts (subagent, id, text, position, ord)
                 VALUES (?1, ?2, ?3, {HERE})
                 ON CONFLICT (subagent, id) DO UPDATE SET text = text || ?3"
            ))?
            .execute(params![row, id, text])?;
        }
        SubagentEntry::Did(SubagentActivity::Message(message)) => {
            let peer = match &message.peer {
                Some(Peer::Subagent(id)) => Some(&*id.0),
                _ => None,
            };
            tx.prepare_cached(&format!(
                "INSERT INTO subagent_messages (subagent, id, sent, main, peer, text, position, ord)
                 VALUES (?1, ?2, ?3, ?4, ?5, ?6, {HERE})
                 ON CONFLICT (subagent, id) DO UPDATE SET
                     sent = ?3, main = ?4, peer = ?5, text = ?6"
            ))?
            .execute(params![
                row,
                message.id,
                message.sent,
                message.peer == Some(Peer::Main),
                peer,
                message.text
            ])?;
        }
        SubagentEntry::Did(SubagentActivity::Tool(call)) => add_tool(tx, row, call)?,
        SubagentEntry::Asked {
            run,
            id,
            title,
            question,
        } => {
            tx.prepare_cached(&format!(
                "INSERT OR IGNORE INTO subagent_requests
                     (subagent, run_id, id, title, question, position, ord)
                 VALUES (?1, ?2, ?3, ?4, ?5, {HERE})"
            ))?
            .execute(params![row, id_text(run.0), id as i64, title, question])?;
        }
        SubagentEntry::Answered { run, id, choice } => {
            let (label, allowed) = choice.unzip();
            tx.prepare_cached(
                "UPDATE subagent_requests SET choice = ?4, allowed = ?5
                 WHERE subagent = ?1 AND run_id = ?2 AND id = ?3",
            )?
            .execute(params![row, id_text(run.0), id as i64, label, allowed])?;
        }
    }
    Ok(())
}

/// The first update after a load can name the call by its id alone. What it
/// does not say stays.
fn add_tool(tx: &Transaction, row: i64, call: ToolCall) -> Result<()> {
    tx.prepare_cached(&format!(
        "INSERT INTO subagent_tools (subagent, id, kind, status, title, position, ord)
         VALUES (?1, ?2, ?3, ?4, ?5, {HERE})
         ON CONFLICT (subagent, id) DO UPDATE SET status = ?4,
             kind = CASE ?3 WHEN ?6 THEN kind ELSE ?3 END,
             title = CASE ?5 WHEN '' THEN title ELSE ?5 END"
    ))?
    .execute(params![
        row,
        call.id,
        call.kind.name(),
        call.status.name(),
        call.title,
        ToolKind::Other.name()
    ])?;
    if call.content.is_empty() {
        return Ok(());
    }
    tx.prepare_cached("DELETE FROM subagent_tool_content WHERE subagent = ?1 AND tool_id = ?2")?
        .execute(params![row, call.id])?;
    let mut insert = tx.prepare_cached(
        "INSERT INTO subagent_tool_content (subagent, tool_id, seq, path, old_text, new_text)
         VALUES (?1, ?2, ?3, ?4, ?5, ?6)",
    )?;
    for (seq, content) in call.content.into_iter().enumerate() {
        let (path, old, new) = match content {
            ToolContent::Text(text) => (None, None, text),
            ToolContent::Diff { path, old, new } => (Some(path), old, new),
        };
        insert.execute(params![row, call.id, seq as i64, path, old, new])?;
    }
    Ok(())
}

/// Of one thread, or of all when the application starts.
pub(super) fn interrupt(tx: &Transaction, thread: Option<ThreadId>) -> Result<()> {
    let thread = thread.map(|thread| id_text(thread.0));
    tx.execute(
        "UPDATE subagent_tools SET status = ?2
         WHERE status IN ('pending', 'running') AND (?1 IS NULL
             OR subagent IN (SELECT id FROM subagents WHERE thread_id = ?1))",
        params![thread, ToolStatus::Failed.name()],
    )?;
    // The time of the last write is the last sign of life.
    tx.execute(
        "UPDATE subagents SET state = ?2, ended_at = updated_at
         WHERE state IN ('running', 'waiting') AND (?1 IS NULL OR thread_id = ?1)",
        params![thread, SubagentState::Interrupted.name()],
    )?;
    Ok(())
}

pub(super) fn list(connection: &Connection, thread: ThreadId) -> Result<Vec<StoredSubagent>> {
    let sql = format!(
        "SELECT {} FROM subagents WHERE thread_id = ?1 ORDER BY id",
        columns()
    );
    let mut query = connection.prepare_cached(&sql)?;
    let rows = query.query_map([id_text(thread.0)], |row| Ok(summary(row)?.1))?;
    Ok(rows.collect::<rusqlite::Result<_>>()?)
}

pub(super) fn history(
    connection: &Connection,
    thread: ThreadId,
    id: &SubagentId,
) -> Result<Option<SubagentHistory>> {
    let Some((row, subagent)) = one(connection, thread, id)? else {
        return Ok(None);
    };
    let answer = connection
        .prepare_cached("SELECT answer FROM subagents WHERE id = ?1")?
        .query_row([row], |row| row.get(0))?;
    let messages = connection
        .prepare_cached(
            "SELECT id, sent, main, peer, text, position, ord FROM subagent_messages
             WHERE subagent = ?1 ORDER BY ord",
        )?
        .query_map([row], |row| {
            let peer = row.get::<_, Option<String>>(3)?;
            let peer = peer.map(|id| Peer::Subagent(SubagentId(id.into())));
            let main = row.get::<_, bool>(2)?.then_some(Peer::Main);
            Ok(StoredMessage {
                message: SubagentMessage {
                    id: row.get(0)?,
                    sent: row.get(1)?,
                    peer: main.or(peer),
                    text: row.get(4)?,
                },
                place: place(row.get(5)?, row.get(6)?, 0),
            })
        })?
        .collect::<rusqlite::Result<_>>()?;
    let thoughts = connection
        .prepare_cached(
            "SELECT id, text, position, ord FROM subagent_thoughts
             WHERE subagent = ?1 ORDER BY id",
        )?
        .query_map([row], |row| {
            Ok(StoredThought {
                id: row.get(0)?,
                text: row.get(1)?,
                place: place(row.get(2)?, row.get(3)?, 0),
            })
        })?
        .collect::<rusqlite::Result<_>>()?;
    let requests = connection
        .prepare_cached(
            "SELECT run_id, id, title, question, choice, allowed, position, ord
             FROM subagent_requests WHERE subagent = ?1 ORDER BY ord",
        )?
        .query_map([row], |row| {
            let choice: Option<String> = row.get(4)?;
            Ok(SubagentRequest {
                run: RunId(parse_id(&row.get::<_, String>(0)?)?),
                request: StoredPermission {
                    id: row.get::<_, i64>(1)? as u64,
                    title: row.get(2)?,
                    question: row.get(3)?,
                    choice: choice.zip(row.get(5)?),
                    place: place(row.get(6)?, row.get(7)?, 0),
                },
            })
        })?
        .collect::<rusqlite::Result<_>>()?;
    Ok(Some(SubagentHistory {
        subagent,
        answer,
        messages,
        thoughts,
        tools: tools(connection, row)?,
        requests,
    }))
}

fn tools(connection: &Connection, subagent: i64) -> Result<Vec<StoredTool>> {
    let mut tools = connection
        .prepare_cached(
            "SELECT id, kind, status, title, position, ord FROM subagent_tools
             WHERE subagent = ?1 ORDER BY ord",
        )?
        .query_map([subagent], |row| {
            Ok(StoredTool {
                call: ToolCall {
                    id: row.get(0)?,
                    kind: ToolKind::parse(&row.get::<_, String>(1)?),
                    status: ToolStatus::parse(&row.get::<_, String>(2)?),
                    title: row.get(3)?,
                    content: Vec::new(),
                },
                place: place(row.get(4)?, row.get(5)?, 0),
            })
        })?
        .collect::<rusqlite::Result<Vec<_>>>()?;
    let mut contents = connection.prepare_cached(
        "SELECT path, old_text, new_text FROM subagent_tool_content
         WHERE subagent = ?1 AND tool_id = ?2 ORDER BY seq",
    )?;
    for tool in &mut tools {
        tool.call.content = contents
            .query_map(params![subagent, tool.call.id], |row| {
                let new = row.get(2)?;
                Ok(match row.get::<_, Option<String>>(0)? {
                    Some(path) => ToolContent::Diff {
                        path,
                        old: row.get(1)?,
                        new,
                    },
                    None => ToolContent::Text(new),
                })
            })?
            .collect::<rusqlite::Result<_>>()?;
    }
    Ok(tools)
}
