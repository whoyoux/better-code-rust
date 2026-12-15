//! Tool calls and permission requests in the transcript: one line per tool
//! that opens to its output or diff, and the card that asks for approval.
use super::*;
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
    lines: Vec<(Mark, SharedString)>,
}

impl Block {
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
                        .map(|line| (Mark::Same, line.to_owned().into()))
                        .collect(),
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
                            .map(|(mark, line)| (mark, line.into()))
                            .collect(),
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
    blocks: Vec<Block>,
    pub(crate) open: bool,
}

impl Used {
    pub(crate) fn new(call: ToolCall, place: Place) -> Self {
        Self {
            blocks: Block::all(&call.content),
            call,
            place,
            open: false,
        }
    }

    pub(crate) fn update(&mut self, call: ToolCall) {
        if call.content != self.call.content {
            self.blocks = Block::all(&call.content);
        }
        self.call = call;
    }
}

/// Where a row or card is: chat key, turn and index in the turn.
pub(crate) type Spot = (usize, usize, usize);

fn change(
    view: &WeakEntity<Workspace>,
    (key, turn, _): Spot,
    cx: &mut App,
    apply: impl FnOnce(&mut Turn),
) {
    let _ = view.update(cx, |this, cx| {
        if let Some(chat) = this.chats.iter_mut().find(|c| c.key == key)
            && let Some(changed) = chat.turns.get_mut(turn)
        {
            apply(changed);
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
            let text: Vec<&str> = lines.iter().map(|(_, line)| line.as_ref()).collect();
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
                .children(lines.iter().map(|(mark, line)| {
                    let (sign, color, background) = match mark {
                        Mark::Added => ("+", p.text, Some(p.success_foreground.opacity(0.14))),
                        Mark::Removed => ("−", p.text, Some(p.error.opacity(0.14))),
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
                        .child(div().flex_1().min_w_0().child(if line.is_empty() {
                            " ".into()
                        } else {
                            line.clone()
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

/// One tool call. `running`: its turn is still being answered.
pub(crate) fn tool_row(
    used: &Used,
    spot: Spot,
    running: bool,
    all: bool,
    view: WeakEntity<Workspace>,
    cx: &App,
) -> AnyElement {
    let p = palette(cx);
    let mono = cx.theme().mono_font_family.clone();
    let (key, turn, index) = spot;
    let id = (key * 1_000 + turn) * 1_000 + index;
    let call = &used.call;
    let (added, removed) = totals(&used.blocks);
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
    let can_open = long || length(&used.blocks) > 0;
    let toggle = view.clone();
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
                .on_click(move |_, _, cx| {
                    change(&toggle, spot, cx, |turn| {
                        if let Some(used) = turn.tools.get_mut(index) {
                            used.open = !used.open;
                        }
                    })
                })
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
            let total = length(&used.blocks);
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
                &used.blocks,
                id,
                if all { MOST } else { PREVIEW },
                p,
                cx,
            ))
            .when(!all && total > PREVIEW, |s| {
                s.child(show_all(id, total, spot, view, cx))
            })
        })
        .into_any_element()
}

fn show_all(
    id: usize,
    total: usize,
    spot: Spot,
    view: WeakEntity<Workspace>,
    _: &App,
) -> impl IntoElement {
    h_flex().child(
        Button::new(("show-all", id))
            .ghost()
            .xsmall()
            .label(t::show_whole(&total))
            .on_click(move |_, _, cx| {
                change(&view, spot, cx, |turn| {
                    turn.shown_whole.insert(id);
                })
            }),
    )
}

/// One tool-permission request. Open requests are a card with the change and
/// the agent's options; answered ones shrink to a single log line.
pub(crate) fn permission_card(
    asked: &Asked,
    spot: Spot,
    all: bool,
    view: WeakEntity<Workspace>,
    cx: &App,
) -> AnyElement {
    let p = palette(cx);
    let mono = cx.theme().mono_font_family.clone();
    let (key, turn, card) = spot;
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
                .child(t::agent_asks()),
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
            s.child(show_all(id, total, spot, view.clone(), cx))
        })
        .child(h_flex().flex_wrap().gap_2().children(buttons))
        .into_any_element()
}
