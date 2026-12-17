//! What a project looked like before and after a turn, and taking the changes
//! of a turn back (GIT-05, GIT-06, GIT-18). `bc-platform` keeps both states in
//! hidden Git references: the index, the branch and the history of the user
//! stay as they are.
use crate::{ChangedFile, EngineHandle, store::Change};
use anyhow::Result;
use bc_core::RunId;
use futures::future::BoxFuture;
use std::{
    path::{Path, PathBuf},
    sync::{Arc, Mutex},
    time::Instant,
};

/// The states before and after a turn, as Git names them.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Checkpoint {
    pub run: RunId,
    pub before: String,
    pub after: String,
    /// How many files differ. Not all need to come from the agent.
    pub files: usize,
    /// The changes were taken back.
    pub undone: bool,
    /// The application closed during the turn. The state after it was recorded
    /// when the chat was opened again: anybody may have changed these files.
    pub late: bool,
}

/// Why a file stays as it is.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Obstacle {
    /// Somebody changed it after the turn.
    Changed,
    /// Its change is in the index.
    Staged,
    /// Too large, possibly secret or not recorded for another reason.
    Unrecorded,
    /// A filter of the repository may change what is written.
    Filtered,
    /// A link to another repository.
    Other,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Planned {
    /// As the undo leaves it: `Added` comes back, `Deleted` goes away.
    pub file: ChangedFile,
    pub obstacle: Option<Obstacle>,
    /// Saved in this application while the agent worked.
    pub edited: bool,
}

/// What taking a turn back, or bringing it back again, would do.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct UndoPlan {
    /// The turn is taken back already: this plan brings its changes back.
    pub redo: bool,
    pub files: Vec<Planned>,
    /// The agent committed or switched branches. That stays.
    pub head_moved: bool,
    /// How many files were left out of the recorded states.
    pub unrecorded: usize,
}

/// An undo that did not get to its end, e.g. because of a power cut.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Interrupted {
    pub run: RunId,
    pub redo: bool,
    pub files: usize,
}

/// Files that were to be changed and were not, because somebody else changed
/// them meanwhile.
pub type Kept = Vec<String>;

pub trait Checkpoints: Send + Sync {
    /// Records the folder before the turn. `None` outside a repository.
    fn before(&self, root: PathBuf, run: RunId) -> BoxFuture<'static, Result<Option<String>>>;
    /// Records the folder after the turn that began at `before`. `edited` are
    /// the files saved in this application meanwhile.
    fn after(
        &self,
        root: PathBuf,
        run: RunId,
        before: String,
        edited: Vec<PathBuf>,
    ) -> BoxFuture<'static, Result<Checkpoint>>;
    /// For a turn whose end the application did not see: records the folder as
    /// it is now, unless the end was recorded and only the database does not
    /// know. `None` when there is no state from before the turn.
    fn recover(&self, root: PathBuf, run: RunId) -> BoxFuture<'static, Result<Option<Checkpoint>>>;
    fn plan(&self, root: PathBuf, turn: Checkpoint) -> BoxFuture<'static, Result<UndoPlan>>;
    /// Takes back the changes of these files, or brings them back when the
    /// turn is undone. All of them or none.
    fn undo(
        &self,
        root: PathBuf,
        turn: Checkpoint,
        redo: bool,
        paths: Vec<String>,
    ) -> BoxFuture<'static, Result<()>>;
    fn interrupted(&self, root: PathBuf) -> BoxFuture<'static, Result<Option<Interrupted>>>;
    /// Gets an interrupted undo to its end, or back to its beginning.
    fn settle(&self, root: PathBuf, finish: bool) -> BoxFuture<'static, Result<Kept>>;
}

/// Files saved in this application, for telling them from the agent's.
#[derive(Clone, Default)]
pub(crate) struct Saved(Arc<Mutex<Vec<(Instant, PathBuf)>>>);

impl Saved {
    const MOST: usize = 2_000;

    pub(crate) fn add(&self, root: &Path, path: &Path) {
        let mut saved = self.0.lock().unwrap();
        if saved.len() >= Self::MOST {
            saved.drain(..Self::MOST / 2);
        }
        saved.push((Instant::now(), root.join(path)));
    }

    /// Relative to `root`, since `start`.
    pub(crate) fn since(&self, start: Instant, root: &Path) -> Vec<PathBuf> {
        let saved = self.0.lock().unwrap();
        let mut paths: Vec<PathBuf> = saved
            .iter()
            .filter(|(at, _)| *at >= start)
            .filter_map(|(_, path)| Some(path.strip_prefix(root).ok()?.to_owned()))
            .collect();
        paths.sort();
        paths.dedup();
        paths
    }
}

impl EngineHandle {
    pub fn with_checkpoints(mut self, checkpoints: Arc<dyn Checkpoints>) -> Self {
        self.checkpoints = Some(checkpoints);
        self
    }

    fn checkpoint_ops(&self, root: &Path) -> Result<Arc<dyn Checkpoints>> {
        self.trusted.check(root)?;
        self.checkpoints
            .clone()
            .ok_or_else(|| anyhow::anyhow!(bc_i18n::engine::no_git()))
    }

    /// Git and the database finish separately, so a turn whose state differs
    /// is corrected here: Git is right.
    pub fn undo_plan(
        &self,
        root: PathBuf,
        turn: Checkpoint,
    ) -> BoxFuture<'static, Result<UndoPlan>> {
        let (ops, store) = (self.checkpoint_ops(&root), self.store.clone());
        self.on_runtime(Box::pin(async move {
            let (run, known) = (turn.run, turn.undone);
            let plan = ops?.plan(root, turn).await?;
            if plan.redo != known {
                let undone = plan.redo;
                store.commit(vec![Change::Undone { run, undone }]).await?;
            }
            Ok(plan)
        }))
    }

    /// What an interrupted turn changed, recorded late. Changes no files.
    pub fn recover_turn(
        &self,
        root: PathBuf,
        run: RunId,
    ) -> BoxFuture<'static, Result<Option<Checkpoint>>> {
        let (ops, store) = (self.checkpoint_ops(&root), self.store.clone());
        self.on_runtime(Box::pin(async move {
            let found = ops?.recover(root, run).await?;
            if let Some(turn) = &found {
                store.commit(vec![Change::Checkpoint(turn.clone())]).await?;
            }
            Ok(found)
        }))
    }

    /// Runs to the end even if the result is not awaited any more.
    pub fn undo_turn(
        &self,
        root: PathBuf,
        turn: Checkpoint,
        redo: bool,
        paths: Vec<String>,
    ) -> BoxFuture<'static, Result<()>> {
        let (ops, store) = (self.checkpoint_ops(&root), self.store.clone());
        self.on_runtime(Box::pin(async move {
            let run = turn.run;
            ops?.undo(root, turn, redo, paths).await?;
            let change = Change::Undone { run, undone: !redo };
            store.commit(vec![change]).await
        }))
    }

    pub fn interrupted_undo(
        &self,
        root: PathBuf,
    ) -> BoxFuture<'static, Result<Option<Interrupted>>> {
        let ops = self.checkpoint_ops(&root);
        self.on_runtime(Box::pin(async move { ops?.interrupted(root).await }))
    }

    /// Runs to the end even if the result is not awaited any more.
    pub fn settle_undo(&self, root: PathBuf, finish: bool) -> BoxFuture<'static, Result<Kept>> {
        let (ops, store) = (self.checkpoint_ops(&root), self.store.clone());
        self.on_runtime(Box::pin(async move {
            let ops = ops?;
            let Some(found) = ops.interrupted(root.clone()).await? else {
                return Ok(Vec::new());
            };
            let kept = ops.settle(root, finish).await?;
            // Finished undo, or an unfinished redo put back.
            let change = Change::Undone {
                run: found.run,
                undone: finish != found.redo,
            };
            store.commit(vec![change]).await?;
            Ok(kept)
        }))
    }
}
