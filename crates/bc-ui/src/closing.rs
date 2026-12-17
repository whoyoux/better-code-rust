//! The question before work in progress ends with the application (DSK-10b).
use super::*;
use bc_i18n::ui as t;
use gpui_kit::component::{
    WindowExt as _,
    button::{Button, ButtonVariants as _},
    dialog::DialogFooter,
};
use std::{cell::RefCell, rc::Rc};

/// What closing would stop.
#[derive(Debug, Default, PartialEq, Eq)]
pub(crate) struct Work {
    /// Titles of the chats an agent works in, or is about to.
    chats: Vec<String>,
    /// Terminals with a running program.
    terminals: usize,
}

impl Work {
    pub(crate) fn none(&self) -> bool {
        *self == Self::default()
    }

    pub(crate) fn only_terminals(&self) -> bool {
        self.chats.is_empty() && self.terminals > 0
    }

    fn text(&self) -> String {
        let chats = match &self.chats[..] {
            [] => None,
            [title] => Some(t::closing_chat(title)),
            many => Some(t::closing_chats(many.len() as u64)),
        };
        let terminals = (self.terminals > 0).then(|| t::closing_terminals(self.terminals as u64));
        let parts = chats.into_iter().chain(terminals);
        let mut text = parts.collect::<Vec<_>>().join(" ");
        text.push(' ');
        text.push_str(t::closing_stops());
        text
    }
}

impl Workspace {
    pub(crate) fn work(&self, cx: &App) -> Work {
        let chats = self.chats.iter().chain(self.preview.as_ref());
        Work {
            chats: chats
                .filter(|chat| chat.working() || chat.queue_live())
                .map(Chat::title)
                .collect(),
            terminals: self.busy_terminals(cx),
        }
    }
}

/// Does `then` only when the user agrees to stop `work`.
pub(crate) fn ask(
    work: &Work,
    window: &mut Window,
    cx: &mut App,
    then: impl FnOnce(&mut Window, &mut App) + 'static,
) {
    window.activate_window();
    if window.has_active_dialog(cx) {
        return;
    }
    let text = work.text();
    // The question is drawn many times and answered once.
    let then = Rc::new(RefCell::new(Some(then)));
    let close = move |window: &mut Window, cx: &mut App| {
        if let Some(then) = then.take() {
            then(window, cx);
        }
    };
    // The dialog takes Enter before a button does, whichever has the focus.
    let on_close = cx.focus_handle();
    window.open_alert_dialog(cx, move |dialog, _, _| {
        let (enter, click) = (close.clone(), close.clone());
        let closing = on_close.clone();
        dialog
            .title(t::closing_title())
            .description(text.clone())
            .on_ok(move |_, window, cx| {
                if closing.is_focused(window) {
                    enter(window, cx);
                }
                true
            })
            .footer(
                DialogFooter::new()
                    .child(
                        // The first one has the focus: Enter stops nothing.
                        Button::new("closing-cancel")
                            .primary()
                            .label(t::cancel())
                            .on_click(|_, window, cx| window.close_dialog(cx)),
                    )
                    .child(
                        Button::new("closing-close")
                            .track_focus(&on_close)
                            .label(t::closing_anyway())
                            .on_click(move |_, window, cx| {
                                window.close_dialog(cx);
                                click(window, cx);
                            }),
                    ),
            )
    });
}

#[cfg(test)]
mod tests {
    use super::Work;

    #[test]
    fn says_what_would_stop() {
        assert!(Work::default().none());
        let work = Work {
            chats: vec!["Fix the parser".into()],
            terminals: 1,
        };
        assert!(!work.none());
        assert_eq!(
            work.text(),
            "The agent is still working in “Fix the parser”. \
             A program is running in the terminal. Closing the app stops this work."
        );
        let work = Work {
            chats: vec!["a".into(), "b".into()],
            terminals: 0,
        };
        let text = bc_i18n::with_lang(bc_i18n::Lang::Polish, || work.text());
        assert!(text.starts_with("Agenci pracują w 2 rozmowach."), "{text}");
    }
}
