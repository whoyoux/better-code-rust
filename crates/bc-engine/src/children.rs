//! Stores what the subagents of a session do. Their streamed text is joined
//! and written in the background, one subagent at a time, so any number of
//! them leaves the turn itself at most one small write to wait for.
use crate::{
    Change, StateStore, Subagent, SubagentActivity, SubagentEntry, SubagentId, SubagentState,
    store::now, subagent::join,
};
use anyhow::Result;
use bc_core::ThreadId;
use futures::{FutureExt as _, future::BoxFuture};
use std::{collections::HashMap, sync::Arc};

/// Where the conversation stored by earlier sessions ends.
struct Earlier {
    thoughts: u32,
    /// What makes the next text a new paragraph. The agent does not know
    /// after a load that it said anything before.
    gap: &'static str,
}

/// Dropping it, also with an aborted session, stores the rest.
pub(crate) struct Children {
    store: Arc<dyn StateStore>,
    thread: ThreadId,
    earlier: HashMap<SubagentId, Earlier>,
    /// The subagents this session has named.
    states: HashMap<SubagentId, SubagentState>,
    /// Not handed to the store yet.
    pending: HashMap<SubagentId, Vec<SubagentEntry>>,
    /// Whose turn it is to be written since the last tick.
    due: Vec<SubagentId>,
    writing: Option<BoxFuture<'static, Result<()>>>,
}

impl Children {
    /// Work an earlier session of the thread left open ends here.
    pub async fn open(store: Arc<dyn StateStore>, thread: ThreadId) -> Result<Self> {
        store
            .commit(vec![Change::InterruptSubagents(thread)])
            .await?;
        let known = store.subagents(thread).await?.into_iter();
        let earlier = known.map(|known| {
            let end = &known.answer_end;
            let breaks = match end.len() - end.trim_end_matches('\n').len() {
                _ if end.is_empty() => 2,
                breaks => breaks.min(2),
            };
            let earlier = Earlier {
                thoughts: known.thoughts,
                gap: &"\n\n"[breaks..],
            };
            (known.info.id, earlier)
        });
        Ok(Self {
            earlier: earlier.collect(),
            store,
            thread,
            states: HashMap::new(),
            pending: HashMap::new(),
            due: Vec::new(),
            writing: None,
        })
    }

    /// Stored at once, with all that came before it.
    pub async fn changed(&mut self, subagent: &Subagent) -> Result<()> {
        self.states.insert(subagent.id.clone(), subagent.state);
        self.written_so_far().await?;
        let mut changes: Vec<_> = self.take(&subagent.id).into_iter().collect();
        changes.push(Change::Subagent {
            thread: self.thread,
            subagent: Box::new(subagent.clone()),
            at: now(),
        });
        self.store.commit(changes).await
    }

    /// Makes the activity go on from the stored conversation and keeps it for
    /// the next flush. `false` for a subagent nobody has named.
    pub async fn did(&mut self, id: &SubagentId, activity: &mut SubagentActivity) -> Result<bool> {
        let Some(state) = self.states.get(id).copied() else {
            return Ok(false);
        };
        if let Some(earlier) = self.earlier.get_mut(id) {
            match activity {
                SubagentActivity::Text(text) => {
                    let gap = std::mem::take(&mut earlier.gap);
                    let told = text.len() - text.trim_start_matches('\n').len();
                    text.insert_str(0, &gap[told.min(gap.len())..]);
                }
                SubagentActivity::Thought(block, _) => *block += earlier.thoughts,
                _ => {}
            }
        }
        join(
            self.pending.entry(id.clone()).or_default(),
            activity.clone(),
        );
        if matches!(state, SubagentState::Idle(_)) {
            // Rare, and nobody expects more from it: the chat can be closed.
            self.written_so_far().await?;
            let changes = self.take(id).into_iter().collect();
            self.store.commit(changes).await?;
        }
        Ok(true)
    }

    /// The changes that add a request, or its answer, to the conversation of
    /// its subagent. They belong in one commit with those of the turn.
    pub async fn with(&mut self, id: &SubagentId, entry: SubagentEntry) -> Result<Option<Change>> {
        if !self.states.contains_key(id) {
            return Ok(None);
        }
        self.written_so_far().await?;
        self.pending.entry(id.clone()).or_default().push(entry);
        Ok(self.take(id))
    }

    pub fn waiting(&self) -> bool {
        !self.pending.is_empty()
    }

    pub fn flush(&mut self) {
        if self.due.is_empty() {
            self.due.extend(self.pending.keys().cloned());
        }
        self.write_next();
    }

    pub fn writing(&self) -> bool {
        self.writing.is_some()
    }

    /// Ends with the write in progress and starts the next one.
    pub async fn written(&mut self) -> Result<()> {
        self.written_so_far().await?;
        self.write_next();
        Ok(())
    }

    /// The session is over.
    pub async fn close(&mut self) -> Result<()> {
        let written = self.written_so_far().await;
        let rest = self.rest();
        written?;
        if rest.is_empty() {
            return Ok(());
        }
        self.store.commit(rest).await
    }

    /// Later writes of a subagent must not overtake an earlier one.
    async fn written_so_far(&mut self) -> Result<()> {
        // It stays here until it is done: the caller may stop waiting.
        let Some(writing) = &mut self.writing else {
            return Ok(());
        };
        let result = writing.await;
        self.writing = None;
        result
    }

    fn write_next(&mut self) {
        while self.writing.is_none()
            && let Some(id) = self.due.pop()
        {
            let store = self.store.clone();
            self.writing = self.take(&id).map(|change| store.commit(vec![change]));
        }
    }

    fn take(&mut self, id: &SubagentId) -> Option<Change> {
        Some(Change::SubagentEntries {
            thread: self.thread,
            subagent: id.clone(),
            entries: self.pending.remove(id)?,
            at: now(),
        })
    }

    /// Everything not stored, and the end of the work. Empty when there is
    /// nothing to say, and the second time.
    fn rest(&mut self) -> Vec<Change> {
        if std::mem::take(&mut self.states).is_empty() {
            return Vec::new();
        }
        let ids: Vec<_> = self.pending.keys().cloned().collect();
        let mut rest: Vec<_> = ids.iter().filter_map(|id| self.take(id)).collect();
        rest.push(Change::InterruptSubagents(self.thread));
        rest
    }
}

impl Drop for Children {
    fn drop(&mut self) {
        // The store accepts a write when it is called, so nobody has to wait.
        if let Some(writing) = self.writing.take() {
            let _ = writing.now_or_never();
        }
        let rest = self.rest();
        if !rest.is_empty() {
            let _ = self.store.commit(rest).now_or_never();
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{MemoryStore, SubagentHistory, ToolCall, ToolStatus};

    const THREAD: ThreadId = ThreadId(1);

    fn subagent(state: SubagentState) -> Subagent {
        Subagent {
            id: SubagentId("a".into()),
            parent: None,
            run: None,
            tool: None,
            title: None,
            description: None,
            model: None,
            effort: None,
            state,
            error: None,
            can_stop: true,
        }
    }

    async fn open(store: &MemoryStore) -> Children {
        Children::open(Arc::new(store.clone()), THREAD)
            .await
            .unwrap()
    }

    async fn stored(store: &MemoryStore) -> SubagentHistory {
        let history = store.subagent_history(THREAD, SubagentId("a".into()));
        history.await.unwrap().unwrap()
    }

    async fn did(children: &mut Children, mut activity: SubagentActivity) -> SubagentActivity {
        let id = SubagentId("a".into());
        assert!(children.did(&id, &mut activity).await.unwrap());
        activity
    }

    fn text(text: &str) -> SubagentActivity {
        SubagentActivity::Text(text.into())
    }

    fn tool(status: ToolStatus) -> SubagentActivity {
        SubagentActivity::Tool(ToolCall {
            id: "t".into(),
            status,
            ..ToolCall::default()
        })
    }

    #[tokio::test]
    async fn fragments_are_joined_into_one_write() {
        let store = MemoryStore::default();
        let mut children = open(&store).await;
        children
            .changed(&subagent(SubagentState::Running))
            .await
            .unwrap();
        for _ in 0..1_000 {
            did(&mut children, text("a")).await;
        }
        for _ in 0..1_000 {
            did(&mut children, SubagentActivity::Thought(0, "b".into())).await;
            did(&mut children, tool(ToolStatus::Running)).await;
        }
        did(&mut children, text("c")).await;
        assert_eq!(children.pending.values().map(Vec::len).sum::<usize>(), 4);
        assert_eq!(stored(&store).await.answer, "");
        children.flush();
        assert!(children.writing() && !children.waiting());
        children.written().await.unwrap();
        assert!(!children.writing());
        let history = stored(&store).await;
        assert_eq!(history.answer, "a".repeat(1_000) + "c");
        assert_eq!(history.thoughts[0].text.len(), 1_000);
        assert_eq!(history.thoughts[0].place.at, 1_000);
        assert_eq!(history.tools[0].place.at, 1_000);
    }

    #[tokio::test]
    async fn a_session_that_is_dropped_stores_the_rest_and_the_end_of_the_work() {
        let store = MemoryStore::default();
        let mut children = open(&store).await;
        children
            .changed(&subagent(SubagentState::Running))
            .await
            .unwrap();
        did(&mut children, text("Half ")).await;
        // Handed over, but not finished.
        children.flush();
        did(&mut children, text("an answer")).await;
        did(&mut children, tool(ToolStatus::Running)).await;
        drop(children);
        let history = stored(&store).await;
        assert_eq!(history.answer, "Half an answer");
        assert_eq!(history.subagent.info.state, SubagentState::Interrupted);
        assert_eq!(history.tools[0].call.status, ToolStatus::Failed);
    }

    #[tokio::test]
    async fn an_idle_subagent_is_stored_at_once() {
        let store = MemoryStore::default();
        let mut children = open(&store).await;
        for state in [SubagentState::Running, SubagentState::Idle(None)] {
            children.changed(&subagent(state)).await.unwrap();
        }
        did(&mut children, text("late")).await;
        assert_eq!(stored(&store).await.answer, "late");
        let unknown = SubagentId("b".into());
        assert!(!children.did(&unknown, &mut text("?")).await.unwrap());
    }

    #[tokio::test]
    async fn a_later_session_goes_on_after_what_is_stored() {
        for (first, second, whole) in [
            ("One.", "Two.", "One.\n\nTwo."),
            ("One.\n", "Two.", "One.\n\nTwo."),
            ("One.", "\n\nTwo.", "One.\n\nTwo."),
            ("", "Two.", "Two."),
        ] {
            let store = MemoryStore::default();
            for part in [first, second] {
                let mut children = open(&store).await;
                children
                    .changed(&subagent(SubagentState::Running))
                    .await
                    .unwrap();
                did(&mut children, SubagentActivity::Thought(0, part.into())).await;
                if !part.is_empty() {
                    did(&mut children, text(part)).await;
                    did(&mut children, text("")).await;
                }
            }
            let history = stored(&store).await;
            assert_eq!(history.answer, whole);
            let thoughts: Vec<_> = history.thoughts.iter().map(|t| (t.id, &*t.text)).collect();
            assert_eq!(thoughts, [(0, first), (1, second)]);
        }
    }

    #[test]
    fn states_have_names_of_their_own() {
        for name in ["unconfirmed", "idle", "completed", "failed", "interrupted"] {
            assert_eq!(SubagentState::parse(name).name(), name);
        }
        assert_eq!(SubagentState::parse("later"), SubagentState::Unconfirmed);
    }
}
