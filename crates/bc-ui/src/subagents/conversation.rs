//! The conversation of one subagent (THR-22b), in the right panel or in place
//! of the chat. Nobody can write to it, so a bar with its state takes the
//! place of the composer.
//!
//! The session answers a read between its events, so what it tells later goes
//! on where the conversation read ends. Without a session the store has all of
//! it. Every piece is a row of its own and is prepared when it is first drawn:
//! one subagent can work for hours in a single turn.
use super::*;
use crate::{
    activity::{Act, Acts, thought_row, tool_row},
    identity::{agent_label, agent_mark},
    view::COLUMN,
};
use bc_core::RunId;
use bc_engine::{
    Peer, SubagentHistory, SubagentMessage, SubagentReplay, SubagentRequest, subagent::update_tool,
};
use gpui_kit::base::{Selectable as _, SelectableText};
use gpui_kit::component::{ActiveTheme as _, message_scroller::MessageScroller};
use gpui_kit::{Modifiers, PlatformInput, ScrollDelta, ScrollEvent, TouchPhase, point};
use std::{cell::Cell, rc::Rc};

/// Assumed for a row that was never drawn.
const ROW: f32 = 64.;
/// Longer text is cut into rows between its paragraphs. GPUI Kit parses a
/// piece of this size at once, so it is measured right the first time.
const CUT: usize = 2 * 1024;
/// Rows with parsed text to keep around the window.
const NEAR: usize = 100;
/// The width of the card before the user changes it.
const CARD: f32 = 420.;

/// The side of the window that the card shares with the files.
pub(crate) struct Side {
    width: f32,
    /// The files are in front of the card.
    behind: bool,
}

impl Default for Side {
    fn default() -> Self {
        Self {
            width: CARD,
            behind: false,
        }
    }
}

/// Text that is parsed when it is first drawn.
struct Text {
    source: String,
    view: Rc<OnceCell<Entity<TextViewState>>>,
}

impl Text {
    fn new(source: &str) -> Self {
        Self {
            source: source.to_owned(),
            view: Rc::default(),
        }
    }
}

enum Item {
    Text(Text),
    Message(SubagentMessage),
    Thought(Thought),
    /// With whether all of a long output is shown.
    Tool(Used, bool),
    /// A permission or a question.
    Asked(SubagentRequest),
    /// A subagent of this one, in place of the tool call that started it.
    Child(SubagentId),
    /// The call that a subagent has taken the place of.
    Nothing,
}

/// A subagent that this one started: its id, the tool call and how much text
/// there was before it, as far as they are known.
type Started = (SubagentId, Option<String>, Option<usize>);

/// The rows of a conversation.
struct Track {
    items: Vec<Item>,
    scroll: Entity<MessageScrollerState>,
    bounds: Rc<Cell<Bounds<Pixels>>>,
    /// See [`Chat::rewrapped`].
    rewrapped: Rc<Cell<bool>>,
}

enum Reading {
    No,
    /// The session will answer with an event.
    Session,
    Store(#[allow(dead_code)] Task<()>),
}

pub(crate) struct Conversation {
    id: SubagentId,
    saved: Track,
    /// What the agent told of the same work, when it is not what was saved.
    apart: Option<Track>,
    /// The user looks at that.
    aside: bool,
    /// Something has been read: what the agent tells goes after it.
    ready: bool,
    /// Has to be read, also again.
    wanted: bool,
    reading: Reading,
    failed: Option<String>,
    pub(crate) focus: FocusHandle,
}

/// Where a long text can be cut: at a paragraph that does not belong to a list,
/// a quote or a code block, so that each piece reads as before.
fn cuts(text: &str) -> Vec<usize> {
    let mut cuts = Vec::new();
    let (mut at, mut from) = (0, 0);
    let mut fence: Option<(char, usize)> = None;
    let mut blank = false;
    for line in text.split_inclusive('\n') {
        let bare = line.trim_start();
        // The rest of a short line may still be on its way.
        let whole = line.ends_with('\n') || bare.len() > 8;
        if blank && fence.is_none() && at - from >= CUT && whole && starts_paragraph(line) {
            cuts.push(at);
            from = at;
        }
        let mark = bare.chars().next().filter(|c| matches!(c, '`' | '~'));
        if let Some(mark) = mark {
            let count = bare.chars().take_while(|c| *c == mark).count();
            fence = match fence {
                None if count >= 3 => Some((mark, count)),
                Some((of, least))
                    if of == mark
                        && count >= least
                        && bare.trim_end().chars().all(|c| c == mark) =>
                {
                    None
                }
                open => open,
            };
        }
        blank = bare.trim_end().is_empty();
        at += line.len();
    }
    cuts
}

fn starts_paragraph(line: &str) -> bool {
    let mut chars = line.chars();
    let Some(first) = chars.next() else {
        return false;
    };
    let bullet = matches!(first, '-' | '*' | '+') && chars.next().is_none_or(char::is_whitespace);
    !(bullet || first.is_whitespace() || first.is_ascii_digit() || matches!(first, '>' | '[' | '<'))
}

/// The text between two items, in pieces.
fn pieces(text: &str) -> Vec<Item> {
    if text.trim().is_empty() {
        return Vec::new();
    }
    let cuts = cuts(text);
    let starts = std::iter::once(0).chain(cuts.iter().copied());
    let ends = cuts.iter().copied().chain([text.len()]);
    starts
        .zip(ends)
        .map(|(start, end)| Item::Text(Text::new(&text[start..end])))
        .collect()
}

/// A stored conversation in its order.
fn items(told: SubagentReplay, requests: Vec<SubagentRequest>, started: &[Started]) -> Vec<Item> {
    let text = told.answer;
    let mut placed: Vec<(Place, Item)> = Vec::new();
    placed.extend(
        (told.messages.into_iter()).map(|known| (known.place, Item::Message(known.message))),
    );
    placed.extend(told.thoughts.into_iter().map(|known| {
        let thought = Thought::new(known.id, known.text, known.place);
        (known.place, Item::Thought(thought))
    }));
    let mut left: Vec<&Started> = started.iter().collect();
    placed.extend(told.tools.into_iter().map(|known| {
        let by = |(_, tool, _): &&Started| tool.as_ref() == Some(&known.call.id);
        let item = match left.iter().position(by) {
            Some(at) => Item::Child(left.remove(at).0.clone()),
            None => Item::Tool(Used::later(known.call, known.place), false),
        };
        (known.place, item)
    }));
    placed.extend((requests.into_iter()).map(|known| (known.request.place, Item::Asked(known))));
    // Nothing stored says where one without a call belongs.
    placed.extend(left.into_iter().map(|(id, _, said)| {
        let at = said.unwrap_or(usize::MAX);
        let order = u32::MAX;
        (Place { at, order }, Item::Child(id.clone()))
    }));
    placed.sort_by_key(|(place, _)| *place);
    let mut items = Vec::new();
    let mut from = 0;
    for (place, item) in placed {
        let at = text.floor_char_boundary(place.at.min(text.len())).max(from);
        items.extend(pieces(&text[from..at]));
        items.push(item);
        from = at;
    }
    items.extend(pieces(&text[from..]));
    items
}

impl Track {
    fn new(items: Vec<Item>, cx: &mut App) -> Self {
        let count = items.len();
        Self {
            items,
            scroll: cx
                .new(|cx| MessageScrollerState::new(count, cx).with_uniform_item_height(px(ROW))),
            bounds: Rc::default(),
            rewrapped: Rc::default(),
        }
    }

    /// Takes what was read again, with what the user opened and the place.
    fn replace(&mut self, mut items: Vec<Item>, cx: &mut App) {
        let mut tools: HashMap<&str, (bool, bool)> = HashMap::new();
        let mut thoughts = HashSet::new();
        for item in &self.items {
            match item {
                Item::Tool(used, all) => drop(tools.insert(&used.call.id, (used.open, *all))),
                Item::Thought(thought) if thought.is_open() => drop(thoughts.insert(thought.id)),
                _ => {}
            }
        }
        for item in &mut items {
            match item {
                Item::Tool(used, all) => {
                    if let Some(known) = tools.get(&*used.call.id) {
                        (used.open, *all) = *known;
                    }
                }
                Item::Thought(thought) if thoughts.contains(&thought.id) => thought.toggle(cx),
                _ => {}
            }
        }
        self.items = items;
        let count = self.items.len();
        self.scroll.update(cx, |s, cx| {
            let place = (!s.is_following_tail()).then(|| s.logical_scroll_top());
            s.reset(count, cx);
            match place {
                Some(place) => drop(s.scroll_to_offset(place, cx)),
                None => s.scroll_to_end(cx),
            }
        });
    }

    fn changed(&self, ix: usize, cx: &mut App) {
        self.scroll
            .update(cx, |s, cx| s.remeasure_items(ix..ix + 1, cx));
    }

    fn push(&mut self, item: Item, cx: &mut App) {
        self.items.push(item);
        self.scroll.update(cx, |s, cx| s.append(1, cx));
    }

    fn say(&mut self, more: &str, cx: &mut App) {
        if more.is_empty() {
            return;
        }
        let last = self.items.len().checked_sub(1);
        let Some((ix, Item::Text(text))) = last.map(|ix| (ix, &mut self.items[ix])) else {
            return self.push(Item::Text(Text::new(more)), cx);
        };
        text.source.push_str(more);
        let cut = match text.source.len() > CUT {
            true => cuts(&text.source).first().copied(),
            false => None,
        };
        if let Some(cut) = cut {
            let rest = text.source.split_off(cut);
            *text = Text::new(&text.source);
            self.changed(ix, cx);
            return self.push(Item::Text(Text::new(&rest)), cx);
        }
        if let Some(view) = text.view.get() {
            view.update(cx, |s, cx| s.push_str(more, cx));
        }
        self.changed(ix, cx);
    }

    fn tell(&mut self, did: &SubagentActivity, cx: &mut App) {
        // What changes is almost always near the end.
        let found = match did {
            SubagentActivity::Text(text) => return self.say(text, cx),
            SubagentActivity::Thought(id, text) => {
                let same = |item: &Item| matches!(item, Item::Thought(known) if known.id == *id);
                let at = self.items.iter().rposition(same);
                match at.map(|at| &mut self.items[at]) {
                    Some(Item::Thought(known)) => known.push(text, cx),
                    _ => {
                        let place = Place { at: 0, order: 0 };
                        let new = Thought::new(*id, text.clone(), place);
                        return self.push(Item::Thought(new), cx);
                    }
                }
                at
            }
            SubagentActivity::Message(message) => {
                let same =
                    |item: &Item| matches!(item, Item::Message(known) if known.id == message.id);
                let at = self.items.iter().rposition(same);
                match at {
                    Some(at) => self.items[at] = Item::Message(message.clone()),
                    None => return self.push(Item::Message(message.clone()), cx),
                }
                at
            }
            SubagentActivity::Tool(call) => {
                let at = self.tool(&call.id);
                match at.map(|at| &mut self.items[at]) {
                    Some(Item::Tool(used, _)) => {
                        let mut whole = used.call.clone();
                        update_tool(&mut whole, call.clone());
                        used.update(whole);
                    }
                    _ => {
                        let place = Place { at: 0, order: 0 };
                        let new = Used::later(call.clone(), place);
                        return self.push(Item::Tool(new, false), cx);
                    }
                }
                at
            }
        };
        if let Some(at) = found {
            self.changed(at, cx);
        }
    }

    fn tool(&self, id: &str) -> Option<usize> {
        let same = |item: &Item| matches!(item, Item::Tool(used, _) if used.call.id == id);
        self.items.iter().rposition(same)
    }

    /// Shows a subagent that this one started, in place of its tool call.
    fn started(&mut self, id: &SubagentId, tool: Option<&str>, cx: &mut App) {
        let same = |item: &Item| matches!(item, Item::Child(known) if known == id);
        let known = self.items.iter().any(same);
        match tool.and_then(|tool| self.tool(tool)) {
            Some(at) => {
                self.items[at] = match known {
                    true => Item::Nothing,
                    false => Item::Child(id.clone()),
                };
                self.changed(at, cx);
            }
            None if !known => self.push(Item::Child(id.clone()), cx),
            None => {}
        }
    }

    fn answered(&mut self, run: RunId, id: u64, choice: Option<(String, bool)>, cx: &mut App) {
        let same = |item: &Item| matches!(item, Item::Asked(known) if (known.run, known.request.id) == (run, id));
        let at = self.items.iter().rposition(same);
        if let Some((at, Item::Asked(known))) = at.map(|at| (at, &mut self.items[at])) {
            known.request.choice = choice;
            self.changed(at, cx);
        }
    }

    /// Forgets parsed text far from the window, unless some of it is selected.
    fn release(&mut self, cx: &App) {
        let drawn = |item: &&Item| matches!(item, Item::Text(text) if text.view.get().is_some());
        if self.items.iter().filter(drawn).count() <= 4 * NEAR {
            return;
        }
        let top = self.scroll.read(cx).logical_scroll_top().item_ix;
        for (ix, item) in self.items.iter_mut().enumerate() {
            if ix.abs_diff(top) > NEAR
                && let Item::Text(text) = item
                && let Some(view) = text.view.get()
                && view.read(cx).selected_text().is_empty()
            {
                text.view = Rc::default();
            }
        }
    }
}

impl Conversation {
    fn new(id: SubagentId, cx: &mut App) -> Self {
        Self {
            id,
            saved: Track::new(Vec::new(), cx),
            apart: None,
            aside: false,
            ready: false,
            wanted: true,
            reading: Reading::No,
            failed: None,
            focus: cx.focus_handle().tab_stop(true),
        }
    }

    fn track(&self) -> &Track {
        self.apart
            .as_ref()
            .filter(|_| self.aside)
            .unwrap_or(&self.saved)
    }

    fn track_mut(&mut self) -> &mut Track {
        self.apart
            .as_mut()
            .filter(|_| self.aside)
            .unwrap_or(&mut self.saved)
    }

    fn read(
        &mut self,
        read: Result<Option<Box<SubagentHistory>>, String>,
        started: &[Started],
        cx: &mut App,
    ) {
        self.reading = Reading::No;
        let history = match read {
            Ok(Some(history)) => *history,
            Ok(None) => return self.failed = Some(t::subagent_not_saved().into()),
            Err(error) => return self.failed = Some(t::chat_not_loaded(error)),
        };
        self.failed = None;
        let told = SubagentReplay {
            answer: history.answer,
            messages: history.messages,
            thoughts: history.thoughts,
            tools: history.tools,
        };
        let saved = items(told, history.requests, started);
        match self.ready {
            true => self.saved.replace(saved, cx),
            false => self.saved = Track::new(saved, cx),
        }
        self.ready = true;
        // Only its own calls can say where its subagents belong.
        let placed: Vec<_> = started.iter().filter(|s| s.1.is_some()).cloned().collect();
        let apart = history.apart.map(|told| {
            let mut told = items(*told, Vec::new(), &placed);
            // The others are in what was saved.
            let calls = told
                .iter()
                .rposition(|item| !matches!(item, Item::Child(_)));
            told.truncate(calls.map_or(0, |at| at + 1));
            told
        });
        match (&mut self.apart, apart) {
            (Some(track), Some(items)) => track.replace(items, cx),
            (known, new) => *known = new.map(|items| Track::new(items, cx)),
        }
        self.aside &= self.apart.is_some();
    }
}

impl Rows {
    pub(super) fn row(&self, id: &SubagentId) -> Option<&Row> {
        self.rows.get(*self.index.get(id)?)
    }

    fn opened(&self, id: &SubagentId) -> Option<&Conversation> {
        self.open.iter().find(|open| open.id == *id)
    }

    fn opened_mut(&mut self, id: &SubagentId) -> Option<&mut Conversation> {
        self.open.iter_mut().find(|open| open.id == *id)
    }

    fn started(&self, by: &SubagentId) -> Vec<Started> {
        let mine = self.rows.iter().filter(|row| {
            let parent = row.stored.info.parent.as_ref();
            parent == Some(by)
        });
        mine.map(|row| {
            let info = &row.stored.info;
            (info.id.clone(), info.tool.clone(), row.under)
        })
        .collect()
    }

    /// This subagent after everyone above it.
    fn path(&self, id: &SubagentId) -> Vec<&Row> {
        let mut path = Vec::new();
        let mut at = Some(id);
        while let Some(row) = at.and_then(|id| self.row(id)) {
            // Whatever the agent says of the parents.
            if path.len() > self.rows.len() {
                break;
            }
            path.push(row);
            at = row.stored.info.parent.as_ref();
        }
        path.reverse();
        path
    }

    pub(crate) fn tell(&mut self, id: &SubagentId, did: &SubagentActivity, cx: &mut App) {
        if let SubagentActivity::Tool(call) = did {
            let started = |row: &Row| {
                let info = &row.stored.info;
                info.parent.as_ref() == Some(id) && info.tool.as_ref() == Some(&call.id)
            };
            if self.rows.iter().any(started) {
                return;
            }
        }
        if let Some(open) = self.opened_mut(id).filter(|open| open.ready) {
            open.saved.tell(did, cx);
        }
    }

    pub(crate) fn read(
        &mut self,
        id: &SubagentId,
        read: Result<Option<Box<SubagentHistory>>, String>,
        cx: &mut App,
    ) {
        let started = self.started(id);
        if let Some(open) = self.opened_mut(id) {
            open.read(read, &started, cx);
        }
    }

    /// `id` was named or is linked to its tool call now.
    pub(crate) fn show_started(&mut self, id: &SubagentId, cx: &mut App) {
        let Some(info) = self.row(id).map(|row| &row.stored.info) else {
            return;
        };
        let (Some(parent), tool) = (info.parent.clone(), info.tool.clone()) else {
            return;
        };
        if let Some(open) = self.opened_mut(&parent).filter(|open| open.ready) {
            open.saved.started(id, tool.as_deref(), cx);
        }
    }

    pub(crate) fn asked(
        &mut self,
        of: &SubagentId,
        run: RunId,
        id: u64,
        title: &str,
        question: bool,
        cx: &mut App,
    ) {
        if let Some(open) = self.opened_mut(of).filter(|open| open.ready) {
            let request = bc_engine::StoredPermission {
                id,
                title: title.to_owned(),
                choice: None,
                place: Place { at: 0, order: 0 },
                question,
            };
            let asked = Item::Asked(SubagentRequest { run, request });
            open.saved.push(asked, cx);
        }
    }

    pub(crate) fn answered(
        &mut self,
        of: &SubagentId,
        run: RunId,
        id: u64,
        choice: Option<(String, bool)>,
        cx: &mut App,
    ) {
        if let Some(open) = self.opened_mut(of) {
            open.saved.answered(run, id, choice, cx);
        }
    }

    pub(crate) fn read_again(&mut self, id: &SubagentId) {
        if let Some(open) = self.opened_mut(id) {
            open.wanted = true;
        }
    }

    /// The end of the work has changed what is stored.
    pub(crate) fn read_all_again(&mut self) {
        for open in &mut self.open {
            open.wanted = true;
        }
    }

    /// From now on only the session can say what belongs after what was read.
    pub(crate) fn connected(&mut self) {
        // Only a new announcement can grant Stop on this connection.
        for row in &mut self.rows {
            row.stored.info.can_stop = false;
            row.stopping = None;
        }
        for open in &mut self.open {
            if matches!(open.reading, Reading::Store(_)) {
                open.reading = Reading::No;
                open.wanted = true;
            }
        }
    }

    /// Another chat was opened: this one shows itself when the user is back.
    pub(crate) fn leave_main(&mut self) {
        self.main = None;
    }

    /// Puts the conversation in front. Those on the way back to the chat stay
    /// as they were left; others are read again when they are opened.
    fn put(&mut self, id: Option<SubagentId>, main: bool, cx: &mut App) {
        if main {
            self.main = id;
        } else {
            self.card = id;
        }
        // One place each: both would move the same list.
        if self.main == self.card {
            if main {
                self.card = None;
            } else {
                self.main = None;
            }
        }
        let shown: Vec<_> = self.card.iter().chain(&self.main).cloned().collect();
        let mut open = std::mem::take(&mut self.open);
        open.retain(|open| shown.iter().any(|id| self.within(id, &open.id)));
        for id in shown {
            if !open.iter().any(|open| open.id == id) {
                open.push(Conversation::new(id, cx));
            }
        }
        self.open = open;
    }
}

impl Chat {
    /// The same request in the chat, where the user answers it.
    fn request(&self, asked: &SubagentRequest) -> Option<&Asked> {
        let turn = self.turns.get(self.turns.number(asked.run)?)?;
        let mut known = turn.permissions.iter();
        known.find(|known| known.id == asked.request.id)
    }
}

impl Workspace {
    /// The subagent whose conversation is in place of the chat.
    pub(crate) fn inside(&self) -> Option<&SubagentId> {
        self.chats[self.active].subagents.main.as_ref()
    }

    /// The subagent whose card is in front on the right side.
    pub(crate) fn card(&self) -> Option<&SubagentId> {
        let card = self.chats[self.active].subagents.card.as_ref();
        card.filter(|_| {
            !(self.device.is_open() || self.listing() || self.files_open && self.side.behind)
        })
    }

    pub(crate) fn files_in_front(&mut self) {
        self.side.behind = true;
        self.chats[self.active].subagents.list_front = false;
    }

    pub(crate) fn side_width(&mut self) -> &mut f32 {
        match self.card().is_some() || self.listing() {
            true => &mut self.side.width,
            false => &mut self.files_width,
        }
    }

    pub(crate) fn reset_side_width(&mut self) {
        let width = match self.card().is_some() || self.listing() {
            true => CARD,
            false => files::WIDTH,
        };
        *self.side_width() = width;
    }

    /// The keyboard goes where the user writes, or reads what a subagent did.
    pub(crate) fn focus_main(&self, window: &mut Window, cx: &mut Context<Self>) {
        let subagents = &self.chats[self.active].subagents;
        let inside = subagents.main.as_ref().and_then(|id| subagents.opened(id));
        match inside {
            Some(open) => open.focus.focus(window, cx),
            None => self.input.update(cx, |s, cx| s.focus(window, cx)),
        }
    }

    pub(crate) fn open_subagent(
        &mut self,
        key: usize,
        id: SubagentId,
        main: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let chat = &mut self.chats[self.active];
        if chat.key != key || chat.subagents.row(&id).is_none() {
            return;
        }
        chat.subagents.put(Some(id.clone()), main, cx);
        if let Some(open) = chat.subagents.opened(&id) {
            open.focus.focus(window, cx);
        }
        if main {
            // It searches the turns of the chat.
            self.clear_find(cx);
            self.close_suggest(cx);
            self.open_menu = None;
        } else {
            self.device.close();
            self.side.behind = false;
            self.chats[self.active].subagents.list_front = false;
        }
        cx.notify();
    }

    /// Leaves the conversation for the one that started the subagent, at the
    /// row of that subagent.
    fn open_parent(&mut self, id: &SubagentId, window: &mut Window, cx: &mut Context<Self>) {
        let chat = &mut self.chats[self.active];
        let main = chat.subagents.main.as_ref() == Some(id);
        let Some(row) = chat.subagents.row(id) else {
            return;
        };
        let info = &row.stored.info;
        let (parent, run) = (info.parent.clone(), info.run);
        let focus = row.focus_open(cx).clone();
        if parent.is_some() || main {
            chat.subagents.put(parent, main, cx);
        } else {
            // The card stays beside the chat, which another can be in front of.
            let covered = chat.subagents.main.is_some();
            chat.subagents.put(None, true, cx);
            let turn = match run {
                Some(run) => chat.turns.number(run),
                None => chat.subagents.boundary,
            };
            let last = turn.is_some_and(|turn| turn + 1 == chat.turns.len());
            if let Some(turn) = turn {
                chat.scroll.update(cx, |s, cx| {
                    if !covered && (!last || s.is_scrolled_up()) {
                        s.scroll_to_item(turn, cx);
                    }
                });
            }
        }
        focus.focus(window, cx);
        cx.notify();
    }

    pub(crate) fn close_card(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let chat = &mut self.chats[self.active];
        chat.subagents.put(None, false, cx);
        self.focus_main(window, cx);
        cx.notify();
    }

    /// Back to the chat itself.
    pub(crate) fn leave_subagent(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.chats[self.active].subagents.put(None, true, cx);
        self.focus_main(window, cx);
        cx.notify();
    }

    /// Before each frame: reads what is shown and not known yet.
    pub(crate) fn read_subagents(&mut self, cx: &mut Context<Self>) {
        let engine = self.engine.clone();
        let chat = &mut self.chats[self.active];
        let (key, thread) = (chat.key, chat.thread);
        let session = chat.session.as_ref().filter(|session| !session.closed());
        let Rows {
            open, card, main, ..
        } = &mut chat.subagents;
        for open in open {
            if card.as_ref() != Some(&open.id) && main.as_ref() != Some(&open.id) {
                continue;
            }
            let track = open.track_mut();
            track.release(cx);
            if track.rewrapped.take() {
                let scroll = track.scroll.clone();
                // As in `Workspace::keep_place`.
                cx.defer(move |cx| scroll.update(cx, |s, cx| s.remeasure(cx)));
            }
            // Nobody is left to answer.
            open.wanted |= session.is_none() && matches!(open.reading, Reading::Session);
            if !std::mem::take(&mut open.wanted) {
                continue;
            }
            open.failed = None;
            let id = open.id.clone();
            if let Some(session) = session {
                open.reading = match session.read_subagent(id) {
                    Ok(()) => Reading::Session,
                    Err(error) => {
                        open.failed = Some(format!("{error:#}"));
                        Reading::No
                    }
                };
                continue;
            }
            let request = engine.subagent_history(thread, id.clone());
            open.reading = Reading::Store(cx.spawn(async move |this, cx| {
                let read = request.await;
                let read = read.map(|read| read.map(Box::new));
                let _ = this.update(cx, |ws, cx| {
                    if let Some(chat) = ws.chats.iter_mut().find(|c| c.key == key) {
                        let read = read.map_err(|error| format!("{error:#}"));
                        chat.subagents.read(&id, read, cx);
                        cx.notify();
                    }
                });
            }));
        }
    }

    fn subagent_act(&mut self, key: usize, id: &SubagentId, act: Act, cx: &mut Context<Self>) {
        let Some(chat) = self.chats.iter_mut().find(|c| c.key == key) else {
            return;
        };
        let Some(open) = chat.subagents.opened_mut(id) else {
            return;
        };
        let track = open.track_mut();
        let (Act::Tool(at) | Act::Thought(at) | Act::Whole(at)) = act;
        match (act, track.items.get_mut(at)) {
            (Act::Tool(_), Some(Item::Tool(used, _))) => used.open = !used.open,
            (Act::Whole(_), Some(Item::Tool(_, all))) => *all = true,
            (Act::Thought(_), Some(Item::Thought(thought))) => thought.toggle(cx),
            _ => {}
        }
        track.changed(at, cx);
        cx.notify();
    }

    fn subagent_key(
        &mut self,
        id: &SubagentId,
        event: &KeyDownEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let stroke = &event.keystroke;
        if stroke.modifiers.modified() {
            return;
        }
        let subagents = &self.chats[self.active].subagents;
        let Some(open) = subagents.opened(id) else {
            return;
        };
        let (scroll, bounds) = (open.track().scroll.clone(), open.track().bounds.get());
        let page = f32::from(bounds.size.height) * 0.9;
        let by = match &*stroke.key {
            "escape" if subagents.main.as_ref() == Some(id) => {
                cx.stop_propagation();
                return self.open_parent(id, window, cx);
            }
            "escape" => {
                cx.stop_propagation();
                return self.close_card(window, cx);
            }
            "home" => {
                scroll.update(cx, |s, cx| s.scroll_to_item(0, cx));
                return cx.stop_propagation();
            }
            "end" => {
                scroll.update(cx, |s, cx| s.scroll_to_end(cx));
                return cx.stop_propagation();
            }
            "up" => 40.,
            "down" => -40.,
            "pageup" => page,
            "pagedown" => -page,
            _ => return,
        };
        cx.stop_propagation();
        // The list moves by pixels only for the wheel.
        window.defer(cx, move |window, cx| {
            let wheel = PlatformInput::Scroll(ScrollEvent {
                position: bounds.center(),
                delta: ScrollDelta::Pixels(point(px(0.), px(by))),
                modifiers: Modifiers::default(),
                touch_phase: TouchPhase::Moved,
                source: Default::default(),
            });
            window.dispatch_event(wheel, cx);
        });
    }

    /// The names above the conversation, after the title of the chat.
    /// A narrow window has no room for those in between.
    pub(crate) fn subagent_crumbs(&self, narrow: bool, cx: &Context<Self>) -> Vec<AnyElement> {
        let p = palette(cx);
        let chat = &self.chats[self.active];
        let Some(id) = &chat.subagents.main else {
            return Vec::new();
        };
        let mut path = chat.subagents.path(id);
        path.drain(
            ..if narrow {
                path.len().saturating_sub(1)
            } else {
                0
            },
        );
        let key = chat.key;
        let mut crumbs = Vec::new();
        for row in path {
            let of = row.stored.info.id.clone();
            let here = of == *id;
            let slash = div().text_color(p.secondary_label).child("/");
            crumbs.push(slash.into_any_element());
            let name = div()
                .id(("subagent-crumb", row.number))
                .min_w_0()
                .truncate()
                .child(row.name())
                .when(here, |s| {
                    s.font_weight(FontWeight::MEDIUM).text_color(p.text)
                })
                .when(!here, |s| {
                    s.cursor_pointer()
                        .text_color(p.text_muted)
                        .hover(|s| s.text_color(p.text))
                        .on_click(cx.listener(move |this, _, window, cx| {
                            this.open_subagent(key, of.clone(), true, window, cx);
                        }))
                });
            crumbs.push(name.into_any_element());
        }
        crumbs
    }

    /// The right side of the window: the panel of all subagents, the card of
    /// one or the files, and tabs when there are two of them.
    pub(crate) fn side_view(
        &self,
        files: Option<AnyElement>,
        cx: &Context<Self>,
    ) -> Option<AnyElement> {
        let p = palette(cx);
        let subagents = &self.chats[self.active].subagents;
        let listing = self.listing();
        let front = self.card();
        let content = match front {
            _ if listing => self.subagent_list(cx),
            Some(id) => self.subagent_card(id, cx)?,
            None => files?,
        };
        let card = subagents.card.as_ref().and_then(|id| subagents.row(id));
        let tabs = [self.files_open, card.is_some(), subagents.list];
        let tabs = tabs.into_iter().filter(|open| *open).count() > 1;
        let tabs = tabs.then(|| {
            let files = Button::new("side-files")
                .ghost()
                .xsmall()
                .icon(Icon::new(Glyph::FolderTree))
                .label(t::side_files())
                .selected(front.is_none() && !listing)
                .on_click(cx.listener(|this, _, _, cx| {
                    this.files_in_front();
                    cx.notify();
                }));
            let list = Button::new("side-subagents")
                .ghost()
                .xsmall()
                .icon(Icon::new(Glyph::ListTree))
                .label(t::subagents_panel())
                .selected(listing)
                .on_click(cx.listener(|this, _, w, cx| this.show_subagent_list(w, cx)));
            let one = card.map(|row| {
                Button::new("side-subagent")
                    .ghost()
                    .xsmall()
                    .min_w_0()
                    .max_w(relative(0.6))
                    .icon(Icon::new(Glyph::Bot))
                    .child(div().min_w_0().truncate().child(row.name()))
                    .selected(front.is_some())
                    .on_click(cx.listener(|this, _, _, cx| {
                        this.side.behind = false;
                        this.chats[this.active].subagents.list_front = false;
                        cx.notify();
                    }))
            });
            h_flex()
                .flex_shrink_0()
                .h(px(36.))
                .px_2()
                .gap_1()
                .border_l_1()
                .border_b_1()
                .border_color(p.border)
                .bg(p.sidebar)
                .children(self.files_open.then_some(files))
                .children(subagents.list.then_some(list))
                .children(one)
        });
        let content = div().flex_1().min_h_0().w_full().child(content);
        Some(
            v_flex()
                .size_full()
                .children(tabs)
                .child(content)
                .into_any_element(),
        )
    }

    fn subagent_card(&self, id: &SubagentId, cx: &Context<Self>) -> Option<AnyElement> {
        let p = palette(cx);
        let chat = &self.chats[self.active];
        let row = chat.subagents.row(id)?;
        let (key, of) = (chat.key, id.clone());
        let header = h_flex()
            .h(px(48.))
            .flex_shrink_0()
            .pl_3()
            .pr_2()
            .gap_2()
            .border_b_1()
            .border_color(p.border)
            .text_sm()
            .child(Icon::new(Glyph::Bot).small().text_color(p.text_muted))
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .truncate()
                    .font_weight(FontWeight::MEDIUM)
                    .child(row.name()),
            )
            .when(!chat.subagents.list, |s| {
                s.child(
                    Button::new("subagent-all")
                        .ghost()
                        .xsmall()
                        .icon(Icon::new(Glyph::ListTree))
                        .tooltip(t::subagents_all())
                        .on_click(cx.listener(|this, _, w, cx| this.show_subagent_list(w, cx))),
                )
            })
            .child(
                Button::new("subagent-main")
                    .ghost()
                    .xsmall()
                    .icon(Icon::new(Glyph::Maximize2))
                    .tooltip(t::subagent_to_main())
                    .on_click(cx.listener(move |this, _, window, cx| {
                        this.open_subagent(key, of.clone(), true, window, cx);
                    })),
            )
            .child(
                Button::new("subagent-close")
                    .ghost()
                    .xsmall()
                    .icon(Icon::new(Glyph::X))
                    .tooltip(t::close())
                    .on_click(cx.listener(|this, _, window, cx| this.close_card(window, cx))),
            );
        Some(
            v_flex()
                .size_full()
                .border_l_1()
                .border_color(p.border)
                .bg(p.canvas)
                .child(header)
                .child(
                    div()
                        .flex_1()
                        .min_h_0()
                        .w_full()
                        .child(self.subagent_conversation(id, false, cx)),
                )
                .into_any_element(),
        )
    }

    /// The rows and the bar under them.
    pub(crate) fn subagent_conversation(
        &self,
        id: &SubagentId,
        main: bool,
        cx: &Context<Self>,
    ) -> AnyElement {
        let p = palette(cx);
        let chat = &self.chats[self.active];
        let rows = &chat.subagents;
        let (Some(row), Some(open)) = (rows.row(id), rows.opened(id)) else {
            return div().into_any_element();
        };
        let note = match &open.failed {
            Some(error) => Some(error.clone()),
            None if !open.ready => Some(t::loading_chat().to_owned()),
            None if open.track().items.is_empty() => {
                let role = line(row.stored.info.description.as_deref().unwrap_or_default());
                Some(match role.is_empty() {
                    true => t::subagent_nothing_yet().to_owned(),
                    false => role,
                })
            }
            None => None,
        };
        let content = match note {
            Some(note) => v_flex()
                .size_full()
                .justify_center()
                .items_center()
                .gap_3()
                .px_6()
                .text_sm()
                .text_color(p.text_muted)
                .child(note)
                .when(open.failed.is_some(), |s| {
                    let id = id.clone();
                    s.child(
                        Button::new("subagent-read-again")
                            .outline()
                            .small()
                            .label(t::read_again())
                            .on_click(cx.listener(move |this, _, _, cx| {
                                let chat = &mut this.chats[this.active];
                                chat.subagents.read_again(&id);
                                cx.notify();
                            })),
                    )
                })
                .into_any_element(),
            None => self.subagent_rows(row, open, main, cx),
        };
        let of = id.clone();
        v_flex()
            .id(("subagent-conversation", row.number))
            .size_full()
            .track_focus(&open.focus)
            .on_key_down(cx.listener(move |this, event, window, cx| {
                this.subagent_key(&of, event, window, cx);
            }))
            .children(open.apart.is_some().then(|| self.versions(id, open, cx)))
            .child(div().flex_1().min_h_0().w_full().child(content))
            .child(self.subagent_bar(row, main, cx))
            .into_any_element()
    }

    /// The saved conversation and the agent's own are never mixed.
    fn versions(&self, id: &SubagentId, open: &Conversation, cx: &Context<Self>) -> AnyElement {
        let p = palette(cx);
        let button = |name: &'static str, label: &'static str, aside: bool| {
            let id = id.clone();
            Button::new(name)
                .ghost()
                .xsmall()
                .label(label)
                .selected(open.aside == aside)
                .on_click(cx.listener(move |this, _, _, cx| {
                    let chat = &mut this.chats[this.active];
                    if let Some(open) = chat.subagents.opened_mut(&id) {
                        open.aside = aside;
                        cx.notify();
                    }
                }))
        };
        h_flex()
            .w_full()
            .flex_shrink_0()
            .flex_wrap()
            .px_3()
            .py_1p5()
            .gap_1p5()
            .border_b_1()
            .border_color(p.border)
            .text_xs()
            .text_color(p.text_muted)
            .child(Icon::new(Glyph::Info).xsmall())
            .child(div().flex_1().min_w(px(160.)).child(t::subagent_apart()))
            .child(button("subagent-saved", t::subagent_saved(), false))
            .child(button("subagent-told", t::subagent_told(), true))
            .into_any_element()
    }

    fn subagent_rows(
        &self,
        row: &Row,
        open: &Conversation,
        main: bool,
        cx: &Context<Self>,
    ) -> AnyElement {
        let chat = &self.chats[self.active];
        let key = chat.key;
        let id = open.id.clone();
        let track = open.track();
        let view = cx.weak_entity();
        let acts: Acts = {
            let (view, id) = (view.clone(), id.clone());
            Rc::new(move |act, cx| {
                let _ = view.update(cx, |this, cx| this.subagent_act(key, &id, act, cx));
            })
        };
        let name = match open.aside {
            true => "subagent-told-rows",
            false => "subagent-rows",
        };
        let number = key * 10_000 + row.number;
        let list = MessageScroller::new((name, number), track.scroll.clone(), move |ix, _, cx| {
            let Some(view) = view.upgrade() else {
                return div().into_any_element();
            };
            parse(&view, key, &id, ix, cx);
            let ws = view.read(cx);
            let chat = ws.chats.iter().find(|c| c.key == key);
            let item = chat.and_then(|chat| {
                let open = chat.subagents.opened(&id)?;
                let row = chat.subagents.row(&id)?;
                let track = open.track();
                let item = track.items.get(ix)?;
                let last = !open.aside && ix + 1 == track.items.len();
                let working = !open.aside && row.stored.info.state.working();
                item.render(
                    ix,
                    (working, last),
                    chat,
                    acts.clone(),
                    view.downgrade(),
                    cx,
                )
            });
            div()
                .w_full()
                .flex()
                .justify_center()
                .child(
                    div()
                        .w_full()
                        .max_w(px(COLUMN))
                        .when(main, |s| s.px_6())
                        .children(item),
                )
                .into_any_element()
        })
        .with_row_style(StyleRefinement::default().pb_3())
        .with_jump_button_label(t::jump_down())
        .size_full();
        // As for the turns of a chat, see `Workspace::transcript`.
        let (bounds, scroll) = (track.bounds.clone(), track.scroll.clone());
        let rewrapped = track.rewrapped.clone();
        let resized = canvas(
            move |new, window, cx| {
                let before = bounds.replace(new).size.width;
                if before != new.size.width && before > px(0.) {
                    scroll.update(cx, |s, cx| s.remeasure(cx));
                    window.defer(cx, move |_, cx| {
                        scroll.update(cx, |s, cx| {
                            let state = std::mem::replace(s, MessageScrollerState::new(0, cx));
                            *s = state.with_uniform_item_height(px(ROW));
                            rewrapped.set(true);
                            cx.notify();
                        });
                    });
                }
            },
            |_, _, _, _| {},
        );
        div()
            .relative()
            .size_full()
            .child(resized.absolute().size_full())
            .child(list)
            .into_any_element()
    }

    /// In place of the composer.
    fn subagent_bar(&self, row: &Row, main: bool, cx: &Context<Self>) -> AnyElement {
        let p = palette(cx);
        let chat = &self.chats[self.active];
        let info = &row.stored.info;
        let (icon, color, status) = row.look(chat, p);
        let agent = chat.profile.name;
        // Told by its name; `Default` is shown as elsewhere.
        let model = info.model.as_ref().map(|name| {
            let offered = chat.options.model.as_ref();
            let offered = offered.or_else(|| self.catalogs.get(agent));
            let known = offered.and_then(|list| {
                let choice = list.choices.iter().find(|choice| choice.name == *name)?;
                Some(crate::view::model_name(list, choice).to_owned())
            });
            known.unwrap_or_else(|| name.clone())
        });
        let model = model.unwrap_or_else(|| agent_label(agent).to_owned());
        let model = match &info.effort {
            Some(effort) => format!("{model} · {effort}"),
            None => model,
        };
        let time = row.duration(now());
        let of = info.id.clone();
        let failed = info.error.as_deref().map(str::trim);
        let failed = failed.filter(|error| !error.is_empty()).map(str::to_owned);
        let bar = h_flex()
            .w_full()
            .flex_wrap()
            .gap_x_3()
            .gap_y_1p5()
            .rounded(px(16.))
            .border_1()
            .border_color(p.input)
            .bg(p.card)
            .when(!p.dark, |s| s.shadow_sm())
            .pl_3p5()
            .pr_2()
            .py_2()
            .text_xs()
            .text_color(p.text_muted)
            .child(
                h_flex()
                    .min_w_0()
                    .gap_1p5()
                    .child(agent_mark(agent, 14., p))
                    .child(div().min_w_0().truncate().text_color(p.text).child(model)),
            )
            .child(
                h_flex()
                    .flex_shrink_0()
                    .gap_1p5()
                    .text_color(color)
                    .child(Icon::new(icon).xsmall())
                    .child(status),
            )
            .when(!time.is_empty(), |s| {
                s.child(
                    div()
                        .flex_shrink_0()
                        .text_color(p.secondary_label)
                        .child(time),
                )
            })
            .child(
                div().ml_auto().child(
                    Button::new("subagent-parent")
                        .outline()
                        .small()
                        .icon(Icon::new(Glyph::CornerLeftUp))
                        .label(t::subagent_parent())
                        .on_click(cx.listener(move |this, _, window, cx| {
                            this.open_parent(&of, window, cx);
                        })),
                ),
            );
        let bar = v_flex()
            .w_full()
            .max_w(px(COLUMN))
            .gap_2()
            .map(|s| if main { s.px_6().pt_2() } else { s.p_2() })
            .when_some(failed, |s, error| {
                s.child(
                    div()
                        .id("subagent-error")
                        .w_full()
                        .max_h(px(120.))
                        .overflow_y_scroll()
                        .px_1()
                        .text_sm()
                        .text_color(p.error_foreground)
                        .child(error),
                )
            })
            .child(bar);
        h_flex()
            .w_full()
            .flex_shrink_0()
            .justify_center()
            .child(bar)
            .into_any_element()
    }
}

/// Parses the text of a row that comes into view.
fn parse(view: &Entity<Workspace>, key: usize, id: &SubagentId, ix: usize, cx: &mut App) {
    let chat = view.read(cx).chats.iter().find(|c| c.key == key);
    let Some(track) = chat
        .and_then(|chat| chat.subagents.opened(id))
        .map(Conversation::track)
    else {
        return;
    };
    let Some(Item::Text(text)) = track.items.get(ix) else {
        return;
    };
    if text.view.get().is_some() {
        return;
    }
    let (cell, scroll, source) = (text.view.clone(), track.scroll.clone(), text.source.clone());
    let parsed = cx.new(|cx| TextViewState::markdown(&source, cx).selectable(true));
    if source.len() > 2 * CUT {
        // Parsed in the background: measured again then. Ends with the text.
        cx.observe(&parsed, move |_, cx| {
            scroll.update(cx, |s, cx| s.remeasure_items(ix..ix + 1, cx));
        })
        .detach();
    }
    let _ = cell.set(parsed);
}

fn message_row(message: &SubagentMessage, ix: usize, chat: &Chat, cx: &App) -> AnyElement {
    let p = palette(cx);
    let peer = match &message.peer {
        Some(Peer::Main) => t::subagent_main_agent().to_owned(),
        Some(Peer::Subagent(id)) => match chat.subagents.row(id) {
            Some(row) => row.name(),
            None => t::subagent_another().to_owned(),
        },
        None => t::subagent_another().to_owned(),
    };
    let shown = !message.text.trim().is_empty();
    let text = match shown {
        // As written: markdown would drop `<…>` as HTML.
        true => {
            SelectableText::new(("subagent-message", ix), message.text.clone()).into_any_element()
        }
        false => t::subagent_not_shown().into_any_element(),
    };
    let label = match message.sent {
        true => t::subagent_to(peer),
        false => t::subagent_from(peer),
    };
    let label = div().text_xs().text_color(p.secondary_label).child(label);
    let body = div()
        .rounded(px(16.))
        .px_4()
        .py_2p5()
        .text_color(if shown { p.text } else { p.text_muted })
        .map(|s| match message.sent {
            true => s.border_1().border_color(p.border),
            false => s.bg(p.message_surface),
        })
        .child(text);
    v_flex()
        .w_full()
        .gap_1()
        .map(|s| match message.sent {
            true => s.items_start(),
            false => s.items_end(),
        })
        .child(label)
        .child(div().max_w(relative(0.9)).child(body))
        .into_any_element()
}

/// A permission or a question. It is answered in the chat.
fn asked_row(asked: &SubagentRequest, chat: &Chat, cx: &App) -> AnyElement {
    let p = palette(cx);
    let mono = cx.theme().mono_font_family.clone();
    let request = &asked.request;
    let known = chat.request(asked);
    let choice = (request.choice.as_ref()).or(known.and_then(|known| known.choice.as_ref()));
    let waits = choice.is_none() && known.is_some_and(Asked::waiting);
    let (icon, color, label) = match choice {
        _ if waits => (
            Glyph::CircleAlert,
            p.warning_foreground,
            match request.question {
                true => t::subagent_reply().to_owned(),
                false => t::subagent_approval().to_owned(),
            },
        ),
        Some((label, true)) => (Glyph::CircleCheck, p.success_foreground, label.clone()),
        Some((label, false)) => (Glyph::Ban, p.text_muted, label.clone()),
        None => (Glyph::Ban, p.text_muted, t::cancelled().to_owned()),
    };
    v_flex()
        .w_full()
        .gap_1()
        .text_xs()
        .text_color(p.text_muted)
        .when(waits, |s| {
            s.rounded(px(12.))
                .border_1()
                .border_color(p.warning.opacity(0.35))
                .bg(p.warning_surface)
                .px_3()
                .py_2()
        })
        .child(
            h_flex()
                .w_full()
                .gap_2()
                .child(Icon::new(icon).xsmall().text_color(color))
                .child(div().flex_shrink_0().child(label))
                .child(
                    div()
                        .min_w_0()
                        .truncate()
                        .when(!request.question, |s| s.font_family(mono))
                        .text_color(p.secondary_label)
                        .child(request.title.lines().next().unwrap_or("").to_owned()),
                ),
        )
        .when(waits, |s| s.child(t::subagent_answer_in_chat()))
        .into_any_element()
}

impl Item {
    /// `working`: the subagent is at work; `last`: nothing comes after it yet.
    fn render(
        &self,
        ix: usize,
        (working, last): (bool, bool),
        chat: &Chat,
        acts: Acts,
        view: WeakEntity<Workspace>,
        cx: &App,
    ) -> Option<AnyElement> {
        Some(match self {
            Item::Text(text) => crate::code::markdown(text.view.get()?)
                .stream_fade(working && last)
                .into_any_element(),
            Item::Message(message) => message_row(message, ix, chat, cx),
            Item::Thought(thought) => thought_row(thought, (ix, ix), working && last, acts, cx),
            Item::Tool(used, all) => tool_row(used, (ix, ix), working, *all, acts, cx),
            Item::Asked(asked) => asked_row(asked, chat, cx),
            Item::Child(id) => {
                let row = chat.subagents.row(id)?;
                row.render(chat, false, now(), view, cx)
            }
            Item::Nothing => return None,
        })
    }
}

#[cfg(feature = "visual-test")]
impl Rows {
    /// What the rows of an open conversation are, for a try: `m` a message,
    /// `a` text in any number of pieces, `r` reasoning, `t` a tool call, `q` a request, `s` a subagent.
    pub(crate) fn kinds(&self, id: &SubagentId) -> Option<String> {
        let open = self.opened(id).filter(|open| open.ready && !open.wanted)?;
        let kind = |item: &Item| match item {
            Item::Text(_) => 'a',
            Item::Message(_) => 'm',
            Item::Thought(_) => 'r',
            Item::Tool(..) => 't',
            Item::Asked(_) => 'q',
            Item::Child(_) => 's',
            Item::Nothing => '-',
        };
        let mut kinds: Vec<char> = open.track().items.iter().map(kind).collect();
        kinds.dedup_by(|a, b| a == b && *a == 'a');
        Some(kinds.into_iter().collect())
    }

    /// All its text.
    pub(crate) fn said(&self, id: &SubagentId) -> String {
        let items = self
            .opened(id)
            .into_iter()
            .flat_map(|open| &open.saved.items);
        items
            .filter_map(|item| match item {
                Item::Text(text) => Some(text.source.as_str()),
                _ => None,
            })
            .collect()
    }

    pub(crate) fn scroller(&self, id: &SubagentId) -> Entity<MessageScrollerState> {
        self.opened(id).expect("open").track().scroll.clone()
    }

    pub(crate) fn middle(&self, id: &SubagentId) -> Point<Pixels> {
        self.opened(id).expect("open").track().bounds.get().center()
    }

    pub(crate) fn two_versions(&self, id: &SubagentId) -> bool {
        self.opened(id).is_some_and(|open| open.apart.is_some())
    }

    pub(crate) fn named(&self, name: &str) -> Option<SubagentId> {
        let row = self.rows.iter().rfind(|row| row.name() == name)?;
        Some(row.stored.info.id.clone())
    }

    pub(crate) fn row_focused(&self, id: &SubagentId, window: &Window) -> bool {
        let focus = self.row(id).and_then(|row| row.open.get());
        focus.is_some_and(|focus| focus.is_focused(window))
    }

    pub(crate) fn conversation_focused(&self, id: &SubagentId, window: &Window) -> bool {
        self.opened(id)
            .is_some_and(|open| open.focus.is_focused(window))
    }

    /// The second half of its row.
    pub(crate) fn told(&self, id: &SubagentId) -> String {
        self.row(id).expect("known").detail()
    }

    pub(crate) fn places(&self) -> [Option<&SubagentId>; 2] {
        [self.card.as_ref(), self.main.as_ref()]
    }

    /// Shows the other version, if there are two.
    pub(crate) fn turn_over(&mut self, id: &SubagentId) {
        if let Some(open) = self.opened_mut(id).filter(|open| open.apart.is_some()) {
            open.aside = !open.aside;
        }
    }

    /// Opens the first call with a diff and the first reasoning.
    pub(crate) fn unfold(&mut self, id: &SubagentId, cx: &mut App) {
        let Some(open) = self.opened_mut(id) else {
            return;
        };
        let diff = |item: &Item| {
            matches!(item, Item::Tool(used, _) if used.call.content.iter()
                .any(|content| matches!(content, bc_engine::ToolContent::Diff { .. })))
        };
        let thought = |item: &Item| matches!(item, Item::Thought(_));
        let track = &mut open.saved;
        let found = [
            track.items.iter().position(diff),
            track.items.iter().position(thought),
        ];
        for at in found.into_iter().flatten() {
            match &mut track.items[at] {
                Item::Tool(used, _) => used.open = true,
                Item::Thought(thought) => thought.toggle(cx),
                _ => {}
            }
            track.changed(at, cx);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::{CUT, Item, SubagentReplay, SubagentRequest, cuts, items, pieces};
    use bc_core::RunId;
    use bc_engine::{
        Place, StoredMessage, StoredPermission, StoredThought, StoredTool, SubagentId,
        SubagentMessage, ToolCall,
    };

    fn shown(items: &[Item]) -> Vec<String> {
        let one = |item: &Item| match item {
            Item::Text(text) => text.source.clone(),
            Item::Message(message) => format!("message {}", message.id),
            Item::Thought(thought) => format!("thought {}", thought.id),
            Item::Tool(used, _) => format!("tool {}", used.call.id),
            Item::Asked(asked) => format!("asked {}", asked.request.id),
            Item::Child(id) => format!("child {}", id.session),
            Item::Nothing => String::new(),
        };
        items.iter().map(one).collect()
    }

    #[test]
    fn a_saved_conversation_is_in_its_order() {
        let place = |at, order| Place { at, order };
        let tool = |id: &str, place| StoredTool {
            call: ToolCall {
                id: id.into(),
                ..ToolCall::default()
            },
            place,
        };
        let id = |name: &str| SubagentId::new("chat", name);
        let told = SubagentReplay {
            answer: "Zażółć gęślą".into(),
            messages: vec![StoredMessage {
                message: SubagentMessage {
                    id: "task".into(),
                    sent: false,
                    peer: None,
                    text: "Do it".into(),
                },
                place: place(0, 0),
            }],
            thoughts: vec![StoredThought {
                id: 0,
                text: "Hm".into(),
                place: place(0, 1),
            }],
            tools: vec![
                tool("read", place("Zażółć".len(), 3)),
                tool("spawn", place("Zażółć".len(), 2)),
            ],
        };
        let requests = vec![SubagentRequest {
            run: RunId(1),
            request: StoredPermission {
                id: 7,
                title: "Run".into(),
                choice: None,
                // Past the end: the text was cut short.
                place: place(1_000, 4),
                question: false,
            },
        }];
        let started = [
            (id("linked"), Some("spawn".into()), Some(0)),
            (id("seen"), None, Some("Zażółć".len())),
            (id("unplaced"), None, None),
        ];
        assert_eq!(
            shown(&items(told, requests, &started)),
            [
                "message task",
                "thought 0",
                "Zażółć",
                "child linked",
                "tool read",
                "child seen",
                " gęślą",
                "asked 7",
                "child unplaced",
            ]
        );
    }

    #[test]
    fn long_text_is_cut_only_between_paragraphs() {
        let long = "word ".repeat(CUT / 5 + 1);
        let whole = |text: &str| assert!(cuts(text).is_empty(), "{}", &text[long.len()..]);
        for next in [
            "- item\n",
            "* item\n",
            "1. item\n",
            "> quote\n",
            "  more\n",
            "[a]: b\n",
            "<p>html\n",
            "Wo",
            "",
        ] {
            whole(&format!("{long}\n\n{next}"));
        }
        // Not inside of a code block, also with another fence in it.
        whole(&format!("````\n{long}\n```\n\nstill code\n"));
        whole(&format!("~~~\n{long}\n```\n\nstill code\n"));
        for next in ["A paragraph", "**Bold**\n", "# Title\n", "```rust\n"] {
            let text = format!("{long}\n\n{next}");
            assert_eq!(cuts(&text), [long.len() + 2], "{next}");
        }
        let after = format!("```\n{long}\n```\n\nAfter it\n");
        assert_eq!(cuts(&after), [after.len() - "After it\n".len()]);
        // Nothing is lost.
        let text = format!("{long}\n\nŻółw\n\n{long}\n\nEnd of it\n");
        let pieces = pieces(&text);
        assert_eq!(pieces.len(), 3);
        assert_eq!(shown(&pieces).concat(), text);
        assert!(super::pieces(" \n\n ").is_empty());
    }
}
