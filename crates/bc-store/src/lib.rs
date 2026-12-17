//! SQLite state store: one writer thread, WAL, one application instance per data directory.
mod search;
mod subagents;

use anyhow::{Context, Result, anyhow, bail, ensure};
use bc_core::{RunId, RunStatus, ThreadId};
use bc_engine::{
    Attachment, Change, Checkpoint, Choice, ChoiceName, ColorMode, Draft, FileFormat, FileRevision,
    ImageKind, LineBreak, ModelCatalog, ModelPreference, PauseReason, Picks, Place, Queue,
    QueueChange, QueueReply, QueuedMessage, Setting, Source, StateStore, StoredPermission,
    StoredRun, StoredSubagent, StoredThought, StoredTool, SubagentHistory, SubagentId,
    SubagentMessage, ThreadInfo, ToolCall, ToolContent, ToolKind, ToolStatus, UnsavedFile,
    search::SearchHit,
    store::{HistoryPage, PROMPTS, Span, now, parse_status, status_name},
    usage::{ContextWindow, Cost, QuotaWindow, Quotas, RunUsage, Tokens},
};
use bc_i18n::store as t;
use futures::future::BoxFuture;
use rusqlite::{Connection, OptionalExtension, Transaction, params};
use std::{
    collections::BTreeSet,
    fs::File,
    path::{Path, PathBuf},
    sync::{Arc, mpsc},
};
use tokio::sync::oneshot;

/// Bump with every migration below.
const SCHEMA: i32 = 24;

const MIGRATIONS: [&str; SCHEMA as usize] = [
    r#"
CREATE TABLE threads (
    id TEXT PRIMARY KEY,
    profile TEXT NOT NULL,
    title TEXT NOT NULL,
    created_at INTEGER NOT NULL,
    updated_at INTEGER NOT NULL,
    archived_at INTEGER
) STRICT;
CREATE INDEX threads_recent ON threads (updated_at DESC) WHERE archived_at IS NULL;

CREATE TABLE runs (
    id TEXT PRIMARY KEY,
    thread_id TEXT NOT NULL REFERENCES threads (id),
    seq INTEGER NOT NULL,
    prompt TEXT NOT NULL,
    answer TEXT NOT NULL DEFAULT '',
    status TEXT NOT NULL CHECK (status IN
        ('running', 'cancelling', 'completed', 'cancelled', 'failed', 'interrupted')),
    started_at INTEGER NOT NULL,
    finished_at INTEGER,
    UNIQUE (thread_id, seq)
) STRICT;

CREATE TABLE permissions (
    run_id TEXT NOT NULL REFERENCES runs (id),
    id INTEGER NOT NULL,
    title TEXT NOT NULL,
    choice TEXT,
    allowed INTEGER,
    PRIMARY KEY (run_id, id)
) STRICT;
"#,
    r#"
ALTER TABLE threads ADD COLUMN project TEXT;
ALTER TABLE threads ADD COLUMN agent_session TEXT;
"#,
    r#"
ALTER TABLE threads ADD COLUMN mode TEXT;
"#,
    r#"
ALTER TABLE threads ADD COLUMN model TEXT;
"#,
    r#"
ALTER TABLE threads ADD COLUMN effort TEXT;
"#,
    r#"
CREATE TABLE default_model (
    singleton INTEGER PRIMARY KEY CHECK (singleton = 1),
    profile TEXT NOT NULL,
    model TEXT NOT NULL,
    label TEXT NOT NULL
);
"#,
    r#"
CREATE TABLE provider_settings (
    profile TEXT PRIMARY KEY,
    enabled INTEGER NOT NULL CHECK (enabled IN (0, 1))
) STRICT;
"#,
    r#"
CREATE TABLE choice_names (
    profile TEXT NOT NULL,
    setting TEXT NOT NULL CHECK (setting IN ('mode', 'model', 'effort')),
    id TEXT NOT NULL,
    name TEXT NOT NULL,
    PRIMARY KEY (profile, setting, id)
) STRICT;
"#,
    r#"
CREATE TABLE app_settings (
    key TEXT PRIMARY KEY,
    value TEXT NOT NULL
) STRICT;
"#,
    // `position` is a byte offset in the answer; `ord` orders items at one
    // offset. Permissions stored earlier have neither and follow the answer.
    r#"
ALTER TABLE permissions ADD COLUMN position INTEGER;
ALTER TABLE permissions ADD COLUMN ord INTEGER;

CREATE TABLE tool_calls (
    run_id TEXT NOT NULL REFERENCES runs (id),
    id TEXT NOT NULL,
    kind TEXT NOT NULL,
    status TEXT NOT NULL,
    title TEXT NOT NULL,
    position INTEGER NOT NULL,
    ord INTEGER NOT NULL,
    PRIMARY KEY (run_id, id)
) STRICT;

-- A diff when `path` is set, else text in `new_text`.
CREATE TABLE tool_content (
    run_id TEXT NOT NULL,
    tool_id TEXT NOT NULL,
    seq INTEGER NOT NULL,
    path TEXT,
    old_text TEXT,
    new_text TEXT NOT NULL,
    PRIMARY KEY (run_id, tool_id, seq),
    FOREIGN KEY (run_id, tool_id) REFERENCES tool_calls (run_id, id)
) STRICT;
"#,
    // The model list of each provider's last session, in the agent's order.
    r#"
CREATE TABLE model_catalog (
    profile TEXT NOT NULL,
    position INTEGER NOT NULL,
    id TEXT NOT NULL,
    name TEXT NOT NULL,
    description TEXT,
    group_name TEXT,
    PRIMARY KEY (profile, position)
) STRICT;
"#,
    r#"
ALTER TABLE threads ADD COLUMN context_used INTEGER;
ALTER TABLE threads ADD COLUMN context_size INTEGER;
ALTER TABLE threads ADD COLUMN session_micros INTEGER;
ALTER TABLE threads ADD COLUMN session_currency TEXT;
ALTER TABLE runs ADD COLUMN cost_micros INTEGER;
ALTER TABLE runs ADD COLUMN currency TEXT;
ALTER TABLE runs ADD COLUMN total_tokens INTEGER;
ALTER TABLE runs ADD COLUMN input_tokens INTEGER;
ALTER TABLE runs ADD COLUMN output_tokens INTEGER;
ALTER TABLE runs ADD COLUMN cache_read INTEGER;
ALTER TABLE runs ADD COLUMN cache_write INTEGER;
ALTER TABLE runs ADD COLUMN thought_tokens INTEGER;

CREATE TABLE quota_windows (
    profile TEXT NOT NULL,
    position INTEGER NOT NULL,
    basis_points INTEGER NOT NULL,
    window TEXT,
    resets_at TEXT,
    PRIMARY KEY (profile, position)
) STRICT;
"#,
    // `id` becomes the id of the run. `queue_paused` holds the reason.
    r#"
CREATE TABLE queued_messages (
    id TEXT PRIMARY KEY,
    thread_id TEXT NOT NULL REFERENCES threads (id),
    seq INTEGER NOT NULL,
    text TEXT NOT NULL,
    UNIQUE (thread_id, seq)
) STRICT;
ALTER TABLE threads ADD COLUMN queue_paused TEXT;
ALTER TABLE threads ADD COLUMN queue_revision INTEGER NOT NULL DEFAULT 0;
"#,
    r#"
ALTER TABLE default_model ADD COLUMN effort TEXT;
"#,
    // A queued message becomes the run with the same id and keeps these rows.
    // Either `path` of the user's file, or an image the application copied.
    r#"
CREATE TABLE attachments (
    message_id TEXT NOT NULL,
    seq INTEGER NOT NULL,
    name TEXT NOT NULL,
    size INTEGER NOT NULL,
    path TEXT,
    sha256 TEXT,
    kind TEXT CHECK (kind IN ('png', 'jpeg', 'gif', 'webp')),
    PRIMARY KEY (message_id, seq),
    CHECK ((path IS NULL) = (sha256 IS NOT NULL) AND (sha256 IS NULL) = (kind IS NULL))
) STRICT;
"#,
    // Reasoning the agent showed; the place is like that of `tool_calls`.
    r#"
CREATE TABLE thoughts (
    run_id TEXT NOT NULL REFERENCES runs (id),
    id INTEGER NOT NULL,
    text TEXT NOT NULL,
    position INTEGER NOT NULL,
    ord INTEGER NOT NULL,
    PRIMARY KEY (run_id, id)
) STRICT;
"#,
    // GIT-05: commits with the project before and after a turn.
    r#"
CREATE TABLE checkpoints (
    run_id TEXT PRIMARY KEY REFERENCES runs (id) ON DELETE CASCADE,
    state_before TEXT NOT NULL,
    state_after TEXT NOT NULL,
    files INTEGER NOT NULL,
    undone INTEGER NOT NULL DEFAULT 0
) STRICT;
"#,
    // CMP-08 and GIT-11b. A chat without turns has a draft but no row in
    // `threads`. Attachments of a draft are kept under the id of its thread.
    r#"
CREATE TABLE drafts (
    thread_id TEXT PRIMARY KEY,
    profile TEXT NOT NULL,
    project TEXT,
    text TEXT NOT NULL,
    updated_at INTEGER NOT NULL
) STRICT;

CREATE TABLE unsaved_files (
    root TEXT NOT NULL,
    path TEXT NOT NULL,
    text TEXT NOT NULL,
    bom INTEGER NOT NULL CHECK (bom IN (0, 1)),
    line_break TEXT NOT NULL CHECK (line_break IN ('lf', 'crlf', 'cr')),
    revision BLOB CHECK (revision IS NULL OR length(revision) = 32),
    updated_at INTEGER NOT NULL,
    PRIMARY KEY (root, path)
) STRICT;
"#,
    // Apart from `threads`: a chat can be named before its first turn is stored.
    r#"
CREATE TABLE thread_labels (
    thread_id TEXT PRIMARY KEY,
    name TEXT,
    pinned_at INTEGER
) STRICT;
"#,
    // Words of questions and answers without the text itself. The numbers of
    // `runs` are no keys of their own: a copy of the database may change them.
    r#"
CREATE TABLE indexed_runs (
    id INTEGER PRIMARY KEY,
    run_id TEXT NOT NULL UNIQUE
) STRICT;
CREATE VIRTUAL TABLE run_words USING fts5 (
    prompt, answer,
    content = '', contentless_delete = 1, tokenize = 'unicode61 remove_diacritics 0'
);
"#,
    // GIT-05b.
    "ALTER TABLE checkpoints ADD COLUMN late INTEGER NOT NULL DEFAULT 0;",
    // Agents have already worked in the folders of older chats.
    r#"
CREATE TABLE trusted_folders (path TEXT PRIMARY KEY) STRICT;
INSERT INTO trusted_folders (path)
    SELECT DISTINCT project FROM threads WHERE project IS NOT NULL;
"#,
    // AGT-10b: a question of the agent is stored like a permission.
    "ALTER TABLE permissions ADD COLUMN question INTEGER NOT NULL DEFAULT 0;",
    // AGT-17b. Apart from `threads` and `runs`, so that no list or search of
    // chats sees them. `chat` is the agent's session of the conversation and
    // `session` the one of the subagent in it; `parent` and `peer` are of the
    // same `chat`. With `apart`, the row is what a load said of the other one:
    // see `SubagentHistory::apart`. One can be named before the first turn
    // stores its chat. `position` and `ord` are as in
    // `tool_calls`, in the subagent's own answer, which is last because a row
    // is read up to the columns asked for.
    r#"
CREATE TABLE subagents (
    id INTEGER PRIMARY KEY,
    thread_id TEXT NOT NULL,
    chat TEXT NOT NULL,
    session TEXT NOT NULL,
    apart INTEGER NOT NULL DEFAULT 0 CHECK (apart IN (0, 1)),
    parent TEXT,
    run_id TEXT,
    tool_id TEXT,
    title TEXT,
    description TEXT,
    model TEXT,
    effort TEXT,
    state TEXT NOT NULL CHECK (state IN ('unconfirmed', 'running', 'waiting', 'idle',
        'completed', 'cancelled', 'failed', 'interrupted')),
    error TEXT,
    started_at INTEGER,
    ended_at INTEGER,
    updated_at INTEGER NOT NULL,
    answer TEXT NOT NULL DEFAULT '',
    UNIQUE (thread_id, chat, session, apart)
) STRICT;

-- `peer` is a subagent; without one, `main` says if it is the main agent.
CREATE TABLE subagent_messages (
    subagent INTEGER NOT NULL REFERENCES subagents (id),
    id TEXT NOT NULL,
    sent INTEGER NOT NULL CHECK (sent IN (0, 1)),
    main INTEGER NOT NULL CHECK (main IN (0, 1)),
    peer TEXT,
    text TEXT NOT NULL,
    position INTEGER NOT NULL,
    ord INTEGER NOT NULL,
    PRIMARY KEY (subagent, id)
) STRICT;

CREATE TABLE subagent_thoughts (
    subagent INTEGER NOT NULL REFERENCES subagents (id),
    id INTEGER NOT NULL,
    text TEXT NOT NULL,
    position INTEGER NOT NULL,
    ord INTEGER NOT NULL,
    PRIMARY KEY (subagent, id)
) STRICT;

CREATE TABLE subagent_tools (
    subagent INTEGER NOT NULL REFERENCES subagents (id),
    id TEXT NOT NULL,
    kind TEXT NOT NULL,
    status TEXT NOT NULL,
    title TEXT NOT NULL,
    position INTEGER NOT NULL,
    ord INTEGER NOT NULL,
    PRIMARY KEY (subagent, id)
) STRICT;
CREATE INDEX subagent_tools_open ON subagent_tools (subagent)
    WHERE status IN ('pending', 'running');

-- Like `tool_content`.
CREATE TABLE subagent_tool_content (
    subagent INTEGER NOT NULL,
    tool_id TEXT NOT NULL,
    seq INTEGER NOT NULL,
    path TEXT,
    old_text TEXT,
    new_text TEXT NOT NULL,
    PRIMARY KEY (subagent, tool_id, seq),
    FOREIGN KEY (subagent, tool_id) REFERENCES subagent_tools (subagent, id)
) STRICT;

-- The turn has the same request in `permissions`. Numbers begin again with
-- every session, so the turn is part of the key.
CREATE TABLE subagent_requests (
    subagent INTEGER NOT NULL REFERENCES subagents (id),
    run_id TEXT NOT NULL,
    id INTEGER NOT NULL,
    title TEXT NOT NULL,
    question INTEGER NOT NULL CHECK (question IN (0, 1)),
    choice TEXT,
    allowed INTEGER,
    position INTEGER NOT NULL,
    ord INTEGER NOT NULL,
    PRIMARY KEY (subagent, run_id, id)
) STRICT;
"#,
];

// Report failures even if shutdown dropped the future waiting for the reply.
type Job = Box<dyn FnOnce(&mut Connection) -> bool + Send>;

/// Exclusive instance guard held across recovery and opening SQLite.
pub struct StoreLock {
    dir: PathBuf,
    file: File,
}

pub struct SqliteStore {
    trial_dir: Option<PathBuf>,
    worker: Worker,
    /// Held for the life of the store: a second instance would mark our
    /// running turns as interrupted. Declared after the worker, so that it is
    /// released only once the database is closed.
    lock: File,
}

/// The thread that owns the connection. Dropping it finishes the accepted
/// jobs and closes the database: SQLite empties its log while closing, and
/// whoever opens the database in that moment is refused as "locked".
struct Worker {
    jobs: Option<mpsc::Sender<Job>>,
    thread: Option<std::thread::JoinHandle<Result<Connection>>>,
}

impl Worker {
    /// `None` when the thread panicked.
    fn finish(&mut self) -> Option<Result<Connection>> {
        drop(self.jobs.take());
        self.thread.take()?.join().ok()
    }
}

impl Drop for Worker {
    fn drop(&mut self) {
        self.finish();
    }
}

#[derive(Debug)]
pub struct AlreadyRunning(pub PathBuf);

impl std::fmt::Display for AlreadyRunning {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(&t::already_running(self.0.display()))
    }
}

impl std::error::Error for AlreadyRunning {}

fn id_text(id: u128) -> String {
    format!("{id:032x}")
}

/// Column of `threads` and value of `choice_names.setting`.
fn setting_name(setting: Setting) -> &'static str {
    match setting {
        Setting::Mode => "mode",
        Setting::Model => "model",
        Setting::Effort => "effort",
    }
}

fn checkpoint(connection: &Connection, run: &str) -> Result<Option<Checkpoint>> {
    let id = RunId(parse_id(run)?);
    Ok(connection
        .prepare_cached(
            "SELECT state_before, state_after, files, undone, late FROM checkpoints
             WHERE run_id = ?1",
        )?
        .query_row([run], |row| {
            Ok(Checkpoint {
                run: id,
                before: row.get(0)?,
                after: row.get(1)?,
                files: row.get::<_, i64>(2)? as usize,
                undone: row.get(3)?,
                late: row.get(4)?,
            })
        })
        .optional()?)
}

fn parse_id(text: &str) -> rusqlite::Result<u128> {
    u128::from_str_radix(text, 16).map_err(|e| {
        rusqlite::Error::FromSqlConversionFailure(0, rusqlite::types::Type::Text, Box::new(e))
    })
}

impl SqliteStore {
    /// Opens `<dir>/state.db`, creating or migrating it. Runs that were open
    /// when the previous instance stopped become `interrupted`: they are shown
    /// as such and never sent again. Queued messages wait for the user.
    pub fn open(dir: &Path) -> Result<Self> {
        Self::open_locked(Self::lock(dir)?, false)
    }

    pub fn lock(dir: &Path) -> Result<StoreLock> {
        std::fs::create_dir_all(dir).with_context(|| t::folder_not_created(dir.display()))?;
        let lock = File::create(dir.join("state.lock"))?;
        match lock.try_lock() {
            Ok(()) => {}
            Err(std::fs::TryLockError::WouldBlock) => {
                return Err(AlreadyRunning(dir.to_owned()).into());
            }
            Err(std::fs::TryLockError::Error(e)) => return Err(e.into()),
        }
        Ok(StoreLock {
            dir: dir.to_owned(),
            file: lock,
        })
    }

    /// During an update all migrations run on a disposable copy. The original
    /// stays closed until the first frame; even a crash halfway through a
    /// migration leaves the previous program a compatible database.
    pub fn open_locked(lock: StoreLock, trial: bool) -> Result<Self> {
        let StoreLock { dir, file: lock } = lock;
        let db = dir.join("state.db");
        let mut connection = if trial {
            let copy = dir.join("update-trial.db");
            for suffix in ["", "-wal", "-shm", "-journal"] {
                let path = dir.join(format!("update-trial.db{suffix}"));
                if path.try_exists()? {
                    std::fs::remove_file(path)?;
                }
            }
            std::fs::copy(&db, &copy)?;
            Connection::open(copy)?
        } else {
            Connection::open(db)?
        };
        prepare(&mut connection, &dir)?;
        if trial {
            connection.pragma_update(None, "query_only", true)?;
        }
        let (jobs, queue) = mpsc::channel::<Job>();
        let thread = std::thread::Builder::new()
            .name("bc-store".into())
            .spawn(move || {
                let mut succeeded = true;
                // The turn after which the index of older chats goes on.
                let mut unindexed = Some(0);
                loop {
                    let job = match (queue.try_recv(), unindexed) {
                        (Ok(job), _) => job,
                        // Not in a database still on trial.
                        (Err(mpsc::TryRecvError::Empty), Some(after))
                            if !read_only(&connection) =>
                        {
                            // Searching finds less then; nothing else depends on it.
                            unindexed = search::add_more(&mut connection, after)
                                .inspect_err(|_| tracing::warn!(event = "store.index_failed"))
                                .unwrap_or_default();
                            continue;
                        }
                        _ => match queue.recv() {
                            Ok(job) => job,
                            Err(_) => break,
                        },
                    };
                    succeeded &= job(&mut connection);
                }
                ensure!(succeeded, t::operations_failed());
                Ok(connection)
            })?;
        Ok(Self {
            worker: Worker {
                jobs: Some(jobs),
                thread: Some(thread),
            },
            lock,
            trial_dir: trial.then_some(dir),
        })
    }

    /// SHA-256 of every copy of an image or a long text some message refers to.
    pub fn copies_in_use(&self) -> Result<std::collections::HashSet<String>> {
        futures::executor::block_on(self.call(|connection| {
            let mut used = std::collections::HashSet::new();
            let mut rows = connection.prepare("SELECT sha256, path FROM attachments")?;
            let mut rows = rows.query([])?;
            while let Some(row) = rows.next()? {
                used.extend(row.get::<_, Option<String>>(0)?);
                // A text is a file named like an image.
                let path = row.get::<_, Option<String>>(1)?.unwrap_or_default();
                let stem = std::path::Path::new(&path).file_stem();
                let stem = stem.and_then(|stem| stem.to_str()).unwrap_or_default();
                if stem.len() == 64 {
                    used.insert(stem.to_owned());
                }
            }
            Ok(used)
        }))
    }

    /// Run once from the first-frame callback, before enabling user input.
    pub fn confirm_update(&self) -> Result<()> {
        let dir = self.trial_dir.clone().context(t::no_trial_database())?;
        futures::executor::block_on(self.call(move |connection| {
            let db = dir.join("state.db");
            let trial = dir.join("update-trial.db");
            ensure!(
                connection.query_row("PRAGMA query_only", [], |row| row.get::<_, bool>(0))?,
                t::trial_over()
            );
            connection.pragma_update(None, "query_only", false)?;
            let busy: i32 =
                connection.query_row("PRAGMA wal_checkpoint(TRUNCATE)", [], |r| r.get(0))?;
            ensure!(busy == 0, t::wal_not_emptied());
            let previous = std::mem::replace(connection, Connection::open_in_memory()?);
            previous.close().map_err(|(_, e)| e)?;
            File::options().write(true).open(&trial)?.sync_all()?;
            std::fs::rename(trial, &db)?;
            *connection = Connection::open(db)?;
            configure(connection)?;
            Ok(())
        }))
    }

    /// Require exclusive ownership after session shutdown. Drain the queue,
    /// checkpoint and close SQLite, retaining the instance lock for the caller.
    pub fn close_for_update(self: Arc<Self>) -> Result<File> {
        let Self {
            mut worker, lock, ..
        } = Arc::try_unwrap(self).map_err(|_| anyhow!(t::database_in_use()))?;
        let connection = worker
            .finish()
            .ok_or_else(|| anyhow!(t::writer_interrupted()))??;
        let busy: i32 =
            connection.query_row("PRAGMA wal_checkpoint(TRUNCATE)", [], |r| r.get(0))?;
        ensure!(busy == 0, t::wal_not_emptied());
        connection.close().map_err(|(_, error)| error)?;
        Ok(lock)
    }

    fn call<T: Send + 'static>(
        &self,
        work: impl FnOnce(&mut Connection) -> Result<T> + Send + 'static,
    ) -> BoxFuture<'static, Result<T>> {
        let (reply, result) = oneshot::channel();
        let job: Job = Box::new(move |connection| {
            let result = work(connection);
            let succeeded = result.is_ok();
            if let Err(error) = &result {
                // SQLite's own number; its message can quote stored text.
                let code = error.chain().find_map(|cause| {
                    let cause = cause.downcast_ref::<rusqlite::Error>()?;
                    Some(cause.sqlite_error()?.extended_code)
                });
                tracing::warn!(
                    event = "store.failed",
                    kind = bc_engine::error::class(error),
                    code
                );
            }
            let _ = reply.send(result);
            succeeded
        });
        let sent = self
            .worker
            .jobs
            .as_ref()
            .is_some_and(|jobs| jobs.send(job).is_ok());
        Box::pin(async move {
            ensure!(sent, t::writer_closed());
            result.await.map_err(|_| anyhow!(t::write_interrupted()))?
        })
    }
}

fn read_only(connection: &Connection) -> bool {
    connection
        .query_row("PRAGMA query_only", [], |row| row.get(0))
        .unwrap_or(true)
}

fn configure(connection: &Connection) -> Result<()> {
    connection.busy_timeout(std::time::Duration::from_secs(5))?;
    let mode: String = connection.query_row("PRAGMA journal_mode = WAL", [], |r| r.get(0))?;
    ensure!(mode.eq_ignore_ascii_case("wal"), t::wal_refused(&mode));
    connection.execute_batch("PRAGMA foreign_keys = ON; PRAGMA synchronous = NORMAL;")?;
    Ok(())
}

fn prepare(connection: &mut Connection, dir: &Path) -> Result<()> {
    configure(connection)?;
    let version: i32 = connection.query_row("PRAGMA user_version", [], |r| r.get(0))?;
    if version > SCHEMA {
        bail!(t::newer_schema(version, SCHEMA));
    }
    if version > 0 && version < SCHEMA {
        // A consistent copy to return to if the migration or the new version fails.
        let backup = dir.join(format!("state-v{version}-{}.db", now()));
        connection
            .execute("VACUUM INTO ?1", [backup.to_string_lossy()])
            .with_context(|| t::backup_failed(version, SCHEMA))?;
    }
    let tx = connection.transaction()?;
    for (index, sql) in MIGRATIONS.iter().enumerate().skip(version as usize) {
        tx.execute_batch(sql)?;
        tx.pragma_update(None, "user_version", index as i32 + 1)?;
    }
    tx.execute(
        "UPDATE runs SET status = 'interrupted', finished_at = ?1
         WHERE status IN ('running', 'cancelling')",
        [now()],
    )?;
    tx.execute(
        "UPDATE threads SET queue_paused = ?1, queue_revision = queue_revision + 1
         WHERE queue_paused IS NULL AND id IN (SELECT thread_id FROM queued_messages)",
        [PauseReason::Restarted.name()],
    )?;
    subagents::interrupt(&tx, None)?;
    tx.commit()?;
    Ok(())
}

// Indexing is best effort, both at turn end and after late additions.
fn index_answer(tx: &Transaction, run: &str) {
    if search::add(tx, run).is_err() {
        tracing::warn!(event = "store.index_failed");
    }
}

fn apply(tx: &Transaction, change: Change) -> Result<()> {
    match change {
        Change::StartRun {
            thread,
            run,
            prompt,
            attachments,
        } => {
            let run = id_text(run.0);
            let exists = tx
                .query_row("SELECT 1 FROM runs WHERE id = ?1", [&run], |_| Ok(()))
                .optional()?
                .is_some();
            if exists {
                return Ok(());
            }
            let id = id_text(thread.id.0);
            let project = thread
                .project
                .as_ref()
                .map(|p| p.to_string_lossy().into_owned());
            tx.execute(
                "INSERT INTO threads (id, profile, title, created_at, updated_at, project)
                 VALUES (?1, ?2, ?3, ?4, ?4, ?5)
                 ON CONFLICT (id) DO UPDATE SET updated_at = ?4, archived_at = NULL",
                params![id, thread.profile, thread.title, thread.updated_at, project],
            )?;
            tx.execute(
                "UPDATE threads SET queue_paused = NULL, queue_revision = queue_revision + 1
                 WHERE id = ?1 AND queue_paused IS NOT NULL
                   AND NOT EXISTS (SELECT 1 FROM queued_messages WHERE thread_id = ?1)",
                [&id],
            )?;
            insert_run(tx, &run, &id, &prompt, thread.updated_at)?;
            forget_draft(tx, &id, Some(&prompt))?;
            attach(tx, &run, attachments)?;
        }
        Change::WithdrawRun(run) => {
            let run = id_text(run.0);
            let thread: Option<String> = tx
                .query_row("SELECT thread_id FROM runs WHERE id = ?1", [&run], |row| {
                    row.get(0)
                })
                .optional()?;
            let Some(thread) = thread else {
                return Ok(());
            };
            tx.execute("DELETE FROM attachments WHERE message_id = ?1", [&run])?;
            search::remove(tx, &run)?;
            tx.execute("DELETE FROM runs WHERE id = ?1", [&run])?;
            tx.execute(
                "DELETE FROM threads WHERE id = ?1
                   AND NOT EXISTS (SELECT 1 FROM runs WHERE thread_id = ?1)
                   AND NOT EXISTS (SELECT 1 FROM queued_messages WHERE thread_id = ?1)",
                [&thread],
            )?;
        }
        Change::Usage { run, usage } => {
            let id = id_text(run.0);
            let tokens = usage.tokens;
            let (amount, unit) = usage.cost.map(|c| (c.micros, c.currency)).unzip();
            let changed = tx.execute(
                "UPDATE runs SET cost_micros=?2, currency=?3, total_tokens=?4, input_tokens=?5,
                 output_tokens=?6, cache_read=?7, cache_write=?8, thought_tokens=?9 WHERE id=?1",
                params![
                    id,
                    amount,
                    unit,
                    tokens.map(|t| t.total),
                    tokens.map(|t| t.input),
                    tokens.map(|t| t.output),
                    tokens.and_then(|t| t.cache_read),
                    tokens.and_then(|t| t.cache_write),
                    tokens.and_then(|t| t.thought)
                ],
            )?;
            ensure!(changed == 1, t::unknown_turn());
        }
        Change::SessionUsage {
            thread,
            context,
            session_cost,
        } => {
            let (amount, unit) = session_cost.map(|c| (c.micros, c.currency)).unzip();
            tx.execute(
                "UPDATE threads SET context_used=COALESCE(?2, context_used),
                 context_size=COALESCE(?3, context_size), session_micros=?4, session_currency=?5
                 WHERE id=?1",
                params![
                    id_text(thread.0),
                    context.map(|c| c.used),
                    context.map(|c| c.size),
                    amount,
                    unit
                ],
            )?;
        }
        Change::Quota { profile, windows } => {
            tx.execute("DELETE FROM quota_windows WHERE profile=?1", [&profile])?;
            let mut insert =
                tx.prepare_cached("INSERT INTO quota_windows VALUES (?1, ?2, ?3, ?4, ?5)")?;
            for (position, window) in windows.into_iter().enumerate() {
                insert.execute(params![
                    profile,
                    position as i64,
                    window.basis_points,
                    window.window,
                    window.resets_at
                ])?;
            }
        }
        Change::AppendText { run, text } => {
            let run = id_text(run.0);
            let finished: bool = tx
                .query_row(
                    "UPDATE runs SET answer = answer || ?2 WHERE id = ?1
                 RETURNING status NOT IN ('running', 'cancelling')",
                    params![run, text],
                    |row| row.get(0),
                )
                .optional()?
                .context(t::unknown_turn())?;
            if finished {
                index_answer(tx, &run);
            }
        }
        Change::Thought { run, id, text } => {
            tx.execute(
                &format!(
                    "INSERT INTO thoughts (run_id, id, text, position, ord)
                     VALUES (?1, ?2, ?3, {HERE})
                     ON CONFLICT (run_id, id) DO UPDATE SET text = text || ?3"
                ),
                params![id_text(run.0), id, text],
            )?;
        }
        Change::PermissionAsked { run, id, title } => ask(tx, run, id, title, false)?,
        Change::QuestionAsked { run, id, message } => ask(tx, run, id, message, true)?,
        Change::Tool { run, call } => store_tool(tx, &id_text(run.0), call)?,
        Change::PermissionAnswered { run, id, choice } => {
            let (label, allowed) = choice.unzip();
            tx.execute(
                "UPDATE permissions SET choice = ?3, allowed = ?4 WHERE run_id = ?1 AND id = ?2",
                params![id_text(run.0), id as i64, label, allowed],
            )?;
        }
        Change::Checkpoint(checkpoint) => {
            tx.execute(
                "INSERT OR REPLACE INTO checkpoints
                 (run_id, state_before, state_after, files, undone, late)
                 VALUES (?1, ?2, ?3, ?4, ?5, ?6)",
                params![
                    id_text(checkpoint.run.0),
                    checkpoint.before,
                    checkpoint.after,
                    checkpoint.files as i64,
                    checkpoint.undone,
                    checkpoint.late
                ],
            )?;
        }
        Change::Undone { run, undone } => {
            tx.execute(
                "UPDATE checkpoints SET undone = ?2 WHERE run_id = ?1",
                params![id_text(run.0), undone],
            )?;
        }
        Change::FinishRun { run, status, at } => {
            ensure!(
                !matches!(status, RunStatus::Running | RunStatus::Cancelling),
                t::final_state_required()
            );
            // A terminal result is final; a late duplicate changes nothing.
            let run = id_text(run.0);
            tx.execute(
                "UPDATE runs SET status = ?2, finished_at = ?3
                 WHERE id = ?1 AND status IN ('running', 'cancelling')",
                params![run, status_name(status), at],
            )?;
            index_answer(tx, &run);
        }
        Change::Subagent {
            thread,
            subagent,
            at,
        } => subagents::store(tx, thread, *subagent, at)?,
        Change::SubagentEntries {
            thread,
            subagent,
            entries,
            at,
        } => subagents::add(tx, thread, &subagent, entries, at)?,
        Change::SubagentReplay {
            thread,
            subagent,
            entries,
            at,
        } => subagents::replay(tx, thread, &subagent, entries, at)?,
        Change::InterruptSubagents(thread) => subagents::interrupt(tx, Some(thread))?,
        Change::BindSession { thread, session } => {
            tx.execute(
                "UPDATE threads SET agent_session = ?2, context_used=NULL, context_size=NULL,
                 session_micros=NULL, session_currency=NULL WHERE id = ?1 AND agent_session IS NOT ?2",
                params![id_text(thread.0), session],
            )?;
        }
        Change::Remember {
            thread,
            setting,
            value,
        } => {
            let column = setting_name(setting);
            tx.execute(
                &format!("UPDATE threads SET {column} = ?2 WHERE id = ?1"),
                params![id_text(thread.0), value],
            )?;
        }
        Change::Draft(draft) => store_draft(tx, draft)?,
        Change::UnsavedFile(file) => store_unsaved(tx, file)?,
        Change::ForgetUnsaved { root, path } => {
            tx.execute(
                "DELETE FROM unsaved_files WHERE root = ?1 AND path = ?2",
                params![root.to_string_lossy(), path],
            )?;
        }
        Change::TrustFolder(folder) => {
            tx.execute(
                "INSERT OR IGNORE INTO trusted_folders (path) VALUES (?1)",
                [folder.to_string_lossy()],
            )?;
        }
        Change::DefaultModel(model) => {
            tx.execute(
                "INSERT OR REPLACE INTO default_model (singleton, profile, model, label, effort)
                 VALUES (1, ?1, ?2, ?3, ?4)",
                params![model.profile, model.id, model.label, model.effort],
            )?;
        }
        Change::ColorMode(mode) => {
            tx.execute(
                "INSERT OR REPLACE INTO app_settings (key, value) VALUES ('color_mode', ?1)",
                [mode.name()],
            )?;
        }
        Change::FilesWidth(width) => {
            tx.execute(
                "INSERT OR REPLACE INTO app_settings (key, value) VALUES ('files_width', ?1)",
                [width.to_string()],
            )?;
        }
        // The ids are our own and hold no comma.
        Change::DisabledLanguages(off) => {
            let off: Vec<String> = off.into_iter().collect();
            tx.execute(
                "INSERT OR REPLACE INTO app_settings (key, value) VALUES ('languages_off', ?1)",
                [off.join(",")],
            )?;
        }
        Change::ChoiceName(choice) => {
            tx.execute(
                "INSERT OR REPLACE INTO choice_names (profile, setting, id, name)
                 VALUES (?1, ?2, ?3, ?4)",
                params![
                    choice.profile,
                    setting_name(choice.setting),
                    choice.id,
                    choice.name
                ],
            )?;
        }
        Change::ModelCatalog(catalog) => store_catalog(tx, catalog)?,
        Change::EnableProvider { profile, enabled } => {
            tx.execute(
                "INSERT INTO provider_settings (profile, enabled) VALUES (?1, ?2)
                 ON CONFLICT (profile) DO UPDATE SET enabled = ?2",
                params![profile, enabled],
            )?;
        }
        Change::ArchiveThread(thread) => {
            tx.execute(
                "UPDATE threads SET archived_at = ?2 WHERE id = ?1",
                params![id_text(thread.0), now()],
            )?;
            pause_queue(tx, &id_text(thread.0), PauseReason::Archived)?;
        }
        Change::PauseQueue(thread, reason) => pause_queue(tx, &id_text(thread.0), reason)?,
        Change::NameThread(thread, name) => {
            tx.execute(
                "INSERT INTO thread_labels (thread_id, name) VALUES (?1, ?2)
                 ON CONFLICT (thread_id) DO UPDATE SET name = ?2",
                params![id_text(thread.0), name],
            )?;
        }
        Change::PinThread(thread, at) => {
            tx.execute(
                "INSERT INTO thread_labels (thread_id, pinned_at) VALUES (?1, ?2)
                 ON CONFLICT (thread_id) DO UPDATE SET pinned_at = ?2",
                params![id_text(thread.0), at],
            )?;
        }
    }
    Ok(())
}

fn insert_run(tx: &Transaction, run: &str, thread: &str, prompt: &str, at: i64) -> Result<()> {
    tx.execute(
        "INSERT INTO runs (id, thread_id, seq, prompt, status, started_at)
         VALUES (?1, ?2, (SELECT COALESCE(MAX(seq), 0) + 1 FROM runs WHERE thread_id = ?2),
                 ?3, 'running', ?4)",
        params![run, thread, prompt, at],
    )?;
    Ok(())
}

/// With `sent`, only the draft with this text: the user may have begun the
/// next message already.
fn forget_draft(tx: &Transaction, thread: &str, sent: Option<&str>) -> Result<()> {
    let known: Option<String> = tx
        .query_row(
            "SELECT text FROM drafts WHERE thread_id = ?1",
            [thread],
            |row| row.get(0),
        )
        .optional()?;
    if known.is_some_and(|text| sent.is_none_or(|sent| text.trim() == sent.trim())) {
        tx.execute("DELETE FROM drafts WHERE thread_id = ?1", [thread])?;
        tx.execute("DELETE FROM attachments WHERE message_id = ?1", [thread])?;
    }
    Ok(())
}

fn store_draft(tx: &Transaction, draft: Draft) -> Result<()> {
    let thread = id_text(draft.thread.0);
    if draft.empty() {
        return forget_draft(tx, &thread, None);
    }
    tx.execute(
        "INSERT INTO drafts (thread_id, profile, project, text, updated_at)
         VALUES (?1, ?2, ?3, ?4, ?5)
         ON CONFLICT (thread_id) DO UPDATE SET
             profile = ?2, project = ?3, text = ?4, updated_at = ?5",
        params![
            thread,
            draft.profile,
            draft.project.map(|p| p.to_string_lossy().into_owned()),
            draft.text,
            draft.updated_at
        ],
    )?;
    attach(tx, &thread, draft.attachments)
}

fn line_break_name(line_break: LineBreak) -> &'static str {
    match line_break {
        LineBreak::Lf => "lf",
        LineBreak::CrLf => "crlf",
        LineBreak::Cr => "cr",
    }
}

fn store_unsaved(tx: &Transaction, file: UnsavedFile) -> Result<()> {
    tx.execute(
        "INSERT OR REPLACE INTO unsaved_files
             (root, path, text, bom, line_break, revision, updated_at)
         VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7)",
        params![
            file.root.to_string_lossy(),
            file.path,
            file.text,
            file.format.bom,
            line_break_name(file.format.line_break),
            file.revision.map(|revision| revision.0),
            file.updated_at
        ],
    )?;
    Ok(())
}

/// Replaces the attachments of a queued message, a run or a draft.
fn attach(tx: &Transaction, message: &str, attachments: Vec<Attachment>) -> Result<()> {
    tx.execute("DELETE FROM attachments WHERE message_id = ?1", [message])?;
    let mut insert = tx.prepare_cached(
        "INSERT INTO attachments (message_id, seq, name, size, path, sha256, kind)
         VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7)",
    )?;
    for (seq, attachment) in attachments.into_iter().enumerate() {
        let (path, image) = match attachment.source {
            Source::File(path) => (Some(path.to_string_lossy().into_owned()), None),
            Source::Image { sha256, kind } => (None, Some((sha256, kind.name()))),
        };
        let (sha256, kind) = image.unzip();
        insert.execute(params![
            message,
            seq as i64,
            attachment.name,
            attachment.size as i64,
            path,
            sha256,
            kind
        ])?;
    }
    Ok(())
}

fn attached(connection: &Connection, message: &str) -> Result<Vec<Attachment>> {
    let rows = connection
        .prepare_cached(
            "SELECT name, size, path, sha256, kind FROM attachments
             WHERE message_id = ?1 ORDER BY seq",
        )?
        .query_map([message], |row| {
            let source = match row.get::<_, Option<String>>(2)? {
                Some(path) => Source::File(path.into()),
                None => Source::Image {
                    sha256: row.get(3)?,
                    // The schema allows only known kinds.
                    kind: ImageKind::parse(&row.get::<_, String>(4)?).unwrap_or(ImageKind::Png),
                },
            };
            Ok(Attachment {
                name: row.get(0)?,
                size: row.get::<_, i64>(1)? as u64,
                source,
            })
        })?
        .collect::<rusqlite::Result<_>>()?;
    Ok(rows)
}

/// Keeps an earlier reason.
fn pause_queue(tx: &Transaction, thread: &str, reason: PauseReason) -> Result<()> {
    tx.execute(
        "UPDATE threads SET queue_paused = ?2, queue_revision = queue_revision + 1
         WHERE id = ?1 AND queue_paused IS NULL",
        params![thread, reason.name()],
    )?;
    Ok(())
}

fn bump_queue(tx: &Transaction, thread: &str) -> Result<()> {
    tx.execute(
        "UPDATE threads SET queue_revision = queue_revision + 1 WHERE id = ?1",
        [thread],
    )?;
    Ok(())
}

fn read_queue(connection: &Connection, thread: &str) -> Result<Queue> {
    let Some((paused, revision)) = connection
        .query_row(
            "SELECT queue_paused, queue_revision FROM threads WHERE id = ?1",
            [thread],
            |row| Ok((row.get::<_, Option<String>>(0)?, row.get(1)?)),
        )
        .optional()?
    else {
        return Ok(Queue::default());
    };
    let mut messages = connection
        .prepare_cached("SELECT id, text FROM queued_messages WHERE thread_id = ?1 ORDER BY seq")?
        .query_map([thread], |row| {
            Ok(QueuedMessage {
                id: RunId(parse_id(&row.get::<_, String>(0)?)?),
                text: row.get(1)?,
                attachments: Vec::new(),
            })
        })?
        .collect::<rusqlite::Result<Vec<_>>>()?;
    for message in &mut messages {
        message.attachments = attached(connection, &id_text(message.id.0))?;
    }
    Ok(Queue {
        revision,
        paused: paused.as_deref().map(PauseReason::parse),
        messages,
    })
}

fn change_queue(tx: &Transaction, thread: &str, change: QueueChange) -> Result<bool> {
    let changed = match change {
        QueueChange::Add(message) => {
            let id = id_text(message.id.0);
            let added = tx.execute(
                "INSERT INTO queued_messages (id, thread_id, seq, text)
             SELECT ?1, id, (SELECT COALESCE(MAX(seq), 0) + 1 FROM queued_messages
                             WHERE thread_id = ?2), ?3
             FROM threads WHERE id = ?2 AND archived_at IS NULL",
                params![id, thread, message.text],
            )?;
            if added == 1 {
                attach(tx, &id, message.attachments)?;
                forget_draft(tx, thread, Some(&message.text))?;
            }
            added
        }
        QueueChange::Edit(message) => {
            let id = id_text(message.id.0);
            let edited = tx.execute(
                "UPDATE queued_messages SET text = ?3 WHERE id = ?1 AND thread_id = ?2",
                params![id, thread, message.text],
            )?;
            if edited == 1 {
                attach(tx, &id, message.attachments)?;
            }
            edited
        }
        QueueChange::Remove(id) => {
            let id = id_text(id.0);
            let removed = tx.execute(
                "DELETE FROM queued_messages WHERE id = ?1 AND thread_id = ?2",
                [&id, thread],
            )?;
            if removed == 1 {
                attach(tx, &id, Vec::new())?;
            }
            removed
        }
        QueueChange::Pause(reason) => {
            pause_queue(tx, thread, reason)?;
            return Ok(true);
        }
        QueueChange::Resume => {
            tx.execute(
                "UPDATE threads SET queue_paused = NULL WHERE id = ?1",
                [thread],
            )?;
            1
        }
    };
    if changed == 1 {
        bump_queue(tx, thread)?;
    }
    Ok(changed == 1)
}

/// Moves the first message from the queue to a running turn. Its attachments
/// stay under the same id.
fn start_queued(
    tx: &Transaction,
    thread: &str,
    expected: &QueuedMessage,
) -> Result<Option<QueuedMessage>> {
    let queue = read_queue(tx, thread)?;
    if !queue.live() {
        return Ok(None);
    }
    let (archived, disabled): (bool, bool) = tx.query_row(
        "SELECT archived_at IS NOT NULL, EXISTS (SELECT 1 FROM provider_settings
             WHERE profile = threads.profile AND enabled = 0)
         FROM threads WHERE id = ?1",
        [thread],
        |row| Ok((row.get(0)?, row.get(1)?)),
    )?;
    if archived || disabled {
        let reason = if archived {
            PauseReason::Archived
        } else {
            PauseReason::ProviderDisabled
        };
        pause_queue(tx, thread, reason)?;
        return Ok(None);
    }
    let Some(message) = queue.messages.into_iter().next().filter(|m| m == expected) else {
        return Ok(None);
    };
    let (id, at) = (id_text(message.id.0), now());
    tx.execute("DELETE FROM queued_messages WHERE id = ?1", [&id])?;
    insert_run(tx, &id, thread, &message.text, at)?;
    tx.execute(
        "UPDATE threads SET updated_at = ?2, queue_revision = queue_revision + 1 WHERE id = ?1",
        params![thread, at],
    )?;
    Ok(Some(message))
}

/// Replaces one provider's catalog; others are not touched.
fn store_catalog(tx: &Transaction, catalog: ModelCatalog) -> Result<()> {
    tx.execute(
        "DELETE FROM model_catalog WHERE profile = ?1",
        [&catalog.profile],
    )?;
    let mut insert = tx.prepare_cached(
        "INSERT INTO model_catalog (profile, position, id, name, description, group_name)
         VALUES (?1, ?2, ?3, ?4, ?5, ?6)",
    )?;
    for (position, model) in catalog.models.into_iter().enumerate() {
        insert.execute(params![
            catalog.profile,
            position as i64,
            model.id,
            model.name,
            model.description,
            model.group
        ])?;
    }
    Ok(())
}

/// Position and order of an item that happens now in run `?1`.
const HERE: &str = "(SELECT length(CAST(answer AS BLOB)) FROM runs WHERE id = ?1),
    (SELECT COUNT(*) FROM tool_calls WHERE run_id = ?1)
        + (SELECT COUNT(*) FROM permissions WHERE run_id = ?1)
        + (SELECT COUNT(*) FROM thoughts WHERE run_id = ?1)";

fn ask(tx: &Transaction, run: RunId, id: u64, title: String, question: bool) -> Result<()> {
    tx.execute(
        &format!(
            "INSERT OR IGNORE INTO permissions (run_id, id, title, question, position, ord)
             VALUES (?1, ?2, ?3, ?4, {HERE})"
        ),
        params![id_text(run.0), id as i64, title, question],
    )?;
    Ok(())
}

/// An update keeps the place the call got when it first appeared.
fn store_tool(tx: &Transaction, run: &str, call: ToolCall) -> Result<()> {
    tx.execute(
        &format!(
            "INSERT INTO tool_calls (run_id, id, kind, status, title, position, ord)
             VALUES (?1, ?2, ?3, ?4, ?5, {HERE})
             ON CONFLICT (run_id, id) DO UPDATE SET kind = ?3, status = ?4, title = ?5"
        ),
        params![
            run,
            call.id,
            call.kind.name(),
            call.status.name(),
            call.title
        ],
    )?;
    tx.execute(
        "DELETE FROM tool_content WHERE run_id = ?1 AND tool_id = ?2",
        params![run, call.id],
    )?;
    let mut insert = tx.prepare_cached(
        "INSERT INTO tool_content (run_id, tool_id, seq, path, old_text, new_text)
         VALUES (?1, ?2, ?3, ?4, ?5, ?6)",
    )?;
    for (seq, content) in call.content.into_iter().enumerate() {
        let (path, old, new) = match content {
            ToolContent::Text(text) => (None, None, text),
            ToolContent::Diff { path, old, new } => (Some(path), old, new),
        };
        insert.execute(params![run, call.id, seq as i64, path, old, new])?;
    }
    Ok(())
}

/// A missing position (a row from before schema 10) sorts after the answer.
fn place(position: Option<i64>, order: Option<i64>, row: i64) -> Place {
    Place {
        at: position.map_or(usize::MAX, |at| at as usize),
        order: order.unwrap_or(row) as u32,
    }
}

fn thoughts(connection: &Connection, run: &str) -> Result<Vec<StoredThought>> {
    Ok(connection
        .prepare_cached(
            "SELECT id, text, position, ord FROM thoughts WHERE run_id = ?1 ORDER BY id",
        )?
        .query_map([run], |row| {
            Ok(StoredThought {
                id: row.get(0)?,
                text: row.get(1)?,
                place: place(row.get(2)?, row.get(3)?, 0),
            })
        })?
        .collect::<rusqlite::Result<_>>()?)
}

fn tools(connection: &Connection, run: &str) -> Result<Vec<StoredTool>> {
    let mut calls = connection.prepare_cached(
        "SELECT id, kind, status, title, position, ord FROM tool_calls
         WHERE run_id = ?1 ORDER BY ord",
    )?;
    let mut contents = connection.prepare_cached(
        "SELECT path, old_text, new_text FROM tool_content
         WHERE run_id = ?1 AND tool_id = ?2 ORDER BY seq",
    )?;
    let mut tools = calls
        .query_map([run], |row| {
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
    for tool in &mut tools {
        tool.call.content = contents
            .query_map(params![run, tool.call.id], |row| {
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

impl StateStore for SqliteStore {
    fn default_model(&self) -> BoxFuture<'static, Result<Option<ModelPreference>>> {
        self.call(|connection| {
            Ok(connection
                .query_row(
                    "SELECT profile, model, label, effort FROM default_model WHERE singleton = 1",
                    [],
                    |row| {
                        Ok(ModelPreference {
                            profile: row.get(0)?,
                            id: row.get(1)?,
                            label: row.get(2)?,
                            effort: row.get(3)?,
                        })
                    },
                )
                .optional()?)
        })
    }

    fn commit(&self, changes: Vec<Change>) -> BoxFuture<'static, Result<()>> {
        self.call(move |connection| {
            let tx = connection.transaction()?;
            for change in changes {
                apply(&tx, change)?;
            }
            tx.commit()?;
            Ok(())
        })
    }

    fn threads(&self) -> BoxFuture<'static, Result<Vec<ThreadInfo>>> {
        self.call(|connection| {
            let mut query = connection.prepare_cached(
                "SELECT id, profile, title, updated_at, project, agent_session, mode, model, effort,
                 context_used, context_size, name, pinned_at FROM threads
                 LEFT JOIN thread_labels ON thread_id = id
                 WHERE archived_at IS NULL ORDER BY updated_at DESC",
            )?;
            let rows = query.query_map([], |row| {
                Ok(ThreadInfo {
                    id: ThreadId(parse_id(&row.get::<_, String>(0)?)?),
                    profile: row.get(1)?,
                    title: row.get(2)?,
                    name: row.get(11)?,
                    pinned: row.get(12)?,
                    updated_at: row.get(3)?,
                    project: row.get::<_, Option<String>>(4)?.map(PathBuf::from),
                    agent_session: row.get(5)?,
                    context: row
                        .get::<_, Option<i64>>(9)?
                        .zip(row.get(10)?)
                        .map(|(used, size)| ContextWindow { used, size }),
                    picks: Picks {
                        mode: row.get(6)?,
                        model: row.get(7)?,
                        effort: row.get(8)?,
                    },
                })
            })?;
            Ok(rows.collect::<rusqlite::Result<_>>()?)
        })
    }

    fn subagents(&self, thread: ThreadId) -> BoxFuture<'static, Result<Vec<StoredSubagent>>> {
        self.call(move |connection| subagents::list(connection, thread))
    }

    fn subagent_history(
        &self,
        thread: ThreadId,
        subagent: SubagentId,
    ) -> BoxFuture<'static, Result<Option<SubagentHistory>>> {
        self.call(move |connection| subagents::history(connection, thread, &subagent))
    }

    fn subagent_tool(
        &self,
        thread: ThreadId,
        subagent: SubagentId,
        id: String,
    ) -> BoxFuture<'static, Result<Option<ToolCall>>> {
        self.call(move |connection| subagents::tool(connection, thread, &subagent, &id))
    }

    fn subagent_message(
        &self,
        thread: ThreadId,
        subagent: SubagentId,
        id: String,
    ) -> BoxFuture<'static, Result<Option<SubagentMessage>>> {
        self.call(move |connection| subagents::message(connection, thread, &subagent, &id))
    }

    fn queue(&self, thread: ThreadId) -> BoxFuture<'static, Result<Queue>> {
        self.call(move |connection| read_queue(connection, &id_text(thread.0)))
    }

    fn queues(&self) -> BoxFuture<'static, Result<Vec<(ThreadId, Queue)>>> {
        self.call(|connection| {
            let threads = connection
                .prepare_cached(
                    "SELECT id FROM threads WHERE archived_at IS NULL
                     AND id IN (SELECT thread_id FROM queued_messages)",
                )?
                .query_map([], |row| row.get(0))?
                .collect::<rusqlite::Result<Vec<String>>>()?;
            threads
                .into_iter()
                .map(|id| Ok((ThreadId(parse_id(&id)?), read_queue(connection, &id)?)))
                .collect()
        })
    }

    fn change_queue(
        &self,
        thread: ThreadId,
        change: QueueChange,
    ) -> BoxFuture<'static, Result<QueueReply>> {
        self.call(move |connection| {
            let thread = id_text(thread.0);
            let tx = connection.transaction()?;
            let accepted = change_queue(&tx, &thread, change)?;
            let queue = read_queue(&tx, &thread)?;
            tx.commit()?;
            Ok(QueueReply { accepted, queue })
        })
    }

    fn start_queued(
        &self,
        thread: ThreadId,
        expected: QueuedMessage,
    ) -> BoxFuture<'static, Result<(Option<QueuedMessage>, Queue)>> {
        self.call(move |connection| {
            let thread = id_text(thread.0);
            let tx = connection.transaction()?;
            let message = start_queued(&tx, &thread, &expected)?;
            let queue = read_queue(&tx, &thread)?;
            tx.commit()?;
            Ok((message, queue))
        })
    }

    fn quotas(&self) -> BoxFuture<'static, Result<Quotas>> {
        self.call(|connection| {
            let mut query = connection.prepare_cached(
                "SELECT profile, basis_points, window, resets_at FROM quota_windows ORDER BY profile, position")?;
            let mut result = Quotas::new();
            let mut rows = query.query([])?;
            while let Some(row) = rows.next()? {
                result.entry(row.get(0)?).or_default().push(QuotaWindow {
                    basis_points: row.get(1)?,
                    window: row.get(2)?,
                    resets_at: row.get(3)?,
                });
            }
            Ok(result)
        })
    }

    fn session_cost(&self, thread: ThreadId) -> BoxFuture<'static, Result<Option<Cost>>> {
        self.call(move |connection| {
            Ok(connection.query_row(
                "SELECT session_micros, session_currency FROM threads WHERE id=?1 AND session_micros IS NOT NULL",
                [id_text(thread.0)], |row| Ok(Cost {micros: row.get(0)?, currency: row.get(1)?})
            ).optional()?)
        })
    }

    fn disabled_providers(&self) -> BoxFuture<'static, Result<Vec<String>>> {
        self.call(|connection| {
            let mut query = connection.prepare_cached(
                "SELECT profile FROM provider_settings WHERE enabled = 0 ORDER BY profile",
            )?;
            let rows = query.query_map([], |row| row.get(0))?;
            Ok(rows.collect::<rusqlite::Result<_>>()?)
        })
    }

    fn color_mode(&self) -> BoxFuture<'static, Result<ColorMode>> {
        self.call(|connection| {
            let saved: Option<String> = connection
                .query_row(
                    "SELECT value FROM app_settings WHERE key = 'color_mode'",
                    [],
                    |row| row.get(0),
                )
                .optional()?;
            Ok(saved.as_deref().map(ColorMode::parse).unwrap_or_default())
        })
    }

    fn trusted_folders(&self) -> BoxFuture<'static, Result<Vec<PathBuf>>> {
        self.call(|connection| {
            let mut query = connection.prepare("SELECT path FROM trusted_folders ORDER BY path")?;
            let rows = query.query_map([], |row| Ok(PathBuf::from(row.get::<_, String>(0)?)))?;
            Ok(rows.collect::<rusqlite::Result<_>>()?)
        })
    }

    fn files_width(&self) -> BoxFuture<'static, Result<Option<u32>>> {
        self.call(|connection| {
            let saved: Option<String> = connection
                .query_row(
                    "SELECT value FROM app_settings WHERE key = 'files_width'",
                    [],
                    |row| row.get(0),
                )
                .optional()?;
            Ok(saved.and_then(|width| width.parse().ok()))
        })
    }

    fn disabled_languages(&self) -> BoxFuture<'static, Result<BTreeSet<String>>> {
        self.call(|connection| {
            let saved: Option<String> = connection
                .query_row(
                    "SELECT value FROM app_settings WHERE key = 'languages_off'",
                    [],
                    |row| row.get(0),
                )
                .optional()?;
            let ids = saved.unwrap_or_default();
            Ok(ids
                .split(',')
                .filter(|id| !id.is_empty())
                .map(Into::into)
                .collect())
        })
    }

    fn model_catalogs(&self) -> BoxFuture<'static, Result<Vec<ModelCatalog>>> {
        self.call(|connection| {
            let mut query = connection.prepare_cached(
                "SELECT profile, id, name, description, group_name FROM model_catalog
                 ORDER BY profile, position",
            )?;
            let rows = query.query_map([], |row| {
                let profile: String = row.get(0)?;
                Ok((
                    profile,
                    Choice {
                        id: row.get(1)?,
                        name: row.get(2)?,
                        description: row.get(3)?,
                        group: row.get(4)?,
                    },
                ))
            })?;
            let mut catalogs: Vec<ModelCatalog> = Vec::new();
            for row in rows {
                let (profile, model) = row?;
                match catalogs.last_mut() {
                    Some(last) if last.profile == profile => last.models.push(model),
                    _ => catalogs.push(ModelCatalog {
                        profile,
                        models: vec![model],
                    }),
                }
            }
            Ok(catalogs)
        })
    }

    fn search(&self, typed: String) -> BoxFuture<'static, Result<Vec<SearchHit>>> {
        self.call(move |connection| search::search(connection, &typed))
    }

    fn find(
        &self,
        thread: ThreadId,
        needles: Vec<String>,
    ) -> BoxFuture<'static, Result<Vec<usize>>> {
        self.call(move |connection| search::find(connection, thread, &needles))
    }

    fn prompts(&self, thread: ThreadId) -> BoxFuture<'static, Result<Vec<String>>> {
        self.call(move |connection| {
            Ok(connection
                .prepare_cached(
                    "SELECT prompt FROM runs WHERE thread_id = ?1 AND prompt <> ''
                     GROUP BY prompt ORDER BY MAX(seq) DESC LIMIT ?2",
                )?
                .query_map(params![id_text(thread.0), PROMPTS as i64], |row| row.get(0))?
                .collect::<rusqlite::Result<_>>()?)
        })
    }

    fn drafts(&self) -> BoxFuture<'static, Result<Vec<Draft>>> {
        self.call(|connection| {
            let mut drafts = connection
                .prepare(
                    "SELECT thread_id, profile, project, text, updated_at FROM drafts
                     WHERE NOT EXISTS (SELECT 1 FROM threads
                         WHERE id = thread_id AND archived_at IS NOT NULL)
                     ORDER BY updated_at",
                )?
                .query_map([], |row| {
                    Ok(Draft {
                        thread: ThreadId(parse_id(&row.get::<_, String>(0)?)?),
                        profile: row.get(1)?,
                        project: row.get::<_, Option<String>>(2)?.map(PathBuf::from),
                        text: row.get(3)?,
                        attachments: Vec::new(),
                        updated_at: row.get(4)?,
                    })
                })?
                .collect::<rusqlite::Result<Vec<_>>>()?;
            for draft in &mut drafts {
                draft.attachments = attached(connection, &id_text(draft.thread.0))?;
            }
            Ok(drafts)
        })
    }

    fn unsaved_files(&self) -> BoxFuture<'static, Result<Vec<UnsavedFile>>> {
        self.call(|connection| {
            Ok(connection
                .prepare(
                    "SELECT root, path, text, bom, line_break, revision, updated_at
                     FROM unsaved_files ORDER BY updated_at",
                )?
                .query_map([], |row| {
                    Ok(UnsavedFile {
                        root: row.get::<_, String>(0)?.into(),
                        path: row.get(1)?,
                        text: row.get(2)?,
                        format: FileFormat {
                            bom: row.get(3)?,
                            line_break: match row.get::<_, String>(4)?.as_str() {
                                "crlf" => LineBreak::CrLf,
                                "cr" => LineBreak::Cr,
                                _ => LineBreak::Lf,
                            },
                        },
                        revision: row.get::<_, Option<[u8; 32]>>(5)?.map(FileRevision),
                        updated_at: row.get(6)?,
                    })
                })?
                .collect::<rusqlite::Result<_>>()?)
        })
    }

    fn choice_names(&self) -> BoxFuture<'static, Result<Vec<ChoiceName>>> {
        self.call(|connection| {
            let mut query =
                connection.prepare_cached("SELECT profile, setting, id, name FROM choice_names")?;
            let rows = query.query_map([], |row| {
                let setting: String = row.get(1)?;
                Ok(ChoiceName {
                    profile: row.get(0)?,
                    setting: Setting::ALL
                        .into_iter()
                        .find(|s| setting_name(*s) == setting)
                        .unwrap_or(Setting::Mode),
                    id: row.get(2)?,
                    name: row.get(3)?,
                })
            })?;
            Ok(rows.collect::<rusqlite::Result<_>>()?)
        })
    }

    fn history_page(
        &self,
        thread: ThreadId,
        span: Span,
    ) -> BoxFuture<'static, Result<HistoryPage>> {
        self.call(move |connection| {
            let thread = id_text(thread.0);
            // The index alone answers this.
            let total: i64 = connection
                .prepare_cached("SELECT COUNT(*) FROM runs WHERE thread_id = ?1")?
                .query_row([&thread], |row| row.get(0))?;
            let (first, count) = span.resolve(total as usize);
            let spent = match span {
                Span::Latest(_) => connection
                    .prepare_cached(
                        "SELECT SUM(cost_micros), currency FROM runs
                         WHERE thread_id = ?1 AND cost_micros IS NOT NULL AND currency IS NOT NULL
                         GROUP BY currency ORDER BY currency",
                    )?
                    .query_map([&thread], |row| {
                        Ok(Cost {
                            micros: row.get(0)?,
                            currency: row.get(1)?,
                        })
                    })?
                    .collect::<rusqlite::Result<_>>()?,
                Span::From { .. } => Vec::new(),
            };
            let mut runs = connection.prepare_cached(
                "SELECT id, prompt, answer, status, cost_micros, currency, total_tokens, input_tokens,
                 output_tokens, cache_read, cache_write, thought_tokens FROM runs WHERE thread_id = ?1 ORDER BY seq
                 LIMIT ?2 OFFSET ?3",
            )?;
            let mut permissions = connection.prepare_cached(
                "SELECT id, title, choice, allowed, position, ord, question FROM permissions
                 WHERE run_id = ?1 ORDER BY id",
            )?;
            let rows = runs
                .query_map(params![thread, count as i64, first as i64], |row| {
                    Ok((
                        row.get::<_, String>(0)?,
                        row.get::<_, String>(1)?,
                        row.get::<_, String>(2)?,
                        row.get::<_, String>(3)?,
                        RunUsage {
                            cost: row.get::<_, Option<i64>>(4)?.zip(row.get(5)?)
                                .map(|(micros, currency)| Cost { micros, currency }),
                            tokens: match row.get(6)? {
                                None => None,
                                Some(total) => Some(Tokens {
                                    total,
                                    input: row.get(7)?,
                                    output: row.get(8)?,
                                    cache_read: row.get(9)?,
                                    cache_write: row.get(10)?,
                                    thought: row.get(11)?,
                                }),
                            },
                        },
                    ))
                })?
                .collect::<rusqlite::Result<Vec<_>>>()?;
            let mut history = Vec::with_capacity(rows.len());
            for (id, prompt, answer, status, usage) in rows {
                let asked = permissions
                    .query_map([&id], |row| {
                        let choice: Option<String> = row.get(2)?;
                        let allowed: Option<bool> = row.get(3)?;
                        Ok(StoredPermission {
                            id: row.get::<_, i64>(0)? as u64,
                            title: row.get(1)?,
                            choice: choice.zip(allowed),
                            place: place(row.get(4)?, row.get(5)?, row.get(0)?),
                            question: row.get(6)?,
                        })
                    })?
                    .collect::<rusqlite::Result<_>>()?;
                history.push(StoredRun {
                    id: RunId(parse_id(&id)?),
                    prompt,
                    attachments: attached(connection, &id)?,
                    answer,
                    status: parse_status(&status)
                        .with_context(|| t::unknown_turn_state(&status))?,
                    permissions: asked,
                    usage,
                    tools: tools(connection, &id)?,
                    thoughts: thoughts(connection, &id)?,
                    checkpoint: checkpoint(connection, &id)?,
                });
            }
            Ok(HistoryPage {
                first,
                runs: history,
                spent,
            })
        })
    }
}

#[cfg(test)]
mod tests;
