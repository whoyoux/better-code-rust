//! The places where a name is used, under the editor.
use super::{FilePanel, Goal, change::Note, lsp, place_in, span, uri_file};
use crate::{
    editor::Document,
    theme::{Palette, palette},
};
use bc_engine::FileView;
use bc_i18n::ui as t;
use gpui_kit::component::{
    ActiveTheme as _, Icon, Sizable as _,
    button::{Button, ButtonVariants as _},
    h_flex,
    input::{Rope, RopeExt as _},
    v_flex,
};
use gpui_kit::{assets::IconName as Glyph, prelude::FluentBuilder as _, *};
use std::{collections::BTreeMap, ops::Range, path::PathBuf, rc::Rc};

/// More places than anybody looks through.
const PLACES: usize = 2_000;
/// Files read for the text of their lines.
const FILES: usize = 300;
const ROW: f32 = 22.;

pub(super) struct Usages {
    name: String,
    places: usize,
    files: usize,
    rows: Rc<Vec<Row>>,
    /// The last place the user went to.
    chosen: Option<usize>,
    scroll: UniformListScrollHandle,
}

enum Row {
    File {
        path: SharedString,
        places: usize,
    },
    Place {
        path: PathBuf,
        range: lsp::Range,
        text: SharedString,
        mark: Range<usize>,
    },
}

/// The line without its indentation, and the name in it.
fn line(text: &Rope, range: lsp::Range) -> (String, Range<usize>) {
    let found = span(text, range);
    let row = text.offset_to_point(found.start).row;
    let start = text.line_start_offset(row);
    let end = text.line_end_offset(row);
    let line = text.slice(start..end).to_string();
    let blank = line.len() - line.trim_start().len();
    let at = |offset: usize| offset.min(end).saturating_sub(start + blank);
    let mark = at(found.start)..at(found.end);
    (line.trim().to_owned(), mark)
}

impl FilePanel {
    pub(crate) fn find_usages(&mut self, cx: &mut Context<Self>) {
        let Some(open) = self.open_file() else { return };
        let Some(attached) = &open.hints.attached else {
            return;
        };
        let state = open.editor.read(cx);
        let (text, cursor) = (state.text().clone(), state.cursor());
        let question =
            attached
                .link
                .document
                .ask::<lsp::request::References>(lsp::ReferenceParams {
                    text_document_position: attached.link.about(&text, cursor),
                    work_done_progress_params: Default::default(),
                    partial_result_params: Default::default(),
                    context: lsp::ReferenceContext {
                        include_declaration: true,
                    },
                });
        let (engine, root) = (self.engine.clone(), self.root.clone());
        let here = self.document.as_ref().map(|d| d.path.clone());
        self.server.asking = Some(cx.spawn(async move |this, cx| {
            let answer = question.await;
            let mut files: BTreeMap<PathBuf, Vec<lsp::Range>> = BTreeMap::new();
            for place in answer.ok().flatten().unwrap_or_default() {
                if let Some(path) = uri_file(&place.uri) {
                    files.entry(path).or_default().push(place.range);
                }
            }
            let places = files.values().map(Vec::len).sum();
            let count = files.len();
            let (mut rows, mut name) = (Vec::new(), String::new());
            for (i, (path, mut ranges)) in files.into_iter().enumerate() {
                if rows.len() > PLACES {
                    break;
                }
                let (shown, outside) = place_in(&root, &path);
                let text = if here.as_ref() == Some(&shown) {
                    Some(text.clone())
                } else if i < FILES {
                    let (folder, file) = match &outside {
                        None => (root.clone(), super::relative(&shown)),
                        Some(folder) => {
                            let name = path.file_name().unwrap_or_default();
                            (folder.clone(), name.into())
                        }
                    };
                    match engine.read_file(folder, file).await {
                        Ok(FileView::Text(found)) => Some(Rope::from(found.text.as_str())),
                        _ => None,
                    }
                } else {
                    None
                };
                ranges.sort_by_key(|range| range.start);
                rows.push(Row::File {
                    path: shown.into(),
                    places: ranges.len(),
                });
                for range in ranges {
                    let (text, mark) = text
                        .as_ref()
                        .map(|text| line(text, range))
                        .unwrap_or_default();
                    if name.is_empty() {
                        name = text.get(mark.clone()).unwrap_or_default().to_owned();
                    }
                    rows.push(Row::Place {
                        path: path.clone(),
                        range,
                        text: text.into(),
                        mark,
                    });
                }
            }
            let _ = this.update(cx, |this, cx| {
                if places == 0 {
                    this.server.note = Some(Note::say(t::usages_none()));
                } else {
                    this.server.usages = Some(Usages {
                        name,
                        places,
                        files: count,
                        rows: Rc::new(rows),
                        chosen: None,
                        scroll: UniformListScrollHandle::new(),
                    });
                }
                cx.notify();
            });
        }));
    }

    pub(crate) fn close_usages(&mut self, cx: &mut Context<Self>) {
        self.server.usages = None;
        cx.notify();
    }

    fn open_usage(&mut self, row: usize, window: &mut Window, cx: &mut Context<Self>) {
        let Some(usages) = &mut self.server.usages else {
            return;
        };
        let rows = usages.rows.clone();
        if let Some(Row::Place { path, range, .. }) = rows.get(row) {
            usages.chosen = Some(row);
            self.go(path, Goal::Range(*range), window, cx);
            if let Some(open) = self.document.as_ref().and_then(Document::open) {
                open.editor.update(cx, |state, cx| state.focus(window, cx));
            }
            cx.notify();
        }
    }

    pub(crate) fn usages(&self, p: &Palette, cx: &Context<Self>) -> Option<AnyElement> {
        let usages = self.server.usages.as_ref()?;
        let rows = usages.rows.clone();
        let chosen = usages.chosen;
        let count = rows.len();
        let panel = cx.weak_entity();
        let height = (count as f32 * ROW).clamp(ROW * 3., ROW * 9.);
        let list = uniform_list("usages", count, move |range, _, cx| {
            let p = palette(cx);
            let mono = cx.theme().mono_font_family.clone();
            range
                .map(|i| {
                    let row = h_flex()
                        .id(i)
                        .h(px(ROW))
                        .w_full()
                        .px_2()
                        .gap_2()
                        .rounded(px(4.))
                        .text_xs();
                    match &rows[i] {
                        Row::File { path, places } => row
                            .text_color(p.text_muted)
                            .child(div().min_w_0().truncate().child(path.clone()))
                            .child(places.to_string()),
                        Row::Place {
                            range, text, mark, ..
                        } => {
                            let panel = panel.clone();
                            let style = HighlightStyle {
                                background_color: Some(p.accent.opacity(0.25)),
                                ..Default::default()
                            };
                            let mark = (!mark.is_empty()).then(|| (mark.clone(), style));
                            row.cursor_pointer()
                                .font_family(mono.clone())
                                .text_color(p.text)
                                .when(chosen == Some(i), |s| s.bg(p.control))
                                .hover(|s| s.bg(p.control))
                                .on_click(move |_, window, cx| {
                                    let _ =
                                        panel.update(cx, |this, cx| this.open_usage(i, window, cx));
                                })
                                .child(
                                    div()
                                        .flex_shrink_0()
                                        .min_w(px(28.))
                                        .text_right()
                                        .text_color(p.line_number)
                                        .child((range.start.line + 1).to_string()),
                                )
                                .child(
                                    div()
                                        .flex_1()
                                        .min_w_0()
                                        .whitespace_nowrap()
                                        .overflow_hidden()
                                        .child(StyledText::new(text.clone()).with_highlights(mark)),
                                )
                        }
                    }
                })
                .collect()
        })
        .track_scroll(&usages.scroll)
        .h(px(height));
        let title = t::usages_title(
            &usages.name,
            t::usages_places(usages.places as u64),
            t::in_files(usages.files as u64),
        );
        Some(
            v_flex()
                .w_full()
                .flex_shrink_0()
                .border_t_1()
                .border_color(cx.theme().border)
                .child(
                    h_flex()
                        .h(px(28.))
                        .px_2()
                        .gap_1()
                        .text_xs()
                        .text_color(p.text_muted)
                        .child(div().flex_1().min_w_0().truncate().child(title))
                        .child(
                            Button::new("usages-close")
                                .ghost()
                                .xsmall()
                                .icon(Icon::new(Glyph::X))
                                .tooltip(t::close())
                                .on_click(cx.listener(|this, _, _, cx| this.close_usages(cx))),
                        ),
                )
                .child(list)
                .into_any_element(),
        )
    }
}

#[cfg(feature = "visual-test")]
impl FilePanel {
    /// Files and places in the list.
    pub(crate) fn usage_counts(&self) -> Option<(usize, usize)> {
        let usages = self.server.usages.as_ref()?;
        Some((usages.files, usages.places))
    }

    pub(crate) fn press_usage(&mut self, row: usize, window: &mut Window, cx: &mut Context<Self>) {
        self.open_usage(row, window, cx);
    }
}

#[cfg(test)]
mod tests {
    use super::{Rope, line, lsp};

    #[test]
    fn a_line_shows_where_the_name_is() {
        let text = Rope::from("a\n\t  '🦀' + pole; \n");
        let range = lsp::Range::new(lsp::Position::new(1, 10), lsp::Position::new(1, 14));
        let (found, mark) = line(&text, range);
        assert_eq!(found, "'🦀' + pole;");
        assert_eq!(&found[mark], "pole");
    }
}
