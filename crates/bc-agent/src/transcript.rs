//! What the agent reports during one turn, as the engine's text and tool calls.
//! Everything from the agent is bounded here, before it is shown or stored.
use bc_i18n::agent as t;
use std::{
    collections::HashMap,
    path::{Path, PathBuf},
};

use agent_client_protocol::v1::schema::{
    ContentBlock, ContentChunk, MessageId, Meta, ToolCall as AcpToolCall, ToolCallContent,
    ToolCallStatus, ToolCallUpdate, ToolKind as AcpToolKind,
};
use bc_core::RunId;
use bc_engine::{ToolCall, ToolContent, ToolKind, ToolPatch, ToolStatus};
use serde_json::Value;

use crate::patch;

const TITLE: usize = 2_000;
const TEXT: usize = 16 * 1024;
const DIFF: usize = 64 * 1024;
pub(crate) const BLOCKS: usize = 20;
const CALLS: usize = 500;
const THOUGHT: usize = 64 * 1024;
const THOUGHTS: u32 = 500;
const ARGUMENTS: usize = 4 * 1024;
const ARGUMENT_LINES: usize = 60;
const ARGUMENT_LINE: usize = 1_000;

#[derive(Default)]
struct Entry {
    /// The call as a replay told it. Nothing is patched onto that: the engine
    /// may know more of it.
    replayed: Option<ToolCall>,
    /// The turn it was started in.
    run: Option<RunId>,
    /// What the agent told since. Only the end of the output is kept.
    told: ToolPatch,
}

impl Entry {
    fn snapshot(&self) -> ToolCall {
        self.told.clone().apply(self.replayed.as_ref())
    }

    /// Without the output streamed beside the content.
    fn proposal(&self) -> ToolCall {
        let told = ToolPatch {
            output: String::new(),
            ..self.told.clone()
        };
        told.apply(self.replayed.as_ref())
    }

    fn kind(&self) -> Option<ToolKind> {
        let replayed = self.replayed.as_ref().map(|call| call.kind);
        self.told.kind.or(replayed)
    }

    fn finished(&self) -> bool {
        let replayed = self.replayed.as_ref().map(|call| call.status);
        let status = self.told.status.or(replayed);
        status.is_some_and(ToolStatus::finished)
    }

    fn report(&self, patches: bool) -> Report {
        match patches {
            true => Report::Patch(self.told.clone()),
            false => Report::Call(self.snapshot()),
        }
    }
}

/// A tool call that started or changed.
#[derive(PartialEq)]
pub(crate) enum Report {
    /// Of the main agent.
    Call(ToolCall),
    /// Of a subagent. It may have begun before this transcript did.
    Patch(ToolPatch),
}

impl Report {
    pub(crate) fn id(&self) -> &str {
        match self {
            Self::Call(call) => &call.id,
            Self::Patch(patch) => &patch.id,
        }
    }
}

#[derive(Default)]
pub(crate) struct Transcript {
    /// The agent's working folder, to show paths relative to it.
    folders: Vec<PathBuf>,
    /// The latest turn; `None` for a subagent, whose turns are not told apart.
    run: Option<RunId>,
    /// Of a subagent: its tool calls are told as patches.
    patches: bool,
    said: String,
    /// Something happened after the last text, so the next starts a paragraph.
    interrupted: bool,
    message: Option<MessageId>,
    calls: HashMap<String, Entry>,
    /// Bytes of the block of reasoning being told; `None` when the next
    /// thought starts a new block.
    thinking: Option<usize>,
    /// Blocks of reasoning so far.
    thoughts: u32,
    thought_message: Option<MessageId>,
}

impl Transcript {
    pub(crate) fn new(cwd: &Path) -> Self {
        let mut folders = vec![cwd.to_path_buf()];
        // Agents may report the resolved path (`/private/var` on macOS).
        folders.extend(std::fs::canonicalize(cwd).ok().filter(|real| real != cwd));
        Self {
            folders,
            ..Self::default()
        }
    }

    /// A call that has not finished stays, because its result can come later
    /// and belongs to the turn that started it.
    pub(crate) fn next_turn(&mut self, run: RunId) {
        let mut calls = std::mem::take(&mut self.calls);
        calls.retain(|_, entry| !entry.finished());
        if calls.len() > CALLS {
            calls.retain(|_, entry| entry.run == self.run);
        }
        *self = Self {
            folders: std::mem::take(&mut self.folders),
            run: Some(run),
            patches: self.patches,
            calls,
            ..Self::default()
        };
    }

    /// The turn that a known tool call belongs to.
    pub(crate) fn run_of(&self, call: &str) -> Option<RunId> {
        self.calls.get(call)?.run
    }

    /// The calls of the latest turn.
    fn current(&self) -> impl Iterator<Item = &Entry> {
        self.calls.values().filter(|entry| entry.run == self.run)
    }

    /// An empty one for another agent in the same folder.
    pub(crate) fn beside(&self) -> Self {
        Self {
            folders: self.folders.clone(),
            patches: true,
            ..Self::default()
        }
    }

    /// All so far was a replay. What comes now is new, and starts numbering
    /// and paragraphs again: the engine knows what is stored before it.
    pub(crate) fn replayed(&mut self) {
        let calls = std::mem::take(&mut self.calls)
            .into_iter()
            .map(|(id, entry)| {
                let entry = Entry {
                    replayed: Some(entry.snapshot()),
                    run: entry.run,
                    told: patch_of(&id),
                };
                (id, entry)
            });
        *self = Self {
            calls: calls.collect(),
            folders: std::mem::take(&mut self.folders),
            run: self.run,
            patches: self.patches,
            ..Self::default()
        };
    }

    /// Also shows paths relative to this folder.
    pub(crate) fn also_in(&mut self, folder: &Path) {
        if !self.folders.iter().any(|known| known == folder) {
            self.folders.push(folder.to_path_buf());
        }
    }

    /// Something else happened: what is told next starts anew.
    pub(crate) fn interrupt(&mut self) {
        self.interrupted = true;
        self.thinking = None;
    }

    /// Lets go of what is finished. Numbers of blocks go on, because this is
    /// still the same conversation.
    pub(crate) fn forget(&mut self) {
        self.calls.retain(|_, entry| !entry.finished());
        // Enough to know that the next text is not the first.
        let start = self.said.ceil_char_boundary(1.min(self.said.len()));
        self.said.truncate(start);
        self.interrupt();
    }

    /// A tool call of this turn has started and not yet finished.
    pub(crate) fn tool_running(&self) -> bool {
        self.current().any(|entry| !entry.finished())
    }

    /// The text of this turn so far.
    pub(crate) fn said(&self) -> &str {
        &self.said
    }

    /// The text to append to the answer: a new message, or text after a tool,
    /// starts its own paragraph.
    pub(crate) fn text(&mut self, chunk: ContentChunk) -> Option<String> {
        let ContentBlock::Text(content) = chunk.content else {
            return None;
        };
        let mut text = content.text;
        if text.is_empty() {
            return None;
        }
        self.thinking = None;
        let new_message = matches!(
            (&self.message, &chunk.message_id),
            (Some(before), Some(now)) if before != now
        );
        if chunk.message_id.is_some() {
            self.message = chunk.message_id;
        }
        let interrupted = std::mem::take(&mut self.interrupted);
        if !self.said.is_empty() && (interrupted || new_message) {
            let breaks = self.said.len() - self.said.trim_end_matches('\n').len() + text.len()
                - text.trim_start_matches('\n').len();
            text.insert_str(0, &"\n\n"[breaks.min(2)..]);
        }
        self.said.push_str(&text);
        Some(text)
    }

    /// Reasoning the agent chose to show: the number of its block and the text
    /// to append there. Text, a new tool or a question ends a block. `None`
    /// for an empty thought, such as one the provider hides.
    pub(crate) fn thought(&mut self, chunk: ContentChunk) -> Option<(u32, String)> {
        let ContentBlock::Text(content) = chunk.content else {
            return None;
        };
        let mut text = content.text;
        let new_message = matches!(
            (&self.thought_message, &chunk.message_id),
            (Some(before), Some(now)) if before != now
        );
        let told = match self.thinking {
            Some(told) => told,
            None => {
                text = text.trim_start().to_owned();
                if text.is_empty() || self.thoughts == THOUGHTS {
                    return None;
                }
                self.thoughts += 1;
                self.interrupted = true;
                0
            }
        };
        if text.is_empty() || told > THOUGHT {
            return None;
        }
        if chunk.message_id.is_some() {
            self.thought_message = chunk.message_id;
        }
        if told > 0 && new_message {
            text.insert_str(0, "\n\n");
        }
        if told + text.len() > THOUGHT {
            text = keep_start(&text, THOUGHT - told);
            self.thinking = Some(THOUGHT + 1);
        } else {
            self.thinking = Some(told + text.len());
        }
        Some((self.thoughts - 1, text))
    }

    /// A tool call, or the whole of one sent again. `None` if nothing changed.
    /// An id from an earlier turn now names a new call.
    pub(crate) fn start(&mut self, call: AcpToolCall) -> Option<Report> {
        let id = call.tool_call_id.0.to_string();
        let content = self.content(call.content);
        let kind = kind(call.kind);
        let title = self.title(&call.title, kind);
        if self.calls.get(&id).is_some_and(|old| old.run != self.run) {
            self.calls.remove(&id);
        }
        self.change(id, true, |told| {
            told.title = Some(title);
            told.kind = Some(kind);
            told.status = Some(status(call.status));
            ToolContent::replace(told.content.get_or_insert_default(), content);
        })
    }

    pub(crate) fn update(&mut self, update: ToolCallUpdate) -> Option<Report> {
        let id = update.tool_call_id.0.to_string();
        self.apply(id, true, update)
    }

    /// Takes what a permission request adds to its tool call. Returns the
    /// title and content to ask about, and the changed call if it is already in
    /// the transcript.
    pub(crate) fn asked(
        &mut self,
        update: ToolCallUpdate,
    ) -> (Option<String>, Vec<ToolContent>, Option<Report>) {
        self.interrupted = true;
        self.thinking = None;
        let id = update.tool_call_id.0.to_string();
        let kind = self.kind(&id, update.fields.kind);
        let title = update.fields.title.as_deref();
        let title = title.map(|title| self.title(title, kind));
        let known = self.calls.contains_key(&id);
        let content = update.fields.content.clone();
        let changed = if known {
            self.apply(id.clone(), false, update)
        } else {
            None
        };
        let (known_title, content) = match self.calls.get(&id) {
            Some(entry) => {
                let call = entry.proposal();
                (Some(call.title), call.content)
            }
            None => (None, self.content(content.unwrap_or_default())),
        };
        let title = title
            .or(known_title)
            .filter(|title| !title.trim().is_empty());
        (title, content, changed)
    }

    fn apply(&mut self, id: String, create: bool, update: ToolCallUpdate) -> Option<Report> {
        let mut fields = update.fields;
        patch::add_diffs(&mut fields);
        let new_kind = self.kind(&id, fields.kind);
        let title = fields.title.map(|title| self.title(&title, new_kind));
        let content = fields.content.map(|content| self.content(content));
        let output = output_delta(update.meta.as_ref());
        self.change(id, create, |told| {
            told.title = title.or(told.title.take());
            told.kind = fields.kind.map(kind).or(told.kind);
            told.status = fields.status.map(status).or(told.status);
            if let Some(content) = content {
                ToolContent::replace(told.content.get_or_insert_default(), content);
            }
            if let Some(output) = output {
                told.output.push_str(&output);
                keep_end(&mut told.output, TEXT);
            }
        })
    }

    fn change(
        &mut self,
        id: String,
        create: bool,
        change: impl FnOnce(&mut ToolPatch),
    ) -> Option<Report> {
        let patches = self.patches;
        let before = self.calls.get(&id).map(|entry| entry.report(patches));
        if before.is_none() && (!create || self.current().count() >= CALLS) {
            return None;
        }
        let run = self.run;
        let entry = self.calls.entry(id).or_insert_with_key(|id| Entry {
            run,
            told: patch_of(id),
            ..Entry::default()
        });
        change(&mut entry.told);
        let after = entry.report(patches);
        if before.is_none() {
            self.interrupted = true;
            self.thinking = None;
        }
        if before.as_ref() == Some(&after) {
            return None;
        }
        entry.told.first = false;
        Some(after)
    }

    fn content(&self, content: Vec<ToolCallContent>) -> Vec<ToolContent> {
        content
            .into_iter()
            .filter_map(|block| match block {
                ToolCallContent::Content(content) => match content.content {
                    ContentBlock::Text(text) => {
                        let text = unfenced(&text.text);
                        (!text.trim().is_empty()).then(|| ToolContent::Text(keep_start(text, TEXT)))
                    }
                    _ => None,
                },
                ToolCallContent::Diff(diff) => Some(ToolContent::Diff {
                    path: self.shown(&diff.path),
                    old: diff.old_text.map(|old| keep_start(&old, DIFF)),
                    new: keep_start(&diff.new_text, DIFF),
                }),
                _ => None,
            })
            .take(BLOCKS)
            .collect()
    }

    /// The kind after an update that may name a new one.
    fn kind(&self, id: &str, new: Option<AcpToolKind>) -> ToolKind {
        let known = self.calls.get(id).and_then(Entry::kind);
        new.map(kind).or(known).unwrap_or_default()
    }

    /// Kilo names file tools by the path alone, and outside a Git repository
    /// relative to the root of the disk.
    fn title(&self, title: &str, kind: ToolKind) -> String {
        let path = Path::new(title);
        let file = !matches!(kind, ToolKind::Execute | ToolKind::Other);
        let relative = self.folders.iter().filter(|_| file).find_map(|folder| {
            let rootless = folder.strip_prefix("/").unwrap_or(folder);
            path.strip_prefix(folder)
                .or_else(|_| path.strip_prefix(rootless))
                .ok()
        });
        match relative.map(Path::to_string_lossy) {
            Some(relative) if !relative.is_empty() => bounded_title(&relative),
            _ => bounded_title(title),
        }
    }

    fn shown(&self, path: &Path) -> String {
        let relative = self
            .folders
            .iter()
            .find_map(|folder| path.strip_prefix(folder).ok());
        keep_start(&relative.unwrap_or(path).to_string_lossy(), TITLE)
    }
}

/// The input of a tool as indented JSON for the permission card. `None` when
/// there is nothing in it. Long lines are cut one by one, so a huge value does
/// not push the other arguments out of view.
pub(crate) fn arguments(input: &Value) -> Option<String> {
    let empty = match input {
        Value::Null => true,
        Value::String(text) => text.is_empty(),
        Value::Array(items) => items.is_empty(),
        Value::Object(fields) => fields.is_empty(),
        _ => false,
    };
    if empty {
        return None;
    }
    let json = serde_json::to_string_pretty(input).ok()?;
    let mut shown = String::new();
    for (index, line) in json.lines().enumerate() {
        let newline = if index == 0 { "" } else { "\n" };
        if index == ARGUMENT_LINES {
            shown.push_str(newline);
            shown.push_str(t::cut());
            break;
        }
        let mut visible = String::new();
        let mut long = false;
        for c in line.chars() {
            if visible.len() >= ARGUMENT_LINE {
                long = true;
                break;
            }
            // JSON leaves these as they are; they could hide or reorder text.
            if unseen(c) {
                visible.extend(c.escape_unicode());
            } else {
                visible.push(c);
            }
        }
        shown.push_str(newline);
        let left = ARGUMENTS.saturating_sub(shown.len());
        if visible.len() > left {
            shown.push_str(&visible[..visible.floor_char_boundary(left)]);
            shown.push_str(t::cut());
            break;
        }
        shown.push_str(&visible);
        if long {
            shown.push_str(t::cut());
        }
    }
    Some(shown)
}

/// Control, invisible and text-direction characters.
fn unseen(c: char) -> bool {
    c.is_control()
        || matches!(
            c,
            '\u{ad}'
                | '\u{61c}'
                | '\u{180e}'
                | '\u{200b}'..='\u{200f}'
                | '\u{2028}'..='\u{202e}'
                | '\u{2060}'..='\u{206f}'
                | '\u{feff}'
                | '\u{fff9}'..='\u{fffb}'
                | '\u{e0000}'..='\u{e007f}'
        )
}

/// Codex streams command output in `_meta`, the convention of Zed.
fn output_delta(meta: Option<&Meta>) -> Option<String> {
    let meta = meta?;
    let chunk = meta
        .get("terminal_output_delta")
        .or_else(|| meta.get("terminal_output"))?;
    Some(chunk.get("data")?.as_str()?.to_owned())
}

/// Claude wraps results in a Markdown fence; the row shows them as plain text.
fn unfenced(text: &str) -> &str {
    let trimmed = text.trim();
    trimmed
        .strip_prefix("```")
        .and_then(|rest| rest.strip_suffix("```"))
        .and_then(|rest| rest.split_once('\n'))
        .map_or(text, |(_, body)| body.trim_end_matches('\n'))
}

pub(crate) fn keep_start(text: &str, limit: usize) -> String {
    if text.len() <= limit {
        return text.to_owned();
    }
    let end = text.floor_char_boundary(limit);
    format!("{}\n{}", &text[..end], t::cut())
}

fn keep_end(text: &mut String, limit: usize) {
    if text.len() <= limit {
        return;
    }
    // Cut a quarter more, so a stream does not shift the text on every chunk.
    let start = text.ceil_char_boundary(text.len() - limit * 3 / 4);
    *text = format!("{}\n{}", t::cut(), &text[start..]);
}

fn bounded_title(title: &str) -> String {
    if title.chars().count() <= TITLE {
        return title.to_owned();
    }
    let start: String = title.chars().take(TITLE).collect();
    format!("{start} {}", t::cut())
}

/// Nothing told of this call yet.
fn patch_of(id: &str) -> ToolPatch {
    ToolPatch {
        id: id.to_owned(),
        first: true,
        ..ToolPatch::default()
    }
}

fn kind(kind: AcpToolKind) -> ToolKind {
    match kind {
        AcpToolKind::Read => ToolKind::Read,
        AcpToolKind::Edit => ToolKind::Edit,
        AcpToolKind::Delete => ToolKind::Delete,
        AcpToolKind::Move => ToolKind::Move,
        AcpToolKind::Search => ToolKind::Search,
        AcpToolKind::Execute => ToolKind::Execute,
        AcpToolKind::Think => ToolKind::Think,
        AcpToolKind::Fetch => ToolKind::Fetch,
        _ => ToolKind::Other,
    }
}

fn status(status: ToolCallStatus) -> ToolStatus {
    match status {
        ToolCallStatus::InProgress => ToolStatus::Running,
        ToolCallStatus::Completed => ToolStatus::Done,
        ToolCallStatus::Failed => ToolStatus::Failed,
        _ => ToolStatus::Pending,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn arguments_are_readable_and_bounded() {
        for empty in [json!(null), json!({}), json!([]), json!("")] {
            assert_eq!(arguments(&empty), None);
        }
        assert_eq!(
            arguments(&json!({"query": "a\nb"})).unwrap(),
            "{\n  \"query\": \"a\\nb\"\n}"
        );

        let hidden = arguments(&json!({"a": "\u{202e}\u{7f}\u{9b}\u{1b}"})).unwrap();
        assert!(!hidden.chars().any(|c| c != '\n' && unseen(c)), "{hidden}");
        assert!(
            hidden.contains("\\u{202e}\\u{7f}\\u{9b}\\u001b"),
            "{hidden}"
        );

        // One long value is cut; the next argument is still shown.
        let long = arguments(&json!({"a": "x".repeat(100_000), "b": 1})).unwrap();
        assert!(long.len() < ARGUMENT_LINE + 100 && long.contains(t::cut()));
        assert!(long.contains("\"b\": 1"));

        let many = arguments(&json!((0..1_000).collect::<Vec<_>>())).unwrap();
        assert_eq!(many.lines().count(), ARGUMENT_LINES + 1);
        assert!(many.ends_with(t::cut()));

        let wide = arguments(&json!(vec!["ą".repeat(400); 20])).unwrap();
        assert!(wide.len() <= ARGUMENTS + t::cut().len() && wide.ends_with(t::cut()));
    }
}
