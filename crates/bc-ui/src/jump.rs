//! ⌘K (THR-15): one field for chats by name, messages by their words and the
//! actions of the window.
use super::*;
use crate::theme::{Palette, palette};
use bc_engine::search::{SearchHit, Snippet, find, matches, words};
use gpui_kit::assets::IconName as Glyph;
use gpui_kit::component::{
    Icon, Sizable as _, h_flex,
    input::{Escape, Input, MoveDown, MoveUp},
    v_flex,
};
use gpui_kit::prelude::FluentBuilder as _;
use std::{ops::Range, time::Duration};

const ROW: f32 = 36.;
const VISIBLE: usize = 10;
/// Chats offered before anything is typed, and by name.
const RECENT: usize = 6;
const NAMED: usize = 12;

#[derive(Clone)]
enum Target {
    Action(fn() -> Box<dyn Action>),
    Chat(usize),
    Message { chat: usize, number: usize },
}

#[derive(Clone)]
struct Row {
    target: Target,
    icon: Glyph,
    text: SharedString,
    marks: Vec<Range<usize>>,
    detail: SharedString,
}

pub(super) struct Jump {
    input: Entity<InputState>,
    rows: Vec<Row>,
    chosen: usize,
    /// Messages with the words typed last or just before.
    hits: Vec<SearchHit>,
    searching: Option<Task<()>>,
    scroll: UniformListScrollHandle,
    _events: Subscription,
}

type Act = (Glyph, &'static str, fn() -> Box<dyn Action>);

impl Workspace {
    pub(super) fn toggle_jump(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.jump.is_some() {
            return self.close_jump(window, cx);
        }
        let input = cx.new(|cx| InputState::new(window, cx).placeholder(t::jump_hint()));
        let events = cx.subscribe_in(&input, window, |this, _, event, window, cx| match event {
            InputEvent::Change => this.jump_typed(cx),
            InputEvent::PressEnter { .. } => this.jump_take(None, window, cx),
            _ => {}
        });
        input.update(cx, |s, cx| s.focus(window, cx));
        self.open_menu = None;
        self.close_suggest(cx);
        self.jump = Some(Jump {
            input,
            rows: Vec::new(),
            chosen: 0,
            hits: Vec::new(),
            searching: None,
            scroll: UniformListScrollHandle::new(),
            _events: events,
        });
        self.jump_rows(cx);
    }

    fn close_jump(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.jump = None;
        self.input.update(cx, |s, cx| s.focus(window, cx));
        cx.notify();
    }

    fn jump_typed(&mut self, cx: &mut Context<Self>) {
        let engine = self.engine.clone();
        let Some(jump) = &mut self.jump else { return };
        let typed = jump.input.read(cx).value().to_string();
        jump.chosen = 0;
        jump.scroll.scroll_to_item(0, ScrollStrategy::Top);
        // Typing on replaces this before it reads anything.
        jump.searching = Some(cx.spawn(async move |this, cx| {
            cx.background_executor()
                .timer(Duration::from_millis(80))
                .await;
            let hits = engine.search(typed).await.unwrap_or_default();
            let _ = this.update(cx, |this, cx| {
                if let Some(jump) = &mut this.jump {
                    jump.hits = hits;
                    jump.searching = None;
                    this.jump_rows(cx);
                }
            });
        }));
        self.jump_rows(cx);
    }

    fn jump_actions(&self) -> Vec<Act> {
        let mut acts: Vec<Act> = vec![
            (Glyph::SquarePen, t::new_chat(), || Box::new(NewChat)),
            (Glyph::FolderOpen, t::open_folder(), || Box::new(OpenFolder)),
            (Glyph::FolderTree, t::jump_files(), || Box::new(ToggleFiles)),
            (Glyph::Settings, t::settings(), || Box::new(OpenSettings)),
        ];
        let chat = &self.chats[self.active];
        if chat.started() {
            let pin = if chat.pinned.is_some() {
                t::jump_unpin()
            } else {
                t::jump_pin()
            };
            let of_chat: [Act; 3] = [
                (Glyph::Search, t::find_in_chat(), || Box::new(FindInChat)),
                (Glyph::Pencil, t::jump_rename(), || Box::new(RenameChat)),
                (Glyph::Pin, pin, || Box::new(PinChat)),
            ];
            acts.extend(of_chat);
        }
        acts
    }

    fn jump_rows(&mut self, cx: &mut Context<Self>) {
        let Some(jump) = &self.jump else { return };
        let needles = words(&jump.input.read(cx).value());
        let typing = !needles.is_empty();
        // As in the sidebar, the latest chat is at the end.
        let mut chats: Vec<&Chat> = self.chats.iter().filter(|c| c.started()).collect();
        chats.sort_by_key(|chat| std::cmp::Reverse(chat.updated_at));
        let chat_row = |chat: &Chat| {
            let title = chat.title();
            Row {
                target: Target::Chat(chat.key),
                icon: Glyph::MessageSquare,
                marks: find(&title, &needles),
                text: title.into(),
                detail: chat.folder_name().unwrap_or_default().into(),
            }
        };
        let mut rows: Vec<Row> = if typing {
            chats
                .iter()
                .filter(|chat| matches(&chat.title(), &needles))
                .take(NAMED)
                .map(|chat| chat_row(chat))
                .collect()
        } else {
            let active = self.chats[self.active].key;
            chats
                .iter()
                .filter(|chat| chat.key != active)
                .take(RECENT)
                .map(|chat| chat_row(chat))
                .collect()
        };
        let actions = self.jump_actions().into_iter();
        rows.extend(actions.filter(|(_, name, _)| matches(name, &needles)).map(
            |(icon, name, act)| Row {
                target: Target::Action(act),
                icon,
                text: name.into(),
                marks: find(name, &needles),
                detail: SharedString::default(),
            },
        ));
        if typing {
            rows.extend(jump.hits.iter().filter_map(|hit| {
                let chat = chats.iter().find(|chat| chat.thread == hit.thread)?;
                let Snippet { text, marks } = hit.snippet.clone();
                Some(Row {
                    target: Target::Message {
                        chat: chat.key,
                        number: hit.number,
                    },
                    icon: Glyph::FileText,
                    text: text.into(),
                    marks,
                    detail: chat.title().into(),
                })
            }));
        }
        if let Some(jump) = &mut self.jump {
            jump.chosen = jump.chosen.min(rows.len().saturating_sub(1));
            jump.rows = rows;
        }
        cx.notify();
    }

    fn jump_move(&mut self, by: isize, cx: &mut Context<Self>) {
        let Some(jump) = self.jump.as_mut().filter(|jump| !jump.rows.is_empty()) else {
            return;
        };
        let count = jump.rows.len() as isize;
        jump.chosen = (jump.chosen as isize + by).rem_euclid(count) as usize;
        jump.scroll
            .scroll_to_item(jump.chosen, ScrollStrategy::Nearest);
        cx.notify();
    }

    fn jump_take(&mut self, row: Option<usize>, window: &mut Window, cx: &mut Context<Self>) {
        let Some(jump) = &self.jump else { return };
        let Some(row) = jump.rows.get(row.unwrap_or(jump.chosen)).cloned() else {
            return;
        };
        let typed = jump.input.read(cx).value().to_string();
        self.close_jump(window, cx);
        let (key, hit) = match row.target {
            Target::Action(act) => {
                // Once the composer has the keyboard again.
                window.defer(cx, move |window, cx| window.dispatch_action(act(), cx));
                return;
            }
            Target::Chat(key) => (key, None),
            Target::Message { chat, number } => (chat, Some((typed, number))),
        };
        let Some(index) = self.index_of(key) else {
            return;
        };
        let to = self.chat_folder(&self.chats[index]);
        self.leave_files(to.as_deref(), window, cx, move |this, window, cx| {
            let Some(index) = this.index_of(key) else {
                return;
            };
            if index != this.active || this.settings_open {
                this.show(index, window, cx);
            }
            if hit.is_some() {
                this.open_find(hit, window, cx);
            }
        });
    }

    /// Over the whole window.
    pub(super) fn jump_view(&self, cx: &Context<Self>) -> Option<AnyElement> {
        let jump = self.jump.as_ref()?;
        let p = palette(cx).clone();
        let count = jump.rows.len();
        let typing = !jump.input.read(cx).value().trim().is_empty();
        let (view, colors) = (cx.weak_entity(), p.clone());
        let list = uniform_list("jump-rows", count, move |range, _, cx| {
            let Some(found) = view.upgrade().and_then(|view| {
                let jump = view.read(cx).jump.as_ref()?;
                Some((jump.chosen, jump.rows.get(range.clone())?.to_vec()))
            }) else {
                return Vec::new();
            };
            let (chosen, rows) = found;
            range
                .zip(rows)
                .map(|(i, row)| jump_row(i, row, i == chosen, view.clone(), &colors))
                .collect()
        })
        .track_scroll(&jump.scroll)
        .h(px(ROW * count.min(VISIBLE) as f32))
        .w_full();
        let card = v_flex()
            .id("jump")
            .occlude()
            .w(px(600.))
            .max_w(relative(0.9))
            .mt(px(90.))
            .p_2()
            .gap_2()
            .rounded(px(14.))
            .bg(p.card)
            .border_1()
            .border_color(p.border)
            .shadow_lg()
            .capture_action(cx.listener(|this, _: &Escape, window, cx| {
                cx.stop_propagation();
                this.close_jump(window, cx);
            }))
            .capture_action(cx.listener(|this, _: &MoveUp, _, cx| {
                cx.stop_propagation();
                this.jump_move(-1, cx);
            }))
            .capture_action(cx.listener(|this, _: &MoveDown, _, cx| {
                cx.stop_propagation();
                this.jump_move(1, cx);
            }))
            .on_mouse_down_out(cx.listener(|this, _, window, cx| this.close_jump(window, cx)))
            .child(Input::new(&jump.input))
            .when(count > 0, |s| s.child(list))
            .when(count == 0 && typing && jump.searching.is_none(), |s| {
                s.child(
                    div()
                        .px_2()
                        .py_1()
                        .text_sm()
                        .text_color(p.text_muted)
                        .child(t::nothing_found()),
                )
            });
        Some(
            div()
                .absolute()
                .inset_0()
                .occlude()
                .flex()
                .justify_center()
                .items_start()
                .bg(p.canvas.opacity(0.5))
                .child(card)
                .into_any_element(),
        )
    }

    #[cfg(feature = "visual-test")]
    pub(super) fn jump_texts(&self) -> Option<(Vec<String>, bool)> {
        let jump = self.jump.as_ref()?;
        let texts = jump.rows.iter().map(|row| row.text.to_string()).collect();
        Some((texts, jump.searching.is_none()))
    }
}

fn jump_row(
    i: usize,
    row: Row,
    chosen: bool,
    view: WeakEntity<Workspace>,
    p: &Palette,
) -> AnyElement {
    let light = HighlightStyle {
        color: Some(p.accent),
        font_weight: Some(FontWeight::SEMIBOLD),
        ..Default::default()
    };
    let marks = row.marks.into_iter().map(|range| (range, light));
    h_flex()
        .id(("jump-row", i))
        .h(px(ROW))
        .w_full()
        .px_2()
        .gap_2()
        .rounded(px(8.))
        .cursor_pointer()
        .text_sm()
        .text_color(p.text)
        .when(chosen, |s| s.bg(p.row_selected))
        .hover(|s| s.bg(p.row_hover))
        .child(Icon::new(row.icon).small().text_color(p.text_muted))
        .child(
            div()
                .flex_1()
                .min_w_0()
                .truncate()
                .child(StyledText::new(row.text).with_highlights(marks)),
        )
        .when(!row.detail.is_empty(), |s| {
            s.child(
                div()
                    .flex_shrink_0()
                    .max_w(px(160.))
                    .truncate()
                    .text_xs()
                    .text_color(p.secondary_label)
                    .child(row.detail),
            )
        })
        .on_click(move |_, window, cx| {
            let _ = view.update(cx, |this, cx| this.jump_take(Some(i), window, cx));
        })
        .into_any_element()
}
