//! Changes a server proposes: repairs and a new name. Nothing is written
//! before the user saw it, except in the open file, where it can be undone as
//! any other edit. Files on disk go through the document service: each must
//! still hold the text that was shown, and if one does not, the ones already
//! written get their old text back.
use super::{FilePanel, Link, Problems, complete::word_at, lsp, place_in, span, uri_file};
use crate::{
    diff::{Mark, diff, row},
    editor::{Document, amend, changed},
    files::relative,
    theme::{Palette, palette},
};
use bc_engine::{EngineHandle, FileView, Replacement};
use bc_i18n::ui as t;
use gpui_kit::component::{
    ActiveTheme as _, Disableable as _, Icon, Sizable as _,
    button::{Button, ButtonVariants as _},
    h_flex,
    input::{CodeActionProvider, EditorState, Input, InputEvent, InputState, Rope, RopeExt as _},
    v_flex,
};
use gpui_kit::{assets::IconName as Glyph, prelude::FluentBuilder as _, *};
use std::{cell::RefCell, ops::Range, path::Path, rc::Rc, time::Duration};

/// How long a repair waits for the problems of the last change.
const PATIENCE: u32 = 40;
const PAUSE: Duration = Duration::from_millis(50);

pub(crate) type Edits = Vec<(Range<usize>, String)>;

/// One file of a change.
#[derive(Clone, Debug, PartialEq)]
pub(super) struct FileChange {
    /// As the panel names it.
    path: String,
    old: String,
    new: String,
    edits: Edits,
}

pub(super) enum Step {
    Naming(Naming),
    Preview(Preview),
}

pub(super) struct Naming {
    /// Where the name is, in the text that was open then.
    at: usize,
    old: String,
    input: Entity<InputState>,
    problem: Option<String>,
    _events: Subscription,
}

pub(super) struct Preview {
    title: String,
    files: Vec<FileChange>,
    rows: Rc<Vec<Row>>,
    scroll: UniformListScrollHandle,
    focus: FocusHandle,
}

enum Row {
    File {
        path: SharedString,
        added: usize,
        removed: usize,
    },
    Line(Mark, SharedString),
}

/// Something to say over the editor.
pub(super) struct Note {
    text: String,
    failed: bool,
    undo: Option<Vec<FileChange>>,
}

impl Note {
    pub(super) fn say(text: impl Into<String>) -> Self {
        Self {
            text: text.into(),
            failed: false,
            undo: None,
        }
    }

    fn fail(text: impl Into<String>) -> Self {
        Self {
            failed: true,
            ..Self::say(text)
        }
    }
}

/// The edits in the bytes of this text, in order. `None` when they overlap.
pub(super) fn edits(text: &Rope, edits: Vec<lsp::TextEdit>) -> Option<Edits> {
    let mut edits: Edits = edits
        .into_iter()
        // The editor has one kind of line ends; the file keeps its own.
        .map(|edit| (span(text, edit.range), edit.new_text.replace('\r', "")))
        .collect();
    edits.sort_by_key(|(range, _)| range.start);
    let apart = edits
        .windows(2)
        .all(|pair| pair[0].0.end <= pair[1].0.start);
    apart.then_some(edits)
}

fn applied(text: &str, edits: &Edits) -> String {
    let mut new = String::with_capacity(text.len());
    let mut at = 0;
    for (range, with) in edits {
        new.push_str(&text[at..range.start]);
        new.push_str(with);
        at = range.end;
    }
    new.push_str(&text[at..]);
    new
}

impl FileChange {
    /// `name` must be what every edit replaces: the server may have read the
    /// file before it changed.
    fn new(
        path: String,
        old: String,
        wanted: Vec<lsp::TextEdit>,
        name: Option<&str>,
    ) -> Result<Self, String> {
        let edits = edits(&Rope::from(old.as_str()), wanted)
            .filter(|edits| {
                name.is_none_or(|name| {
                    edits.iter().all(|(range, _)| {
                        let here = &old[range.clone()];
                        here.trim_matches(['"', '\'', '`']) == name
                    })
                })
            })
            .ok_or_else(|| t::change_stale(&path))?;
        Ok(Self {
            new: applied(&old, &edits),
            path,
            old,
            edits,
        })
    }

    fn undo(&self) -> Self {
        let (range, with) = changed(&self.new, &self.old);
        Self {
            path: self.path.clone(),
            old: self.new.clone(),
            new: self.old.clone(),
            edits: vec![(range, with.to_owned())],
        }
    }
}

/// The texts of an edit, by file.
fn texts(edit: lsp::WorkspaceEdit) -> Result<Vec<(lsp::Uri, Vec<lsp::TextEdit>)>, String> {
    let plain = |edit: lsp::OneOf<lsp::TextEdit, lsp::AnnotatedTextEdit>| match edit {
        lsp::OneOf::Left(edit) => edit,
        lsp::OneOf::Right(edit) => edit.text_edit,
    };
    let whole = |edit: lsp::TextDocumentEdit| {
        let edits = edit.edits.into_iter().map(plain).collect();
        (edit.text_document.uri, edits)
    };
    match edit.document_changes {
        Some(lsp::DocumentChanges::Edits(edits)) => Ok(edits.into_iter().map(whole).collect()),
        Some(lsp::DocumentChanges::Operations(all)) => all
            .into_iter()
            .map(|operation| match operation {
                lsp::DocumentChangeOperation::Edit(edit) => Ok(whole(edit)),
                // Files are made and moved only in the tree.
                lsp::DocumentChangeOperation::Op(_) => Err(t::change_files().to_owned()),
            })
            .collect(),
        None => Ok(edit.changes.unwrap_or_default().into_iter().collect()),
    }
}

/// `open` is the file in the editor: its text may not be on disk yet.
async fn gather(
    engine: EngineHandle,
    root: std::path::PathBuf,
    open: Option<(String, Rope)>,
    edit: lsp::WorkspaceEdit,
    name: Option<String>,
) -> Result<Vec<FileChange>, String> {
    let mut files = Vec::new();
    for (uri, edits) in texts(edit)? {
        if edits.is_empty() {
            continue;
        }
        let path = uri_file(&uri).ok_or_else(|| t::change_outside(uri.as_str()))?;
        let (path, outside) = place_in(&root, &path);
        if outside.is_some() {
            return Err(t::change_outside(path));
        }
        let old = match &open {
            Some((here, text)) if *here == path => text.to_string(),
            _ => read(&engine, &root, &path).await?,
        };
        let change = FileChange::new(path, old, edits, name.as_deref())?;
        if change.old != change.new {
            files.push(change);
        }
    }
    files.sort_by(|a, b| a.path.cmp(&b.path));
    Ok(files)
}

async fn read(engine: &EngineHandle, root: &Path, path: &str) -> Result<String, String> {
    match engine.read_file(root.to_owned(), relative(path)).await {
        Ok(FileView::Text(file)) => Ok(file.text),
        _ => Err(t::change_unreadable(path)),
    }
}

/// Writes every file or none.
async fn write(engine: &EngineHandle, root: &Path, files: &[FileChange]) -> Result<(), String> {
    let changes = files.iter().map(|file| Replacement {
        path: relative(&file.path),
        old: file.old.clone(),
        new: file.new.clone(),
    });
    let result = engine
        .replace_files(root.to_owned(), changes.collect())
        .await;
    let Err(failed) = result.map_err(|error| format!("{error:#}"))? else {
        return Ok(());
    };
    let problem = match failed.error {
        None => t::change_stale(failed.path.display()),
        Some(error) => format!("{}: {error}", failed.path.display()),
    };
    let left: Vec<_> = failed
        .left
        .iter()
        .map(|path| path.display().to_string())
        .collect();
    Err(if left.is_empty() {
        problem
    } else {
        t::change_half(failed.path.display(), left.join(", "))
    })
}

/// Whether the text can be a name in the code.
fn is_name(text: &str) -> bool {
    !text.starts_with(|letter: char| letter.is_numeric())
        && !text.is_empty()
        && text
            .chars()
            .all(|letter| letter.is_alphanumeric() || "_$".contains(letter))
}

impl FilePanel {
    fn say(&mut self, note: Note, cx: &mut Context<Self>) {
        self.server.note = Some(note);
        cx.notify();
    }

    /// The text being changed is not shown any more.
    pub(crate) fn drop_step(&mut self) {
        self.server.step = None;
        self.server.asking = None;
        if self.server.note.as_ref().is_some_and(|n| n.undo.is_none()) {
            self.server.note = None;
        }
    }

    pub(crate) fn start_rename(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.changing
            || self
                .document
                .as_ref()
                .is_none_or(|document| document.outside.is_some())
        {
            return;
        }
        let Some(open) = self.open_file() else { return };
        let Some(attached) = &open.hints.attached else {
            return;
        };
        let state = open.editor.read(cx);
        let (text, cursor) = (state.text().clone(), state.cursor());
        let question = attached
            .link
            .document
            .ask::<lsp::request::PrepareRenameRequest>(attached.link.about(&text, cursor));
        self.server.asking = Some(cx.spawn_in(window, async move |this, cx| {
            let answer = question.await.ok().flatten();
            let _ = this.update_in(cx, |this, window, cx| {
                let found = match answer {
                    Some(
                        lsp::PrepareRenameResponse::Range(range)
                        | lsp::PrepareRenameResponse::RangeWithPlaceholder { range, .. },
                    ) => span(&text, range),
                    Some(lsp::PrepareRenameResponse::DefaultBehavior { .. }) => {
                        word_at(&text, cursor)
                    }
                    None => 0..0,
                };
                let old = text.slice(found.clone()).to_string();
                if old.is_empty() {
                    return this.say(Note::say(t::rename_nothing()), cx);
                }
                let input = cx.new(|cx| InputState::new(window, cx).default_value(old.clone()));
                input.update(cx, |state, cx| {
                    state.focus(window, cx);
                    state.set_selected_range(0..old.len(), cx);
                });
                let events = cx.subscribe_in(&input, window, |this, _, event, window, cx| {
                    if let InputEvent::PressEnter { .. } = event {
                        this.ask_rename(window, cx);
                    }
                });
                this.server.note = None;
                this.server.step = Some(Step::Naming(Naming {
                    at: found.start,
                    old,
                    input,
                    problem: None,
                    _events: events,
                }));
                cx.notify();
            });
        }));
    }

    /// Asks for the changes that the new name needs, and shows them.
    fn ask_rename(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(Step::Naming(naming)) = &mut self.server.step else {
            return;
        };
        let new = naming.input.read(cx).value().trim().to_owned();
        let (old, at) = (naming.old.clone(), naming.at);
        if new == old || new.is_empty() {
            return self.cancel_step(window, cx);
        }
        if is_name(&old) && !is_name(&new) || new.contains(['\n', '"', '\'', '`', '\\']) {
            naming.problem = Some(t::rename_not_a_name().into());
            return cx.notify();
        }
        naming.problem = None;
        let Some(open) = self.document.as_ref().and_then(Document::open) else {
            return;
        };
        let Some(link) = open.hints.attached.as_ref().map(|a| a.link.clone()) else {
            return;
        };
        let text = open.editor.read(cx).text().clone();
        let place = link.about(&text, at);
        let definition =
            link.document
                .ask::<lsp::request::GotoDefinition>(lsp::GotoDefinitionParams {
                    text_document_position_params: place.clone(),
                    work_done_progress_params: Default::default(),
                    partial_result_params: Default::default(),
                });
        let (engine, root) = (self.engine.clone(), self.root.clone());
        let path = self.document.as_ref().map(|document| document.path.clone());
        let here = path.map(|path| (path, text));
        self.server.asking = Some(cx.spawn_in(window, async move |this, cx| {
            let found = async {
                // A name that was imported is renamed where it comes from. Here
                // it would only get another name in this file.
                let origin = match definition.await.ok().flatten() {
                    Some(lsp::GotoDefinitionResponse::Link(links)) => links
                        .into_iter()
                        .next()
                        .map(|link| (link.target_uri, link.target_selection_range)),
                    Some(lsp::GotoDefinitionResponse::Array(places)) => {
                        places.into_iter().next().map(|p| (p.uri, p.range))
                    }
                    Some(lsp::GotoDefinitionResponse::Scalar(place)) => {
                        Some((place.uri, place.range))
                    }
                    None => None,
                };
                let mut place = place;
                if let Some((uri, range)) = origin
                    && let Some((path, None)) = uri_file(&uri).map(|path| place_in(&root, &path))
                    && here.as_ref().is_some_and(|(here, _)| *here != path)
                    && let Ok(text) = read(&engine, &root, &path).await
                {
                    let text = Rope::from(text.as_str());
                    if text.slice(span(&text, range)) == old.as_str() {
                        place = lsp::TextDocumentPositionParams {
                            text_document: lsp::TextDocumentIdentifier { uri },
                            position: range.start,
                        };
                    }
                }
                let answer = link
                    .document
                    .ask::<lsp::request::Rename>(lsp::RenameParams {
                        text_document_position: place,
                        new_name: new.clone(),
                        work_done_progress_params: Default::default(),
                    })
                    .await;
                let edit = answer.ok().flatten().ok_or_else(|| t::rename_refused())?;
                gather(engine, root, here, edit, Some(old.clone())).await
            }
            .await;
            let _ = this.update_in(cx, |this, window, cx| match found {
                Ok(files) if !files.is_empty() => {
                    this.show_change(t::rename_title(&old, &new), files, window, cx);
                }
                found => {
                    let problem = found.err().unwrap_or_else(|| t::rename_refused().into());
                    if let Some(Step::Naming(naming)) = &mut this.server.step {
                        naming.problem = Some(problem);
                    }
                    cx.notify();
                }
            });
        }));
        cx.notify();
    }

    fn show_change(
        &mut self,
        title: String,
        files: Vec<FileChange>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let compared = files.clone();
        let rows = cx.background_executor().spawn(async move {
            let mut rows = Vec::new();
            for file in compared {
                let diff = diff(Some(&file.old), &file.new);
                rows.push(Row::File {
                    path: file.path.into(),
                    added: diff.added,
                    removed: diff.removed,
                });
                rows.extend(
                    diff.lines
                        .into_iter()
                        .map(|(mark, text, _)| Row::Line(mark, text.replace('\t', "    ").into())),
                );
            }
            rows
        });
        self.server.asking = Some(cx.spawn_in(window, async move |this, cx| {
            let rows = Rc::new(rows.await);
            let _ = this.update_in(cx, |this, window, cx| {
                let focus = cx.focus_handle();
                focus.focus(window, cx);
                this.server.step = Some(Step::Preview(Preview {
                    title,
                    files,
                    rows,
                    scroll: UniformListScrollHandle::new(),
                    focus,
                }));
                cx.notify();
            });
        }));
    }

    fn cancel_step(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.server.step = None;
        self.server.asking = None;
        self.back_to_text(window, cx);
        cx.notify();
    }

    fn back_to_text(&self, window: &mut Window, cx: &mut Context<Self>) {
        if let Some(open) = self.document.as_ref().and_then(Document::open) {
            open.editor.update(cx, |state, cx| state.focus(window, cx));
        }
    }

    /// The user agreed to what was shown.
    fn accept(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if let Some(Step::Preview(preview)) = &self.server.step {
            let files = preview.files.clone();
            self.carry_out(files, true, window, cx);
        }
    }

    fn take_back(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if let Some(files) = self.server.note.as_ref().and_then(|n| n.undo.clone()) {
            self.carry_out(files, false, window, cx);
        }
    }

    /// Changes the files on disk first, then the text in the editor. A clean
    /// file stays saved and unsaved text stays unsaved.
    fn carry_out(
        &mut self,
        files: Vec<FileChange>,
        forward: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.changing {
            return;
        }
        let here = self.document.as_ref().filter(|d| d.outside.is_none());
        let here = here.map(|d| (d.path.clone(), d.open()));
        let (mut mine, mut others) = (None, Vec::new());
        for file in files.iter().cloned() {
            match &here {
                Some((path, Some(open))) if *path == file.path => {
                    if !open.holds(&file.old, cx) {
                        let note = Note::fail(t::change_stale(path));
                        return self.settle(note, window, cx);
                    }
                    mine = Some(file);
                }
                _ => others.push(file),
            }
        }
        self.changing = true;
        cx.notify();
        let (engine, root) = (self.engine.clone(), self.root.clone());
        cx.spawn_in(window, async move |this, cx| {
            let result = write(&engine, &root, &others).await;
            let moved = this.update_in(cx, |this, window, cx| {
                this.changing = false;
                let note = match result {
                    Err(problem) => Note::fail(problem),
                    Ok(()) => match this.change_mine(mine.as_ref(), window, cx) {
                        None => return Err(()),
                        Some(unsaved) => this.done(&files, forward, unsaved),
                    },
                };
                this.settle(note, window, cx);
                Ok(())
            });
            if let Ok(Err(())) = moved {
                // The text moved on while the other files were written.
                let back: Vec<_> = others.iter().map(FileChange::undo).collect();
                let result = write(&engine, &root, &back).await;
                let _ = this.update_in(cx, |this, window, cx| {
                    let path = mine.map(|file| file.path).unwrap_or_default();
                    let note = result.err().unwrap_or_else(|| t::change_stale(path));
                    this.settle(Note::fail(note), window, cx);
                });
            }
        })
        .detach();
    }

    /// Whether the text is left unsaved, or `None` when it is not the same.
    fn change_mine(
        &mut self,
        file: Option<&FileChange>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Option<bool> {
        let Some(file) = file else { return Some(false) };
        let document = self.document.as_ref().filter(|d| d.path == file.path)?;
        let open = document.open()?;
        if !open.holds(&file.old, cx) {
            return None;
        }
        let unsaved = document.unsaved();
        open.editor
            .update(cx, |state, cx| amend(state, &file.edits, window, cx));
        if !unsaved {
            // Asked before the editor says that its text changed.
            cx.defer_in(window, |this, window, cx| this.save(None, window, cx));
        }
        Some(unsaved)
    }

    fn done(&self, files: &[FileChange], forward: bool, unsaved: bool) -> Note {
        let count = t::in_files(files.len() as u64);
        let text = match (forward, unsaved) {
            (true, false) => t::change_done(count),
            (true, true) => t::change_done_unsaved(count),
            (false, _) => t::change_undone(count),
        };
        Note {
            undo: forward.then(|| files.iter().map(FileChange::undo).collect()),
            ..Note::say(text)
        }
    }

    fn settle(&mut self, note: Note, window: &mut Window, cx: &mut Context<Self>) {
        self.server.step = None;
        self.say(note, cx);
        self.back_to_text(window, cx);
        self.refresh(cx);
    }

    /// The name being typed, or what there is to say.
    pub(crate) fn step_bar(&self, p: &Palette, cx: &Context<Self>) -> Option<AnyElement> {
        let bar = || {
            h_flex()
                .w_full()
                .flex_shrink_0()
                .flex_wrap()
                .px_2()
                .py_1()
                .mb_1()
                .gap_1()
                .rounded(px(6.))
                .text_xs()
        };
        if let Some(Step::Naming(naming)) = &self.server.step {
            return Some(
                bar()
                    .bg(p.control)
                    .text_color(p.text_muted)
                    .capture_key_down(cx.listener(|this, event: &KeyDownEvent, window, cx| {
                        if event.keystroke.key == "escape" {
                            this.cancel_step(window, cx);
                            cx.stop_propagation();
                        }
                    }))
                    .child(t::rename_label(&naming.old))
                    .child(
                        div()
                            .flex_1()
                            .min_w(px(120.))
                            .child(Input::new(&naming.input).xsmall()),
                    )
                    .child(
                        Button::new("rename-show")
                            .xsmall()
                            .primary()
                            .label(t::rename_show())
                            .on_click(cx.listener(|this, _, window, cx| {
                                this.ask_rename(window, cx);
                            })),
                    )
                    .child(
                        Button::new("rename-cancel")
                            .xsmall()
                            .ghost()
                            .label(t::cancel())
                            .on_click(cx.listener(|this, _, window, cx| {
                                this.cancel_step(window, cx);
                            })),
                    )
                    .children(naming.problem.clone().map(|problem| {
                        div().w_full().text_color(p.error_foreground).child(problem)
                    }))
                    .into_any_element(),
            );
        }
        let note = self.server.note.as_ref()?;
        let (background, color) = if note.failed {
            (p.error.opacity(0.1), p.error_foreground)
        } else {
            (p.control, p.text_muted)
        };
        Some(
            bar()
                .bg(background)
                .text_color(color)
                .child(div().flex_1().min_w(px(120.)).child(note.text.clone()))
                .when(note.undo.is_some(), |s| {
                    s.child(
                        Button::new("change-undo")
                            .xsmall()
                            .outline()
                            .label(t::menu_undo())
                            .disabled(self.changing)
                            .on_click(cx.listener(|this, _, window, cx| {
                                this.take_back(window, cx);
                            })),
                    )
                })
                .child(
                    Button::new("note-close")
                        .xsmall()
                        .ghost()
                        .icon(Icon::new(Glyph::X))
                        .tooltip(t::close())
                        .on_click(cx.listener(|this, _, _, cx| {
                            this.server.note = None;
                            cx.notify();
                        })),
                )
                .into_any_element(),
        )
    }

    /// Stands in place of the editor until the user decides.
    pub(crate) fn preview(&self, p: &Palette, cx: &Context<Self>) -> Option<AnyElement> {
        let Some(Step::Preview(preview)) = &self.server.step else {
            return None;
        };
        let rows = preview.rows.clone();
        let list = uniform_list("change", rows.len(), move |range, _, cx| {
            let p = palette(cx);
            range
                .map(|i| match &rows[i] {
                    Row::Line(mark, text) => row(*mark, text.clone(), p, cx),
                    Row::File {
                        path,
                        added,
                        removed,
                    } => h_flex()
                        .h(px(18.))
                        .w_full()
                        .px_2()
                        .gap_2()
                        .text_xs()
                        .bg(p.control)
                        .text_color(p.text)
                        .child(div().min_w_0().truncate().child(path.clone()))
                        .child(
                            div()
                                .text_color(p.success_foreground)
                                .child(format!("+{added}")),
                        )
                        .child(
                            div()
                                .text_color(p.error_foreground)
                                .child(format!("−{removed}")),
                        ),
                })
                .collect()
        })
        .track_scroll(&preview.scroll)
        .flex_1()
        .min_h_0();
        Some(
            v_flex()
                .id("change-preview")
                .track_focus(&preview.focus)
                .flex_1()
                .min_h_0()
                .w_full()
                .on_key_down(cx.listener(|this, event: &KeyDownEvent, window, cx| {
                    match event.keystroke.key.as_str() {
                        "escape" if !this.changing => this.cancel_step(window, cx),
                        "enter" => this.accept(window, cx),
                        _ => return,
                    }
                    cx.stop_propagation();
                }))
                .child(
                    h_flex()
                        .flex_wrap()
                        .flex_shrink_0()
                        .px_2()
                        .py_1()
                        .gap_1()
                        .text_xs()
                        .text_color(p.text)
                        .child(div().flex_1().min_w(px(140.)).child(preview.title.clone()))
                        .child(
                            Button::new("change-apply")
                                .xsmall()
                                .primary()
                                .label(t::change_apply(t::in_files(preview.files.len() as u64)))
                                .disabled(self.changing)
                                .on_click(cx.listener(|this, _, window, cx| {
                                    this.accept(window, cx);
                                })),
                        )
                        .child(
                            Button::new("change-cancel")
                                .xsmall()
                                .ghost()
                                .label(t::cancel())
                                .disabled(self.changing)
                                .on_click(cx.listener(|this, _, window, cx| {
                                    this.cancel_step(window, cx);
                                })),
                        ),
                )
                .child(list)
                .border_1()
                .border_color(cx.theme().border)
                .rounded(px(6.))
                .into_any_element(),
        )
    }

    /// A repair the user chose from the menu.
    fn repair(
        &mut self,
        title: String,
        edit: lsp::WorkspaceEdit,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let here = self.document.as_ref().and_then(|document| {
            let text = document.open()?.editor.read(cx).text().clone();
            Some((document.path.clone(), text))
        });
        let path = here.as_ref().map(|(path, _)| path.clone());
        let files = gather(self.engine.clone(), self.root.clone(), here, edit, None);
        self.server.asking = Some(cx.spawn_in(window, async move |this, cx| {
            let files = files.await;
            let _ = this.update_in(cx, |this, window, cx| match files {
                Err(problem) => this.say(Note::fail(problem), cx),
                Ok(files) => match files.as_slice() {
                    [] => {}
                    // In front of the user, and undone like typing.
                    [file] if Some(&file.path) == path.as_ref() => {
                        let open = this.document.as_ref().and_then(Document::open);
                        match open.filter(|open| open.holds(&file.old, cx)) {
                            Some(open) => open
                                .editor
                                .update(cx, |state, cx| amend(state, &file.edits, window, cx)),
                            None => this.say(Note::fail(t::change_stale(&file.path)), cx),
                        }
                    }
                    _ => this.show_change(title, files, window, cx),
                },
            });
        }));
    }
}

/// Repairs of the problem at the cursor.
pub(super) struct Fixes {
    pub(super) link: Rc<Link>,
    pub(super) problems: Rc<RefCell<Problems>>,
    pub(super) panel: WeakEntity<FilePanel>,
}

impl Fixes {
    fn ask(
        &self,
        range: lsp::Range,
        diagnostics: Vec<lsp::Diagnostic>,
        only: Option<Vec<lsp::CodeActionKind>>,
    ) -> impl Future<Output = Result<Option<lsp::CodeActionResponse>>> + use<> {
        self.link
            .document
            .ask::<lsp::request::CodeActionRequest>(lsp::CodeActionParams {
                text_document: self.link.id(),
                range,
                context: lsp::CodeActionContext {
                    diagnostics,
                    only,
                    trigger_kind: Some(lsp::CodeActionTriggerKind::INVOKED),
                },
                work_done_progress_params: Default::default(),
                partial_result_params: Default::default(),
            })
    }
}

impl CodeActionProvider for Fixes {
    fn id(&self) -> SharedString {
        "language-server".into()
    }

    fn code_actions(
        &self,
        state: Entity<EditorState>,
        range: Range<usize>,
        _: &mut Window,
        cx: &mut App,
    ) -> Task<Result<Vec<lsp::CodeAction>>> {
        let this = Self {
            link: self.link.clone(),
            problems: self.problems.clone(),
            panel: self.panel.clone(),
        };
        cx.spawn(async move |cx| {
            for _ in 0..PATIENCE {
                if !this.problems.borrow().stale {
                    break;
                }
                cx.background_executor().timer(PAUSE).await;
            }
            let text = state.read_with(cx, |state, _| state.text().clone());
            this.link.sync(&text);
            // The ones under the cursor, or else on its line.
            let (found, unused) = {
                let problems = this.problems.borrow();
                let touching = |from: usize, to: usize| {
                    let near = problems.items.iter();
                    near.filter(|problem| problem.range.start <= to && problem.range.end >= from)
                        .collect::<Vec<_>>()
                };
                let end = range.end.min(text.len());
                let mut found = touching(range.start.min(end), end);
                if found.is_empty() {
                    let row = text.offset_to_point(end).row;
                    found = touching(text.line_start_offset(row), text.line_end_offset(row));
                }
                if problems.stale {
                    found.clear();
                }
                let unused = found.iter().any(|problem| problem.unused);
                let raw: Vec<_> = found.iter().map(|problem| problem.raw.clone()).collect();
                (raw, unused)
            };
            let mut actions = Vec::new();
            if let Some(place) = found.first().map(|problem| problem.range) {
                actions.extend(this.ask(place, found, None).await.ok().flatten());
                if unused {
                    let kind = lsp::CodeActionKind::new("source.removeUnusedImports");
                    let answer = this.ask(place, Vec::new(), Some(vec![kind])).await;
                    actions.extend(answer.ok().flatten());
                }
            }
            // Commands would run in the server, unseen.
            let actions: Vec<_> = actions
                .into_iter()
                .flatten()
                .filter_map(|action| match action {
                    lsp::CodeActionOrCommand::CodeAction(action) => Some(action),
                    lsp::CodeActionOrCommand::Command(_) => None,
                })
                .filter(|action| action.disabled.is_none())
                .filter(|action| action.edit.is_some() || action.data.is_some())
                .collect();
            let _ = this.panel.update(cx, |panel, cx| {
                if actions.is_empty() {
                    panel.say(Note::say(t::fixes_none()), cx);
                } else if panel.server.note.take_if(|n| n.undo.is_none()).is_some() {
                    cx.notify();
                }
            });
            Ok(actions)
        })
    }

    fn perform_code_action(
        &self,
        _: Entity<EditorState>,
        action: lsp::CodeAction,
        _: bool,
        window: &mut Window,
        cx: &mut App,
    ) -> Task<Result<()>> {
        let (link, panel) = (self.link.clone(), self.panel.clone());
        window.spawn(cx, async move |cx| {
            let title = action.title.clone();
            let edit = match action.edit {
                Some(edit) => Some(edit),
                None => {
                    let question = link
                        .document
                        .ask::<lsp::request::CodeActionResolveRequest>(action);
                    question.await?.edit
                }
            };
            if let Some(edit) = edit {
                panel.update_in(cx, |panel, window, cx| {
                    panel.repair(title, edit, window, cx);
                })?;
            }
            Ok(())
        })
    }
}

#[cfg(feature = "visual-test")]
impl FilePanel {
    pub(crate) fn is_naming(&self) -> bool {
        matches!(self.server.step, Some(Step::Naming(_)))
    }

    /// The files in the preview.
    pub(crate) fn previewed(&self) -> Option<Vec<String>> {
        match &self.server.step {
            Some(Step::Preview(preview)) => {
                Some(preview.files.iter().map(|file| file.path.clone()).collect())
            }
            _ => None,
        }
    }

    /// What is said over the editor, and whether it is bad news.
    pub(crate) fn noted(&self) -> Option<(String, bool)> {
        let note = self.server.note.as_ref()?;
        Some((note.text.clone(), note.failed))
    }

    pub(crate) fn press_undo(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.take_back(window, cx);
    }
}

#[cfg(test)]
mod tests {
    use super::{FileChange, is_name, lsp, texts};

    fn edit(line: u32, from: u32, to: u32, new: &str) -> lsp::TextEdit {
        let at = |column| lsp::Position::new(line, column);
        lsp::TextEdit::new(lsp::Range::new(at(from), at(to)), new.into())
    }

    fn change(old: &str, edits: Vec<lsp::TextEdit>) -> Result<FileChange, String> {
        FileChange::new("a.ts".into(), old.into(), edits, Some("pole"))
    }

    #[test]
    fn edits_count_from_the_old_text() {
        let old = "'🦀' + pole;\npole();\n";
        // Not in order, as servers may send them.
        let edits = vec![edit(1, 0, 4, "żółw"), edit(0, 7, 11, "żółw")];
        let found = change(old, edits).unwrap();
        assert_eq!(found.new, "'🦀' + żółw;\nżółw();\n");
        let undo = found.undo();
        assert_eq!((undo.old, undo.new), (found.new, found.old));
    }

    #[test]
    fn an_edit_about_another_text_is_refused() {
        assert!(change("pole pole", vec![edit(0, 1, 5, "x")]).is_err());
        assert!(change("pole", vec![edit(0, 0, 4, "x"), edit(0, 0, 4, "y")]).is_err());
        assert!(change("a['pole']", vec![edit(0, 2, 8, "'x'")]).is_ok());
    }

    #[test]
    fn a_server_does_not_make_files() {
        let create = lsp::ResourceOp::Create(lsp::CreateFile {
            uri: "file:///a.ts".parse().unwrap(),
            options: None,
            annotation_id: None,
        });
        let operation = lsp::DocumentChangeOperation::Op(create);
        assert!(
            texts(lsp::WorkspaceEdit {
                document_changes: Some(lsp::DocumentChanges::Operations(vec![operation])),
                ..Default::default()
            })
            .is_err()
        );
    }

    #[test]
    fn a_name_is_one_word() {
        for name in ["a", "_a1", "$", "żółw"] {
            assert!(is_name(name), "{name}");
        }
        for name in ["", "1a", "a b", "a-b", "a;"] {
            assert!(!is_name(name), "{name}");
        }
    }
}
