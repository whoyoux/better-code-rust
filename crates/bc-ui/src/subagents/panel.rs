//! The panel of all the subagents of a conversation (THR-22c): a tree with the
//! subagents that each one started, a summary of their states, what each does
//! or answered, how long it took, and Stop where the agent lets the user stop
//! that one subagent and nothing else.
//!
//! The layout follows `ThreadSubagentsPanel.tsx` of T3 Code (e9c1dd5, MIT
//! licence); no code was taken from it. Rows come from [`Rows`], the same ones
//! as in the transcript, so the panel never has a state of its own about work.
use super::*;
use gpui_kit::component::Disableable as _;

/// How deep the tree is drawn: roots, what they started, and the rest.
const LEVELS: usize = 3;
/// What a level moves a row to the right.
const STEP: f32 = 14.;
/// Time after which Stop can be tried again if the agent has not ended it.
const STOPPING: Millis = 10_000;

/// A line of the tree.
#[derive(Debug, PartialEq, Eq)]
struct Node {
    id: SubagentId,
    /// Under how many others, however deep the tree is drawn.
    depth: usize,
    /// How many it started itself.
    kids: usize,
    closed: bool,
}

impl Node {
    /// How far the line is moved: no further than the last level.
    fn indent(&self) -> usize {
        self.depth.min(LEVELS - 1)
    }
}

/// The states that the summary tells apart, in its order.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
struct Counts {
    working: u64,
    waiting: u64,
    done: u64,
    stopped: u64,
    failed: u64,
    interrupted: u64,
    idle: u64,
    unknown: u64,
}

impl Counts {
    /// "2 working · 1 done", only what there is.
    fn text(&self) -> String {
        let parts = [
            (self.working, t::subagents_working as fn(u64) -> String),
            (self.waiting, t::subagents_waiting),
            (self.done, t::subagents_done),
            (self.stopped, t::subagents_stopped),
            (self.failed, t::subagents_failed),
            (self.interrupted, t::subagents_interrupted),
            (self.idle, t::subagents_idle),
            (self.unknown, t::subagents_unknown),
        ];
        let parts: Vec<_> = (parts.into_iter())
            .filter(|(count, _)| *count > 0)
            .map(|(count, text)| text(count))
            .collect();
        parts.join(" · ")
    }
}

impl Row {
    /// Whether Stop is offered: the agent said that it can stop this one, in a
    /// session that is open now, and it has not just been asked to.
    fn may_stop(&self, session: Option<&str>) -> bool {
        let info = &self.stored.info;
        session == Some(info.id.chat.as_ref()) && info.can_stop && info.state.working()
    }

    fn stoppable(&self, session: Option<&str>, at: Millis) -> bool {
        self.may_stop(session) && !self.stopping_now(at)
    }

    fn stopping_now(&self, at: Millis) -> bool {
        self.stopping
            .is_some_and(|since| at.saturating_sub(since) < STOPPING)
    }

    fn listed_focus(&self, cx: &App) -> &FocusHandle {
        self.listed.get_or_init(|| cx.focus_handle().tab_stop(true))
    }
}

impl Rows {
    /// The lines of the tree: whoever the agent says started a subagent is
    /// above it, in the order that they were announced. Those that nobody
    /// knows of, or that are in a cycle, are at the top.
    fn tree(&self) -> Vec<Node> {
        let mut kids = vec![Vec::new(); self.rows.len()];
        let mut roots = Vec::new();
        for (ix, row) in self.rows.iter().enumerate() {
            let parent = row.stored.info.parent.as_ref();
            match parent.and_then(|parent| self.index.get(parent)) {
                Some(&parent) if parent != ix => kids[parent].push(ix),
                _ => roots.push(ix),
            }
        }
        let mut seen = vec![false; self.rows.len()];
        let mut nodes = Vec::new();
        // Depth is controlled by the adapter. Keep the stack off the call stack,
        // and mark hidden descendants too so they never reappear as roots.
        let mut stack = Vec::new();
        for root in roots.into_iter().chain(0..self.rows.len()) {
            stack.push((root, 0, false));
            while let Some((ix, depth, hidden)) = stack.pop() {
                if std::mem::replace(&mut seen[ix], true) {
                    continue;
                }
                let row = &self.rows[ix];
                if !hidden {
                    nodes.push(Node {
                        id: row.stored.info.id.clone(),
                        depth,
                        kids: kids[ix].len(),
                        closed: row.closed,
                    });
                }
                for &child in kids[ix].iter().rev() {
                    stack.push((child, depth + 1, hidden || row.closed));
                }
            }
        }
        nodes
    }

    /// How many are in each state. `waiting` tells those that wait for the
    /// user, whoever they or their subagents wait for.
    fn counts(&self, waiting: impl Fn(&SubagentId) -> bool) -> Counts {
        let mut counts = Counts::default();
        for row in &self.rows {
            let info = &row.stored.info;
            let count = if waiting(&info.id) || info.state == SubagentState::Waiting {
                &mut counts.waiting
            } else {
                match info.state {
                    SubagentState::Running => &mut counts.working,
                    SubagentState::Idle(Some(AgentOutcome::Completed)) => &mut counts.done,
                    SubagentState::Idle(Some(AgentOutcome::Cancelled)) => &mut counts.stopped,
                    SubagentState::Idle(Some(AgentOutcome::Failed)) => &mut counts.failed,
                    SubagentState::Interrupted => &mut counts.interrupted,
                    SubagentState::Unconfirmed => &mut counts.unknown,
                    _ => &mut counts.idle,
                }
            };
            *count += 1;
        }
        counts
    }

    /// The panel is in front of the card and the files, or alone.
    fn listing(&self, files: bool) -> bool {
        self.list && (self.list_front || self.card.is_none() && !files)
    }

    fn show_list(&mut self) {
        (self.list, self.list_front) = (true, true);
    }

    fn hide_list(&mut self) {
        (self.list, self.list_front) = (false, false);
    }

    fn toggle_closed(&mut self, id: &SubagentId) {
        if let Some(row) = self.get_mut(id) {
            row.closed = !row.closed;
        }
    }

    /// The line that has the keyboard, among the lines shown.
    fn listed_at(&self, nodes: &[Node], window: &Window) -> Option<usize> {
        nodes.iter().position(|node| {
            let row = self.row(&node.id);
            row.and_then(|row| row.listed.get())
                .is_some_and(|focus| focus.is_focused(window))
        })
    }

    fn focus_listed(&self, nodes: &[Node], at: usize, window: &mut Window, cx: &mut App) {
        if let Some(row) = nodes.get(at).and_then(|n| self.row(&n.id)) {
            self.list_scroll.scroll_to_item(at);
            row.listed_focus(cx).focus(window, cx);
        }
    }

    fn asked_to_stop(&mut self, id: &SubagentId, at: Millis) {
        if let Some(row) = self.get_mut(id) {
            row.stopping = Some(at);
        }
    }
}

impl Chat {
    // A resumed chat can include rows from several ACP sessions. A child
    // session name alone is not unique, even within this chat.
    fn live_subagent_session(&self) -> Option<&str> {
        self.session.as_ref().filter(|s| s.ready() && !s.closed())?;
        self.agent_session.as_deref()
    }
}

impl Workspace {
    /// Whether the panel is what the right side shows now.
    pub(crate) fn listing(&self) -> bool {
        !self.settings_open
            && !self.device.is_open()
            && self.chats[self.active].subagents.listing(self.files_open)
    }

    /// Whether there is anything to list.
    pub(crate) fn has_subagents(&self) -> bool {
        !self.chats[self.active].subagents.rows.is_empty()
    }

    pub(crate) fn toggle_subagent_list(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.listing() {
            return self.close_subagent_list(window, cx);
        }
        self.show_subagent_list(window, cx);
    }

    pub(super) fn show_subagent_list(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.device.close();
        let rows = &mut self.chats[self.active].subagents;
        rows.show_list();
        let nodes = rows.tree();
        let at = nodes
            .iter()
            .position(|node| Some(&node.id) == rows.card.as_ref())
            .unwrap_or_default();
        rows.focus_listed(&nodes, at, window, cx);
        cx.notify();
    }

    pub(crate) fn close_subagent_list(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.chats[self.active].subagents.hide_list();
        self.focus_main(window, cx);
        cx.notify();
    }

    /// Stops this subagent and not the others, if the agent allows it now.
    /// Whatever the panel showed, the row decides at the moment of the click.
    pub(crate) fn stop_subagent(&mut self, key: usize, id: &SubagentId, cx: &mut Context<Self>) {
        let chat = &mut self.chats[self.active];
        if chat.key != key {
            return;
        }
        let Some(session) = chat.session.as_ref() else {
            return;
        };
        let Some(row) = chat.subagents.row(id) else {
            return;
        };
        let at = now();
        if !row.stoppable(chat.live_subagent_session(), at) {
            return;
        }
        match session.stop_subagent(id.clone()) {
            Ok(()) => chat.subagents.asked_to_stop(id, at),
            Err(error) => {
                self.warning = Some(t::subagent_stop_failed(row.name(), format!("{error:#}")));
            }
        }
        cx.notify();
    }

    fn list_key(&mut self, event: &KeyDownEvent, window: &mut Window, cx: &mut Context<Self>) {
        let stroke = &event.keystroke;
        if stroke.modifiers.modified() {
            return;
        }
        let key = &*stroke.key;
        if key == "escape" {
            cx.stop_propagation();
            return self.close_subagent_list(window, cx);
        }
        let rows = &mut self.chats[self.active].subagents;
        let nodes = rows.tree();
        let Some(at) = rows.listed_at(&nodes, window) else {
            return;
        };
        let node = &nodes[at];
        let parent = rows
            .row(&node.id)
            .and_then(|row| row.stored.info.parent.as_ref());
        let next = match key {
            "down" => Some(at + 1),
            "up" => at.checked_sub(1),
            "home" => Some(0),
            "end" => Some(nodes.len() - 1),
            // The first of those that it started is the next line.
            "right" if node.kids > 0 && !node.closed => Some(at + 1),
            "left" if node.kids == 0 || node.closed => {
                parent.and_then(|parent| nodes.iter().position(|n| n.id == *parent))
            }
            "right" | "left" => None,
            _ => return,
        };
        cx.stop_propagation();
        // Right opens a closed line, left closes an open one.
        let fold = match key {
            "right" => node.kids > 0 && node.closed,
            "left" => node.kids > 0 && !node.closed,
            _ => false,
        };
        match next {
            _ if fold => rows.toggle_closed(&node.id),
            Some(next) => rows.focus_listed(&nodes, next, window, cx),
            None => {}
        }
        cx.notify();
    }

    /// What is on the right side when the panel is in front.
    pub(crate) fn subagent_list(&self, cx: &Context<Self>) -> AnyElement {
        let p = palette(cx);
        let chat = &self.chats[self.active];
        let rows = &chat.subagents;
        let key = chat.key;
        let at = now();
        let nodes = rows.tree();
        let summary = rows.counts(|id| chat.waiting_child(id).is_some()).text();
        let header = h_flex()
            .h(px(48.))
            .flex_shrink_0()
            .pl_3()
            .pr_2()
            .gap_2()
            .border_b_1()
            .border_color(p.border)
            .text_sm()
            .child(Icon::new(Glyph::ListTree).small().text_color(p.text_muted))
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .truncate()
                    .font_weight(FontWeight::MEDIUM)
                    .child(t::subagents_panel()),
            )
            .child(
                Button::new("subagents-close")
                    .ghost()
                    .xsmall()
                    .icon(Icon::new(Glyph::X))
                    .tooltip(t::close())
                    .on_click(cx.listener(|this, _, window, cx| {
                        this.close_subagent_list(window, cx);
                    })),
            );
        let lines = nodes
            .iter()
            .filter_map(|node| Some(self.list_line(chat, rows.row(&node.id)?, node, at, cx)));
        let body = v_flex()
            .id("subagents-tree")
            .flex_1()
            .min_h_0()
            .w_full()
            .overflow_y_scroll()
            .track_scroll(&rows.list_scroll)
            .p_1()
            .gap_px()
            .on_key_down(cx.listener(|this, event, window, cx| {
                this.list_key(event, window, cx);
            }))
            .children(lines)
            .when(nodes.is_empty(), |s| {
                s.child(
                    div()
                        .p_3()
                        .text_sm()
                        .text_color(p.text_muted)
                        .child(t::subagents_panel_none()),
                )
            });
        v_flex()
            .id(("subagents-panel", key))
            .size_full()
            .border_l_1()
            .border_color(p.border)
            .bg(p.canvas)
            .child(header)
            .when(!summary.is_empty(), |s| {
                s.child(
                    div()
                        .id("subagents-summary")
                        .flex_shrink_0()
                        .px_3()
                        .py_1p5()
                        .border_b_1()
                        .border_color(p.border)
                        .text_xs()
                        .text_color(p.text_muted)
                        .child(summary),
                )
            })
            .child(body)
            .into_any_element()
    }

    /// One line of the tree: what it is, what it does or answered, how long,
    /// and Stop. The fold button, the line that opens it and Stop are
    /// separate, so that none of them acts for another.
    fn list_line(
        &self,
        chat: &Chat,
        row: &Row,
        node: &Node,
        at: Millis,
        cx: &Context<Self>,
    ) -> AnyElement {
        let p = palette(cx);
        let info = &row.stored.info;
        let (icon, color, status) = row.look(chat, p);
        let key = chat.key;
        let number = key * 10_000 + row.number;
        let name = row.name();
        let failed = info.state == SubagentState::Idle(Some(AgentOutcome::Failed));
        let shown = [&chat.subagents.card, &chat.subagents.main];
        let shown = shown.into_iter().flatten().any(|id| *id == info.id);
        let stopping = row.stopping_now(at);
        let id = info.id.clone();
        let (open, pressed) = {
            let view = cx.weak_entity();
            let open = move |main: bool, window: &mut Window, cx: &mut App| {
                let _ = view.update(cx, |ws, cx| {
                    ws.open_subagent(key, id.clone(), main, window, cx);
                });
            };
            (open.clone(), open)
        };
        let fold = (node.kids > 0).then(|| {
            let of = info.id.clone();
            let label = match node.closed {
                true => t::subagent_unfold(&name),
                false => t::subagent_fold(&name),
            };
            Button::new(("subagent-fold", number))
                .ghost()
                .xsmall()
                .icon(Icon::new(match node.closed {
                    true => Glyph::ChevronRight,
                    false => Glyph::ChevronDown,
                }))
                .aria_expanded(!node.closed)
                .tooltip(label)
                .on_click(cx.listener(move |this, _, _, cx| {
                    if this.chats[this.active].key != key {
                        return;
                    }
                    this.chats[this.active].subagents.toggle_closed(&of);
                    cx.notify();
                }))
        });
        let line = v_flex()
            .id(("subagent-line", number))
            .role(Role::Button)
            .aria_label(format!("{name}, {status}"))
            .track_focus(row.listed_focus(cx))
            .flex_1()
            .min_w_0()
            .gap_px()
            .px_1p5()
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
            .child(
                h_flex()
                    .gap_2()
                    .child(Icon::new(icon).small().text_color(color))
                    .child(
                        div()
                            .min_w_0()
                            .truncate()
                            .font_weight(FontWeight::MEDIUM)
                            .child(name.clone()),
                    )
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .truncate()
                            .text_xs()
                            .text_color(color)
                            .child(status),
                    )
                    .child(
                        div()
                            .flex_shrink_0()
                            .text_xs()
                            .text_color(p.secondary_label)
                            .child(row.duration(at)),
                    ),
            )
            .child(
                div()
                    .w_full()
                    .truncate()
                    .text_xs()
                    .text_color(if failed { p.error } else { p.text_muted })
                    .child(row.detail()),
            );
        let stop = row.may_stop(chat.live_subagent_session()).then(|| {
            let id = info.id.clone();
            let focus = row.listed_focus(cx).clone();
            Button::new(("subagent-stop", number))
                .ghost()
                .xsmall()
                .icon(Icon::new(Glyph::Square))
                .tooltip(match stopping {
                    true => t::subagent_stopping().to_owned(),
                    false => t::subagent_stop_named(&name),
                })
                .disabled(stopping)
                .on_click(cx.listener(move |ws, _, window, cx| {
                    // The button disappears once the adapter reports the result.
                    focus.focus(window, cx);
                    ws.stop_subagent(key, &id, cx);
                }))
        });
        h_flex()
            .w_full()
            .flex_shrink_0()
            .items_start()
            .gap_0p5()
            .pl(px(STEP * node.indent() as f32))
            .child(
                div()
                    .flex_shrink_0()
                    .w(px(24.))
                    .h(px(32.))
                    .flex()
                    .items_center()
                    .justify_center()
                    .children(fold),
            )
            .child(line)
            .child(
                div()
                    .flex_shrink_0()
                    .w(px(24.))
                    .h(px(32.))
                    .flex()
                    .items_center()
                    .justify_center()
                    .children(stop),
            )
            .into_any_element()
    }
}

#[cfg(feature = "visual-test")]
impl Rows {
    /// The name and indent of each line that the panel shows.
    pub(crate) fn outline(&self) -> Vec<(String, usize)> {
        let name = |node: &Node| (self.row(&node.id).map(Row::name), node.indent());
        let nodes = self.tree();
        let lines = nodes.iter().map(name);
        lines
            .map(|(name, at)| (name.unwrap_or_default(), at))
            .collect()
    }

    /// How many lines are under each indent, whatever the tree's depth.
    pub(crate) fn levels(&self) -> Vec<usize> {
        let mut levels = vec![0; LEVELS];
        for node in self.tree() {
            levels[node.indent()] += 1;
        }
        levels
    }

    pub(crate) fn summary(&self, chat: &Chat) -> String {
        self.counts(|id| chat.waiting_child(id).is_some()).text()
    }

    /// Those that have a Stop button now.
    pub(crate) fn stops(&self, chat: &Chat) -> Vec<String> {
        let session = chat.live_subagent_session();
        let at = now();
        let stops = self.rows.iter().filter(|row| row.stoppable(session, at));
        stops.map(Row::name).collect()
    }

    pub(crate) fn state_named(&self, name: &str) -> Option<SubagentState> {
        let row = self.rows.iter().rfind(|row| row.name() == name)?;
        Some(row.stored.info.state)
    }

    /// Whether the keyboard is at this line of the panel.
    pub(crate) fn line_focused(&self, name: &str, window: &Window) -> bool {
        let row = self.rows.iter().rfind(|row| row.name() == name);
        let focus = row.and_then(|row| row.listed.get());
        focus.is_some_and(|focus| focus.is_focused(window))
    }

    pub(crate) fn closed(&self, name: &str) -> bool {
        let row = self.rows.iter().rfind(|row| row.name() == name);
        row.is_some_and(|row| row.closed)
    }
}

#[cfg(test)]
mod tests {
    // Not all of it: GPUI has a `test` of its own.
    use super::{AgentOutcome, Counts, Node, Rows, STOPPING, Subagent, SubagentId, SubagentState};
    use bc_core::RunId;

    fn id(name: &str) -> SubagentId {
        SubagentId::new("chat", name)
    }

    fn info(name: &str, parent: Option<&str>, state: SubagentState) -> Subagent {
        Subagent {
            id: id(name),
            parent: parent.map(id),
            run: Some(RunId(1)),
            tool: None,
            title: Some(name.into()),
            description: None,
            model: None,
            effort: None,
            state,
            error: None,
            can_stop: false,
        }
    }

    const RUNNING: SubagentState = SubagentState::Running;
    const DONE: SubagentState = SubagentState::Idle(Some(AgentOutcome::Completed));

    fn names(rows: &Rows) -> Vec<(String, usize)> {
        let nodes = rows.tree();
        let name = |node: &Node| (rows.row(&node.id).unwrap().name(), node.depth);
        nodes.iter().map(name).collect()
    }

    #[test]
    fn the_tree_puts_each_below_who_started_it() {
        let mut rows = Rows::default();
        for (name, parent) in [
            ("a", None),
            ("b", None),
            ("a1", Some("a")),
            ("a1x", Some("a1")),
            ("a2", Some("a")),
            ("b1", Some("b")),
            // Announced before the one that started it.
            ("late", Some("later")),
            ("later", None),
        ] {
            rows.update(info(name, parent, RUNNING), 0);
        }
        let names = names(&rows);
        let expected = [
            ("a", 0),
            ("a1", 1),
            ("a1x", 2),
            ("a2", 1),
            ("b", 0),
            ("b1", 1),
            ("later", 0),
            ("late", 1),
        ];
        let expected: Vec<_> = expected.map(|(n, d)| (n.to_owned(), d)).into();
        assert_eq!(names, expected);
    }

    #[test]
    fn lines_are_moved_for_three_levels_only() {
        let mut rows = Rows::default();
        let chain = ["a", "b", "c", "d", "e"];
        for (at, name) in chain.into_iter().enumerate() {
            let parent = at.checked_sub(1).map(|at| chain[at]);
            rows.update(info(name, parent, RUNNING), 0);
        }
        let nodes = rows.tree();
        let moved: Vec<_> = nodes.iter().map(Node::indent).collect();
        assert_eq!(moved, [0, 1, 2, 2, 2]);
        assert_eq!(nodes[4].depth, 4);
    }

    #[test]
    fn closing_hides_everything_below() {
        let mut rows = Rows::default();
        for (name, parent) in [("a", None), ("b", Some("a")), ("c", Some("b")), ("d", None)] {
            rows.update(info(name, parent, RUNNING), 0);
        }
        assert_eq!(rows.tree().len(), 4);
        rows.toggle_closed(&id("a"));
        let tree = rows.tree();
        let shown: Vec<_> = tree.iter().map(|n| n.id.session.as_ref()).collect();
        assert_eq!(shown, ["a", "d"]);
        assert!(tree[0].closed && tree[0].kids == 1);
        rows.toggle_closed(&id("a"));
        assert_eq!(rows.tree().len(), 4);
    }

    #[test]
    fn a_cycle_or_a_stranger_does_not_lose_or_repeat_a_line() {
        let mut rows = Rows::default();
        for (name, parent) in [
            ("a", Some("b")),
            ("b", Some("a")),
            ("c", Some("c")),
            ("d", Some("nobody")),
        ] {
            rows.update(info(name, parent, RUNNING), 0);
        }
        let mut found: Vec<_> = (rows.tree().into_iter())
            .map(|n| n.id.session.to_string())
            .collect();
        found.sort();
        assert_eq!(found, ["a", "b", "c", "d"]);
    }

    #[test]
    fn the_summary_tells_only_what_there_is() {
        let mut rows = Rows::default();
        assert_eq!(rows.counts(|_| false).text(), "");
        for (name, state) in [
            ("a", RUNNING),
            ("b", RUNNING),
            ("c", DONE),
            ("d", SubagentState::Waiting),
            ("e", SubagentState::Idle(Some(AgentOutcome::Failed))),
            ("f", SubagentState::Idle(Some(AgentOutcome::Cancelled))),
            ("g", SubagentState::Interrupted),
            ("h", SubagentState::Unconfirmed),
        ] {
            rows.update(info(name, None, state), 0);
        }
        // `b` waits for the user because of a request of its own subagent.
        let waiting = |of: &SubagentId| *of == id("b");
        let counts = rows.counts(waiting);
        assert_eq!(
            counts,
            Counts {
                working: 1,
                waiting: 2,
                done: 1,
                stopped: 1,
                failed: 1,
                interrupted: 1,
                idle: 0,
                unknown: 1,
            }
        );
        let mut two = Rows::default();
        two.update(info("a", None, RUNNING), 0);
        two.update(info("b", None, RUNNING), 0);
        two.update(info("c", None, DONE), 0);
        for lang in bc_i18n::Lang::ALL {
            let text = bc_i18n::with_lang(lang, || two.counts(|_| false).text());
            match lang {
                bc_i18n::Lang::English => assert_eq!(text, "2 working · 1 done"),
                bc_i18n::Lang::Polish => assert_eq!(text, "2 pracuje · 1 gotowy"),
            }
        }
    }

    #[test]
    fn stop_needs_the_agents_word_work_and_an_open_session() {
        let mut stoppable = info("a", None, RUNNING);
        stoppable.can_stop = true;
        let mut rows = Rows::default();
        rows.update(stoppable.clone(), 0);
        let row = rows.get_mut(&id("a")).unwrap();
        assert!(row.stoppable(Some("chat"), 5));
        assert!(!row.stoppable(None, 5), "no session, no Stop");
        assert!(!row.stoppable(Some("other"), 5), "different ACP session");
        // Between the turns of the main agent the subagent still works.
        row.stored.info.state = SubagentState::Waiting;
        assert!(row.stoppable(Some("chat"), 5));
        for over in [DONE, SubagentState::Interrupted, SubagentState::Unconfirmed] {
            row.stored.info.state = over;
            assert!(!row.stoppable(Some("chat"), 5), "{over:?}");
        }
        row.stored.info.state = RUNNING;
        row.stored.info.can_stop = false;
        assert!(!row.stoppable(Some("chat"), 5), "the agent did not say so");
        // Asked once: not again until the agent has had its time.
        row.stored.info.can_stop = true;
        rows.asked_to_stop(&id("a"), 100);
        let row = rows.get_mut(&id("a")).unwrap();
        assert!(!row.stoppable(Some("chat"), 100 + STOPPING - 1));
        assert!(row.stoppable(Some("chat"), 100 + STOPPING));
        // New work after the end is a new try.
        rows.update(info("a", None, DONE), 200);
        rows.asked_to_stop(&id("a"), 300);
        rows.update(stoppable, 400);
        assert!(rows.get_mut(&id("a")).unwrap().stopping.is_none());
    }

    #[test]
    fn stop_is_bound_to_the_announcing_connection_and_full_id() {
        let mut rows = Rows::default();
        let mut old = info("same", None, RUNNING);
        old.can_stop = true;
        rows.update(old.clone(), 0);
        rows.connected();
        assert!(!rows.row(&old.id).unwrap().stoppable(Some("chat"), 1));

        let mut current = old.clone();
        current.id = SubagentId::new("other", "same");
        rows.update(current.clone(), 2);
        assert_eq!(rows.tree().len(), 2);
        assert!(rows.row(&current.id).unwrap().stoppable(Some("other"), 3));
        assert!(!rows.row(&old.id).unwrap().stoppable(Some("other"), 3));
        current.can_stop = false;
        rows.update(current.clone(), 4);
        assert!(!rows.row(&current.id).unwrap().stoppable(Some("other"), 5));
    }

    #[test]
    fn a_lost_agent_takes_stop_away() {
        let mut rows = Rows::default();
        let mut one = info("a", None, RUNNING);
        one.can_stop = true;
        rows.update(one, 0);
        rows.disconnect();
        assert!(!rows.get_mut(&id("a")).unwrap().stoppable(Some("chat"), 0));
    }
}
