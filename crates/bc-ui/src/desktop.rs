//! The shortcut on the Windows desktop (DSK-03o): one question after the
//! installation and a switch in Settings → General.
use super::*;
use bc_i18n::ui as t;
use gpui_kit::component::{
    WindowExt as _,
    button::{Button, ButtonVariants as _},
    dialog::DialogFooter,
};
use std::sync::Arc;

/// The calls are short and may run on the UI thread.
pub trait DesktopShortcut: Send + Sync {
    fn exists(&self) -> bool;
    fn set(&self, wanted: bool) -> Result<(), String>;
    /// The question must not come back.
    fn answered(&self) -> Result<(), String>;
}

pub struct DesktopOffer {
    pub shortcut: Arc<dyn DesktopShortcut>,
    /// Ask in the first window.
    pub ask: bool,
}

#[derive(Default)]
pub(crate) struct DesktopUi {
    /// `None` where there is no such shortcut.
    pub(crate) shortcut: Option<Arc<dyn DesktopShortcut>>,
    /// Why the last change failed.
    pub(crate) notice: Option<String>,
}

impl Workspace {
    pub(crate) fn set_desktop_shortcut(&mut self, wanted: bool, cx: &mut Context<Self>) {
        let ui = &mut self.settings.desktop;
        if let Some(shortcut) = &ui.shortcut {
            ui.notice = shortcut.set(wanted).err().map(t::desktop_shortcut_failed);
        }
        cx.notify();
    }

    /// Closing the question in any way is an answer.
    fn answer_desktop_shortcut(&mut self, wanted: bool, cx: &mut Context<Self>) {
        let Some(shortcut) = self.settings.desktop.shortcut.clone() else {
            return;
        };
        let unsaved = shortcut.answered().err().map(t::desktop_answer_not_saved);
        if wanted {
            self.set_desktop_shortcut(true, cx);
        }
        // Settings are not open, so say it above the conversation.
        if let Some(problem) = self.settings.desktop.notice.clone().or(unsaved) {
            self.warning = Some(problem);
        }
        cx.notify();
    }

    pub(crate) fn ask_desktop_shortcut(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let workspace = cx.entity();
        let answer = move |wanted: bool, cx: &mut App| {
            workspace.update(cx, |this, cx| this.answer_desktop_shortcut(wanted, cx));
        };
        // The dialog takes Enter before a button does, whichever has the focus.
        let on_decline = cx.focus_handle();
        window.open_alert_dialog(cx, move |dialog, _, _| {
            let (enter, escape) = (answer.clone(), answer.clone());
            let (add, decline) = (answer.clone(), answer.clone());
            let declining = on_decline.clone();
            dialog
                .title(t::desktop_shortcut_question())
                .description(t::desktop_shortcut_later())
                .on_ok(move |_, window, cx| {
                    enter(!declining.is_focused(window), cx);
                    true
                })
                .on_cancel(move |_, _, cx| {
                    escape(false, cx);
                    true
                })
                .footer(
                    DialogFooter::new()
                        .child(
                            // The first one has the focus.
                            Button::new("desktop-add")
                                .primary()
                                .label(t::desktop_shortcut_add())
                                .on_click(move |_, window, cx| {
                                    window.close_dialog(cx);
                                    add(true, cx);
                                }),
                        )
                        .child(
                            Button::new("desktop-decline")
                                .track_focus(&on_decline)
                                .label(t::desktop_shortcut_decline())
                                .on_click(move |_, window, cx| {
                                    window.close_dialog(cx);
                                    decline(false, cx);
                                }),
                        ),
                )
        });
    }
}
