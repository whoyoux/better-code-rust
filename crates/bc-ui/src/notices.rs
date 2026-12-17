//! System notifications (THR-23): the agent has finished or waits for the
//! user, while the window is not active. They name the provider, and the chat
//! only when the user allows it. A click opens the chat.
use super::*;
use crate::identity::agent_label;
use gpui_kit::component::WindowExt as _;
use std::sync::Arc;

/// Stores the choice in the configuration folder.
pub type SaveNotifications = Arc<dyn Fn(Notifications) -> Result<(), String> + Send + Sync>;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Notifications {
    pub enabled: bool,
    /// Show the title of the chat, which is often the user's own message.
    pub chat_titles: bool,
}

impl Default for Notifications {
    fn default() -> Self {
        Self {
            enabled: true,
            chat_titles: false,
        }
    }
}

#[derive(Default)]
pub(crate) struct Notices {
    pub(crate) settings: Notifications,
    save: Option<SaveNotifications>,
    /// Why the last change was not saved.
    pub(crate) problem: Option<String>,
    /// The user works in another window.
    pub(crate) away: bool,
    /// Tags of the ones not taken back yet, one for a chat.
    pub(crate) shown: HashSet<String>,
}

impl Notices {
    pub(crate) fn new(settings: Notifications, save: Option<SaveNotifications>) -> Self {
        Self {
            settings,
            save,
            ..Self::default()
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum News {
    Finished,
    Failed,
    Waiting,
}

impl News {
    /// `busy` is the chat before the event.
    pub(crate) fn of(event: &Event, busy: bool) -> Option<Self> {
        match event {
            Event::PermissionRequested(..) | Event::QuestionAsked(..) => Some(Self::Waiting),
            Event::Finished(_, AgentOutcome::Completed) => Some(Self::Finished),
            Event::Finished(_, AgentOutcome::Failed) => Some(Self::Failed),
            Event::Disconnected(_) if busy => Some(Self::Failed),
            _ => None,
        }
    }

    fn title(self, agent: &str) -> String {
        match self {
            Self::Finished => t::notice_finished(agent),
            Self::Failed => t::notice_failed(agent),
            Self::Waiting => t::notice_waiting(agent),
        }
    }
}

fn tag(thread: ThreadId) -> String {
    format!("{:032x}", thread.0)
}

fn thread(tag: &str) -> Option<ThreadId> {
    u128::from_str_radix(tag, 16).ok().map(ThreadId)
}

/// Opens the chat of a clicked notification, also one left by an earlier run.
pub(crate) fn listen(window: &Window, cx: &mut Context<Workspace>) {
    let (view, window) = (cx.weak_entity(), window.window_handle());
    cx.on_system_notification_response(move |response, cx| {
        let _ = window.update(cx, |_, window, cx| {
            window.activate_window();
            let _ = view.update(cx, |this, cx| {
                this.open_notice(&response.tag, window, cx);
            });
        });
    });
}

impl Workspace {
    pub(crate) fn announce(&mut self, key: usize, news: News, cx: &mut Context<Self>) {
        if !self.notices.away || !self.notices.settings.enabled {
            return;
        }
        let Some(chat) = self.chats.iter().find(|chat| chat.key == key) else {
            return;
        };
        // The next message goes to the agent by itself.
        if news == News::Finished && chat.queue_live() {
            return;
        }
        let body = if self.notices.settings.chat_titles {
            chat.title()
        } else {
            t::notice_hidden().into()
        };
        let tag = tag(chat.thread);
        cx.show_system_notification(SystemNotification {
            tag: tag.clone().into(),
            title: news.title(agent_label(chat.profile.name)).into(),
            body: body.into(),
            actions: Vec::new(),
        });
        self.notices.shown.insert(tag);
    }

    /// Back in the window, the user sees everything there.
    pub(crate) fn follow_activity(&mut self, active: bool, cx: &mut Context<Self>) {
        self.notices.away = !active;
        if active {
            for tag in self.notices.shown.drain() {
                cx.dismiss_system_notification(&tag).detach();
            }
        }
    }

    pub(crate) fn open_notice(&mut self, tag: &str, window: &mut Window, cx: &mut Context<Self>) {
        // A question about unsaved work comes first.
        if window.has_active_dialog(cx) {
            return;
        }
        let Some(index) =
            thread(tag).and_then(|thread| self.chats.iter().position(|c| c.thread == thread))
        else {
            return;
        };
        self.jump = None;
        if index != self.active || self.settings_open || self.preview.is_some() {
            self.show(index, window, cx);
        }
        cx.notify();
    }

    pub(crate) fn set_notifications(&mut self, wanted: Notifications, cx: &mut Context<Self>) {
        let notices = &mut self.notices;
        notices.settings = wanted;
        let saved = notices.save.as_ref().map(|save| save(wanted));
        notices.problem = saved.and_then(Result::err).map(t::notifications_not_saved);
        cx.notify();
    }
}

#[cfg(test)]
mod tests {
    use super::{News, tag, thread};
    use bc_core::{AgentOutcome, RunId, ThreadId};
    use bc_engine::{Event, PermissionRequest};

    #[test]
    fn tells_about_the_end_and_questions_only() {
        let run = RunId(1);
        let finished = |outcome| News::of(&Event::Finished(run, outcome), true);
        assert_eq!(finished(AgentOutcome::Completed), Some(News::Finished));
        assert_eq!(finished(AgentOutcome::Failed), Some(News::Failed));
        // The user stopped it.
        assert_eq!(finished(AgentOutcome::Cancelled), None);
        let lost = Event::Disconnected("gone".into());
        assert_eq!(News::of(&lost, true), Some(News::Failed));
        assert_eq!(News::of(&lost, false), None);
        let (request, _) = PermissionRequest::new(1, "cargo fmt".into(), Vec::new());
        let asked = Event::PermissionRequested(run, request);
        assert_eq!(News::of(&asked, true), Some(News::Waiting));
        assert_eq!(News::of(&Event::Text(run, "a".into()), true), None);
    }

    #[test]
    fn a_tag_leads_back_to_its_chat() {
        for id in [0, 7, u128::MAX] {
            assert_eq!(thread(&tag(ThreadId(id))), Some(ThreadId(id)));
        }
        assert_eq!(thread("not a chat"), None);
    }
}
