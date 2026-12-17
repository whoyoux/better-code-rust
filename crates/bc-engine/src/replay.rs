//! Compares what an agent says a subagent did, when it loads a conversation,
//! with what is stored. The store can lack all of it (from before subagents
//! were stored) or its end (the process was killed before the last write).
//! Only what certainly is missing is added.
use crate::{
    SubagentActivity, SubagentEntry, SubagentHistory, SubagentMessage, ToolCall, ToolContent,
    ToolKind, ToolStatus,
};
use std::collections::HashSet;

pub(crate) struct Restored {
    /// To add to the stored conversation.
    pub entries: Vec<SubagentEntry>,
    /// All the agent told, when it has something else than the store and
    /// nobody can tell where that belongs.
    pub apart: Vec<SubagentEntry>,
}

/// Stored text without its whitespace: paragraphs that one of the two makes of
/// the same pieces can differ. `left` is what the agent has not repeated yet.
struct Stored {
    text: String,
    at: usize,
}

fn bare(text: &str) -> String {
    text.chars().filter(|c| !c.is_whitespace()).collect()
}

impl Stored {
    fn left(&self) -> &str {
        &self.text[self.at..]
    }

    /// The part of `told` after the end of the stored text, empty when all of
    /// it is stored. `None` when the two differ.
    fn after<'t>(&mut self, told: &'t str) -> Option<&'t str> {
        let mut left = self.left().chars();
        let (mut used, mut end) = (0, 0);
        for (index, c) in told.char_indices().filter(|(_, c)| !c.is_whitespace()) {
            match left.next() {
                None => {
                    self.at = self.text.len();
                    return Some(&told[end..]);
                }
                Some(known) if known != c => return None,
                Some(_) => {}
            }
            used += c.len_utf8();
            end = index + c.len_utf8();
        }
        self.at += used;
        Some("")
    }

    /// `told` comes somewhere after what was found before.
    fn has(&mut self, told: &str) -> bool {
        let told = bare(told);
        let found = self.left().find(&told);
        self.at += found.map_or(0, |at| at + told.len());
        found.is_some()
    }
}

fn find_message<'a>(stored: &'a SubagentHistory, id: &str) -> Option<&'a SubagentMessage> {
    let mut messages = stored.messages.iter().map(|known| &known.message);
    messages.find(|known| known.id == id)
}

/// An agent can make up new ids for its messages with every load. A stored one
/// that it does not name, but whose text it repeats, is the same.
fn name_as_stored(stored: &SubagentHistory, told: &mut [SubagentActivity]) {
    let mut named: HashSet<_> = told
        .iter()
        .filter_map(|activity| match activity {
            SubagentActivity::Message(told) => Some(told.id.clone()),
            _ => None,
        })
        .collect();
    for activity in told {
        let SubagentActivity::Message(told) = activity else {
            continue;
        };
        if told.text.trim().is_empty() || find_message(stored, &told.id).is_some() {
            continue;
        }
        let mut messages = stored.messages.iter().map(|known| &known.message);
        let same = messages.find(|known| {
            !named.contains(&known.id) && known.sent == told.sent && known.text == told.text
        });
        if let Some(same) = same {
            told.id = same.id.clone();
            named.insert(same.id.clone());
        }
    }
}

fn find_tool<'a>(stored: &'a SubagentHistory, id: &str) -> Option<&'a ToolCall> {
    let mut tools = stored.tools.iter().map(|known| &known.call);
    tools.find(|known| known.id == id)
}

/// The stored message with what it lacks. `None` when the texts differ.
fn message(known: &SubagentMessage, told: &SubagentMessage) -> Option<SubagentMessage> {
    let mut whole = known.clone();
    if told.text.starts_with(&known.text) {
        whole.text = told.text.clone();
    } else if !bare(&known.text).contains(&bare(&told.text)) {
        return None;
    }
    if known.peer.is_none() && (!known.sent || told.sent) {
        whole.sent = told.sent;
        whole.peer = told.peer.clone();
    }
    Some(whole)
}

fn output(content: &[ToolContent]) -> String {
    let texts = content.iter().filter_map(|content| match content {
        ToolContent::Text(text) => Some(text.as_str()),
        ToolContent::Diff { .. } => None,
    });
    texts.collect()
}

/// The stored call with what it lacks. One that was interrupted is stored as
/// failed, so a result the agent knows of is news.
fn tool(known: &ToolCall, told: &ToolCall) -> ToolCall {
    let mut whole = known.clone();
    if whole.kind == ToolKind::Other {
        whole.kind = told.kind;
    }
    if whole.title.is_empty() {
        whole.title = told.title.clone();
    }
    let longer = || {
        let (old, new) = (bare(&output(&known.content)), bare(&output(&told.content)));
        new.len() > old.len() && new.contains(&old)
    };
    let news = known.status != ToolStatus::Done
        && (told.status == ToolStatus::Done || told.status == ToolStatus::Failed && longer());
    if news {
        whole.status = told.status;
    }
    if news || known.content.is_empty() {
        ToolContent::replace(&mut whole.content, told.content.clone());
    }
    whole
}

/// A call that had not finished then has no result.
fn ended(mut activity: SubagentActivity) -> SubagentActivity {
    if let SubagentActivity::Tool(call) = &mut activity
        && !call.status.finished()
    {
        call.status = ToolStatus::Failed;
    }
    activity
}

/// `stored` has nothing the agent told that could be missing.
fn complete(stored: &SubagentHistory, told: &[SubagentActivity]) -> bool {
    let (mut text, mut thoughts) = texts(stored);
    told.iter().all(|activity| match activity {
        SubagentActivity::Text(told) => text.has(told),
        SubagentActivity::Thought(_, told) => thoughts.has(told),
        SubagentActivity::Tool(told) => find_tool(stored, &told.id).is_some(),
        SubagentActivity::Message(told) => {
            find_message(stored, &told.id).is_some_and(|known| message(known, told).is_some())
        }
    })
}

fn texts(stored: &SubagentHistory) -> (Stored, Stored) {
    let all = |text| Stored { text, at: 0 };
    let thoughts = stored.thoughts.iter().map(|thought| bare(&thought.text));
    (all(bare(&stored.answer)), all(thoughts.collect()))
}

/// What to append to the stored answer, without the line breaks it has.
fn joint<'t>(answer: &str, more: &'t str) -> &'t str {
    let breaks = more.len() - more.trim_start().len();
    let ends = |at: &usize| more.is_char_boundary(*at) && answer.ends_with(&more[..*at]);
    &more[(0..=breaks).rev().find(ends).unwrap_or(0)..]
}

pub(crate) fn restore(stored: &SubagentHistory, replay: Vec<SubagentEntry>) -> Restored {
    use SubagentActivity::{Message, Text, Thought, Tool};
    let mut told: Vec<_> = replay
        .into_iter()
        .filter_map(|entry| match entry {
            SubagentEntry::Did(activity) => Some(ended(activity)),
            _ => None,
        })
        .collect();
    name_as_stored(stored, &mut told);
    let (mut text, mut thoughts) = texts(stored);
    let mut blocks = stored.thoughts.len() as u32;
    let mut known = Vec::new();
    let mut missing: Vec<SubagentActivity> = Vec::new();
    // What is missing is the end: nothing that is stored comes after it.
    let mut clear = true;
    for activity in &told {
        let new = match activity {
            Text(told) => match text.after(told) {
                Some("") if told.trim().is_empty() => continue,
                Some("") => None,
                Some(more) if missing.is_empty() => {
                    Some(Text(joint(&stored.answer, more).to_owned()))
                }
                Some(more) => Some(Text(more.to_owned())),
                None => {
                    clear = false;
                    None
                }
            },
            Thought(_, told) => match thoughts.after(told) {
                Some("") => None,
                // The rest of the last stored block.
                Some(more) if more.len() < told.len() && blocks > 0 => {
                    Some(Thought(blocks - 1, more.to_owned()))
                }
                Some(more) => {
                    blocks += 1;
                    Some(Thought(blocks - 1, more.to_owned()))
                }
                None => {
                    clear = false;
                    None
                }
            },
            Message(told) => match find_message(stored, &told.id) {
                Some(old) => {
                    match message(old, told) {
                        Some(whole) if whole != *old => known.push(Message(whole)),
                        Some(_) => {}
                        None => clear = false,
                    }
                    None
                }
                None => Some(Message(told.clone())),
            },
            Tool(told) => match find_tool(stored, &told.id) {
                Some(old) => {
                    let whole = tool(old, told);
                    if whole != *old {
                        known.push(Tool(whole));
                    }
                    None
                }
                None => Some(Tool(told.clone())),
            },
        };
        match new {
            Some(new) if text.left().is_empty() => missing.push(new),
            Some(_) => clear = false,
            None => clear &= missing.is_empty(),
        }
    }
    let mut apart = Vec::new();
    if clear {
        known.append(&mut missing);
    } else if !complete(stored, &told) {
        apart = told;
    }
    let entries = |done: Vec<_>| done.into_iter().map(SubagentEntry::Did).collect();
    Restored {
        entries: entries(known),
        apart: entries(apart),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{Peer, Subagent, SubagentId, SubagentState};

    fn history(done: &[SubagentActivity]) -> SubagentHistory {
        let mut history = SubagentHistory::new(
            Subagent {
                id: SubagentId::new("chat", "a"),
                parent: None,
                run: None,
                tool: None,
                title: None,
                description: None,
                model: None,
                effort: None,
                state: SubagentState::Interrupted,
                error: None,
                can_stop: false,
            },
            0,
        );
        for done in done {
            history.add(SubagentEntry::Did(done.clone()));
        }
        history
    }

    fn text(text: &str) -> SubagentActivity {
        SubagentActivity::Text(text.into())
    }

    fn thought(block: u32, text: &str) -> SubagentActivity {
        SubagentActivity::Thought(block, text.into())
    }

    fn call(id: &str, status: ToolStatus, output: &str) -> SubagentActivity {
        SubagentActivity::Tool(ToolCall {
            id: id.into(),
            kind: ToolKind::Execute,
            status,
            title: "Run".into(),
            content: (!output.is_empty())
                .then(|| ToolContent::Text(output.into()))
                .into_iter()
                .collect(),
        })
    }

    fn said(id: &str, peer: Option<Peer>, text: &str) -> SubagentActivity {
        SubagentActivity::Message(SubagentMessage {
            id: id.into(),
            sent: false,
            peer,
            text: text.into(),
        })
    }

    fn all() -> Vec<SubagentActivity> {
        vec![
            said("task", Some(Peer::Main), "Find the bug"),
            thought(0, "Hm, ą"),
            text("Looking "),
            call("t1", ToolStatus::Done, "ok"),
            thought(1, "So"),
            text("\n\nFound it. Źle."),
            call("t2", ToolStatus::Failed, "no"),
            text("\n\nDone."),
        ]
    }

    /// Loads twice; the second one must not change anything.
    fn load(stored: &[SubagentActivity], told: &[SubagentActivity]) -> SubagentHistory {
        let mut history = history(stored);
        let replay = || {
            let mut replay = Vec::new();
            for told in told {
                crate::subagent::join(&mut replay, told.clone());
            }
            replay
        };
        let restored = restore(&history, replay());
        history.apart = history.replay(restored.apart);
        restored.entries.into_iter().for_each(|e| history.add(e));
        let again = restore(&history, replay());
        assert_eq!(again.entries, [], "a second load adds nothing");
        assert_eq!(history.replay(again.apart), history.apart);
        history
    }

    #[test]
    fn whatever_the_last_write_was_the_end_is_restored() {
        let whole = history(&all());
        for kept in 0..=all().len() {
            let history = load(&all()[..kept], &all());
            assert_eq!(history, whole, "{kept}");
        }
        // In the middle of a text, a thought, a message and a command.
        for cut in [
            vec![said("task", None, "Find")],
            vec![all()[0].clone(), thought(0, "Hm,")],
            [&all()[..2], &[text("Look")]].concat(),
            [&all()[..3], &[call("t1", ToolStatus::Failed, "o")]].concat(),
            [&all()[..5], &[text("\n\nFound it. ")]].concat(),
        ] {
            let history = load(&cut, &all());
            assert_eq!(history.apart, None, "{cut:?}");
            assert_eq!(bare(&history.answer), bare(&whole.answer));
            assert_eq!(history.answer.trim_end(), whole.answer, "{cut:?}");
            assert_eq!(history.thoughts, whole.thoughts);
            assert_eq!(history.tools, whole.tools);
            assert_eq!(history.messages, whole.messages);
        }
    }

    #[test]
    fn what_the_agent_does_not_repeat_stays() {
        let stored = history(&all());
        for told in [
            vec![],
            // Without the reasoning, or only a summary of the last part.
            all()
                .into_iter()
                .filter(|a| !matches!(a, SubagentActivity::Thought(..)))
                .collect(),
            all()[5..].to_vec(),
            vec![text("Looking"), text(" Found"), text("\nit.")],
            vec![
                call("t1", ToolStatus::Running, ""),
                said("task", None, "the bug"),
            ],
        ] {
            assert_eq!(load(&all(), &told), stored, "{told:?}");
        }
    }

    #[test]
    fn new_names_of_old_messages_are_no_news() {
        let stored = [said("1", None, "Go on"), said("2", None, "Go on")];
        let told = [said("x", None, "Go on"), said("y", None, "Go on")];
        assert_eq!(load(&stored, &told), history(&stored));
        // The same words once more are another message.
        let more = [&stored[..], &[said("3", None, "Go on")]].concat();
        assert_eq!(load(&stored, &more), history(&more));
    }

    #[test]
    fn what_has_no_certain_place_is_kept_apart() {
        for (stored, told) in [
            // Another text.
            (vec![text("One.")], vec![text("Two.")]),
            // The beginning is missing, or something in the middle.
            (all()[5..].to_vec(), all()),
            ([&all()[..3], &all()[5..]].concat(), all()),
            (
                vec![text("ab")],
                vec![text("a"), call("t", ToolStatus::Done, ""), text("b")],
            ),
            (
                vec![said("task", None, "One")],
                vec![said("task", None, "Two")],
            ),
        ] {
            let restored = load(&stored, &told);
            let before = history(&stored);
            assert_eq!(restored.answer, before.answer);
            assert_eq!(restored.messages, before.messages);
            assert_eq!(restored.thoughts, before.thoughts);
            let apart = restored.apart.expect("a view of its own");
            assert_eq!(apart.answer, history(&told).answer);
            assert_eq!(apart.tools.len(), history(&told).tools.len());
        }
    }

    #[test]
    fn an_interrupted_call_gets_the_result_the_agent_knows() {
        let diff = ToolContent::Diff {
            path: "a.rs".into(),
            old: None,
            new: "x".into(),
        };
        let edit = |status, content| {
            SubagentActivity::Tool(ToolCall {
                id: "t".into(),
                status,
                content,
                ..ToolCall::default()
            })
        };
        let result = vec![ToolContent::Text("saved".into())];
        let stored = [edit(ToolStatus::Failed, vec![diff.clone()])];
        let known = load(&stored, &[edit(ToolStatus::Done, result.clone())]);
        assert_eq!(known.tools[0].call.status, ToolStatus::Done);
        assert_eq!(known.tools[0].call.content, [vec![diff], result].concat());
        // One still running then is not running now.
        let known = load(&[], &[edit(ToolStatus::Running, Vec::new())]);
        assert_eq!(known.tools[0].call.status, ToolStatus::Failed);
    }
}
