//! Code hints in the editor (PNL-16): the type under the mouse, problems in
//! the text and the way to a definition. `bc-platform/lsp` talks to the
//! server; here its answers meet the editor.
//!
//! Columns: the server counts UTF-16 units, GPUI Kit counts characters and the
//! text counts bytes. Only [`offset`] and [`position`] cross between them.
use crate::{
    editor::Open,
    files::{FilePanel, relative},
    theme::{Palette, palette},
};
use bc_engine::{
    CodeDocument, CodePhase, CodeProject, EngineHandle, LanguageStatus,
    language::{file_uri, inside, lsp, uri_file},
};
use bc_i18n::ui as t;
use gpui_kit::component::{
    Icon, Sizable as _,
    button::{Button, ButtonVariants as _},
    h_flex,
    input::{
        DefinitionProvider, EditorState, HoverProvider, Rope, RopeExt as _, TextDecoration,
        TextDecorationCollection, highlight_characters,
    },
};
use gpui_kit::{assets::IconName as Glyph, *};
use std::{
    cell::RefCell,
    collections::BTreeSet,
    ops::Range,
    path::{Path, PathBuf},
    rc::Rc,
};

mod change;
mod complete;
mod signature;
mod usages;

actions!(better_code, [GoBack, ShowSignature, FindUsages, Rename]);

/// Marked at most; a file with more is broken anyway.
const PROBLEMS: usize = 1_000;
/// Places to go back to.
const PLACES: usize = 50;

/// What the whole application knows about the servers.
#[derive(Default)]
pub(crate) struct Languages {
    pub(crate) known: Vec<LanguageStatus>,
    pub(crate) off: BTreeSet<String>,
    /// Its program is being replaced, so it must not run.
    pub(crate) installing: Option<&'static str>,
    /// The last choice that was not saved.
    pub(crate) error: Option<String>,
}

impl Global for Languages {}

impl Languages {
    pub(crate) fn of(&self, path: &str) -> Option<&LanguageStatus> {
        self.known.iter().find(|language| language.reads(path))
    }

    fn usable(&self, id: &str) -> bool {
        !self.off.contains(id)
            && self.installing != Some(id)
            && self
                .known
                .iter()
                .any(|language| language.id == id && language.installed.is_some())
    }

    /// Looks again at what is installed.
    pub(crate) fn load(engine: &EngineHandle, cx: &mut App) {
        let request = engine.languages();
        cx.spawn(async move |cx| {
            let result = request.await;
            cx.update(|cx| {
                cx.update_global(|this: &mut Self, _| match result {
                    Ok((known, off)) => {
                        this.known = known;
                        this.off = off;
                    }
                    Err(error) => this.error = Some(format!("{error:#}")),
                });
                cx.refresh_windows();
            });
        })
        .detach();
    }

    pub(crate) fn switch(id: &'static str, on: bool, engine: &EngineHandle, cx: &mut App) {
        let off = cx.update_global(|this: &mut Self, _| {
            if on {
                this.off.remove(id);
            } else {
                this.off.insert(id.to_owned());
            }
            this.error = None;
            this.off.clone()
        });
        let saving = engine.set_languages_disabled(off);
        cx.spawn(async move |cx| {
            if let Err(error) = saving.await {
                cx.update(|cx| {
                    cx.update_global(|this: &mut Self, _| {
                        this.error = Some(t::setting_not_saved(error));
                    });
                    cx.refresh_windows();
                });
            }
        })
        .detach();
        cx.refresh_windows();
    }
}

/// The user wants to see what would be installed.
pub(crate) struct ShowLanguages;

impl EventEmitter<ShowLanguages> for FilePanel {}

/// The server of the folder in the panel, and the way back from definitions.
#[derive(Default)]
pub(crate) struct Server {
    /// Nobody sees the panel: no server runs for it.
    pub(crate) hidden: bool,
    running: Option<Running>,
    back: Vec<Spot>,
    /// Where to go in the file that is being read.
    pub(crate) goal: Option<Goal>,
    usages: Option<usages::Usages>,
    /// A change in the making.
    step: Option<change::Step>,
    note: Option<change::Note>,
    /// The last question of the user. A new one replaces it.
    asking: Option<Task<()>>,
}

struct Running {
    language: &'static str,
    /// `None` when it did not start.
    project: Option<CodeProject>,
    phase: CodePhase,
    _watch: Task<()>,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) enum Goal {
    Range(lsp::Range),
    Offset(usize),
}

/// A place in a file.
#[derive(Clone, Debug, PartialEq)]
struct Spot {
    path: String,
    outside: Option<PathBuf>,
    goal: Goal,
}

/// The hints of one open editor.
#[derive(Default)]
pub(crate) struct EditorHints {
    attached: Option<Attached>,
    problems: Rc<RefCell<Problems>>,
    /// Errors, warnings and remarks.
    marks: Option<[TextDecorationCollection; 3]>,
    offer: Rc<RefCell<complete::Offer>>,
    signature: signature::Help,
}

struct Attached {
    path: PathBuf,
    link: Rc<Link>,
    _problems: Task<()>,
}

/// The document of the server and the text it was given last.
struct Link {
    document: CodeDocument,
    uri: lsp::Uri,
    sent: RefCell<Rope>,
}

impl Link {
    /// The editor asks about a typed letter before it says that the text
    /// changed, so every question brings its text.
    fn sync(&self, text: &Rope) {
        let mut sent = self.sent.borrow_mut();
        if *sent != *text {
            let copy = text.clone();
            self.document.change(Box::new(move || copy.to_string()));
        }
        *sent = text.clone();
    }

    /// The question about a place in this text.
    fn about(&self, text: &Rope, offset: usize) -> lsp::TextDocumentPositionParams {
        self.sync(text);
        lsp::TextDocumentPositionParams {
            text_document: self.id(),
            position: position(text, offset),
        }
    }

    fn id(&self) -> lsp::TextDocumentIdentifier {
        lsp::TextDocumentIdentifier {
            uri: self.uri.clone(),
        }
    }
}

#[derive(Default)]
struct Problems {
    items: Vec<Problem>,
    /// About the text before the last change: the marks move with the text,
    /// but the ranges here do not.
    stale: bool,
    /// There was an answer about this file.
    #[cfg_attr(not(feature = "visual-test"), expect(dead_code))]
    seen: bool,
}

struct Problem {
    range: Range<usize>,
    severity: lsp::DiagnosticSeverity,
    unused: bool,
    deprecated: bool,
    /// Markdown.
    text: String,
    /// As the server said it: it wants it back when asked for a repair.
    raw: lsp::Diagnostic,
}

/// The byte at which the server's position is.
fn offset(text: &Rope, at: lsp::Position) -> usize {
    let row = at.line as usize;
    if row >= text.lines_len() {
        return text.len();
    }
    let start = text.offset_to_offset_utf16(text.line_start_offset(row));
    text.offset_utf16_to_offset(start + at.character as usize)
        .min(text.line_end_offset(row))
}

fn span(text: &Rope, range: lsp::Range) -> Range<usize> {
    let start = offset(text, range.start);
    start..offset(text, range.end).max(start)
}

/// The server's position of a byte.
fn position(text: &Rope, offset: usize) -> lsp::Position {
    let row = text.offset_to_point(offset).row;
    let start = text.offset_to_offset_utf16(text.line_start_offset(row));
    let column = text.offset_to_offset_utf16(offset) - start;
    lsp::Position::new(row as u32, column as u32)
}

/// The same range in the columns of GPUI Kit.
fn shown(text: &Rope, range: &Range<usize>) -> lsp::Range {
    lsp::Range::new(
        text.offset_to_position(range.start),
        text.offset_to_position(range.end),
    )
}

/// Text that Markdown leaves as it is.
fn plain(text: &str) -> String {
    let mut out = String::with_capacity(text.len() + 16);
    for (i, line) in text.lines().enumerate() {
        if i > 0 {
            out.push_str("  \n");
        }
        let words = line.trim_start();
        out.extend(std::iter::repeat_n('\u{a0}', line.len() - words.len()));
        for letter in words.chars() {
            if letter.is_ascii_punctuation() {
                out.push('\\');
            }
            out.push(letter);
        }
    }
    out
}

impl Problem {
    fn new(text: &Rope, found: lsp::Diagnostic) -> Self {
        let mut range = span(text, found.range);
        if range.is_empty() {
            // Something is missing here: mark the letter after it or before.
            let row = text.offset_to_point(range.start).row;
            let line = text.line_start_offset(row)..text.line_end_offset(row);
            if let Some(next) = text.char_at(range.start).filter(|c| *c != '\n') {
                range.end += next.len_utf8();
            } else if range.start > line.start {
                let before = text.slice(line.start..range.start).chars().last();
                range.start -= before.map_or(0, char::len_utf8);
            }
        }
        let severity = found.severity.unwrap_or(lsp::DiagnosticSeverity::ERROR);
        let name = match severity {
            lsp::DiagnosticSeverity::ERROR => t::problem_error(),
            lsp::DiagnosticSeverity::WARNING => t::problem_warning(),
            _ => t::problem_remark(),
        };
        let code = match (&found.source, &found.code) {
            (source, Some(lsp::NumberOrString::Number(code))) => {
                format!(" ({}{code})", source.as_deref().unwrap_or_default())
            }
            (_, Some(lsp::NumberOrString::String(code))) => format!(" ({code})"),
            _ => String::new(),
        };
        let tags = found.tags.as_deref().unwrap_or_default();
        Self {
            range,
            severity,
            unused: tags.contains(&lsp::DiagnosticTag::UNNECESSARY),
            deprecated: tags.contains(&lsp::DiagnosticTag::DEPRECATED),
            text: format!("**{name}:** {}{}", plain(&found.message), plain(&code)),
            raw: found,
        }
    }
}

struct Provider {
    link: Rc<Link>,
    problems: Rc<RefCell<Problems>>,
}

fn markdown(contents: lsp::HoverContents) -> String {
    let marked = |text: lsp::MarkedString| match text {
        lsp::MarkedString::String(text) => text,
        lsp::MarkedString::LanguageString(code) => {
            format!("```{}\n{}\n```", code.language, code.value)
        }
    };
    match contents {
        lsp::HoverContents::Markup(text) if text.kind == lsp::MarkupKind::PlainText => {
            plain(&text.value)
        }
        lsp::HoverContents::Markup(text) => text.value,
        lsp::HoverContents::Scalar(text) => marked(text),
        lsp::HoverContents::Array(all) => {
            all.into_iter().map(marked).collect::<Vec<_>>().join("\n\n")
        }
    }
}

impl HoverProvider for Provider {
    fn hover(
        &self,
        text: &Rope,
        offset: usize,
        _: &mut Window,
        cx: &mut App,
    ) -> Task<Result<Option<lsp::Hover>>> {
        let problems = self.problems.borrow();
        let here: Vec<_> = problems
            .items
            .iter()
            .filter(|problem| !problems.stale && problem.range.contains(&offset))
            .collect();
        let found = here.iter().map(|problem| problem.range.clone());
        // The smallest one: the next word may have another.
        let found = found.min_by_key(ExactSizeIterator::len);
        let mut parts: Vec<_> = here.iter().map(|problem| problem.text.clone()).collect();
        parts.dedup();
        let question = self
            .link
            .document
            .ask::<lsp::request::HoverRequest>(lsp::HoverParams {
                text_document_position_params: self.link.about(text, offset),
                work_done_progress_params: Default::default(),
            });
        let text = text.clone();
        cx.spawn(async move |_| {
            let answer = question.await.ok().flatten();
            let range = answer
                .as_ref()
                .and_then(|answer| Some(span(&text, answer.range?)))
                .or(found);
            if let Some(answer) = answer {
                let about = markdown(answer.contents);
                if !about.trim().is_empty() {
                    parts.push(about);
                }
            }
            Ok((!parts.is_empty()).then(|| lsp::Hover {
                contents: lsp::HoverContents::Markup(lsp::MarkupContent {
                    kind: lsp::MarkupKind::Markdown,
                    value: parts.join("\n\n"),
                }),
                range: range.map(|range| shown(&text, &range)),
            }))
        })
    }
}

impl DefinitionProvider for Provider {
    fn definitions(
        &self,
        text: &Rope,
        offset: usize,
        _: &mut Window,
        cx: &mut App,
    ) -> Task<Result<Vec<lsp::LocationLink>>> {
        let question =
            self.link
                .document
                .ask::<lsp::request::GotoDefinition>(lsp::GotoDefinitionParams {
                    text_document_position_params: self.link.about(text, offset),
                    work_done_progress_params: Default::default(),
                    partial_result_params: Default::default(),
                });
        let text = text.clone();
        cx.spawn(async move |_| {
            let place = |place: lsp::Location| lsp::LocationLink {
                origin_selection_range: None,
                target_uri: place.uri,
                target_range: place.range,
                target_selection_range: place.range,
            };
            let links = match question.await.ok().flatten() {
                None => Vec::new(),
                Some(lsp::GotoDefinitionResponse::Scalar(one)) => vec![place(one)],
                Some(lsp::GotoDefinitionResponse::Array(all)) => {
                    all.into_iter().map(place).collect()
                }
                Some(lsp::GotoDefinitionResponse::Link(all)) => all,
            };
            Ok(links
                .into_iter()
                .map(|link| lsp::LocationLink {
                    origin_selection_range: link
                        .origin_selection_range
                        .map(|range| shown(&text, &span(&text, range))),
                    ..link
                })
                .collect())
        })
    }
}

impl EditorHints {
    /// The user, or the disk, changed the text.
    pub(crate) fn changed(&self, text: &Rope) {
        self.problems.borrow_mut().stale = true;
        if let Some(attached) = &self.attached {
            attached.link.sync(text);
        }
    }

    pub(crate) fn attached(&self) -> bool {
        self.attached.is_some()
    }

    /// Errors and warnings.
    fn count(&self) -> (usize, usize) {
        let problems = self.problems.borrow();
        let of = |severity| {
            let all = problems.items.iter();
            all.filter(|problem| problem.severity == severity).count()
        };
        (
            of(lsp::DiagnosticSeverity::ERROR),
            of(lsp::DiagnosticSeverity::WARNING),
        )
    }

    fn mark(&self, cx: &mut App) {
        let Some(marks) = &self.marks else { return };
        let p = palette(cx).clone();
        let problems = self.problems.borrow();
        let wave = |color| HighlightStyle {
            underline: Some(UnderlineStyle {
                thickness: px(1.),
                color: Some(color),
                wavy: true,
            }),
            ..Default::default()
        };
        let mut found: [Vec<TextDecoration>; 3] = Default::default();
        for problem in &problems.items {
            let (row, mut style) = match problem.severity {
                lsp::DiagnosticSeverity::ERROR => (0, wave(p.error)),
                lsp::DiagnosticSeverity::WARNING => (1, wave(p.warning)),
                _ => (2, HighlightStyle::default()),
            };
            if problem.unused {
                style = HighlightStyle {
                    color: Some(p.text_muted),
                    ..Default::default()
                };
            }
            if problem.deprecated {
                style.strikethrough = Some(StrikethroughStyle {
                    thickness: px(1.),
                    color: None,
                });
            }
            if style != HighlightStyle::default() {
                let row = if problem.unused { 2 } else { row };
                found[row].push(TextDecoration::new(problem.range.clone(), style));
            }
        }
        for (marks, found) in marks.iter().zip(found) {
            marks.set(found, cx);
        }
    }

    fn detach(&mut self, editor: &Entity<EditorState>, cx: &mut App) {
        if self.attached.take().is_none() {
            return;
        }
        editor.update(cx, |state, cx| {
            let lsp = state.lsp_mut();
            lsp.hover_provider = None;
            lsp.definition_provider = None;
            lsp.show_document = None;
            lsp.completion_provider = None;
            lsp.code_action_providers.clear();
            state.dismiss_lsp_overlays(cx);
        });
        *self.offer.borrow_mut() = Default::default();
        self.signature = Default::default();
        *self.problems.borrow_mut() = Problems::default();
        self.mark(cx);
    }
}

impl Open {
    fn attach(
        &mut self,
        path: PathBuf,
        project: &CodeProject,
        outside: bool,
        cx: &mut Context<FilePanel>,
    ) {
        let Ok(uri) = file_uri(&path) else { return };
        let sent = self.editor.read(cx).text().clone();
        let text = sent.clone();
        let (document, mut found) = project.open(path.clone(), Box::new(move || text.to_string()));
        let link = Rc::new(Link {
            document,
            uri,
            sent: RefCell::new(sent),
        });
        let provider = Rc::new(Provider {
            link: link.clone(),
            problems: self.hints.problems.clone(),
        });
        // A file of a library is not the user's to change.
        let writer = (!outside).then(|| {
            let offer = self.hints.offer.clone();
            let completer = complete::Completer {
                link: link.clone(),
                offer,
            };
            let fixes = change::Fixes {
                link: link.clone(),
                problems: self.hints.problems.clone(),
                panel: cx.weak_entity(),
            };
            (Rc::new(completer), Rc::new(fixes))
        });
        let word = self.hints.offer.clone();
        let panel = cx.weak_entity();
        let marks = self.editor.update(cx, |state, cx| {
            let lsp = state.lsp_mut();
            lsp.hover_provider = Some(provider.clone());
            lsp.definition_provider = Some(provider);
            if let Some((completer, fixes)) = writer {
                lsp.completion_provider = Some(completer);
                lsp.code_action_providers = vec![fixes];
                lsp.completion_menu.max_width = px(complete::WIDTH);
                // The menu only knows what was typed since it opened.
                lsp.set_completion_highlighter(Rc::new(move |_, item| {
                    highlight_characters(&word.borrow().word, item)
                }));
            }
            lsp.show_document = Some(Rc::new(move |place, window, cx| {
                let (panel, place) = (panel.clone(), place.clone());
                window.defer(cx, move |window, cx| {
                    let _ = panel.update(cx, |this, cx| this.follow(place, window, cx));
                });
                true
            }));
            // The first one wins where they meet.
            [(); 3].map(|()| state.create_decorations_collection(Vec::new(), cx))
        });
        self.hints.marks.get_or_insert(marks);
        let about = link.clone();
        let task = cx.spawn(async move |this, cx| {
            while let Some(found) = found.recv().await {
                let updated = this.update(cx, |this, cx| {
                    let Some(open) = this.open_file() else { return };
                    // A file of a library is not the user's to correct.
                    if outside || found.version != about.document.version() {
                        return;
                    }
                    let text = open.editor.read(cx).text().clone();
                    let items = found.items.into_iter().take(PROBLEMS);
                    *open.hints.problems.borrow_mut() = Problems {
                        items: items.map(|found| Problem::new(&text, found)).collect(),
                        stale: false,
                        seen: true,
                    };
                    open.hints.mark(cx);
                    cx.notify();
                });
                if updated.is_err() {
                    return;
                }
            }
        });
        self.hints.attached = Some(Attached {
            path,
            link,
            _problems: task,
        });
    }
}

impl FilePanel {
    /// Follows what is open, installed and switched on. Cheap when nothing
    /// changed.
    pub(crate) fn sync_hints(&mut self, cx: &mut Context<Self>) {
        if !self.trusted() {
            return;
        }
        let languages = cx.global::<Languages>();
        let usable = |id: &str| languages.usable(id);
        let stop = self
            .server
            .running
            .as_ref()
            .is_some_and(|running| self.server.hidden || !usable(running.language));
        let wanted = self
            .document
            .as_ref()
            .filter(|document| document.open().is_some() && !self.server.hidden)
            .and_then(|document| languages.of(&document.path))
            .map(|language| language.id)
            .filter(|id| usable(id));
        if stop || self.server.running.as_ref().map(|r| r.language) != wanted.or(self.language()) {
            self.stop_hints(cx);
        }
        let path = self.document.as_ref().map(|d| d.absolute(&self.root));
        let Some(language) = wanted else {
            if let Some(open) = self.open_file() {
                let editor = open.editor.clone();
                open.hints.detach(&editor, cx);
            }
            return;
        };
        if self.server.running.is_none() {
            self.start_hints(language, cx);
        }
        let Some((document, path)) = self.document.as_mut().zip(path) else {
            return;
        };
        let outside = document.outside.is_some();
        if let Some(project) = self
            .server
            .running
            .as_ref()
            .and_then(|running| running.project.as_ref())
            && let Some(open) = document.open_mut()
            && open.hints.attached.as_ref().is_none_or(|a| a.path != path)
        {
            let editor = open.editor.clone();
            open.hints.detach(&editor, cx);
            open.attach(path, project, outside, cx);
        }
        cx.notify();
    }

    fn language(&self) -> Option<&'static str> {
        self.server.running.as_ref().map(|r| r.language)
    }

    fn start_hints(&mut self, language: &'static str, cx: &mut Context<Self>) {
        let (project, phase, watch) = match self.engine.start_language(language, self.root.clone())
        {
            Ok(project) => {
                let mut phase = project.phase();
                let watch = cx.spawn(async move |this, cx| {
                    while phase.changed().await.is_ok() {
                        let now = phase.borrow_and_update().clone();
                        let updated = this.update(cx, |this, cx| {
                            if let Some(running) = &mut this.server.running {
                                running.phase = now;
                            }
                            cx.notify();
                        });
                        if updated.is_err() {
                            return;
                        }
                    }
                });
                (Some(project), CodePhase::Starting, watch)
            }
            Err(error) => (
                None,
                CodePhase::Failed(format!("{error:#}")),
                Task::ready(()),
            ),
        };
        self.server.running = Some(Running {
            language,
            project,
            phase,
            _watch: watch,
        });
    }

    fn stop_hints(&mut self, cx: &mut Context<Self>) {
        if let Some(open) = self.open_file() {
            let editor = open.editor.clone();
            open.hints.detach(&editor, cx);
        }
        self.server.running = None;
        self.server.asking = None;
        if !self.changing {
            self.server.step = None;
        }
        cx.notify();
    }

    /// The server of a panel nobody sees ends.
    pub(crate) fn set_hidden(&mut self, hidden: bool, cx: &mut Context<Self>) {
        if self.server.hidden != hidden {
            self.server.hidden = hidden;
            self.sync_hints(cx);
            self.watch_changes(cx);
        }
    }

    /// The colors changed.
    pub(crate) fn mark_problems(&mut self, cx: &mut Context<Self>) {
        if let Some(open) = self.open_file() {
            open.hints.mark(cx);
        }
    }

    /// Goes to a definition.
    fn follow(
        &mut self,
        place: lsp::ShowDocumentParams,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some((path, range)) = uri_file(&place.uri).zip(place.selection) else {
            return;
        };
        self.go(&path, Goal::Range(range), window, cx);
    }

    /// Goes to a place, and remembers this one.
    fn go(&mut self, path: &Path, goal: Goal, window: &mut Window, cx: &mut Context<Self>) {
        let here = self
            .document
            .as_ref()
            .zip(self.document.as_ref().and_then(|d| d.open()));
        let here = here.map(|(document, open)| Spot {
            path: document.path.clone(),
            outside: document.outside.clone(),
            goal: Goal::Offset(open.editor.read(cx).cursor()),
        });
        let (path, outside) = place_in(&self.root, path);
        let there = Spot {
            path,
            outside,
            goal,
        };
        self.travel(there, window, cx, move |this| {
            this.server.back.extend(here);
            let extra = this.server.back.len().saturating_sub(PLACES);
            this.server.back.drain(..extra);
        });
    }

    pub(crate) fn go_back(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if let Some(spot) = self.server.back.last().cloned() {
            self.travel(spot, window, cx, |this| {
                this.server.back.pop();
            });
        }
    }

    /// A file chosen by hand starts a new way.
    pub(crate) fn forget_way(&mut self) {
        self.server.back.clear();
        self.server.goal = None;
    }

    /// `moved` runs when the user did not stay with unsaved changes.
    fn travel(
        &mut self,
        to: Spot,
        window: &mut Window,
        cx: &mut Context<Self>,
        moved: impl FnOnce(&mut Self) + 'static,
    ) {
        if self.changing {
            return;
        }
        if let Some(document) = &self.document
            && document.path == to.path
            && let Some(open) = document.open()
        {
            open.reach(to.goal, window, cx);
            moved(self);
            return cx.notify();
        }
        self.leave(window, cx, move |this, _, cx| {
            moved(this);
            this.show_file(to.path, to.outside, cx);
            this.server.goal = Some(to.goal);
        });
    }

    /// Buttons in the header of the file: the way back and the problems.
    pub(crate) fn hint_buttons(&self, p: &Palette, cx: &Context<Self>) -> Vec<AnyElement> {
        let mut buttons = Vec::new();
        if !self.server.back.is_empty() {
            buttons.push(
                Button::new("definition-back")
                    .ghost()
                    .xsmall()
                    .icon(Icon::new(Glyph::Undo2))
                    .tooltip(t::definition_back())
                    .on_click(cx.listener(|this, _, window, cx| this.go_back(window, cx)))
                    .into_any_element(),
            );
        }
        let count = self.document.as_ref().and_then(|d| d.open());
        let (errors, warnings) = count.map_or((0, 0), |open| open.hints.count());
        for (id, count, icon, color, text) in [
            (
                "errors",
                errors,
                Glyph::CircleX,
                p.error_foreground,
                t::next_error(errors as u64),
            ),
            (
                "warnings",
                warnings,
                Glyph::TriangleAlert,
                p.warning_foreground,
                t::next_warning(warnings as u64),
            ),
        ] {
            if count == 0 {
                continue;
            }
            let errors = id == "errors";
            buttons.push(
                Button::new(id)
                    .ghost()
                    .xsmall()
                    .tooltip(text)
                    .child(
                        h_flex()
                            .gap_1()
                            .text_xs()
                            .text_color(color)
                            .child(Icon::new(icon).xsmall())
                            .child(count.to_string()),
                    )
                    .on_click(
                        cx.listener(move |this, _, window, cx| {
                            this.next_problem(errors, window, cx)
                        }),
                    )
                    .into_any_element(),
            );
        }
        buttons
    }

    fn next_problem(&mut self, errors: bool, window: &mut Window, cx: &mut Context<Self>) {
        let Some(open) = self.open_file() else { return };
        let Some(marks) = &open.hints.marks else {
            return;
        };
        // The marks follow the text even before the server has seen it.
        let mut places = marks[usize::from(!errors)].get_ranges(cx);
        places.sort_by_key(|range| range.start);
        let cursor = open.editor.read(cx).cursor();
        let next = places.iter().find(|range| range.start > cursor);
        if let Some(next) = next.or(places.first()) {
            open.reach(Goal::Offset(next.start), window, cx);
        }
    }

    /// Why a file that could have hints has none.
    pub(crate) fn hint_bar(&self, p: &Palette, cx: &Context<Self>) -> Option<AnyElement> {
        let languages = cx.global::<Languages>();
        let document = self.document.as_ref()?;
        document.open()?;
        let language = languages.of(&document.path)?;
        if languages.off.contains(language.id) || languages.installing == Some(language.id) {
            return None;
        }
        let id = language.id;
        let button = |name: &'static str, label| Button::new(name).xsmall().label(label);
        let off = button("hints-off", t::hints_turn_off())
            .ghost()
            .on_click(cx.listener(move |this, _, _, cx| {
                Languages::switch(id, false, &this.engine, cx);
            }));
        let (text, action) = if language.installed.is_none() {
            (
                t::hints_missing(language.name),
                button("hints-install", t::hints_see())
                    .outline()
                    .on_click(cx.listener(|_, _, _, cx| cx.emit(ShowLanguages))),
            )
        } else if let Some(CodePhase::Failed(reason)) =
            self.server.running.as_ref().map(|running| &running.phase)
        {
            (
                t::hints_failed(reason),
                button("hints-again", t::read_again())
                    .outline()
                    .on_click(cx.listener(|this, _, _, cx| {
                        this.stop_hints(cx);
                        this.sync_hints(cx);
                    })),
            )
        } else {
            return None;
        };
        Some(
            h_flex()
                .w_full()
                .flex_shrink_0()
                .flex_wrap()
                .px_2()
                .py_1()
                .mb_1()
                .gap_1()
                .rounded(px(6.))
                .bg(p.control)
                .text_xs()
                .text_color(p.text_muted)
                .child(div().flex_1().min_w(px(140.)).child(text))
                .child(action)
                .child(off)
                .into_any_element(),
        )
    }
}

impl Open {
    /// Shows a place and puts the cursor there.
    pub(crate) fn reach(&self, goal: Goal, window: &mut Window, cx: &mut App) {
        self.editor.update(cx, |state, cx| {
            let range = match goal {
                Goal::Range(range) => span(state.text(), range),
                Goal::Offset(at) => {
                    let at = state.text().floor_char_boundary(at.min(state.text().len()));
                    at..at
                }
            };
            let cursor = state.text().offset_to_position(range.start);
            state.set_cursor_position(cursor, window, cx);
            if !range.is_empty() {
                state.set_selected_range(range, cx);
            }
        });
    }
}

/// A file as the panel names it: inside the folder, or with its own folder,
/// where it can only be read.
fn place_in(root: &Path, path: &Path) -> (String, Option<PathBuf>) {
    // The server may know the folder under its real name.
    let found = inside(root, path).or_else(|| inside(&root.canonicalize().ok()?, path));
    match found {
        Some(path) => (path, None),
        None => (
            path.display().to_string(),
            Some(path.parent().unwrap_or(path).to_owned()),
        ),
    }
}

impl crate::editor::Document {
    /// The folder the file is read from, and its path there.
    pub(crate) fn place(&self, root: &Path) -> (PathBuf, PathBuf) {
        match &self.outside {
            None => (root.to_owned(), relative(&self.path)),
            Some(folder) => {
                let name = Path::new(&self.path).file_name().unwrap_or_default();
                (folder.clone(), name.into())
            }
        }
    }

    fn absolute(&self, root: &Path) -> PathBuf {
        let (root, path) = self.place(root);
        root.join(path)
    }
}

#[cfg(feature = "visual-test")]
impl EditorHints {
    /// The errors, once they are about the text on screen.
    pub(crate) fn settled_errors(&self) -> Option<usize> {
        let seen = {
            let problems = self.problems.borrow();
            problems.seen && !problems.stale
        };
        (seen && self.attached()).then(|| self.count().0)
    }
}

#[cfg(feature = "visual-test")]
impl FilePanel {
    pub(crate) fn hints_run(&self) -> bool {
        self.server.running.is_some()
    }

    pub(crate) fn fail_hints(&mut self, cx: &mut Context<Self>) {
        if let Some(running) = &mut self.server.running {
            running.phase = CodePhase::Failed(bc_i18n::platform::server_ended("TypeScript"));
        }
        cx.notify();
    }
}

#[cfg(test)]
mod tests {
    use super::{Problem, lsp, offset, place_in, plain, position, shown};
    use gpui_kit::component::input::Rope;
    use std::{ops::Range, path::Path};

    #[test]
    fn columns_count_utf16_units() {
        let text = Rope::from("const żółw = '🦀';\nżółw\n");
        for (at, line, column) in [
            ("const ", 0, 6),
            ("const żółw", 0, 10),
            ("const żółw = '🦀", 0, 16),
            ("const żółw = '🦀';\nż", 1, 1),
            ("const żółw = '🦀';\nżółw\n", 2, 0),
        ] {
            let found = position(&text, at.len());
            assert_eq!(found, lsp::Position::new(line, column), "{at:?}");
            assert_eq!(offset(&text, found), at.len(), "{at:?}");
        }
        // Past the line and past the file: no farther than their ends.
        let end = "const żółw = '🦀';".len();
        assert_eq!(offset(&text, lsp::Position::new(0, 400)), end);
        assert_eq!(offset(&text, lsp::Position::new(9, 0)), text.len());
        // GPUI Kit counts the crab as one.
        let crab = "const żółw = '".len();
        let range = shown(&text, &(crab..crab + '🦀'.len_utf8()));
        assert_eq!((range.start.character, range.end.character), (14, 15));
    }

    fn problem(text: &str, from: (u32, u32), to: (u32, u32)) -> Range<usize> {
        let at = |(line, column)| lsp::Position::new(line, column);
        let range = lsp::Range::new(at(from), at(to));
        let found = lsp::Diagnostic::new_simple(range, String::new());
        Problem::new(&Rope::from(text), found).range
    }

    #[test]
    fn a_problem_always_has_something_to_underline() {
        assert_eq!(problem("a ż b", (0, 2), (0, 3)), 2..4);
        // Something missing before a letter, at the end of a line, in an
        // empty one.
        assert_eq!(problem("a ż b", (0, 2), (0, 2)), 2..4);
        assert_eq!(problem("a ż\nb", (0, 3), (0, 3)), 2..4);
        assert_eq!(problem("\n", (0, 0), (0, 0)), 0..0);
    }

    #[test]
    fn a_message_is_not_markdown() {
        assert_eq!(
            plain("Type 'A<B>' is *not*\n  `C`"),
            "Type \\'A\\<B\\>\\' is \\*not\\*  \n\u{a0}\u{a0}\\`C\\`"
        );
    }

    #[test]
    fn a_file_outside_the_folder_brings_its_own() {
        let root = std::env::temp_dir().join("bc-hints");
        let path = root.join("src").join("a.ts");
        assert_eq!(place_in(&root, &path), ("src/a.ts".into(), None));
        let library = std::env::temp_dir().join("lib.d.ts");
        let (name, folder) = place_in(&root, &library);
        assert_eq!(name, library.display().to_string());
        assert_eq!(folder, library.parent().map(Path::to_owned));
    }
}
