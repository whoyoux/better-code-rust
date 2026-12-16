//! Proposals while typing. The server sends every name it knows, about a
//! thousand; here they are matched with the word, and the chosen one brings
//! its import. GPUI Kit shows the menu and drops answers about an older text.
use super::{FilePanel, Link, lsp, offset, position, shown, span};
use crate::editor::{Document, amend};
use futures::{FutureExt as _, StreamExt as _, stream::FuturesUnordered};
use gpui_kit::component::input::{CompletionProvider, EditorState, Enter, InputEditsEvent, Rope};
use gpui_kit::*;
use std::{cell::RefCell, collections::HashSet, ops::Range, rc::Rc, time::Duration};

/// Of the menu, and of the description beside or under it.
pub(super) const WIDTH: f32 = 360.;
/// Nobody reads further; the next letter makes a better list.
const SHOWN: usize = 80;
/// Described before the menu opens.
const DESCRIBED: usize = 12;
/// How long the menu waits for descriptions.
const PATIENCE: Duration = Duration::from_millis(120);
/// Asked again for an import when the user is already typing on.
const TRIES: usize = 5;

/// What the menu holds.
#[derive(Default)]
pub(crate) struct Offer {
    pub(super) word: String,
    items: Vec<Offered>,
}

#[derive(Clone)]
struct Offered {
    /// The text goes here and, after it was chosen, stands here.
    start: usize,
    text: String,
    item: lsp::CompletionItem,
    described: bool,
}

pub(super) struct Completer {
    pub(super) link: Rc<Link>,
    pub(super) offer: Rc<RefCell<Offer>>,
}

fn in_word(letter: char) -> bool {
    letter.is_alphanumeric() || letter == '_' || letter == '$'
}

/// Where the word before `offset` starts.
pub(super) fn word_start(text: &Rope, offset: usize) -> usize {
    let before = text.chars_at(offset).reversed();
    let length: usize = before
        .take_while(|letter| in_word(*letter))
        .map(char::len_utf8)
        .sum();
    offset - length
}

pub(super) fn word_at(text: &Rope, offset: usize) -> Range<usize> {
    let after = text.chars_at(offset);
    let length: usize = after
        .take_while(|letter| in_word(*letter))
        .map(char::len_utf8)
        .sum();
    word_start(text, offset)..offset + length
}

/// How well a name answers the word. Smaller is better.
fn score(name: &str, word: &str) -> Option<u8> {
    if name.starts_with(word) {
        return Some(0);
    }
    let same = |a: char, b: char| a == b || a.to_lowercase().eq(b.to_lowercase());
    let follows = |name: &str| {
        let mut letters = name.chars();
        word.chars()
            .all(|letter| letters.next().is_some_and(|other| same(letter, other)))
    };
    if follows(name) {
        return Some(1);
    }
    // At a part of the name: `Name` and `name` in `fileName` and `file_name`.
    let mut before = ' ';
    for (at, letter) in name.char_indices() {
        let part = (letter.is_uppercase() && !before.is_uppercase())
            || (!before.is_alphanumeric() && at > 0);
        if part && follows(&name[at..]) {
            return Some(2);
        }
        before = letter;
    }
    let mut letters = name.chars();
    let scattered = word
        .chars()
        .all(|letter| letters.any(|other| same(letter, other)));
    scattered.then_some(3)
}

fn name(item: &lsp::CompletionItem) -> &str {
    let name = item.filter_text.as_deref().unwrap_or(&item.label);
    // Names after a dot that becomes `?.` are matched with the dot.
    name.strip_prefix(['.', '#']).unwrap_or(name)
}

/// The best first, then in the order of the server.
fn rank(items: Vec<lsp::CompletionItem>, word: &str) -> Vec<lsp::CompletionItem> {
    let word = word.strip_prefix('#').unwrap_or(word);
    let mut found: Vec<_> = items
        .into_iter()
        .filter_map(|item| Some((score(name(&item), word)?, item)))
        .collect();
    let order = |item: &lsp::CompletionItem| {
        (
            item.sort_text.clone().unwrap_or_else(|| item.label.clone()),
            item.label.to_lowercase(),
        )
    };
    found.sort_by_cached_key(|(score, item)| (*score, order(item)));
    // Letters scattered over a name are a guess, for want of a better one.
    let best = found.first().map_or(0, |(score, _)| *score);
    found.retain(|(score, _)| *score < 3 || best == 3);
    found.truncate(SHOWN);
    found.into_iter().map(|(_, item)| item).collect()
}

/// What choosing the item does to this text.
fn place(text: &Rope, word: usize, cursor: usize, item: &lsp::CompletionItem) -> (usize, String) {
    match &item.text_edit {
        Some(lsp::CompletionTextEdit::Edit(edit)) if span(text, edit.range).end == cursor => {
            (offset(text, edit.range.start), edit.new_text.clone())
        }
        _ => {
            let new = item.insert_text.as_ref().unwrap_or(&item.label);
            (word, new.clone())
        }
    }
}

/// The kit does not say which item was chosen, only what was written where.
/// Two names from two modules look the same then, so the second one also
/// writes the letter before the word again.
fn offered(
    text: &Rope,
    word: usize,
    cursor: usize,
    items: Vec<lsp::CompletionItem>,
) -> Vec<Offered> {
    let mut known = HashSet::new();
    let mut offered = Vec::new();
    'items: for item in items {
        let (mut start, mut new) = place(text, word, cursor, &item);
        while !known.insert((start, new.clone())) {
            let Some(before) = text.chars_at(start).reversed().next() else {
                continue 'items;
            };
            start -= before.len_utf8();
            new.insert(0, before);
        }
        offered.push(Offered {
            start,
            text: new,
            item,
            described: false,
        });
    }
    offered
}

fn documentation(item: &lsp::CompletionItem) -> Option<lsp::Documentation> {
    let detail = item.detail.as_deref().unwrap_or_default();
    let detail = detail.split_whitespace().collect::<Vec<_>>().join(" ");
    let about = match &item.documentation {
        Some(lsp::Documentation::String(text)) => super::plain(text),
        Some(lsp::Documentation::MarkupContent(text)) => match text.kind {
            lsp::MarkupKind::PlainText => super::plain(&text.value),
            lsp::MarkupKind::Markdown => text.value.clone(),
        },
        None => String::new(),
    };
    // A narrow menu shows only the first line.
    let mut parts = Vec::new();
    if !detail.is_empty() && detail != item.label {
        parts.push(format!("`{}`", detail.replace('`', "'")));
    }
    if !about.trim().is_empty() {
        parts.push(about);
    }
    (!parts.is_empty()).then(|| {
        lsp::Documentation::MarkupContent(lsp::MarkupContent {
            kind: lsp::MarkupKind::Markdown,
            value: parts.join("\n\n"),
        })
    })
}

impl Offered {
    /// The item as the menu needs it.
    fn entry(&self, text: &Rope, cursor: usize) -> lsp::CompletionItem {
        let details = self.item.label_details.as_ref();
        let obsolete = |tags: &Vec<_>| tags.contains(&lsp::CompletionItemTag::DEPRECATED);
        lsp::CompletionItem {
            label: self.item.label.clone(),
            // Where it would be imported from.
            detail: details.and_then(|details| details.description.clone()),
            documentation: documentation(&self.item),
            deprecated: Some(
                self.item.deprecated == Some(true) || self.item.tags.as_ref().is_some_and(obsolete),
            ),
            text_edit: Some(lsp::CompletionTextEdit::Edit(lsp::TextEdit {
                range: shown(text, &(self.start..cursor)),
                new_text: self.text.clone(),
            })),
            ..Default::default()
        }
    }
}

impl CompletionProvider for Completer {
    fn completions(
        &self,
        text: &Rope,
        cursor: usize,
        trigger: lsp::CompletionContext,
        _: &mut Window,
        cx: &mut App,
    ) -> Task<Result<lsp::CompletionResponse>> {
        let nothing = || Task::ready(Ok(lsp::CompletionResponse::Array(Vec::new())));
        let start = word_start(text, cursor);
        let word = text.slice(start..cursor).to_string();
        if word.starts_with(|letter: char| letter.is_numeric()) {
            return nothing();
        }
        let invoked = trigger.trigger_kind == lsp::CompletionTriggerKind::INVOKED;
        let typed = text.chars_at(cursor).reversed().next();
        let sign = typed.filter(|typed| !invoked && !in_word(*typed));
        let question = self
            .link
            .document
            .ask::<lsp::request::Completion>(lsp::CompletionParams {
                text_document_position: self.link.about(text, cursor),
                work_done_progress_params: Default::default(),
                partial_result_params: Default::default(),
                context: Some(lsp::CompletionContext {
                    trigger_kind: match sign {
                        Some(_) => lsp::CompletionTriggerKind::TRIGGER_CHARACTER,
                        None => lsp::CompletionTriggerKind::INVOKED,
                    },
                    trigger_character: sign.map(String::from),
                }),
            });
        let (link, offer, text) = (self.link.clone(), self.offer.clone(), text.clone());
        let background = cx.background_executor().clone();
        cx.spawn(async move |_| {
            let ranking = background.spawn({
                let (text, word) = (text.clone(), word.clone());
                async move {
                    let items = match question.await.ok().flatten() {
                        None => Vec::new(),
                        Some(lsp::CompletionResponse::Array(items)) => items,
                        Some(lsp::CompletionResponse::List(list)) => list.items,
                    };
                    let items = rank(items, &word);
                    // The word is whole: Enter should end the line.
                    let whole = items.first().is_some_and(|item| {
                        item.label == word && item.label_details.is_none() && !invoked
                    });
                    if whole {
                        return Vec::new();
                    }
                    offered(&text, start, cursor, items)
                }
            });
            let mut items = ranking.await;
            let mut questions: FuturesUnordered<_> = (items.iter().take(DESCRIBED).enumerate())
                .map(|(i, offered)| {
                    let item = offered.item.clone();
                    link.document
                        .ask::<lsp::request::ResolveCompletionItem>(item)
                        .map(move |answer| (i, answer))
                })
                .collect();
            let mut late = background.timer(PATIENCE).fuse();
            loop {
                futures::select_biased! {
                    answer = questions.next() => match answer {
                        Some((i, Ok(item))) => {
                            items[i].item = item;
                            items[i].described = true;
                        }
                        Some((_, Err(_))) => {}
                        None => break,
                    },
                    () = late => break,
                }
            }
            drop(questions);
            let entries = items.iter().map(|item| item.entry(&text, cursor));
            let entries = entries.collect();
            *offer.borrow_mut() = Offer { word, items };
            Ok(lsp::CompletionResponse::Array(entries))
        })
    }

    fn is_completion_trigger(&self, _: usize, typed: &str, _: &mut App) -> bool {
        let mut letters = typed.chars();
        match (letters.next(), letters.next()) {
            (Some(letter), None) => in_word(letter) || ".\"'/@<#`".contains(letter),
            // The closing one was added by the editor.
            (Some('"'), Some('"')) => typed.len() == 2,
            _ => false,
        }
    }
}

impl FilePanel {
    /// Takes what is chosen in an open menu. The kit also does this for Enter,
    /// but then lets the key through and it breaks the line.
    pub(crate) fn choose(&self, window: &mut Window, cx: &mut App) -> bool {
        let Some(open) = self.document.as_ref().and_then(Document::open) else {
            return false;
        };
        open.editor.update(cx, |state, cx| {
            let enter = Enter {
                secondary: false,
                shift: false,
            };
            let menus = state.completion_menu_state().open || state.code_action_menu_state().open;
            menus && state.route_overlay_action(Box::new(enter), window, cx)
        })
    }

    /// A chosen proposal may need an import at the top of the file.
    pub(crate) fn proposal_written(
        &mut self,
        editor: &Entity<EditorState>,
        event: &InputEditsEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(open) = self.open_file().filter(|open| open.editor == *editor) else {
            return;
        };
        let [(edit, text)] = event.edits() else {
            return;
        };
        let offer = std::mem::take(&mut *open.hints.offer.borrow_mut());
        let length = edit.new_end_byte - edit.start_byte;
        let chosen = offer.items.into_iter().find(|offered| {
            // One letter without a word before it was typed.
            (!offer.word.is_empty() || offered.text.chars().nth(1).is_some())
                && offered.start == edit.start_byte
                && offered.text.len() == length
                && text.slice(edit.start_byte..edit.new_end_byte) == offered.text.as_str()
        });
        let Some((chosen, attached)) = chosen.zip(open.hints.attached.as_ref()) else {
            return;
        };
        let row = position(text, edit.start_byte).line;
        match &chosen.item.additional_text_edits {
            // About the lines above, which are still as they were.
            Some(edits) if edits.iter().all(|edit| edit.range.end.line < row) => {
                let edits = edits.clone();
                return write_import(editor, edits, window, cx);
            }
            None if chosen.described || chosen.item.label_details.is_none() => return,
            _ => {}
        }
        let (link, editor) = (attached.link.clone(), editor.clone());
        cx.spawn_in(window, async move |_, cx| {
            for _ in 0..TRIES {
                let question = cx.update(|_, cx| {
                    link.sync(editor.read(cx).text());
                    let item = chosen.item.clone();
                    let question = link
                        .document
                        .ask::<lsp::request::ResolveCompletionItem>(item);
                    (link.document.version(), question)
                });
                let Ok((version, question)) = question else {
                    return;
                };
                let Ok(item) = question.await else { continue };
                let written = cx.update(|window, cx| {
                    link.sync(editor.read(cx).text());
                    if link.document.version() != version {
                        return false;
                    }
                    let edits = item.additional_text_edits.unwrap_or_default();
                    write_import(&editor, edits, window, cx);
                    true
                });
                if written.unwrap_or(true) {
                    return;
                }
            }
        })
        .detach();
    }
}

fn write_import(
    editor: &Entity<EditorState>,
    edits: Vec<lsp::TextEdit>,
    window: &mut Window,
    cx: &mut App,
) {
    editor.update(cx, |state, cx| {
        if let Some(edits) = super::change::edits(state.text(), edits) {
            amend(state, &edits, window, cx);
        }
    });
}

#[cfg(feature = "visual-test")]
impl super::EditorHints {
    /// The labels in the open menu.
    pub(crate) fn proposals(&self, editor: &EditorState) -> Option<Vec<String>> {
        let menu = editor.completion_menu_state();
        let labels = menu.items.iter().map(|item| item.label.clone());
        menu.open.then(|| labels.collect())
    }
}

#[cfg(test)]
mod tests {
    use super::{lsp, offered, rank, word_start};
    use gpui_kit::component::input::Rope;

    fn item(label: &str, order: &str) -> lsp::CompletionItem {
        lsp::CompletionItem {
            label: label.into(),
            sort_text: Some(order.into()),
            ..Default::default()
        }
    }

    fn labels(items: &[(&str, &str)], word: &str) -> Vec<String> {
        let items = items.iter().map(|(label, order)| item(label, order));
        let found = rank(items.collect(), word);
        found.into_iter().map(|item| item.label).collect()
    }

    #[test]
    fn the_nearest_name_is_first() {
        let items = [
            ("profile", "11"),
            ("fileName", "15"),
            ("File", "15"),
            ("file", "16"),
            ("openFile", "11"),
            ("fickle", "11"),
            ("other", "11"),
        ];
        assert_eq!(
            labels(&items, "file"),
            ["fileName", "file", "File", "openFile"]
        );
        assert_eq!(
            labels(&items, "fle"),
            ["fickle", "openFile", "profile", "File", "fileName", "file"]
        );
        // Without a word: the order of the server.
        assert_eq!(
            labels(&[("b", "15"), ("a", "15"), ("c", "11")], ""),
            ["c", "a", "b"]
        );
        assert_eq!(labels(&[("żółw", "1"), ("ŻÓŁTY", "1")], "żó").len(), 2);
    }

    #[test]
    fn a_word_is_made_of_letters() {
        let text = Rope::from("a.$żó1 x");
        assert_eq!(word_start(&text, "a.$żó1".len()), 2);
        assert_eq!(word_start(&text, 2), 2);
        assert_eq!(word_start(&text, 0), 0);
    }

    #[test]
    fn the_same_name_from_two_modules_is_told_apart() {
        let text = Rope::from("ż = ar");
        let cursor = text.len();
        let items = vec![item("area", "16"), item("area", "16"), item("arc", "16")];
        let found = offered(&text, cursor - 2, cursor, items);
        let found: Vec<_> = found.iter().map(|o| (o.start, o.text.as_str())).collect();
        assert_eq!(
            found,
            [
                (cursor - 2, "area"),
                (cursor - 3, " area"),
                (cursor - 2, "arc")
            ]
        );
        // At the very beginning there is nothing to write again.
        let items = vec![item("area", "16"), item("area", "16")];
        assert_eq!(offered(&Rope::from("ar"), 0, 2, items).len(), 1);
    }

    #[test]
    fn an_item_may_replace_the_dot() {
        let text = Rope::from("a.ra");
        let range = lsp::Range::new(lsp::Position::new(0, 1), lsp::Position::new(0, 4));
        let mut optional = item("radius?", "11");
        optional.filter_text = Some(".radius".into());
        optional.text_edit = Some(lsp::CompletionTextEdit::Edit(lsp::TextEdit {
            range,
            new_text: "?.radius".into(),
        }));
        let items = rank(vec![optional], "ra");
        let found = offered(&text, 2, 4, items);
        assert_eq!((found[0].start, found[0].text.as_str()), (1, "?.radius"));
    }
}
