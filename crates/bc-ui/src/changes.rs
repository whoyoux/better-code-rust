//! What changed in the project (GIT-07): the files Git names and the
//! difference of one of them, in place of the tree and the editor. The editor
//! stays open underneath with its text. While the list is on screen it is read
//! again and again, and only news redraws it.
use crate::{
    code::{Colors, paint},
    diff::{self, Mark},
    files::{FilePanel, color, letter, note, spread},
    theme::{Palette, palette},
};
use bc_engine::{ChangeSource, ChangedFile, Changes, Comparison, GitMark, Publishing};
use bc_i18n::ui as t;
use gpui_kit::assets::IconName as Glyph;
use gpui_kit::component::{
    ActiveTheme as _, Icon, Selectable as _, Sizable as _,
    button::{Button, ButtonVariants as _},
    h_flex, v_flex,
};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::*;
use std::{
    collections::BTreeSet,
    rc::Rc,
    sync::Arc,
    time::{Duration, Instant},
};

mod publish;
pub(crate) mod undo;
use publish::Draft;
use undo::{Cut, Undoing};

const ROW: f32 = 26.;
const LINE: f32 = 18.;
/// The shortest time between two reads. A repository in which one takes long
/// is read less often, so that Git works at most a tenth of the time.
const PAUSE: Duration = Duration::from_secs(2);
/// Characters shown of one line: a generated file can be a single line.
const LONGEST: usize = 2_000;

/// What is known about the project.
enum Listed {
    Loading,
    /// Not a repository, or no Git.
    Nowhere,
    Failed(String),
    Ready(Changes),
}

/// The file on the right.
struct Compared {
    file: ChangedFile,
    /// What it was made of, to tell news from the same thing read again.
    from: Comparison,
    body: Body,
}

enum Body {
    Note(String),
    Lines(Rc<Lines>),
}

struct Lines {
    rows: Vec<(Mark, SharedString, usize)>,
    /// The row that needs the most room, and the digits of the numbers.
    widest: usize,
    digits: usize,
    old: Colors,
    new: Colors,
}

pub(crate) struct ChangesView {
    pub(crate) shown: bool,
    source: ChangeSource,
    listed: Listed,
    chosen: Option<String>,
    /// In a narrow panel: the difference rather than the list.
    reading: bool,
    compared: Option<Compared>,
    problem: Option<String>,
    focus: FocusHandle,
    list: UniformListScrollHandle,
    lines: UniformListScrollHandle,
    watch: Option<Task<()>>,
    /// The watch is reading rather than waiting.
    busy: bool,
    /// The files for the commit. None until the user picks them.
    picked: BTreeSet<String>,
    draft: Option<Draft>,
    publishing: Publishing,
    undoing: Option<Undoing>,
    cut: Cut,
}

impl ChangesView {
    pub(crate) fn new(cx: &mut App) -> Self {
        Self {
            shown: false,
            source: ChangeSource::default(),
            listed: Listed::Loading,
            chosen: None,
            reading: false,
            compared: None,
            problem: None,
            focus: cx.focus_handle(),
            list: UniformListScrollHandle::new(),
            lines: UniformListScrollHandle::new(),
            watch: None,
            busy: false,
            picked: BTreeSet::new(),
            draft: None,
            publishing: Publishing::default(),
            undoing: None,
            cut: Cut::default(),
        }
    }

    fn files(&self) -> &[ChangedFile] {
        match &self.listed {
            Listed::Ready(changes) => &changes.files,
            _ => &[],
        }
    }

    fn chosen(&self) -> Option<&ChangedFile> {
        let chosen = self.chosen.as_deref()?;
        self.files().iter().find(|file| file.path == chosen)
    }
}

/// The rows of a difference. Called in the background.
fn rows(old: Option<&str>, new: &str) -> Vec<(Mark, SharedString, usize)> {
    let diff = diff::diff(old, new);
    let shorten = |text: String| match text.char_indices().nth(LONGEST) {
        Some((end, _)) => format!("{}…", &text[..end]),
        None => text,
    };
    let rows = diff.lines.into_iter();
    rows.map(|(mark, text, number)| (mark, shorten(text).into(), number))
        .collect()
}

/// The width of a line in columns, a tab as four.
fn columns(text: &str) -> usize {
    text.chars().map(|c| if c == '\t' { 4 } else { 1 }).sum()
}

/// Tabs as spaces, with the colors moved along.
fn untab(
    text: &SharedString,
    mut spans: Vec<crate::code::Span>,
) -> (SharedString, Vec<crate::code::Span>) {
    if !text.contains('\t') {
        return (text.clone(), spans);
    }
    let tabs: Vec<usize> = text.match_indices('\t').map(|(at, _)| at).collect();
    let moved = |at: usize| at + 3 * tabs.partition_point(|tab| *tab < at);
    for (range, _) in &mut spans {
        *range = moved(range.start)..moved(range.end);
    }
    (text.replace('\t', "    ").into(), spans)
}

impl FilePanel {
    pub(crate) fn toggle_changes(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.changes.shown = !self.changes.shown;
        if self.changes.shown {
            self.changes.focus.focus(window, cx);
            self.prepare_draft(window, cx);
            self.watch_changes(cx);
        } else {
            self.changes.watch = None;
            // The tree and the open file as they are now.
            self.refresh(cx);
        }
        cx.notify();
    }

    /// Reads the changes now, and then as long as they are on screen.
    pub(crate) fn watch_changes(&mut self, cx: &mut Context<Self>) {
        self.changes.watch = None;
        if !self.changes.shown || self.server.hidden {
            return;
        }
        let engine = self.engine.clone();
        let root = self.root.clone();
        let source = self.changes.source;
        // A file just chosen does not wait for the whole list.
        let mut known = self.changes.chosen().cloned().filter(|file| {
            let compared = self.changes.compared.as_ref();
            compared.is_none_or(|compared| compared.file != *file)
        });
        self.changes.busy = true;
        self.changes.watch = Some(cx.spawn(async move |view, cx| {
            loop {
                let start = Instant::now();
                let file = match known.take() {
                    Some(file) => Some(file),
                    None => {
                        let found = engine.changes(root.clone(), source).await;
                        let Ok(file) = view.update(cx, |this, cx| this.listed(found, cx)) else {
                            return;
                        };
                        let found = engine.outgoing(root.clone()).await.unwrap_or_default();
                        let _ = view.update(cx, |this, cx| this.outgoing(found, cx));
                        let found = engine.interrupted_undo(root.clone()).await;
                        let found = found.unwrap_or_default();
                        let turn = view.update(cx, |this, cx| {
                            this.cut(found, cx);
                            this.undo_turn()
                        });
                        if let Ok(Some(turn)) = turn {
                            let run = turn.run;
                            let found = engine.undo_plan(root.clone(), turn).await;
                            let _ = view.update(cx, |this, cx| this.planned(run, found, cx));
                        }
                        file
                    }
                };
                if let Some(file) = file {
                    let found = engine.compare(root.clone(), source, file.clone()).await;
                    if show(&view, file, found, cx).await.is_none() {
                        return;
                    }
                }
                let pause = PAUSE.max(start.elapsed() * 10);
                let busy =
                    |busy| move |this: &mut Self, _: &mut Context<Self>| this.changes.busy = busy;
                let _ = view.update(cx, busy(false));
                cx.background_executor().timer(pause).await;
                let _ = view.update(cx, busy(true));
            }
        }));
    }

    /// Something probably changed. A read that is going on is not started anew:
    /// an agent at work would never let a slow one end.
    pub(crate) fn refresh_changes(&mut self, cx: &mut Context<Self>) {
        if self.changes.watch.is_none() || !self.changes.busy {
            self.watch_changes(cx);
        }
    }

    /// Takes a new list and says which file to compare.
    fn listed(
        &mut self,
        found: Result<Option<Changes>>,
        cx: &mut Context<Self>,
    ) -> Option<ChangedFile> {
        let split = self.split();
        let state = &mut self.changes;
        match found {
            Ok(Some(changes)) => {
                if matches!(&state.listed, Listed::Ready(known) if *known == changes) {
                    return state.chosen().cloned();
                }
                if state.source == ChangeSource::Uncommitted {
                    let files = changes.files.iter();
                    let marks: Vec<_> = files.map(|f| (f.path.clone(), f.mark)).collect();
                    self.changed = spread(&marks);
                    self.marks = marks.into_iter().collect();
                    self.branch.clone_from(&changes.branch);
                    state.picked.retain(|path| self.marks.contains_key(path));
                }
                state.listed = Listed::Ready(changes);
            }
            Ok(None) => state.listed = Listed::Nowhere,
            // What is on screen is worth more than one failed read.
            Err(_) if matches!(state.listed, Listed::Ready(_)) => {}
            Err(error) => state.listed = Listed::Failed(format!("{error:#}")),
        }
        if state.chosen().is_none() {
            // It is not changed any more.
            state.chosen = None;
            state.compared = None;
            state.reading = false;
            if split && let Some(first) = state.files().first() {
                state.chosen = Some(first.path.clone());
                state.lines = UniformListScrollHandle::new();
            }
        }
        cx.notify();
        state.chosen().cloned()
    }

    fn choose_change(&mut self, path: String, cx: &mut Context<Self>) {
        if self.changes.chosen.as_ref() != Some(&path) {
            self.changes.chosen = Some(path);
            self.changes.problem = None;
            self.changes.compared = None;
            self.changes.lines = UniformListScrollHandle::new();
            self.watch_changes(cx);
        }
        cx.notify();
    }

    pub(crate) fn change_source(&mut self, source: ChangeSource, cx: &mut Context<Self>) {
        if self.changes.source == source {
            return;
        }
        self.changes.source = source;
        self.changes.listed = Listed::Loading;
        self.changes.compared = None;
        self.changes.problem = None;
        self.changes.reading = false;
        self.watch_changes(cx);
        cx.notify();
    }

    /// The whole file in the editor.
    pub(crate) fn open_change(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(file) = self.changes.chosen() else {
            return;
        };
        if file.mark == GitMark::Deleted {
            return;
        }
        let path = file.path.clone();
        self.toggle_changes(window, cx);
        self.open(path, window, cx);
    }

    fn changes_key(&mut self, e: &KeyDownEvent, window: &mut Window, cx: &mut Context<Self>) {
        if !self.changes.focus.is_focused(window) {
            return;
        }
        let listing = self.split() || !self.changes.reading;
        match e.keystroke.key.as_str() {
            key @ ("up" | "down") if listing && !self.changes.files().is_empty() => {
                let files = self.changes.files();
                let chosen = self.changes.chosen.as_deref();
                let at = files
                    .iter()
                    .position(|file| Some(file.path.as_str()) == chosen);
                let at = match at {
                    None => 0,
                    Some(at) if key == "up" => at.saturating_sub(1),
                    Some(at) => (at + 1).min(files.len() - 1),
                };
                let path = files[at].path.clone();
                self.changes.list.scroll_to_item(at, ScrollStrategy::Center);
                self.choose_change(path, cx);
            }
            "space" if listing && matches!(self.changes.source, ChangeSource::Turn(_)) => {
                if let Some(path) = self.changes.chosen.clone() {
                    self.pick_undo(&path, cx);
                }
            }
            "space" if listing && self.changes.source == ChangeSource::Uncommitted => {
                if let Some(file) = self.changes.chosen().cloned() {
                    self.pick(&file, cx);
                }
            }
            "enter" if listing && !self.split() && self.changes.chosen.is_some() => {
                self.changes.reading = true;
            }
            "enter" => self.open_change(window, cx),
            "escape" if !listing => self.changes.reading = false,
            "escape" => self.toggle_changes(window, cx),
            "f5" => self.watch_changes(cx),
            _ => return,
        }
        cx.notify();
        cx.stop_propagation();
    }

    /// The button in the bar of the panel.
    pub(crate) fn changes_button(&self, cx: &Context<Self>) -> Option<Button> {
        let count = self.marks.len();
        (self.repository || self.changes.shown).then(|| {
            Button::new("changes")
                .ghost()
                .xsmall()
                .icon(Icon::new(Glyph::FileDiff))
                .when(count > 0, |s| s.label(count.to_string()))
                .selected(self.changes.shown)
                .tooltip(t::changes())
                .on_click(cx.listener(|this, _, window, cx| this.toggle_changes(window, cx)))
        })
    }

    pub(crate) fn changes_body(&self, cx: &Context<Self>) -> AnyElement {
        let p = palette(cx);
        let split = self.split();
        let reading = !split && self.changes.reading;
        let list = v_flex()
            .min_h_0()
            .min_w_0()
            .p_1p5()
            .map(|s| match split {
                true => s
                    .w(px((self.width * 0.35).clamp(220., 340.)))
                    .flex_shrink_0()
                    .border_r_1()
                    .border_color(p.border),
                false => s.flex_1(),
            })
            .children(self.cut_box(cx))
            .children(self.pick_all_box(cx))
            .child(
                v_flex()
                    .flex_1()
                    .min_h_0()
                    .on_mouse_down(MouseButton::Left, cx.listener(Self::focus_changes))
                    .child(self.change_list(cx)),
            )
            .map(|s| match self.changes.source {
                ChangeSource::Turn(_) => s.children(self.undo_box(cx)),
                _ => s.children(self.publish_box(cx)),
            });
        let side = v_flex()
            .flex_1()
            .min_h_0()
            .min_w_0()
            .p_1p5()
            .on_mouse_down(MouseButton::Left, cx.listener(Self::focus_changes))
            .when(self.changes.compared.is_some(), |s| s.bg(p.editor))
            .children(self.changes.chosen().map(|file| self.difference(file, cx)));
        v_flex()
            .id("changes-panel")
            .track_focus(&self.changes.focus)
            .tab_stop(true)
            .capture_key_down(cx.listener(Self::changes_key))
            .flex_1()
            .min_h_0()
            .w_full()
            .when(!reading, |s| s.child(self.sources(cx)))
            .child(
                h_flex()
                    .flex_1()
                    .min_h_0()
                    .w_full()
                    .items_stretch()
                    .when(!reading, |s| s.child(list))
                    .when(split || reading, |s| s.child(side)),
            )
            .into_any_element()
    }

    /// The arrows work after a click, too.
    fn focus_changes(&mut self, _: &MouseDownEvent, window: &mut Window, cx: &mut Context<Self>) {
        self.changes.focus.focus(window, cx);
    }

    /// What is compared, and how much changed.
    fn sources(&self, cx: &Context<Self>) -> impl IntoElement {
        let p = palette(cx);
        let button = |id, label, source| {
            Button::new(id)
                .ghost()
                .xsmall()
                .label(label)
                .selected(self.changes.source == source)
                .on_click(cx.listener(move |this, _, _, cx| this.change_source(source, cx)))
        };
        let base = match &self.changes.listed {
            Listed::Ready(changes) => changes.base.as_deref(),
            _ => None,
        };
        let files = self.changes.files().len();
        let (mut added, mut removed) = (0u64, 0u64);
        for (more, less) in self.changes.files().iter().filter_map(|file| file.lines) {
            added += u64::from(more);
            removed += u64::from(less);
        }
        h_flex()
            .flex_shrink_0()
            .px_1p5()
            .pt_1p5()
            .gap_1()
            .flex_wrap()
            .child(button(
                "changes-uncommitted",
                t::changes_uncommitted(),
                ChangeSource::Uncommitted,
            ))
            .child(button(
                "changes-branch",
                t::changes_branch(),
                ChangeSource::Branch,
            ))
            .children(
                self.undo_source()
                    .map(|source| button("changes-turn", t::changes_turn(), source)),
            )
            .child(
                h_flex()
                    .px_1p5()
                    .gap_2()
                    .min_w_0()
                    .text_xs()
                    .text_color(p.text_muted)
                    .when_some(base, |s, base| {
                        s.child(div().min_w_0().truncate().child(t::changes_since(base)))
                    })
                    .when(files > 0, |s| {
                        s.child(div().flex_shrink_0().child(t::changes_files(files as u64)))
                    })
                    .when(added + removed > 0, |s| s.child(counts(added, removed, p))),
            )
    }

    fn change_list(&self, cx: &Context<Self>) -> AnyElement {
        let p = palette(cx);
        let files = match &self.changes.listed {
            Listed::Loading => return note(t::loading(), p).into_any_element(),
            Listed::Nowhere => return note(t::changes_nowhere(), p).into_any_element(),
            Listed::Failed(error) => return note(error.clone(), p).into_any_element(),
            Listed::Ready(changes) if changes.files.is_empty() => {
                let text = match (self.changes.source, &changes.base) {
                    (ChangeSource::Uncommitted, _) => t::changes_none().to_owned(),
                    (ChangeSource::Turn(_), _) => t::changes_turn_none().to_owned(),
                    (ChangeSource::Branch, None) => t::changes_no_base().to_owned(),
                    (ChangeSource::Branch, Some(base)) => t::changes_branch_none(base),
                };
                return note(text, p).into_any_element();
            }
            Listed::Ready(changes) => changes.files.len(),
        };
        let view = cx.entity().downgrade();
        uniform_list("changed-files", files, move |range, _, cx| {
            let Some(view) = view.upgrade() else {
                return Vec::new();
            };
            let panel = view.read(cx);
            let p = palette(cx);
            range
                .filter_map(|ix| Some((ix, panel.changes.files().get(ix)?)))
                .map(|(ix, file)| panel.change_row(ix, file, view.downgrade(), p))
                .collect()
        })
        .track_scroll(&self.changes.list)
        .flex_1()
        .min_h_0()
        .into_any_element()
    }

    fn change_row(
        &self,
        ix: usize,
        file: &ChangedFile,
        view: WeakEntity<Self>,
        p: &Palette,
    ) -> AnyElement {
        let (folder, name) = file.path.rsplit_once('/').unwrap_or(("", &file.path));
        let path = file.path.clone();
        let tip: SharedString = title(file).into();
        let checkbox = (self.changes.source == ChangeSource::Uncommitted)
            .then(|| self.checkbox(ix, file, view.clone()));
        let undo = matches!(self.changes.source, ChangeSource::Turn(_))
            .then(|| self.undo_checkbox(ix, file, view.clone()))
            .flatten();
        let noted = self.undo_noted(&file.path);
        let row = h_flex()
            .id(("changed-file", ix))
            .h(px(ROW))
            .flex_1()
            .min_w_0()
            .px_2()
            .gap_1p5()
            .rounded(px(6.))
            .cursor_pointer()
            .text_sm()
            .when(self.changes.chosen.as_ref() == Some(&file.path), |s| {
                s.bg(p.row_selected)
            })
            .hover(|s| s.bg(p.row_hover))
            .tooltip(move |window, cx| {
                gpui_kit::component::tooltip::Tooltip::new(tip.clone()).build(window, cx)
            })
            .on_click(move |_, _, cx| {
                let path = path.clone();
                let _ = view.update(cx, |this, cx| {
                    this.changes.reading = true;
                    this.choose_change(path, cx);
                });
            })
            .child(
                div()
                    .w(px(12.))
                    .flex_shrink_0()
                    .text_xs()
                    .font_weight(FontWeight::MEDIUM)
                    .text_color(color(file.mark, p))
                    .child(letter(file.mark)),
            )
            .child(
                div()
                    .min_w_0()
                    .truncate()
                    .text_color(p.text)
                    .child(name.to_owned()),
            )
            .child(
                // Gives way to the name.
                div()
                    .flex_1()
                    .flex_basis(px(0.))
                    .min_w_0()
                    .truncate()
                    .text_xs()
                    .text_color(p.text_muted)
                    .child(folder.to_owned()),
            )
            .when(noted, |s| {
                s.child(
                    Icon::new(Glyph::Info)
                        .xsmall()
                        .flex_shrink_0()
                        .text_color(p.warning_foreground),
                )
            })
            .when_some(file.lines, |s, (added, removed)| {
                s.child(counts(added.into(), removed.into(), p).text_xs())
            });
        h_flex()
            .h(px(ROW))
            .w_full()
            .children(checkbox)
            .children(undo)
            .child(row)
            .into_any_element()
    }

    fn difference(&self, file: &ChangedFile, cx: &Context<Self>) -> AnyElement {
        let p = palette(cx);
        let compared = self
            .changes
            .compared
            .as_ref()
            .filter(|compared| compared.file.path == file.path);
        let header = h_flex()
            .w_full()
            .flex_shrink_0()
            .h(px(28.))
            .gap_1p5()
            .px_1()
            .when(!self.split(), |s| {
                s.child(
                    Button::new("change-back")
                        .ghost()
                        .xsmall()
                        .icon(Icon::new(Glyph::ArrowLeft))
                        .tooltip(t::changes_back())
                        .on_click(cx.listener(|this, _, _, cx| {
                            this.changes.reading = false;
                            cx.notify();
                        })),
                )
            })
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .truncate()
                    .text_xs()
                    .font_family(cx.theme().mono_font_family.clone())
                    .text_color(color(file.mark, p))
                    .child(title(file)),
            )
            .when(file.mark != GitMark::Deleted, |s| {
                s.child(
                    Button::new("change-open")
                        .ghost()
                        .xsmall()
                        .label(t::changes_open_file())
                        .on_click(cx.listener(|this, _, window, cx| this.open_change(window, cx))),
                )
            });
        let mut notes = Vec::new();
        if file.mark == GitMark::Conflicted {
            notes.push(t::changes_conflict());
        }
        notes.extend(self.undo_notes(&file.path));
        let edited = |d: &crate::editor::Document| d.unsaved() && d.path == file.path;
        if self.changes.source == ChangeSource::Uncommitted
            && self.document.as_ref().is_some_and(edited)
        {
            notes.push(t::changes_unsaved());
        }
        let body = match (compared, &self.changes.problem) {
            (_, Some(problem)) => note(problem.clone(), p).into_any_element(),
            (None, None) => note(t::loading(), p).into_any_element(),
            (Some(compared), None) => match &compared.body {
                Body::Note(text) => note(text.clone(), p).into_any_element(),
                Body::Lines(lines) => lines.clone().draw(&self.changes.lines),
            },
        };
        v_flex()
            .size_full()
            .min_h_0()
            .child(header)
            .children(notes.into_iter().map(|text| {
                div()
                    .w_full()
                    .flex_shrink_0()
                    .px_2()
                    .py_1p5()
                    .mb_1()
                    .rounded(px(6.))
                    .bg(p.warning_surface)
                    .text_xs()
                    .text_color(p.warning_foreground)
                    .child(text)
            }))
            .child(body)
            .into_any_element()
    }

    /// Nothing is being read (visual test).
    #[cfg(feature = "visual-test")]
    pub(crate) fn changes_settled(&self) -> bool {
        let state = &self.changes;
        !matches!(state.listed, Listed::Loading)
            && (state.chosen.is_none() || state.compared.is_some() || state.problem.is_some())
    }

    /// A click on the row of `path` (visual test).
    #[cfg(feature = "visual-test")]
    pub(crate) fn pick_change(&mut self, path: &str, cx: &mut Context<Self>) {
        self.changes.reading = true;
        self.choose_change(path.to_owned(), cx);
    }

    /// The marks and paths of the list and the rows of the open difference
    /// (visual test).
    #[cfg(feature = "visual-test")]
    pub(crate) fn changes_text(&self) -> (Vec<String>, Vec<String>) {
        let files = self.changes.files().iter();
        let files = files.map(|f| format!("{} {}", letter(f.mark), title(f)));
        let lines = match self.changes.compared.as_ref().map(|c| &c.body) {
            Some(Body::Note(text)) => vec![text.clone()],
            Some(Body::Lines(lines)) => {
                let rows = lines.rows.iter();
                rows.map(|(mark, text, _)| format!("{mark:?} {text}"))
                    .collect()
            }
            None => Vec::new(),
        };
        (files.collect(), lines)
    }
}

/// Makes the difference in the background and shows it, when it is news.
/// `None` once the panel is gone.
async fn show(
    view: &WeakEntity<FilePanel>,
    file: ChangedFile,
    found: Result<Comparison>,
    cx: &mut AsyncApp,
) -> Option<()> {
    let found = match found {
        Ok(found) => found,
        Err(error) => {
            return view
                .update(cx, |this, cx| {
                    this.changes.problem = Some(format!("{error:#}"));
                    cx.notify();
                })
                .ok();
        }
    };
    let known = view
        .update(cx, |this, cx| {
            let failed = this.changes.problem.take().is_some();
            let compared = this.changes.compared.as_mut();
            let known = compared
                .filter(|compared| compared.file.path == file.path && compared.from == found);
            if failed {
                cx.notify();
            }
            known.map(|compared| compared.file = file.clone()).is_some()
        })
        .ok()?;
    if known {
        return Some(());
    }
    let made = match &found {
        Comparison::Binary => Err(t::changes_binary().to_owned()),
        Comparison::TooLarge => Err(t::changes_too_large().to_owned()),
        Comparison::Other => Err(t::changes_other().to_owned()),
        Comparison::Text { old, new } if old == new => Err(if file.from.is_some() {
            t::changes_renamed_only()
        } else {
            t::changes_same_text()
        }
        .to_owned()),
        Comparison::Text { old, new } => {
            let old: Option<Arc<str>> = old.as_deref().map(Into::into);
            let new: Arc<str> = new.as_deref().unwrap_or_default().into();
            let texts = (old.clone(), new.clone());
            let work = async move {
                let rows = rows(texts.0.as_deref(), &texts.1);
                let widest = rows.iter().enumerate();
                let widest = widest.max_by_key(|(_, (_, text, _))| columns(text));
                let last = rows.iter().map(|(_, _, number)| number + 1).max();
                let widest = widest.map_or(0, |(ix, _)| ix);
                (rows, widest, last.unwrap_or(1).to_string().len())
            };
            Ok((cx.background_executor().spawn(work).await, old, new))
        }
    };
    view.update(cx, |this, cx| {
        let body = match made {
            Err(text) => Body::Note(text),
            // Both sides are there, and neither has a line.
            Ok(((rows, ..), ..)) if rows.is_empty() => Body::Note(t::changes_empty_file().into()),
            Ok(((rows, widest, digits), old, new)) => Body::Lines(Rc::new(Lines {
                rows,
                widest,
                digits,
                old: Colors::read(
                    file.from.clone().unwrap_or_else(|| file.path.clone()),
                    old.unwrap_or_default(),
                    cx,
                ),
                new: Colors::read(file.path.clone(), new, cx),
            })),
        };
        this.changes.compared = Some(Compared {
            file,
            from: found,
            body,
        });
        cx.notify();
    })
    .ok()
}

fn title(file: &ChangedFile) -> String {
    match &file.from {
        Some(from) => format!("{from} → {}", file.path),
        None => file.path.clone(),
    }
}

fn counts(added: u64, removed: u64, p: &Palette) -> Div {
    h_flex()
        .flex_shrink_0()
        .gap_1()
        .when(added > 0, |s| {
            s.child(
                div()
                    .text_color(p.success_foreground)
                    .child(format!("+{added}")),
            )
        })
        .when(removed > 0, |s| {
            s.child(
                div()
                    .text_color(p.error_foreground)
                    .child(format!("−{removed}")),
            )
        })
}

impl Lines {
    fn draw(self: Rc<Self>, scroll: &UniformListScrollHandle) -> AnyElement {
        let (count, widest) = (self.rows.len(), self.widest);
        uniform_list("difference", count, move |range, _, cx| {
            let p = palette(cx);
            range
                .filter_map(|ix| self.rows.get(ix))
                .map(|row| self.row(row, p, cx))
                .collect()
        })
        .with_width_from_item(Some(widest))
        .with_horizontal_sizing_behavior(ListHorizontalSizingBehavior::Unconstrained)
        .track_scroll(scroll)
        .flex_1()
        .min_h_0()
        .into_any_element()
    }

    fn row(
        &self,
        (mark, text, number): &(Mark, SharedString, usize),
        p: &Palette,
        cx: &App,
    ) -> AnyElement {
        let (sign, background) = match mark {
            Mark::Added => ("+", Some(p.diff_added)),
            Mark::Removed => ("−", Some(p.diff_removed)),
            Mark::Same | Mark::Gap => ("", None),
        };
        let spans = match mark {
            Mark::Gap => None,
            Mark::Removed => self.old.line(*number),
            Mark::Added | Mark::Same => self.new.line(*number),
        };
        let (text, spans) = untab(text, spans.unwrap_or_default());
        let digits = self.digits;
        let number = match mark {
            Mark::Gap => " ".repeat(digits),
            _ => format!("{:>digits$}", number + 1),
        };
        h_flex()
            .h(px(LINE))
            .min_w_full()
            .px_2()
            .gap_2()
            .text_xs()
            .whitespace_nowrap()
            .font_family(cx.theme().mono_font_family.clone())
            .text_color(if *mark == Mark::Gap {
                p.secondary_label
            } else {
                p.text
            })
            .when_some(background, |s, background| s.bg(background))
            .child(
                div()
                    .flex_shrink_0()
                    .text_color(p.secondary_label)
                    .child(number),
            )
            .child(div().flex_shrink_0().w(px(8.)).child(sign))
            .child(div().flex_shrink_0().child(paint(text, spans, p)))
            .into_any_element()
    }
}

#[cfg(test)]
mod tests {
    use super::{LONGEST, rows, untab};
    use crate::code::Kind;

    #[test]
    fn tabs_move_the_colors() {
        let spans = vec![(1..3, Kind::Function), (4..5, Kind::Type)];
        let (text, spans) = untab(&"\tab\tc".into(), spans);
        assert_eq!(text.as_ref(), "    ab    c");
        let found: Vec<_> = spans.iter().map(|(r, _)| &text[r.clone()]).collect();
        assert_eq!(found, ["ab", "c"]);
    }

    #[test]
    fn a_generated_line_is_cut() {
        let rows = rows(None, &"ż".repeat(LONGEST + 5));
        assert_eq!(rows[0].1.chars().count(), LONGEST + 1);
    }
}
