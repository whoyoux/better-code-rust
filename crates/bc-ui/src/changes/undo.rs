//! The changes of one turn, and taking them back or bringing them back again
//! (GIT-06, GIT-18). The list is the preview: what it does not let the user
//! pick stays as it is.
use super::*;
use bc_core::RunId;
use bc_engine::{Checkpoint, Interrupted, Obstacle, Planned, UndoPlan};
use gpui_kit::component::{Disableable as _, checkbox::Checkbox};

/// The changes of this turn were taken back, or brought back.
pub(crate) struct Undone(pub(crate) RunId, pub(crate) bool);

impl EventEmitter<Undone> for FilePanel {}

pub(super) struct Undoing {
    turn: Checkpoint,
    /// The files the agent itself said it changed.
    reported: BTreeSet<String>,
    plan: Option<UndoPlan>,
    picked: BTreeSet<String>,
    doing: bool,
    said: Option<(bool, String)>,
}

/// An undo that was cut off, whatever turn is on screen.
#[derive(Default)]
pub(super) struct Cut {
    pub(super) found: Option<Interrupted>,
    doing: bool,
    said: Option<(bool, String)>,
}

impl Undoing {
    fn planned(&self, path: &str) -> Option<&Planned> {
        let files = &self.plan.as_ref()?.files;
        files.iter().find(|file| file.file.path == path)
    }

    fn free(&self) -> impl Iterator<Item = &Planned> {
        let files = self.plan.iter().flat_map(|plan| &plan.files);
        files.filter(|file| file.obstacle.is_none())
    }

    /// Nobody but the agent is known to have changed it.
    fn certain(&self, file: &Planned) -> bool {
        !self.turn.late && !file.edited && self.reported.contains(&file.file.path)
    }

    /// Takes a new plan. Files of which it is not certain that the agent
    /// changed them wait for the user.
    fn plan(&mut self, plan: UndoPlan) {
        if self.plan.as_ref() == Some(&plan) {
            return;
        }
        let first = self
            .plan
            .as_ref()
            .is_none_or(|known| known.redo != plan.redo);
        self.turn.undone = plan.redo;
        let redo = plan.redo;
        self.plan = Some(plan);
        self.picked = match first {
            true => {
                let files = self.free().filter(|file| redo || self.certain(file));
                files.map(|file| file.file.path.clone()).collect()
            }
            false => {
                let free: BTreeSet<&String> = self.free().map(|file| &file.file.path).collect();
                let picked = self.picked.iter();
                picked.filter(|path| free.contains(path)).cloned().collect()
            }
        };
    }
}

impl FilePanel {
    /// Shows what a turn changed. `reported` are the files the agent named.
    pub(crate) fn open_turn(
        &mut self,
        turn: Checkpoint,
        reported: BTreeSet<String>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let source = ChangeSource::Turn(turn.run);
        let doing = self
            .changes
            .undoing
            .as_ref()
            .is_some_and(|known| known.doing);
        if !doing {
            self.changes.undoing = Some(Undoing {
                turn,
                reported,
                plan: None,
                picked: BTreeSet::new(),
                doing: false,
                said: None,
            });
        }
        if !self.changes.shown {
            self.toggle_changes(window, cx);
        }
        self.changes.focus.focus(window, cx);
        if !doing {
            self.change_source(source, cx);
        }
    }

    /// The list of changes, with an interrupted undo above it.
    pub(crate) fn show_changes(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if !self.changes.shown {
            self.toggle_changes(window, cx);
        }
        self.changes.focus.focus(window, cx);
    }

    pub(super) fn undo_source(&self) -> Option<ChangeSource> {
        let undoing = self.changes.undoing.as_ref()?;
        Some(ChangeSource::Turn(undoing.turn.run))
    }

    /// The turn to plan an undo of, while its changes are on screen.
    pub(super) fn undo_turn(&self) -> Option<Checkpoint> {
        let undoing = self.changes.undoing.as_ref()?;
        let shown = self.changes.source == ChangeSource::Turn(undoing.turn.run);
        (shown && !undoing.doing).then(|| undoing.turn.clone())
    }

    pub(super) fn planned(&mut self, run: RunId, found: Result<UndoPlan>, cx: &mut Context<Self>) {
        let Some(undoing) = &mut self.changes.undoing else {
            return;
        };
        if undoing.turn.run != run || undoing.doing {
            return;
        }
        match found {
            Ok(plan) => {
                if undoing.turn.undone != plan.redo {
                    cx.emit(Undone(run, plan.redo));
                }
                undoing.plan(plan);
            }
            Err(error) => undoing.said = Some((false, format!("{error:#}"))),
        }
        cx.notify();
    }

    pub(super) fn cut(&mut self, found: Option<Interrupted>, cx: &mut Context<Self>) {
        if !self.changes.cut.doing && self.changes.cut.found != found {
            self.changes.cut.found = found;
            cx.notify();
        }
    }

    pub(super) fn undo_checkbox(
        &self,
        ix: usize,
        file: &ChangedFile,
        view: WeakEntity<Self>,
    ) -> Option<impl IntoElement + use<>> {
        let undoing = self.changes.undoing.as_ref()?;
        let free = undoing
            .planned(&file.path)
            .is_some_and(|file| file.obstacle.is_none());
        let path = file.path.clone();
        Some(
            div().pl_2().flex_shrink_0().child(
                Checkbox::new(("undo-file", ix))
                    .accessibility_label(t::undo_pick(&file.path))
                    .checked(undoing.picked.contains(&file.path))
                    .disabled(!free || undoing.doing)
                    .on_click(move |_, _, cx| {
                        let _ = view.update(cx, |this, cx| this.pick_undo(&path, cx));
                    }),
            ),
        )
    }

    pub(crate) fn pick_undo(&mut self, path: &str, cx: &mut Context<Self>) {
        if let Some(undoing) = &mut self.changes.undoing
            && !undoing.doing
            && undoing
                .planned(path)
                .is_some_and(|file| file.obstacle.is_none())
            && !undoing.picked.remove(path)
        {
            undoing.picked.insert(path.to_owned());
        }
        cx.notify();
    }

    /// What the user should know about a file before undoing its change.
    pub(super) fn undo_notes(&self, path: &str) -> Vec<&'static str> {
        let Some(undoing) = &self.changes.undoing else {
            return Vec::new();
        };
        if self.changes.source != ChangeSource::Turn(undoing.turn.run) {
            return Vec::new();
        }
        let Some(file) = undoing.planned(path) else {
            return Vec::new();
        };
        match file.obstacle {
            Some(Obstacle::Changed) => vec![t::undo_file_changed()],
            Some(Obstacle::Staged) => vec![t::undo_file_staged()],
            Some(Obstacle::Unrecorded) => vec![t::undo_file_unrecorded()],
            Some(Obstacle::Filtered) => vec![t::undo_file_filtered()],
            Some(Obstacle::Other) => vec![t::undo_file_other()],
            None if undoing.turn.undone => Vec::new(),
            None if undoing.turn.late => vec![t::undo_file_late()],
            None if file.edited => vec![t::undo_file_edited()],
            None if !undoing.certain(file) => vec![t::undo_file_unreported()],
            None => Vec::new(),
        }
    }

    /// The row says in short that something is to be read about the file.
    pub(super) fn undo_noted(&self, path: &str) -> bool {
        !self.undo_notes(path).is_empty()
    }

    fn unsaved_undo(&self) -> Option<&crate::editor::Document> {
        let picked = &self.changes.undoing.as_ref()?.picked;
        let document = self.document.as_ref();
        document.filter(|document| document.unsaved() && picked.contains(&document.path))
    }

    pub(crate) fn can_undo(&self) -> bool {
        self.changes.cut.found.is_none()
            && !self.branch_taken()
            && self.unsaved_undo().is_none()
            && self.changes.undoing.as_ref().is_some_and(|undoing| {
                !undoing.doing && undoing.plan.is_some() && !undoing.picked.is_empty()
            })
    }

    pub(crate) fn undo(&mut self, cx: &mut Context<Self>) {
        if !self.can_undo() {
            return;
        }
        let Some(undoing) = &mut self.changes.undoing else {
            return;
        };
        let (turn, redo) = (undoing.turn.clone(), undoing.turn.undone);
        let paths: Vec<String> = undoing.picked.iter().cloned().collect();
        let count = paths.len() as u64;
        (undoing.doing, undoing.said) = (true, None);
        let request = self
            .engine
            .undo_turn(self.root.clone(), turn.clone(), redo, paths);
        self.spawn(cx, async move |this, cx| {
            let result = request.await;
            let _ = this.update(cx, |this, cx| {
                if let Some(undoing) = &mut this.changes.undoing {
                    undoing.doing = false;
                    undoing.said = Some(match &result {
                        Ok(()) if redo => (true, t::redone(count)),
                        Ok(()) => (true, t::undone(count)),
                        Err(error) => (false, format!("{error:#}")),
                    });
                    undoing.plan = None;
                    if result.is_ok() {
                        undoing.turn.undone = !redo;
                    }
                }
                if result.is_ok() {
                    cx.emit(Undone(turn.run, !redo));
                }
                this.watch_changes(cx);
                this.refresh(cx);
                cx.notify();
            });
        });
        cx.notify();
    }

    pub(crate) fn settle_cut(&mut self, finish: bool, cx: &mut Context<Self>) {
        let cut = &mut self.changes.cut;
        let Some(found) = cut.found.clone().filter(|_| !cut.doing) else {
            return;
        };
        if self.branch_taken() {
            return;
        }
        let cut = &mut self.changes.cut;
        (cut.doing, cut.said) = (true, None);
        let request = self.engine.settle_undo(self.root.clone(), finish);
        self.spawn(cx, async move |this, cx| {
            let result = request.await;
            let _ = this.update(cx, |this, cx| {
                let cut = &mut this.changes.cut;
                cut.doing = false;
                cut.said = Some(match result {
                    Ok(kept) => {
                        cut.found = None;
                        cx.emit(Undone(found.run, finish != found.redo));
                        match kept[..] {
                            [] => (true, t::undo_settled().to_owned()),
                            _ => (false, t::undo_kept(kept.join(", "))),
                        }
                    }
                    Err(error) => (false, format!("{error:#}")),
                });
                if let Some(undoing) = &mut this.changes.undoing {
                    (undoing.plan, undoing.said) = (None, None);
                }
                this.watch_changes(cx);
                this.refresh(cx);
                cx.notify();
            });
        });
        cx.notify();
    }

    /// An undo that was cut off comes before everything else.
    pub(super) fn cut_box(&self, cx: &Context<Self>) -> Option<AnyElement> {
        let p = palette(cx);
        let cut = &self.changes.cut;
        if cut.found.is_none() {
            return cut
                .said
                .as_ref()
                .map(|said| spoken("undo-cut-said", said, p));
        }
        let button = |id, label, finish| {
            Button::new(id)
                .xsmall()
                .outline()
                .label(label)
                .disabled(cut.doing || self.branch_taken())
                .on_click(cx.listener(move |this, _, _, cx| this.settle_cut(finish, cx)))
        };
        let files = cut.found.as_ref().map_or(0, |found| found.files);
        Some(
            v_flex()
                .flex_shrink_0()
                .w_full()
                .p_2()
                .mb_1p5()
                .gap_1p5()
                .rounded(px(6.))
                .bg(p.warning_surface)
                .text_xs()
                .text_color(p.warning_foreground)
                .child(div().w_full().child(t::undo_cut(files as u64)))
                .when(self.branch_taken(), |s| s.child(t::undo_at_work()))
                .children(cut.said.as_ref().map(|(_, text)| text.clone()))
                .child(
                    h_flex()
                        .gap_1p5()
                        .flex_wrap()
                        .child(button("undo-finish", t::undo_finish(), true))
                        .child(button("undo-reverse", t::undo_reverse(), false)),
                )
                .into_any_element(),
        )
    }

    /// Under the changes of a turn.
    pub(super) fn undo_box(&self, cx: &Context<Self>) -> Option<AnyElement> {
        let p = palette(cx);
        let undoing = self.changes.undoing.as_ref()?;
        if self.changes.source != ChangeSource::Turn(undoing.turn.run) {
            return None;
        }
        let frame = v_flex()
            .flex_shrink_0()
            .w_full()
            .pt_2()
            .gap_1p5()
            .text_xs()
            .children(
                undoing
                    .said
                    .as_ref()
                    .map(|said| spoken("undo-said", said, p)),
            );
        let Some(plan) = &undoing.plan else {
            return Some(frame.into_any_element());
        };
        let undone = undoing.turn.undone;
        let unsure = undoing.free().filter(|file| !undoing.certain(file)).count();
        let stopped = plan.files.iter().filter(|f| f.obstacle.is_some()).count();
        let mut facts = Vec::new();
        if undone {
            facts.push(t::undo_is_undone().to_owned());
        }
        if undoing.turn.late && !undone {
            facts.push(t::undo_late().to_owned());
        } else if unsure > 0 && !undone {
            facts.push(t::undo_unsure(unsure as u64));
        }
        if stopped > 0 {
            facts.push(t::undo_stopped(stopped as u64));
        }
        if plan.unrecorded > 0 {
            facts.push(t::undo_unrecorded(plan.unrecorded as u64));
        }
        if plan.head_moved && !undone {
            facts.push(t::undo_head_moved().to_owned());
        }
        if !undone {
            facts.push(t::undo_talk().to_owned());
        }
        let count = undoing.picked.len() as u64;
        let label = match (undoing.doing, undone, count) {
            (true, ..) => t::undo_doing().to_owned(),
            (_, true, 0) => t::redo_none().to_owned(),
            (_, true, _) => t::redo_files(count),
            (_, false, 0) => t::undo_none().to_owned(),
            _ => t::undo_files(count),
        };
        let warning = |text: String| {
            h_flex()
                .w_full()
                .px_2()
                .py_1()
                .gap_1()
                .rounded(px(6.))
                .bg(p.warning_surface)
                .text_color(p.warning_foreground)
                .child(div().flex_1().min_w_0().child(text))
        };
        Some(
            frame
                .children(
                    facts
                        .into_iter()
                        .map(|text| div().w_full().text_color(p.text_muted).child(text)),
                )
                .children(
                    self.unsaved_undo()
                        .map(|document| warning(t::undo_unsaved(document.file_name()))),
                )
                .when(self.branch_taken(), |s| {
                    s.child(warning(t::undo_at_work().to_owned()))
                })
                .child(
                    h_flex().child(
                        Button::new("undo")
                            .small()
                            .primary()
                            .loading(undoing.doing)
                            .label(label)
                            .disabled(!self.can_undo())
                            .on_click(cx.listener(|this, _, _, cx| this.undo(cx))),
                    ),
                )
                .into_any_element(),
        )
    }

    /// The picked files, whether the turn is undone, whether nothing is being
    /// done, and what was said (visual test).
    #[cfg(feature = "visual-test")]
    #[allow(clippy::type_complexity)]
    pub(crate) fn undo_state(&self) -> Option<(Vec<String>, bool, bool, Option<(bool, String)>)> {
        let undoing = self.changes.undoing.as_ref()?;
        Some((
            undoing.picked.iter().cloned().collect(),
            undoing.turn.undone,
            undoing.plan.is_some() && !undoing.doing,
            undoing.said.clone(),
        ))
    }

    #[cfg(feature = "visual-test")]
    pub(crate) fn undo_cut(&self) -> bool {
        self.changes.cut.found.is_some()
    }
}

fn spoken(id: &'static str, (good, text): &(bool, String), p: &Palette) -> AnyElement {
    div()
        .id(id)
        .flex_shrink_0()
        .w_full()
        .max_h(px(160.))
        .overflow_y_scroll()
        .px_2()
        .py_1p5()
        .rounded(px(6.))
        .bg(p.control)
        .text_xs()
        .text_color(if *good { p.text } else { p.error_foreground })
        .child(gpui_kit::base::SelectableText::new(id, text.clone()))
        .into_any_element()
}

#[cfg(test)]
mod tests {
    use super::{BTreeSet, Checkpoint, GitMark, Obstacle, Planned, RunId, UndoPlan, Undoing};
    use bc_engine::ChangedFile;

    fn planned(path: &str, obstacle: Option<Obstacle>, edited: bool) -> Planned {
        Planned {
            file: ChangedFile {
                path: path.into(),
                from: None,
                mark: GitMark::Modified,
                lines: None,
            },
            obstacle,
            edited,
        }
    }

    #[test]
    fn only_what_the_agent_surely_changed_is_picked() {
        let names = |names: &[&str]| -> BTreeSet<String> {
            names.iter().map(|name| (*name).to_owned()).collect()
        };
        let mut undoing = Undoing {
            turn: Checkpoint {
                run: RunId(1),
                before: String::new(),
                after: String::new(),
                files: 4,
                undone: false,
                late: false,
            },
            reported: names(&["agent", "both", "later"]),
            plan: None,
            picked: BTreeSet::new(),
            doing: false,
            said: None,
        };
        let mut plan = UndoPlan {
            files: vec![
                planned("agent", None, false),
                planned("both", None, true),
                planned("later", Some(Obstacle::Changed), false),
                planned("user", None, false),
            ],
            ..UndoPlan::default()
        };
        undoing.plan(plan.clone());
        assert_eq!(undoing.picked, names(&["agent"]));
        // The user's choice stays, except for a file that is no longer free.
        undoing.picked = names(&["agent", "user"]);
        plan.files[0].obstacle = Some(Obstacle::Changed);
        undoing.plan(plan.clone());
        assert_eq!(undoing.picked, names(&["user"]));
        // Bringing back takes everything.
        plan.redo = true;
        undoing.plan(plan);
        assert_eq!(undoing.picked, names(&["both", "user"]));
    }
}
