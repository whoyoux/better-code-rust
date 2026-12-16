//! A small line diff for the changes an agent proposes or makes.

use crate::theme::Palette;
use bc_i18n::ui as t;
use gpui_kit::component::{ActiveTheme as _, h_flex};
use gpui_kit::{App, Div, SharedString, div, prelude::*, px};

/// Unchanged lines kept around each change.
const CONTEXT: usize = 3;
/// Above this many line pairs the changed block is shown as removed, then added.
const PAIRS: usize = 2_000_000;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Mark {
    Same,
    Added,
    Removed,
    /// Unchanged lines left out.
    Gap,
}

pub(crate) struct Diff {
    /// With the number of the line in the new text, or in the old one when it
    /// was removed.
    pub lines: Vec<(Mark, String, usize)>,
    pub added: usize,
    pub removed: usize,
}

/// A line of a difference, all of one height for long lists.
pub(crate) fn row(mark: Mark, text: SharedString, p: &Palette, cx: &App) -> Div {
    let (sign, color, background) = match mark {
        Mark::Added => ("+", p.text, Some(p.diff_added)),
        Mark::Removed => ("−", p.text, Some(p.diff_removed)),
        Mark::Same => ("", p.text_muted, None),
        Mark::Gap => ("", p.secondary_label, None),
    };
    h_flex()
        .h(px(18.))
        .w_full()
        .px_2()
        .gap_2()
        .text_xs()
        .font_family(cx.theme().mono_font_family.clone())
        .text_color(color)
        .when_some(background, |s, background| s.bg(background))
        .child(div().flex_shrink_0().w(px(8.)).child(sign))
        .child(
            div()
                .flex_1()
                .min_w_0()
                .whitespace_nowrap()
                .overflow_hidden()
                .child(text),
        )
}

/// `old` is `None` for a new file.
pub(crate) fn diff(old: Option<&str>, new: &str) -> Diff {
    let old: Vec<&str> = old.map_or_else(Vec::new, |old| old.lines().collect());
    let new: Vec<&str> = new.lines().collect();
    let head = old.iter().zip(&new).take_while(|(a, b)| a == b).count();
    let tail = old[head..]
        .iter()
        .rev()
        .zip(new[head..].iter().rev())
        .take_while(|(a, b)| a == b)
        .count();
    let mut all: Vec<(Mark, &str)> = old[..head].iter().map(|l| (Mark::Same, *l)).collect();
    middle(
        &old[head..old.len() - tail],
        &new[head..new.len() - tail],
        &mut all,
    );
    all.extend(old[old.len() - tail..].iter().map(|l| (Mark::Same, *l)));

    let count = |mark| all.iter().filter(|(m, _)| *m == mark).count();
    let (added, removed) = (count(Mark::Added), count(Mark::Removed));
    let mut near = vec![false; all.len()];
    for (i, _) in all.iter().enumerate().filter(|(_, l)| l.0 != Mark::Same) {
        let end = (i + CONTEXT + 1).min(all.len());
        near[i.saturating_sub(CONTEXT)..end].fill(true);
    }
    let mut lines = Vec::new();
    let mut skipped = 0;
    let (mut before, mut after) = (0, 0);
    for ((mark, text), near) in all.into_iter().zip(near) {
        let number = if mark == Mark::Removed { before } else { after };
        before += usize::from(mark != Mark::Added);
        after += usize::from(mark != Mark::Removed);
        if near {
            if skipped > 0 {
                lines.push(gap(skipped));
                skipped = 0;
            }
            lines.push((mark, text.to_owned(), number));
        } else {
            skipped += 1;
        }
    }
    if skipped > 0 {
        lines.push(gap(skipped));
    }
    Diff {
        lines,
        added,
        removed,
    }
}

fn gap(lines: usize) -> (Mark, String, usize) {
    (Mark::Gap, t::unchanged_lines(lines), 0)
}

/// Longest common subsequence of the part that differs at both ends.
fn middle<'a>(old: &[&'a str], new: &[&'a str], out: &mut Vec<(Mark, &'a str)>) {
    let (n, m) = (old.len(), new.len());
    if n.saturating_mul(m) > PAIRS {
        out.extend(old.iter().map(|l| (Mark::Removed, *l)));
        out.extend(new.iter().map(|l| (Mark::Added, *l)));
        return;
    }
    // common[i][j]: length for old[i..] and new[j..].
    let width = m + 1;
    let mut common = vec![0u32; (n + 1) * width];
    for i in (0..n).rev() {
        for j in (0..m).rev() {
            common[i * width + j] = if old[i] == new[j] {
                common[(i + 1) * width + j + 1] + 1
            } else {
                common[(i + 1) * width + j].max(common[i * width + j + 1])
            };
        }
    }
    let (mut i, mut j) = (0, 0);
    while i < n || j < m {
        if i < n && j < m && old[i] == new[j] {
            out.push((Mark::Same, old[i]));
            (i, j) = (i + 1, j + 1);
        } else if i < n && (j == m || common[(i + 1) * width + j] >= common[i * width + j + 1]) {
            out.push((Mark::Removed, old[i]));
            i += 1;
        } else {
            out.push((Mark::Added, new[j]));
            j += 1;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn shown(diff: &Diff) -> Vec<String> {
        diff.lines
            .iter()
            .map(|(mark, line, _)| {
                let sign = match mark {
                    Mark::Added => "+",
                    Mark::Removed => "-",
                    Mark::Same => " ",
                    Mark::Gap => "",
                };
                format!("{sign}{line}")
            })
            .collect()
    }

    #[test]
    fn a_new_file_is_all_added() {
        let diff = diff(None, "a\nb\n");
        assert_eq!(shown(&diff), ["+a", "+b"]);
        assert_eq!((diff.added, diff.removed), (2, 0));
    }

    #[test]
    fn changes_keep_some_context_and_fold_the_rest() {
        let old: String = (1..=12).map(|i| format!("{i}\n")).collect();
        let new = old.replace("6\n", "six\n").replace("12\n", "12\n13\n");
        let diff = diff(Some(&old), &new);
        assert_eq!(
            shown(&diff),
            [
                "⋯ unchanged: 2",
                " 3",
                " 4",
                " 5",
                "-6",
                "+six",
                " 7",
                " 8",
                " 9",
                " 10",
                " 11",
                " 12",
                "+13",
            ]
        );
        assert_eq!((diff.added, diff.removed), (2, 1));
        // Every line can be found again in the text it came from.
        for (mark, line, number) in &diff.lines {
            let source = match mark {
                Mark::Gap => continue,
                Mark::Removed => &old,
                Mark::Added | Mark::Same => &new,
            };
            assert_eq!(source.lines().nth(*number), Some(line.as_str()));
        }
    }
}
