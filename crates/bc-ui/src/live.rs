//! Settings and themes follow their files (SET-03). What is broken is listed
//! in Settings → Appearance and above the conversation, and the last good
//! colors stay.
use super::*;
use crate::theme::{self, Reloaded};
use futures::StreamExt;
use std::time::Duration;

/// An editor can save in several steps, so a change is read once it is quiet.
const QUIET: Duration = Duration::from_millis(250);
/// A file that never rests is read all the same.
const ROUNDS: usize = 8;

#[derive(Default)]
pub(crate) struct Live {
    /// A change came while the files were being read or saved.
    again: bool,
    /// What the warning above the conversation says about the files.
    problem: Option<String>,
    _watch: Option<Task<()>>,
}

impl Workspace {
    pub(crate) fn follow_settings(
        &mut self,
        problem: Option<String>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.settings.live.problem = problem;
        let Some(watching) = self.settings.themes.as_ref().and_then(|t| t.watch()) else {
            return;
        };
        let watch = cx.spawn_in(window, async move |this, cx| {
            // Whole, or the guard would not come along.
            let mut watching = watching;
            let watching = &mut watching;
            while watching.changes.next().await.is_some() {
                for _ in 0..ROUNDS {
                    cx.background_executor().timer(QUIET).await;
                    let mut more = false;
                    while let Ok(()) = watching.changes.try_recv() {
                        more = true;
                    }
                    if !more {
                        break;
                    }
                }
                let read = this.update_in(cx, |this, window, cx| this.read_settings(window, cx));
                if read.is_err() {
                    return;
                }
            }
        });
        self.settings.live._watch = Some(watch);
    }

    /// Reads `settings.json` and the theme files again.
    pub(crate) fn read_settings(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(files) = self.settings.themes.clone() else {
            return;
        };
        if self.settings.theme_task.is_some() {
            // A choice being saved would be undone by what is read now.
            self.settings.live.again = true;
            return;
        }
        let current = theme::store(cx).clone();
        self.settings.theme_task = Some(cx.spawn_in(window, async move |this, cx| {
            let found = cx
                .background_spawn(async move { files.reload(current) })
                .await;
            let _ = this.update_in(cx, |this, window, cx| {
                this.settings.theme_task = None;
                this.apply_settings(found, window, cx);
                this.settings_freed(cx);
            });
        }));
        cx.notify();
    }

    /// Once the files are free: reads the change that came meanwhile.
    pub(crate) fn settings_freed(&mut self, cx: &mut Context<Self>) {
        if !std::mem::take(&mut self.settings.live.again) {
            return;
        }
        let (view, window) = (cx.entity(), self.window);
        cx.defer(move |cx| {
            let _ = window.update(cx, |_, window, cx| {
                view.update(cx, |this, cx| this.read_settings(window, cx));
            });
        });
    }

    fn apply_settings(&mut self, found: Reloaded, window: &mut Window, cx: &mut Context<Self>) {
        theme::replace(found.themes, cx);
        if let Some(lang) = found.language
            && lang != bc_i18n::lang()
        {
            self.show_language(lang, window, cx);
        }
        if let Some(mode) = found.update_mode {
            self.follow_update_mode(mode);
        }
        let notify = &mut self.notices.settings;
        notify.enabled = found.notifications.unwrap_or(notify.enabled);
        notify.chat_titles = found.notification_titles.unwrap_or(notify.chat_titles);
        if let Some(agents) = found.agents {
            self.defaults.user = agents;
        }
        if !found.problems.is_empty() {
            self.settings.theme_loaded = None;
        }
        // Another warning keeps its place.
        let live = &mut self.settings.live;
        let before = std::mem::replace(&mut live.problem, found.problems.first().cloned());
        if self.warning.is_none() || self.warning == before {
            self.warning = live.problem.clone();
        }
        self.settings.theme_problems = found.problems;
        cx.notify();
    }
}
