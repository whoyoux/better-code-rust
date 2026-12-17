//! Finding text in the open chat (THR-16). The store names the turns that have
//! it, also those not in memory; each one is searched again when it is shown,
//! as the text reads on screen.
use super::*;
use crate::theme::palette;
use bc_engine::search::{find, fold, matches, words};
use gpui_kit::assets::IconName as Glyph;
use gpui_kit::base::text::RangeHighlight;
use gpui_kit::component::{
    Icon, Sizable as _,
    button::{Button, ButtonVariants as _},
    h_flex,
    input::{Escape, Input},
};
use std::{ops::Range, time::Duration};

/// Turns around the top of the window to look through.
const NEAR: usize = 12;

pub(super) struct Find {
    chat: usize,
    input: Entity<InputState>,
    typed: SharedString,
    needles: Vec<String>,
    /// Opened from a search of all chats: separate words, in any order.
    loose: bool,
    /// Turns with the text, and the one to show.
    turns: Vec<usize>,
    at: usize,
    /// The match in that turn; counted from its question down.
    spot: usize,
    /// Turn to begin with, instead of the one on screen.
    begin: Option<usize>,
    /// The match has still to be brought into the window.
    aim: bool,
    /// The turn the list was last scrolled to.
    reached: Option<usize>,
    /// Marks made for another round are old.
    round: usize,
    searching: Option<Task<()>>,
    _events: Subscription,
}

/// What [`Workspace::find_step`] found in a turn.
#[derive(Default)]
pub(super) struct Marks {
    round: Option<usize>,
    spots: usize,
    pub(super) question: bool,
}

impl Workspace {
    /// Opens the bar, or goes back to it. With `hit` it looks for the words of
    /// another search and begins at that turn.
    pub(super) fn open_find(
        &mut self,
        hit: Option<(String, usize)>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let chat = &self.chats[self.active];
        if self.settings_open || !chat.started() || self.inside().is_some() {
            return;
        }
        let key = chat.key;
        if hit.is_none()
            && let Some(open) = self.find.as_ref().filter(|f| f.chat == key)
        {
            open.input.update(cx, |s, cx| {
                let end = s.value().len();
                s.focus(window, cx);
                s.set_selected_range(0..end, cx);
            });
            return;
        }
        self.clear_find(cx);
        let (typed, begin) = match hit {
            Some((typed, number)) => (typed, Some(number)),
            None => (String::new(), None),
        };
        let input = cx.new(|cx| {
            InputState::new(window, cx)
                .placeholder(t::find_in_chat())
                .default_value(typed)
        });
        let events = cx.subscribe_in(&input, window, |this, _, event, _, cx| match event {
            InputEvent::Change => {
                let typed = this.find.as_ref().map(|f| f.input.read(cx).value());
                // Enter says so too, with the same text.
                if let (Some(find), Some(typed)) = (&mut this.find, typed)
                    && find.typed != typed
                {
                    find.loose = false;
                    this.look_for(cx);
                }
            }
            InputEvent::PressEnter { shift, .. } => this.find_next(*shift, cx),
            _ => {}
        });
        input.update(cx, |s, cx| s.focus(window, cx));
        self.find = Some(Find {
            chat: key,
            input,
            typed: SharedString::default(),
            needles: Vec::new(),
            loose: begin.is_some(),
            turns: Vec::new(),
            at: 0,
            spot: 0,
            begin,
            aim: false,
            reached: None,
            round: 0,
            searching: None,
            _events: events,
        });
        self.look_for(cx);
        cx.notify();
    }

    fn look_for(&mut self, cx: &mut Context<Self>) {
        let Some(open) = &mut self.find else { return };
        let Some(chat) = self.chats.iter().find(|c| c.key == open.chat) else {
            return;
        };
        let typed = open.input.read(cx).value();
        open.typed = typed.clone();
        open.needles = match open.loose {
            true => words(&typed),
            false => vec![fold(&typed)],
        };
        open.needles.retain(|needle| !needle.is_empty());
        if open.needles.is_empty() {
            open.searching = None;
            open.turns = Vec::new();
            open.round += 1;
            return cx.notify();
        }
        let (engine, thread) = (self.engine.clone(), chat.thread);
        let needles = open.needles.clone();
        open.searching = Some(cx.spawn(async move |this, cx| {
            // Typing on replaces this before it reads anything.
            cx.background_executor()
                .timer(Duration::from_millis(80))
                .await;
            let turns = engine.find(thread, needles).await.unwrap_or_default();
            let _ = this.update(cx, |this, cx| this.found(turns, cx));
        }));
    }

    fn found(&mut self, turns: Vec<usize>, cx: &mut Context<Self>) {
        let Some(open) = &mut self.find else { return };
        let Some(chat) = self.chats.iter().find(|c| c.key == open.chat) else {
            return;
        };
        let top = chat.scroll.read(cx).logical_scroll_top().item_ix;
        let from = open.begin.take().unwrap_or(top);
        // At the end of a chat only older matches are left.
        let after = turns.partition_point(|number| *number < from);
        open.at = after.min(turns.len().saturating_sub(1));
        open.turns = turns;
        open.spot = 0;
        open.aim = true;
        open.reached = None;
        open.round += 1;
        open.searching = None;
        cx.notify();
    }

    pub(super) fn find_next(&mut self, back: bool, cx: &mut Context<Self>) {
        let Some(open) = &mut self.find else { return };
        let Some(chat) = self.chats.iter_mut().find(|c| c.key == open.chat) else {
            return;
        };
        let Some(&number) = open.turns.get(open.at) else {
            return;
        };
        let marks = chat.turns.get(number).map(|turn| &turn.marks);
        let spots = marks.map_or(0, |marks| marks.spots);
        let count = open.turns.len();
        (open.at, open.spot) = match back {
            false if open.spot + 1 < spots => (open.at, open.spot + 1),
            false => ((open.at + 1) % count, 0),
            true if open.spot > 0 => (open.at, open.spot - 1),
            // The last one, once the turn is there.
            true => ((open.at + count - 1) % count, usize::MAX),
        };
        open.aim = true;
        open.round += 1;
        cx.notify();
    }

    /// Before each frame: marks the matches near the window and brings the
    /// chosen one into it.
    pub(super) fn find_step(&mut self, cx: &mut Context<Self>) {
        let chat = &mut self.chats[self.active];
        let Some(open) = &mut self.find else { return };
        if open.chat != chat.key {
            return self.clear_find(cx);
        }
        if !matches!(chat.history, History::Ready) {
            return;
        }
        let top = chat.scroll.read(cx).logical_scroll_top().item_ix;
        let target = open.turns.get(open.at).copied();
        let near = top.saturating_sub(NEAR)..top + NEAR;
        let wanted = open
            .turns
            .iter()
            .copied()
            .filter(|number| near.contains(number) || Some(*number) == target);
        let p = palette(cx);
        let (quiet, strong) = (p.warning.opacity(0.3), p.warning.opacity(0.75));
        let mut waiting = false;
        for number in wanted {
            let Some(turn) = chat.turns.get_mut(number) else {
                continue;
            };
            if turn.marks.round == Some(open.round) {
                continue;
            }
            let chosen = (Some(number) == target).then_some(&mut open.spot);
            turn.mark(&open.needles, chosen, quiet, strong, cx);
            // A long text is parsed in the background.
            if turn.parsing(cx) {
                waiting = true;
            } else {
                turn.marks.round = Some(open.round);
            }
        }
        if let Some(number) = target.filter(|_| open.aim) {
            if open.reached != Some(number) {
                open.reached = Some(number);
                chat.scroll.update(cx, |s, cx| {
                    s.scroll_to_item(number, cx);
                });
            }
            if chat.turns.failure(number).is_some() {
                open.aim = false;
            } else if let Some(turn) = chat.turns.get(number)
                && turn.marks.round == Some(open.round)
            {
                open.aim = false;
                if let Some((part, range)) = turn.spot(&open.needles, open.spot, cx) {
                    turn.parts[part].text.update(cx, |text, cx| {
                        let _ = text.reveal_range(range, cx);
                    });
                }
            }
        }
        if waiting {
            cx.spawn(async move |this, cx| {
                cx.background_executor()
                    .timer(Duration::from_millis(30))
                    .await;
                let _ = this.update(cx, |_, cx| cx.notify());
            })
            .detach();
        }
    }

    pub(super) fn clear_find(&mut self, cx: &mut Context<Self>) {
        let Some(open) = self.find.take() else { return };
        if let Some(chat) = self.chats.iter_mut().find(|c| c.key == open.chat) {
            for number in open.turns {
                if let Some(turn) = chat.turns.get_mut(number) {
                    turn.marks = Marks::default();
                    for part in &turn.parts {
                        part.text
                            .update(cx, |text, cx| text.clear_range_highlights(cx));
                    }
                }
            }
        }
        cx.notify();
    }

    pub(super) fn close_find(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.clear_find(cx);
        self.focus_main(window, cx);
    }

    /// Above the conversation, so that it hides nothing in it.
    pub(super) fn find_bar(&self, cx: &Context<Self>) -> Option<AnyElement> {
        let open = self.find.as_ref()?;
        let p = palette(cx);
        let count = open.turns.len();
        let state = if open.needles.is_empty() || open.searching.is_some() {
            String::new()
        } else if count == 0 {
            t::nothing_found().to_owned()
        } else {
            t::found_turn((open.at + 1) as u64, count as u64)
        };
        let step = |id, icon, hint, back| {
            Button::new(id)
                .ghost()
                .xsmall()
                .icon(Icon::new(icon))
                .tooltip(hint)
                .on_click(cx.listener(move |this, _, _, cx| this.find_next(back, cx)))
        };
        Some(
            h_flex()
                .id("find")
                .w_full()
                .flex_shrink_0()
                .justify_end()
                .px_4()
                .py_1p5()
                .gap_1()
                .border_b_1()
                .border_color(p.border)
                .capture_action(cx.listener(|this, _: &Escape, window, cx| {
                    cx.stop_propagation();
                    this.close_find(window, cx);
                }))
                .child(div().w(px(200.)).child(Input::new(&open.input).small()))
                .child(
                    div()
                        .min_w(px(64.))
                        .px_1()
                        .text_xs()
                        .text_color(p.text_muted)
                        .child(state),
                )
                .child(step("find-back", Glyph::ChevronUp, t::find_back(), true))
                .child(step("find-next", Glyph::ChevronDown, t::find_next(), false))
                .child(
                    Button::new("find-close")
                        .ghost()
                        .xsmall()
                        .icon(Icon::new(Glyph::X))
                        .tooltip(t::close())
                        .on_click(cx.listener(|this, _, window, cx| this.close_find(window, cx))),
                )
                .into_any_element(),
        )
    }

    #[cfg(feature = "visual-test")]
    pub(super) fn find_state(&self) -> Option<(usize, usize, usize, bool)> {
        let open = self.find.as_ref()?;
        let settled = open.searching.is_none() && !open.aim;
        Some((open.turns.len(), open.at, open.spot, settled))
    }
}

impl Turn {
    /// Part of the answer and place in it of a match, counted from the question.
    fn spot(&self, needles: &[String], spot: usize, cx: &App) -> Option<(usize, Range<usize>)> {
        let spot = spot.checked_sub(usize::from(self.marks.question))?;
        self.parts
            .iter()
            .enumerate()
            .flat_map(|(i, part)| {
                let text = part.text.read(cx).rendered_text();
                find(text.as_str(), needles)
                    .into_iter()
                    .map(move |range| (i, range))
            })
            .nth(spot)
    }

    /// Whether some text of the answer is not on screen yet.
    fn parsing(&self, cx: &App) -> bool {
        let ends = self.parts.iter().skip(1).map(|part| part.start);
        let ends = ends.chain([self.plain.len()]);
        self.parts.iter().zip(ends).any(|(part, end)| {
            !self.plain[part.start..end].trim().is_empty()
                && part.text.read(cx).rendered_text().is_empty()
        })
    }

    /// Shows the matches and counts them. `chosen` is put within the count.
    fn mark(
        &mut self,
        needles: &[String],
        chosen: Option<&mut usize>,
        quiet: Hsla,
        strong: Hsla,
        cx: &mut App,
    ) {
        let question = !needles.is_empty() && matches(&self.question, needles);
        let found: Vec<Vec<Range<usize>>> = self
            .parts
            .iter()
            .map(|part| find(part.text.read(cx).rendered_text().as_str(), needles))
            .collect();
        let spots = usize::from(question) + found.iter().map(Vec::len).sum::<usize>();
        let chosen = chosen.map(|spot| {
            *spot = (*spot).min(spots.saturating_sub(1));
            *spot
        });
        let mut number = usize::from(question);
        for (part, ranges) in self.parts.iter().zip(found) {
            let lights: Vec<_> = ranges
                .into_iter()
                .map(|range| {
                    let color = if chosen == Some(number) {
                        strong
                    } else {
                        quiet
                    };
                    number += 1;
                    RangeHighlight::new(range, color)
                })
                .collect();
            part.text.update(cx, |text, cx| {
                let _ = text.set_range_highlights(lights, cx);
            });
        }
        self.marks = Marks {
            round: None,
            spots,
            question,
        };
    }
}
