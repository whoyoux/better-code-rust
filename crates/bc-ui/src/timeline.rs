//! The turns of a chat (TML-01). Saved turns are read from the database around
//! what the window shows and let go again far from it. Every turn keeps its
//! number whether it is in memory or not, so reading never moves the others.
use super::*;
use bc_engine::{store::Span, usage::Cost};
use std::{
    collections::BTreeSet,
    ops::Range,
    time::{Duration, Instant},
};

/// Turns read at once.
pub(crate) const PAGE: usize = 32;
/// Pages to have ready on each side of the one at the top of the window.
const AHEAD: usize = 2;
/// Pages to keep on each side; more than [`AHEAD`], so that scrolling back and
/// forth reads nothing twice.
const KEEP: usize = 4;
/// Assumed for a turn that was never drawn, to size the scrollbar.
pub(crate) const TURN_HEIGHT: f32 = 320.;
/// Building the views of a page pauses after this long, to let a frame through.
const SLICE: Duration = Duration::from_millis(4);
/// GPUI Kit parses longer text in the background (its
/// `MAX_SYNC_FULL_REPLACE_BYTES`), after the turn may have been measured.
const PARSED_AT_ONCE: usize = 4 * 1024;

pub(crate) struct Timeline<T = Turn> {
    /// By number; `None` is in the database only.
    turns: Vec<Option<T>>,
    /// The turns before this one are in the database and change no more. Later
    /// ones were sent from this window and always stay in memory.
    saved: usize,
    /// Pages of saved turns with something in memory.
    read: BTreeSet<usize>,
    loading: HashMap<usize, Task<()>>,
    /// Pages that could not be read, and why.
    failed: HashMap<usize, String>,
    /// Cost of the saved turns.
    spent: Vec<Cost>,
}

impl<T> Default for Timeline<T> {
    fn default() -> Self {
        Self {
            turns: Vec::new(),
            saved: 0,
            read: BTreeSet::new(),
            loading: HashMap::new(),
            failed: HashMap::new(),
            spent: Vec::new(),
        }
    }
}

impl<T> Timeline<T> {
    /// The end of a saved thread, whose first turn here has number `first`.
    /// Turns already in this timeline were sent later and come after it.
    fn open(&mut self, first: usize, latest: Vec<T>, spent: Vec<Cost>) {
        let live = std::mem::take(&mut self.turns);
        self.saved = first + latest.len();
        self.turns = std::iter::repeat_with(|| None)
            .take(first)
            .chain(latest.into_iter().map(Some))
            .chain(live)
            .collect();
        self.read = (first / PAGE..self.saved.div_ceil(PAGE)).collect();
        self.spent = spent;
    }

    pub(crate) fn len(&self) -> usize {
        self.turns.len()
    }

    pub(crate) fn is_empty(&self) -> bool {
        self.turns.is_empty()
    }

    /// `None` also for a turn that is not in memory.
    pub(crate) fn get(&self, number: usize) -> Option<&T> {
        self.turns.get(number)?.as_ref()
    }

    pub(crate) fn get_mut(&mut self, number: usize) -> Option<&mut T> {
        self.turns.get_mut(number)?.as_mut()
    }

    #[cfg(any(test, feature = "visual-test"))]
    pub(crate) fn last(&self) -> Option<&T> {
        self.turns.last()?.as_ref()
    }

    pub(crate) fn last_mut(&mut self) -> Option<&mut T> {
        self.turns.last_mut()?.as_mut()
    }

    /// The turns in memory.
    pub(crate) fn iter(&self) -> impl Iterator<Item = &T> {
        self.turns.iter().flatten()
    }

    pub(crate) fn push(&mut self, turn: T) {
        self.turns.push(Some(turn));
    }

    /// Takes back the last turn if it was sent from this window.
    pub(crate) fn pop(&mut self) -> Option<T> {
        (self.turns.len() > self.saved)
            .then(|| self.turns.pop())
            .flatten()
            .flatten()
    }

    fn span(&self, page: usize) -> Range<usize> {
        (page * PAGE).min(self.saved)..((page + 1) * PAGE).min(self.saved)
    }

    fn pages(&self, top: usize, beside: usize) -> Range<usize> {
        let page = top.min(self.saved.saturating_sub(1)) / PAGE;
        page.saturating_sub(beside)..(page + beside + 1).min(self.saved.div_ceil(PAGE))
    }

    /// Pages to read for a window that starts at turn `top`, nearest first.
    fn wanted(&self, top: usize) -> Vec<usize> {
        let middle = top / PAGE;
        let mut pages: Vec<usize> = self
            .pages(top, AHEAD)
            .filter(|page| !self.loading.contains_key(page) && !self.failed.contains_key(page))
            .filter(|page| self.turns[self.span(*page)].iter().any(Option::is_none))
            .collect();
        pages.sort_by_key(|page| page.abs_diff(middle));
        pages
    }

    /// Forgets what is far from turn `top`, except turns that `keep` wants.
    fn release(&mut self, top: usize, keep: impl Fn(&T) -> bool) {
        let near = self.pages(top, KEEP);
        self.loading.retain(|page, _| near.contains(page));
        // Coming back tries again.
        self.failed.retain(|page, _| near.contains(page));
        let far: Vec<usize> = self
            .read
            .iter()
            .copied()
            .filter(|page| !near.contains(page))
            .collect();
        for page in far {
            let span = self.span(page);
            let mut kept = false;
            for turn in &mut self.turns[span] {
                if turn.as_ref().is_some_and(&keep) {
                    kept = true;
                } else {
                    *turn = None;
                }
            }
            if !kept {
                self.read.remove(&page);
            }
        }
    }

    /// Whether the turn has still to be read.
    fn missing(&self, number: usize) -> bool {
        number < self.saved && self.turns[number].is_none()
    }

    fn put(&mut self, number: usize, turn: T) {
        self.turns[number] = Some(turn);
        self.read.insert(number / PAGE);
    }

    #[cfg(feature = "visual-test")]
    pub(crate) fn fail_first_page(&mut self) {
        let error = t::chat_not_loaded("disk I/O error");
        self.failed.insert(0, error);
    }

    /// Why the turn could not be read.
    pub(crate) fn failure(&self, number: usize) -> Option<&str> {
        self.failed.get(&(number / PAGE)).map(String::as_str)
    }
}

impl Timeline {
    /// Only turns begun here can have open requests. An older one may
    /// still wait for the user when they return from another conversation.
    pub(crate) fn waiting_turns(&self) -> impl Iterator<Item = usize> + '_ {
        (self.saved..self.len()).filter(|&at| {
            self.get(at)
                .is_some_and(|turn| turn.permissions.iter().any(Asked::waiting))
        })
    }

    /// The agent is gone: nothing in this conversation waits any more.
    pub(crate) fn close_requests(&mut self) {
        for turn in self.turns[self.saved..].iter_mut().flatten() {
            turn.permissions.iter_mut().for_each(Asked::close);
        }
    }

    /// The next prompt may already be visible when an addition to the last
    /// one arrives. Never fall back to the newest turn for a different run.
    pub(crate) fn event_turn(
        &self,
        event: &Event,
        current: Option<bc_core::RunId>,
    ) -> Option<usize> {
        match event {
            Event::Text(run, _)
            | Event::Thought(run, ..)
            | Event::Tool(run, _)
            | Event::PermissionRequested(run, _)
            | Event::PermissionResolved(run, ..)
            | Event::QuestionAsked(run, _)
            | Event::QuestionResolved(run, ..)
                if Some(*run) != current =>
            {
                self.number(*run)
            }
            _ => self.len().checked_sub(1),
        }
    }

    /// The number of the turn with this run, if it is in memory.
    pub(crate) fn number(&self, run: bc_core::RunId) -> Option<usize> {
        let found = |turn: &Option<Turn>| turn.as_ref().is_some_and(|turn| turn.run == Some(run));
        self.turns.iter().rposition(found)
    }

    /// Cost of all turns by currency, also of those not in memory.
    pub(crate) fn spent(&self) -> std::collections::BTreeMap<&str, i64> {
        let mut totals = std::collections::BTreeMap::<&str, i64>::new();
        let live = self.turns[self.saved..].iter().flatten();
        for cost in self
            .spent
            .iter()
            .chain(live.filter_map(|turn| turn.usage.cost.as_ref()))
        {
            let total = totals.entry(&cost.currency).or_default();
            *total = total.saturating_add(cost.micros);
        }
        totals
    }
}

impl Turn {
    /// Letting go of this turn would lose something the user did.
    fn in_use(&self, cx: &App) -> bool {
        self.touched
            || self
                .parts
                .iter()
                .any(|part| !part.text.read(cx).selected_text().is_empty())
    }
}

/// Builds a saved turn. A turn above the window is measured once, so one whose
/// text is parsed later is measured again then: otherwise the conversation
/// would jump when the turn comes into view.
fn restore(key: usize, number: usize, run: StoredRun, cx: &mut Context<Workspace>) -> Turn {
    let turn = Turn::stored(run, cx);
    let ends = turn.parts.iter().skip(1).map(|part| part.start);
    for (part, end) in turn.parts.iter().zip(ends.chain([turn.plain.len()])) {
        if end - part.start <= PARSED_AT_ONCE {
            continue;
        }
        // Ends with the turn.
        cx.observe(&part.text, move |this, _, cx| {
            if let Some(chat) = this.chats.iter().find(|c| c.key == key) {
                chat.scroll.update(cx, |s, cx| {
                    s.remeasure_items(number..number + 1, cx);
                });
            }
        })
        .detach();
    }
    turn
}

impl Workspace {
    /// Reads the end of the chat at `index` once.
    pub(super) fn load(&mut self, index: usize, cx: &mut Context<Self>) {
        let chat = &mut self.chats[index];
        if !matches!(chat.history, History::NotLoaded) {
            return;
        }
        let key = chat.key;
        let request = self.engine.history_page(chat.thread, Span::Latest(PAGE));
        let queue = self.engine.queue(chat.thread);
        let rows = self.engine.subagents(chat.thread);
        chat.history = History::Loading(cx.spawn(async move |this, cx| {
            let result = futures::try_join!(request, queue, rows);
            let _ = this.update(cx, |this, cx| {
                let Some(chat) = this.chats.iter_mut().find(|c| c.key == key) else {
                    return;
                };
                let mut cut = None;
                match result {
                    Ok((page, queue, rows)) => {
                        chat.subagents.restore(rows, page.first + page.runs.len());
                        chat.queue.update(queue, cx);
                        cut = page.runs.last().and_then(|run| {
                            let open = run.status == RunStatus::Interrupted;
                            (open && run.checkpoint.is_none()).then_some(run.id)
                        });
                        let latest = (page.first..).zip(page.runs);
                        let latest = latest
                            .map(|(number, run)| restore(key, number, run, cx))
                            .collect();
                        chat.turns.open(page.first, latest, page.spent);
                        chat.history = History::Ready;
                        let count = chat.turns.len();
                        chat.scroll.update(cx, |s, cx| {
                            s.reset(count, cx);
                            s.scroll_to_end(cx);
                        });
                    }
                    Err(error) => chat.history = History::Failed(t::chat_not_loaded(&error)),
                }
                if let Some(run) = cut {
                    this.recover_turn(key, run, cx);
                }
                cx.notify();
            });
        }));
    }

    /// Before each frame: reads the turns around the open chat's position and
    /// forgets the distant ones.
    pub(super) fn read_around(&mut self, cx: &mut Context<Self>) {
        let chat = &mut self.chats[self.active];
        if chat.turns.saved == 0 || !matches!(chat.history, History::Ready) {
            return;
        }
        let top = chat.scroll.read(cx).logical_scroll_top().item_ix;
        chat.turns.release(top, |turn| turn.in_use(cx));
        for page in chat.turns.wanted(top) {
            let key = chat.key;
            let span = chat.turns.span(page);
            let request = self.engine.history_page(
                chat.thread,
                Span::From {
                    first: span.start,
                    count: span.len(),
                },
            );
            let task = cx.spawn(async move |this, cx| {
                let (first, runs, error) = match request.await {
                    Ok(page) => (page.first, page.runs, None),
                    Err(error) => (span.start, Vec::new(), Some(t::chat_not_loaded(&error))),
                };
                let mut runs = (first..).zip(runs).peekable();
                loop {
                    let more = this.update(cx, |this, cx| {
                        let Some(chat) = this.chats.iter_mut().find(|c| c.key == key) else {
                            return false;
                        };
                        let start = Instant::now();
                        while start.elapsed() < SLICE
                            && let Some((number, run)) = runs.next()
                        {
                            if chat.turns.missing(number) {
                                chat.turns.put(number, restore(key, number, run, cx));
                                chat.scroll.update(cx, |s, cx| {
                                    s.remeasure_items(number..number + 1, cx);
                                });
                            }
                        }
                        let more = runs.peek().is_some();
                        if !more {
                            // Never ask for the same gap frame after frame.
                            let gap = chat.turns.span(page).any(|n| chat.turns.missing(n));
                            let error = error.clone();
                            if let Some(error) =
                                error.or_else(|| gap.then(|| t::turns_missing().into()))
                            {
                                chat.turns.failed.insert(page, error);
                            }
                            chat.turns.loading.remove(&page);
                        }
                        cx.notify();
                        more
                    });
                    if !matches!(more, Ok(true)) {
                        return;
                    }
                    cx.background_executor()
                        .timer(Duration::from_millis(1))
                        .await;
                }
            });
            chat.turns.loading.insert(page, task);
        }
    }

    /// Reads the page of this turn again after a failure.
    pub(super) fn read_again(&mut self, key: usize, number: usize, cx: &mut Context<Self>) {
        if let Some(chat) = self.chats.iter_mut().find(|c| c.key == key) {
            chat.turns.failed.remove(&(number / PAGE));
            cx.notify();
        }
    }
}

#[cfg(test)]
mod tests {
    use super::{AHEAD, Asked, Event, KEEP, PAGE, Timeline, Turn};
    use bc_core::RunId;
    use bc_engine::{SubagentId, question::AgentQuestion};

    /// A saved thread of `total` turns, each holding its own number.
    fn opened(total: usize) -> Timeline<usize> {
        let mut turns = Timeline::default();
        let first = total.saturating_sub(PAGE);
        turns.open(first, (first..total).collect(), Vec::new());
        turns
    }

    fn read(turns: &mut Timeline<usize>, page: usize) {
        for number in turns.span(page) {
            if turns.missing(number) {
                turns.put(number, number);
            }
        }
    }

    fn in_memory(turns: &Timeline<usize>) -> usize {
        turns.iter().count()
    }

    fn turn(run: u128) -> Turn {
        Turn {
            run: Some(RunId(run)),
            ..Turn::default()
        }
    }

    /// Question `id`, by a subagent if it has a name.
    fn asks(turn: &mut Turn, id: u64, subagent: Option<&str>) {
        let (question, _) = AgentQuestion::new(id, "Which one?".into(), Vec::new(), false);
        let question = question.from_subagent(subagent.map(|id| SubagentId::new("chat", id)));
        let place = turn.here();
        turn.permissions.push(Asked::question(question, place));
    }

    #[test]
    fn requests_of_subagents_wait_also_in_earlier_turns() {
        let mut turns = Timeline::default();
        turns.open(0, vec![turn(1)], Vec::new());
        for run in 2..=4 {
            turns.push(turn(run));
        }
        let first = turns.get_mut(1).unwrap();
        asks(first, 1, None);
        asks(first, 2, Some("a"));
        asks(turns.get_mut(3).unwrap(), 3, Some("b"));
        turns.get_mut(1).unwrap().close_permissions();
        let first = &turns.get(1).unwrap().permissions;
        assert!(!first[0].waiting() && first[1].waiting());
        assert_eq!(turns.waiting_turns().collect::<Vec<_>>(), [1, 3]);
        turns.get_mut(3).unwrap().permissions[0].close();
        assert_eq!(turns.waiting_turns().collect::<Vec<_>>(), [1]);
        turns.close_requests();
        assert_eq!(turns.waiting_turns().count(), 0);
    }

    #[test]
    fn late_events_go_to_the_turn_they_belong_to() {
        let mut turns = Timeline::default();
        turns.push(turn(1));
        turns.push(turn(2));
        let current = Some(RunId(2));
        let late = |run| {
            let run = RunId(run);
            [
                Event::Text(run, "late".into()),
                Event::Thought(run, 0, "late".into()),
                Event::Tool(run, Default::default()),
                Event::PermissionResolved(run, 1, None),
                Event::QuestionResolved(run, 1, None),
            ]
        };
        for (run, at) in [(1, Some(0)), (2, Some(1)), (3, None)] {
            for event in late(run) {
                assert_eq!(turns.event_turn(&event, current), at, "{event:?}");
            }
        }
        // The turn just sent may not know its run yet.
        turns.get_mut(1).unwrap().run = None;
        assert_eq!(turns.event_turn(&late(2)[0], current), Some(1));
        assert_eq!(turns.event_turn(&late(1)[0], current), Some(0));
    }

    #[test]
    fn opening_reads_the_end_and_numbers_never_change() {
        let mut turns = opened(1_000);
        assert_eq!((turns.len(), in_memory(&turns)), (1_000, PAGE));
        assert_eq!(turns.last(), Some(&999));
        assert_eq!(turns.get(0), None);
        // 1000 is no multiple of the page: the page across the edge is read
        // again only for what is missing in it.
        assert_eq!(turns.wanted(1_000), [30, 29]);
        for page in turns.wanted(1_000) {
            read(&mut turns, page);
        }
        assert!(turns.wanted(1_000).is_empty());
        assert!((900..1_000).all(|n| turns.get(n).is_none_or(|turn| *turn == n)));
        assert_eq!(turns.get(29 * PAGE), Some(&(29 * PAGE)));
    }

    #[test]
    fn scrolling_to_the_top_keeps_memory_bounded() {
        let mut turns = opened(10_000);
        let most = (2 * KEEP + 1) * PAGE;
        for top in (0..=10_000).rev() {
            turns.release(top, |_| false);
            for page in turns.wanted(top) {
                read(&mut turns, page);
            }
            assert!(in_memory(&turns) <= most);
            // What the window shows and the turns next to it are there.
            let near = top.saturating_sub(AHEAD * PAGE)..(top + AHEAD * PAGE).min(10_000);
            assert!(near.into_iter().all(|n| turns.get(n) == Some(&n)));
        }
        assert_eq!(turns.get(9_999), None);
    }

    #[test]
    fn turns_in_use_and_turns_of_this_session_stay() {
        let mut turns = opened(1_000);
        turns.push(1_000);
        turns.release(0, |turn| *turn == 990);
        let left: Vec<_> = turns.iter().copied().collect();
        assert_eq!(left, [990, 1_000]);
        // Back at the end, the rest is read around the one that stayed.
        for page in turns.wanted(1_000) {
            read(&mut turns, page);
        }
        assert!((970..=1_000).all(|n| turns.get(n) == Some(&n)));
        assert_eq!(turns.pop(), Some(1_000));
        // A saved turn cannot be taken back.
        assert_eq!(turns.pop(), None);
        assert_eq!(turns.len(), 1_000);
    }

    #[test]
    fn a_page_that_failed_waits_until_the_user_comes_back() {
        let mut turns = opened(1_000);
        turns.failed.insert(0, "disk".into());
        assert_eq!(turns.wanted(0), [1, 2]);
        assert_eq!(turns.failure(5), Some("disk"));
        turns.release(900, |_| false);
        assert_eq!(turns.wanted(0), [0, 1, 2]);
    }

    #[test]
    fn new_and_short_chats_read_nothing() {
        let mut turns = Timeline::<usize>::default();
        assert!(turns.wanted(0).is_empty());
        turns.push(0);
        turns.release(0, |_| false);
        assert!(turns.wanted(1).is_empty());
        assert_eq!(in_memory(&turns), 1);
        let turns = opened(3);
        assert!(turns.wanted(3).is_empty());
        assert!(opened(0).is_empty());
    }
}
