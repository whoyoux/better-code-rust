//! Reading PDF files in the file panel (PNL-07). `bc-platform` opens and
//! draws them; places on a page are in points from its upper left corner.
use crate::search;
use futures::future::BoxFuture;
use std::{ops::Range, sync::Arc};

/// The bytes of an open file stay in memory, its pages do not.
pub const MAX_PDF_BYTES: u64 = 256 * 1024 * 1024;

pub enum PdfOpen {
    Ready(Arc<dyn PdfDocument>),
    /// No password or a wrong one was given.
    Password,
    Invalid,
    TooLarge,
}

/// An open file. Nothing in it runs by itself: no scripts, no links.
pub trait PdfDocument: Send + Sync {
    fn pages(&self) -> &[PageSize];
    /// The page in `scale` pixels per point, or fewer when that is too many.
    /// `None` when it cannot be drawn. A dropped request is not carried out.
    fn draw(&self, page: usize, scale: f32) -> BoxFuture<'static, Option<PageImage>>;
    fn text(&self, page: usize) -> BoxFuture<'static, Option<PageText>>;
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct PageSize {
    pub width: f32,
    pub height: f32,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PageImage {
    pub width: u32,
    pub height: u32,
    pub bgra: Vec<u8>,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Area {
    pub left: f32,
    pub top: f32,
    pub right: f32,
    pub bottom: f32,
}

/// The text of a page in the order the file draws it.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct PageText {
    pub text: String,
    pub letters: Vec<Letter>,
}

/// Spaces and line breaks the file only implies have no letter.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Letter {
    /// Where it begins in [`PageText::text`].
    pub at: usize,
    pub area: Area,
}

impl PageText {
    /// The place in the text nearest to a point: before or after a letter.
    pub fn nearest(&self, x: f32, y: f32) -> usize {
        let away = |from: f32, to: f32, at: f32| (from - at).max(at - to).max(0.);
        let nearest = self.letters.iter().enumerate().min_by(|(_, a), (_, b)| {
            // Another line is farther than another column of the same one.
            let far = |l: &Letter| {
                let a = l.area;
                away(a.left, a.right, x) + away(a.top, a.bottom, y) * 4.
            };
            far(a).total_cmp(&far(b))
        });
        let Some((index, letter)) = nearest else {
            return 0;
        };
        if x < (letter.area.left + letter.area.right) * 0.5 {
            letter.at
        } else {
            self.end(index)
        }
    }

    /// Where letter `index` ends, without an implied space after it.
    fn end(&self, index: usize) -> usize {
        let at = self.letters[index].at;
        let next = self
            .letters
            .get(index + 1)
            .map_or(self.text.len(), |l| l.at);
        let own = self.text[at..next].trim_end_matches(['\n', ' ']);
        // A letter may be a space itself.
        let first = self.text[at..].chars().next().map_or(0, char::len_utf8);
        at + own.len().max(first)
    }

    /// The word around a place in the text.
    pub fn word(&self, at: usize) -> Range<usize> {
        let part = |c: char| c.is_alphanumeric() || c == '_';
        let before = self.text[..at].trim_end_matches(part).len();
        let after = &self.text[at..];
        before..at + (after.len() - after.trim_start_matches(part).len())
    }

    /// What to paint over for a part of the text, one area for a line.
    pub fn areas(&self, range: &Range<usize>) -> Vec<Area> {
        let from = self.letters.partition_point(|l| l.at < range.start);
        let mut areas: Vec<Area> = Vec::new();
        for letter in self.letters[from..].iter().take_while(|l| l.at < range.end) {
            let next = letter.area;
            match areas.last_mut() {
                Some(last) if follows(last, &next) => {
                    last.left = last.left.min(next.left);
                    last.right = last.right.max(next.right);
                    last.top = last.top.min(next.top);
                    last.bottom = last.bottom.max(next.bottom);
                }
                _ => areas.push(next),
            }
        }
        areas
    }

    /// Where `typed` is, as [`search::find`] compares it. Spaces also stand
    /// for line breaks.
    pub fn find(&self, typed: &str) -> Vec<Range<usize>> {
        let needle: Vec<&str> = typed.split_whitespace().collect();
        let needle = search::fold(&needle.join(" "));
        search::find(&self.text.replace('\n', " "), &[needle])
    }
}

/// `next` continues the line of `area`.
fn follows(area: &Area, next: &Area) -> bool {
    let height = (area.bottom - area.top).min(next.bottom - next.top);
    let shared = area.bottom.min(next.bottom) - area.top.max(next.top);
    shared > height * 0.5
        && next.left < area.right + height * 2.
        && next.right > area.left - height * 2.
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Letters 10 wide and 10 high, lines 20 apart.
    fn page(text: &str) -> PageText {
        let (mut x, mut y) = (0., 0.);
        let mut letters = Vec::new();
        for (at, c) in text.char_indices() {
            if c == '\n' {
                (x, y) = (0., y + 20.);
                continue;
            }
            if c != ' ' {
                let (right, bottom) = (x + 10., y + 10.);
                let area = Area {
                    left: x,
                    top: y,
                    right,
                    bottom,
                };
                letters.push(Letter { at, area });
            }
            x += 10.;
        }
        PageText {
            text: text.into(),
            letters,
        }
    }

    #[test]
    fn a_point_is_before_or_after_the_nearest_letter() {
        let page = page("żółw i\nkot");
        assert_eq!(page.nearest(-50., 5.), 0);
        assert_eq!(page.nearest(12., 5.), 2);
        assert_eq!(page.nearest(18., 5.), 4);
        // After the last letter of a line, not before the next one.
        assert_eq!(&page.text[..page.nearest(500., 3.)], "żółw i");
        assert_eq!(page.nearest(500., 500.), page.text.len());
        assert_eq!(PageText::default().nearest(1., 1.), 0);
        assert_eq!(&page.text[page.word(4)], "żółw");
        assert_eq!(&page.text[page.word(page.text.len())], "kot");
    }

    #[test]
    fn a_selection_has_one_area_for_a_line() {
        let page = page("ab cd\nef");
        let areas = page.areas(&(1..8));
        assert_eq!(areas.len(), 2);
        assert_eq!((areas[0].left, areas[0].right), (10., 50.));
        assert_eq!(
            (areas[1].left, areas[1].right, areas[1].top),
            (0., 20., 20.)
        );
        assert!(page.areas(&(3..3)).is_empty());
    }

    #[test]
    fn search_crosses_lines_and_ignores_marks_and_case() {
        let page = page("Zażółć\ngęślą jaźń, ZAZOLC");
        let found = page.find("  zazolc  GESLA ");
        assert_eq!(found.len(), 1);
        assert_eq!(&page.text[found[0].clone()], "Zażółć\ngęślą");
        assert_eq!(page.find("zazolc").len(), 2);
        assert!(page.find("  ").is_empty());
    }
}
