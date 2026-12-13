//! The file panel (PNL-05): the folder the agent works in, as a tree that
//! loads one folder at a time, with Git marks and a read-only preview.
use crate::theme::{Palette, palette};
use bc_engine::{EngineHandle, FileEntry, FileView, GitMark, GitView};
use gpui_kit::component::{
    ActiveTheme as _, Icon, Sizable as _,
    button::{Button, ButtonVariants as _},
    h_flex, v_flex,
};
use gpui_kit::*;
use gpui_kit::{assets::IconName as Glyph, prelude::FluentBuilder as _};
use std::{
    collections::{HashMap, HashSet},
    path::{Path, PathBuf},
};

pub(crate) const WIDTH: f32 = 320.;
const ROW: f32 = 26.;
/// Longest line shown in the preview, in characters.
const LINE: usize = 400;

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

enum Shown {
    Loading,
    Lines(Vec<SharedString>),
    Note(&'static str),
    Failed(String),
}

struct Preview {
    path: String,
    shown: Shown,
    scroll: UniformListScrollHandle,
}

pub(crate) struct FilePanel {
    engine: EngineHandle,
    pub(crate) root: PathBuf,
    /// A chat's own folder rather than a project.
    scratch: bool,
    folders: HashMap<String, Folder>,
    open: HashSet<String>,
    rows: Vec<Row>,
    marks: HashMap<String, GitMark>,
    /// Folders that contain a change, with the strongest mark inside.
    changed: HashMap<String, GitMark>,
    branch: Option<String>,
    preview: Option<Preview>,
    scroll: UniformListScrollHandle,
    _tasks: Vec<Task<()>>,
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

fn relative(path: &str) -> PathBuf {
    path.split('/').filter(|p| !p.is_empty()).collect()
}

/// Every folder above a changed path gets its mark, conflicts first.
fn spread(changes: &[(String, GitMark)]) -> HashMap<String, GitMark> {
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

fn letter(mark: GitMark) -> &'static str {
    match mark {
        GitMark::Modified => "M",
        GitMark::Added => "A",
        GitMark::Deleted => "D",
        GitMark::Renamed => "R",
        GitMark::Untracked => "U",
        GitMark::Conflicted => "!",
    }
}

fn color(mark: GitMark, p: &Palette) -> Hsla {
    match mark {
        GitMark::Added | GitMark::Untracked => p.success_foreground,
        GitMark::Deleted | GitMark::Conflicted => p.error_foreground,
        GitMark::Modified | GitMark::Renamed => p.warning_foreground,
    }
}

fn lines(text: &str) -> Vec<SharedString> {
    let mut lines: Vec<SharedString> = text
        .split('\n')
        .map(|line| {
            let line = line.trim_end_matches('\r').replace('\t', "    ");
            if line.chars().count() > LINE {
                let cut: String = line.chars().take(LINE).collect();
                format!("{cut}…").into()
            } else {
                line.into()
            }
        })
        .collect();
    if text.ends_with('\n') {
        lines.pop();
    }
    lines
}

impl FilePanel {
    pub(crate) fn new(engine: EngineHandle, root: PathBuf, cx: &mut Context<Self>) -> Self {
        let scratch = root.parent().and_then(Path::file_name) == Some("scratch".as_ref());
        let mut panel = Self {
            engine,
            root,
            scratch,
            folders: HashMap::new(),
            open: HashSet::new(),
            rows: Vec::new(),
            marks: HashMap::new(),
            changed: HashMap::new(),
            branch: None,
            preview: None,
            scroll: UniformListScrollHandle::new(),
            _tasks: Vec::new(),
        };
        panel.refresh(cx);
        panel
    }

    /// Reads again every folder shown, the open file and the Git status.
    pub(crate) fn refresh(&mut self, cx: &mut Context<Self>) {
        let mut shown: Vec<String> = vec![String::new()];
        shown.extend(self.open.iter().cloned());
        for dir in shown {
            self.load(dir, cx);
        }
        if let Some(path) = self.preview.as_ref().map(|p| p.path.clone()) {
            self.read(path, false, cx);
        }
        let request = self.engine.git_changes(self.root.clone());
        self.spawn(cx, async move |this, cx| {
            let view = request
                .await
                .ok()
                .flatten()
                .unwrap_or_else(GitView::default);
            let _ = this.update(cx, |this, cx| {
                this.changed = spread(&view.changes);
                this.marks = view.changes.into_iter().collect();
                this.branch = view.branch;
                cx.notify();
            });
        });
    }

    fn spawn(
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
        let request = self.engine.list_files(self.root.clone(), relative(&dir));
        self.spawn(cx, async move |this, cx| {
            let result = request.await;
            let _ = this.update(cx, |this, cx| {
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

    fn read(&mut self, path: String, fresh: bool, cx: &mut Context<Self>) {
        if fresh || self.preview.is_none() {
            self.preview = Some(Preview {
                path: path.clone(),
                shown: Shown::Loading,
                scroll: UniformListScrollHandle::new(),
            });
        }
        let request = self.engine.read_file(self.root.clone(), relative(&path));
        self.spawn(cx, async move |this, cx| {
            let result = request.await;
            let shown = match result {
                Ok(FileView::Text(text)) => Shown::Lines(lines(&text)),
                Ok(FileView::Binary) => {
                    Shown::Note("Plik binarny albo w kodowaniu innym niż UTF-8.")
                }
                Ok(FileView::TooLarge) => Shown::Note("Plik jest większy niż 2 MB."),
                Err(error) => Shown::Failed(format!("{error:#}")),
            };
            let _ = this.update(cx, |this, cx| {
                if let Some(preview) = this.preview.as_mut().filter(|p| p.path == path) {
                    preview.shown = shown;
                    cx.notify();
                }
            });
        });
        cx.notify();
    }

    /// Nothing is being read (visual test).
    #[cfg(feature = "visual-test")]
    pub(crate) fn settled(&self) -> bool {
        self.folders.contains_key("")
            && !self.folders.values().any(|f| matches!(f, Folder::Loading))
            && !self
                .preview
                .as_ref()
                .is_some_and(|p| matches!(p.shown, Shown::Loading))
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
        self.read(path.to_owned(), true, cx);
    }

    fn tree(&self, cx: &Context<Self>) -> AnyElement {
        let p = palette(cx);
        match self.folders.get("") {
            None | Some(Folder::Loading) => {
                return note("Wczytywanie…", p).into_any_element();
            }
            Some(Folder::Failed(error)) => {
                return note(error.clone(), p).into_any_element();
            }
            Some(Folder::Ready(entries)) if entries.is_empty() => {
                let text = if self.scratch {
                    "Agent nie utworzył jeszcze żadnych plików."
                } else {
                    "Folder jest pusty."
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
        let mark = if row.directory {
            self.changed.get(&row.path)
        } else {
            self.marks.get(&row.path)
        }
        .copied();
        let open = self.open.contains(&row.path);
        let selected = self.preview.as_ref().is_some_and(|v| v.path == row.path);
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
            .on_click(move |_, _, cx| {
                let path = path.clone();
                let _ = view.update(cx, |this, cx| {
                    if directory {
                        this.toggle(path, cx);
                    } else {
                        this.read(path, true, cx);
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
            .when_some(mark, |s, mark| {
                s.child(
                    div()
                        .flex_shrink_0()
                        .text_xs()
                        .font_weight(FontWeight::MEDIUM)
                        .child(if directory { "•" } else { letter(mark) }),
                )
            })
            .into_any_element()
    }

    fn preview(&self, preview: &Preview, cx: &Context<Self>) -> AnyElement {
        let p = palette(cx);
        let mono = cx.theme().mono_font_family.clone();
        let mark = self.marks.get(&preview.path).copied();
        let header = h_flex()
            .w_full()
            .flex_shrink_0()
            .gap_1()
            .px_1()
            .pb_1()
            .child(
                Button::new("file-back")
                    .ghost()
                    .xsmall()
                    .icon(Icon::new(Glyph::ArrowLeft))
                    .tooltip("Wróć do listy plików")
                    .on_click(cx.listener(|this, _, _, cx| {
                        this.preview = None;
                        cx.notify();
                    })),
            )
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .truncate()
                    .text_xs()
                    .font_family(mono.clone())
                    .text_color(mark.map_or(p.text_muted, |m| color(m, p)))
                    .child(preview.path.clone()),
            );
        let body = match &preview.shown {
            Shown::Loading => note("Wczytywanie…", p).into_any_element(),
            Shown::Note(text) => note(*text, p).into_any_element(),
            Shown::Failed(error) => note(error.clone(), p).into_any_element(),
            Shown::Lines(lines) if lines.is_empty() => {
                note("Plik jest pusty.", p).into_any_element()
            }
            Shown::Lines(lines) => {
                let digits = lines.len().to_string().len();
                let gutter = px(8. + digits as f32 * 7.5);
                let view = cx.entity().downgrade();
                uniform_list("file-lines", lines.len(), move |range, _, cx| {
                    let Some(view) = view.upgrade() else {
                        return Vec::new();
                    };
                    let panel = view.read(cx);
                    let Some(Preview {
                        shown: Shown::Lines(lines),
                        ..
                    }) = &panel.preview
                    else {
                        return Vec::new();
                    };
                    let p = palette(cx);
                    range
                        .filter_map(|ix| lines.get(ix).map(|line| (ix, line.clone())))
                        .map(|(ix, line)| {
                            h_flex()
                                .h(px(18.))
                                .w_full()
                                .gap_2()
                                .child(
                                    div()
                                        .w(gutter)
                                        .flex_shrink_0()
                                        .text_right()
                                        .text_color(p.secondary_label)
                                        .child((ix + 1).to_string()),
                                )
                                .child(
                                    div()
                                        .flex_1()
                                        .min_w_0()
                                        .whitespace_nowrap()
                                        .overflow_hidden()
                                        .text_color(p.text)
                                        .child(line),
                                )
                        })
                        .collect()
                })
                .track_scroll(&preview.scroll)
                .flex_1()
                .min_h_0()
                .text_xs()
                .font_family(mono)
                .into_any_element()
            }
        };
        v_flex()
            .flex_1()
            .min_h_0()
            .child(header)
            .child(body)
            .into_any_element()
    }
}

fn note(text: impl Into<SharedString>, p: &Palette) -> impl IntoElement {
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
            .w(px(WIDTH))
            .h_full()
            .flex_shrink_0()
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
                                "Pliki rozmowy".to_owned()
                            } else {
                                name
                            }),
                    )
                    .when_some(self.branch.clone(), |s, branch| {
                        s.child(
                            h_flex()
                                .flex_shrink_1()
                                .min_w_0()
                                .gap_1()
                                .text_xs()
                                .text_color(p.text_muted)
                                .child(Icon::new(Glyph::GitBranch).xsmall())
                                .child(div().truncate().child(branch)),
                        )
                    })
                    .child(
                        Button::new("files-refresh")
                            .ghost()
                            .xsmall()
                            .icon(Icon::new(Glyph::RefreshCw))
                            .tooltip("Odśwież")
                            .on_click(cx.listener(|this, _, _, cx| this.refresh(cx))),
                    ),
            )
            .child(
                v_flex()
                    .flex_1()
                    .min_h_0()
                    .p_1p5()
                    .map(|s| match &self.preview {
                        Some(preview) => s.child(self.preview(preview, cx)),
                        None => s.child(self.tree(cx)),
                    }),
            )
    }
}

#[cfg(test)]
mod tests {
    use super::{GitMark, lines, spread};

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

    #[test]
    fn preview_lines_keep_empty_ones_and_drop_the_final_break() {
        assert_eq!(lines("a\r\n\n\tb\n"), ["a", "", "    b"]);
        assert_eq!(lines("x"), ["x"]);
        assert!(lines(&"é".repeat(500))[0].ends_with('…'));
    }
}
