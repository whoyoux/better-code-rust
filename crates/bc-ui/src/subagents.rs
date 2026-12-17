//! Only a summary of each child belongs in the parent transcript. Keep these
//! across timeline page eviction, keyed by both the chat and child sessions.
use super::*;
use crate::theme::{Palette, palette};
use bc_engine::{
    Millis, StoredSubagent, Subagent, SubagentActivity, SubagentId, SubagentState, store::now,
    subagent::ANSWER_END,
};
use bc_i18n::ui as t;
use gpui_kit::component::{
    Icon, Sizable as _,
    button::{Button, ButtonVariants as _},
    h_flex, v_flex,
};
use gpui_kit::{assets::IconName as Glyph, prelude::FluentBuilder as _};
use std::cell::OnceCell;

mod conversation;
mod panel;

use conversation::Conversation;
pub(super) use conversation::Side;

#[derive(Default)]
pub(super) struct Rows {
    rows: Vec<Row>,
    index: HashMap<SubagentId, usize>,
    // A replay can introduce a child with no local launch turn. Keep it at
    // the end of the saved conversation, not under each new prompt.
    boundary: Option<usize>,
    timer: Option<Task<()>>,
    /// The conversations that are shown, and those on the way back from them.
    open: Vec<Conversation>,
    /// The one in the right panel.
    card: Option<SubagentId>,
    /// The one in place of the chat.
    main: Option<SubagentId>,
    /// The panel of all of them is one of the tabs on the right side.
    list: bool,
    /// And it is in front of the others.
    list_front: bool,
    list_scroll: ScrollHandle,
}

struct Row {
    number: usize,
    stored: StoredSubagent,
    /// The last thing it did while this window watched.
    detail: Option<Detail>,
    /// The stored end of its answer is newer than the one here.
    replayed: bool,
    /// Where the conversation stood when it was started, if this window saw it.
    place: Option<Place>,
    /// The group that begins with it is folded.
    folded: bool,
    focus: OnceCell<FocusHandle>,
    /// Of the row itself, which opens its conversation.
    open: OnceCell<FocusHandle>,
    /// How much text it has said, if this window saw all of it.
    said: Option<usize>,
    /// How much its parent had said when it was started, if known.
    under: Option<usize>,
    /// Of its line in the panel.
    listed: OnceCell<FocusHandle>,
    /// Those that it started are hidden in the panel.
    closed: bool,
    /// When the user asked to stop it. Another try is possible after a while.
    stopping: Option<Millis>,
}

enum Detail {
    Thinking,
    Answer,
    Line(String),
}

/// One line without what would only mark it up.
fn line(text: &str) -> String {
    let text: String = text.trim().chars().take(ANSWER_END).collect();
    let text = text.replace("**", "").replace('`', "");
    let text = text.trim_matches(|c: char| c.is_whitespace() || matches!(c, '*' | '#' | '_' | '`'));
    text.split_whitespace().collect::<Vec<_>>().join(" ")
}

/// Adapters name some subagents by role or by path, as in T3 Code's
/// `formatSubagentDisplayTitle`: "Subagent: x" is x, "/root/a/fix_bug" is
/// "Fix bug".
fn display_name(title: &str) -> String {
    const PREFIX: &str = "subagent:";
    let title = line(title);
    let title = match title.get(..PREFIX.len()) {
        Some(start) if start.eq_ignore_ascii_case(PREFIX) => title[PREFIX.len()..].trim_start(),
        _ => &title,
    };
    let last = title.strip_prefix("/root/").and_then(|path| {
        let path = path.trim_end_matches('/');
        (!path.contains(' ')).then(|| path.rsplit('/').next().unwrap_or(path))
    });
    let Some(last) = last.filter(|last| !last.is_empty()) else {
        return title.to_owned();
    };
    let name = last.replace('_', " ");
    let mut letters = name.trim().chars();
    match letters.next() {
        Some(first) => first.to_uppercase().chain(letters).collect(),
        None => title.to_owned(),
    }
}

impl Row {
    fn new(number: usize, stored: StoredSubagent) -> Self {
        Self {
            number,
            stored,
            detail: None,
            replayed: false,
            place: None,
            folded: false,
            focus: OnceCell::new(),
            open: OnceCell::new(),
            said: None,
            under: None,
            listed: OnceCell::new(),
            closed: false,
            stopping: None,
        }
    }

    fn focus_open(&self, cx: &App) -> &FocusHandle {
        self.open.get_or_init(|| cx.focus_handle().tab_stop(true))
    }

    fn name(&self) -> String {
        let title = self.stored.info.title.as_deref().map(display_name);
        title
            .filter(|title| !title.is_empty())
            .unwrap_or_else(|| t::subagent_name(self.number))
    }

    /// What it does now, or what came of it.
    fn detail(&self) -> String {
        let info = &self.stored.info;
        let answer = || {
            let mut lines = self.stored.answer_end.lines().rev().map(line);
            lines.find(|line| !line.is_empty())
        };
        let did = || match &self.detail {
            Some(Detail::Line(text)) if !text.is_empty() => Some(text.clone()),
            _ => None,
        };
        let told = if info.state.working() {
            match self.detail {
                Some(Detail::Thinking) => Some(t::thinking().into()),
                Some(Detail::Answer) => answer(),
                _ => did(),
            }
        } else {
            info.error.as_deref().map(line).or_else(answer).or_else(did)
        };
        told.unwrap_or_else(|| line(info.description.as_deref().unwrap_or_default()))
    }

    fn duration(&self, at: Millis) -> String {
        let Some(start) = self.stored.started_at else {
            return String::new();
        };
        let seconds = self
            .stored
            .ended_at
            .unwrap_or(at)
            .saturating_sub(start)
            .max(0)
            / 1000;
        if seconds < 60 {
            t::subagent_seconds(seconds)
        } else {
            t::subagent_duration(seconds / 60, seconds % 60)
        }
    }

    /// The icon, color and name of its state.
    fn look(&self, chat: &Chat, p: &Palette) -> (Glyph, Hsla, &'static str) {
        let info = &self.stored.info;
        if let Some(waiting) = chat.waiting_child(&info.id) {
            return (Glyph::CircleAlert, p.warning_foreground, waiting);
        }
        match info.state {
            SubagentState::Running => (Glyph::LoaderCircle, p.accent, t::subagent_working()),
            SubagentState::Waiting => (
                Glyph::CircleAlert,
                p.warning_foreground,
                t::waiting_for_you(),
            ),
            SubagentState::Idle(Some(AgentOutcome::Completed)) => {
                (Glyph::CircleCheck, p.success_foreground, t::subagent_done())
            }
            SubagentState::Idle(Some(AgentOutcome::Failed)) => {
                (Glyph::X, p.error, t::problem_error())
            }
            SubagentState::Idle(Some(AgentOutcome::Cancelled)) => {
                (Glyph::Ban, p.text_muted, t::subagent_stopped())
            }
            SubagentState::Idle(None) => (Glyph::Circle, p.text_muted, t::subagent_idle()),
            SubagentState::Interrupted => (Glyph::Ban, p.text_muted, t::subagent_interrupted()),
            SubagentState::Unconfirmed => (Glyph::Circle, p.text_muted, t::subagent_unconfirmed()),
        }
    }

    /// A click or Enter opens the conversation beside the chat, with Cmd or
    /// Ctrl in place of it.
    fn render(
        &self,
        chat: &Chat,
        indent: bool,
        at: Millis,
        view: WeakEntity<Workspace>,
        cx: &App,
    ) -> AnyElement {
        let p = palette(cx);
        let info = &self.stored.info;
        let (icon, color, status) = self.look(chat, p);
        let key = chat.key;
        let open = {
            let id = info.id.clone();
            move |main: bool, window: &mut Window, cx: &mut App| {
                let _ = view.update(cx, |ws, cx| {
                    ws.open_subagent(key, id.clone(), main, window, cx);
                });
            }
        };
        let pressed = open.clone();
        let failed = info.state == SubagentState::Idle(Some(AgentOutcome::Failed));
        let shown = [&chat.subagents.card, &chat.subagents.main];
        let shown = shown.into_iter().flatten().any(|id| *id == info.id);
        h_flex()
            .id(("subagent-row", key * 10_000 + self.number))
            .role(Role::Button)
            .aria_label(format!("{}, {status}", self.name()))
            .track_focus(self.focus_open(cx))
            .w_full()
            .gap_2()
            .px_1()
            .py_1()
            .rounded(px(6.))
            .border_1()
            .border_color(gpui_kit::transparent_black())
            .text_sm()
            .text_color(p.text)
            .cursor_pointer()
            .hover(|s| s.bg(p.row_hover))
            .when(shown, |s| s.bg(p.row_hover))
            .focus_visible(|s| s.border_color(p.accent))
            .when(indent, |s| s.pl_3())
            .on_click(move |event, window, cx| {
                open(event.modifiers().secondary(cx), window, cx);
            })
            // GPUI takes Enter for a click only without modifiers.
            .on_key_down(move |event, window, cx| {
                let stroke = &event.keystroke;
                if stroke.key == "enter" && stroke.modifiers.secondary(cx) && !event.is_held {
                    cx.stop_propagation();
                    pressed(true, window, cx);
                }
            })
            .child(Icon::new(icon).small().text_color(color))
            .child(
                div()
                    .max_w(relative(0.30))
                    .truncate()
                    .font_weight(FontWeight::MEDIUM)
                    .child(self.name()),
            )
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .truncate()
                    .text_color(if failed { p.error } else { p.text_muted })
                    .child(self.detail()),
            )
            .child(
                div()
                    .flex_shrink_0()
                    .text_xs()
                    .text_color(p.secondary_label)
                    .child(self.duration(at)),
            )
            .child(
                div()
                    .flex_shrink_0()
                    .text_xs()
                    .text_color(color)
                    .child(status),
            )
            .into_any_element()
    }
}

impl Rows {
    fn insert(&mut self, stored: StoredSubagent) -> &mut Row {
        let at = self.rows.len();
        self.index.insert(stored.info.id.clone(), at);
        self.rows.push(Row::new(at + 1, stored));
        &mut self.rows[at]
    }

    /// The subagents of a saved conversation with this many turns. Those that
    /// the agent told of before the store answered keep what is newer.
    pub(super) fn restore(&mut self, rows: Vec<StoredSubagent>, turns: usize) {
        self.boundary = turns.checked_sub(1);
        self.index.clear();
        let live = std::mem::take(&mut self.rows);
        for stored in rows {
            self.insert(stored);
        }
        for row in live {
            let Some(known) = self.get_mut(&row.stored.info.id) else {
                let number = self.rows.len() + 1;
                self.index
                    .insert(row.stored.info.id.clone(), self.rows.len());
                let (said, under) = (None, None);
                self.rows.push(Row {
                    number,
                    said,
                    under,
                    ..row
                });
                continue;
            };
            known.stored.update(row.stored.info, now());
            if !row.stored.answer_end.is_empty() {
                known.stored.answer_end = row.stored.answer_end;
            }
            (known.detail, known.place, known.folded) = (row.detail, row.place, row.folded);
            known.listed = row.listed;
            (known.closed, known.stopping) = (row.closed, row.stopping);
        }
    }

    fn get_mut(&mut self, id: &SubagentId) -> Option<&mut Row> {
        self.rows.get_mut(*self.index.get(id)?)
    }

    pub(super) fn requester(&self, asked: &Asked) -> Option<String> {
        Some(self.rows[*self.index.get(asked.subagent.as_ref()?)?].name())
    }

    /// Whether it is new.
    fn update(&mut self, info: Subagent, at: Millis) -> bool {
        if let Some(row) = self.get_mut(&info.id) {
            if info.state.working() && !row.stored.info.state.working() {
                row.detail = None;
                row.stopping = None;
            }
            row.stored.update(info, at);
            return false;
        }
        let parent = info.parent.as_ref().and_then(|id| self.row(id));
        let under = parent.and_then(|parent| parent.said);
        let row = self.insert(StoredSubagent::new(info, at));
        (row.said, row.under) = (Some(0), under);
        true
    }

    pub(super) fn activity(&mut self, id: &SubagentId, activity: SubagentActivity) {
        let Some(row) = self.get_mut(id) else { return };
        row.detail = match activity {
            SubagentActivity::Tool(call) => Some(Detail::Line(line(&call.title))),
            SubagentActivity::Message(message) => Some(Detail::Line(line(&message.text))),
            SubagentActivity::Thought(..) => Some(Detail::Thinking),
            SubagentActivity::Text(text) => {
                // A pending replay read must not overwrite live output.
                row.replayed = false;
                row.said = row.said.map(|said| said + text.len());
                let tail = &mut row.stored.answer_end;
                tail.push_str(&text);
                if let Some((at, _)) = tail.char_indices().rev().nth(ANSWER_END) {
                    let cut = tail.ceil_char_boundary(at + 1);
                    tail.drain(..cut);
                }
                Some(Detail::Answer)
            }
        };
    }

    pub(super) fn replayed(&mut self, id: &SubagentId) {
        if let Some(row) = self.get_mut(id) {
            row.replayed = true;
            row.said = None;
        }
        self.read_again(id);
    }

    // SubagentReplayed is an invalidation, not another stream of chunks.
    // Read all changed tails once at Ready. Never replace a newer live row.
    pub(super) fn refresh(&self, chat: &Chat, engine: &EngineHandle, cx: &mut Context<Workspace>) {
        if !self.rows.iter().any(|r| r.replayed) {
            return;
        }
        let key = chat.key;
        let request = engine.subagents(chat.thread);
        cx.spawn(async move |this, cx| {
            let result = request.await;
            let _ = this.update(cx, |ws, cx| {
                let Some(chat) = ws.chats.iter_mut().find(|c| c.key == key) else {
                    return;
                };
                match result {
                    Ok(rows) => {
                        for stored in rows {
                            if let Some(row) = chat.subagents.get_mut(&stored.info.id)
                                && row.replayed
                            {
                                row.stored.answer_end = stored.answer_end;
                                row.replayed = false;
                            }
                        }
                    }
                    Err(error) => chat.error = Some(t::chat_not_loaded(error)),
                }
                cx.notify();
            });
        })
        .detach();
    }

    pub(super) fn disconnect(&mut self) {
        let at = now();
        for row in &mut self.rows {
            row.stored.info.can_stop = false;
            if row.stored.unfinished() {
                row.stored.info.state = SubagentState::Interrupted;
                row.stored.ended_at.get_or_insert(at);
            }
        }
        self.read_all_again();
    }

    /// The subagents that the main agent started in turn `ix`. Theirs belong
    /// to their own conversations.
    pub(super) fn group(&self, turn: &Turn, ix: usize) -> Groups<'_> {
        let rows = self.rows.iter().filter(|row| {
            let info = &row.stored.info;
            info.parent.is_none()
                && match info.run {
                    Some(run) => turn.run == Some(run),
                    None => self.boundary == Some(ix),
                }
        });
        Groups {
            rows: rows.collect(),
            groups: Vec::new(),
        }
    }

    /// Whether `of` is this subagent or works for it.
    fn within(&self, of: &SubagentId, id: &SubagentId) -> bool {
        let mut at = Some(of);
        // Never more steps than subagents, whatever the parents say.
        for _ in 0..=self.rows.len() {
            let Some(child) = at else { return false };
            if child == id {
                return true;
            }
            let row = self.index.get(child).map(|&row| &self.rows[row]);
            at = row.and_then(|row| row.stored.info.parent.as_ref());
        }
        false
    }
}

impl Chat {
    pub(super) fn announced(&mut self, info: Subagent, cx: &mut App) {
        let (id, run) = (info.id.clone(), info.run);
        let new = self.subagents.update(info, now());
        self.subagents.show_started(&id, cx);
        let boundary = self.subagents.boundary;
        let Some(row) = self.subagents.get_mut(&id) else {
            return;
        };
        let run = row.stored.info.run.or(run);
        let ix = match run {
            // The turn just sent may not know its run yet.
            Some(run) => {
                let unnamed = |turn: &&Turn| turn.run.is_none();
                let last = self.turns.len().checked_sub(1);
                let last = last.filter(|&ix| self.turns.get(ix).as_ref().is_some_and(unnamed));
                self.turns.number(run).or(last)
            }
            None => boundary,
        };
        let Some(ix) = ix else { return };
        // One started by a subagent does not interrupt the main agent's answer.
        if new
            && run.is_some()
            && row.stored.info.parent.is_none()
            && let Some(turn) = self.turns.get_mut(ix)
        {
            turn.run = turn.run.or(run);
            row.place = Some(turn.here());
            // What the agent says next comes after it.
            if turn
                .parts
                .last()
                .is_some_and(|part| part.start < turn.plain.len())
            {
                let part = Part::new(turn.plain.len(), "", cx);
                turn.parts.push(part);
            }
        }
        self.remeasure(ix, cx);
    }

    // A child can ask again during a later turn, or still have a request
    // open from an earlier one. Permission takes priority over questions.
    fn waiting_child(&self, id: &SubagentId) -> Option<&'static str> {
        let mut waiting = None;
        for ix in self.turns.waiting_turns() {
            let turn = self.turns.get(ix)?;
            for asked in &turn.permissions {
                if asked.waiting()
                    && asked
                        .subagent
                        .as_ref()
                        .is_some_and(|of| self.subagents.within(of, id))
                {
                    if !asked.question {
                        return Some(t::subagent_approval());
                    }
                    waiting = Some(t::subagent_reply());
                }
            }
        }
        waiting
    }
}

impl Workspace {
    pub(super) fn tick_subagents(&mut self, cx: &mut Context<Self>) {
        let chat = &mut self.chats[self.active];
        if chat.subagents.timer.is_some()
            || !chat
                .session
                .as_ref()
                .is_some_and(Session::subagents_working)
        {
            return;
        }
        let key = chat.key;
        chat.subagents.timer = Some(cx.spawn(async move |this, cx| {
            cx.background_executor()
                .timer(std::time::Duration::from_secs(1))
                .await;
            let _ = this.update(cx, |ws, cx| {
                if let Some(chat) = ws.chats.iter_mut().find(|c| c.key == key) {
                    chat.subagents.timer = None;
                    if ws.chats[ws.active].key == key {
                        cx.notify();
                    }
                }
            });
        }));
    }
}

/// The subagents of one turn. Those started with no answer in between are one
/// group, also when a request of the first came before the second.
pub(super) struct Groups<'a> {
    rows: Vec<&'a Row>,
    /// Indexes of rows; [`Piece::Subagents`] is an index into this.
    groups: Vec<Vec<usize>>,
}

impl Groups<'_> {
    /// What the turn shows, with the groups in place of the tool calls that
    /// started them.
    pub(super) fn pieces(&mut self, turn: &Turn) -> Vec<Piece> {
        if self.rows.is_empty() {
            return turn.pieces();
        }
        let tool = |row: &Row| {
            let id = row.stored.info.tool.as_ref()?;
            turn.tools.iter().position(|tool| tool.call.id == *id)
        };
        let launched: Vec<Option<usize>> = self.rows.iter().map(|row| tool(row)).collect();
        let mut places: Vec<Option<Place>> = (self.rows.iter().zip(&launched))
            .map(|(row, tool)| tool.map(|tool| turn.tools[tool].place).or(row.place))
            .collect();
        // The store does not keep the place of one without a tool call. It is
        // then with the one started before it, or else after it.
        for i in 1..places.len() {
            places[i] = places[i].or(places[i - 1]);
        }
        let first = places.iter().flatten().next().copied();
        let first = first.unwrap_or(Place { at: 0, order: 0 });
        let mut items: Vec<_> = (places.into_iter().enumerate())
            .map(|(i, place)| (place.unwrap_or(first), Piece::Subagents(i)))
            .collect();
        items.extend(
            turn.items().filter(
                |(_, piece)| !matches!(piece, Piece::Tool(i) if launched.contains(&Some(*i))),
            ),
        );
        let starts: Vec<usize> = turn.parts.iter().map(|part| part.start).collect();
        let mut pieces = sequence(&starts, turn.plain.len(), items);
        let mut open = false;
        pieces.retain_mut(|piece| match piece {
            Piece::Text(_) => {
                open = false;
                true
            }
            Piece::Subagents(row) => {
                if open && let Some(group) = self.groups.last_mut() {
                    group.push(*row);
                    return false;
                }
                self.groups.push(vec![*row]);
                *row = self.groups.len() - 1;
                open = true;
                true
            }
            _ => true,
        });
        pieces
    }

    pub(super) fn render(
        &self,
        index: usize,
        chat: &Chat,
        ix: usize,
        view: WeakEntity<Workspace>,
        cx: &App,
    ) -> AnyElement {
        let rows: Vec<&Row> = self.groups[index]
            .iter()
            .map(|&row| self.rows[row])
            .collect();
        let first = rows[0];
        let key = chat.key;
        let many = rows.len() > 1;
        let folded = many && first.folded;
        let at = now();
        let p = palette(cx);
        let open_view = view.clone();
        v_flex()
            .w_full()
            .gap_1()
            .when(many, |s| {
                let id = first.stored.info.id.clone();
                let button = Button::new(("subagents", (key * 1_000 + ix) * 1_000 + first.number))
                    .ghost()
                    .small()
                    .track_focus(first.focus.get_or_init(|| cx.focus_handle()))
                    .icon(if folded {
                        Glyph::ChevronRight
                    } else {
                        Glyph::ChevronDown
                    })
                    .label(t::subagents_started(rows.len() as u64))
                    .on_click(move |_, _, cx| {
                        let _ = view.update(cx, |ws, cx| {
                            if let Some(chat) = ws.chats.iter_mut().find(|c| c.key == key)
                                && let Some(row) = chat.subagents.get_mut(&id)
                            {
                                row.folded = !row.folded;
                                chat.remeasure(ix, cx);
                                cx.notify();
                            }
                        });
                    });
                s.child(h_flex().gap_2().child(button).when(folded, |s| {
                    s.when_some(
                        rows.iter()
                            .find_map(|r| chat.waiting_child(&r.stored.info.id)),
                        |s, text| {
                            s.child(div().text_xs().text_color(p.warning_foreground).child(text))
                        },
                    )
                }))
            })
            .when(!folded, |s| {
                let view = open_view;
                s.children((rows.iter()).map(|row| row.render(chat, many, at, view.clone(), cx)))
            })
            .into_any_element()
    }
}

#[cfg(feature = "visual-test")]
impl Groups<'_> {
    /// The names and states in each group, after [`Self::pieces`].
    pub(super) fn listed(&self) -> Vec<Vec<(String, SubagentState)>> {
        let row = |&row: &usize| (self.rows[row].name(), self.rows[row].stored.info.state);
        let groups = self.groups.iter();
        groups
            .map(|group| group.iter().map(row).collect())
            .collect()
    }

    pub(super) fn first_focused(&self, window: &Window) -> bool {
        let focus = self.rows.first().and_then(|row| row.focus.get());
        focus.is_some_and(|focus| focus.is_focused(window))
    }

    pub(super) fn first_folded(&self) -> bool {
        self.rows.first().is_some_and(|row| row.folded)
    }
}

#[cfg(test)]
mod tests {
    // Not all of it: GPUI has a `test` of its own.
    use super::{
        ANSWER_END, AgentOutcome, Piece, Place, Row, Rows, StoredSubagent, Subagent,
        SubagentActivity, SubagentId, SubagentState, ToolCall, Turn, Used, display_name, t,
    };
    use bc_core::RunId;

    fn id(name: &str) -> SubagentId {
        SubagentId::new("chat", name)
    }

    fn child(
        name: &str,
        parent: Option<&str>,
        run: Option<u128>,
        state: SubagentState,
    ) -> Subagent {
        Subagent {
            id: id(name),
            parent: parent.map(id),
            run: run.map(RunId),
            tool: None,
            title: Some(name.into()),
            description: Some("Its role".into()),
            model: None,
            effort: None,
            state,
            error: None,
            can_stop: false,
        }
    }

    fn turn(run: u128, tools: &[(&str, usize)]) -> Turn {
        let tools = tools.iter().enumerate().map(|(order, (id, at))| {
            let call = ToolCall {
                id: (*id).into(),
                ..ToolCall::default()
            };
            let order = order as u32;
            Used::new(call, Place { at: *at, order })
        });
        Turn {
            run: Some(RunId(run)),
            tools: tools.collect(),
            ..Turn::default()
        }
    }

    fn shown(rows: &Rows, turn: &Turn, ix: usize) -> (Vec<Piece>, Vec<Vec<String>>) {
        let mut groups = rows.group(turn, ix);
        let pieces = groups.pieces(turn);
        let name = |&row: &usize| groups.rows[row].name();
        let names = groups.groups.iter();
        let names = names
            .map(|group| group.iter().map(name).collect())
            .collect();
        (pieces, names)
    }

    const RUNNING: SubagentState = SubagentState::Running;
    const DONE: SubagentState = SubagentState::Idle(Some(AgentOutcome::Completed));

    #[test]
    fn names_are_short_and_plain() {
        for (title, name) in [
            ("Fix the bug", "Fix the bug"),
            ("Subagent: Fix\nthe bug", "Fix the bug"),
            ("/root/reviewer/fix_the_bug/", "Fix the bug"),
            ("/root/żółty", "Żółty"),
            ("/root/", "/root/"),
            ("/root/a file/b", "/root/a file/b"),
            ("ąąąąąąąąąą", "ąąąąąąąąąą"),
        ] {
            assert_eq!(display_name(title), name);
        }
        let mut unnamed = child("a", None, None, RUNNING);
        unnamed.title = Some("  ".into());
        let row = Row::new(3, StoredSubagent::new(unnamed, 0));
        assert_eq!(row.name(), t::subagent_name(3));
    }

    #[test]
    fn a_group_takes_the_place_of_the_calls_that_started_it() {
        let mut rows = Rows::default();
        for (name, tool) in [("a", Some("1")), ("b", None), ("c", Some("3"))] {
            let mut info = child(name, None, Some(1), RUNNING);
            info.tool = tool.map(Into::into);
            assert!(rows.update(info, 0));
        }
        rows.get_mut(&id("b")).unwrap().place = Some(Place { at: 0, order: 1 });
        // Of another turn, and of a subagent: not in this group.
        rows.update(child("later", None, Some(2), RUNNING), 0);
        rows.update(child("nested", Some("a"), Some(1), RUNNING), 0);
        let first = turn(1, &[("0", 0), ("1", 0), ("2", 0), ("3", 0)]);
        let (pieces, names) = shown(&rows, &first, 0);
        // `b` was placed before the second call. Other calls stay.
        assert_eq!(
            pieces,
            [Piece::Tool(0), Piece::Subagents(0), Piece::Tool(2)]
        );
        assert_eq!(names.len(), 1);
        assert_eq!(names[0].len(), 3);
        // The same id of a call in another turn is another call.
        let (pieces, names) = shown(&rows, &turn(2, &[("1", 0)]), 1);
        assert_eq!(pieces, [Piece::Subagents(0), Piece::Tool(0)]);
        assert_eq!(names, [["later"]]);
        let (pieces, names) = shown(&rows, &turn(3, &[("1", 0)]), 2);
        assert_eq!((pieces, names.len()), (vec![Piece::Tool(0)], 0));
    }

    #[test]
    fn after_a_restart_one_call_places_the_whole_group() {
        for with_call in ["a", "b", "c"] {
            let mut rows = Rows::default();
            let stored = ["a", "b", "c"].map(|name| {
                let mut info = child(name, None, Some(1), DONE);
                info.tool = (name == with_call).then(|| "2".into());
                StoredSubagent::new(info, 0)
            });
            rows.restore(stored.into(), 1);
            let (pieces, names) = shown(&rows, &turn(1, &[("1", 0), ("2", 4)]), 0);
            assert_eq!(pieces, [Piece::Tool(0), Piece::Subagents(0)]);
            assert_eq!(names, [["a", "b", "c"]]);
        }
    }

    #[test]
    fn work_from_a_loaded_conversation_stays_at_its_end() {
        let mut rows = Rows::default();
        rows.restore(Vec::new(), 2);
        rows.update(child("a", None, None, SubagentState::Unconfirmed), 0);
        assert_eq!(shown(&rows, &turn(2, &[]), 1).1, [["a"]]);
        for ix in [0, 2] {
            assert!(shown(&rows, &turn(9, &[]), ix).1.is_empty());
        }
    }

    #[test]
    fn restoring_keeps_what_the_agent_said_meanwhile() {
        let mut rows = Rows::default();
        rows.update(child("b", None, None, RUNNING), 5);
        rows.activity(&id("b"), SubagentActivity::Text("new".into()));
        rows.update(child("c", None, Some(2), RUNNING), 5);
        let stored = ["a", "b"].map(|name| {
            let mut stored = StoredSubagent::new(child(name, None, Some(1), DONE), 1);
            stored.answer_end = "old".into();
            stored
        });
        rows.restore(stored.into(), 1);
        let names: Vec<_> = rows
            .rows
            .iter()
            .map(|row| (row.number, row.name()))
            .collect();
        assert_eq!(names, [(1, "a".into()), (2, "b".into()), (3, "c".into())]);
        let b = rows.get_mut(&id("b")).unwrap();
        assert_eq!(
            (b.stored.info.run, b.stored.info.state),
            (Some(RunId(1)), RUNNING)
        );
        assert_eq!(b.detail(), "new");
        assert_eq!(
            rows.get_mut(&id("c")).unwrap().stored.info.run,
            Some(RunId(2))
        );
    }

    #[test]
    fn a_row_tells_the_work_and_then_the_result() {
        let mut rows = Rows::default();
        let a = id("a");
        rows.update(child("a", None, Some(1), RUNNING), 1_000);
        let detail = |rows: &Rows| rows.rows[0].detail();
        assert_eq!(detail(&rows), "Its role");
        rows.activity(&a, SubagentActivity::Thought(0, "Hm".into()));
        assert_eq!(detail(&rows), t::thinking());
        rows.activity(
            &a,
            SubagentActivity::Text("First\n\n**All** `done`\n".into()),
        );
        assert_eq!(detail(&rows), "All done");
        let call = ToolCall {
            title: "cargo\ntest".into(),
            ..ToolCall::default()
        };
        rows.activity(&a, SubagentActivity::Tool(call));
        assert_eq!(detail(&rows), "cargo test");
        rows.update(child("a", None, Some(1), DONE), 63_000);
        assert_eq!(detail(&rows), "All done");
        assert_eq!(rows.rows[0].duration(900_000), t::subagent_duration(1, 2));
        // New work does not show the old answer.
        rows.update(child("a", None, Some(1), RUNNING), 70_000);
        assert_eq!(detail(&rows), "Its role");
        assert_eq!(rows.rows[0].duration(72_500), t::subagent_seconds(2));
        let mut failed = child(
            "a",
            None,
            Some(1),
            SubagentState::Idle(Some(AgentOutcome::Failed)),
        );
        failed.error = Some("No model".into());
        rows.update(failed, 73_000);
        assert_eq!(detail(&rows), "No model");
        // Only the end of a long answer is kept, also in wide letters.
        rows.replayed(&a);
        rows.activity(&a, SubagentActivity::Text("ż".repeat(5_000)));
        assert!(!rows.rows[0].replayed);
        let kept = rows.rows[0].stored.answer_end.chars().count();
        assert!((ANSWER_END..=ANSWER_END + 1).contains(&kept), "{kept}");
    }

    #[test]
    fn a_lost_agent_leaves_nothing_at_work() {
        let mut rows = Rows::default();
        rows.update(child("a", None, Some(1), RUNNING), 1);
        rows.update(child("b", None, Some(1), DONE), 1);
        rows.disconnect();
        let states: Vec<_> = rows.rows.iter().map(|row| row.stored.info.state).collect();
        assert_eq!(states, [SubagentState::Interrupted, DONE]);
        assert!(rows.rows[0].stored.ended_at.is_some());
    }

    #[test]
    fn a_request_concerns_everyone_above_who_asks() {
        let mut rows = Rows::default();
        rows.update(child("a", None, Some(1), RUNNING), 0);
        rows.update(child("a1", Some("a"), Some(1), RUNNING), 0);
        rows.update(child("b", None, Some(1), RUNNING), 0);
        assert!(rows.within(&id("a1"), &id("a")) && rows.within(&id("a"), &id("a")));
        assert!(!rows.within(&id("a1"), &id("b")) && !rows.within(&id("a"), &id("a1")));
    }
}
