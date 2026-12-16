//! What a sudden end of the application left in a project (GIT-05b): a turn
//! whose changes were not recorded, and an undo stopped halfway.
use super::*;
use crate::theme::palette;
use gpui_kit::component::{Sizable as _, button::Button, h_flex};

/// Projects to look into when the window opens.
const PROJECTS: usize = 20;

impl Workspace {
    /// Records what the last turn changed, if the application closed before it
    /// could. `run` is that turn of the chat just opened.
    pub(super) fn recover_turn(&mut self, key: usize, run: bc_core::RunId, cx: &mut Context<Self>) {
        let Some(project) = self
            .index_of(key)
            .and_then(|i| self.chats[i].project.clone())
        else {
            return;
        };
        // Another agent is changing the folder: wait for the next opening.
        if self.folders_at_work().contains(&project) {
            return;
        }
        let found = self.engine.recover_turn(project, run);
        cx.spawn(async move |this, cx| {
            let Ok(Some(checkpoint)) = found.await else {
                return;
            };
            let _ = this.update(cx, |this, cx| {
                if let Some(index) = this.index_of(key) {
                    this.chats[index].recorded(checkpoint, None, cx);
                    cx.notify();
                }
            });
        })
        .detach();
    }

    /// Looks for interrupted undos in the projects of the latest chats.
    pub(super) fn find_cuts(&mut self, cx: &mut Context<Self>) {
        let mut projects: Vec<PathBuf> = Vec::new();
        for project in self.chats.iter().rev().filter_map(|c| c.project.as_ref()) {
            if !projects.contains(project) && projects.len() < PROJECTS {
                projects.push(project.clone());
            }
        }
        for project in projects {
            self.find_cut(project, cx);
        }
    }

    pub(super) fn find_cut(&mut self, project: PathBuf, cx: &mut Context<Self>) {
        let found = self.engine.interrupted_undo(project.clone());
        cx.spawn(async move |this, cx| {
            let found = found.await.unwrap_or_default();
            let _ = this.update(cx, |this, cx| {
                let known = this.cuts.contains(&project);
                if found.is_some() != known {
                    this.cuts.retain(|cut| *cut != project);
                    this.cuts.extend(found.map(|_| project));
                    cx.notify();
                }
            });
        })
        .detach();
    }

    /// Opens the changes of the project, where the undo can be ended.
    fn show_cut(&mut self, project: PathBuf, window: &mut Window, cx: &mut Context<Self>) {
        let active = &self.chats[self.active];
        let key = if active.project.as_ref() == Some(&project) {
            active.key
        } else {
            let of_project = |chat: &&Chat| chat.project.as_ref() == Some(&project);
            let Some(chat) = self.chats.iter().rev().find(of_project) else {
                return;
            };
            chat.key
        };
        self.leave_files(Some(&project), window, cx, move |this, window, cx| {
            let Some(index) = this.index_of(key) else {
                return;
            };
            if index != this.active {
                this.show(index, window, cx);
            }
            if !this.files_open {
                this.toggle_files(cx);
            }
            this.sync_files(cx);
            if let Some(panel) = &this.files {
                panel.update(cx, |panel, cx| panel.show_changes(window, cx));
            }
            cx.notify();
        });
    }

    /// In every chat: a file may be missing until the undo ends.
    pub(super) fn cut_banner(&self, cx: &Context<Self>) -> Option<AnyElement> {
        let project = self.cuts.first()?.clone();
        let p = palette(cx);
        let name = project.file_name().map_or_else(
            || project.display().to_string(),
            |n| n.to_string_lossy().into(),
        );
        Some(
            div()
                .w_full()
                .max_w(px(view::COLUMN))
                .px_6()
                .py_2()
                .child(
                    h_flex()
                        .w_full()
                        .gap_3()
                        .px_3()
                        .py_2()
                        .rounded(px(12.))
                        .bg(p.warning_surface)
                        .text_sm()
                        .text_color(p.warning_foreground)
                        .child(div().flex_1().min_w_0().child(t::cut_banner(&name)))
                        .child(
                            Button::new("show-cut")
                                .outline()
                                .small()
                                .label(t::cut_show())
                                .on_click(cx.listener(move |this, _, window, cx| {
                                    this.show_cut(project.clone(), window, cx);
                                })),
                        ),
                )
                .into_any_element(),
        )
    }
}
