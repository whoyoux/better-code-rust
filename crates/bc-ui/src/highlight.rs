//! Colors of the file being edited (GIT-11). The file is read in the
//! background from the top down. An edit is read again from its line until the
//! code below means the same as before, so a key press in a long file costs a
//! few lines, not the file.
use crate::code::{Language, Parser, Span, State, style};
use gpui_kit::component::input::{
    EditorState, FoldRange, HighlightStyleResolver, InputEdit, InputHighlighter,
    InputHighlighterFactory, Rope, RopeExt as _,
};
use gpui_kit::{Context, HighlightStyle, SharedString, Task, Window};
use std::{
    cell::RefCell,
    collections::BTreeSet,
    ops::Range,
    rc::Rc,
    sync::Arc,
    time::{Duration, Instant},
};

/// Lines between two remembered states.
const EVERY: usize = 16;
/// How long one part is read before it is shown. It grows from the first,
/// which should come as fast as a key press, to the last, which keeps a long
/// file from repainting the window all the time.
const FIRST: Duration = Duration::from_millis(8);
const LONGEST: Duration = Duration::from_millis(200);

/// Where the reader was before a line.
type Mark = (usize, Arc<State>);

pub(crate) struct Reader {
    language: Language,
    text: Rope,
    lines: Vec<Vec<Span>>,
    /// Ordered. The lines from a mark to the next mark, or to a line in `todo`,
    /// have the colors that follow from its state.
    marks: Vec<Mark>,
    /// Lines to read from.
    todo: BTreeSet<usize>,
}

/// Lines to read in the background.
struct Job {
    text: Rope,
    /// The first line to read, and the state before it.
    start: Mark,
    /// The line that changed, at or after the start.
    changed: usize,
    /// Marks after it: at one with the same state the rest is known.
    ahead: Vec<Mark>,
}

struct Part {
    start: usize,
    lines: Vec<Vec<Span>>,
    marks: Vec<Mark>,
    /// The state after the last line, when there is more to read.
    more: Option<Arc<State>>,
}

impl Reader {
    pub(crate) fn new(language: Language) -> Self {
        Self {
            language,
            text: Rope::default(),
            lines: Vec::new(),
            marks: Vec::new(),
            todo: BTreeSet::new(),
        }
    }

    #[cfg_attr(not(feature = "visual-test"), expect(dead_code))]
    pub(crate) fn settled(&self) -> bool {
        self.todo.is_empty()
    }

    fn edit(&mut self, edit: &InputEdit, text: &Rope) {
        let (start, old, new) = (
            edit.start_position,
            edit.old_end_position,
            edit.new_end_position,
        );
        self.text = text.clone();
        if old.row >= self.lines.len()
            || self.lines.len() + new.row - old.row != text.lines_len()
            || start.row > new.row
        {
            self.lines = vec![Vec::new(); text.lines_len()];
            self.marks.clear();
            self.todo = BTreeSet::from([0]);
            return;
        }
        // Until the line is read the text around the edit keeps its colors,
        // and what is typed takes the color of what it is typed to.
        let mut head = self.lines[start.row].clone();
        head.retain_mut(|(range, _)| {
            range.end = range.end.min(start.column);
            range.start < range.end
        });
        let tail = self.lines[old.row].iter().filter_map(|(range, kind)| {
            let range = range.start.max(old.column)..range.end;
            let moved = |at: usize| at - old.column + new.column;
            (!range.is_empty()).then(|| (moved(range.start)..moved(range.end), *kind))
        });
        let tail: Vec<Span> = tail.collect();
        let mut changed = vec![Vec::new(); new.row - start.row + 1];
        if start.row == new.row {
            if let Some((last, _)) = head.last_mut().filter(|(r, _)| r.end == start.column) {
                last.end = new.column;
            }
            head.extend(tail);
            changed[0] = head;
        } else {
            changed[0] = head;
            changed[new.row - start.row] = tail;
        }
        self.lines.splice(start.row..=old.row, changed);

        let moved = |row: usize| row - old.row + new.row;
        self.marks.retain_mut(|(row, _)| {
            let kept = *row <= start.row || *row > old.row;
            if *row > old.row {
                *row = moved(*row);
            }
            kept
        });
        let todo = std::mem::take(&mut self.todo);
        self.todo.extend(todo.into_iter().map(|row| match row {
            row if row > old.row => moved(row),
            row => row.min(start.row),
        }));
        self.todo.insert(start.row);
    }

    fn next(&self) -> Option<Job> {
        let changed = *self.todo.first()?;
        let after = self.marks.partition_point(|(row, _)| *row <= changed);
        let start = match after.checked_sub(1) {
            Some(mark) => self.marks[mark].clone(),
            None => (0, Arc::new(State::new(self.language))),
        };
        Some(Job {
            text: self.text.clone(),
            start,
            changed,
            ahead: self.marks[after..].to_vec(),
        })
    }

    fn apply(&mut self, part: Part) {
        let end = part.start + part.lines.len();
        self.lines.splice(part.start..end, part.lines);
        self.todo.retain(|row| !(part.start..end).contains(row));
        let from = self.marks.partition_point(|(row, _)| *row < part.start);
        let mut to = self.marks.partition_point(|(row, _)| *row < end);
        let mut marks = part.marks;
        if let Some(state) = part.more {
            to = self.marks.partition_point(|(row, _)| *row <= end);
            marks.push((end, state));
            self.todo.insert(end);
        }
        self.marks.splice(from..to, marks);
    }

    /// Runs that cover the bytes of `range`, as the editor asks for them.
    fn styles(&self, range: &Range<usize>) -> Vec<(Range<usize>, HighlightStyle)> {
        let mut runs = Vec::new();
        let mut at = range.start;
        let mut row = self.text.offset_to_point(range.start).row;
        while at < range.end && row < self.lines.len() {
            let line = self.text.line_start_offset(row);
            for (span, kind) in &self.lines[row] {
                let from = (line + span.start).max(at);
                let to = (line + span.end).min(range.end);
                if from >= to {
                    continue;
                }
                if at < from {
                    runs.push((at..from, HighlightStyle::default()));
                }
                runs.push((from..to, style(*kind)));
                at = to;
            }
            row += 1;
        }
        if at < range.end {
            runs.push((at..range.end, HighlightStyle::default()));
        }
        runs
    }
}

impl Job {
    fn run(self, time: Duration) -> Part {
        let started = Instant::now();
        let (start, state) = self.start;
        let mut parser = Parser::from(State::clone(&state));
        let mut ahead = self.ahead.into_iter().peekable();
        let total = self.text.lines_len();
        let mut part = Part {
            start,
            lines: Vec::new(),
            marks: Vec::new(),
            more: None,
        };
        for row in start..total {
            while ahead.next_if(|(mark, _)| *mark < row).is_some() {}
            if row > self.changed
                && let Some((_, known)) = ahead.next_if(|(mark, _)| *mark == row)
                && *known == parser.state
            {
                return part;
            }
            if row > self.changed && started.elapsed() >= time {
                part.more = Some(Arc::new(parser.state));
                return part;
            }
            if (row - start).is_multiple_of(EVERY) {
                part.marks.push((row, Arc::new(parser.state.clone())));
            }
            let mut line = self.text.slice_line(row).to_string();
            if row + 1 < total {
                line.push('\n');
            }
            part.lines.push(parser.line(&line));
        }
        part
    }
}

struct Highlighter {
    reader: Rc<RefCell<Reader>>,
    /// The reading in progress. An edit replaces it.
    reading: Option<Task<()>>,
}

/// Gives an editor the colors of `reader`.
pub(crate) fn factory(reader: Rc<RefCell<Reader>>) -> InputHighlighterFactory {
    Rc::new(move |_| {
        let highlighter = Highlighter {
            reader: reader.clone(),
            reading: None,
        };
        Some(Box::new(highlighter) as Box<dyn InputHighlighter>)
    })
}

impl InputHighlighter for Highlighter {
    fn language(&self) -> SharedString {
        SharedString::default()
    }

    fn update(
        &mut self,
        edit: Option<InputEdit>,
        text: &Rope,
        _: bool,
        _: &mut Window,
        cx: &mut Context<EditorState>,
    ) {
        if let Some(edit) = edit {
            self.reader.borrow_mut().edit(&edit, text);
        }
        let reader = self.reader.clone();
        self.reading = Some(cx.spawn(async move |editor, cx| {
            let mut time = FIRST;
            loop {
                let Some(job) = reader.borrow().next() else {
                    break;
                };
                let part = cx.background_executor().spawn(async move { job.run(time) });
                let part = part.await;
                reader.borrow_mut().apply(part);
                if editor.update(cx, |_, cx| cx.notify()).is_err() {
                    break;
                }
                time = (time * 2).min(LONGEST);
            }
        }));
    }

    fn styles(
        &self,
        range: &Range<usize>,
        _: &dyn HighlightStyleResolver,
    ) -> Vec<(Range<usize>, HighlightStyle)> {
        self.reader.borrow().styles(range)
    }

    fn fold_ranges(&self, _: &Rope) -> Vec<FoldRange> {
        Vec::new()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn change(reader: &mut Reader, range: Range<usize>, with: &str) {
        let old = reader.text.clone();
        let mut text = old.clone();
        text.replace(range.clone(), with);
        let end = range.start + with.len();
        let edit = InputEdit {
            start_byte: range.start,
            old_end_byte: range.end,
            new_end_byte: end,
            start_position: old.offset_to_point(range.start),
            old_end_position: old.offset_to_point(range.end),
            new_end_position: text.offset_to_point(end),
        };
        reader.edit(&edit, &text);
    }

    /// Reads to the end; returns how many lines that took.
    fn read(reader: &mut Reader, time: Duration) -> usize {
        let mut count = 0;
        while let Some(job) = reader.next() {
            let part = job.run(time);
            count += part.lines.len();
            reader.apply(part);
        }
        count
    }

    fn opened(code: &str) -> Reader {
        let mut reader = Reader::new(Language::of_file("a.rs", code).unwrap());
        change(&mut reader, 0..0, code);
        reader
    }

    fn check(reader: &Reader) {
        let mut whole = opened(&reader.text.to_string());
        read(&mut whole, LONGEST);
        assert_eq!(reader.lines, whole.lines);
        assert_eq!(reader.lines.len(), reader.text.lines_len());
        assert!(reader.marks.is_sorted_by(|a, b| a.0 < b.0));
    }

    #[test]
    fn an_edit_is_read_again_only_until_the_code_means_the_same() {
        let code = "fn one() { let a = 1; }\n".repeat(400);
        let mut reader = opened(&code);
        assert_eq!(read(&mut reader, LONGEST), 401);
        // A word in the middle, a new line, and lines taken away.
        for (range, with) in [(4800..4802, "mod"), (4800..4800, "\n"), (2400..2496, "")] {
            change(&mut reader, range, with);
            let lines = read(&mut reader, LONGEST);
            assert!(lines <= 2 * EVERY + 2, "{lines} lines");
            check(&reader);
        }
        // An open comment changes everything below, and closing it, too.
        change(&mut reader, 0..0, "/* ");
        assert!(read(&mut reader, LONGEST) > 390);
        check(&reader);
        change(&mut reader, 0..3, "");
        read(&mut reader, LONGEST);
        check(&reader);
    }

    #[test]
    fn edits_during_the_reading_end_with_the_right_colors() {
        let code = "/* a\nb */ fn one() {}\nlet s = \"x\ny\"; // ż\n\n".repeat(60);
        let mut reader = opened(&code);
        let mut seed = 7usize;
        let with = ["", "/*", "*/", "\"", "\n", "fn x() {\n}\n", "ż"];
        for step in 0..300 {
            // One part of one line at a time, then an edit anywhere.
            for _ in 0..step % 4 {
                if let Some(job) = reader.next() {
                    reader.apply(job.run(Duration::ZERO));
                }
            }
            let mut random = |below: usize| {
                seed = seed.wrapping_mul(1_103_515_245).wrapping_add(12_345) % (1 << 31);
                (seed >> 8) % below
            };
            let text = reader.text.to_string();
            let floor = |mut at: usize| {
                while !text.is_char_boundary(at) {
                    at -= 1;
                }
                at
            };
            let from = random(text.len() + 1);
            let to = floor((from + random(30)).min(text.len()));
            change(&mut reader, floor(from).min(to)..to, with[random(7)]);
            assert_eq!(reader.lines.len(), reader.text.lines_len());
        }
        read(&mut reader, Duration::ZERO);
        check(&reader);
    }

    #[test]
    fn typing_keeps_the_colors_until_the_line_is_read() {
        let mut reader = opened("let a = 1; // note\n");
        read(&mut reader, LONGEST);
        let before = reader.lines[0].clone();
        change(&mut reader, 15..15, "x");
        let (last, kind) = reader.lines[0].last().unwrap();
        assert_eq!((last.end, *kind), (19, before.last().unwrap().1));
        // Runs cover the whole range, in order.
        let runs = reader.styles(&(2..17));
        assert_eq!((runs[0].0.start, runs.last().unwrap().0.end), (2, 17));
        assert!(runs.windows(2).all(|r| r[0].0.end == r[1].0.start));
    }
}
