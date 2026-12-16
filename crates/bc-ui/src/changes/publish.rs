//! Under the list of changes: the commit of the files the user picked, and
//! the push, which asks again (GIT-12).
use super::*;
use bc_engine::Outgoing;
use gpui_kit::component::{
    Disableable as _,
    checkbox::Checkbox,
    input::{InputEvent, Textarea, TextareaState},
};

pub(super) struct Draft {
    message: Entity<TextareaState>,
    /// What the user is asked to push.
    asked: Option<Outgoing>,
    doing: Option<Doing>,
    said: Option<Said>,
    _events: Subscription,
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Doing {
    Commit,
    Push,
}

enum Said {
    Done(String),
    Failed(String),
}

impl FilePanel {
    pub(super) fn prepare_draft(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if let Some(draft) = &mut self.changes.draft {
            // An old message says nothing about now.
            if draft.doing.is_none() {
                (draft.said, draft.asked) = (None, None);
            }
            return;
        }
        let message = cx.new(|cx| {
            TextareaState::new(window, cx)
                .auto_grow(2, 6)
                .placeholder(t::commit_message())
        });
        let events = cx.subscribe(&message, |this, _, event: &InputEvent, cx| {
            if let InputEvent::PressEnter {
                secondary: true, ..
            } = event
            {
                this.commit(cx);
            }
            cx.notify();
        });
        self.changes.draft = Some(Draft {
            message,
            asked: None,
            doing: None,
            said: None,
            _events: events,
        });
    }

    pub(super) fn outgoing(&mut self, found: Publishing, cx: &mut Context<Self>) {
        if self.changes.publishing != found {
            self.changes.publishing = found;
            cx.notify();
        }
    }

    pub(super) fn pick(&mut self, file: &ChangedFile, cx: &mut Context<Self>) {
        let picked = &mut self.changes.picked;
        if file.mark != GitMark::Conflicted && !picked.remove(&file.path) {
            picked.insert(file.path.clone());
        }
        cx.notify();
    }

    pub(super) fn checkbox(
        &self,
        ix: usize,
        file: &ChangedFile,
        view: WeakEntity<Self>,
    ) -> impl IntoElement {
        let picked = file.clone();
        div().pl_2().flex_shrink_0().child(
            Checkbox::new(("pick-file", ix))
                .accessibility_label(t::commit_pick(&file.path))
                .checked(self.changes.picked.contains(&file.path))
                .disabled(file.mark == GitMark::Conflicted || self.doing().is_some())
                .on_click(move |_, _, cx| {
                    let _ = view.update(cx, |this, cx| this.pick(&picked, cx));
                }),
        )
    }

    fn doing(&self) -> Option<Doing> {
        self.changes.draft.as_ref()?.doing
    }

    /// The files that can be in a commit.
    fn pickable(&self) -> impl Iterator<Item = &ChangedFile> {
        let files = self.changes.files().iter();
        files.filter(|file| file.mark != GitMark::Conflicted)
    }

    fn pick_all(&mut self, cx: &mut Context<Self>) {
        let all: BTreeSet<String> = self.pickable().map(|file| file.path.clone()).collect();
        let picked = &mut self.changes.picked;
        *picked = if *picked == all { BTreeSet::new() } else { all };
        cx.notify();
    }

    fn can_commit(&self, cx: &App) -> bool {
        self.changes.draft.as_ref().is_some_and(|draft| {
            draft.doing.is_none() && !draft.message.read(cx).value().trim().is_empty()
        }) && self.changes.source == ChangeSource::Uncommitted
            && !self.changes.picked.is_empty()
    }

    pub(super) fn commit(&mut self, cx: &mut Context<Self>) {
        if !self.can_commit(cx) {
            return;
        }
        let picked = &self.changes.picked;
        let files = self.changes.files().iter();
        let files: Vec<_> = files
            .filter(|file| picked.contains(&file.path))
            .cloned()
            .collect();
        let Some(draft) = &mut self.changes.draft else {
            return;
        };
        let message = draft.message.read(cx).value().to_string();
        (draft.doing, draft.said, draft.asked) = (Some(Doing::Commit), None, None);
        let request = self
            .engine
            .commit_files(self.root.clone(), files, message.clone());
        let window = self.window;
        self.spawn(cx, async move |this, cx| {
            let result = request.await;
            let _ = window.update(cx, |_, window, cx| {
                this.update(cx, |this, cx| {
                    let Some(draft) = &mut this.changes.draft else {
                        return;
                    };
                    draft.doing = None;
                    draft.said = Some(match result {
                        Ok(name) => {
                            draft
                                .message
                                .update(cx, |state, cx| state.set_value("", window, cx));
                            this.changes.picked.clear();
                            Said::Done(t::committed(&name))
                        }
                        Err(error) => Said::Failed(format!("{error:#}")),
                    });
                    // A hook may have changed files.
                    this.watch_changes(cx);
                    this.refresh(cx);
                })
            });
        });
        cx.notify();
    }

    /// Shows what would be sent, and where. Nothing is sent yet. Read anew:
    /// the last answer may be older than the last commit.
    pub(crate) fn ask_push(&mut self, cx: &mut Context<Self>) {
        let request = self.engine.outgoing(self.root.clone());
        self.spawn(cx, async move |this, cx| {
            let result = request.await;
            let _ = this.update(cx, |this, cx| {
                let Some(draft) = &mut this.changes.draft else {
                    return;
                };
                if draft.doing.is_some() {
                    return;
                }
                match result {
                    Ok(found) => {
                        if let Publishing::Ready(outgoing) = &found
                            && (outgoing.new || outgoing.ahead > 0)
                        {
                            (draft.asked, draft.said) = (Some(outgoing.clone()), None);
                        }
                        this.outgoing(found, cx);
                    }
                    Err(error) => draft.said = Some(Said::Failed(format!("{error:#}"))),
                }
                cx.notify();
            });
        });
    }

    pub(crate) fn push(&mut self, cx: &mut Context<Self>) {
        let Some(draft) = &mut self.changes.draft else {
            return;
        };
        let Some(agreed) = draft.asked.take().filter(|_| draft.doing.is_none()) else {
            return;
        };
        draft.doing = Some(Doing::Push);
        let to = place(&agreed);
        let request = self.engine.push(self.root.clone(), agreed);
        self.spawn(cx, async move |this, cx| {
            let result = request.await;
            let _ = this.update(cx, |this, cx| {
                if let Some(draft) = &mut this.changes.draft {
                    draft.doing = None;
                    draft.said = Some(match result {
                        Ok(()) => Said::Done(t::pushed(&to)),
                        Err(error) => Said::Failed(format!("{error:#}")),
                    });
                }
                this.watch_changes(cx);
                cx.notify();
            });
        });
        cx.notify();
    }

    /// Picks every file, or none.
    pub(super) fn pick_all_box(&self, cx: &Context<Self>) -> Option<impl IntoElement + use<>> {
        let all = self.pickable().count();
        let picked = self.changes.picked.len();
        (self.changes.source == ChangeSource::Uncommitted && all > 0).then(|| {
            h_flex().h(px(ROW)).flex_shrink_0().px_2().text_xs().child(
                Checkbox::new("pick-all")
                    .label(t::commit_all_files())
                    .checked(picked == all)
                    .indeterminate(picked > 0 && picked < all)
                    .disabled(self.doing().is_some())
                    .on_click(cx.listener(|this, _, _, cx| this.pick_all(cx))),
            )
        })
    }

    pub(super) fn publish_box(&self, cx: &Context<Self>) -> Option<AnyElement> {
        let p = palette(cx);
        let draft = self.changes.draft.as_ref()?;
        if !matches!(self.changes.listed, Listed::Ready(_)) {
            return None;
        }
        let commits = self.changes.source == ChangeSource::Uncommitted
            && (self.pickable().next().is_some() || draft.doing == Some(Doing::Commit));
        let pushes = match &self.changes.publishing {
            Publishing::Ready(outgoing) => outgoing.new || outgoing.ahead > 0,
            _ => false,
        };
        if !commits && !pushes && draft.said.is_none() && draft.doing.is_none() {
            return None;
        }
        let count = self.changes.picked.len();
        let unsaved = self
            .document
            .as_ref()
            .filter(|document| commits && count > 0 && document.unsaved());
        let frame = v_flex()
            .flex_shrink_0()
            .w_full()
            .pt_2()
            .gap_1p5()
            .text_xs()
            .children(draft.said.as_ref().map(|said| {
                let (text, background, color) = match said {
                    Said::Done(text) => (text, p.control, p.text),
                    Said::Failed(text) => (text, p.control, p.error_foreground),
                };
                div()
                    .id("publish-said")
                    .w_full()
                    .max_h(px(160.))
                    .overflow_y_scroll()
                    .px_2()
                    .py_1p5()
                    .rounded(px(6.))
                    .bg(background)
                    .text_color(color)
                    .child(gpui_kit::base::SelectableText::new(
                        "publish-said-text",
                        text.clone(),
                    ))
            }));
        if let Some(asked) = &draft.asked {
            return Some(frame.child(question(asked, p, cx)).into_any_element());
        }
        let frame = frame
            .when(commits, |s| {
                s.child(Textarea::new(&draft.message).disabled(draft.doing.is_some()))
            })
            .children(unsaved.map(|document| {
                h_flex()
                    .w_full()
                    .px_2()
                    .py_1()
                    .gap_1()
                    .rounded(px(6.))
                    .bg(p.warning_surface)
                    .text_color(p.warning_foreground)
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .child(t::commit_unsaved(document.file_name())),
                    )
                    .child(
                        Button::new("commit-save")
                            .xsmall()
                            .outline()
                            .label(t::save())
                            .on_click(
                                cx.listener(|this, _, window, cx| this.save(None, window, cx)),
                            ),
                    )
            }));
        let commit = Button::new("commit")
            .small()
            .primary()
            .loading(draft.doing == Some(Doing::Commit))
            .label(match (draft.doing, count) {
                (Some(Doing::Commit), _) => t::committing().to_owned(),
                (_, 0) => t::commit_none().to_owned(),
                _ => t::commit_files(count as u64),
            })
            .disabled(!self.can_commit(cx))
            .when(!self.can_commit(cx) && draft.doing.is_none(), |s| {
                s.tooltip(t::commit_hint())
            })
            .on_click(cx.listener(|this, _, _, cx| this.commit(cx)));
        let push = Button::new("push")
            .small()
            .outline()
            .icon(Icon::new(Glyph::ArrowUp))
            .loading(draft.doing == Some(Doing::Push))
            .label(match &self.changes.publishing {
                _ if draft.doing == Some(Doing::Push) => t::pushing().to_owned(),
                Publishing::Ready(outgoing) if outgoing.ahead > 0 => t::push_count(outgoing.ahead),
                _ => t::push().to_owned(),
            })
            .disabled(!pushes || draft.doing.is_some())
            .when(!pushes, |s| {
                s.tooltip(match &self.changes.publishing {
                    Publishing::NoRemote => t::push_no_remote(),
                    _ => t::push_nothing(),
                })
            })
            .on_click(cx.listener(|this, _, _, cx| this.ask_push(cx)));
        Some(
            frame
                .child(
                    h_flex()
                        .w_full()
                        .gap_1p5()
                        .flex_wrap()
                        .when(commits, |s| s.child(commit))
                        .child(push),
                )
                .into_any_element(),
        )
    }

    /// Picks files and writes a message as the user would (visual test).
    #[cfg(feature = "visual-test")]
    pub(crate) fn fill_draft(
        &mut self,
        files: &[&str],
        message: &str,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.changes.picked = files.iter().map(|file| (*file).to_owned()).collect();
        if let Some(draft) = &self.changes.draft {
            draft.message.update(cx, |state, cx| {
                state.set_value(message.to_owned(), window, cx);
                state.focus(window, cx);
            });
        }
        cx.notify();
    }

    /// Whether Git is not at work, and what was said at the end (visual test).
    #[cfg(feature = "visual-test")]
    pub(crate) fn published(&self) -> Option<Result<String, String>> {
        let draft = self.changes.draft.as_ref()?;
        match draft.said.as_ref().filter(|_| draft.doing.is_none())? {
            Said::Done(text) => Some(Ok(text.clone())),
            Said::Failed(text) => Some(Err(text.clone())),
        }
    }

    /// The subjects of the commits the user is asked about (visual test).
    #[cfg(feature = "visual-test")]
    pub(crate) fn asked(&self) -> Option<Vec<String>> {
        let asked = self.changes.draft.as_ref()?.asked.as_ref()?;
        Some(asked.subjects.clone())
    }
}

fn place(outgoing: &Outgoing) -> String {
    format!("{}/{}", outgoing.remote, outgoing.branch)
}

/// The question before a push: how much, where, and the newest commits.
fn question(asked: &Outgoing, p: &Palette, cx: &Context<FilePanel>) -> impl IntoElement {
    let muted = |text: String| {
        div()
            .w_full()
            .min_w_0()
            .truncate()
            .text_color(p.text_muted)
            .child(text)
    };
    let more = asked.ahead.saturating_sub(asked.subjects.len());
    v_flex()
        .w_full()
        .p_2()
        .gap_1p5()
        .rounded(px(8.))
        .border_1()
        .border_color(p.border)
        .bg(p.control)
        .child(
            div()
                .text_sm()
                .font_weight(FontWeight::MEDIUM)
                .child(match asked.ahead {
                    0 => t::push_branch_title().to_owned(),
                    ahead => t::push_title(ahead as u64),
                }),
        )
        .child(div().w_full().child(t::push_to(place(asked))))
        .children(
            asked
                .subjects
                .iter()
                .map(|subject| muted(format!("• {subject}"))),
        )
        .when(more > 0, |s| s.child(muted(t::push_more(more))))
        .when(asked.new && asked.ahead > 0, |s| {
            s.child(muted(t::push_new_branch().to_owned()))
        })
        .when(asked.behind > 0, |s| {
            s.child(
                div()
                    .text_color(p.warning_foreground)
                    .child(t::push_behind(asked.behind as u64)),
            )
        })
        .child(
            h_flex()
                .gap_1p5()
                .child(
                    Button::new("push-confirm")
                        .small()
                        .primary()
                        .label(t::push())
                        .on_click(cx.listener(|this, _, _, cx| this.push(cx))),
                )
                .child(
                    Button::new("push-cancel")
                        .small()
                        .ghost()
                        .label(t::cancel())
                        .on_click(cx.listener(|this, _, _, cx| {
                            if let Some(draft) = &mut this.changes.draft {
                                draft.asked = None;
                            }
                            cx.notify();
                        })),
                ),
        )
}
