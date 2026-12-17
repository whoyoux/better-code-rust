//! Messages waiting for the end of the answer (CMP-07), above the composer.
//! The engine owns the queue; a chat keeps its newest snapshot.
use super::*;
use crate::theme::{Palette, palette};
use bc_core::RunId;
use bc_engine::{Attachment, PauseReason, Queue, QueueReply, QueuedMessage};
use bc_i18n::ui as t;
use gpui_kit::{
    assets::IconName as Glyph,
    component::{
        Disableable as _, Icon, Sizable as _,
        button::{Button, ButtonVariants as _},
        h_flex,
        input::Textarea,
        tooltip::Tooltip,
        v_flex,
    },
    prelude::FluentBuilder as _,
};

#[derive(Default)]
pub(super) struct ChatQueue {
    pub known: Queue,
    /// Messages on their way to the database.
    pub adding: usize,
    /// Resume was clicked and the engine has not confirmed it yet.
    pub resuming: bool,
    pub note: Option<String>,
    pub edit: Option<Edit>,
}

pub(super) struct Edit {
    pub id: RunId,
    pub input: Entity<TextareaState>,
    pub attachments: Vec<Attachment>,
    original: QueuedMessage,
    _submit: Subscription,
}

impl Edit {
    fn unchanged(&self, cx: &App) -> bool {
        self.input.read(cx).value().trim() == self.original.text
            && self.attachments == self.original.attachments
    }
}

impl ChatQueue {
    /// Replies and events can arrive in any order; the newest snapshot wins.
    pub fn update(&mut self, queue: Queue, cx: &App) {
        if queue.revision < self.known.revision {
            return;
        }
        self.known = queue;
        if self.known.paused.is_none() || self.known.messages.is_empty() {
            self.resuming = false;
        }
        // Sent while open but not changed: nothing to keep.
        if self
            .edit
            .as_ref()
            .is_some_and(|edit| !self.has(edit.id) && edit.unchanged(cx))
        {
            self.edit = None;
        }
    }

    fn has(&self, id: RunId) -> bool {
        self.known.messages.iter().any(|m| m.id == id)
    }

    fn empty(&self) -> bool {
        self.known.messages.is_empty() && self.adding == 0
    }
}

impl Chat {
    /// A new message waits its turn instead of going straight to the agent.
    pub(super) fn queues(&self) -> bool {
        self.busy() || !self.queue.empty()
    }

    /// The queue will go on without the user.
    pub(super) fn queue_live(&self) -> bool {
        self.queue.adding > 0
            || self.queue.resuming
            || (self.connected() && self.queue.known.live())
    }

    /// Messages that wait for the user, for the mark in the sidebar.
    pub(super) fn held(&self) -> Option<(usize, PauseReason)> {
        let reason = self.queue_paused().filter(|_| !self.queue.resuming)?;
        Some((self.queue.known.messages.len(), reason))
    }

    /// Why the waiting messages are not sent. Without a session nothing is.
    fn queue_paused(&self) -> Option<PauseReason> {
        let known = &self.queue.known;
        if known.messages.is_empty() {
            return None;
        }
        known
            .paused
            .or((!self.connected()).then_some(PauseReason::Disconnected))
    }
}

/// A paused queue in the sidebar: how many messages wait, and `hint` on hover.
pub(super) fn held_mark(
    id: impl Into<ElementId>,
    count: usize,
    hint: String,
    p: &Palette,
) -> impl IntoElement {
    h_flex()
        .id(id)
        .flex_shrink_0()
        .gap_1()
        .text_xs()
        .font_weight(FontWeight::NORMAL)
        .text_color(p.warning_foreground)
        .child(
            Icon::new(Glyph::Pause)
                .xsmall()
                .text_color(p.warning_foreground),
        )
        .child(count.to_string())
        .tooltip(move |window, cx| Tooltip::new(hint.clone()).build(window, cx))
}

impl Workspace {
    pub(super) fn enqueue(
        &mut self,
        text: String,
        attachments: Vec<Attachment>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let chat = &mut self.chats[self.active];
        chat.queue.adding += 1;
        chat.queue.note = None;
        let request = self
            .engine
            .enqueue(chat.thread, text.clone(), attachments.clone());
        let key = chat.key;
        cx.spawn_in(window, async move |this, cx| {
            let result = request.await;
            let _ = this.update_in(cx, |this, window, cx| {
                let Some(chat) = this.chats.iter_mut().find(|c| c.key == key) else {
                    return;
                };
                chat.queue.adding -= 1;
                let failed = match result {
                    Ok(QueueReply { accepted, queue }) => {
                        chat.queue.update(queue, cx);
                        if let Some(session) = &chat.session {
                            session.check_queue();
                        }
                        (!accepted).then(|| t::chat_not_saved_yet().to_owned())
                    }
                    Err(error) => Some(format!("{error:#}")),
                };
                if let Some(reason) = failed {
                    chat.queue.note = Some(t::not_queued(&reason));
                    this.give_back(key, text, attachments, window, cx);
                }
                cx.notify();
            });
        })
        .detach();
        cx.notify();
    }

    /// Reads the queue again, e.g. after the session ended.
    pub(super) fn reload_queue(&mut self, key: usize, cx: &mut Context<Self>) {
        let Some(chat) = self.chats.iter().find(|c| c.key == key) else {
            return;
        };
        let request = self.engine.queue(chat.thread);
        cx.spawn(async move |this, cx| {
            let Ok(queue) = request.await else { return };
            let _ = this.update(cx, |this, cx| {
                if let Some(chat) = this.chats.iter_mut().find(|c| c.key == key) {
                    chat.queue.update(queue, cx);
                    cx.notify();
                }
            });
        })
        .detach();
    }

    pub(super) fn resume_queue(&mut self, cx: &mut Context<Self>) {
        let chat = &self.chats[self.active];
        if chat.queue.known.messages.is_empty()
            || chat.queue.resuming
            || !self.provider_enabled(chat.profile.name)
        {
            return;
        }
        self.preview = None;
        self.open_menu = None;
        self.connect(cx);
        let chat = &mut self.chats[self.active];
        if chat.session.is_none() {
            return;
        }
        chat.queue.note = None;
        match chat.session.as_ref().map(Session::resume_queue) {
            Some(Err(error)) => chat.queue.note = Some(format!("{error:#}")),
            _ => chat.queue.resuming = true,
        }
        cx.notify();
    }

    /// Takes the engine's answer to a change of one message.
    fn changed(
        &mut self,
        request: impl Future<Output = gpui_kit::Result<QueueReply>> + 'static,
        edited: Option<RunId>,
        cx: &mut Context<Self>,
    ) {
        let key = self.chats[self.active].key;
        cx.spawn(async move |this, cx| {
            let result = request.await;
            let _ = this.update(cx, |this, cx| {
                let Some(chat) = this.chats.iter_mut().find(|c| c.key == key) else {
                    return;
                };
                match result {
                    Ok(reply) => {
                        chat.queue.update(reply.queue, cx);
                        if reply.accepted {
                            chat.queue.note = None;
                            if edited.is_some() && chat.queue.edit.as_ref().map(|e| e.id) == edited
                            {
                                chat.queue.edit = None;
                            }
                        } else if edited.is_none() {
                            // A refused edit stays open and says so itself.
                            chat.queue.note = Some(t::already_sent().into());
                        }
                    }
                    Err(error) => chat.queue.note = Some(t::queue_not_saved(&error)),
                }
                cx.notify();
            });
        })
        .detach();
    }

    pub(super) fn remove_queued(&mut self, id: RunId, cx: &mut Context<Self>) {
        let request = self
            .engine
            .remove_queued(self.chats[self.active].thread, id);
        self.changed(request, None, cx);
    }

    pub(super) fn edit_queued(
        &mut self,
        message: &QueuedMessage,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let (id, text) = (message.id, message.text.clone());
        let input = cx.new(|cx| {
            TextareaState::new(window, cx)
                .auto_grow(1, 6)
                .submit_on_enter(true)
        });
        input.update(cx, |s, cx| {
            s.set_value(text.clone(), window, cx);
            s.focus(window, cx);
        });
        let submit = cx.subscribe_in(&input, window, |this, _, event: &InputEvent, _, cx| {
            if let InputEvent::PressEnter { .. } = event {
                this.save_queued(cx);
            }
            cx.notify();
        });
        self.chats[self.active].queue.edit = Some(Edit {
            id,
            input,
            attachments: message.attachments.clone(),
            original: message.clone(),
            _submit: submit,
        });
        cx.notify();
    }

    pub(super) fn save_queued(&mut self, cx: &mut Context<Self>) {
        let chat = &mut self.chats[self.active];
        let Some(edit) = &chat.queue.edit else { return };
        let (id, text) = (edit.id, edit.input.read(cx).value().trim().to_owned());
        if (text.is_empty() && edit.attachments.is_empty()) || !chat.queue.has(id) {
            return;
        }
        if let Some(count) = bc_engine::attachments::too_long(&text) {
            let max = bc_engine::attachments::MAX_MESSAGE_CHARS;
            chat.queue.note = Some(t::message_too_long(count, max));
            cx.notify();
            return;
        }
        if edit.unchanged(cx) {
            chat.queue.edit = None;
            cx.notify();
            return;
        }
        let message = QueuedMessage {
            id,
            text,
            attachments: edit.attachments.clone(),
        };
        let request = self.engine.edit_queued(chat.thread, message);
        self.changed(request, Some(id), cx);
    }

    /// The waiting messages, above the composer.
    pub(super) fn queue_card(&self, cx: &Context<Self>) -> Option<AnyElement> {
        let p = palette(cx).clone();
        let chat = &self.chats[self.active];
        let queue = &chat.queue;
        let messages = &queue.known.messages;
        if messages.is_empty() && queue.note.is_none() && queue.edit.is_none() {
            return None;
        }
        let paused = chat.queue_paused();
        let header = h_flex()
            .w_full()
            .min_h(px(24.))
            .gap_2()
            .pl_3()
            .pr_2()
            .text_xs()
            .child(
                Icon::new(Glyph::Clock3)
                    .xsmall()
                    .text_color(if paused.is_some() {
                        p.warning_foreground
                    } else {
                        p.text_muted
                    }),
            )
            .child(
                div()
                    .flex_shrink_0()
                    .font_weight(FontWeight::MEDIUM)
                    .text_color(p.text)
                    .child(t::queue_count(messages.len())),
            )
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .truncate()
                    .text_color(if paused.is_some() {
                        p.warning_foreground
                    } else {
                        p.text_muted
                    })
                    .child(match paused {
                        Some(_) if queue.resuming => t::resuming().to_owned(),
                        Some(reason) => t::queue_paused(reason),
                        None => t::queue_next().into(),
                    }),
            )
            .when(paused.is_some(), |s| {
                s.child(
                    Button::new("resume-queue")
                        .outline()
                        .xsmall()
                        .label(t::resume())
                        .disabled(queue.resuming || !self.provider_enabled(chat.profile.name))
                        .on_click(cx.listener(|this, _, _, cx| this.resume_queue(cx))),
                )
            });
        let orphan = queue.edit.as_ref().filter(|edit| !queue.has(edit.id));
        Some(
            div()
                .w_full()
                .flex_shrink_0()
                .max_w(px(view::COLUMN))
                .px_6()
                .pb_2()
                .child(
                    v_flex()
                        .w_full()
                        .gap_1()
                        .py_2()
                        .rounded(px(12.))
                        .border_1()
                        .border_color(if paused.is_some() {
                            p.warning.opacity(0.35)
                        } else {
                            p.border
                        })
                        .bg(p.card)
                        .when(!messages.is_empty(), |s| s.child(header))
                        .when(!messages.is_empty(), |s| {
                            s.child(
                                v_flex()
                                    .id("queued")
                                    .w_full()
                                    .max_h(px(168.))
                                    .overflow_y_scroll()
                                    .children(
                                        messages
                                            .iter()
                                            .enumerate()
                                            .map(|(i, m)| self.queued_row(i, m, cx)),
                                    ),
                            )
                        })
                        .children(orphan.map(|edit| self.edit_box(edit, true, cx)))
                        .when_some(queue.note.clone(), |s, note| {
                            s.child(
                                h_flex()
                                    .w_full()
                                    .gap_2()
                                    .pl_3()
                                    .pr_2()
                                    .text_xs()
                                    .text_color(p.error_foreground)
                                    .child(div().flex_1().min_w_0().child(note))
                                    .child(
                                        Button::new("close-queue-note")
                                            .ghost()
                                            .xsmall()
                                            .icon(Icon::new(Glyph::X))
                                            .tooltip(t::close())
                                            .on_click(cx.listener(|this, _, _, cx| {
                                                this.chats[this.active].queue.note = None;
                                                cx.notify();
                                            })),
                                    ),
                            )
                        }),
                )
                .into_any_element(),
        )
    }

    fn queued_row(&self, i: usize, message: &QueuedMessage, cx: &Context<Self>) -> AnyElement {
        let p = palette(cx);
        let edit = self.chats[self.active].queue.edit.as_ref();
        if let Some(edit) = edit.filter(|edit| edit.id == message.id) {
            return self.edit_box(edit, false, cx);
        }
        let id = message.id;
        let editable = message.clone();
        // One line is enough to recognize it; the editor shows all of it.
        let line: String = message.text.chars().take(300).collect();
        let mut line = line.split_whitespace().collect::<Vec<_>>().join(" ");
        let attached = message.attachments.len();
        let names = message.attachments.iter().take(20).map(|a| a.name.as_str());
        let names = names.collect::<Vec<_>>().join(", ");
        if line.is_empty() {
            line.clone_from(&names);
        }
        h_flex()
            .id(("queued", i))
            .w_full()
            .flex_shrink_0()
            .min_h(px(28.))
            .gap_2()
            .pl_3()
            .pr_2()
            .text_sm()
            .hover(|s| s.bg(p.row_hover))
            .child(
                div()
                    .w(px(16.))
                    .flex_shrink_0()
                    .text_xs()
                    .text_color(p.secondary_label)
                    .child(format!("{}", i + 1)),
            )
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .truncate()
                    .text_color(p.text)
                    .child(line),
            )
            .when(attached > 0, |s| {
                s.child(
                    h_flex()
                        .id(("queued-attachments", i))
                        .flex_shrink_0()
                        .gap_1()
                        .text_xs()
                        .text_color(p.text_muted)
                        .child(Icon::new(Glyph::Paperclip).xsmall())
                        .child(attached.to_string())
                        .tooltip(move |window, cx| Tooltip::new(names.clone()).build(window, cx)),
                )
            })
            .child(
                Button::new(("edit-queued", i))
                    .ghost()
                    .xsmall()
                    .icon(Icon::new(Glyph::SquarePen))
                    .tooltip(t::edit())
                    .on_click(
                        cx.listener(move |this, _, w, cx| this.edit_queued(&editable, w, cx)),
                    ),
            )
            .child(
                Button::new(("remove-queued", i))
                    .ghost()
                    .xsmall()
                    .icon(Icon::new(Glyph::Trash))
                    .tooltip(t::remove_from_queue())
                    .on_click(cx.listener(move |this, _, _, cx| this.remove_queued(id, cx))),
            )
            .into_any_element()
    }

    /// `late`: the message left the queue while it was being edited.
    fn edit_box(&self, edit: &Edit, late: bool, cx: &Context<Self>) -> AnyElement {
        let p = palette(cx);
        let blank = edit.input.read(cx).value().trim().is_empty() && edit.attachments.is_empty();
        v_flex()
            .w_full()
            .flex_shrink_0()
            .px_2()
            .py_1()
            .gap_1()
            .child(
                div()
                    .w_full()
                    .rounded(px(8.))
                    .border_1()
                    .border_color(p.input)
                    .text_sm()
                    .child(Textarea::new(&edit.input).appearance(false)),
            )
            .when(!edit.attachments.is_empty(), |s| {
                s.child(
                    h_flex()
                        .id("edited-attachments")
                        .w_full()
                        .max_h(px(104.))
                        .overflow_y_scroll()
                        .flex_wrap()
                        .gap_1p5()
                        .children(edit.attachments.iter().enumerate().map(|(i, attachment)| {
                            attachments::tile(&self.engine, ("edited", i), attachment, p).child(
                                Button::new(("detach-edited", i))
                                    .ghost()
                                    .xsmall()
                                    .icon(Icon::new(Glyph::X))
                                    .tooltip(t::remove_attachment())
                                    .on_click(cx.listener(move |this, _, _, cx| {
                                        let queue = &mut this.chats[this.active].queue;
                                        if let Some(edit) = &mut queue.edit
                                            && i < edit.attachments.len()
                                        {
                                            edit.attachments.remove(i);
                                        }
                                        cx.notify();
                                    })),
                            )
                        })),
                )
            })
            .child(
                h_flex()
                    .w_full()
                    .gap_1()
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .text_xs()
                            .text_color(p.warning_foreground)
                            .when(late, |s| s.child(t::edit_not_saved(t::already_sent()))),
                    )
                    .child(
                        Button::new("cancel-queued")
                            .ghost()
                            .xsmall()
                            .label(if late {
                                t::discard_change()
                            } else {
                                t::cancel()
                            })
                            .on_click(cx.listener(|this, _, _, cx| {
                                this.chats[this.active].queue.edit = None;
                                cx.notify();
                            })),
                    )
                    .child(if late {
                        Button::new("reuse-queued")
                            .outline()
                            .xsmall()
                            .label(t::move_to_composer())
                            .on_click(cx.listener(|this, _, w, cx| {
                                let chat = &mut this.chats[this.active];
                                let key = chat.key;
                                if let Some(edit) = chat.queue.edit.take() {
                                    let text = edit.input.read(cx).value().to_string();
                                    this.give_back(key, text, edit.attachments, w, cx);
                                }
                                cx.notify();
                            }))
                    } else {
                        Button::new("save-queued")
                            .outline()
                            .xsmall()
                            .label(t::save())
                            .disabled(blank)
                            .on_click(cx.listener(|this, _, _, cx| this.save_queued(cx)))
                    }),
            )
            .into_any_element()
    }
}
