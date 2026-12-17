//! What the user wrote and has not sent (CMP-08) or saved to a file (GIT-11b)
//! survives the end of the program, also a sudden one.
use super::*;
use crate::{editor::Shown, files::FilePanel};
use bc_engine::{Draft, FileView, UnsavedFile, store::now};
use std::time::Duration;

/// At most this much typing is lost.
const DELAY: Duration = Duration::from_millis(500);
/// A whole file is written each time.
const FILE_DELAY: Duration = Duration::from_secs(1);

/// Drafts as the database has them.
#[derive(Default)]
pub(super) struct Drafts {
    kept: HashMap<ThreadId, Draft>,
    task: Option<Task<()>>,
}

impl Drafts {
    pub fn new(saved: &[Draft]) -> Self {
        Self {
            kept: saved.iter().map(|d| (d.thread, d.clone())).collect(),
            task: None,
        }
    }
}

/// What to write so that the database has `current` instead of `kept`.
fn changes(kept: &HashMap<ThreadId, Draft>, current: &HashMap<ThreadId, Draft>) -> Vec<Draft> {
    let same = |a: &Draft, b: &Draft| {
        (&a.text, &a.attachments, &a.project, &a.profile)
            == (&b.text, &b.attachments, &b.project, &b.profile)
    };
    let gone = kept
        .values()
        .filter(|draft| !current.contains_key(&draft.thread))
        .map(|draft| Draft {
            text: String::new(),
            attachments: Vec::new(),
            ..draft.clone()
        });
    let new = current
        .values()
        .filter(|draft| kept.get(&draft.thread).is_none_or(|old| !same(old, draft)));
    gone.chain(new.cloned()).collect()
}

impl Chat {
    /// A message begun in a chat without turns, from an earlier run.
    pub(super) fn begun(key: usize, draft: Draft, profile: Profile, cx: &mut App) -> Self {
        let mut chat = Self::new(key, profile, cx);
        chat.thread = draft.thread;
        chat.project = draft.project.clone();
        chat.take_draft(draft);
        chat
    }

    pub(super) fn take_draft(&mut self, draft: Draft) {
        self.draft = draft.text;
        self.tray.list = draft.attachments;
    }

    /// Something waits in the composer of a chat that is not open.
    pub(super) fn has_draft(&self) -> bool {
        !self.draft.trim().is_empty() || !self.tray.empty()
    }
}

impl Workspace {
    fn drafts_now(&self, cx: &App) -> HashMap<ThreadId, Draft> {
        let chats = self.chats.iter().enumerate();
        chats
            .map(|(i, chat)| Draft {
                thread: chat.thread,
                profile: chat.profile.name.to_owned(),
                project: chat.project.clone(),
                text: if i == self.active {
                    self.input.read(cx).value().to_string()
                } else {
                    chat.draft.clone()
                },
                attachments: chat.tray.list.clone(),
                updated_at: now(),
            })
            .filter(|draft| !draft.empty())
            .map(|draft| (draft.thread, draft))
            .collect()
    }

    /// Call after any change of a message that is not sent.
    pub(super) fn draft_changed(&mut self, cx: &mut Context<Self>) {
        if self.drafts.task.is_some() {
            return;
        }
        self.drafts.task = Some(cx.spawn(async move |this, cx| {
            cx.background_executor().timer(DELAY).await;
            let _ = this.update(cx, |this, cx| {
                this.drafts.task = None;
                this.keep_drafts(cx);
            });
        }));
    }

    /// Writes what changed. The store accepts it before this returns.
    pub(super) fn keep_drafts(&mut self, cx: &App) {
        let current = self.drafts_now(cx);
        let changes = changes(&self.drafts.kept, &current);
        if !changes.is_empty() {
            drop(self.engine.keep_drafts(changes));
            self.drafts.kept = current;
        }
    }

    /// The draft of an archived chat stays with it.
    pub(super) fn leave_draft(&mut self, thread: ThreadId, cx: &App) {
        self.keep_drafts(cx);
        self.drafts.kept.remove(&thread);
    }

    /// Opens the file whose text was not saved when the program ended.
    pub(super) fn recover(
        &mut self,
        unsaved: Vec<UnsavedFile>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(UnsavedFile { root, path, .. }) = unsaved.last().cloned() else {
            return;
        };
        cx.set_global(Recovered(unsaved));
        let known = self
            .chats
            .iter()
            .rposition(|chat| self.chat_folder(chat).as_ref() == Some(&root));
        if let Some(index) = known {
            self.show(index, window, cx);
        } else {
            if !self.blank(cx) {
                self.push_chat(self.default_profile(), cx);
                self.show(self.chats.len() - 1, window, cx);
            }
            self.chats[self.active].project = Some(root);
        }
        self.files_open = true;
        self.sync_files(cx);
        if let Some(panel) = &self.files {
            panel.update(cx, |panel, cx| panel.show_file(path, None, cx));
        }
    }
}

/// Texts of an earlier run, until their files are opened.
struct Recovered(Vec<UnsavedFile>);
impl Global for Recovered {}

/// The copy of the open file's text in the database.
#[derive(Default)]
pub(crate) struct KeptText {
    visible: Option<PathBuf>,
    /// The path it is kept under.
    path: Option<String>,
    task: Option<Task<()>>,
}

impl FilePanel {
    /// Call after any change of the text or of the file it comes from.
    fn publish_buffer(&mut self, cx: &App) {
        let current = self
            .document
            .as_ref()
            .filter(|d| d.outside.is_none())
            .and_then(|d| {
                let (text, _, _) = d.open()?.unsaved_text(cx)?;
                Some((self.root.join(&d.path), text))
            });
        if let Some(old) = self
            .kept
            .visible
            .take()
            .filter(|old| current.as_ref().is_none_or(|(p, _)| p != old))
        {
            self.engine.buffers.update(old, None);
        }
        if let Some((path, text)) = current {
            self.engine.buffers.update(path.clone(), Some(text));
            self.kept.visible = Some(path);
        }
    }

    pub(crate) fn text_changed(&mut self, cx: &mut Context<Self>) {
        self.publish_buffer(cx);
        if self.kept.task.is_some() {
            return;
        }
        self.kept.task = Some(cx.spawn(async move |this, cx| {
            cx.background_executor().timer(FILE_DELAY).await;
            let _ = this.update(cx, |this, cx| {
                this.kept.task = None;
                this.keep_text(cx);
            });
        }));
    }

    /// Keeps the text that is not saved, or forgets the one that now is.
    pub(crate) fn keep_text(&mut self, cx: &App) {
        self.publish_buffer(cx);
        let document = self.document.as_ref().filter(|d| d.outside.is_none());
        let unsaved = document.and_then(|document| {
            let (text, format, revision) = document.open()?.unsaved_text(cx)?;
            Some(UnsavedFile {
                root: self.root.clone(),
                path: document.path.clone(),
                text,
                format,
                revision,
                updated_at: now(),
            })
        });
        let path = unsaved.as_ref().map(|file| file.path.clone());
        if let Some(old) = self
            .kept
            .path
            .take()
            .filter(|old| Some(old) != path.as_ref())
        {
            drop(self.engine.forget_unsaved(self.root.clone(), old));
        }
        if let Some(file) = unsaved {
            drop(self.engine.keep_unsaved(file));
        }
        self.kept.path = path;
    }

    /// The text an earlier run kept for the file that is being opened.
    fn recovered(&self, cx: &App) -> Option<usize> {
        let document = self.document.as_ref()?;
        if document.outside.is_some() || document.open().is_some() {
            return None;
        }
        let kept = &cx.try_global::<Recovered>()?.0;
        kept.iter()
            .position(|file| file.root == self.root && file.path == document.path)
    }

    pub(crate) fn recoverable(&self, cx: &App) -> bool {
        self.recovered(cx).is_some()
    }

    /// Puts the kept text back over the file as it is now. A file that changed
    /// meanwhile is a conflict, like any other change under unsaved text.
    /// Returns the view when there is nothing to put back.
    pub(crate) fn restore(
        &mut self,
        view: FileView,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Option<FileView> {
        let Some(at) = self.recovered(cx) else {
            return Some(view);
        };
        let file = cx.global_mut::<Recovered>().0.remove(at);
        self.kept.path = Some(file.path.clone());
        let view = match view {
            FileView::Image(mut image) => {
                image.source.take().map_or(FileView::Binary, FileView::Text)
            }
            view => view,
        };
        if matches!(&view, FileView::Text(disk) if disk.text == file.text) {
            // Saved just before the end.
            self.text_changed(cx);
            return Some(view);
        }
        let open = crate::editor::reopen(file, &view, window, cx);
        if let Some(document) = &mut self.document {
            document.preview = None;
            document.shown = Shown::Open(Box::new(open));
        }
        self.opened(window, cx);
        None
    }
}

#[cfg(test)]
mod tests {
    use super::{Draft, HashMap, ThreadId, changes};

    #[test]
    fn only_drafts_that_changed_are_written() {
        let draft = |id: u128, text: &str| {
            let draft = Draft {
                thread: ThreadId(id),
                profile: "Codex".into(),
                project: None,
                text: text.into(),
                attachments: Vec::new(),
                updated_at: 0,
            };
            (draft.thread, draft)
        };
        let kept = HashMap::from([draft(1, "same"), draft(2, "old"), draft(3, "sent")]);
        let current = HashMap::from([draft(1, "same"), draft(2, "new"), draft(4, "first")]);
        let mut written: Vec<_> = changes(&kept, &current)
            .into_iter()
            .map(|d| (d.thread.0, d.text))
            .collect();
        written.sort();
        let expected = [(2, "new"), (3, ""), (4, "first")];
        assert_eq!(written, expected.map(|(id, text)| (id, text.to_owned())));
    }
}
