use super::*;
use bc_engine::FileAction;
use gpui_kit::component::{
    input::InputState,
    menu::{PopupMenu, PopupMenuItem},
};

#[derive(Copy, Clone, PartialEq, Eq)]
pub(super) enum Command {
    Open,
    External,
    Reveal,
    Absolute,
    Relative,
    Rename,
    Trash,
    File,
    Folder,
    Refresh,
}
use Command::*;
pub(super) struct Edit {
    pub(super) command: Command,
    pub(super) path: String,
    pub(super) input: Entity<InputState>,
}
impl Edit {
    pub(super) fn row(&self) -> String {
        if self.command == Rename {
            self.path.clone()
        } else {
            join(&self.path, "")
        }
    }
}

pub(super) fn build(
    mut menu: PopupMenu,
    view: WeakEntity<FilePanel>,
    target: Option<Row>,
    cx: &mut Context<PopupMenu>,
) -> PopupMenu {
    let Ok(target) = view.update(cx, |this, cx| {
        let target = if std::mem::take(&mut this.keyboard_menu) {
            this.selection()
        } else {
            target
        };
        this.selected = target
            .as_ref()
            .map_or_else(String::new, |row| row.path.clone());
        cx.notify();
        target
    }) else {
        return menu;
    };
    let item = |label: &str, key: &str, command| {
        let view = view.clone();
        let target = target.clone();
        let label = label.to_owned();
        let key = key.to_owned();
        let item = if key.is_empty() {
            PopupMenuItem::new(label)
        } else {
            PopupMenuItem::element({
                let label = label.clone();
                move |_, cx| {
                    let p = palette(cx);
                    h_flex()
                        .w_full()
                        .justify_between()
                        .gap_3()
                        .when(command == Trash, |s| s.text_color(p.error))
                        .child(label.clone())
                        .child(div().text_xs().text_color(p.text_muted).child(key.clone()))
                }
            })
            .accessibility_label(label)
        };
        let mut item = item.on_click(move |_, window, cx| {
            let view = view.clone();
            let target = target.clone();
            window.defer(cx, move |w, cx| {
                let _ = view.update(cx, |this, cx| this.execute(command, target, w, cx));
            });
        });
        if command == Trash {
            item = item.danger();
        }
        item
    };
    menu = menu.min_w(px(235.)).max_w(px(330.));
    if let Some(row) = &target {
        menu = menu.item(item(t::tree_open(), "Enter", Open));
        if !row.directory {
            menu = menu.item(item(t::tree_external(), "", External));
        }
        menu = menu
            .item(item(
                if cfg!(target_os = "macos") {
                    t::tree_finder()
                } else {
                    t::tree_explorer()
                },
                "",
                Reveal,
            ))
            .separator();
    }
    if target.as_ref().is_none_or(|r| r.directory) {
        menu = menu
            .item(item(t::tree_file(), "", File))
            .item(item(t::tree_folder(), "", Folder))
            .separator();
    }
    if target.is_some() {
        menu.item(item(t::tree_path(), "", Absolute))
            .item(item(t::tree_relative(), "", Relative))
            .separator()
            .item(item(t::tree_rename(), "F2", Rename))
            .item(item(t::delete(), "Del", Trash))
    } else {
        menu.item(item(t::tree_project(), "", Reveal))
            .item(item(t::refresh(), "F5", Refresh))
    }
}

fn inside(path: &str, old: &str) -> bool {
    path == old || path.strip_prefix(old).is_some_and(|s| s.starts_with('/'))
}
impl FilePanel {
    fn selection(&self) -> Option<Row> {
        self.rows.iter().find(|r| r.path == self.selected).cloned()
    }
    pub(super) fn cancel_edit(&mut self, w: &mut Window, cx: &mut Context<Self>) {
        self.problem = None;
        self.edit = None;
        self.rebuild();
        self.tree_focus.focus(w, cx);
        cx.notify();
    }
    pub(super) fn tree_key(&mut self, e: &KeyDownEvent, w: &mut Window, cx: &mut Context<Self>) {
        let key = e.keystroke.key.as_str();
        if self.changing {
            return;
        }
        if self.edit.is_some() {
            match key {
                "escape" => self.cancel_edit(w, cx),
                "enter" => self.submit(cx),
                _ => return,
            }
        } else {
            if !self.tree_focus.is_focused(w) {
                return;
            }
            match key {
                "f10" if e.keystroke.modifiers.shift => {
                    self.keyboard_menu = true;
                    return;
                }
                "up" | "down" if !self.rows.is_empty() => {
                    let ix = self
                        .rows
                        .iter()
                        .position(|r| r.path == self.selected)
                        .map_or(0, |i| {
                            if key == "up" {
                                i.saturating_sub(1)
                            } else {
                                (i + 1).min(self.rows.len() - 1)
                            }
                        });
                    self.selected = self.rows[ix].path.clone();
                    self.scroll.scroll_to_item(ix, ScrollStrategy::Center);
                    cx.notify();
                }
                "f5" => self.refresh(cx),
                "escape" => {
                    self.selected.clear();
                    self.cancel_edit(w, cx);
                }
                "enter" | "f2" | "delete" | "backspace" => {
                    let Some(row) = self.selection() else { return };
                    self.execute(
                        match key {
                            "enter" => Open,
                            "f2" => Rename,
                            _ => Trash,
                        },
                        Some(row),
                        w,
                        cx,
                    );
                }
                _ => return,
            }
        }
        cx.stop_propagation();
    }
    fn execute(
        &mut self,
        command: Command,
        target: Option<Row>,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.changing {
            return;
        }
        self.cancel_edit(w, cx);
        let path = target.as_ref().map(|r| r.path.clone()).unwrap_or_default();
        let dir = target.as_ref().is_some_and(|r| r.directory);
        match command {
            Refresh => self.refresh(cx),
            Open if dir => self.toggle(path, cx),
            Open => self.open(path, w, cx),
            Absolute | Relative => {
                let mut file = relative(&path);
                if command == Absolute {
                    file = self.root.join(file);
                }
                cx.write_to_clipboard(ClipboardItem::new_string(file.display().to_string()));
            }
            Reveal if path.is_empty() => cx.reveal_path(&self.root),
            Reveal | External => self.system_open(path, command == Reveal, cx),
            File | Folder | Rename => {
                let name = if command == Rename {
                    path.rsplit('/').next().unwrap_or_default()
                } else {
                    ""
                };
                let length = if dir {
                    name.len()
                } else {
                    Path::new(name).file_stem().map_or(0, |s| s.len())
                };
                let input = cx.new(|cx| InputState::new(w, cx).default_value(name.to_owned()));
                input.update(cx, |state, cx| {
                    state.focus(w, cx);
                    state.set_selected_range(0..length, cx);
                });
                if command != Rename && !path.is_empty() && self.open.insert(path.clone()) {
                    self.load(path.clone(), cx);
                }
                let edit = Edit {
                    command,
                    path,
                    input,
                };
                let row = edit.row();
                self.edit = Some(edit);
                self.rebuild();
                if let Some(i) = self.rows.iter().position(|r| r.path == row) {
                    self.scroll.scroll_to_item(i, ScrollStrategy::Center);
                }
                cx.notify();
            }
            Trash => {
                let prompt = w.prompt(
                    PromptLevel::Warning,
                    &t::tree_trash(&path),
                    None,
                    &[
                        PromptButton::cancel(t::cancel()),
                        PromptButton::new(t::delete()),
                    ],
                    cx,
                );
                let window = self.window;
                self.spawn(cx, async move |view, cx| {
                    if prompt.await != Ok(1) {
                        return;
                    }
                    let _ = window.update(cx, |_, w, cx| {
                        view.update(cx, |this, cx| {
                            if this
                                .document
                                .as_ref()
                                .is_some_and(|d| inside(&d.path, &path))
                            {
                                this.leave(w, cx, move |this, _, cx| {
                                    this.apply(path, FileAction::Trash, cx)
                                });
                            } else {
                                this.apply(path, FileAction::Trash, cx);
                            }
                        })
                    });
                });
            }
        }
    }
    pub(crate) fn system_open(&mut self, path: String, reveal: bool, cx: &mut Context<Self>) {
        let rel = relative(&path);
        let absolute = self.root.join(&rel);
        let request = self
            .engine
            .change_file(self.root.clone(), rel, FileAction::Inspect);
        self.spawn(cx, async move |view, cx| {
            let result = request.await;
            let _ = view.update(cx, |this, cx| match result {
                Ok(()) if reveal => cx.reveal_path(&absolute),
                Ok(()) => cx.open_with_system(&absolute),
                Err(e) => {
                    this.problem = Some(format!("{e:#}"));
                    this.rebuild();
                    cx.notify();
                }
            });
        });
    }
    fn submit(&mut self, cx: &mut Context<Self>) {
        let Some(edit) = self.edit.as_ref() else {
            return;
        };
        let name = edit.input.read(cx).value().to_string();
        let action = match edit.command {
            Rename => FileAction::Rename(name),
            Folder => FileAction::CreateFolder(name),
            _ => FileAction::CreateFile(name),
        };
        self.apply(edit.path.clone(), action, cx);
    }
    fn apply(&mut self, path: String, action: FileAction, cx: &mut Context<Self>) {
        if self.changing {
            return;
        }
        if self
            .document
            .as_ref()
            .and_then(|d| d.open())
            .is_some_and(|o| o.saving)
        {
            self.problem = Some(t::tree_busy().into());
            self.rebuild();
            cx.notify();
            return;
        }
        self.changing = true;
        let request = self
            .engine
            .change_file(self.root.clone(), relative(&path), action.clone());
        let window = self.window;
        self.spawn(cx, async move |view, cx| {
            let result = request.await;
            let _ = window.update(cx, |_, w, cx| {
                view.update(cx, |this, cx| {
                    this.changing = false;
                    if let Err(e) = result {
                        this.problem = Some(format!("{e:#}"));
                        this.rebuild();
                        cx.notify();
                        return;
                    }
                    this.cancel_edit(w, cx);
                    match action {
                        FileAction::Rename(new) => {
                            let next = join(parent(&path), &new);
                            let remap = |s: String| {
                                if inside(&s, &path) {
                                    format!("{next}{}", &s[path.len()..])
                                } else {
                                    s
                                }
                            };
                            this.open = this.open.drain().map(remap).collect();
                            if let Some(d) = &mut this.document {
                                d.path = remap(std::mem::take(&mut d.path));
                            }
                            this.sync_hints(cx);
                            this.selected = next;
                        }
                        FileAction::Trash => {
                            this.open.retain(|p| !inside(p, &path));
                            if !this.unsaved()
                                && this
                                    .document
                                    .as_ref()
                                    .is_some_and(|d| inside(&d.path, &path))
                            {
                                this.close(cx);
                            }
                            this.selected.clear();
                        }
                        FileAction::CreateFile(name) => {
                            this.selected = join(&path, &name);
                            this.open(this.selected.clone(), w, cx);
                        }
                        FileAction::CreateFolder(name) => {
                            this.selected = join(&path, &name);
                        }
                        FileAction::Inspect => {}
                    }
                    this.folders
                        .retain(|p, _| p.is_empty() || this.open.contains(p));
                    this.refresh(cx);
                })
            });
        });
    }
}
