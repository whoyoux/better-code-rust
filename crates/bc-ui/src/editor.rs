//! The file open in the file panel and its editor (GIT-11): what is not saved
//! yet, saving in the background, and a file that changed on disk meanwhile.
//! Nothing here writes over a change it has not shown.
use crate::{
    EDITOR, FindInChat,
    code::Language,
    diff::{Mark, diff, row},
    files::{Attention, FilePanel, color, note, pdf::PdfPreview, preview::FilePreview, relative},
    highlight::{Reader, factory},
    hints::{FindUsages, GoBack, Rename, ShowSignature},
    theme::{Palette, palette},
};
use bc_engine::{FileFormat, FileRevision, FileText, FileView, FileWrite, UnsavedFile};
use bc_i18n::ui as t;
use gpui_kit::component::{
    ActiveTheme as _, Disableable as _, Icon, Sizable as _, WindowExt as _,
    button::{Button, ButtonVariants as _},
    dialog::DialogFooter,
    h_flex,
    input::{
        AutoClosingPair, BracketPair, Copy, Cut, Editor, EditorState, Enter, Escape,
        GoToDefinition, GutterStyle, IndentInline, InputEditsEvent, InputEvent, Paste, Redo, Rope,
        Search, SelectAll, ShowHover, TabSize, ToggleCodeActions, language_config::LanguageConfig,
        set_language_config,
    },
    v_flex,
};
use gpui_kit::{assets::IconName as Glyph, prelude::FluentBuilder as _, *};
use std::{cell::RefCell, ops::Range, rc::Rc};

/// What waits until the file is saved or dropped.
pub(crate) type Then = Box<dyn FnOnce(&mut Window, &mut App)>;

/// Editing rules of every language but Python and plain text.
const CODE: &str = "better-code";
/// Lines of a new file read to learn how it is indented.
const SAMPLE: usize = 2_000;

pub(crate) struct Document {
    /// Relative to the folder, or whole when the file is outside it.
    pub(crate) path: String,
    /// The own folder of a file outside the project. It is only read.
    pub(crate) outside: Option<std::path::PathBuf>,
    pub(crate) shown: Shown,
    pub(crate) preview: Option<Preview>,
    pub(crate) source: bool,
}

/// What is shown instead of the text.
#[derive(Clone)]
pub(crate) enum Preview {
    Image(Entity<FilePreview>),
    Pdf(Entity<PdfPreview>),
}

impl Preview {
    fn view(&self) -> AnyElement {
        match self {
            Self::Image(view) => view.clone().into_any_element(),
            Self::Pdf(view) => view.clone().into_any_element(),
        }
    }
}

pub(crate) enum Shown {
    Loading,
    Note(fn() -> &'static str),
    Failed(String),
    Open(Box<Open>),
}

pub(crate) struct Open {
    pub(crate) editor: Entity<EditorState>,
    #[cfg_attr(not(feature = "visual-test"), expect(dead_code))]
    pub(crate) colors: Option<Rc<RefCell<Reader>>>,
    /// The text of `revision`.
    saved: Rope,
    dirty: bool,
    format: FileFormat,
    /// The file on disk the text comes from, `None` when there is none.
    revision: Option<FileRevision>,
    pub(crate) saving: bool,
    /// Asked to save again while saving.
    again: bool,
    waiting: Vec<Then>,
    error: Option<String>,
    conflict: Option<Conflict>,
    pub(crate) hints: crate::hints::EditorHints,
    _events: [Subscription; 3],
}

/// The file on disk differs from the one the unsaved text comes from.
struct Conflict {
    disk: Disk,
    differences: Option<Rc<Vec<(Mark, SharedString)>>>,
    scroll: UniformListScrollHandle,
}

enum Disk {
    Text(FileText),
    Gone,
    /// Too large, or not text.
    Other,
}

impl Document {
    pub(crate) fn file_name(&self) -> &str {
        let name = self.path.rsplit(['/', std::path::MAIN_SEPARATOR]).next();
        name.unwrap_or_default()
    }

    pub(crate) fn unsaved(&self) -> bool {
        matches!(&self.shown, Shown::Open(open) if open.dirty || open.saving)
    }

    pub(crate) fn open(&self) -> Option<&Open> {
        match &self.shown {
            Shown::Open(open) => Some(open),
            _ => None,
        }
    }

    pub(crate) fn open_mut(&mut self) -> Option<&mut Open> {
        match &mut self.shown {
            Shown::Open(open) => Some(open),
            _ => None,
        }
    }
}

pub(crate) fn install(cx: &mut App) {
    // No pair for `'`: it starts a lifetime in Rust and ends words in comments.
    let brackets = [("(", ")"), ("[", "]"), ("{", "}")];
    set_language_config(
        CODE,
        LanguageConfig::default()
            .brackets(brackets.map(|(open, close)| BracketPair::new(open, close)))
            .auto_closing_pairs(
                brackets
                    .into_iter()
                    .chain([("\"", "\"")])
                    .map(|(open, close)| AutoClosingPair::new(open, close)),
            ),
        cx,
    );
    // GPUI Kit has only Ctrl+Y there; VS Code and most editors have both.
    if !cfg!(target_os = "macos") {
        cx.bind_keys([KeyBinding::new("ctrl-shift-z", Redo, Some(EDITOR))]);
    }
}

/// How the lines of `text` are indented: tabs, or the usual step in spaces.
fn indentation(text: &str) -> TabSize {
    let (mut tabs, mut spaces, mut before) = (0, [0usize; 9], 0);
    for line in text.lines().take(SAMPLE) {
        if line.trim().is_empty() {
            continue;
        }
        if line.starts_with('\t') {
            tabs += 1;
            continue;
        }
        let width = line.len() - line.trim_start_matches(' ').len();
        let step = width.abs_diff(before);
        if matches!(step, 2 | 4 | 8) {
            spaces[step] += 1;
        }
        before = width;
    }
    let found: usize = spaces.iter().sum();
    let size = [4, 2, 8]
        .into_iter()
        .max_by_key(|size| (spaces[*size], 8 - size.abs_diff(4)))
        .filter(|_| found > 0);
    TabSize {
        tab_size: size.unwrap_or(4),
        hard_tabs: tabs > found,
    }
}

/// The part of `old` that differs from `new`, and what stands there in `new`.
pub(crate) fn changed<'a>(old: &str, new: &'a str) -> (Range<usize>, &'a str) {
    let mut head = old
        .bytes()
        .zip(new.bytes())
        .take_while(|(a, b)| a == b)
        .count();
    while !old.is_char_boundary(head) || !new.is_char_boundary(head) {
        head -= 1;
    }
    let mut tail = old[head..]
        .bytes()
        .rev()
        .zip(new[head..].bytes().rev())
        .take_while(|(a, b)| a == b)
        .count();
    while !old.is_char_boundary(old.len() - tail) || !new.is_char_boundary(new.len() - tail) {
        tail -= 1;
    }
    (head..old.len() - tail, &new[head..new.len() - tail])
}

/// Where `at` is after `range` became `length` bytes long.
fn moved(at: usize, range: &Range<usize>, length: usize) -> usize {
    if at <= range.start {
        at
    } else if at >= range.end {
        at - range.len() + length
    } else {
        at.min(range.start + length)
    }
}

/// Makes the edits, given in order, at once. The cursor stays at its text and
/// the text at its place in the window.
pub(crate) fn amend(
    state: &mut EditorState,
    edits: &[(Range<usize>, String)],
    window: &mut Window,
    cx: &mut Context<EditorState>,
) {
    let Some(((first, _), (last, _))) = edits.first().zip(edits.last()) else {
        return;
    };
    let range = first.start..last.end;
    let mut with = String::new();
    let mut at = range.start;
    for (range, new) in edits {
        with.push_str(&state.text().slice(at..range.start).to_string());
        with.push_str(new);
        at = range.end;
    }
    let follow = |offset| {
        let edits = edits.iter().rev();
        edits.fold(offset, |at, (range, new)| moved(at, range, new.len()))
    };
    let row = |state: &EditorState| state.cursor_position().line as f32;
    let (selected, mut scroll, before) =
        (state.selected_range(), state.scroll_offset(), row(state));
    state.set_selected_range(range, cx);
    state.replace(with, window, cx);
    state.set_selected_range(follow(selected.start)..follow(selected.end), cx);
    scroll.y -= (row(state) - before) * state.line_height().unwrap_or_default();
    scroll.y = scroll.y.min(px(0.));
    state.set_scroll_offset(scroll, cx);
}

impl FilePanel {
    pub(crate) fn unsaved(&self) -> bool {
        self.document.as_ref().is_some_and(Document::unsaved)
    }

    pub(crate) fn open_file(&mut self) -> Option<&mut Open> {
        self.document.as_mut()?.open_mut()
    }

    /// Shows what was read from disk.
    pub(crate) fn arrived(&mut self, view: FileView, window: &mut Window, cx: &mut Context<Self>) {
        let Some(view) = self.restore(view, window, cx) else {
            return;
        };
        let Some(document) = &mut self.document else {
            return;
        };
        let view = match view {
            FileView::Image(mut image) if !document.unsaved() => {
                let text = image.source.take();
                document.preview = Some(Preview::Image(cx.new(|cx| FilePreview::new(*image, cx))));
                self.focus = false;
                if let Some(text) = text {
                    FileView::Text(text)
                } else {
                    document.source = false;
                    document.shown = Shown::Loading;
                    cx.notify();
                    return;
                }
            }
            FileView::Pdf { .. } if !document.unsaved() => {
                let place = match &document.preview {
                    Some(Preview::Pdf(old)) => old.read(cx).place(),
                    _ => Default::default(),
                };
                let file = document.place(&self.root);
                let engine = self.engine.clone();
                let view = cx.new(|cx| PdfPreview::new(engine, file, place, window, cx));
                if std::mem::take(&mut self.focus) {
                    view.read(cx).focus_handle().focus(window, cx);
                }
                document.preview = Some(Preview::Pdf(view));
                document.source = false;
                document.shown = Shown::Loading;
                cx.notify();
                return;
            }
            FileView::Image(mut image) => {
                image.source.take().map_or(FileView::Binary, FileView::Text)
            }
            other => {
                document.preview = None;
                document.source = false;
                other
            }
        };
        if let Shown::Open(open) = &mut document.shown {
            match open.compare(&view, cx) {
                Change::None => {}
                Change::Adopt => {
                    if let FileView::Text(text) = view {
                        open.adopt(text, window, cx);
                    }
                }
                Change::Conflict(disk) => open.conflict = Some(Conflict::new(disk)),
                Change::Lost => document.shown = Shown::without_text(&view),
            }
            self.text_changed(cx);
            cx.notify();
            return;
        }
        document.shown = match view {
            FileView::Text(text) => Shown::Open(Box::new(open(&document.path, text, window, cx))),
            view => Shown::without_text(&view),
        };
        self.opened(window, cx);
    }

    /// The keyboard and the way to a definition go to a file just opened.
    pub(crate) fn opened(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if let Some(open) = self.document.as_ref().and_then(Document::open) {
            if std::mem::take(&mut self.focus) {
                open.editor.update(cx, |s, cx| s.focus(window, cx));
            }
            if let Some(goal) = self.server.goal.take() {
                open.reach(goal, window, cx);
            }
        }
        self.sync_hints(cx);
        cx.notify();
    }

    /// Writes the text to disk, then does `then` if nothing is left to save.
    pub(crate) fn save(&mut self, then: Option<Then>, window: &mut Window, cx: &mut Context<Self>) {
        if self.changing {
            return;
        }
        let (engine, root) = (self.engine.clone(), self.root.clone());
        let Some(document) = &mut self.document else {
            return;
        };
        if document.outside.is_some() {
            return;
        }
        let path = document.path.clone();
        let Some(open) = document.open_mut() else {
            return;
        };
        if open.conflict.is_some() {
            // The user first decides which version stays.
            cx.emit(Attention);
            return;
        }
        open.waiting.extend(then);
        if open.saving {
            open.again = true;
            return;
        }
        if !open.dirty && open.revision.is_some() {
            for then in open.waiting.drain(..) {
                window.defer(cx, then);
            }
            return;
        }
        open.saving = true;
        open.error = None;
        let text = open.editor.read(cx).text().clone();
        let request = engine.write_file(
            root,
            relative(&path),
            text.to_string(),
            open.format,
            open.revision,
        );
        // What was read before this moment is not the file any more.
        self.reads += 1;
        cx.spawn_in(window, async move |this, cx| {
            let result = request.await.map_err(|error| format!("{error:#}"));
            let _ = this.update_in(cx, |this, window, cx| {
                this.written(&path, text, result, window, cx);
            });
        })
        .detach();
        cx.notify();
    }

    fn written(
        &mut self,
        path: &str,
        text: Rope,
        result: Result<FileWrite, String>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.reads += 1;
        let document = self.document.as_mut().filter(|d| d.path == path);
        let Some(open) = document.and_then(Document::open_mut) else {
            return;
        };
        open.saving = false;
        let again = std::mem::take(&mut open.again);
        match result {
            Ok(FileWrite::Saved(revision)) => {
                open.revision = Some(revision);
                open.saved = text;
                open.compare_text(cx);
                if !open.dirty {
                    for then in open.waiting.drain(..) {
                        window.defer(cx, then);
                    }
                } else if again {
                    self.save(None, window, cx);
                } else {
                    open.waiting.clear();
                }
            }
            Ok(FileWrite::Conflict) => {
                open.waiting.clear();
                cx.emit(Attention);
            }
            Err(error) => {
                open.waiting.clear();
                open.error = Some(error);
                cx.emit(Attention);
            }
        }
        // Before what waits for the save can end the program.
        self.keep_text(cx);
        // Also reads the version that won.
        self.refresh(cx);
        cx.notify();
    }

    /// Does `then` once no text can be lost by it: at once, or after the user
    /// saved or dropped the changes.
    pub(crate) fn leave(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
        then: impl FnOnce(&mut Self, &mut Window, &mut Context<Self>) + 'static,
    ) {
        if !self.unsaved() {
            return then(self, window, cx);
        }
        let panel = cx.weak_entity();
        self.ask(window, cx, move |window, cx| {
            let _ = panel.update(cx, |this, cx| then(this, window, cx));
        });
    }

    /// Save, discard or cancel. Cancel leaves everything as it is.
    pub(crate) fn ask(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
        then: impl FnOnce(&mut Window, &mut App) + 'static,
    ) {
        let Some(document) = &self.document else {
            return;
        };
        window.activate_window();
        if window.has_active_dialog(cx) {
            return;
        }
        let name = document.path.rsplit('/').next().unwrap_or_default();
        let title = t::unsaved_title(name);
        let panel = cx.entity();
        // The question is drawn many times and answered once.
        let then: Rc<RefCell<Option<Then>>> = Rc::new(RefCell::new(Some(Box::new(then))));
        let save = {
            let (panel, then) = (panel.clone(), then.clone());
            move |window: &mut Window, cx: &mut App| {
                let then = then.take();
                panel.update(cx, |this, cx| this.save(then, window, cx));
            }
        };
        let discard = move |window: &mut Window, cx: &mut App| {
            let then = then.take();
            panel.update(cx, |this, cx| {
                this.close(cx);
            });
            if let Some(then) = then {
                then(window, cx);
            }
        };
        // The dialog takes Enter before a button does, whichever has the focus.
        let (on_discard, on_cancel) = (cx.focus_handle(), cx.focus_handle());
        window.open_alert_dialog(cx, move |dialog, _, _| {
            let (save, discard) = (save.clone(), discard.clone());
            let (enter_save, enter_discard) = (save.clone(), discard.clone());
            let (discarding, cancelling) = (on_discard.clone(), on_cancel.clone());
            dialog
                .title(title.clone())
                .description(t::unsaved_text())
                .on_ok(move |_, window, cx| {
                    if discarding.is_focused(window) {
                        enter_discard(window, cx);
                    } else if !cancelling.is_focused(window) {
                        enter_save(window, cx);
                    }
                    true
                })
                .footer(
                    DialogFooter::new()
                        .child(
                            // The first one has the focus.
                            Button::new("unsaved-save")
                                .primary()
                                .label(t::save())
                                .on_click(move |_, window, cx| {
                                    window.close_dialog(cx);
                                    save(window, cx);
                                }),
                        )
                        .child(
                            Button::new("unsaved-discard")
                                .track_focus(&on_discard)
                                .label(t::discard())
                                .on_click(move |_, window, cx| {
                                    window.close_dialog(cx);
                                    discard(window, cx);
                                }),
                        )
                        .child(
                            Button::new("unsaved-cancel")
                                .track_focus(&on_cancel)
                                .ghost()
                                .label(t::cancel())
                                .on_click(|_, window, cx| window.close_dialog(cx)),
                        ),
                )
        });
    }

    /// Takes the version on disk. Undo brings the user's text back.
    pub(crate) fn load_disk(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(open) = self.open_file() else {
            return;
        };
        match open.conflict.take().map(|conflict| conflict.disk) {
            Some(Disk::Text(text)) => open.adopt(text, window, cx),
            Some(Disk::Gone | Disk::Other) => {
                // Says what is there now.
                if let Some(document) = &mut self.document {
                    document.shown = Shown::Loading;
                }
                self.refresh(cx);
            }
            None => {}
        }
        self.keep_text(cx);
        cx.notify();
    }

    /// Puts the user's text over the version on disk that was shown.
    pub(crate) fn keep_mine(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(open) = self.open_file() else {
            return;
        };
        let Some(conflict) = open.conflict.take() else {
            return;
        };
        open.revision = match &conflict.disk {
            Disk::Text(text) => Some(text.revision),
            Disk::Gone | Disk::Other => None,
        };
        open.dirty = true;
        self.save(None, window, cx);
    }

    pub(crate) fn toggle_differences(&mut self, cx: &mut Context<Self>) {
        let Some(open) = self.open_file() else {
            return;
        };
        let mine = open.editor.read(cx).text().to_string();
        if let Some(conflict) = &mut open.conflict
            && let Disk::Text(disk) = &conflict.disk
        {
            conflict.differences = match conflict.differences {
                Some(_) => None,
                None => Some(Rc::new(
                    diff(Some(&disk.text), &mine)
                        .lines
                        .into_iter()
                        .map(|(mark, text, _)| (mark, text.replace('\t', "    ").into()))
                        .collect(),
                )),
            };
        }
        cx.notify();
    }

    pub(crate) fn document(&self, document: &Document, cx: &Context<Self>) -> AnyElement {
        let p = palette(cx);
        let mark = self.marks.get(&document.path).copied();
        let close = if self.split() {
            (Glyph::X, t::close_file())
        } else {
            (Glyph::ArrowLeft, t::back_to_files())
        };
        let open = document.open();
        let dirty = open.is_some_and(|open| open.dirty);
        let header = h_flex()
            .w_full()
            .flex_shrink_0()
            .h(px(28.))
            .gap_1()
            .px_1()
            .child(
                Button::new("file-back")
                    .ghost()
                    .xsmall()
                    .icon(Icon::new(close.0))
                    .tooltip(close.1)
                    .on_click(cx.listener(|this, _, window, cx| {
                        if !this.split() && this.unsaved() {
                            this.browse(window, cx);
                        } else {
                            this.leave(window, cx, |this, _, cx| this.close(cx));
                        }
                    })),
            )
            .child(
                div()
                    .min_w_0()
                    .truncate()
                    .text_xs()
                    .font_family(cx.theme().mono_font_family.clone())
                    .text_color(mark.map_or(p.text_muted, |m| color(m, p)))
                    .child(match &document.outside {
                        // Its folder is long and not the user's.
                        Some(_) => document.file_name().to_owned(),
                        None => document.path.clone(),
                    }),
            )
            .when(dirty, |s| s.child(dot(p)))
            .when(document.outside.is_some(), |s| {
                s.child(
                    div()
                        .flex_shrink_0()
                        .px_1p5()
                        .rounded(px(4.))
                        .bg(p.control)
                        .text_xs()
                        .text_color(p.text_muted)
                        .child(t::read_only()),
                )
            })
            .child(div().flex_1())
            .children(self.hint_buttons(p, cx))
            .when(dirty, |s| {
                s.child(
                    Button::new("file-save")
                        .ghost()
                        .xsmall()
                        .label(t::save())
                        .tooltip(if cfg!(target_os = "macos") {
                            "⌘S"
                        } else {
                            "Ctrl+S"
                        })
                        .disabled(open.is_some_and(|o| o.saving || o.conflict.is_some()))
                        .on_click(cx.listener(|this, _, window, cx| this.save(None, window, cx))),
                )
            });
        let external = document.preview.is_some()
            || matches!(document.shown, Shown::Note(_) | Shown::Failed(_));
        let header = header
            .when(document.preview.is_some() && open.is_some(), |s| {
                s.child(
                    Button::new("source")
                        .ghost()
                        .xsmall()
                        .label(if document.source {
                            t::image_show()
                        } else {
                            t::image_source()
                        })
                        .disabled(document.unsaved())
                        .on_click(cx.listener(|this, _, _, cx| {
                            if let Some(d) = &mut this.document {
                                d.source = !d.source;
                                cx.notify();
                            }
                        })),
                )
            })
            .when(external, |s| {
                s.child(
                    Button::new("external")
                        .ghost()
                        .xsmall()
                        .icon(Icon::new(Glyph::ExternalLink))
                        .tooltip(t::tree_external())
                        .on_click(cx.listener(|this, _, _, cx| {
                            if let Some(d) = &this.document {
                                this.system_open(d.path.clone(), false, cx);
                            }
                        })),
                )
            });
        let body = if let Some(preview) = &document.preview
            && !document.source
        {
            preview.view()
        } else {
            match &document.shown {
                Shown::Loading => note(t::loading(), p).into_any_element(),
                Shown::Note(text) => note(text(), p).into_any_element(),
                Shown::Failed(error) => note(error.clone(), p).into_any_element(),
                Shown::Open(open) => v_flex()
                    .flex_1()
                    .min_h_0()
                    .w_full()
                    .children(self.hint_bar(p, cx))
                    .children(self.step_bar(p, cx))
                    .when_some(open.error.clone(), |s, error| {
                        s.child(
                            banner(p.error.opacity(0.1))
                                .text_color(p.error_foreground)
                                .child(error),
                        )
                    })
                    .when_some(open.conflict.as_ref(), |s, conflict| {
                        s.child(conflict.banner(p, cx))
                    })
                    .child({
                        let conflict = open.conflict.as_ref();
                        conflict
                            .and_then(Conflict::differences)
                            .or_else(|| self.preview(p, cx))
                            .unwrap_or_else(|| open.view(document.outside.is_some(), cx))
                    })
                    .children(self.usages(p, cx))
                    .into_any_element(),
            }
        };
        v_flex()
            .flex_1()
            .min_h_0()
            .min_w_0()
            .on_action(cx.listener(|this, _: &GoBack, window, cx| this.go_back(window, cx)))
            .on_action(cx.listener(|this, _: &FindUsages, _, cx| this.find_usages(cx)))
            .on_action(cx.listener(|this, _: &ShowSignature, _, cx| this.ask_arguments(cx)))
            .on_action(cx.listener(|this, _: &Rename, window, cx| this.start_rename(window, cx)))
            // The key of the window wins over the same one of the editor.
            .on_action(cx.listener(|this, _: &FindInChat, window, cx| {
                match this.document.as_ref().and_then(|d| d.open()) {
                    Some(_) => window.dispatch_action(Box::new(Search), cx),
                    None => cx.propagate(),
                }
            }))
            // Before the editor indents the line or drops its selection.
            .capture_action(cx.listener(|this, _: &IndentInline, window, cx| {
                if this.choose(window, cx) {
                    cx.stop_propagation();
                }
            }))
            .capture_action(cx.listener(|this, enter: &Enter, window, cx| {
                if !enter.secondary && !enter.shift && this.choose(window, cx) {
                    cx.stop_propagation();
                }
            }))
            .capture_action(cx.listener(|this, _: &Escape, _, cx| {
                if this.close_arguments(cx) {
                    cx.stop_propagation();
                }
            }))
            .child(header)
            .child(body)
            .into_any_element()
    }
}

/// The sign of text that is not saved.
pub(crate) fn dot(p: &Palette) -> Div {
    div()
        .flex_shrink_0()
        .size(px(7.))
        .rounded_full()
        .bg(p.accent)
}

fn banner(background: Hsla) -> Div {
    v_flex()
        .w_full()
        .flex_shrink_0()
        .px_2()
        .py_1p5()
        .mb_1()
        .gap_1p5()
        .rounded(px(6.))
        .bg(background)
        .text_xs()
}

fn open(path: &str, text: FileText, window: &mut Window, cx: &mut Context<FilePanel>) -> Open {
    let language = Language::of_file(path, &text.text);
    let colors = language.map(|language| Rc::new(RefCell::new(Reader::new(language))));
    let rules = match language {
        None => "text",
        Some(_) if path.ends_with(".py") => "python",
        Some(_) => CODE,
    };
    let reader = colors.clone();
    let editor = cx.new(|cx| {
        let mut state = EditorState::new(window, cx)
            .language(rules)
            .tab_size(indentation(&text.text))
            .soft_wrap(false)
            .folding(false)
            // The buttons of GPUI Kit for replacing have only English names.
            .replaceable(false);
        state.set_highlighter_factory(
            match reader {
                Some(reader) => factory(reader),
                None => Rc::new(|_| None),
            },
            cx,
        );
        state.set_value(text.text, window, cx);
        state
    });
    let changes = cx.subscribe(&editor, |this, editor, event: &InputEvent, cx| {
        if let InputEvent::Change = event
            && let Some(open) = this.open_file().filter(|open| open.editor == editor)
        {
            open.compare_text(cx);
            open.hints.changed(editor.read(cx).text());
            let settled = !open.dirty && open.conflict.is_some();
            this.text_changed(cx);
            // Back at the old text there is nothing to choose between.
            if settled {
                this.read(cx);
            }
            cx.notify();
        }
    });
    let edits = cx.subscribe_in(
        &editor,
        window,
        |this, editor, event: &InputEditsEvent, window, cx| {
            this.proposal_written(editor, event, window, cx);
            this.arguments_typed(event, cx);
        },
    );
    let cursor = cx.observe(&editor, |this, _, cx| this.arguments_left(cx));
    Open {
        saved: editor.read(cx).text().clone(),
        editor,
        colors,
        dirty: false,
        format: text.format,
        revision: Some(text.revision),
        saving: false,
        again: false,
        waiting: Vec::new(),
        error: None,
        conflict: None,
        hints: Default::default(),
        _events: [changes, edits, cursor],
    }
}

/// The editor with the text an earlier run kept, over what `view` says of the
/// file now. Undo goes back to the version on disk.
pub(crate) fn reopen(
    kept: UnsavedFile,
    view: &FileView,
    window: &mut Window,
    cx: &mut Context<FilePanel>,
) -> Open {
    let disk = match view {
        FileView::Text(disk) => disk.clone(),
        _ => FileText {
            text: String::new(),
            format: kept.format,
            revision: kept.revision.unwrap_or(FileRevision([0; 32])),
        },
    };
    let mut open = open(&kept.path, disk, window, cx);
    open.editor.update(cx, |s, cx| {
        let (range, with) = {
            let text = s.text().to_string();
            let (range, with) = changed(&text, &kept.text);
            (range, with.to_owned())
        };
        s.set_selected_range(range, cx);
        s.replace(with, window, cx);
    });
    open.format = kept.format;
    open.revision = kept.revision;
    open.dirty = true;
    if let Change::Conflict(disk) = open.compare(view, cx) {
        open.conflict = Some(Conflict::new(disk));
    }
    open
}

impl Shown {
    fn without_text(view: &FileView) -> Self {
        Self::Note(match view {
            FileView::TooLarge => t::file_too_large,
            FileView::ImageLimit => t::image_limit,
            FileView::InvalidImage | FileView::Image(_) => t::image_invalid,
            FileView::Missing => t::file_missing,
            FileView::Binary | FileView::Pdf { .. } | FileView::Text(_) => t::binary_file,
        })
    }
}

/// What a file read again means for the text in the editor.
enum Change {
    None,
    /// The editor follows the disk: nothing of the user's is lost.
    Adopt,
    Conflict(Disk),
    /// No text to show, and none to lose.
    Lost,
}

impl Open {
    #[cfg(feature = "visual-test")]
    pub(crate) fn in_conflict(&self) -> bool {
        self.conflict.is_some()
    }

    /// The editor still has this text, and the disk has no news about it.
    pub(crate) fn holds(&self, text: &str, cx: &App) -> bool {
        !self.saving && self.conflict.is_none() && *self.editor.read(cx).text() == text
    }

    /// What would be lost with the editor.
    pub(crate) fn unsaved_text(
        &self,
        cx: &App,
    ) -> Option<(String, FileFormat, Option<FileRevision>)> {
        self.dirty.then(|| {
            let text = self.editor.read(cx).text().to_string();
            (text, self.format, self.revision)
        })
    }

    fn compare_text(&mut self, cx: &App) {
        self.dirty = *self.editor.read(cx).text() != self.saved;
    }

    fn compare(&mut self, view: &FileView, cx: &App) -> Change {
        let disk = match view {
            FileView::Text(text) if Some(text.revision) == self.revision => {
                self.conflict = None;
                return Change::None;
            }
            FileView::Text(text)
                if !self.dirty || *self.editor.read(cx).text() == text.text.as_str() =>
            {
                return Change::Adopt;
            }
            _ if !self.dirty => return Change::Lost,
            FileView::Text(text) => Disk::Text(text.clone()),
            FileView::Missing => Disk::Gone,
            FileView::Binary
            | FileView::TooLarge
            | FileView::Image(_)
            | FileView::Pdf { .. }
            | FileView::InvalidImage
            | FileView::ImageLimit => Disk::Other,
        };
        match (&disk, self.conflict.as_ref().map(|c| &c.disk)) {
            // Already shown, maybe with its differences.
            (Disk::Text(new), Some(Disk::Text(old))) if new.revision == old.revision => {
                Change::None
            }
            (Disk::Gone, Some(Disk::Gone)) | (Disk::Other, Some(Disk::Other)) => Change::None,
            _ => Change::Conflict(disk),
        }
    }

    /// Changes the editor to the text on disk where the two differ, so the
    /// cursor, the scroll position and undo stay.
    fn adopt(&mut self, text: FileText, window: &mut Window, cx: &mut App) {
        self.editor.update(cx, |s, cx| {
            let mine = s.text().to_string();
            let (range, with) = changed(&mine, &text.text);
            if !range.is_empty() || !with.is_empty() {
                let (selected, scroll) = (s.selected_range(), s.scroll_offset());
                let at = |offset| moved(offset, &range, with.len());
                let selected = at(selected.start)..at(selected.end);
                s.set_selected_range(range.clone(), cx);
                s.replace(with.to_owned(), window, cx);
                s.set_selected_range(selected, cx);
                s.set_scroll_offset(scroll, cx);
            }
            self.saved = s.text().clone();
        });
        self.dirty = false;
        self.format = text.format;
        self.revision = Some(text.revision);
        self.conflict = None;
        self.error = None;
    }

    fn view(&self, fixed: bool, cx: &App) -> AnyElement {
        let editor = self.editor.clone();
        let hints = self.hints.attached();
        div()
            .flex_1()
            .min_h_0()
            .w_full()
            .children(self.hints.signature_popover(self.editor.read(cx), cx))
            .child(
                Editor::new(&self.editor)
                    .appearance(false)
                    .bordered(false)
                    .readonly(fixed)
                    .text_size(cx.theme().mono_font_size - px(1.))
                    .h_full()
                    .gutter_style(
                        GutterStyle::default()
                            .with_line_number_color(palette(cx).line_number)
                            .with_active_line_number_color(palette(cx).active_line_number),
                    )
                    .context_menu(move |menu, _, cx| {
                        let can = editor.read(cx).context_menu_capabilities();
                        let menu = if hints {
                            menu.menu(t::menu_definition(), Box::new(GoToDefinition))
                                .menu(t::menu_usages(), Box::new(FindUsages))
                                .menu(t::menu_hover(), Box::new(ShowHover))
                                .separator()
                                .menu_with_disabled(t::menu_rename(), fixed, Box::new(Rename))
                                .menu_with_disabled(
                                    t::menu_fix(),
                                    fixed,
                                    Box::new(ToggleCodeActions),
                                )
                                .separator()
                        } else {
                            menu
                        };
                        menu.menu_with_disabled(
                            t::menu_cut(),
                            fixed || !can.is_copyable(),
                            Box::new(Cut),
                        )
                        .menu_with_disabled(t::menu_copy(), !can.is_copyable(), Box::new(Copy))
                        .menu_with_disabled(t::menu_paste(), fixed, Box::new(Paste))
                        .separator()
                        .menu(t::menu_select_all(), Box::new(SelectAll))
                    }),
            )
            .into_any_element()
    }
}

impl Conflict {
    fn new(disk: Disk) -> Self {
        Self {
            disk,
            differences: None,
            scroll: UniformListScrollHandle::new(),
        }
    }

    fn banner(&self, p: &Palette, cx: &Context<FilePanel>) -> impl IntoElement {
        let text = match self.disk {
            Disk::Text(_) => t::file_changed_on_disk(),
            Disk::Gone => t::file_deleted_on_disk(),
            Disk::Other => t::file_replaced_on_disk(),
        };
        let button = |id, label| Button::new(id).xsmall().outline().label(label);
        banner(p.warning_surface)
            .text_color(p.warning_foreground)
            .child(text)
            .child(
                h_flex()
                    .gap_1()
                    .flex_wrap()
                    .when(matches!(self.disk, Disk::Text(_)), |s| {
                        s.child(
                            button(
                                "conflict-differences",
                                if self.differences.is_some() {
                                    t::hide_differences()
                                } else {
                                    t::show_differences()
                                },
                            )
                            .on_click(cx.listener(|this, _, _, cx| this.toggle_differences(cx))),
                        )
                    })
                    .child(
                        button(
                            "conflict-load",
                            if matches!(self.disk, Disk::Text(_)) {
                                t::load_from_disk()
                            } else {
                                t::discard_mine()
                            },
                        )
                        .on_click(cx.listener(|this, _, window, cx| this.load_disk(window, cx))),
                    )
                    // Something that is not text is never replaced.
                    .when(!matches!(self.disk, Disk::Other), |s| {
                        s.child(button("conflict-mine", t::save_mine()).on_click(
                            cx.listener(|this, _, window, cx| this.keep_mine(window, cx)),
                        ))
                    }),
            )
    }

    /// From the version on disk to the user's.
    fn differences(&self) -> Option<AnyElement> {
        let lines = self.differences.clone()?;
        Some(
            uniform_list("file-differences", lines.len(), move |range, _, cx| {
                let p = palette(cx);
                lines[range]
                    .iter()
                    .map(|(mark, text)| row(*mark, text.clone(), p, cx))
                    .collect()
            })
            .track_scroll(&self.scroll)
            .flex_1()
            .min_h_0()
            .into_any_element(),
        )
    }
}

#[cfg(test)]
mod tests {
    use super::{changed, indentation, moved};

    #[test]
    fn a_file_is_indented_as_it_already_is() {
        let of = |text| {
            let tab = indentation(text);
            (tab.tab_size, tab.hard_tabs)
        };
        assert_eq!(of(""), (4, false));
        assert_eq!(of("a {\n  b {\n    c\n  }\n}\n"), (2, false));
        assert_eq!(of("a {\n    b {\n        c\n    }\n}\n"), (4, false));
        assert_eq!(of("a {\n\tb {\n\t\tc\n\t}\n}\n"), (4, true));
    }

    #[test]
    fn only_what_differs_is_replaced() {
        for (old, new, range, with) in [
            ("abc", "abc", 3..3, ""),
            ("a\nb\nc", "a\nx\nc", 2..3, "x"),
            ("aa", "aaa", 2..2, "a"),
            ("aaa", "aa", 2..3, ""),
            // Letters that share bytes are replaced whole.
            ("ż", "ź", 0..2, "ź"),
            ("", "x", 0..0, "x"),
        ] {
            let found = changed(old, new);
            assert_eq!(found, (range, with), "{old:?} {new:?}");
            let mut text = old.to_owned();
            text.replace_range(found.0, found.1);
            assert_eq!(text, new);
        }
    }

    #[test]
    fn the_cursor_stays_at_its_text() {
        assert_eq!(moved(1, &(2..5), 1), 1);
        assert_eq!(moved(7, &(2..5), 1), 5);
        assert_eq!(moved(4, &(2..5), 1), 3);
    }
}
