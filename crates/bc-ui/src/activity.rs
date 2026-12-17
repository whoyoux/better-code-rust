//! Tool calls, reasoning and permission requests in the transcript: one line
//! per tool that opens to its output or diff, one per block of reasoning, and
//! the card that asks for approval.
use super::*;
use crate::code::{Colors, Span, markdown, paint};
use crate::diff::{Mark, diff};
use crate::theme::{Palette, palette};
use bc_engine::{Place, ToolCall, ToolContent, ToolKind, ToolStatus};
use bc_i18n::ui as t;
use gpui_kit::component::{
    ActiveTheme as _, Icon, Sizable as _,
    button::{Button, ButtonVariants as _},
    h_flex, v_flex,
};
use gpui_kit::{assets::IconName as Glyph, base::SelectableText, prelude::FluentBuilder as _};
use std::{cell::OnceCell, rc::Rc, sync::Arc};

/// Lines of output or diff shown before "Pokaż całość".
const PREVIEW: usize = 30;
/// Most lines one row renders.
const MOST: usize = 2_000;

/// Content prepared once, when it arrives, not on every frame.
pub(crate) struct Block {
    /// The file of a diff; `None` for text.
    path: Option<String>,
    new_file: bool,
    added: usize,
    removed: usize,
    lines: Vec<Line>,
    /// The old and the new text of a diff, colored once it is shown.
    sources: [Option<Arc<str>>; 2],
    colors: OnceCell<[Colors; 2]>,
}

struct Line {
    mark: Mark,
    text: SharedString,
    /// Where it is in its source.
    number: usize,
}

impl Block {
    fn spans(&self, line: &Line, cx: &App) -> Vec<Span> {
        let Some(path) = &self.path else {
            return Vec::new();
        };
        let colors = self.colors.get_or_init(|| {
            self.sources.clone().map(|source| match source {
                Some(text) => Colors::read(path.clone(), text, cx),
                None => Colors::default(),
            })
        });
        match line.mark {
            Mark::Gap => None,
            Mark::Removed => colors[0].line(line.number),
            Mark::Added | Mark::Same => colors[1].line(line.number),
        }
        .unwrap_or_default()
    }

    pub(crate) fn all(content: &[ToolContent]) -> Vec<Block> {
        content
            .iter()
            .map(|content| match content {
                ToolContent::Text(text) => Block {
                    path: None,
                    new_file: false,
                    added: 0,
                    removed: 0,
                    lines: text
                        .lines()
                        .map(|line| Line {
                            mark: Mark::Same,
                            text: line.to_owned().into(),
                            number: 0,
                        })
                        .collect(),
                    sources: [None, None],
                    colors: OnceCell::new(),
                },
                ToolContent::Diff { path, old, new } => {
                    let changes = diff(old.as_deref(), new);
                    Block {
                        path: Some(path.clone()),
                        new_file: old.is_none(),
                        added: changes.added,
                        removed: changes.removed,
                        lines: changes
                            .lines
                            .into_iter()
                            .map(|(mark, text, number)| Line {
                                mark,
                                text: text.into(),
                                number,
                            })
                            .collect(),
                        sources: [old.as_deref().map(Into::into), Some(new.as_str().into())],
                        colors: OnceCell::new(),
                    }
                }
            })
            .collect()
    }
}

/// A tool call in the transcript.
pub(crate) struct Used {
    pub(crate) call: ToolCall,
    pub(crate) place: Place,
    blocks: OnceCell<Vec<Block>>,
    pub(crate) open: bool,
}

impl Used {
    pub(crate) fn new(call: ToolCall, place: Place) -> Self {
        let used = Self::later(call, place);
        used.blocks();
        used
    }

    /// Prepares its content when it is first drawn.
    pub(crate) fn later(call: ToolCall, place: Place) -> Self {
        Self {
            blocks: OnceCell::new(),
            call,
            place,
            open: false,
        }
    }

    fn blocks(&self) -> &[Block] {
        self.blocks.get_or_init(|| Block::all(&self.call.content))
    }

    pub(crate) fn update(&mut self, call: ToolCall) {
        if call.content != self.call.content {
            self.blocks = Block::all(&call.content).into();
        }
        self.call = call;
    }
}

/// Reasoning the agent showed, folded until the user opens it.
pub(crate) struct Thought {
    pub(crate) id: u32,
    pub(crate) place: Place,
    text: String,
    /// Present while open, so a folded stream is never parsed.
    view: Option<Entity<TextViewState>>,
}

impl Thought {
    pub(crate) fn new(id: u32, text: String, place: Place) -> Self {
        Self {
            id,
            place,
            text,
            view: None,
        }
    }

    pub(crate) fn push(&mut self, text: &str, cx: &mut App) {
        self.text.push_str(text);
        if let Some(view) = &self.view {
            view.update(cx, |s, cx| s.push_str(text, cx));
        }
    }

    pub(crate) fn toggle(&mut self, cx: &mut App) {
        self.view = match self.view {
            Some(_) => None,
            None => Some(cx.new(|cx| TextViewState::markdown(&self.text, cx).selectable(true))),
        };
    }

    pub(crate) fn is_open(&self) -> bool {
        self.view.is_some()
    }

    /// The first line without its Markdown marks: agents often start with a
    /// title in bold.
    fn summary(&self) -> &str {
        let line = self.text.lines().find(|line| !line.trim().is_empty());
        line.unwrap_or_default()
            .trim_matches(|c: char| c.is_whitespace() || matches!(c, '*' | '#' | '_' | '`'))
    }
}

/// Where a row or card is: chat key, turn and index in the turn.
pub(crate) type Spot = (usize, usize, usize);

/// What the user does to a row, with its index.
#[derive(Clone, Copy)]
pub(crate) enum Act {
    /// Opens or folds a tool call.
    Tool(usize),
    /// Opens or folds reasoning.
    Thought(usize),
    /// Shows a long output or diff in full.
    Whole(usize),
}

pub(crate) type Acts = Rc<dyn Fn(Act, &mut App)>;

/// Acts on the rows of one turn.
pub(crate) fn acts(view: WeakEntity<Workspace>, key: usize, turn: usize) -> Acts {
    Rc::new(move |act, cx| {
        change(&view, (key, turn, 0), cx, |turn, cx| match act {
            Act::Tool(index) => {
                if let Some(used) = turn.tools.get_mut(index) {
                    used.open = !used.open;
                }
            }
            Act::Thought(index) => {
                if let Some(thought) = turn.thoughts.get_mut(index) {
                    thought.toggle(cx);
                }
            }
            Act::Whole(id) => {
                turn.shown_whole.insert(id);
            }
        })
    })
}

fn change(
    view: &WeakEntity<Workspace>,
    (key, turn, _): Spot,
    cx: &mut App,
    apply: impl FnOnce(&mut Turn, &mut App),
) {
    let _ = view.update(cx, |this, cx| {
        if let Some(chat) = this.chats.iter_mut().find(|c| c.key == key)
            && let Some(changed) = chat.turns.get_mut(turn)
        {
            changed.touched = true;
            apply(changed, cx);
            chat.scroll
                .update(cx, |s, cx| s.remeasure_items(turn..turn + 1, cx));
            cx.notify();
        }
    });
}

fn glyph(kind: ToolKind) -> Glyph {
    match kind {
        ToolKind::Read => Glyph::FileText,
        ToolKind::Edit => Glyph::FilePen,
        ToolKind::Delete => Glyph::Trash,
        ToolKind::Move => Glyph::ArrowRight,
        ToolKind::Search => Glyph::Search,
        ToolKind::Execute => Glyph::SquareTerminal,
        ToolKind::Think => Glyph::Brain,
        ToolKind::Fetch => Glyph::Globe,
        ToolKind::Other => Glyph::Wrench,
    }
}

fn totals(blocks: &[Block]) -> (usize, usize) {
    blocks
        .iter()
        .fold((0, 0), |(a, r), b| (a + b.added, r + b.removed))
}

/// The diffs and output, with at most `limit` lines in total.
fn contents(blocks: &[Block], id: usize, limit: usize, p: &Palette, cx: &App) -> Vec<AnyElement> {
    let mono = cx.theme().mono_font_family.clone();
    let mut left = limit;
    let mut shown = Vec::new();
    for (index, block) in blocks.iter().enumerate() {
        if left == 0 {
            break;
        }
        let lines = &block.lines[..block.lines.len().min(left)];
        left -= lines.len();
        let body = if block.path.is_none() {
            let text: Vec<&str> = lines.iter().map(|line| line.text.as_ref()).collect();
            div()
                .px_2p5()
                .text_color(p.text_muted)
                .child(SelectableText::new(
                    ("output", id * 32 + index),
                    text.join("\n"),
                ))
                .into_any_element()
        } else {
            v_flex()
                .w_full()
                .children(lines.iter().map(|line| {
                    let (sign, color, background) = match line.mark {
                        Mark::Added => ("+", p.text, Some(p.diff_added)),
                        Mark::Removed => ("−", p.text, Some(p.diff_removed)),
                        Mark::Same => (" ", p.text_muted, None),
                        Mark::Gap => (" ", p.secondary_label, None),
                    };
                    h_flex()
                        .w_full()
                        .items_start()
                        .px_2p5()
                        .gap_2()
                        .text_color(color)
                        .when_some(background, |s, background| s.bg(background))
                        .child(div().flex_shrink_0().w(px(8.)).child(sign))
                        // Keeps the height of an empty line.
                        .child(div().flex_1().min_w_0().child(if line.text.is_empty() {
                            " ".into_any_element()
                        } else {
                            paint(line.text.clone(), block.spans(line, cx), p).into_any_element()
                        }))
                }))
                .into_any_element()
        };
        shown.push(
            v_flex()
                .w_full()
                .rounded(px(8.))
                .border_1()
                .border_color(p.border)
                .bg(p.code_background)
                .overflow_hidden()
                .py_1()
                .text_xs()
                .font_family(mono.clone())
                .when_some(block.path.clone(), |s, path| {
                    s.child(
                        h_flex()
                            .w_full()
                            .gap_2()
                            .px_2p5()
                            .pb_1()
                            .text_color(p.secondary_label)
                            .child(div().min_w_0().child(path))
                            .when(block.new_file, |s| {
                                s.child(div().flex_shrink_0().child(t::new_file()))
                            }),
                    )
                })
                .child(body)
                .into_any_element(),
        );
    }
    shown
}

fn length(blocks: &[Block]) -> usize {
    blocks.iter().map(|b| b.lines.len()).sum()
}

/// One tool call. `id` is its own among the rows of the conversation, and what
/// [`Act::Whole`] gets. `running`: its turn is still being answered.
pub(crate) fn tool_row(
    used: &Used,
    (id, index): (usize, usize),
    running: bool,
    all: bool,
    acts: Acts,
    cx: &App,
) -> AnyElement {
    let p = palette(cx);
    let mono = cx.theme().mono_font_family.clone();
    let call = &used.call;
    let blocks = used.blocks();
    let (added, removed) = totals(blocks);
    let status = match call.status {
        ToolStatus::Done => None,
        ToolStatus::Failed => Some((Glyph::X, p.error)),
        ToolStatus::Pending | ToolStatus::Running if running => {
            Some((Glyph::LoaderCircle, p.text_muted))
        }
        // The turn ended without a result.
        ToolStatus::Pending | ToolStatus::Running => Some((Glyph::Circle, p.secondary_label)),
    };
    let first_line = call.title.lines().next().unwrap_or("").to_owned();
    // A command of several lines is shown whole when opened.
    let long = call.title.lines().count() > 1 || call.title.chars().count() > 90;
    let can_open = long || length(blocks) > 0;
    let toggle = acts.clone();
    let header = h_flex()
        .id(("tool", id))
        .w_full()
        .gap_2()
        .py_0p5()
        .rounded(px(6.))
        .text_xs()
        .text_color(p.text_muted)
        .when(can_open, |s| {
            s.cursor_pointer()
                .hover(|s| s.bg(p.row_hover))
                .on_click(move |_, _, cx| toggle(Act::Tool(index), cx))
        })
        .child(Icon::new(glyph(call.kind)).xsmall())
        .child(
            div()
                .min_w_0()
                .truncate()
                .font_family(mono.clone())
                .child(first_line),
        )
        .when(added > 0, |s| {
            s.child(
                div()
                    .flex_shrink_0()
                    .text_color(p.success_foreground)
                    .child(format!("+{added}")),
            )
        })
        .when(removed > 0, |s| {
            s.child(
                div()
                    .flex_shrink_0()
                    .text_color(p.error)
                    .child(format!("−{removed}")),
            )
        })
        .when_some(status, |s, (glyph, color)| {
            s.child(Icon::new(glyph).xsmall().text_color(color))
        })
        .when(can_open, |s| {
            s.child(
                Icon::new(if used.open {
                    Glyph::ChevronDown
                } else {
                    Glyph::ChevronRight
                })
                .xsmall()
                .text_color(p.secondary_label),
            )
        });
    v_flex()
        .w_full()
        .gap_1p5()
        .child(header)
        .when(used.open, |s| {
            let total = length(blocks);
            s.when(long, |s| {
                s.child(
                    div()
                        .text_xs()
                        .font_family(mono)
                        .text_color(p.text)
                        .child(SelectableText::new(("command", id), call.title.clone())),
                )
            })
            .children(contents(
                blocks,
                id,
                if all { MOST } else { PREVIEW },
                p,
                cx,
            ))
            .when(!all && total > PREVIEW, |s| {
                s.child(show_all(id, total, acts))
            })
        })
        .into_any_element()
}

/// One block of reasoning. `live`: the agent is still telling it.
pub(crate) fn thought_row(
    thought: &Thought,
    (id, index): (usize, usize),
    live: bool,
    acts: Acts,
    cx: &App,
) -> AnyElement {
    let p = palette(cx);
    let open = thought.view.is_some();
    let header = h_flex()
        .id(("thought", id))
        .w_full()
        .gap_2()
        .py_0p5()
        .rounded(px(6.))
        .text_xs()
        .text_color(p.text_muted)
        .cursor_pointer()
        .hover(|s| s.bg(p.row_hover))
        .on_click(move |_, _, cx| acts(Act::Thought(index), cx))
        .child(Icon::new(Glyph::Brain).xsmall())
        .child(
            div()
                .flex_shrink_0()
                .child(if live { t::thinking() } else { t::reasoning() }),
        )
        .when(!open, |s| {
            s.child(
                div()
                    .min_w_0()
                    .truncate()
                    .text_color(p.secondary_label)
                    .child(thought.summary().to_owned()),
            )
        })
        .when(live, |s| s.child(Icon::new(Glyph::LoaderCircle).xsmall()))
        .child(
            Icon::new(if open {
                Glyph::ChevronDown
            } else {
                Glyph::ChevronRight
            })
            .xsmall()
            .text_color(p.secondary_label),
        );
    v_flex()
        .w_full()
        .gap_1p5()
        .child(header)
        .when_some(thought.view.as_ref(), |s, text| {
            s.child(
                div()
                    .w_full()
                    .ml_1p5()
                    .pl_3()
                    .border_l_1()
                    .border_color(p.border)
                    .child(markdown(text).text_sm().text_color(p.text_muted)),
            )
        })
        .into_any_element()
}

fn show_all(id: usize, total: usize, acts: Acts) -> impl IntoElement {
    h_flex().child(
        Button::new(("show-all", id))
            .ghost()
            .xsmall()
            .label(t::show_whole(total))
            .on_click(move |_, _, cx| acts(Act::Whole(id), cx)),
    )
}

/// One tool-permission request. Open requests are a card with the change and
/// the agent's options; answered ones shrink to a single log line.
pub(crate) fn permission_card(
    requester: Option<String>,
    asked: &Asked,
    spot: Spot,
    all: bool,
    view: WeakEntity<Workspace>,
    cx: &App,
) -> AnyElement {
    let p = palette(cx);
    let mono = cx.theme().mono_font_family.clone();
    let (key, turn, card) = spot;
    if let Some(form) = asked.form.as_ref().filter(|_| asked.waiting()) {
        return questions::card(requester, asked, form, spot, view, cx);
    }
    if asked.question {
        return questions::closed(asked, cx);
    }
    if !asked.waiting() {
        let (icon, color, label) = match &asked.choice {
            Some((label, true)) => (Glyph::CircleCheck, p.success_foreground, label.clone()),
            Some((label, false)) => (Glyph::Ban, p.text_muted, label.clone()),
            None => (Glyph::Ban, p.text_muted, t::cancelled().to_owned()),
        };
        return h_flex()
            .w_full()
            .gap_2()
            .text_xs()
            .text_color(p.text_muted)
            .child(Icon::new(icon).xsmall().text_color(color))
            .child(div().flex_shrink_0().child(label))
            .child(
                div()
                    .min_w_0()
                    .truncate()
                    .font_family(mono)
                    .text_color(p.secondary_label)
                    .child(asked.title.lines().next().unwrap_or("").to_owned()),
            )
            .into_any_element();
    }
    // Ids apart from the tool rows of the same turn.
    let id = (key * 1_000 + turn) * 1_000 + 500 + card;
    let total = length(&asked.blocks);
    let buttons = asked.options.iter().enumerate().map(|(i, option)| {
        let view = view.clone();
        let button = Button::new(("permission", (key * 1_000 + turn) * 1_000 + card * 50 + i))
            .px_3()
            .label(option.label.clone())
            .on_click(move |_, _, cx| {
                let _ = view.update(cx, |this, cx| {
                    if let Some(chat) = this.chats.iter_mut().find(|c| c.key == key) {
                        chat.answer(turn, card, i, cx);
                        cx.notify();
                    }
                });
            });
        match option.kind {
            bc_engine::PermissionKind::AllowOnce => button.primary(),
            bc_engine::PermissionKind::RejectOnce | bc_engine::PermissionKind::RejectAlways => {
                button.ghost()
            }
            _ => button.outline(),
        }
    });
    v_flex()
        .w_full()
        .gap_2p5()
        .rounded(px(12.))
        .border_1()
        .border_color(p.warning.opacity(0.35))
        .bg(p.warning_surface)
        .p_3()
        .child(
            h_flex()
                .gap_2()
                .text_sm()
                .font_weight(FontWeight::MEDIUM)
                .text_color(p.warning_foreground)
                .child(Icon::new(Glyph::CircleAlert).small())
                .child(
                    requester
                        .map(t::subagent_asks)
                        .unwrap_or_else(|| t::agent_asks().into()),
                ),
        )
        .child(
            div()
                .w_full()
                .rounded(px(8.))
                .border_1()
                .border_color(p.border)
                .bg(p.code_background)
                .px_2p5()
                .py_1p5()
                .text_sm()
                .font_family(mono.clone())
                .text_color(p.text)
                .child(asked.title.clone()),
        )
        .when_some(
            asked.live.as_ref().and_then(|live| live.arguments.clone()),
            |s, arguments| {
                s.child(
                    v_flex()
                        .w_full()
                        .rounded(px(8.))
                        .border_1()
                        .border_color(p.border)
                        .bg(p.code_background)
                        .overflow_hidden()
                        .px_2p5()
                        .py_1()
                        .gap_1()
                        .text_xs()
                        .font_family(mono.clone())
                        .child(div().text_color(p.secondary_label).child(t::arguments()))
                        .child(
                            div()
                                .w_full()
                                .min_w_0()
                                .text_color(p.text_muted)
                                .child(SelectableText::new(("arguments", id), arguments)),
                        ),
                )
            },
        )
        .children(contents(
            &asked.blocks,
            id,
            if all { MOST } else { PREVIEW },
            p,
            cx,
        ))
        .when(!all && total > PREVIEW, |s| {
            s.child(show_all(id, total, acts(view.clone(), key, turn)))
        })
        .child(h_flex().flex_wrap().gap_2().children(buttons))
        .into_any_element()
}
