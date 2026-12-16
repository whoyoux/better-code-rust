//! The list above the composer: files of the project after `@` (CMP-13).
//! Only the name goes into the message. The agent works in the same folder
//! and opens the file itself.
use super::*;
use crate::theme::Palette;
use gpui_kit::{
    assets::IconName as Glyph,
    component::{Icon, Sizable as _, h_flex, v_flex},
    prelude::FluentBuilder as _,
};
use std::{ops::Range, sync::Arc};

/// Rows kept for a word; the best ones come first.
const SHOWN: usize = 50;
const ROW: f32 = 30.;

#[derive(Default)]
pub(super) struct Suggest {
    open: Option<Open>,
    /// The files last listed, shown at once while they are read again.
    files: Option<(PathBuf, Arc<Vec<String>>)>,
    /// Where the user closed the list. It stays closed for that word.
    dismissed: Option<usize>,
    reading: Option<Task<()>>,
    filtering: Option<Task<()>>,
    scroll: UniformListScrollHandle,
}

#[cfg(feature = "visual-test")]
impl Suggest {
    pub(super) fn labels(&self) -> Vec<String> {
        let rows = self.open.iter().flat_map(|open| &open.rows);
        rows.map(|row| row.label.to_string()).collect()
    }

    /// The word whose rows are shown.
    pub(super) fn settled(&self) -> Option<String> {
        let ready = self.filtering.as_ref().is_none_or(Task::is_ready);
        let open = self.open.as_ref().filter(|_| ready)?;
        Some(open.query.clone())
    }

    pub(super) fn chosen(&self) -> Option<usize> {
        self.open.as_ref().map(|open| open.chosen)
    }
}

struct Open {
    /// What a choice replaces, with the sign that opened the list.
    range: Range<usize>,
    query: String,
    rows: Vec<Row>,
    chosen: usize,
}

#[derive(Clone)]
struct Row {
    label: SharedString,
    detail: SharedString,
    insert: String,
}

/// The word with `@` that ends at the cursor, and what follows the sign.
fn mention(text: &str, cursor: usize) -> Option<(Range<usize>, &str)> {
    let before = text.get(..cursor)?;
    let start = before.rfind(char::is_whitespace).map_or(0, |at| {
        at + before[at..].chars().next().map_or(1, char::len_utf8)
    });
    let word = &before[start..];
    let opening = word.len() - word.trim_start_matches(['(', '[', '"', '\'']).len();
    let query = word[opening..].strip_prefix('@')?;
    // A second sign: an address or a package, not a file.
    (!query.contains('@')).then_some((start + opening..cursor, query))
}

/// How a path is written in a message.
fn reference(path: &str) -> String {
    if path.contains(char::is_whitespace) {
        format!("@\"{path}\" ")
    } else {
        format!("@{path} ")
    }
}

/// Higher is better; `None` when the letters are not all there in order.
/// Both must be in lower case.
fn score(query: &str, path: &str) -> Option<i32> {
    let name = path.rsplit('/').next().unwrap_or(path);
    let length = path.chars().count() as i32;
    if query.is_empty() {
        // Files near the top of the project first.
        return Some(-(path.matches('/').count() as i32) * 1_000 - length);
    }
    let base = if name == query {
        40_000
    } else if name.starts_with(query) {
        30_000
    } else if name.contains(query) {
        20_000
    } else if path.contains(query) {
        10_000
    } else {
        let mut letters = path.char_indices();
        let (mut first, mut last) = (None, 0);
        for wanted in query.chars() {
            let (at, _) = letters.find(|(_, letter)| *letter == wanted)?;
            first.get_or_insert(at);
            last = at;
        }
        // Letters close together are more likely meant.
        5_000 - (last - first.unwrap_or(0)) as i32 * 10
    };
    Some(base - length)
}

fn best(files: &[String], query: &str) -> Vec<Row> {
    let query = query.to_lowercase();
    let mut found: Vec<(i32, &String)> = files
        .iter()
        .filter_map(|path| Some((score(&query, &path.to_lowercase())?, path)))
        .collect();
    let order = |a: &(i32, &String), b: &(i32, &String)| (b.0, a.1).cmp(&(a.0, b.1));
    if found.len() > SHOWN {
        found.select_nth_unstable_by(SHOWN, order);
        found.truncate(SHOWN);
    }
    found.sort_by(order);
    found
        .into_iter()
        .map(|(_, path)| {
            let (folder, name) = path.rsplit_once('/').unwrap_or(("", path));
            Row {
                label: name.to_owned().into(),
                detail: folder.to_owned().into(),
                insert: reference(path),
            }
        })
        .collect()
}

impl Workspace {
    /// Call after the user changed the message.
    pub(super) fn suggest(&mut self, cx: &mut Context<Self>) {
        let (text, cursor) = {
            let input = self.input.read(cx);
            (input.value(), input.cursor())
        };
        let Some((range, query)) = mention(&text, cursor) else {
            self.suggest.dismissed = None;
            return self.close_suggest(cx);
        };
        if self.suggest.dismissed == Some(range.start) {
            return;
        }
        self.suggest.dismissed = None;
        let begins = self.suggest.open.is_none();
        let open = self.suggest.open.get_or_insert_with(|| Open {
            range: range.clone(),
            query: String::new(),
            rows: Vec::new(),
            chosen: 0,
        });
        open.range = range;
        open.query = query.to_owned();
        if begins {
            self.read_names(cx);
        }
        self.filter_files(cx);
    }

    fn read_names(&mut self, cx: &mut Context<Self>) {
        let Some(root) = self.chat_folder(&self.chats[self.active]) else {
            return;
        };
        if self
            .suggest
            .files
            .as_ref()
            .is_some_and(|(of, _)| *of != root)
        {
            self.suggest.files = None;
        }
        let request = self.engine.all_files(root.clone());
        self.suggest.reading = Some(cx.spawn(async move |this, cx| {
            let files = request.await.unwrap_or_default();
            let _ = this.update(cx, |this, cx| {
                this.suggest.files = Some((root, Arc::new(files)));
                this.filter_files(cx);
            });
        }));
    }

    fn filter_files(&mut self, cx: &mut Context<Self>) {
        let (Some(open), Some((_, files))) = (&self.suggest.open, &self.suggest.files) else {
            return;
        };
        let (files, query) = (files.clone(), open.query.clone());
        // A newer word replaces the task and with it the older answer.
        self.suggest.filtering = Some(cx.spawn(async move |this, cx| {
            let wanted = query.clone();
            let rows = cx
                .background_spawn(async move { best(&files, &wanted) })
                .await;
            let _ = this.update(cx, |this, cx| {
                if let Some(open) = this.suggest.open.as_mut().filter(|o| o.query == query) {
                    open.rows = rows;
                    open.chosen = 0;
                    this.suggest.scroll.scroll_to_item(0, ScrollStrategy::Top);
                    cx.notify();
                }
            });
        }));
    }

    pub(super) fn close_suggest(&mut self, cx: &mut Context<Self>) {
        if self.suggest.open.take().is_some() {
            self.suggest.filtering = None;
            cx.notify();
        }
    }

    /// The rows on screen; without any the keys belong to the text.
    fn suggesting(&mut self) -> Option<&mut Open> {
        self.suggest.open.as_mut().filter(|o| !o.rows.is_empty())
    }

    /// `true` when the key was for the list.
    pub(super) fn suggest_move(&mut self, by: isize, cx: &mut Context<Self>) -> bool {
        let Some(open) = self.suggesting() else {
            return false;
        };
        let count = open.rows.len() as isize;
        open.chosen = (open.chosen as isize + by).rem_euclid(count) as usize;
        let chosen = open.chosen;
        self.suggest
            .scroll
            .scroll_to_item(chosen, ScrollStrategy::Nearest);
        cx.notify();
        true
    }

    pub(super) fn suggest_dismiss(&mut self, cx: &mut Context<Self>) -> bool {
        let Some(start) = self.suggesting().map(|open| open.range.start) else {
            return false;
        };
        self.suggest.dismissed = Some(start);
        self.close_suggest(cx);
        true
    }

    pub(super) fn suggest_take(
        &mut self,
        row: Option<usize>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        let Some(open) = self.suggesting() else {
            return false;
        };
        let Some(insert) = open
            .rows
            .get(row.unwrap_or(open.chosen))
            .map(|row| row.insert.clone())
        else {
            return false;
        };
        let range = open.range.clone();
        self.close_suggest(cx);
        self.input.update(cx, |s, cx| {
            // The space after the name is there already.
            let spaced = s.value()[range.end..].starts_with(' ');
            let insert = if spaced { insert.trim_end() } else { &insert };
            s.set_selected_range(range, cx);
            s.replace(insert.to_owned(), window, cx);
            s.focus(window, cx);
        });
        true
    }

    /// Above the composer, over the conversation.
    pub(super) fn suggest_view(&self, p: &Palette, cx: &Context<Self>) -> Option<AnyElement> {
        let open = self.suggest.open.as_ref().filter(|o| !o.rows.is_empty())?;
        let (view, colors) = (cx.weak_entity(), p.clone());
        let count = open.rows.len();
        let list = uniform_list("suggestions", count, move |range, _, cx| {
            let Some(open) = view.upgrade().and_then(|view| {
                let open = view.read(cx).suggest.open.as_ref()?;
                let rows = open.rows.get(range.clone())?.to_vec();
                Some((open.chosen, rows))
            }) else {
                return Vec::new();
            };
            let (chosen, rows) = open;
            range
                .zip(rows)
                .map(|(i, row)| suggestion(i, row, i == chosen, view.clone(), &colors))
                .collect()
        })
        .track_scroll(&self.suggest.scroll)
        .h(px(ROW * count.min(8) as f32))
        .w_full();
        Some(
            v_flex()
                .id("suggest")
                .absolute()
                .left_0()
                .bottom(relative(1.))
                .w_full()
                .mb_1p5()
                .p_1()
                .rounded(px(12.))
                .border_1()
                .border_color(p.border)
                .bg(p.card)
                .shadow_lg()
                .occlude()
                .child(list)
                .into_any_element(),
        )
    }
}

fn suggestion(
    i: usize,
    row: Row,
    chosen: bool,
    view: WeakEntity<Workspace>,
    p: &Palette,
) -> AnyElement {
    h_flex()
        .id(("suggestion", i))
        .h(px(ROW))
        .w_full()
        .px_2()
        .gap_2()
        .rounded(px(8.))
        .cursor_pointer()
        .text_sm()
        .when(chosen, |s| s.bg(p.row_selected))
        .hover(|s| s.bg(p.row_hover))
        .child(
            Icon::new(Glyph::File)
                .xsmall()
                .text_color(p.secondary_label),
        )
        .child(
            div()
                .flex_shrink_0()
                .max_w(relative(0.6))
                .truncate()
                .child(row.label),
        )
        .child(
            div()
                .flex_1()
                .min_w_0()
                .truncate()
                .text_xs()
                .text_color(p.text_muted)
                .child(row.detail),
        )
        // The composer keeps the keyboard.
        .on_mouse_down(MouseButton::Left, |_, window, _| window.prevent_default())
        .on_click(move |_, window, cx| {
            let _ = view.update(cx, |this, cx| this.suggest_take(Some(i), window, cx));
        })
        .into_any_element()
}

#[cfg(test)]
mod tests {
    use super::{best, mention, reference};

    #[test]
    fn a_mention_is_the_word_at_the_cursor() {
        let found = |text: &str| mention(text, text.len()).map(|(r, q)| (r.start, q.to_owned()));
        assert_eq!(found("see @src/ma"), Some((4, "src/ma".into())));
        assert_eq!(found("@"), Some((0, String::new())));
        assert_eq!(found("zażółć\u{a0}(@ż"), Some((13, "ż".into())));
        assert_eq!(found("me@example.com"), None);
        assert_eq!(found("@types/node@20"), None);
        assert_eq!(found("@src/lib.rs "), None);
        // In the middle of a text only what is before the cursor counts.
        assert_eq!(mention("@lib and more", 4), Some((0..4, "lib")));
    }

    #[test]
    fn names_come_before_folders_and_scattered_letters() {
        let files = [
            "docs/library/index.md",
            "src/lib.rs",
            "a/long/index/block.rs",
            "Zażółć gęślą.txt",
        ]
        .map(String::from);
        let names = |query: &str| -> Vec<String> {
            best(&files, query)
                .into_iter()
                .map(|row| row.insert.trim().to_owned())
                .collect()
        };
        let found = names("LIB");
        assert_eq!(found[..2], ["@src/lib.rs", "@docs/library/index.md"]);
        assert_eq!(names("zażółć"), ["@\"Zażółć gęślą.txt\""]);
        assert_eq!(names("").len(), 4);
        assert!(names("qq").is_empty());
        assert_eq!(reference("a b.rs"), "@\"a b.rs\" ");
    }
}
