//! Colors of code (TML-04), the same in the file panel, in the code blocks of
//! a conversation and in diffs. `syntect` with the syntaxes of `two-face`
//! names every piece of text with TextMate scopes, as VS Code does; here they
//! become the `app.syntax.*` tokens of the theme.
use crate::theme::{Palette, palette};
use bc_i18n::ui as t;
use bc_theme::Token;
use futures::{StreamExt, channel::mpsc};
use gpui_kit::base::TextViewDefaults;
use gpui_kit::component::{
    ActiveTheme as _, Theme,
    clipboard::Clipboard,
    h_flex,
    text::{TextView, TextViewState, TextViewStyle},
};
use gpui_kit::{
    App, Entity, HighlightStyle, Hsla, ParentElement as _, SharedString, StyleRefinement,
    Styled as _, StyledText, Task, px,
};
use std::{
    cell::{Cell, RefCell},
    collections::{HashMap, HashSet, VecDeque},
    hash::{DefaultHasher, Hash, Hasher},
    ops::Range,
    path::Path,
    rc::Rc,
    sync::{Arc, LazyLock},
};
use syntect::parsing::{ParseState, Scope, ScopeStack, SyntaxReference, SyntaxSet};

static SYNTAXES: LazyLock<SyntaxSet> = LazyLock::new(two_face::syntax::extra_newlines);
/// `two-face` leaves it out (TML-04b). A set of its own, as adding it to the
/// large one means putting that together again at every start.
static POWERSHELL: LazyLock<SyntaxSet> = LazyLock::new(|| {
    syntect::dumps::from_binary(include_bytes!("../syntaxes/PowerShell.packdump"))
});

/// A longer line keeps the plain color: such files are generated, and one
/// line would take as long as a whole file.
const LONGEST_LINE: usize = 4_000;
/// Bytes of a file read in one go in the background. The first part is enough
/// for the top of the file.
const PART: usize = 32 * 1024;
/// A larger code block in a conversation stays plain.
const LARGEST_BLOCK: usize = 256 * 1024;
/// Bytes added to a code block and read while it is drawn: up to 10 ms of work.
/// More, and the start of a block, is read in the background: the first use of
/// a language also prepares its patterns.
const AT_ONCE: usize = 1024;
/// Code blocks whose colors are remembered.
const BLOCKS_KEPT: usize = 256;

/// What a piece of code is. Each has its token in the theme.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Kind {
    Comment,
    /// `if`, `return` and the like.
    Keyword,
    /// `fn`, `const`, `public` and the like.
    Declaration,
    Tag,
    String,
    Number,
    Constant,
    /// The name of a field.
    Property,
    Function,
    Type,
    Variable,
    Operator,
}

impl Kind {
    /// The tokens in the order of the variants.
    pub(crate) const TOKENS: [Token; 12] = [
        Token::SyntaxComment,
        Token::SyntaxKeyword,
        Token::SyntaxDeclaration,
        Token::SyntaxTag,
        Token::SyntaxString,
        Token::SyntaxNumber,
        Token::SyntaxConstant,
        Token::SyntaxProperty,
        Token::SyntaxFunction,
        Token::SyntaxType,
        Token::SyntaxVariable,
        Token::SyntaxOperator,
    ];
}

/// By [`Kind`].
pub(crate) type Syntax = [Hsla; Kind::TOKENS.len()];

pub(crate) type Span = (Range<usize>, Kind);

/// Where a syntax and those it refers to are.
#[derive(Clone, Copy, PartialEq)]
enum Set {
    Common,
    PowerShell,
}

impl Set {
    fn get(self) -> &'static SyntaxSet {
        match self {
            Self::Common => &SYNTAXES,
            Self::PowerShell => &POWERSHELL,
        }
    }
}

#[derive(Clone, Copy)]
pub(crate) struct Language(&'static SyntaxReference, Set);

impl Language {
    fn known(syntax: &'static SyntaxReference) -> Option<Self> {
        (syntax.name != "Plain Text").then_some(Self(syntax, Set::Common))
    }

    fn powershell(name: &str) -> Option<Self> {
        let syntax = POWERSHELL.find_syntax_by_token(alias(name))?;
        Some(Self(syntax, Set::PowerShell))
    }

    /// By the name of the file, its extension or its first line (`#!`).
    pub(crate) fn of_file(path: &str, text: &str) -> Option<Self> {
        let path = Path::new(path);
        let name = path.file_name()?.to_str()?;
        let extension = path.extension().and_then(|e| e.to_str()).unwrap_or(name);
        if let Some(found) = Self::powershell(extension) {
            return Some(found);
        }
        SYNTAXES
            .find_syntax_by_extension(name)
            .or_else(|| SYNTAXES.find_syntax_by_extension(extension))
            .or_else(|| SYNTAXES.find_syntax_by_token(alias(extension)))
            .or_else(|| SYNTAXES.find_syntax_by_first_line(text.lines().next()?))
            .and_then(Self::known)
    }

    /// By what follows the opening ``` of a code block.
    fn of_fence(info: &str) -> Option<Self> {
        let name = info.split([' ', ',', '{', ':']).next()?;
        SYNTAXES
            .find_syntax_by_token(name)
            .or_else(|| SYNTAXES.find_syntax_by_token(alias(&name.to_lowercase())))
            .and_then(Self::known)
            .or_else(|| Self::powershell(&name.to_lowercase()))
    }
}

/// Common names the syntaxes do not list.
fn alias(name: &str) -> &str {
    match name {
        "shell" | "console" | "shellscript" | "shell-session" => "bash",
        "jsonc" | "json5" | "jsonl" => "json",
        "golang" => "go",
        "csharp" => "cs",
        "jsx" | "mjs" | "cjs" => "js",
        "mts" | "cts" => "ts",
        "mdx" => "md",
        "pwsh" | "posh" => "ps1",
        "objective-c" | "objc" => "m",
        other => other,
    }
}

/// Everything the colors of a line depend on, besides its text.
#[derive(Clone, PartialEq)]
pub(crate) struct State {
    set: Set,
    syntax: ParseState,
    scopes: ScopeStack,
}

impl State {
    pub(crate) fn new(language: Language) -> Self {
        Self {
            set: language.1,
            syntax: ParseState::new(language.0),
            scopes: ScopeStack::new(),
        }
    }
}

/// Reads code line by line and can go on from where it stopped.
#[derive(Clone)]
pub(crate) struct Parser {
    pub(crate) state: State,
    known: HashMap<Scope, Option<Kind>>,
}

impl Parser {
    fn new(language: Language) -> Self {
        Self::from(State::new(language))
    }

    /// `line` with its line break.
    pub(crate) fn line(&mut self, line: &str) -> Vec<Span> {
        let mut spans: Vec<Span> = Vec::new();
        if line.len() > LONGEST_LINE {
            return spans;
        }
        let Ok(changes) = self.state.syntax.parse_line(line, self.state.set.get()) else {
            return spans;
        };
        let end = line.trim_end_matches(['\r', '\n']).len();
        let mut at = 0;
        for (next, change) in changes
            .into_iter()
            .map(|(next, change)| (next, Some(change)))
            .chain([(line.len(), None)])
        {
            let range = at..next.min(end);
            if !range.is_empty()
                && let Some(kind) = self.kind(&line[range.clone()])
            {
                match spans.last_mut() {
                    Some((last, known)) if last.end == range.start && *known == kind => {
                        last.end = range.end;
                    }
                    _ => spans.push((range, kind)),
                }
            }
            at = next;
            if let Some(change) = change {
                let _ = self.state.scopes.apply(&change);
            }
        }
        spans
    }

    /// The innermost scope that says something decides.
    fn kind(&mut self, text: &str) -> Option<Kind> {
        let known = &mut self.known;
        let mut scopes = self.state.scopes.scopes.iter().rev();
        let kind = scopes.find_map(|scope| {
            *known
                .entry(*scope)
                .or_insert_with(|| kind_of(&scope.build_string()))
        })?;
        Some(match kind {
            Kind::String if scopes.any(|s| *s == *JSON_KEY) => Kind::Property,
            // Rust and others give `let` and `u32` the same scope.
            Kind::Type if matches!(text.trim(), "let" | "const" | "static" | "var" | "def") => {
                Kind::Declaration
            }
            // And PowerShell, in any case of the letters.
            Kind::Type
                if self.state.set == Set::PowerShell
                    && ["function", "filter", "class", "enum", "workflow"]
                        .iter()
                        .any(|word| text.trim().eq_ignore_ascii_case(word)) =>
            {
                Kind::Declaration
            }
            kind => kind,
        })
    }
}

impl From<State> for Parser {
    fn from(state: State) -> Self {
        Self {
            state,
            known: HashMap::new(),
        }
    }
}

static JSON_KEY: LazyLock<Scope> =
    LazyLock::new(|| Scope::new("meta.mapping.key.json").expect("a scope"));

/// `None` leaves the decision to the scope around.
fn kind_of(scope: &str) -> Option<Kind> {
    let is = |prefix: &str| {
        scope
            .strip_prefix(prefix)
            .is_some_and(|rest| rest.is_empty() || rest.starts_with('.'))
    };
    let any = |prefixes: &[&str]| prefixes.iter().any(|prefix| is(prefix));
    const DECLARATIONS: [&str; 14] = [
        "class",
        "enum",
        "function",
        "impl",
        "interface",
        "macro",
        "module",
        "namespace",
        "struct",
        "trait",
        "type",
        "union",
        "let",
        "var",
    ];
    Some(if is("comment") {
        Kind::Comment
    } else if any(&["constant.character.escape", "constant.other.placeholder"]) {
        Kind::Constant
    } else if any(&["constant.numeric", "keyword.other.unit"]) {
        Kind::Number
    } else if any(&[
        "constant",
        "support.constant",
        "entity.name.constant",
        "entity.other.attribute-name",
        "variable.language",
        "markup.heading",
        "entity.name.section",
    ]) {
        Kind::Constant
    } else if any(&["string", "markup.raw", "markup.underline.link"]) {
        Kind::String
    } else if any(&["keyword.operator.new", "keyword.operator.word.new"]) {
        Kind::Declaration
    } else if is("keyword.operator") {
        // `and`, `as`, `new` are operators only in name.
        if any(&["keyword.operator.word", "keyword.operator.logical.python"]) {
            Kind::Keyword
        } else {
            Kind::Operator
        }
    } else if is("entity.name.tag") {
        Kind::Tag
    } else if any(&["keyword.declaration", "keyword.other", "storage.modifier"]) {
        Kind::Declaration
    } else if any(&[
        "keyword",
        "punctuation.definition.list_item",
        "markup.list.numbered.bullet",
        "markup.list.unnumbered.bullet",
        "markup.deleted",
    ]) {
        Kind::Keyword
    } else if is("storage.type") {
        let mut parts = scope.split('.').skip(2);
        if parts.any(|part| DECLARATIONS.contains(&part)) {
            Kind::Declaration
        } else {
            Kind::Type
        }
    } else if any(&[
        "entity.name.function",
        "entity.name.macro",
        "support.function",
        "support.macro",
        "variable.function",
        "variable.annotation",
    ]) {
        Kind::Function
    } else if is("support.type.property-name") {
        Kind::Property
    } else if is("markup.inserted") {
        Kind::Constant
    } else if any(&[
        "entity.name.type",
        "entity.name.class",
        "entity.name.struct",
        "entity.name.enum",
        "entity.name.trait",
        "entity.name.interface",
        "entity.name.impl",
        "entity.name.namespace",
        "entity.name.union",
        "entity.other.inherited-class",
        "support.type",
        "support.class",
    ]) {
        Kind::Type
    } else if is("variable") {
        Kind::Variable
    } else {
        return None;
    })
}

/// Reads the syntaxes ahead, off the UI thread, and gives conversations their
/// highlighter, again each time GPUI Kit replaces its defaults.
pub(crate) fn install(cx: &mut App) {
    cx.background_executor()
        .spawn(async {
            LazyLock::force(&SYNTAXES);
        })
        .detach();
    let (asked, mut asks) = mpsc::unbounded();
    BLOCKS.with_borrow_mut(|blocks| blocks.asked = Some(asked));
    cx.spawn(async move |cx| {
        while let Some(ask) = asks.next().await {
            let (language, code): Ask = ask;
            let read = cx.background_executor().spawn(async move {
                let mut block = Growing::new(language);
                block.go_on(&code);
                block
            });
            let block = read.await;
            BLOCKS.with_borrow_mut(|blocks| {
                blocks.waiting.remove(&block.key);
                blocks.replace(block);
            });
            cx.update(|cx| {
                give(cx);
                cx.refresh_windows();
            });
        }
    })
    .detach();
    cx.observe_global::<Theme>(give).detach();
    give(cx);
}

/// A new highlighter also makes the blocks already shown ask for colors again.
pub(crate) fn give(cx: &mut App) {
    if !cx.has_global::<Palette>() {
        return;
    }
    let colors = palette(cx).syntax;
    THEME.set(colors);
    TextViewDefaults::global(cx)
        .with_code_block_highlighter(move |block| {
            let code = block.code();
            let Some(language) = block.lang().as_deref().and_then(Language::of_fence) else {
                return Vec::new();
            };
            if code.len() > LARGEST_BLOCK {
                return Vec::new();
            }
            BLOCKS
                .with_borrow_mut(|blocks| blocks.spans(language, &code))
                .into_iter()
                .map(|(range, kind)| (range, HighlightStyle::color(colors[kind as usize])))
                .collect()
        })
        .install(cx);
}

/// A block of code and the colors of the part read so far.
struct Growing {
    language: Language,
    /// Whole lines read so far.
    text: String,
    parser: Parser,
    spans: Vec<Span>,
    /// The code it was last read for, and its colors with the unfinished line.
    key: u64,
    shown: Vec<Span>,
}

impl Growing {
    fn new(language: Language) -> Self {
        Self {
            language,
            text: String::new(),
            parser: Parser::new(language),
            spans: Vec::new(),
            key: 0,
            shown: Vec::new(),
        }
    }

    /// `code` starts with the text read before.
    fn go_on(&mut self, code: &str) {
        let shift = |spans: Vec<Span>, by: usize| {
            spans
                .into_iter()
                .map(move |(range, kind)| (range.start + by..range.end + by, kind))
        };
        let whole = code.rfind('\n').map_or(0, |at| at + 1);
        for line in code[self.text.len()..whole].split_inclusive('\n') {
            let spans = self.parser.line(line);
            self.spans.extend(shift(spans, self.text.len()));
            self.text.push_str(line);
        }
        self.key = key(self.language, code);
        self.shown = self.spans.clone();
        let last = self.parser.clone().line(&code[whole..]);
        self.shown.extend(shift(last, whole));
    }
}

fn key(language: Language, code: &str) -> u64 {
    let mut hasher = DefaultHasher::new();
    (&language.0.name, code).hash(&mut hasher);
    hasher.finish()
}

type Ask = (Language, String);

/// Colors of the code blocks of conversations. They are asked for while a
/// conversation is drawn, so a long block is read in the background.
#[derive(Default)]
struct Blocks {
    /// The last block read. The one an agent is writing grows by a few words
    /// at a time and goes on from here.
    live: Option<Growing>,
    /// Other blocks, the oldest first.
    done: VecDeque<(u64, Vec<Span>)>,
    waiting: HashSet<u64>,
    asked: Option<mpsc::UnboundedSender<Ask>>,
}

thread_local! {
    static BLOCKS: RefCell<Blocks> = RefCell::default();
    static THEME: Cell<Syntax> = Cell::default();
}

/// The style of `kind` in the current theme, where there is no context to ask.
pub(crate) fn style(kind: Kind) -> HighlightStyle {
    HighlightStyle::color(THEME.get()[kind as usize])
}

impl Blocks {
    fn spans(&mut self, language: Language, code: &str) -> Vec<Span> {
        let key = key(language, code);
        if let Some((_, spans)) = self.done.iter().find(|(known, _)| *known == key) {
            return spans.clone();
        }
        let grows = self.live.as_ref().is_some_and(|live| {
            live.language.0.name == language.0.name && code.starts_with(&live.text)
        });
        let mut live = self.live.as_mut().filter(|_| grows);
        if let Some(live) = &mut live {
            if live.key != key && code.len() - live.text.len() <= AT_ONCE {
                live.go_on(code);
            }
            if live.key == key {
                return live.shown.clone();
            }
        }
        // Until it is read, the part that is known has its colors.
        let known = live.map_or_else(Vec::new, |live| live.spans.clone());
        if let Some(asked) = &self.asked
            && self.waiting.insert(key)
        {
            let _ = asked.unbounded_send((language, code.to_owned()));
        }
        known
    }

    fn replace(&mut self, block: Growing) {
        // An earlier state of the same block is not drawn again.
        let grew = |old: &Growing| {
            old.language.0.name == block.language.0.name && block.text.starts_with(&old.text)
        };
        if self.live.as_ref().is_some_and(grew) {
            self.live = Some(block);
        } else if let Some(old) = self.live.replace(block) {
            if self.done.len() == BLOCKS_KEPT {
                self.done.pop_front();
            }
            self.done.push_back((old.key, old.shown));
        }
    }
}

/// Colors of a text shown line by line, read in the background from the top
/// down. Dropping it stops the reading.
#[derive(Default)]
pub(crate) struct Colors {
    lines: Rc<RefCell<Vec<Vec<Span>>>>,
    _reading: Option<Task<()>>,
}

impl Colors {
    pub(crate) fn read(path: String, text: Arc<str>, cx: &App) -> Self {
        let lines = Rc::new(RefCell::new(Vec::new()));
        let shown = lines.clone();
        let reading = cx.spawn(async move |cx| {
            let mut parser = None;
            let mut at = 0;
            while at < text.len() {
                let (source, path, from) = (text.clone(), path.clone(), at);
                let part = cx.background_executor().spawn(async move {
                    let mut parser = match parser {
                        Some(parser) => parser,
                        None => Parser::new(Language::of_file(&path, &source)?),
                    };
                    let mut at = from;
                    let mut lines = Vec::new();
                    for line in source[from..].split_inclusive('\n') {
                        lines.push(parser.line(line));
                        at += line.len();
                        if at - from >= PART {
                            break;
                        }
                    }
                    Some((parser, at, lines))
                });
                let Some((read, end, lines)) = part.await else {
                    break;
                };
                (parser, at) = (Some(read), end);
                shown.borrow_mut().extend(lines);
                cx.update(|cx| cx.refresh_windows());
            }
        });
        Self {
            lines,
            _reading: Some(reading),
        }
    }

    /// The spans of a line, `None` until it is read.
    pub(crate) fn line(&self, number: usize) -> Option<Vec<Span>> {
        self.lines.borrow().get(number).cloned()
    }
}

/// Markdown whose blocks of code show their language and a button that copies
/// the code alone.
pub(crate) fn markdown(text: &Entity<TextViewState>) -> TextView {
    let mut block = StyleRefinement::default();
    // The first line stays clear of the button.
    block.padding.top = Some(px(34.).into());
    TextView::new(text)
        .style(TextViewStyle::default().code_block(block))
        .code_block_actions(|block, _, cx| {
            let language = block.lang().filter(|name| !name.is_empty());
            h_flex()
                .gap_1()
                .font_family(cx.theme().font_family.clone())
                .text_xs()
                .text_color(palette(cx).text_muted)
                .children(language)
                .child(
                    Clipboard::new("copy-code")
                        .label(t::copy_code())
                        .value(block.code()),
                )
        })
}

/// A line in the colors of the theme.
pub(crate) fn paint(text: SharedString, spans: Vec<Span>, p: &Palette) -> StyledText {
    let styles: Vec<_> = spans
        .into_iter()
        .filter(|(range, _)| text.get(range.clone()).is_some())
        .map(|(range, kind)| (range, HighlightStyle::color(p.syntax[kind as usize])))
        .collect();
    StyledText::new(text).with_highlights(styles)
}

#[cfg(test)]
mod tests {
    use super::*;
    use Kind::*;

    const SCRIPT: &str = "# note\nfunction Get-It([string]$Name) {\n  if ($true) { Write-Host \"hi `u{1F600}\" }\n  return 42\n}\n";

    fn whole(language: Language, code: &str) -> Vec<Span> {
        let mut block = Growing::new(language);
        block.go_on(code);
        block.shown
    }

    /// The kind of the first `word` in `code`.
    fn kind(path: &str, code: &str, word: &str) -> Option<Kind> {
        let at = code.find(word).expect("the word");
        let language = Language::of_file(path, code).expect("a language");
        let spans = whole(language, code);
        for (range, _) in &spans {
            assert!(code.get(range.clone()).is_some(), "{path}: {range:?}");
        }
        let found = spans.into_iter().find(|(range, _)| range.contains(&at));
        found.map(|(_, kind)| kind)
    }

    #[test]
    fn the_languages_people_use_have_colors() {
        let rust = "// note\nfn main() { let x: u32 = 5; call(\"ż\"); }\n";
        for (word, expected) in [
            ("note", Comment),
            ("fn", Declaration),
            ("main", Function),
            ("let", Declaration),
            ("u32", Type),
            ("5", Number),
            ("ż", String),
        ] {
            assert_eq!(kind("src/main.rs", rust, word), Some(expected), "{word}");
        }
        let ts = "export const a: number = 1; // note\nfunction run(b: string) { new Map(); return `x`; }\n";
        for path in ["a.ts", "a.tsx", "a.mts"] {
            for (word, expected) in [
                ("export", Keyword),
                ("const", Declaration),
                ("number", Type),
                ("1", Number),
                ("note", Comment),
                ("run", Function),
                ("new", Declaration),
                ("return", Keyword),
                ("x`", String),
            ] {
                assert_eq!(kind(path, ts, word), Some(expected), "{path}: {word}");
            }
        }
        let json = "{\"name\": \"value\", \"on\": true, \"n\": 12}\n";
        for (word, expected) in [
            ("name", Property),
            ("value", String),
            ("true", Constant),
            ("12", Number),
        ] {
            assert_eq!(kind("package.json", json, word), Some(expected), "{word}");
        }
        let python = "# note\nclass A:\n    def run(self):\n        return 'x' if True else 3\n";
        for (word, expected) in [
            ("note", Comment),
            ("class", Declaration),
            ("A", Type),
            ("def", Declaration),
            ("run", Function),
            ("return", Keyword),
            ("x", String),
            ("True", Constant),
            ("3", Number),
        ] {
            assert_eq!(kind("a.py", python, word), Some(expected), "{word}");
        }
        for (word, expected) in [
            ("note", Comment),
            ("function", Declaration),
            ("Get-It", Function),
            ("string", Type),
            ("Name", Variable),
            ("if", Keyword),
            ("true", Constant),
            ("Write-Host", Function),
            ("hi", String),
            ("u{1F600}", Constant),
            ("42", Number),
        ] {
            assert_eq!(kind("a.ps1", SCRIPT, word), Some(expected), "{word}");
        }
        let markdown = "# Title\n\nText `code` and [a](https://b.c)\n\n- one\n";
        for (word, expected) in [
            ("Title", Constant),
            ("code", String),
            ("https", String),
            ("- one", Keyword),
        ] {
            assert_eq!(kind("README.md", markdown, word), Some(expected), "{word}");
        }
    }

    /// The licenses ask for their text in every copy of the application.
    /// After an update of `two-face` run this with `BC_WRITE_LICENSES=1`.
    #[test]
    fn the_licenses_of_the_syntaxes_are_shipped() {
        let mut text = std::string::String::from(
            "Better Code colors code with syntax definitions collected by the bat and\n\
             two-face projects (MIT or Apache-2.0). Their licenses follow.\n",
        );
        for license in two_face::acknowledgement::listing().for_syntaxes() {
            let name = license.rel_path.to_string_lossy().replace('\\', "/");
            text += &format!("\n---- {name}\n\n");
            for line in license.text.lines() {
                text += line.trim_end();
                text.push('\n');
            }
        }
        text += "\n---- PowerShell/EditorSyntax\n\n";
        text += &include_str!("../syntaxes/PowerShell.LICENSE").replace('\r', "");
        let path = Path::new(env!("CARGO_MANIFEST_DIR")).join("syntaxes/LICENSES.txt");
        if std::env::var_os("BC_WRITE_LICENSES").is_some() {
            std::fs::write(&path, &text).expect("the licenses are written");
        }
        let shipped = std::fs::read_to_string(path).expect("the licenses");
        assert!(shipped.replace('\r', "") == text, "outdated licenses");
    }

    /// After a change of the `.sublime-syntax` run this with `BC_WRITE_SYNTAXES=1`.
    #[test]
    fn powershell_is_made_from_its_source() {
        use syntect::{dumps, parsing::SyntaxDefinition};
        let source = include_str!("../syntaxes/PowerShell.sublime-syntax");
        let syntax = SyntaxDefinition::load_from_str(source, true, None).expect("a syntax");
        let mut set = syntect::parsing::SyntaxSetBuilder::new();
        set.add(syntax);
        let made = set.build();
        let path = Path::new(env!("CARGO_MANIFEST_DIR")).join("syntaxes/PowerShell.packdump");
        if std::env::var_os("BC_WRITE_SYNTAXES").is_some() {
            std::fs::write(&path, dumps::dump_binary(&made)).expect("the syntax is written");
        }
        let shipped: SyntaxSet = dumps::from_dump_file(path).expect("the syntax");
        // The files differ with the version of the compression.
        let read = |set: &SyntaxSet| {
            let mut state = ParseState::new(&set.syntaxes()[0]);
            let lines = SCRIPT.split_inclusive('\n');
            lines
                .map(|line| state.parse_line(line, set).expect("a line"))
                .collect::<Vec<_>>()
        };
        assert_eq!(read(&shipped), read(&made), "outdated syntax");
    }

    #[test]
    fn files_and_blocks_find_their_language() {
        for path in [
            "Cargo.toml",
            "a.yml",
            "a.css",
            "a.html",
            "a.go",
            "a.jsx",
            "a.cs",
            "a.swift",
            "Makefile",
            "Dockerfile",
            "a.sh",
            "a.sql",
            "a.jsonc",
            "a.vue",
            "a.kt",
            "a.ps1",
            "a.psm1",
        ] {
            assert!(Language::of_file(path, "x").is_some(), "{path}");
        }
        assert!(Language::of_file("run", "#!/usr/bin/env python3\n").is_some());
        assert!(Language::of_file("notes.txt", "hello").is_none());
        for info in [
            "rust",
            "rs",
            "rust,ignore",
            "ts",
            "typescript",
            "tsx",
            "js",
            "jsx",
            "json",
            "jsonc",
            "python",
            "py",
            "md",
            "markdown",
            "sh",
            "bash",
            "shell",
            "console",
            "toml",
            "yaml",
            "diff",
            "html",
            "css",
            "sql",
            "go",
            "java",
            "c",
            "cpp",
            "c++",
            "csharp",
            "powershell",
            "PowerShell",
            "pwsh",
        ] {
            assert!(Language::of_fence(info).is_some(), "{info}");
        }
        assert!(Language::of_fence("").is_none());
        assert!(Language::of_fence("text").is_none());
    }

    #[test]
    fn a_block_that_grows_gets_the_colors_of_a_whole_one() {
        let code = "/* a\nb */ fn one() {}\nlet s = \"x\ny\";\n// end";
        let rust = Language::of_fence("rust").unwrap();
        let mut growing = Blocks {
            live: Some(Growing::new(rust)),
            ..Blocks::default()
        };
        for end in (0..=code.len()).filter(|end| code.is_char_boundary(*end)) {
            let grown = growing.spans(rust, &code[..end]);
            assert_eq!(grown, whole(rust, &code[..end]), "{end}");
        }
    }

    #[test]
    fn a_long_block_is_read_in_the_background_once() {
        let rust = Language::of_fence("rust").unwrap();
        let code = "fn one() {}\n".repeat(200);
        let (asked, mut asks) = mpsc::unbounded();
        let mut blocks = Blocks {
            asked: Some(asked),
            ..Blocks::default()
        };
        assert!(blocks.spans(rust, &code).is_empty());
        assert!(blocks.spans(rust, &code).is_empty());
        let (language, text) = asks.try_recv().expect("asked");
        assert!(asks.try_recv().is_err(), "asked twice");
        let mut read = Growing::new(language);
        read.go_on(&text);
        blocks.waiting.remove(&read.key);
        blocks.replace(read);
        let first = blocks.spans(rust, &code);
        assert_eq!(first.last().map(|(range, _)| range.start / 12), Some(199));
        // It goes on from there, and another block does not make it forget.
        let more = format!("{code}fn two() {{}}");
        assert!(blocks.spans(rust, &more).len() > first.len());
        blocks.replace(Growing::new(Language::of_fence("json").unwrap()));
        assert!(blocks.spans(rust, &more).len() > first.len());
        assert!(asks.try_recv().is_err(), "asked again");
    }

    #[test]
    fn a_growing_block_is_remembered_once() {
        let rust = Language::of_fence("rust").unwrap();
        let mut blocks = Blocks::default();
        let mut read = |code: &str| {
            let mut block = Growing::new(rust);
            block.go_on(code);
            blocks.replace(block);
            blocks.done.len()
        };
        for lines in 1..20 {
            assert_eq!(read(&"fn one() {}\n".repeat(lines)), 0);
        }
        assert_eq!(read("fn two() {}\n"), 1);
    }

    #[test]
    fn a_generated_line_stays_plain() {
        let code = format!(
            "{{\"a\": \"{}\"}}\n{{\"b\": 1}}\n",
            "x".repeat(LONGEST_LINE)
        );
        let mut read = Growing::new(Language::of_fence("json").unwrap());
        read.go_on(&code);
        let spans = read.spans;
        assert!(!spans.is_empty());
        assert!(spans.iter().all(|(range, _)| range.start > LONGEST_LINE));
    }
}
