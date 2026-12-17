//! Questions an agent asks during a turn: a message and a short form.
use crate::SubagentId;
use std::{
    collections::BTreeMap,
    fmt,
    sync::{Arc, Mutex},
};
use tokio::sync::oneshot;

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct AnswerOption {
    pub value: String,
    pub label: String,
    pub hint: Option<String>,
}

#[derive(Clone, Debug, PartialEq)]
pub enum FieldKind {
    Choice {
        options: Vec<AnswerOption>,
        /// More than one can be picked, between `least` and `most`.
        many: bool,
        least: usize,
        most: usize,
    },
    Text {
        least: usize,
        most: usize,
    },
    Number {
        whole: bool,
        min: Option<f64>,
        max: Option<f64>,
    },
    Toggle,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Field {
    pub id: String,
    /// Empty when the agent gave none.
    pub title: String,
    pub hint: Option<String>,
    pub required: bool,
    pub kind: FieldKind,
    pub default: Option<Answer>,
    /// The id under which the user's own words go next to the picked options.
    pub own: Option<String>,
}

#[derive(Clone, Debug, PartialEq)]
pub enum Answer {
    Text(String),
    Whole(i64),
    Number(f64),
    Flag(bool),
    Many(Vec<String>),
}

pub type Answers = BTreeMap<String, Answer>;

#[derive(Clone, Debug, PartialEq)]
pub enum Reply {
    Answers(Answers),
    Skipped,
}

/// A question waiting for the user. Clones share one reply slot, so only the
/// first reply reaches the agent.
#[derive(Clone)]
pub struct AgentQuestion {
    pub id: u64,
    pub message: String,
    pub fields: Vec<Field>,
    /// It asks for a password or a key. It can only be skipped.
    pub secret: bool,
    /// Who asks, `None` for the main agent. Such a question can outlast the turn.
    pub subagent: Option<SubagentId>,
    reply: Arc<Mutex<Option<oneshot::Sender<Reply>>>>,
}

impl AgentQuestion {
    pub fn new(
        id: u64,
        message: String,
        fields: Vec<Field>,
        secret: bool,
    ) -> (Self, oneshot::Receiver<Reply>) {
        let (reply, answer) = oneshot::channel();
        let question = Self {
            id,
            message,
            fields,
            secret,
            subagent: None,
            reply: Arc::new(Mutex::new(Some(reply))),
        };
        (question, answer)
    }

    pub fn from_subagent(mut self, subagent: Option<SubagentId>) -> Self {
        self.subagent = subagent;
        self
    }

    /// The first field these answers do not satisfy.
    pub fn problem(&self, answers: &Answers) -> Option<&Field> {
        self.fields.iter().find(|field| !field.accepts(answers))
    }

    /// False if the answers do not fit, or the question is already answered or
    /// expired.
    pub fn answer(&self, reply: Reply) -> bool {
        if let Reply::Answers(answers) = &reply
            && (self.secret || self.problem(answers).is_some())
        {
            return false;
        }
        let slot = self.reply.lock().ok().and_then(|mut slot| slot.take());
        slot.is_some_and(|slot| slot.send(reply).is_ok())
    }

    /// What the history keeps: the answers, one field a line, and whether the
    /// user answered at all.
    pub fn summary(&self, reply: &Reply) -> (String, bool) {
        let Reply::Answers(answers) = reply else {
            return (String::new(), false);
        };
        let lines = self.fields.iter().filter_map(|field| {
            let own = field.own.as_ref().and_then(|own| answers.get(own));
            let said: Vec<String> = [answers.get(&field.id), own]
                .into_iter()
                .flatten()
                .map(|answer| field.words(answer))
                .collect();
            let said = (!said.is_empty()).then(|| said.join(", "))?;
            Some(match field.title.trim() {
                "" => said,
                title if title.ends_with(['?', ':']) => format!("{title} {said}"),
                title => format!("{title}: {said}"),
            })
        });
        (lines.collect::<Vec<_>>().join("\n"), true)
    }
}

impl Field {
    /// Whether the answers have what this field needs, and nothing wrong.
    pub fn accepts(&self, answers: &Answers) -> bool {
        let own = self.own.as_ref().is_some_and(|id| answers.contains_key(id));
        let Some(answer) = answers.get(&self.id) else {
            return own || !self.required;
        };
        match (&self.kind, answer) {
            (
                FieldKind::Choice {
                    options,
                    many: true,
                    least,
                    most,
                },
                Answer::Many(picked),
            ) => {
                (*least..=*most).contains(&picked.len())
                    && picked.iter().all(|p| options.iter().any(|o| o.value == *p))
            }
            (
                FieldKind::Choice {
                    options,
                    many: false,
                    ..
                },
                Answer::Text(picked),
            ) => options.iter().any(|o| o.value == *picked),
            (FieldKind::Text { least, most }, Answer::Text(text)) => {
                (*least..=*most).contains(&text.chars().count())
            }
            (
                FieldKind::Number {
                    whole: true,
                    min,
                    max,
                },
                Answer::Whole(n),
            ) => within(*n as f64, *min, *max),
            (
                FieldKind::Number {
                    whole: false,
                    min,
                    max,
                },
                Answer::Number(n),
            ) => n.is_finite() && within(*n, *min, *max),
            (FieldKind::Toggle, Answer::Flag(_)) => true,
            _ => false,
        }
    }

    fn words(&self, answer: &Answer) -> String {
        let label = |value: &String| match &self.kind {
            FieldKind::Choice { options, .. } => options
                .iter()
                .find(|o| o.value == *value)
                .map_or(value, |o| &o.label)
                .clone(),
            _ => value.clone(),
        };
        match answer {
            Answer::Text(text) => label(text),
            Answer::Many(picked) => picked.iter().map(label).collect::<Vec<_>>().join(", "),
            Answer::Whole(n) => n.to_string(),
            Answer::Number(n) => n.to_string(),
            Answer::Flag(on) => (if *on { "✓" } else { "✗" }).to_owned(),
        }
    }
}

fn within(n: f64, min: Option<f64>, max: Option<f64>) -> bool {
    min.is_none_or(|min| n >= min) && max.is_none_or(|max| n <= max)
}

impl fmt::Debug for AgentQuestion {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("AgentQuestion")
            .field("id", &self.id)
            .field("message", &self.message)
            .field("fields", &self.fields)
            .field("secret", &self.secret)
            .finish_non_exhaustive()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn field(id: &str, title: &str, kind: FieldKind) -> Field {
        Field {
            id: id.into(),
            title: title.into(),
            hint: None,
            required: false,
            kind,
            default: None,
            own: None,
        }
    }

    fn choice(many: bool) -> FieldKind {
        let option = |value: &str, label: &str| AnswerOption {
            value: value.into(),
            label: label.into(),
            hint: None,
        };
        FieldKind::Choice {
            options: vec![option("r", "Redis"), option("m", "Memory")],
            many,
            least: 1,
            most: if many { 2 } else { 1 },
        }
    }

    fn answers(list: &[(&str, Answer)]) -> Answers {
        list.iter()
            .map(|(id, a)| ((*id).to_owned(), a.clone()))
            .collect()
    }

    #[test]
    fn answers_must_fit_the_form() {
        let mut cache = field("cache", "Cache", choice(false));
        cache.required = true;
        cache.own = Some("cache_note".into());
        let port = FieldKind::Number {
            whole: true,
            min: Some(1.),
            max: Some(65_535.),
        };
        let fields = vec![cache, field("port", "", port)];
        let (question, mut reply) = AgentQuestion::new(1, "Which one?".into(), fields, false);
        let text = |t: &str| Answer::Text(t.into());
        let refused = [
            answers(&[]),
            answers(&[("cache", text("other"))]),
            answers(&[("cache", text("r")), ("port", Answer::Whole(0))]),
            answers(&[("cache", text("r")), ("port", text("80"))]),
        ];
        for bad in refused {
            assert!(!question.answer(Reply::Answers(bad)));
        }
        assert!(
            question
                .problem(&answers(&[("cache_note", text("none"))]))
                .is_none()
        );
        let good = Reply::Answers(answers(&[
            ("cache", text("r")),
            ("cache_note", text("version 8")),
            ("port", Answer::Whole(80)),
        ]));
        assert_eq!(
            question.summary(&good),
            ("Cache: Redis, version 8\n80".into(), true)
        );
        assert!(question.clone().answer(good.clone()));
        assert!(
            !question.answer(Reply::Skipped),
            "only the first reply counts"
        );
        assert_eq!(reply.try_recv().unwrap(), good);
    }

    #[test]
    fn a_question_for_a_secret_can_only_be_skipped() {
        let (question, _reply) = AgentQuestion::new(1, "Key?".into(), Vec::new(), true);
        assert!(!question.answer(Reply::Answers(Answers::new())));
        assert!(question.answer(Reply::Skipped));
        assert_eq!(question.summary(&Reply::Skipped), (String::new(), false));
    }
}
