//! The question whether programs may run in a folder (THR-01b). The engine
//! refuses without an answer; here the user gets to give it.
use super::*;
use bc_i18n::ui as t;
use gpui_kit::component::{
    Sizable as _, WindowExt as _,
    button::{Button, ButtonVariants as _},
    dialog::DialogFooter,
    v_flex,
};
use std::{cell::RefCell, rc::Rc};

/// The button in the file panel of a folder not trusted yet.
pub(crate) struct AskTrust;
impl EventEmitter<AskTrust> for files::FilePanel {}

type Then = Box<dyn FnOnce(&mut Workspace, &mut Window, &mut Context<Workspace>)>;

impl Workspace {
    /// The folder of the active chat, if nothing may run in it.
    pub(crate) fn untrusted(&self) -> Option<PathBuf> {
        let folder = self.chats[self.active].project.as_ref()?;
        (!self.engine.trusted(folder)).then(|| folder.clone())
    }

    /// Does `then` once programs may run in the folder of the active chat.
    pub(crate) fn with_trust(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
        then: impl FnOnce(&mut Self, &mut Window, &mut Context<Self>) + 'static,
    ) {
        match self.untrusted() {
            Some(folder) => self.ask_trust(folder, window, cx, Box::new(then)),
            None => then(self, window, cx),
        }
    }

    fn ask_trust(
        &mut self,
        folder: PathBuf,
        window: &mut Window,
        cx: &mut Context<Self>,
        then: Then,
    ) {
        if window.has_active_dialog(cx) {
            return;
        }
        let name = folder.file_name().unwrap_or(folder.as_os_str());
        let title = t::trust_title(name.to_string_lossy());
        let path = folder.display().to_string();
        let view = cx.weak_entity();
        // The question is drawn many times and answered once.
        let then = Rc::new(RefCell::new(Some(then)));
        let agree = move |window: &mut Window, cx: &mut App| {
            let Some(then) = then.take() else { return };
            let folder = folder.clone();
            let _ = view.update(cx, |this, cx| {
                let current = this.chats[this.active].project.clone();
                this.trust(folder.clone(), cx);
                if current.as_ref() == Some(&folder) {
                    then(this, window, cx);
                }
            });
        };
        // The dialog takes Enter before a button does, whichever has the focus.
        let on_decline = cx.focus_handle();
        window.open_alert_dialog(cx, move |dialog, _, cx| {
            let (enter, click) = (agree.clone(), agree.clone());
            let declining = on_decline.clone();
            let muted = theme::palette(cx).text_muted;
            dialog
                .title(title.clone())
                .description(t::trust_text())
                .child(div().text_xs().text_color(muted).child(path.clone()))
                .on_ok(move |_, window, cx| {
                    if !declining.is_focused(window) {
                        enter(window, cx);
                    }
                    true
                })
                .footer(
                    DialogFooter::new()
                        .child(
                            // The first one has the focus.
                            Button::new("trust-agree")
                                .primary()
                                .label(t::trust_folder())
                                .on_click(move |_, window, cx| {
                                    window.close_dialog(cx);
                                    click(window, cx);
                                }),
                        )
                        .child(
                            Button::new("trust-decline")
                                .track_focus(&on_decline)
                                .label(t::trust_only_view())
                                .on_click(|_, window, cx| window.close_dialog(cx)),
                        ),
                )
        });
    }

    fn trust(&mut self, folder: PathBuf, cx: &mut Context<Self>) {
        let saved = self.engine.trust(folder.clone());
        cx.spawn(async move |this, cx| {
            if let Err(error) = saved.await {
                let _ = this.update(cx, |this, cx| {
                    this.warning = Some(t::trust_not_saved(&error));
                    cx.notify();
                });
            }
        })
        .detach();
        // What was refused before starts anew.
        self.forget_terminal(&folder);
        for chat in &mut self.chats {
            let refused = chat.session.as_ref().is_some_and(Session::closed);
            if refused && chat.project.as_ref() == Some(&folder) {
                chat.reset_connection();
            }
        }
        if let Some(panel) = &self.files {
            panel.update(cx, |panel, cx| {
                if panel.root == folder {
                    panel.refresh(cx);
                    panel.sync_hints(cx);
                }
            });
        }
        self.find_cut(folder, cx);
        cx.notify();
    }
}

impl files::FilePanel {
    /// Says that the folder can only be viewed.
    pub(crate) fn untrusted_note(&self, cx: &Context<Self>) -> Option<AnyElement> {
        if self.trusted() {
            return None;
        }
        let p = theme::palette(cx);
        let note = v_flex()
            .flex_shrink_0()
            .items_start()
            .gap_2()
            .px_3()
            .py_2()
            .border_b_1()
            .border_color(p.border)
            .text_xs()
            .text_color(p.text_muted)
            .child(t::trust_note())
            .child(
                Button::new("trust-ask")
                    .xsmall()
                    .label(t::trust_ask())
                    .on_click(cx.listener(|_, _, _, cx| cx.emit(AskTrust))),
            );
        Some(note.into_any_element())
    }
}
