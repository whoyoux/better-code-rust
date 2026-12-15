//! Keeps the application in two languages (SET-13d): texts live in this
//! crate's catalog, not in the code that shows them, and the catalog holds no
//! text that nothing shows. A missing translation already fails to compile.
use std::fs;
use std::path::{Path, PathBuf};

const POLISH_LETTERS: &str = "ąćęłńóśźżĄĆĘŁŃÓŚŹŻ";
/// Frequent Polish words without those letters.
const POLISH_WORDS: [&str; 24] = [
    "nie",
    "brak",
    "jest",
    "lub",
    "dla",
    "oraz",
    "przez",
    "pliku",
    "plik",
    "pliki",
    "folderu",
    "agenta",
    "rozmowa",
    "rozmowy",
    "wersja",
    "wersji",
    "zapisz",
    "anuluj",
    "zamknij",
    "wybierz",
    "ustawienia",
    "sprawdzanie",
    "uruchom",
    "nieznany",
];

fn crates() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("..")
}

fn sources(folder: &Path, found: &mut Vec<PathBuf>) {
    for entry in fs::read_dir(folder).unwrap() {
        let path = entry.unwrap().path();
        let name = path.file_name().unwrap().to_string_lossy().into_owned();
        if path.is_dir() {
            sources(&path, found);
        } else if name.ends_with(".rs") && !name.ends_with("tests.rs") {
            found.push(path);
        }
    }
}

/// String literals of `source` with their lines, without comments and
/// without `#[cfg(test)] mod name { … }`.
fn literals(source: &str) -> Vec<(usize, String)> {
    let mut found = Vec::new();
    let mut at = 0;
    // Brace depth, and the depth at which a skipped test module ends.
    let (mut depth, mut tests) = (0usize, None);
    while let Some(c) = source[at..].chars().next() {
        let rest = &source[at..];
        let skip = if rest.starts_with("//") {
            rest.find('\n').unwrap_or(rest.len())
        } else if rest.starts_with("/*") {
            rest.find("*/").map_or(rest.len(), |end| end + 2)
        } else if let Some((open, hashes)) = raw_string(source, at) {
            let end = format!("\"{}", "#".repeat(hashes));
            let length = rest[open..].find(&end).unwrap();
            if tests.is_none() {
                found.push((at, rest[open..open + length].to_owned()));
            }
            open + length + end.len()
        } else if c == '"' {
            let length = closing(&rest[1..], '"');
            if tests.is_none() {
                found.push((at, rest[1..1 + length].to_owned()));
            }
            length + 2
        } else if c == '\'' {
            // A character, unless it is a lifetime.
            let next = rest[1..].chars().next().unwrap();
            if next == '\\' {
                closing(&rest[1..], '\'') + 2
            } else if rest[1 + next.len_utf8()..].starts_with('\'') {
                next.len_utf8() + 2
            } else {
                1
            }
        } else if tests.is_none() && test_module(rest) {
            tests = Some(depth);
            "#[cfg(test)]".len()
        } else {
            if c == '{' {
                depth += 1;
            } else if c == '}' {
                depth -= 1;
                if tests == Some(depth) {
                    tests = None;
                }
            }
            c.len_utf8()
        };
        at += skip;
    }
    found
        .into_iter()
        .map(|(at, text)| (source[..at].matches('\n').count() + 1, text))
        .collect()
}

/// Length of a literal's text up to its closing quote.
fn closing(text: &str, quote: char) -> usize {
    let mut escaped = false;
    text.char_indices()
        .find(|(_, c)| {
            let end = *c == quote && !escaped;
            escaped = *c == '\\' && !escaped;
            end
        })
        .expect("closed literal")
        .0
}

/// `r"`, `r#"`, …: where the text starts and the number of `#`.
fn raw_string(source: &str, at: usize) -> Option<(usize, usize)> {
    let word = |c: char| c.is_alphanumeric() || c == '_';
    let before = source[..at].chars().next_back();
    let after = source[at..].strip_prefix('r')?;
    let hashes = after.len() - after.trim_start_matches('#').len();
    (after[hashes..].starts_with('"') && !before.is_some_and(|c| word(c) && c != 'b'))
        .then_some((hashes + 2, hashes))
}

fn test_module(rest: &str) -> bool {
    rest.strip_prefix("#[cfg(test)]")
        .map(str::trim_start)
        .and_then(|rest| rest.strip_prefix("mod "))
        .is_some_and(|rest| {
            let end = rest.find(['{', ';']).unwrap_or(0);
            rest[end..].starts_with('{')
        })
}

fn polish(text: &str) -> bool {
    text.contains(|c| POLISH_LETTERS.contains(c))
        || text
            .split(|c: char| !c.is_alphanumeric())
            .any(|word| POLISH_WORDS.contains(&word.to_lowercase().as_str()))
}

#[test]
fn the_check_sees_texts_but_not_comments_or_tests() {
    let source = r##"
// "Zażółć"
fn a<'a>(x: &'a str) { b("Brak pliku", '"', "ok \" ż"); c(r#"gęś"#) }
#[cfg(test)]
mod tests { fn t() { "Zażółć"; '{'; } }
fn z() { "Nie działa" }
"##;
    let found: Vec<_> = literals(source)
        .into_iter()
        .filter(|(_, text)| polish(text))
        .collect();
    let expected = [
        (3, "Brak pliku"),
        (3, "ok \\\" ż"),
        (3, "gęś"),
        (6, "Nie działa"),
    ];
    assert_eq!(found, expected.map(|(line, text)| (line, text.to_owned())));
    assert!(!polish("Could not open the file."));
}

#[test]
fn polish_texts_are_only_in_the_catalog() {
    let mut wrong = Vec::new();
    for entry in fs::read_dir(crates()).unwrap() {
        let folder = entry.unwrap().path();
        if folder.ends_with("bc-i18n") || !folder.join("src").is_dir() {
            continue;
        }
        let mut files = Vec::new();
        sources(&folder.join("src"), &mut files);
        for file in files {
            for (line, text) in literals(&fs::read_to_string(&file).unwrap()) {
                if polish(&text) {
                    wrong.push(format!("{}:{line}: {text}", file.display()));
                }
            }
        }
    }
    assert!(
        wrong.is_empty(),
        "move these texts to crates/bc-i18n, in English and Polish:\n{}",
        wrong.join("\n")
    );
}

#[test]
fn the_catalog_is_used_and_its_english_is_not_polish() {
    let mut wrong = Vec::new();
    let mut catalogs = Vec::new();
    sources(&crates().join("bc-i18n/src"), &mut catalogs);
    for catalog in catalogs {
        let module = catalog.file_stem().unwrap().to_string_lossy().into_owned();
        if module == "lib" {
            continue;
        }
        let mut files = Vec::new();
        sources(&crates().join(format!("bc-{module}/src")), &mut files);
        let code: String = files
            .iter()
            .map(|file| fs::read_to_string(file).unwrap())
            .collect();
        let used: std::collections::HashSet<&str> = code
            .split("t::")
            .skip(1)
            .map(|rest| {
                let end = rest.find(|c: char| !c.is_alphanumeric() && c != '_');
                &rest[..end.unwrap_or(rest.len())]
            })
            .collect();
        let text = fs::read_to_string(&catalog).unwrap();
        let entries = text.split("messages! {").nth(1).unwrap();
        for line in entries.lines() {
            // Entries are indented by one step, their parts by more.
            let Some(entry) = line
                .strip_prefix("    ")
                .filter(|l| l.contains("=> ") && l.starts_with(|c: char| c.is_ascii_lowercase()))
            else {
                continue;
            };
            let name = entry
                .split(|c: char| !c.is_alphanumeric() && c != '_')
                .next()
                .unwrap();
            if !used.contains(name) {
                wrong.push(format!("{module}::{name} is not used"));
            }
        }
        for english in entries.split("en: ").skip(1) {
            let english = english.split("pl: ").next().unwrap();
            if english.contains(|c| POLISH_LETTERS.contains(c)) {
                wrong.push(format!("{module}: Polish in an English text: {english}"));
            }
        }
    }
    assert!(wrong.is_empty(), "{}", wrong.join("\n"));
}
