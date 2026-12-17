//! Every way out of the folder or the application asks about a file that is
//! not saved (GIT-11). The question itself is in `editor.rs`. The one about
//! work in progress is in `closing.rs`.
use super::*;

/// The window that can hold unsaved text. Actions of the menu bar work from
/// any focus, so they look for it here.
struct Guarded(WeakEntity<Workspace>, AnyWindowHandle);
impl Global for Guarded {}

pub(crate) fn guard(view: &Entity<Workspace>, window: &mut Window, cx: &mut App) {
    cx.set_global(Guarded(view.downgrade(), window.window_handle()));
    let view = view.downgrade();
    window.on_window_should_close(cx, move |_, cx| {
        let asks = view.upgrade().is_some_and(|view| {
            let view = view.read(cx);
            view.unsaved(cx) || !view.work(cx).none()
        });
        if asks {
            leave_window(cx, |window, _| window.remove_window());
        }
        !asks
    });
}

/// Does `then` in the window once nothing is lost by it: the user agreed to
/// stop the work in progress, then saved or dropped the text. In this order,
/// as „Cancel” must find everything as it was.
pub(crate) fn leave_window(cx: &mut App, then: impl FnOnce(&mut Window, &mut App) + 'static) {
    in_window(cx, move |view, window, cx| {
        let work = view.as_ref().map(|view| view.read(cx).work(cx));
        match work.filter(|work| !work.none()) {
            Some(work) => closing::ask(&work, window, cx, |_, cx| save_first(cx, then)),
            None => save_or(view, window, cx, then),
        }
    });
}

/// Does `then` in the window once its text is saved or dropped.
pub(crate) fn save_first(cx: &mut App, then: impl FnOnce(&mut Window, &mut App) + 'static) {
    in_window(cx, move |view, window, cx| save_or(view, window, cx, then));
}

fn save_or(
    view: Option<Entity<Workspace>>,
    window: &mut Window,
    cx: &mut App,
    then: impl FnOnce(&mut Window, &mut App) + 'static,
) {
    match view {
        Some(view) if view.read(cx).unsaved(cx) => view.update(cx, |this, cx| {
            if let Some(panel) = &this.files {
                panel.update(cx, |panel, cx| panel.ask(window, cx, then));
            }
        }),
        _ => then(window, cx),
    }
}

/// Does `act` in the window with the workspace, or without it in another one.
pub(crate) fn in_window(
    cx: &mut App,
    act: impl FnOnce(Option<Entity<Workspace>>, &mut Window, &mut App) + 'static,
) {
    // The dispatch of a click or an action still holds the window.
    cx.defer(move |cx| {
        let guarded = cx.try_global::<Guarded>().map(|g| (g.0.clone(), g.1));
        let window = guarded.as_ref().map(|(_, window)| *window);
        let open = window.is_some_and(|window| cx.windows().contains(&window));
        // After a failed start another window is in its place.
        let Some(window) = window.filter(|_| open).or_else(|| cx.active_window()) else {
            return cx.quit();
        };
        let _ = window.update(cx, |_, window, cx| {
            let view = guarded
                .filter(|_| open)
                .and_then(|(view, _)| view.upgrade());
            act(view, window, cx);
        });
    });
}

impl Workspace {
    pub(crate) fn unsaved(&self, cx: &App) -> bool {
        self.files
            .as_ref()
            .is_some_and(|panel| panel.read(cx).unsaved())
    }

    /// Does `then`, which shows the folder `to`, once no text is lost by it.
    pub(crate) fn leave_files(
        &mut self,
        to: Option<&Path>,
        window: &mut Window,
        cx: &mut Context<Self>,
        then: impl FnOnce(&mut Self, &mut Window, &mut Context<Self>) + 'static,
    ) {
        match self.files.clone() {
            Some(panel)
                if panel.read(cx).unsaved() && to != Some(panel.read(cx).root.as_path()) =>
            {
                let view = cx.weak_entity();
                panel.update(cx, |panel, cx| {
                    panel.ask(window, cx, move |window, cx| {
                        let _ = view.update(cx, |this, cx| then(this, window, cx));
                    });
                });
            }
            _ => then(self, window, cx),
        }
    }

    pub(crate) fn save_file(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if let Some(panel) = &self.files {
            panel.update(cx, |panel, cx| panel.save(None, window, cx));
        }
    }

    /// Chats are found again by key: the list can change during the question.
    pub(crate) fn index_of(&self, key: usize) -> Option<usize> {
        self.chats.iter().position(|chat| chat.key == key)
    }

    pub(crate) fn ask_show(&mut self, index: usize, window: &mut Window, cx: &mut Context<Self>) {
        let key = self.chats[index].key;
        let to = self.chat_folder(&self.chats[index]);
        self.leave_files(to.as_deref(), window, cx, move |this, window, cx| {
            if let Some(index) = this.index_of(key) {
                this.show(index, window, cx);
            }
        });
    }

    pub(crate) fn ask_new_chat(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let chat = &self.chats[self.active];
        // An empty chat stays open.
        let to = if !chat.started() && self.blank(cx) {
            self.chat_folder(chat)
        } else {
            None
        };
        self.leave_files(to.as_deref(), window, cx, Self::new_chat);
    }

    pub(crate) fn ask_close(&mut self, index: usize, window: &mut Window, cx: &mut Context<Self>) {
        let key = self.chats[index].key;
        let next = if index != self.active {
            Some(self.active)
        } else if self.chats.len() == 1 {
            None
        } else {
            Some(if index > 0 { index - 1 } else { 1 })
        };
        let to = next.and_then(|next| self.chat_folder(&self.chats[next]));
        self.leave_files(to.as_deref(), window, cx, move |this, window, cx| {
            if let Some(index) = this.index_of(key) {
                this.close(index, window, cx);
            }
        });
    }

    /// A model of another agent opens another chat, maybe in another folder.
    pub(crate) fn ask_choose(
        &mut self,
        setting: Setting,
        value: String,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let other = self.preview.as_ref().filter(|_| setting == Setting::Model);
        let to = self.chat_folder(other.unwrap_or(&self.chats[self.active]));
        // The menu closes under the question and forgets what it browsed.
        let asks = self.unsaved(cx)
            && self.files.as_ref().map(|p| p.read(cx).root.as_path()) != to.as_deref();
        let preview = if asks { self.preview.take() } else { None };
        self.leave_files(to.as_deref(), window, cx, move |this, _, cx| {
            if preview.is_some() {
                this.preview = preview;
                this.open_menu = Some(setting);
            }
            this.choose(setting, value, cx);
        });
    }
}
