//! Comparing text as people search for it: without case and without the marks
//! on letters, so "zolc" finds "Żółć".
use bc_core::{RunId, ThreadId};
use std::ops::Range;
use unicode_normalization::{UnicodeNormalization as _, char::is_combining_mark};

/// Text of a snippet before the first match and altogether, in characters.
const BEFORE: usize = 40;
const LENGTH: usize = 160;

/// A turn whose question or answer has every word of the search.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SearchHit {
    pub thread: ThreadId,
    pub run: RunId,
    /// The number of the turn in its thread, from 0.
    pub number: usize,
    pub snippet: Snippet,
}

/// One line of text around the first match.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Snippet {
    pub text: String,
    /// Byte ranges of the matches, in order and apart.
    pub marks: Vec<Range<usize>>,
}

/// Calls `take` with every character `c` is searched by.
fn each(c: char, mut take: impl FnMut(char)) {
    if c.is_ascii() {
        return take(c.to_ascii_lowercase());
    }
    for c in c.nfd().filter(|c| !is_combining_mark(*c)) {
        // Letters Unicode does not take apart.
        match c {
            'ł' | 'Ł' => take('l'),
            'đ' | 'Đ' => take('d'),
            'ø' | 'Ø' => take('o'),
            'ı' => take('i'),
            'ß' | 'ẞ' => {
                take('s');
                take('s');
            }
            c => c
                .to_lowercase()
                .filter(|c| !is_combining_mark(*c))
                .for_each(&mut take),
        }
    }
}

pub fn fold(text: &str) -> String {
    let mut folded = String::with_capacity(text.len());
    for c in text.chars() {
        each(c, |c| folded.push(c));
    }
    folded
}

/// The words of a search, folded.
pub fn words(typed: &str) -> Vec<String> {
    let mut words: Vec<String> = fold(typed)
        .split(|c: char| !c.is_alphanumeric())
        .filter(|word| !word.is_empty())
        .map(str::to_owned)
        .collect();
    words.sort();
    words.dedup();
    words
}

/// Where the folded `needles` are in `text`, in order and apart.
pub fn find(text: &str, needles: &[String]) -> Vec<Range<usize>> {
    let mut folded = String::with_capacity(text.len());
    // For each byte of `folded`, where its character begins in `text`.
    let mut from = Vec::with_capacity(text.len());
    for (at, c) in text.char_indices() {
        each(c, |c| {
            folded.push(c);
            from.resize(folded.len(), at);
        });
    }
    let mut found: Vec<Range<usize>> = Vec::new();
    for needle in needles.iter().filter(|needle| !needle.is_empty()) {
        for (at, _) in folded.match_indices(needle.as_str()) {
            let last = from[at + needle.len() - 1];
            let mut end = last + text[last..].chars().next().map_or(0, char::len_utf8);
            // Marks written apart belong to their letter.
            end += text[end..]
                .chars()
                .take_while(|c| is_combining_mark(*c))
                .map(char::len_utf8)
                .sum::<usize>();
            found.push(from[at]..end);
        }
    }
    found.sort_by_key(|range| (range.start, range.end));
    found.dedup_by(|next, before| {
        let same = next.start < before.end;
        if same {
            before.end = before.end.max(next.end);
        }
        same
    });
    found
}

/// Whether `text` has every one of the folded `needles`.
pub fn matches(text: &str, needles: &[String]) -> bool {
    let folded = fold(text);
    needles
        .iter()
        .all(|needle| folded.contains(needle.as_str()))
}

pub fn snippet(text: &str, needles: &[String]) -> Snippet {
    let first = find(text, needles).first().map_or(0, |range| range.start);
    let begin = text[..first]
        .char_indices()
        .rev()
        .take(BEFORE)
        .last()
        .map_or(first, |(at, _)| at);
    let end = text[begin..]
        .char_indices()
        .nth(LENGTH)
        .map_or(text.len(), |(at, _)| begin + at);
    let mut line = String::with_capacity(end - begin + 6);
    if begin > 0 {
        line.push('…');
    }
    let cut: String = text[begin..end]
        .chars()
        .map(|c| if c.is_control() { ' ' } else { c })
        .collect();
    line.push_str(cut.trim());
    if end < text.len() {
        line.push('…');
    }
    let marks = find(&line, needles);
    Snippet { text: line, marks }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn found<'a>(text: &'a str, typed: &str) -> Vec<&'a str> {
        find(text, &[fold(typed)])
            .into_iter()
            .map(|range| &text[range])
            .collect()
    }

    #[test]
    fn case_and_marks_do_not_matter_and_ranges_are_of_the_original() {
        assert_eq!(fold("ZAŻÓŁĆ Gęślą Straße İ"), "zazolc gesla strasse i");
        assert_eq!(found("Zażółć gęślą JAŹŃ", "ZAZOLC"), ["Zażółć"]);
        assert_eq!(found("zolc, Żółć, żółć", "żółć"), ["zolc", "Żółć", "żółć"]);
        // A mark written apart, letters that grow, text beside an emoji.
        assert_eq!(found("z\u{307}aba 🦀", "żab"), ["z\u{307}ab"]);
        assert_eq!(found("die Straße", "ss"), ["ß"]);
        assert_eq!(found("🦀Łódź🦀", "lodz"), ["Łódź"]);
        assert_eq!(found("aaa", "aa"), ["aa"]);
        assert!(found("abc", "").is_empty());
    }

    #[test]
    fn overlapping_words_become_one_mark() {
        let needles = words("inter  INTERNAL-inter");
        assert_eq!(needles, ["inter", "internal"]);
        assert_eq!(found("an internal", "internal"), ["internal"]);
        assert_eq!(find("an internal", &needles).len(), 1);
        assert!(matches("Internal", &needles));
        assert!(!matches("inter", &needles));
    }

    #[test]
    fn a_snippet_is_one_line_around_the_first_match() {
        let text = format!(
            "{}\nthe Źródło is\nhere {}",
            "ą ".repeat(200),
            "b ".repeat(200)
        );
        let cut = snippet(&text, &words("zrodlo"));
        assert!(cut.text.starts_with('…') && cut.text.ends_with('…'));
        assert!(!cut.text.contains('\n') && cut.text.chars().count() <= LENGTH + 2);
        assert_eq!(&cut.text[cut.marks[0].clone()], "Źródło");
        let whole = snippet("short", &words("none"));
        assert_eq!((whole.text.as_str(), whole.marks.len()), ("short", 0));
    }
}
