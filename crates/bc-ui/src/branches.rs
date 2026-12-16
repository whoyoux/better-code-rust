//! The branch in the bar of the file panel and the list under it (GIT-14):
//! another branch, or a new one with the typed name.
use crate::{
    files::{FilePanel, note},
    theme::{Palette, palette},
};
use bc_engine::{Branch, Branches};
use bc_i18n::ui as t;
use gpui_kit::assets::IconName as Glyph;
use gpui_kit::component::{
    Icon, Sizable as _,
    button::{Button, ButtonVariants as _},
    h_flex,
    input::{Input, InputEvent, InputState},
    popover::Popover,
    v_flex,
};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::*;
use std::path::{Path, PathBuf};

const ROW: f32 = 28.;

#[derive(Default)]
pub(crate) struct Picker {
    open: bool,
    /// Where agents work. Set by the window each time it draws the panel.
    pub(crate) at_work: Vec<PathBuf>,
    search: Option<(Entity<InputState>, Subscription)>,
    known: Option<Branches>,
    chosen: usize,
    scroll: UniformListScrollHandle,
    switching: bool,
    problem: Option<String>,
}

/// A row of the list.
#[derive(Clone, Debug, PartialEq, Eq)]
enum Choice {
    Go(Branch),
    Create(String),
}

/// The branches whose name contains what was typed, and a new one when none
/// has exactly that name.
fn choices(known: &Branches, typed: &str) -> Vec<Choice> {
    let typed = typed.trim();
    let wanted = typed.to_lowercase();
    let mut found: Vec<_> = known
        .list
        .iter()
        .filter(|branch| branch.name.to_lowercase().contains(&wanted))
        .cloned()
        .map(Choice::Go)
        .collect();
    let exact = |choice: &Choice| matches!(choice, Choice::Go(branch) if branch.name == typed);
    // The exact name first, for Enter.
    if let Some(at) = found.iter().position(exact) {
        let choice = found.remove(at);
        found.insert(0, choice);
    } else if !typed.is_empty() {
        found.push(Choice::Create(typed.to_owned()));
    }
    found
}

/// Whether someone works in the repository that begins `up` folders above
/// `root`.
fn taken(root: &Path, up: usize, at_work: &[PathBuf]) -> bool {
    let top = root.ancestors().nth(up).unwrap_or(root);
    at_work
        .iter()
        .any(|folder| folder.starts_with(top) || top.starts_with(folder))
}

impl FilePanel {
    fn set_branches_open(&mut self, open: bool, window: &mut Window, cx: &mut Context<Self>) {
        if self.branches.open == open {
            return;
        }
        self.branches.open = open;
        self.branches.problem = None;
        cx.notify();
        if !open {
            self.branches.search = None;
            return;
        }
        let search = cx.new(|cx| InputState::new(window, cx).placeholder(t::branch_search()));
        let events = cx.subscribe_in(&search, window, |this, _, event: &InputEvent, _, cx| {
            match event {
                InputEvent::Change => {
                    this.branches.chosen = 0;
                    this.branches.problem = None;
                }
                InputEvent::PressEnter { .. } => {
                    let chosen = this.branches.chosen;
                    if let Some(choice) = this.branch_choices(cx).into_iter().nth(chosen) {
                        this.take_branch(choice, cx);
                    }
                }
                _ => {}
            }
            cx.notify();
        });
        self.branches.search = Some((search, events));
        self.branches.chosen = 0;
        self.read_branches(cx);
    }

    fn read_branches(&mut self, cx: &mut Context<Self>) {
        let request = self.engine.branches(self.root.clone());
        self.spawn(cx, async move |this, cx| {
            let result = request.await;
            let _ = this.update(cx, |this, cx| {
                match result {
                    Ok(found) => this.branches.known = Some(found.unwrap_or_default()),
                    Err(error) => this.branches.problem = Some(format!("{error:#}")),
                }
                cx.notify();
            });
        });
    }

    fn branch_choices(&self, cx: &App) -> Vec<Choice> {
        let picker = &self.branches;
        let (Some(known), Some((search, _))) = (&picker.known, &picker.search) else {
            return Vec::new();
        };
        choices(known, &search.read(cx).value())
    }

    /// An agent must not find other files in the middle of its work.
    pub(crate) fn branch_taken(&self) -> bool {
        let up = self.branches.known.as_ref().map_or(0, |known| known.up);
        taken(&self.root, up, &self.branches.at_work)
    }

    fn take_branch(&mut self, choice: Choice, cx: &mut Context<Self>) {
        if self.branches.switching || self.branch_taken() {
            return;
        }
        let root = self.root.clone();
        let request = match choice {
            Choice::Go(branch) => {
                let known = self.branches.known.as_ref();
                if branch.remote.is_none()
                    && known.is_some_and(|known| known.current.as_ref() == Some(&branch.name))
                {
                    self.branches.open = false;
                    self.branches.search = None;
                    cx.notify();
                    return;
                }
                self.engine.switch_branch(root, branch)
            }
            Choice::Create(name) => self.engine.create_branch(root, name),
        };
        self.branches.switching = true;
        self.branches.problem = None;
        self.spawn(cx, async move |this, cx| {
            let result = request.await;
            let _ = this.update(cx, |this, cx| {
                this.branches.switching = false;
                match result {
                    Ok(()) => {
                        this.branches.open = false;
                        this.branches.search = None;
                    }
                    Err(error) => this.branches.problem = Some(format!("{error:#}")),
                }
                // Also the open file: its unsaved text stays, with a question
                // when the branch has another one.
                this.refresh(cx);
                this.watch_changes(cx);
                cx.notify();
            });
        });
        cx.notify();
    }

    fn branch_key(&mut self, e: &KeyDownEvent, cx: &mut Context<Self>) {
        let count = self.branch_choices(cx).len();
        let at = self.branches.chosen;
        self.branches.chosen = match e.keystroke.key.as_str() {
            "up" => at.saturating_sub(1),
            "down" => (at + 1).min(count.saturating_sub(1)),
            _ => return,
        };
        let chosen = self.branches.chosen;
        self.branches
            .scroll
            .scroll_to_item(chosen, ScrollStrategy::Center);
        cx.stop_propagation();
        cx.notify();
    }

    pub(crate) fn branch_button(&self, cx: &Context<Self>) -> Option<impl IntoElement + use<>> {
        if !self.repository {
            return None;
        }
        let p = palette(cx);
        let label = self.branch.clone();
        let label = label.unwrap_or_else(|| t::branch_detached().to_owned());
        let view = cx.entity().downgrade();
        let trigger = Button::new("branch")
            .ghost()
            .xsmall()
            .tooltip(t::branch_change())
            .child(
                h_flex()
                    .max_w(px((self.width * 0.45).min(260.)))
                    .gap_1()
                    .text_xs()
                    .text_color(p.text_muted)
                    .child(Icon::new(Glyph::GitBranch).xsmall())
                    .child(div().min_w_0().truncate().child(label)),
            );
        Some(
            Popover::new("branches")
                .anchor(Anchor::TopRight)
                .open(self.branches.open)
                .when_some(self.branches.search.as_ref(), |s, (search, _)| {
                    s.track_focus(&search.focus_handle(cx))
                })
                .on_open_change(cx.listener(|this, open: &bool, window, cx| {
                    this.set_branches_open(*open, window, cx);
                }))
                .trigger(trigger)
                .content(move |_, _, cx| match view.upgrade() {
                    Some(panel) => {
                        let view = view.clone();
                        let p = palette(cx).clone();
                        panel.read(cx).branch_menu(view, &p, cx)
                    }
                    None => div().into_any_element(),
                }),
        )
    }

    fn branch_menu(&self, view: WeakEntity<Self>, p: &Palette, cx: &App) -> AnyElement {
        let picker = &self.branches;
        let choices = self.branch_choices(cx);
        let taken = self.branch_taken();
        let keys = view.clone();
        let rows = choices.len();
        let list = move |range: std::ops::Range<usize>, _: &mut Window, cx: &mut App| {
            let Some(panel) = view.upgrade() else {
                return Vec::new();
            };
            let (panel, p) = (panel.read(cx), palette(cx));
            range
                .filter_map(|ix| choices.get(ix).map(|choice| (ix, choice)))
                .map(|(ix, choice)| panel.branch_row(ix, choice, taken, view.clone(), p))
                .collect()
        };
        v_flex()
            .w(px(300.))
            .gap_1p5()
            .capture_key_down(move |event, _, cx| {
                let _ = keys.update(cx, |this, cx| this.branch_key(event, cx));
            })
            .children(picker.search.as_ref().map(|(search, _)| {
                Input::new(search)
                    .small()
                    .prefix(Icon::new(Glyph::Search).xsmall())
            }))
            .when(taken, |s| {
                s.child(
                    div()
                        .px_2()
                        .py_1p5()
                        .rounded(px(6.))
                        .bg(p.warning_surface)
                        .text_xs()
                        .text_color(p.warning_foreground)
                        .child(t::branch_at_work()),
                )
            })
            .children(picker.problem.as_ref().map(|problem| {
                div()
                    .id("branch-problem")
                    .max_h(px(180.))
                    .overflow_y_scroll()
                    .px_2()
                    .py_1p5()
                    .rounded(px(6.))
                    .bg(p.control)
                    .text_xs()
                    .text_color(p.error_foreground)
                    .child(problem.clone())
            }))
            .map(|s| match (&picker.known, rows) {
                _ if picker.switching => s.child(note(t::branch_switching(), p)),
                (None, _) => s.child(note(t::loading(), p)),
                (Some(_), 0) => s.child(note(t::branch_none(), p)),
                _ => s.child(
                    uniform_list("branch-list", rows, list)
                        .track_scroll(&picker.scroll)
                        .h(px((rows as f32 * ROW).min(10. * ROW))),
                ),
            })
            .into_any_element()
    }

    fn branch_row(
        &self,
        ix: usize,
        choice: &Choice,
        taken: bool,
        view: WeakEntity<Self>,
        p: &Palette,
    ) -> AnyElement {
        let current = self.branches.known.as_ref().and_then(|k| k.current.clone());
        let (icon, name, aside, here) = match choice {
            Choice::Go(branch) => (
                Glyph::GitBranch,
                branch.name.clone(),
                branch.remote.clone(),
                branch.remote.is_none() && current.as_ref() == Some(&branch.name),
            ),
            Choice::Create(name) => (
                Glyph::GitBranchPlus,
                t::branch_create(name),
                current.map(t::branch_create_from),
                false,
            ),
        };
        let choice = choice.clone();
        h_flex()
            .id(("branch", ix))
            .w_full()
            .h(px(ROW))
            .px_2()
            .gap_1p5()
            .rounded(px(6.))
            .text_sm()
            .text_color(if taken { p.text_muted } else { p.text })
            .when(ix == self.branches.chosen, |s| s.bg(p.row_hover))
            .when(!taken, |s| {
                s.cursor_pointer()
                    .hover(|s| s.bg(p.row_hover))
                    .on_click(move |_, _, cx| {
                        let choice = choice.clone();
                        let _ = view.update(cx, |this, cx| this.take_branch(choice, cx));
                    })
            })
            .child(Icon::new(icon).xsmall().text_color(p.text_muted))
            .child(div().min_w_0().truncate().child(name))
            .children(aside.map(|aside| {
                div()
                    .flex_shrink_0()
                    .text_xs()
                    .text_color(p.text_muted)
                    .child(aside)
            }))
            .child(div().flex_1())
            .when(here, |s| {
                s.child(Icon::new(Glyph::Check).xsmall().text_color(p.accent))
            })
            .into_any_element()
    }

    /// The list as after a click on the branch, with `typed` in it (visual
    /// test).
    #[cfg(feature = "visual-test")]
    pub(crate) fn open_branches(
        &mut self,
        typed: &str,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.set_branches_open(true, window, cx);
        if let Some((search, _)) = &self.branches.search {
            search.update(cx, |state, cx| {
                state.set_value(typed.to_owned(), window, cx)
            });
        }
    }

    /// Whether the list is open and read, and the problem in it (visual test).
    #[cfg(feature = "visual-test")]
    pub(crate) fn branches_state(&self) -> (bool, bool, Option<String>) {
        let picker = &self.branches;
        let ready = picker.known.is_some() && !picker.switching;
        (picker.open, ready, picker.problem.clone())
    }
}

#[cfg(test)]
mod tests {
    use super::{Choice, choices, taken};
    use bc_engine::{Branch, Branches};
    use std::path::{Path, PathBuf};

    #[test]
    fn a_typed_name_finds_or_creates() {
        let branch = |name: &str| Branch {
            name: name.into(),
            remote: None,
        };
        let known = Branches {
            list: ["main-old", "Feature/main", "main"].map(branch).into(),
            ..Default::default()
        };
        let go = |name| Choice::Go(branch(name));
        assert_eq!(choices(&known, "").len(), 3);
        assert_eq!(
            choices(&known, " main "),
            [go("main"), go("main-old"), go("Feature/main")]
        );
        assert_eq!(
            choices(&known, "feature"),
            [go("Feature/main"), Choice::Create("feature".into())]
        );
        assert_eq!(choices(&known, "x"), [Choice::Create("x".into())]);
    }

    #[test]
    fn an_agent_anywhere_in_the_repository_counts() {
        let work = |folder: &str| [PathBuf::from(folder)];
        let root = Path::new("/code/shop/web");
        assert!(taken(root, 0, &work("/code/shop/web")));
        assert!(!taken(root, 0, &work("/code/shop/api")));
        assert!(taken(root, 1, &work("/code/shop/api")));
        assert!(!taken(root, 1, &work("/code/other")));
        assert!(!taken(root, 1, &[]));
    }
}
