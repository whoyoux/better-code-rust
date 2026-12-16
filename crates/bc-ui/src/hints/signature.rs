//! What a function wants, shown over the line while its arguments are typed.
use super::{EditorHints, FilePanel, lsp};
use crate::{editor::Document, theme::palette};
use gpui_kit::component::{
    ActiveTheme as _, h_flex,
    input::{EditorState, InputEditsEvent, RopeExt as _},
    v_flex,
};
use gpui_kit::{prelude::FluentBuilder as _, *};
use std::ops::Range;

const WIDTH: f32 = 460.;
/// Of the description; the rest is in the definition.
const LINES: usize = 4;

#[derive(Default)]
pub(super) struct Help {
    shown: Option<Shown>,
    /// The cursor of the last question.
    cursor: usize,
    asking: Option<Task<()>>,
}

#[derive(Debug, PartialEq)]
struct Shown {
    /// The popover stays here while the argument grows.
    at: usize,
    label: String,
    /// The argument being typed, in the label.
    active: Option<Range<usize>>,
    about: String,
    /// Which of how many ways to call it.
    way: Option<(usize, usize)>,
}

fn words(text: Option<lsp::Documentation>) -> String {
    let text = match text {
        Some(lsp::Documentation::String(text)) => text,
        Some(lsp::Documentation::MarkupContent(text)) => text.value,
        None => String::new(),
    };
    let text = text.trim();
    let lines: Vec<_> = text.lines().take(LINES).collect();
    lines.join("\n")
}

impl Shown {
    fn new(help: lsp::SignatureHelp, at: usize) -> Option<Self> {
        let count = help.signatures.len();
        let way = help.active_signature.unwrap_or(0) as usize;
        let way = if way < count { way } else { 0 };
        let signature = help.signatures.into_iter().nth(way)?;
        let parameter = signature.active_parameter.or(help.active_parameter);
        let parameter = signature
            .parameters
            .unwrap_or_default()
            .into_iter()
            .nth(parameter.unwrap_or(0) as usize);
        let label = signature.label;
        let active = parameter
            .as_ref()
            .and_then(|parameter| match &parameter.label {
                lsp::ParameterLabel::Simple(name) => {
                    let start = label.find(name.as_str())?;
                    Some(start..start + name.len())
                }
                lsp::ParameterLabel::LabelOffsets([start, end]) => {
                    let byte = |wanted: u32| {
                        let mut units = 0;
                        let mut letters = label.char_indices();
                        let found = letters.find(|(_, letter)| {
                            let here = units >= wanted;
                            units += letter.len_utf16() as u32;
                            here
                        });
                        found.map_or(label.len(), |(at, _)| at)
                    };
                    Some(byte(*start)..byte(*end))
                }
            })
            .filter(|range| !range.is_empty());
        let mut about = words(parameter.and_then(|parameter| parameter.documentation));
        if about.is_empty() {
            about = words(signature.documentation);
        }
        Some(Self {
            at,
            label,
            active,
            about,
            way: (count > 1).then_some((way + 1, count)),
        })
    }
}

impl EditorHints {
    pub(super) fn signature_shown(&self) -> bool {
        self.signature.shown.is_some()
    }

    pub(crate) fn signature_popover(&self, editor: &EditorState, cx: &App) -> Option<AnyElement> {
        let shown = self.signature.shown.as_ref()?;
        let at = shown.at.min(editor.text().len());
        let place = editor.range_to_bounds(&(at..at))?;
        let p = palette(cx);
        // Under the line only when it is the first one: the proposals are there.
        let above = place.top() > px(130.);
        let gap = px(4.);
        let (corner, position) = if above {
            let top = point(place.left() - gap, place.top() - gap);
            (Anchor::BottomLeft, top)
        } else {
            let bottom = point(place.left() - gap, place.bottom() + gap);
            (Anchor::TopLeft, bottom)
        };
        let marked = shown.active.clone().map(|range| {
            let style = HighlightStyle {
                color: Some(p.text),
                font_weight: Some(FontWeight::BOLD),
                ..Default::default()
            };
            (range, style)
        });
        let body = v_flex()
            .id("signature")
            .occlude()
            .max_w(px(WIDTH))
            .px_2()
            .py_1p5()
            .gap_1()
            .rounded(px(6.))
            .border_1()
            .border_color(cx.theme().border)
            .bg(cx.theme().popover)
            .shadow_md()
            .text_xs()
            .text_color(p.text_muted)
            .child(
                h_flex()
                    .items_start()
                    .gap_2()
                    .when_some(shown.way, |s, (way, count)| {
                        s.child(div().flex_shrink_0().child(format!("{way}/{count}")))
                    })
                    .child(
                        div()
                            .min_w_0()
                            .font_family(cx.theme().mono_font_family.clone())
                            .child(StyledText::new(shown.label.clone()).with_highlights(marked)),
                    ),
            )
            .when(!shown.about.is_empty(), |s| {
                s.child(div().child(shown.about.clone()))
            });
        let popover = anchored()
            .anchor(corner)
            .position(position)
            .snap_to_window_with_margin(px(8.))
            .child(body);
        Some(deferred(popover).with_priority(1).into_any_element())
    }
}

impl FilePanel {
    /// An argument list was opened, or the arguments in it changed.
    pub(crate) fn arguments_typed(&mut self, event: &InputEditsEvent, cx: &mut Context<Self>) {
        let Some(open) = self.open_file() else { return };
        let opened = event.edits().last().is_some_and(|(edit, text)| {
            let typed = text.slice(edit.start_byte..edit.new_end_byte);
            // With the closing one that the editor adds.
            typed.len() <= 2 && typed.chars().next().is_some_and(|c| "(,<".contains(c))
        });
        if opened || open.hints.signature_shown() {
            self.ask_arguments(cx);
        }
    }

    /// Follows the cursor out of the argument list.
    pub(crate) fn arguments_left(&mut self, cx: &mut Context<Self>) {
        let Some(open) = self.open_file() else { return };
        if open.hints.signature_shown() {
            cx.notify();
            if open.editor.read(cx).cursor() != open.hints.signature.cursor {
                self.ask_arguments(cx);
            }
        }
    }

    pub(crate) fn ask_arguments(&mut self, cx: &mut Context<Self>) {
        let Some(open) = self.open_file() else { return };
        let Some(attached) = &open.hints.attached else {
            return;
        };
        let (text, cursor) = {
            let state = open.editor.read(cx);
            (state.text().clone(), state.cursor())
        };
        let again = open.hints.signature_shown();
        let question = attached
            .link
            .document
            .ask::<lsp::request::SignatureHelpRequest>(lsp::SignatureHelpParams {
                context: Some(lsp::SignatureHelpContext {
                    trigger_kind: if again {
                        lsp::SignatureHelpTriggerKind::CONTENT_CHANGE
                    } else {
                        lsp::SignatureHelpTriggerKind::INVOKED
                    },
                    trigger_character: None,
                    is_retrigger: again,
                    active_signature_help: None,
                }),
                text_document_position_params: attached.link.about(&text, cursor),
                work_done_progress_params: Default::default(),
            });
        open.hints.signature.cursor = cursor;
        open.hints.signature.asking = Some(cx.spawn(async move |this, cx| {
            // No answer is about an older text: the next one is on its way.
            let Ok(help) = question.await else { return };
            let _ = this.update(cx, |this, cx| {
                let Some(open) = this.open_file() else { return };
                if open.editor.read(cx).cursor() != cursor {
                    return;
                }
                let shown = help.and_then(|help| Shown::new(help, cursor));
                let before = open.hints.signature.shown.take();
                open.hints.signature.shown = shown.map(|mut shown| {
                    let row = |at: usize| text.offset_to_point(at.min(text.len())).row;
                    if let Some(before) = before
                        && before.label == shown.label
                        && before.at <= cursor
                        && row(before.at) == row(cursor)
                    {
                        shown.at = before.at;
                    }
                    shown
                });
                cx.notify();
            });
        }));
    }

    /// Escape closes the arguments, when there are no proposals to close.
    pub(crate) fn close_arguments(&mut self, cx: &mut Context<Self>) -> bool {
        let menu = self
            .document
            .as_ref()
            .and_then(Document::open)
            .is_some_and(|open| open.editor.read(cx).completion_menu_state().open);
        let Some(open) = self.open_file().filter(|_| !menu) else {
            return false;
        };
        let was = open.hints.signature_shown();
        open.hints.signature = Default::default();
        cx.notify();
        was
    }
}

#[cfg(feature = "visual-test")]
impl EditorHints {
    /// The argument being typed.
    pub(crate) fn argument(&self) -> Option<&str> {
        let shown = self.signature.shown.as_ref()?;
        shown.active.clone().map(|range| &shown.label[range])
    }
}

#[cfg(test)]
mod tests {
    use super::{Shown, lsp};

    #[test]
    fn the_argument_is_found_in_the_label() {
        let parameter = |from, to| lsp::ParameterInformation {
            label: lsp::ParameterLabel::LabelOffsets([from, to]),
            documentation: None,
        };
        let help = |active| lsp::SignatureHelp {
            signatures: vec![lsp::SignatureInformation {
                label: "żó🦀(a: string, b: number)".into(),
                documentation: None,
                parameters: Some(vec![parameter(5, 14), parameter(16, 25)]),
                active_parameter: None,
            }],
            active_signature: None,
            active_parameter: Some(active),
        };
        let active = |index| {
            let shown = Shown::new(help(index), 0).unwrap();
            shown.active.map(|range| shown.label[range].to_owned())
        };
        assert_eq!(active(0).as_deref(), Some("a: string"));
        assert_eq!(active(1).as_deref(), Some("b: number"));
        assert_eq!(active(7), None);
        let none = lsp::SignatureHelp {
            signatures: Vec::new(),
            active_signature: None,
            active_parameter: None,
        };
        assert_eq!(Shown::new(none, 0), None);
    }
}
