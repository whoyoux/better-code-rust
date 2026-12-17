//! Files and images of a message (CMP-04): added by pasting, dropping or
//! choosing, shown above the text until they are sent.
use super::*;
use crate::theme::Palette;
use bc_engine::{Attachment, Source, attachments};
use bc_i18n::ui as t;
use gpui_kit::{
    assets::IconName as Glyph,
    component::{
        Disableable as _, Icon, Sizable as _,
        button::{Button, ButtonVariants as _},
        h_flex,
        tooltip::Tooltip,
        v_flex,
    },
    prelude::FluentBuilder as _,
};
use std::sync::atomic::{AtomicUsize, Ordering};

/// The attachments of the next message.
pub(super) struct Tray {
    /// Stays with the draft when another chat takes it over.
    id: usize,
    pub list: Vec<Attachment>,
    /// Files still being read and copied.
    pub adding: usize,
    /// Why something was not attached or sent.
    pub note: Option<String>,
}

impl Default for Tray {
    fn default() -> Self {
        static NEXT: AtomicUsize = AtomicUsize::new(0);
        Self {
            id: NEXT.fetch_add(1, Ordering::Relaxed),
            list: Vec::new(),
            adding: 0,
            note: None,
        }
    }
}

impl Tray {
    pub fn empty(&self) -> bool {
        self.list.is_empty() && self.adding == 0
    }

    /// Adds what is not there yet, within the limits of one message.
    fn add(&mut self, attachment: Attachment) -> Result<(), String> {
        if self.list.iter().any(|a| a.source == attachment.source) {
            return Ok(());
        }
        self.list.push(attachment);
        attachments::check(&self.list).map_err(|error| {
            self.list.pop();
            format!("{error:#}")
        })
    }

    /// Puts back what could not be sent, before anything added since.
    fn put_back(&mut self, mut returned: Vec<Attachment>) {
        self.list
            .retain(|a| returned.iter().all(|r| r.source != a.source));
        returned.append(&mut self.list);
        self.list = returned;
    }
}

/// Several files can fail at once; the first reasons say enough.
fn summary(mut errors: Vec<String>) -> Option<String> {
    errors.dedup();
    let more = errors.len().saturating_sub(3);
    errors.truncate(3);
    if more > 0 {
        errors.push(t::more_errors(more));
    }
    (!errors.is_empty()).then(|| errors.join("\n"))
}

enum Added {
    File(PathBuf),
    Image(Vec<u8>),
}

impl Workspace {
    /// `true` when the clipboard held files or an image instead of text.
    pub(super) fn paste(&mut self, item: &ClipboardItem, cx: &mut Context<Self>) -> bool {
        let mut files = Vec::new();
        let mut images = Vec::new();
        let mut text = false;
        for entry in item.entries() {
            match entry {
                ClipboardEntry::ExternalPaths(paths) => {
                    files.extend(paths.paths().iter().cloned().map(Added::File));
                }
                ClipboardEntry::Image(image) => images.push(Added::Image(image.bytes().to_vec())),
                ClipboardEntry::String(_) => text = true,
            }
        }
        // Copied files also carry their paths as text, and text copied from
        // an office program also its picture.
        let added = match (files.is_empty(), text) {
            (false, _) => files,
            (true, false) => images,
            (true, true) => return false,
        };
        if added.is_empty() {
            return false;
        }
        self.attach(added, cx);
        true
    }

    pub(super) fn attach_files(&mut self, paths: &[PathBuf], cx: &mut Context<Self>) {
        self.attach(paths.iter().cloned().map(Added::File).collect(), cx);
    }

    pub(super) fn choose_files(&mut self, cx: &mut Context<Self>) {
        let picked = cx.prompt_for_paths(PathPromptOptions {
            files: true,
            directories: false,
            multiple: true,
            prompt: Some(t::attach().into()),
        });
        cx.spawn(async move |this, cx| {
            if let Ok(Ok(Some(paths))) = picked.await {
                let _ = this.update(cx, |this, cx| this.attach_files(&paths, cx));
            }
        })
        .detach();
    }

    /// The chat that has the tray now.
    fn tray(&mut self, id: usize) -> Option<(&'static str, &mut Tray)> {
        let chat = self.chats.iter_mut().find(|chat| chat.tray.id == id)?;
        Some((chat.profile.name, &mut chat.tray))
    }

    /// One after another, so they keep the user's order.
    fn attach(&mut self, added: Vec<Added>, cx: &mut Context<Self>) {
        let tray = &mut self.chats[self.active].tray;
        tray.adding += added.len();
        tray.note = None;
        let id = tray.id;
        cx.spawn(async move |this, cx| {
            let mut errors = Vec::new();
            for item in added {
                let Ok(request) = this.update(cx, |this, _| match item {
                    Added::File(path) => this.engine.attach_file(path),
                    Added::Image(bytes) => this.engine.attach_image(bytes),
                }) else {
                    return;
                };
                let result = request.await;
                let shown = this.update(cx, |this, cx| {
                    let images = this.images_accepted.clone();
                    let (profile, tray) = this.tray(id)?;
                    tray.adding -= 1;
                    let result = match result {
                        Ok(image) if image.is_image() && images.get(profile) == Some(&false) => {
                            Err(t::no_images(identity::agent_label(profile)))
                        }
                        Ok(attachment) => tray.add(attachment),
                        Err(error) => Err(error.to_string()),
                    };
                    if let Err(error) = result {
                        errors.push(error);
                        tray.note = summary(errors.clone());
                    }
                    this.draft_changed(cx);
                    cx.notify();
                    Some(())
                });
                // The chat was closed.
                if !matches!(shown, Ok(Some(()))) {
                    return;
                }
            }
        })
        .detach();
        cx.notify();
    }

    /// The engine could not send an attachment: the message goes back to the
    /// composer or, from the queue, stays first in it.
    pub(super) fn not_sent(
        &mut self,
        key: usize,
        run: Option<bc_core::RunId>,
        reason: String,
        cx: &mut Context<Self>,
    ) {
        let Some(chat) = self.chats.iter_mut().find(|chat| chat.key == key) else {
            return;
        };
        let Some(session) = chat.session.as_mut() else {
            return;
        };
        if !session.apply(&Event::NotSent(run, reason.clone())) {
            return;
        }
        if run.is_none() {
            chat.queue.resuming = false;
            chat.queue.note = Some(reason);
            return;
        }
        let Some(turn) = chat.turns.pop() else {
            return;
        };
        chat.fresh_on_send = turn.fresh_session;
        let at = chat.turns.len();
        chat.scroll.update(cx, |s, cx| {
            s.splice(at..at + 1, 0, cx);
        });
        chat.tray.note = Some(reason);
        let window = self.window;
        cx.spawn(async move |this, cx| {
            let _ = window.update(cx, |_, window, cx| {
                this.update(cx, |this, cx| {
                    this.give_back(key, turn.question, turn.attachments, window, cx);
                    cx.notify();
                })
            });
        })
        .detach();
    }

    /// The whole text of the composer becomes a file of the same message.
    pub(super) fn attach_draft(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let text = self.input.read(cx).value().to_string();
        let request = self.engine.attach_text(text.clone());
        let tray = &mut self.chats[self.active].tray;
        tray.adding += 1;
        tray.note = None;
        let id = tray.id;
        cx.spawn_in(window, async move |this, cx| {
            let result = request.await;
            let _ = this.update_in(cx, |this, window, cx| {
                let Some((_, tray)) = this.tray(id) else {
                    return;
                };
                tray.adding -= 1;
                let added = result
                    .map_err(|error| format!("{error:#}"))
                    .and_then(|file| tray.add(file));
                // The text stays until the file has it, also one changed since.
                match added {
                    Err(error) => tray.note = Some(error),
                    Ok(()) if this.chats[this.active].tray.id == id => {
                        if this.input.read(cx).value().as_ref() == text {
                            this.input.update(cx, |s, cx| {
                                s.set_value("", window, cx);
                                s.focus(window, cx);
                            });
                        }
                    }
                    Ok(()) => {
                        if let Some(chat) = this.chats.iter_mut().find(|c| c.tray.id == id)
                            && chat.draft == text
                        {
                            chat.draft.clear();
                        }
                    }
                }
                this.draft_changed(cx);
                cx.notify();
            });
        })
        .detach();
        cx.notify();
    }

    /// Says why a long message cannot be sent, and offers a way out.
    pub(super) fn too_long_view(&self, p: &Palette, cx: &Context<Self>) -> Option<AnyElement> {
        let count = attachments::too_long(&self.input.read(cx).value())?;
        Some(
            h_flex()
                .w_full()
                .px_3()
                .pt_3()
                .gap_2()
                .text_xs()
                .child(
                    div()
                        .flex_1()
                        .min_w_0()
                        .text_color(p.warning_foreground)
                        .child(t::message_too_long(count, attachments::MAX_MESSAGE_CHARS)),
                )
                .child(
                    Button::new("attach-text")
                        .outline()
                        .xsmall()
                        .label(t::attach_as_file())
                        .disabled(self.chats[self.active].tray.adding > 0)
                        .on_click(cx.listener(|this, _, window, cx| this.attach_draft(window, cx))),
                )
                .into_any_element(),
        )
    }

    /// Puts a message that could not be sent in front of the chat's draft.
    pub(super) fn give_back(
        &mut self,
        key: usize,
        text: String,
        attachments: Vec<Attachment>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(index) = self.chats.iter().position(|c| c.key == key) else {
            return;
        };
        self.chats[index].tray.put_back(attachments);
        self.draft_changed(cx);
        let join = |draft: &str| match (text.trim().is_empty(), draft.trim().is_empty()) {
            (true, _) => draft.to_owned(),
            (false, true) => text.clone(),
            (false, false) => format!("{text}\n\n{draft}"),
        };
        if index == self.active {
            let draft = join(&self.input.read(cx).value());
            self.input.update(cx, |s, cx| {
                s.set_value(draft, window, cx);
                s.focus(window, cx);
            });
        } else {
            let chat = &mut self.chats[index];
            chat.draft = join(&chat.draft);
        }
    }

    /// Above the text of the composer.
    pub(super) fn tray_view(&self, p: &Palette, cx: &Context<Self>) -> Option<AnyElement> {
        let tray = &self.chats[self.active].tray;
        if tray.empty() && tray.note.is_none() {
            return None;
        }
        Some(
            v_flex()
                .w_full()
                .px_3()
                .pt_3()
                .gap_2()
                .when(!tray.empty(), |s| {
                    s.child(
                        h_flex()
                            .id("attachments")
                            .w_full()
                            .max_h(px(156.))
                            .overflow_y_scroll()
                            .flex_wrap()
                            .gap_1p5()
                            .children(tray.list.iter().enumerate().map(|(i, attachment)| {
                                tile(&self.engine, ("attachment", i), attachment, p).child(
                                    Button::new(("detach", i))
                                        .ghost()
                                        .xsmall()
                                        .icon(Icon::new(Glyph::X))
                                        .tooltip(t::remove_attachment())
                                        .on_click(cx.listener(move |this, _, _, cx| {
                                            let tray = &mut this.chats[this.active].tray;
                                            if i < tray.list.len() {
                                                tray.list.remove(i);
                                                tray.note = None;
                                                this.draft_changed(cx);
                                            }
                                            cx.notify();
                                        })),
                                )
                            }))
                            .when(tray.adding > 0, |s| {
                                s.child(
                                    div()
                                        .px_2()
                                        .text_xs()
                                        .text_color(p.text_muted)
                                        .child(t::attaching(tray.adding)),
                                )
                            }),
                    )
                })
                .when_some(tray.note.clone(), |s, note| {
                    s.child(
                        h_flex()
                            .w_full()
                            .items_start()
                            .gap_2()
                            .text_xs()
                            .text_color(p.error_foreground)
                            .child(div().flex_1().min_w_0().child(note))
                            .child(
                                Button::new("close-attachment-note")
                                    .ghost()
                                    .xsmall()
                                    .icon(Icon::new(Glyph::X))
                                    .tooltip(t::close())
                                    .on_click(cx.listener(|this, _, _, cx| {
                                        this.chats[this.active].tray.note = None;
                                        cx.notify();
                                    })),
                            ),
                    )
                })
                .into_any_element(),
        )
    }
}

pub(super) fn size_label(bytes: u64) -> String {
    const UNITS: [&str; 4] = ["B", "KB", "MB", "GB"];
    let mut unit = 0;
    let mut value = bytes as f64;
    while value >= 1023.5 && unit + 1 < UNITS.len() {
        value /= 1024.;
        unit += 1;
    }
    let digits = usize::from(unit > 0 && value < 9.95);
    let number = format!("{value:.digits$}");
    format!("{} {}", usage::decimal(&number), UNITS[unit])
}

/// What exactly is shared: the full path, or that the image was copied.
fn hint(attachment: &Attachment) -> String {
    match &attachment.source {
        Source::File(path) => path.display().to_string(),
        Source::Image { .. } => attachment.name.clone(),
    }
}

fn picture(engine: &EngineHandle, attachment: &Attachment, side: f32, p: &Palette) -> AnyElement {
    let color = p.text_muted;
    let icon = move |glyph| {
        div()
            .size_full()
            .flex()
            .items_center()
            .justify_center()
            .child(Icon::new(glyph).small().text_color(color))
            .into_any_element()
    };
    div()
        .size(px(side))
        .flex_shrink_0()
        .rounded(px(6.))
        .overflow_hidden()
        .bg(p.control_hover)
        .child(match engine.thumbnail(attachment) {
            Some(path) => img(path)
                .size_full()
                .rounded(px(6.))
                .object_fit(ObjectFit::Cover)
                .with_fallback(move || icon(Glyph::Image))
                .into_any_element(),
            None => icon(Glyph::FileText),
        })
        .into_any_element()
}

/// Picture, name and size in a frame.
pub(super) fn tile(
    engine: &EngineHandle,
    id: impl Into<ElementId>,
    attachment: &Attachment,
    p: &Palette,
) -> Stateful<Div> {
    let hint = hint(attachment);
    h_flex()
        .id(id)
        .flex_shrink_0()
        .max_w(px(240.))
        .gap_2()
        .p_1()
        .pr_2()
        .rounded(px(10.))
        .border_1()
        .border_color(p.border)
        .bg(p.canvas)
        .child(picture(engine, attachment, 36., p))
        .child(
            v_flex()
                .min_w_0()
                .text_xs()
                .child(
                    div()
                        .truncate()
                        .text_color(p.text)
                        .child(attachment.name.clone()),
                )
                .child(
                    div()
                        .text_color(p.text_muted)
                        .child(size_label(attachment.size)),
                ),
        )
        .tooltip(move |window, cx| Tooltip::new(hint.clone()).build(window, cx))
}

/// The attachments of a sent message, above its text.
pub(super) fn sent(
    engine: &EngineHandle,
    turn: usize,
    attachments: &[Attachment],
    p: &Palette,
) -> Option<AnyElement> {
    if attachments.is_empty() {
        return None;
    }
    let id = |i: usize| ("sent-attachment", turn * attachments::MAX_ATTACHMENTS + i);
    Some(
        h_flex()
            .max_w(relative(0.8))
            .flex_wrap()
            .justify_end()
            .gap_1p5()
            .children(attachments.iter().enumerate().map(|(i, attachment)| {
                if attachment.is_image() {
                    let hint = hint(attachment);
                    div()
                        .id(id(i))
                        .child(picture(engine, attachment, 112., p))
                        .tooltip(move |window, cx| Tooltip::new(hint.clone()).build(window, cx))
                } else {
                    tile(engine, id(i), attachment, p)
                }
            }))
            .into_any_element(),
    )
}

#[cfg(test)]
mod tests {
    // Not the glob: it brings in GPUI's own `test`.
    use super::{Attachment, Source, Tray, attachments, size_label, summary};

    fn file(name: &str) -> Attachment {
        Attachment {
            name: name.into(),
            size: 1,
            source: Source::File(name.into()),
        }
    }

    #[test]
    fn a_tray_takes_each_file_once_up_to_the_limit() {
        let mut tray = Tray::default();
        for i in 0..attachments::MAX_ATTACHMENTS {
            tray.add(file(&i.to_string())).unwrap();
        }
        assert!(tray.add(file("0")).is_ok(), "already there");
        assert!(tray.add(file("one more")).is_err());
        assert_eq!(tray.list.len(), attachments::MAX_ATTACHMENTS);
    }

    #[test]
    fn returned_attachments_come_first_and_only_once() {
        let mut tray = Tray::default();
        tray.add(file("b")).unwrap();
        tray.add(file("c")).unwrap();
        tray.put_back(vec![file("a"), file("b")]);
        assert_eq!(tray.list, [file("a"), file("b"), file("c")]);
    }

    #[test]
    fn sizes_are_short() {
        assert_eq!(size_label(0), "0 B");
        assert_eq!(size_label(1023), "1023 B");
        assert_eq!(size_label(1536), "1.5 KB");
        assert_eq!(size_label(10 * 1024 * 1024), "10 MB");
        assert_eq!(size_label(1024 * 1024 - 1), "1.0 MB");
    }

    #[test]
    fn many_errors_are_cut_short() {
        assert_eq!(summary(Vec::new()), None);
        let errors = (0..5).map(|i| format!("e{i}")).collect();
        let text = summary(errors).unwrap();
        assert_eq!(text.lines().count(), 4);
    }
}
