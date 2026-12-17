//! The file panel (PNL-05): the folder the agent works in, as a tree that
//! loads one folder at a time, with Git marks and an editor (`editor.rs`). Its
//! edge is dragged with the mouse; a wide panel shows the tree and the file
//! side by side, a narrow one either of them.
use crate::{
    Workspace,
    changes::ChangesView,
    editor::{Document, Shown, dot},
    theme::{Palette, palette},
};
use bc_engine::{EngineHandle, FileEntry, GitMark, GitView};
use bc_i18n::ui as t;
use gpui_kit::component::{
    Icon, Sizable as _,
    button::{Button, ButtonVariants as _},
    h_flex,
    resizable::resize_handle,
    v_flex,
};
use gpui_kit::*;
use gpui_kit::{
    assets::IconName as Glyph,
    base::{InteractiveElementExt as _, ResizeHandleState},
    prelude::FluentBuilder as _,
};
use std::{
    collections::{HashMap, HashSet},
    path::{Path, PathBuf},
    rc::Rc,
};

/// The width before the user changes it.
pub(crate) const WIDTH: f32 = 320.;
const MIN_WIDTH: f32 = 200.;
/// From this width the tree and the file are side by side.
const SPLIT: f32 = 560.;
const TREE: f32 = 220.;
/// What the conversation keeps, whatever the width of the panel. With the
/// sidebar and the narrowest panel it fits the smallest window.
pub(crate) const CHAT_MIN: f32 = 300.;
/// The invisible band that takes the edge: 4 px of it over the conversation,
/// where its scrollbar is, and the rest over the panel.
const GRAB: f32 = 14.;
const ROW: f32 = 26.;

pub(crate) mod menu;
pub(crate) mod pdf;
pub(crate) mod preview;
use gpui_kit::component::{input::Input, menu::ContextMenuExt as _};
use menu::{Command, Edit};
enum Folder {
    Loading,
    Ready(Vec<FileEntry>),
    Failed(String),
}

/// One visible row of the tree.
#[derive(Clone)]
struct Row {
    /// Relative to the root, separated by `/`.
    path: String,
    name: SharedString,
    directory: bool,
    depth: usize,
}

/// The panel has something the user must see, even if it is hidden.
pub(crate) struct Attention;

impl EventEmitter<Attention> for FilePanel {}

pub(crate) struct FilePanel {
    pub(crate) engine: EngineHandle,
    pub(crate) window: AnyWindowHandle,
    pub(crate) root: PathBuf,
    /// Set by the window each time it draws the panel.
    pub(crate) width: f32,
    /// A chat's own folder rather than a project.
    scratch: bool,
    selected: String,
    pub(crate) browsing: bool,
    keyboard_menu: bool,
    tree_focus: FocusHandle,
    edit: Option<Edit>,
    pub(crate) changing: bool,
    problem: Option<String>,
    generation: usize,
    folders: HashMap<String, Folder>,
    open: HashSet<String>,
    rows: Vec<Row>,
    pub(crate) marks: HashMap<String, GitMark>,
    /// Folders that contain a change, with the strongest mark inside.
    pub(crate) changed: HashMap<String, GitMark>,
    pub(crate) branch: Option<String>,
    /// The folder is in a Git repository.
    pub(crate) repository: bool,
    pub(crate) changes: ChangesView,
    pub(crate) branches: crate::branches::Picker,
    pub(crate) document: Option<Document>,
    /// The number of the last read of the open file. Earlier ones are late.
    pub(crate) reads: usize,
    reading: bool,
    /// The file just opened gets the keyboard.
    pub(crate) focus: bool,
    scroll: UniformListScrollHandle,
    watch: Option<Task<()>>,
    pub(crate) kept: crate::drafts::KeptText,
    pub(crate) server: crate::hints::Server,
    _tasks: Vec<Task<()>>,
}

/// The width shown when the sidebar, the conversation and the panel share
/// `window` pixels.
pub(crate) fn fit(wanted: f32, window: f32) -> f32 {
    let most = window - crate::view::SIDEBAR - CHAT_MIN;
    wanted.clamp(MIN_WIDTH, most.max(MIN_WIDTH))
}

/// What is dragged: the edge of the panel.
#[derive(Clone)]
pub(crate) struct Edge;

impl Render for Edge {
    fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        Empty
    }
}

/// The mouse on the edge of the panel.
#[derive(Default)]
pub(crate) struct EdgeDrag {
    /// Where the button went down, and how wide the panel was.
    pub(crate) taken: (f32, f32),
    pub(crate) dragged: bool,
}

/// The panel on the right with the edge that changes its width.
pub(crate) fn resizable(
    panel: AnyElement,
    width: f32,
    cx: &Context<Workspace>,
) -> AnyElement {
    let accent = palette(cx).accent;
    let view = cx.weak_entity();
    let mut edge = resize_handle::<Edge, Edge>("files-edge", Axis::Horizontal)
        .with_appearance(Rc::new(move |handle, _, _| {
            let held = handle.state() != ResizeHandleState::Idle;
            let line = div().h_full().w(px(2.)).flex_shrink_0();
            Some(line.when(held, |s| s.bg(accent)).into_any_element())
        }))
        .on_mouse_down(
            MouseButton::Left,
            cx.listener(move |this, event: &MouseDownEvent, _, _| {
                this.files_edge.taken = (event.position.x.into(), width);
            }),
        )
        .on_drag(Edge, move |edge, _, _, cx| {
            let _ = view.update(cx, |this, _| this.files_edge.dragged = true);
            cx.new(|_| edge.clone())
        })
        .on_double_click(cx.listener(|this, _, _, cx| {
            this.files_width = WIDTH;
            this.keep_files_width(cx);
            cx.notify();
        }));
    // The band of GPUI Kit is 9 px wide, half of it over the scrollbar.
    edge.interactivity().base_style.min_size.width = Some(px(GRAB).into());
    div()
        .relative()
        .w(px(width))
        .h_full()
        .flex_shrink_0()
        .child(panel)
        .child(edge)
        .into_any_element()
}

fn parent(path: &str) -> &str {
    path.rsplit_once('/').map_or("", |(dir, _)| dir)
}

fn join(dir: &str, name: &str) -> String {
    if dir.is_empty() {
        name.to_owned()
    } else {
        format!("{dir}/{name}")
    }
}

pub(crate) fn relative(path: &str) -> PathBuf {
    path.split('/').filter(|p| !p.is_empty()).collect()
}

/// Every folder above a changed path gets its mark, conflicts first.
pub(crate) fn spread(changes: &[(String, GitMark)]) -> HashMap<String, GitMark> {
    let mut folders: HashMap<String, GitMark> = HashMap::new();
    for (path, mark) in changes {
        let mut dir = parent(path);
        while !dir.is_empty() {
            let known = folders.entry(dir.to_owned()).or_insert(*mark);
            if *mark == GitMark::Conflicted {
                *known = GitMark::Conflicted;
            }
            dir = parent(dir);
        }
    }
    folders
}

pub(crate) fn letter(mark: GitMark) -> &'static str {
    match mark {
        GitMark::Modified => "M",
        GitMark::Added => "A",
        GitMark::Deleted => "D",
        GitMark::Renamed => "R",
        GitMark::Untracked => "U",
        GitMark::Conflicted => "!",
    }
}

pub(crate) fn color(mark: GitMark, p: &Palette) -> Hsla {
    match mark {
        GitMark::Added | GitMark::Untracked => p.success_foreground,
        GitMark::Deleted | GitMark::Conflicted => p.error_foreground,
        GitMark::Modified | GitMark::Renamed => p.warning_foreground,
    }
}

impl FilePanel {
    pub(crate) fn new(
        engine: EngineHandle,
        root: PathBuf,
        window: AnyWindowHandle,
        cx: &mut Context<Self>,
    ) -> Self {
        let scratch = root.parent().and_then(Path::file_name) == Some("scratch".as_ref());
        let mut panel = Self {
            engine,
            window,
            root,
            width: WIDTH,
            scratch,
            selected: String::new(),
            browsing: false,
            keyboard_menu: false,
            tree_focus: cx.focus_handle(),
            edit: None,
            changing: false,
            problem: None,
            generation: 0,
            folders: HashMap::new(),
            open: HashSet::new(),
            rows: Vec::new(),
            marks: HashMap::new(),
            changed: HashMap::new(),
            branch: None,
            repository: false,
            changes: ChangesView::new(cx),
            branches: Default::default(),
            document: None,
            reads: 0,
            reading: false,
            focus: false,
            scroll: UniformListScrollHandle::new(),
            watch: None,
            kept: Default::default(),
            server: Default::default(),
            _tasks: Vec::new(),
        };
        cx.observe_global::<crate::hints::Languages>(Self::sync_hints)
            .detach();
        cx.observe_global::<Palette>(Self::mark_problems).detach();
        cx.on_release(|this, cx| this.keep_text(cx)).detach();
        panel.refresh(cx);
        panel
    }

    /// Whether programs, Git and code hints may run here.
    pub(crate) fn trusted(&self) -> bool {
        self.engine.trusted(&self.root)
    }

    /// Reads again every folder shown, the open file and the Git status.
    pub(crate) fn refresh(&mut self, cx: &mut Context<Self>) {
        self.generation += 1;
        let generation = self.generation;
        let mut shown: Vec<String> = vec![String::new()];
        shown.extend(self.open.iter().cloned());
        for dir in shown {
            self.load(dir, cx);
        }
        self.read(cx);
        self.refresh_changes(cx);
        let request = self.engine.git_changes(self.root.clone());
        self.spawn(cx, async move |this, cx| {
            let view = request.await.ok().flatten();
            let _ = this.update(cx, |this, cx| {
                if this.generation != generation {
                    return;
                }
                this.repository = view.is_some();
                let view = view.unwrap_or_else(GitView::default);
                this.changed = spread(&view.changes);
                this.marks = view.changes.into_iter().collect();
                this.branch = view.branch;
                cx.notify();
            });
        });
    }

    pub(crate) fn spawn(
        &mut self,
        cx: &mut Context<Self>,
        work: impl AsyncFnOnce(WeakEntity<Self>, &mut AsyncApp) + 'static,
    ) {
        self._tasks.retain(|task| !task.is_ready());
        self._tasks.push(cx.spawn(work));
    }

    fn load(&mut self, dir: String, cx: &mut Context<Self>) {
        // A folder read again keeps its rows until the new list arrives.
        self.folders.entry(dir.clone()).or_insert(Folder::Loading);
        let generation = self.generation;
        let request = self.engine.list_files(self.root.clone(), relative(&dir));
        self.spawn(cx, async move |this, cx| {
            let result = request.await;
            let _ = this.update(cx, |this, cx| {
                if this.generation != generation {
                    return;
                }
                let folder = match result {
                    Ok(entries) => Folder::Ready(entries),
                    Err(error) => Folder::Failed(format!("{error:#}")),
                };
                this.folders.insert(dir, folder);
                this.rebuild();
                cx.notify();
            });
        });
        self.rebuild();
    }

    fn rebuild(&mut self) {
        fn add(panel: &FilePanel, dir: &str, depth: usize, rows: &mut Vec<Row>) {
            if let Some(e) = &panel.edit
                && e.command != Command::Rename
                && e.path == dir
            {
                rows.push(Row {
                    path: join(dir, ""),
                    name: "".into(),
                    depth,
                    directory: e.command == Command::Folder,
                });
            }
            let Some(Folder::Ready(entries)) = panel.folders.get(dir) else {
                return;
            };
            for entry in entries {
                let path = join(dir, &entry.name);
                let open = entry.directory && panel.open.contains(&path);
                rows.push(Row {
                    name: entry.name.clone().into(),
                    directory: entry.directory,
                    depth,
                    path: path.clone(),
                });
                if open {
                    add(panel, &path, depth + 1, rows);
                }
            }
        }
        let mut rows = Vec::new();
        add(self, "", 0, &mut rows);
        if let (Some(edit), Some(message)) = (&self.edit, &self.problem)
            && let Some(i) = rows.iter().position(|r| r.path == edit.row())
        {
            rows.insert(
                i + 1,
                Row {
                    path: "/".into(),
                    depth: rows[i].depth,
                    directory: false,
                    name: message.clone().into(),
                },
            );
        }
        self.rows = rows;
    }

    fn toggle(&mut self, path: String, cx: &mut Context<Self>) {
        if !self.open.remove(&path) {
            self.open.insert(path.clone());
            if !matches!(self.folders.get(&path), Some(Folder::Ready(_))) {
                self.load(path, cx);
            }
        }
        self.rebuild();
        cx.notify();
    }

    /// Opens a file from the tree. An unsaved one is asked about first.
    pub(crate) fn open(&mut self, path: String, window: &mut Window, cx: &mut Context<Self>) {
        if self.document.as_ref().is_some_and(|d| d.path == path) {
            self.browsing = false;
            cx.notify();
            return self.read(cx);
        }
        self.leave(window, cx, |this, _, cx| this.show(path, cx));
    }

    fn show(&mut self, path: String, cx: &mut Context<Self>) {
        self.forget_way();
        self.show_file(path, None, cx);
    }

    /// `outside`: the folder of a file that is not the project's, to read only.
    pub(crate) fn show_file(
        &mut self,
        path: String,
        outside: Option<PathBuf>,
        cx: &mut Context<Self>,
    ) {
        self.browsing = false;
        self.drop_step();
        self.document = Some(Document {
            path,
            outside,
            shown: Shown::Loading,
            preview: None,
            source: false,
        });
        self.focus = true;
        self.read(cx);
        cx.notify();
    }

    pub(crate) fn close(&mut self, cx: &mut Context<Self>) {
        self.watch = None;
        self.reads += 1;
        self.reading = false;
        self.document = None;
        self.keep_text(cx);
        self.drop_step();
        cx.notify();
    }

    /// Reads the open file again. Its editor decides what to do with it.
    pub(crate) fn read(&mut self, cx: &mut Context<Self>) {
        let Some(document) = &self.document else {
            return;
        };
        let path = document.path.clone();
        let (root, name) = document.place(&self.root);
        self.reads += 1;
        self.reading = true;
        let read = self.reads;
        self.watch = None;
        let request = self.engine.read_file(root, name);
        let window = self.window;
        self.spawn(cx, async move |this, cx| {
            let result = request.await;
            let _ = window.update(cx, |_, window, cx| {
                this.update(cx, |this, cx| {
                    if this.reads != read {
                        return;
                    }
                    this.reading = false;
                    let recoverable = this.recoverable(cx);
                    let Some(document) = this.document.as_mut().filter(|d| d.path == path) else {
                        return;
                    };
                    match result {
                        Ok(view) => {
                            if let bc_engine::FileView::Image(image) = &view {
                                this.watch_image(path, image.bytes, image.modified, cx);
                            } else if let bc_engine::FileView::Pdf { bytes, modified } = &view {
                                this.watch_image(path, *bytes, *modified, cx);
                            }
                            this.arrived(view, window, cx);
                        }
                        // The text in the editor is worth more than the news.
                        Err(_) if document.open().is_some() => {}
                        // Nor is the text of an earlier run lost with the folder.
                        Err(_) if recoverable => {
                            this.arrived(bc_engine::FileView::Missing, window, cx);
                        }
                        Err(error) => {
                            document.preview = None;
                            document.shown = Shown::Failed(format!("{error:#}"));
                        }
                    }
                    cx.notify();
                })
            });
        });
    }

    fn watch_image(
        &mut self,
        path: String,
        bytes: u64,
        modified: Option<std::time::SystemTime>,
        cx: &mut Context<Self>,
    ) {
        let engine = self.engine.clone();
        let root = self.root.clone();
        let read = self.reads;
        self.watch = Some(cx.spawn(async move |view, cx| {
            loop {
                cx.background_executor()
                    .timer(std::time::Duration::from_secs(1))
                    .await;
                if engine
                    .image_changed(root.clone(), relative(&path), bytes, modified)
                    .await
                    .unwrap_or(true)
                {
                    let _ = view.update(cx, |this, cx| {
                        if this.reads == read {
                            this.read(cx)
                        }
                    });
                    break;
                }
            }
        }));
    }

    /// Nothing is being read (visual test).
    #[cfg(feature = "visual-test")]
    pub(crate) fn settled(&self, cx: &App) -> bool {
        !self.changing
            && (!self.changes.shown || self.changes_settled())
            && self.folders.contains_key("")
            && !self.folders.values().any(|f| matches!(f, Folder::Loading))
            && !self.reading
            && !self.document.as_ref().is_some_and(|document| {
                match &document.preview {
                    Some(crate::editor::Preview::Pdf(pdf)) => return !pdf.read(cx).settled(),
                    Some(crate::editor::Preview::Image(_)) if !document.source => return false,
                    _ => {}
                }
                let colors = document.open().and_then(|open| open.colors.as_ref());
                colors.is_some_and(|colors| !colors.borrow().settled())
            })
    }

    /// Opens the folders above `path` and shows the file (visual test).
    #[cfg(feature = "visual-test")]
    pub(crate) fn reveal(&mut self, path: &str, cx: &mut Context<Self>) {
        let mut dir = parent(path);
        while !dir.is_empty() {
            if self.open.insert(dir.to_owned()) {
                self.load(dir.to_owned(), cx);
            }
            dir = parent(dir);
        }
        self.show(path.to_owned(), cx);
    }

    fn tree(&self, cx: &Context<Self>) -> AnyElement {
        let p = palette(cx);
        match self.folders.get("") {
            None | Some(Folder::Loading) => {
                return note(t::loading(), p).into_any_element();
            }
            Some(Folder::Failed(error)) => {
                return note(error.clone(), p).into_any_element();
            }
            Some(Folder::Ready(entries)) if entries.is_empty() && self.edit.is_none() => {
                let text = if self.scratch {
                    t::no_agent_files()
                } else {
                    t::empty_folder()
                };
                return note(text, p).into_any_element();
            }
            Some(Folder::Ready(_)) => {}
        }
        let view = cx.entity().downgrade();
        uniform_list("file-tree", self.rows.len(), move |range, _, cx| {
            let Some(view) = view.upgrade() else {
                return Vec::new();
            };
            let panel = view.read(cx);
            let p = palette(cx).clone();
            range
                .filter_map(|ix| panel.rows.get(ix).map(|row| (ix, row.clone())))
                .map(|(ix, row)| panel.row(ix, row, view.downgrade(), &p))
                .collect()
        })
        .track_scroll(&self.scroll)
        .flex_1()
        .min_h_0()
        .into_any_element()
    }

    fn row(&self, ix: usize, row: Row, view: WeakEntity<Self>, p: &Palette) -> AnyElement {
        if row.path == "/" {
            return div()
                .w_full()
                .h(px(ROW))
                .px_2()
                .text_xs()
                .text_color(p.error)
                .truncate()
                .child(row.name)
                .into_any_element();
        }
        let mark = if row.directory {
            self.changed.get(&row.path)
        } else {
            self.marks.get(&row.path)
        }
        .copied();
        let open = self.open.contains(&row.path);
        let current = self.document.as_ref().is_some_and(|d| d.path == row.path);
        let selected = self.selected == row.path || (self.selected.is_empty() && current);
        let unsaved = current && self.unsaved();
        if let Some(edit) = &self.edit
            && edit.row() == row.path
        {
            return h_flex()
                .w_full()
                .h(px(ROW))
                .pl(px(8. + row.depth as f32 * 14.))
                .child(
                    div()
                        .flex_1()
                        .min_w_0()
                        .child(Input::new(&edit.input).xsmall()),
                )
                .into_any_element();
        }
        let menu_view = view.clone();
        let target = row.clone();
        let loading = matches!(self.folders.get(&row.path), Some(Folder::Loading));
        let icon = match (row.directory, open) {
            (true, true) => Glyph::FolderOpen,
            (true, false) => Glyph::Folder,
            (false, _) => Glyph::File,
        };
        let path = row.path.clone();
        let directory = row.directory;
        h_flex()
            .id(("file", ix))
            .h(px(ROW))
            .w_full()
            .pl(px(8. + row.depth as f32 * 14.))
            .pr_2()
            .gap_1p5()
            .rounded(px(6.))
            .cursor_pointer()
            .text_sm()
            .text_color(mark.map_or(p.text, |m| color(m, p)))
            .when(selected, |s| s.bg(p.row_selected))
            .hover(|s| s.bg(p.row_hover))
            .on_click(move |_, window, cx| {
                let path = path.clone();
                let _ = view.update(cx, |this, cx| {
                    if this.changing {
                        return;
                    }
                    this.cancel_edit(window, cx);
                    this.selected = path.clone();
                    if directory {
                        this.toggle(path, cx);
                    } else {
                        this.open(path, window, cx);
                    }
                });
            })
            .child(div().w(px(12.)).flex_shrink_0().when(directory, |s| {
                s.child(
                    Icon::new(if open {
                        Glyph::ChevronDown
                    } else {
                        Glyph::ChevronRight
                    })
                    .xsmall()
                    .text_color(p.secondary_label),
                )
            }))
            .child(
                Icon::new(if loading { Glyph::LoaderCircle } else { icon })
                    .small()
                    .text_color(p.text_muted),
            )
            .child(div().flex_1().min_w_0().truncate().child(row.name))
            .when(unsaved, |s| s.child(dot(p)))
            .when_some(mark, |s, mark| {
                s.child(
                    div()
                        .flex_shrink_0()
                        .text_xs()
                        .font_weight(FontWeight::MEDIUM)
                        .child(if directory { "•" } else { letter(mark) }),
                )
            })
            .context_menu(move |menu, _, cx| {
                menu::build(menu, menu_view.clone(), Some(target.clone()), cx)
            })
            .into_any_element()
    }

    pub(crate) fn browse(&mut self, w: &mut Window, cx: &mut Context<Self>) {
        self.browsing = true;
        self.tree_focus.focus(w, cx);
        cx.notify();
    }
    pub(crate) fn split(&self) -> bool {
        self.width >= SPLIT
    }
}

pub(crate) fn note(text: impl Into<SharedString>, p: &Palette) -> impl IntoElement {
    div()
        .px_3()
        .py_2()
        .text_sm()
        .text_color(p.text_muted)
        .child(text.into())
}

impl Render for FilePanel {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let p = palette(cx).clone();
        let name = self.root.file_name().map_or_else(
            || self.root.display().to_string(),
            |n| n.to_string_lossy().into_owned(),
        );
        v_flex()
            .size_full()
            .border_l_1()
            .border_color(p.border)
            .bg(p.sidebar)
            .child(
                h_flex()
                    .h(px(48.))
                    .flex_shrink_0()
                    .px_3()
                    .gap_2()
                    .border_b_1()
                    .border_color(p.border)
                    .text_sm()
                    .child(
                        Icon::new(Glyph::FolderTree)
                            .small()
                            .text_color(p.text_muted),
                    )
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .truncate()
                            .font_weight(FontWeight::MEDIUM)
                            .child(if self.scratch {
                                t::chat_files().to_owned()
                            } else {
                                name
                            }),
                    )
                    .children(self.branch_button(cx))
                    .children(self.changes_button(cx))
                    .child(
                        Button::new("files-refresh")
                            .ghost()
                            .xsmall()
                            .icon(Icon::new(Glyph::RefreshCw))
                            .tooltip(t::refresh())
                            .on_click(cx.listener(|this, _, _, cx| this.refresh(cx))),
                    ),
            )
            .children(self.untrusted_note(cx))
            .child(if self.changes.shown {
                self.changes_body(cx)
            } else {
                self.files_body(cx)
            })
    }
}

impl FilePanel {
    /// The tree and the open file.
    fn files_body(&self, cx: &Context<Self>) -> AnyElement {
        let p = palette(cx);
        h_flex()
            .flex_1()
            .min_h_0()
            .w_full()
            .items_stretch()
            .when(
                self.split() || self.browsing || self.document.is_none(),
                |s| {
                    s.child(
                        v_flex()
                            .min_h_0()
                            .min_w_0()
                            .p_1p5()
                            .map(|s| {
                                if self.split() {
                                    s.w(px(TREE))
                                        .flex_shrink_0()
                                        .border_r_1()
                                        .border_color(p.border)
                                } else {
                                    s.flex_1()
                                }
                            })
                            .id("tree-focus")
                            .track_focus(&self.tree_focus)
                            .tab_stop(true)
                            .capture_action(cx.listener(
                                |this, _: &gpui_kit::component::menu::ShowContextMenu, _, cx| {
                                    this.keyboard_menu = true;
                                    cx.propagate();
                                },
                            ))
                            .capture_key_down(cx.listener(Self::tree_key))
                            .on_mouse_down(
                                MouseButton::Left,
                                cx.listener(|this, _, w, cx| {
                                    if this.edit.is_none() {
                                        this.tree_focus.focus(w, cx);
                                    }
                                }),
                            )
                            .child(self.tree(cx))
                            .when_some(
                                self.problem.clone().filter(|_| self.edit.is_none()),
                                |s, error| {
                                    s.child(
                                        div().text_xs().text_color(p.error_foreground).child(error),
                                    )
                                },
                            )
                            .context_menu({
                                let view = cx.weak_entity();
                                move |menu, _, cx| menu::build(menu, view.clone(), None, cx)
                            }),
                    )
                },
            )
            .when(
                self.split() || (!self.browsing && self.document.is_some()),
                |s| {
                    let open = self.document.as_ref().is_some_and(|d| d.open().is_some());
                    let side = v_flex().flex_1().min_h_0().min_w_0().p_1p5();
                    s.child(
                        side.when(open, |s| s.bg(p.editor))
                            .map(|s| match &self.document {
                                Some(document) => s.child(self.document(document, cx)),
                                None => s.child(note(t::pick_file(), p)),
                            }),
                    )
                },
            )
            .into_any_element()
    }
}

#[cfg(feature = "visual-test")]
impl FilePanel {
    pub(crate) fn tree_probe(panel: &Entity<Self>, mode: &str, w: &mut Window, cx: &mut App) {
        let key = |s: &'static str, w: &mut Window, cx: &mut App| {
            w.dispatch_keystroke(Keystroke::parse(s).unwrap(), cx);
            w.refresh();
            w.draw(cx).clear(cx);
        };
        w.refresh();
        w.draw(cx).clear(cx);
        let width = panel.read(cx).width;
        let position = point(
            w.viewport_size().width - px(width - 64.),
            gpui_kit::component::TITLE_BAR_HEIGHT + px(67.),
        );
        if mode == "menu" {
            w.dispatch_event(
                PlatformInput::MouseMove(MouseMoveEvent {
                    position,
                    ..Default::default()
                }),
                cx,
            );
            w.refresh();
            w.draw(cx).clear(cx);
            w.dispatch_event(
                PlatformInput::MouseDown(MouseDownEvent {
                    button: MouseButton::Right,
                    position,
                    modifiers: Modifiers::default(),
                    click_count: 1,
                    first_mouse: false,
                }),
                cx,
            );
            w.refresh();
            w.draw(cx).clear(cx);
        } else {
            if mode == "commit" {
                let editor = panel
                    .read(cx)
                    .document
                    .as_ref()
                    .unwrap()
                    .open()
                    .unwrap()
                    .editor
                    .clone();
                editor.update(cx, |s, cx| {
                    s.set_selected_range(0..s.text().len(), cx);
                    s.replace("unsaved".to_owned(), w, cx);
                });
            }
            if !panel.read(cx).split() {
                panel.update(cx, |this, cx| this.browse(w, cx));
            }
            w.refresh();
            w.draw(cx).clear(cx);
            panel.read(cx).tree_focus.clone().focus(w, cx);
            key("down", w, cx);
            key("f2", w, cx);
            let input = panel.read(cx).edit.as_ref().unwrap().input.clone();
            assert_eq!(input.read(cx).selected_value().as_ref(), "example");
            if mode == "commit" {
                input.update(cx, |s, cx| s.set_value("changed.rs", w, cx));
                key("enter", w, cx);
            }
            if mode == "keyboard" {
                key("escape", w, cx);
                assert!(panel.read(cx).edit.is_none());
                key("shift-f10", w, cx);
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::{CHAT_MIN, GitMark, MIN_WIDTH, fit, spread};
    use crate::view::SIDEBAR;

    #[test]
    fn the_panel_leaves_room_for_the_conversation() {
        assert_eq!(fit(320., 1120.), 320.);
        assert_eq!(fit(50., 1120.), MIN_WIDTH);
        assert_eq!(fit(5_000., 1120.), 1120. - SIDEBAR - CHAT_MIN);
        // The smallest window holds all three.
        assert!(fit(5_000., 780.) >= MIN_WIDTH);
        assert!(780. - SIDEBAR - fit(5_000., 780.) >= CHAT_MIN);
    }

    #[test]
    fn folders_above_a_change_are_marked() {
        let marks = spread(&[
            ("src/ui/a.rs".into(), GitMark::Modified),
            ("src/b.rs".into(), GitMark::Conflicted),
            ("top.txt".into(), GitMark::Untracked),
        ]);
        assert_eq!(marks.get("src"), Some(&GitMark::Conflicted));
        assert_eq!(marks.get("src/ui"), Some(&GitMark::Modified));
        assert_eq!(marks.len(), 2);
    }
}
