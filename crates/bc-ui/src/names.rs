//! The user's own names of chats and the ones pinned to the top of the list
//! (THR-14b). Both stay when the chat goes on.
use super::*;
use crate::files::menu::hinted;
use gpui_kit::component::{
    ActiveTheme as _, Sizable as _,
    input::{Escape, Input},
    menu::PopupMenu,
};

const LONGEST: usize = 200;

/// The name being typed in the list.
pub(super) struct Renaming {
    key: usize,
    input: Entity<InputState>,
    _events: Subscription,
}

/// One line without control characters; `None` gives the title back.
fn clean(typed: &str) -> Option<String> {
    let line: String = typed
        .chars()
        .map(|c| if c.is_control() { ' ' } else { c })
        .collect();
    let name: String = line.trim().chars().take(LONGEST).collect();
    (!name.is_empty()).then(|| name.trim_end().to_owned())
}

fn shortcuts() -> (&'static str, &'static str) {
    if cfg!(target_os = "macos") {
        ("⇧⌘R", "⇧⌘P")
    } else {
        ("Ctrl+Shift+R", "Ctrl+Shift+P")
    }
}

impl Workspace {
    /// Opens the name of the chat for typing, in its row of the list.
    pub(super) fn rename_chat(&mut self, key: usize, window: &mut Window, cx: &mut Context<Self>) {
        let Some(chat) = self.chats.iter().find(|c| c.key == key && c.started()) else {
            return;
        };
        let title = chat.title();
        if chat.pinned.is_none() {
            self.collapsed.remove(&chat.project);
        }
        let end = title.len();
        let input = cx.new(|cx| InputState::new(window, cx).default_value(title));
        let events = cx.subscribe_in(&input, window, move |this, _, event, window, cx| {
            let enter = matches!(event, InputEvent::PressEnter { .. });
            if !enter && !matches!(event, InputEvent::Blur) {
                return;
            }
            this.keep_name(cx);
            if enter {
                this.input.update(cx, |s, cx| s.focus(window, cx));
            }
        });
        input.update(cx, |s, cx| {
            s.focus(window, cx);
            s.set_selected_range(0..end, cx);
        });
        self.renaming = Some(Renaming {
            key,
            input,
            _events: events,
        });
        cx.notify();
    }

    fn keep_name(&mut self, cx: &mut Context<Self>) {
        let Some(renaming) = self.renaming.take() else {
            return;
        };
        cx.notify();
        let name = clean(&renaming.input.read(cx).value());
        let Some(chat) = self.chats.iter_mut().find(|c| c.key == renaming.key) else {
            return;
        };
        // Left as it was: the title keeps its own life.
        if name == chat.name || name.as_ref() == Some(&chat.title()) {
            return;
        }
        let before = std::mem::replace(&mut chat.name, name.clone());
        let kept = self.engine.name_thread(chat.thread, name);
        self.after_label(renaming.key, kept, move |chat| chat.name = before, cx);
    }

    pub(super) fn pin_chat(&mut self, key: usize, cx: &mut Context<Self>) {
        let Some(chat) = self.chats.iter_mut().find(|c| c.key == key && c.started()) else {
            return;
        };
        let before = chat.pinned;
        chat.pinned = match before {
            Some(_) => None,
            None => Some(bc_engine::store::now()),
        };
        let kept = self.engine.pin_thread(chat.thread, chat.pinned);
        self.after_label(key, kept, move |chat| chat.pinned = before, cx);
        cx.notify();
    }

    /// The list shows the change at once and takes it back if it was not saved.
    fn after_label<E: std::fmt::Display + 'static>(
        &self,
        key: usize,
        kept: impl Future<Output = Result<(), E>> + 'static,
        back: impl FnOnce(&mut Chat) + 'static,
        cx: &mut Context<Self>,
    ) {
        cx.spawn(async move |this, cx| {
            let Err(error) = kept.await else { return };
            let _ = this.update(cx, |this, cx| {
                if let Some(chat) = this.chats.iter_mut().find(|c| c.key == key) {
                    back(chat);
                    chat.setting_error = Some(error.to_string());
                    cx.notify();
                }
            });
        })
        .detach();
    }

    /// The input in place of the title while its chat is being renamed.
    pub(super) fn name_input(&self, key: usize, cx: &Context<Self>) -> Option<AnyElement> {
        let renaming = self.renaming.as_ref().filter(|r| r.key == key)?;
        Some(
            div()
                .flex_1()
                .min_w_0()
                .text_color(cx.theme().foreground)
                .capture_action(cx.listener(|this, _: &Escape, window, cx| {
                    cx.stop_propagation();
                    this.renaming = None;
                    this.input.update(cx, |s, cx| s.focus(window, cx));
                    cx.notify();
                }))
                // A click in the text does not open the chat.
                .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
                .child(Input::new(&renaming.input).xsmall())
                .into_any_element(),
        )
    }

    #[cfg(feature = "visual-test")]
    pub(super) fn naming(&self) -> bool {
        self.renaming.is_some()
    }
}

/// The menu of a chat in the list.
pub(super) fn menu(
    menu: PopupMenu,
    view: &WeakEntity<Workspace>,
    key: usize,
    cx: &App,
) -> PopupMenu {
    let Some(this) = view.upgrade() else {
        return menu;
    };
    let this = this.read(cx);
    let Some(index) = this.index_of(key) else {
        return menu;
    };
    let chat = &this.chats[index];
    let (rename, pin) = shortcuts();
    let item =
        |label: &str,
         hint: &str,
         act: fn(&mut Workspace, usize, &mut Window, &mut Context<Workspace>)| {
            let view = view.clone();
            hinted(label, hint, false).on_click(move |_, window, cx| {
                let view = view.clone();
                // After the menu has given the keyboard back.
                window.defer(cx, move |window, cx| {
                    let _ = view.update(cx, |this, cx| act(this, key, window, cx));
                });
            })
        };
    let mut menu = menu.min_w(px(220.));
    if chat.started() {
        let pinned = if chat.pinned.is_some() {
            t::unpin_chat()
        } else {
            t::pin_chat()
        };
        menu = menu
            .item(item(t::rename_chat(), rename, Workspace::rename_chat))
            .item(item(pinned, pin, |this, key, _, cx| this.pin_chat(key, cx)))
            .separator();
    }
    let archive = item(t::archive_chat(), "", |this, key, window, cx| {
        if let Some(index) = this.index_of(key) {
            this.ask_close(index, window, cx);
        }
    });
    menu.item(archive.disabled(!this.can_close(index)))
}

#[cfg(test)]
mod tests {
    use super::{LONGEST, clean};

    #[test]
    fn names_are_one_short_line_and_an_empty_one_gives_the_title_back() {
        assert_eq!(
            clean("  Zażółć\n\tgęślą 🦀 ").as_deref(),
            Some("Zażółć  gęślą 🦀")
        );
        assert_eq!(clean(" \n "), None);
        assert_eq!(clean(&"ż".repeat(999)).unwrap().chars().count(), LONGEST);
    }
}
