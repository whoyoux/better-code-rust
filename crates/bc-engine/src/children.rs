//! Stores what the subagents of a session do. Their streamed text is joined
//! and written in the background, one subagent at a time, so any number of
//! them leaves the turn itself at most one small write to wait for.
use crate::{
    Change, StateStore, StoredSubagent, Subagent, SubagentActivity, SubagentEntry, SubagentHistory,
    SubagentId, SubagentMessage, SubagentPatch, SubagentState, ToolCall, replay::restore,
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

impl Earlier {
    fn new(known: &StoredSubagent) -> Self {
        let end = &known.answer_end;
        let breaks = match end.len() - end.trim_end_matches('\n').len() {
            _ if end.is_empty() => 2,
            breaks => breaks.min(2),
        };
        Self {
            thoughts: known.thoughts,
            gap: &"\n\n"[breaks..],
        }
    }
}

/// The messages and tool calls the driver told in parts, with what was stored
/// of each before its first part. They are few and bounded.
#[derive(Default)]
struct Bases {
    messages: HashMap<String, Option<SubagentMessage>>,
    tools: HashMap<String, Option<ToolCall>>,
}

/// Dropping it, also with an aborted session, stores the rest.
pub(crate) struct Children {
    store: Arc<dyn StateStore>,
    thread: ThreadId,
    earlier: HashMap<SubagentId, Earlier>,
    /// The subagents this session has named.
    states: HashMap<SubagentId, SubagentState>,
    bases: HashMap<SubagentId, Bases>,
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
        let earlier = known.map(|known| (known.info.id.clone(), Earlier::new(&known)));
        Ok(Self {
            earlier: earlier.collect(),
            store,
            thread,
            states: HashMap::new(),
            bases: HashMap::new(),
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

    /// What a loaded conversation says the subagent did. Adds what the store
    /// lacks; `false` when that is nothing.
    pub async fn replayed(&mut self, id: &SubagentId, replay: Vec<SubagentEntry>) -> Result<bool> {
        self.written_so_far().await?;
        let history = self.store.subagent_history(self.thread, id.clone());
        let Some(mut history) = history.await? else {
            return Ok(false);
        };
        let restored = restore(&history, replay);
        let (thread, at) = (self.thread, now());
        let mut changes = Vec::new();
        if history.replay(restored.apart.clone()) != history.apart {
            changes.push(Change::SubagentReplay {
                thread,
                subagent: id.clone(),
                entries: restored.apart,
                at,
            });
        }
        if !restored.entries.is_empty() {
            for entry in &restored.entries {
                history.add(entry.clone());
            }
            changes.push(Change::SubagentEntries {
                thread,
                subagent: id.clone(),
                entries: restored.entries,
                at,
            });
        }
        if changes.is_empty() {
            return Ok(false);
        }
        self.store.commit(changes).await?;
        let earlier = Earlier::new(&history.summary());
        self.earlier.insert(id.clone(), earlier);
        Ok(true)
    }

    /// The whole message or tool call the update is about. `None` for a
    /// subagent nobody has named.
    pub async fn whole(
        &mut self,
        id: &SubagentId,
        update: SubagentPatch,
    ) -> Result<Option<SubagentActivity>> {
        if !self.states.contains_key(id) {
            return Ok(None);
        }
        // Nothing is stored of something new in a new conversation.
        let old = self.earlier.contains_key(id);
        let bases = self.bases.get(id);
        Ok(Some(match update {
            SubagentPatch::Message(patch) => {
                let key = &patch.id;
                if patch.first {
                    let seen = bases.is_some_and(|bases| bases.messages.contains_key(key));
                    let base = match old || seen {
                        true => self.known_message(id, key).await?,
                        false => None,
                    };
                    let bases = self.bases.entry(id.clone()).or_default();
                    bases.messages.insert(key.clone(), base);
                }
                let bases = self.bases.get(id);
                let base = bases.and_then(|bases| bases.messages.get(key)?.as_ref());
                SubagentActivity::Message(patch.apply(base))
            }
            SubagentPatch::Tool(patch) => {
                let key = &patch.id;
                if patch.first {
                    let seen = bases.is_some_and(|bases| bases.tools.contains_key(key));
                    let base = match old || seen {
                        true => self.known_tool(id, key).await?,
                        false => None,
                    };
                    let bases = self.bases.entry(id.clone()).or_default();
                    bases.tools.insert(key.clone(), base);
                }
                let bases = self.bases.get(id);
                let base = bases.and_then(|bases| bases.tools.get(key)?.as_ref());
                SubagentActivity::Tool(patch.apply(base))
            }
        }))
    }

    async fn known_message(
        &mut self,
        id: &SubagentId,
        message: &str,
    ) -> Result<Option<SubagentMessage>> {
        self.written_so_far().await?;
        let mut pending = self.pending.get(id).into_iter().flatten().rev();
        let found = pending.find_map(|entry| match entry {
            SubagentEntry::Did(SubagentActivity::Message(known)) if known.id == message => {
                Some(known.clone())
            }
            _ => None,
        });
        if found.is_some() {
            return Ok(found);
        }
        let stored = self
            .store
            .subagent_message(self.thread, id.clone(), message.into());
        stored.await
    }

    async fn known_tool(&mut self, id: &SubagentId, tool: &str) -> Result<Option<ToolCall>> {
        self.written_so_far().await?;
        let mut pending = self.pending.get(id).into_iter().flatten().rev();
        let found = pending.find_map(|entry| match entry {
            SubagentEntry::Did(SubagentActivity::Tool(known)) if known.id == tool => {
                Some(known.clone())
            }
            _ => None,
        });
        if found.is_some() {
            return Ok(found);
        }
        let stored = self
            .store
            .subagent_tool(self.thread, id.clone(), tool.into());
        stored.await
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

    /// The whole conversation, with what still waits for a flush. The outer
    /// error is a failed write, the inner one only a failed read.
    pub async fn read(&mut self, id: &SubagentId) -> Result<Result<Option<Box<SubagentHistory>>>> {
        self.written_so_far().await?;
        if let Some(change) = self.take(id) {
            self.store.commit(vec![change]).await?;
        }
        let history = self.store.subagent_history(self.thread, id.clone()).await;
        Ok(history.map(|history| history.map(Box::new)))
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

    /// The session is over. The end of the work is stored also when its last
    /// part cannot be; the first error is returned.
    pub async fn close(&mut self) -> Result<()> {
        let mut result = self.written_so_far().await;
        for write in self.end() {
            let written = write.await;
            result = result.and(written);
        }
        result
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

    /// Writes everything not stored, and the end of the work, independently of
    /// each other. Empty when there is nothing to say, and the second time.
    fn end(&mut self) -> Vec<BoxFuture<'static, Result<()>>> {
        if std::mem::take(&mut self.states).is_empty() {
            return Vec::new();
        }
        let ids: Vec<_> = self.pending.keys().cloned().collect();
        let mut rest: Vec<_> = ids.iter().filter_map(|id| self.take(id)).collect();
        rest.push(Change::InterruptSubagents(self.thread));
        let write = |change| self.store.commit(vec![change]);
        rest.into_iter().map(write).collect()
    }
}

impl Drop for Children {
    fn drop(&mut self) {
        // The store accepts a write when it is called, so nobody has to wait.
        if let Some(writing) = self.writing.take() {
            let _ = writing.now_or_never();
        }
        for write in self.end() {
            let _ = write.now_or_never();
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{MemoryStore, ToolCall, ToolStatus};

    const THREAD: ThreadId = ThreadId(1);

    fn subagent(state: SubagentState) -> Subagent {
        Subagent {
            id: SubagentId::new("chat", "a"),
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
        let history = store.subagent_history(THREAD, SubagentId::new("chat", "a"));
        history.await.unwrap().unwrap()
    }

    async fn did(children: &mut Children, mut activity: SubagentActivity) -> SubagentActivity {
        let id = SubagentId::new("chat", "a");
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
        let unknown = SubagentId::new("chat", "b");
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

    #[tokio::test]
    async fn the_end_of_the_work_is_stored_even_if_the_rest_cannot_be() {
        for close in [true, false] {
            let store = MemoryStore::default();
            let mut children = open(&store).await;
            children
                .changed(&subagent(SubagentState::Running))
                .await
                .unwrap();
            did(&mut children, text("kept")).await;
            // The store does not know this one, so it refuses its text.
            let unknown = SubagentId::new("chat", "b");
            children
                .states
                .insert(unknown.clone(), SubagentState::Running);
            assert!(children.did(&unknown, &mut text("lost")).await.unwrap());
            let failed = async { Err(anyhow::anyhow!("disk full")) };
            children.writing = Some(Box::pin(failed));
            if close {
                let error = children.close().await.unwrap_err();
                assert_eq!(error.to_string(), "disk full", "the first error");
                children.close().await.unwrap();
            }
            drop(children);
            let history = stored(&store).await;
            assert_eq!(history.answer, "kept");
            assert_eq!(history.subagent.info.state, SubagentState::Interrupted);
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
