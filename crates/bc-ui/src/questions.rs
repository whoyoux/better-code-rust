//! The card of a question the agent asks during a turn (AGT-10b): options,
//! text, a reply or "Skip".
use super::*;
use crate::theme::palette;
use bc_engine::question::{AgentQuestion, Answer, Answers, Field, FieldKind, Reply};
use bc_i18n::ui as t;
use gpui_kit::component::{
    Disableable as _, Icon, Sizable as _,
    button::{Button, ButtonVariants as _},
    checkbox::Checkbox,
    h_flex,
    input::{InputEvent, Textarea, TextareaState},
    radio::Radio,
    v_flex,
};
use gpui_kit::{assets::IconName as Glyph, prelude::FluentBuilder as _};

/// What the user has entered so far.
pub(crate) struct Form {
    question: AgentQuestion,
    entries: Vec<Entry>,
    /// The text fields exist; they need the window.
    ready: bool,
}

#[derive(Default)]
struct Entry {
    /// Indexes of the picked options.
    picks: Vec<usize>,
    on: bool,
    input: Option<Entity<TextareaState>>,
    _typed: Option<Subscription>,
}

impl Entry {
    fn new(field: &Field) -> Self {
        let mut entry = Self::default();
        let picked = |value: &String| match &field.kind {
            FieldKind::Choice { options, .. } => options.iter().position(|o| o.value == *value),
            _ => None,
        };
        match &field.default {
            Some(Answer::Text(value)) => entry.picks.extend(picked(value)),
            Some(Answer::Many(values)) => entry.picks.extend(values.iter().filter_map(picked)),
            Some(Answer::Flag(on)) => entry.on = *on,
            _ => {}
        }
        entry
    }

    fn typed(&self, cx: &App) -> String {
        let input = self.input.as_ref();
        input.map_or_else(String::new, |i| i.read(cx).value().trim().to_owned())
    }
}

/// Number and text fields, and the choices that take the user's own words.
fn has_input(field: &Field) -> bool {
    match field.kind {
        FieldKind::Choice { .. } => field.own.is_some(),
        FieldKind::Text { .. } | FieldKind::Number { .. } => true,
        FieldKind::Toggle => false,
    }
}

fn typed_default(field: &Field) -> String {
    match (&field.kind, &field.default) {
        (FieldKind::Choice { .. }, _) | (_, None) => String::new(),
        (_, Some(Answer::Text(text))) => text.clone(),
        (_, Some(Answer::Whole(n))) => n.to_string(),
        (_, Some(Answer::Number(n))) => n.to_string(),
        _ => String::new(),
    }
}

/// What one field adds to the reply; `Err` when a number cannot be read.
fn collect(field: &Field, picks: &[usize], on: bool, typed: String) -> Result<Answers, ()> {
    let mut answers = Answers::new();
    let mut add = |id: &String, answer| answers.insert(id.clone(), answer);
    match &field.kind {
        FieldKind::Choice { options, many, .. } => {
            let mut picked = picks
                .iter()
                .filter_map(|&i| Some(options.get(i)?.value.clone()));
            if *many {
                let picked: Vec<String> = picked.collect();
                if !picked.is_empty() {
                    add(&field.id, Answer::Many(picked));
                }
            } else if let Some(value) = picked.next() {
                add(&field.id, Answer::Text(value));
            }
            if let Some(own) = field.own.as_ref().filter(|_| !typed.is_empty()) {
                add(own, Answer::Text(typed));
            }
        }
        FieldKind::Toggle => {
            add(&field.id, Answer::Flag(on));
        }
        _ if typed.is_empty() => {}
        FieldKind::Text { .. } => {
            add(&field.id, Answer::Text(typed));
        }
        FieldKind::Number { whole: true, .. } => {
            add(&field.id, Answer::Whole(typed.parse().map_err(drop)?));
        }
        FieldKind::Number { whole: false, .. } => {
            let number: f64 = typed.replace(',', ".").parse().map_err(drop)?;
            add(&field.id, Answer::Number(number));
        }
    }
    Ok(answers)
}

impl Form {
    pub(crate) fn new(question: AgentQuestion) -> Self {
        Self {
            entries: question.fields.iter().map(Entry::new).collect(),
            ready: !question.fields.iter().any(has_input),
            question,
        }
    }

    #[cfg(feature = "visual-test")]
    pub(crate) fn fill(
        &mut self,
        field: usize,
        picks: &[usize],
        text: &str,
        window: &mut Window,
        cx: &mut App,
    ) {
        let entry = &mut self.entries[field];
        entry.picks = picks.to_vec();
        if let Some(input) = entry.input.as_ref().filter(|_| !text.is_empty()) {
            input.update(cx, |s, cx| {
                s.set_value(text.to_owned(), window, cx);
                s.focus(window, cx);
            });
        }
    }

    /// The answers of one field, if they fit it.
    fn of(&self, at: usize, cx: &App) -> Option<Answers> {
        let (field, entry) = (&self.question.fields[at], &self.entries[at]);
        let answers = collect(field, &entry.picks, entry.on, entry.typed(cx)).ok()?;
        field.accepts(&answers).then_some(answers)
    }

    /// `None` while something is missing or wrong.
    fn reply(&self, cx: &App) -> Option<Reply> {
        if self.question.secret {
            return None;
        }
        let mut answers = Answers::new();
        for at in 0..self.entries.len() {
            answers.extend(self.of(at, cx)?);
        }
        (self.entries.is_empty() || !answers.is_empty()).then_some(Reply::Answers(answers))
    }
}

impl Asked {
    pub(crate) fn question(question: AgentQuestion, place: Place) -> Self {
        Self {
            subagent: question.subagent.clone(),
            id: question.id,
            title: question.message.clone(),
            place,
            blocks: Vec::new(),
            options: Vec::new(),
            live: None,
            choice: None,
            done: false,
            question: true,
            form: Some(Form::new(question)),
        }
    }
}

impl Chat {
    /// Sends what the form holds, or skips the question.
    pub(crate) fn reply(&mut self, turn: usize, card: usize, skip: bool, cx: &mut App) {
        let asked = self
            .turns
            .get_mut(turn)
            .and_then(|turn| turn.permissions.get_mut(card))
            .filter(|asked| asked.waiting());
        let Some((asked, form)) = asked.and_then(|asked| {
            let form = asked.form.take()?;
            Some((asked, form))
        }) else {
            return;
        };
        let reply = if skip {
            Some(Reply::Skipped)
        } else {
            form.reply(cx)
        };
        let Some(reply) = reply else {
            asked.form = Some(form);
            return;
        };
        if form.question.answer(reply.clone()) {
            asked.choice = Some(form.question.summary(&reply));
        } else {
            asked.done = true;
        }
        self.remeasure(turn, cx);
    }
}

impl Workspace {
    /// The card is gone after a reply, so the composer takes the focus.
    fn reply(&mut self, at: Spot, skip: bool, window: &mut Window, cx: &mut Context<Self>) {
        let (key, turn, card) = at;
        if let Some(chat) = self.chats.iter_mut().find(|c| c.key == key) {
            chat.reply(turn, card, skip, cx);
            if !chat.waiting_for_user() {
                self.input.update(cx, |s, cx| s.focus(window, cx));
            }
        }
        cx.notify();
    }

    /// Creates the text fields of questions that came since the last frame.
    pub(crate) fn ready_forms(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let chat = &mut self.chats[self.active];
        let key = chat.key;
        let waiting: Vec<_> = chat.turns.waiting_turns().collect();
        for at in waiting {
            let Some(turn) = chat.turns.get_mut(at) else {
                continue;
            };
            let mut made = false;
            for (card, asked) in turn.permissions.iter_mut().enumerate() {
                let Some(form) = asked.form.as_mut().filter(|form| !form.ready) else {
                    continue;
                };
                form.ready = true;
                for (field, entry) in form.question.fields.iter().zip(&mut form.entries) {
                    if !has_input(field) {
                        continue;
                    }
                    let hint = match field.kind {
                        FieldKind::Choice { .. } => t::own_answer(),
                        _ => t::your_answer(),
                    };
                    let input = cx.new(|cx| {
                        TextareaState::new(window, cx)
                            .auto_grow(1, 6)
                            .submit_on_enter(true)
                            .placeholder(hint)
                    });
                    let text = typed_default(field);
                    input.update(cx, |s, cx| s.set_value(text, window, cx));
                    entry._typed = Some(cx.subscribe_in(
                        &input,
                        window,
                        move |this, _, event: &InputEvent, window, cx| match event {
                            InputEvent::PressEnter { .. } => {
                                this.reply((key, at, card), false, window, cx)
                            }
                            InputEvent::Change => {
                                if let Some(chat) = this.chats.iter().find(|c| c.key == key) {
                                    chat.remeasure(at, cx);
                                }
                                cx.notify();
                            }
                            _ => {}
                        },
                    ));
                    entry.input = Some(input);
                }
                made = true;
            }
            if made {
                chat.remeasure(at, cx);
            }
        }
    }
}

type Spot = (usize, usize, usize);

/// Runs `act` on the form of one card.
fn edit(
    view: &WeakEntity<Workspace>,
    (key, turn, card): Spot,
    cx: &mut App,
    act: impl FnOnce(&mut Form),
) {
    let _ = view.update(cx, |this, cx| {
        let chat = this.chats.iter_mut().find(|c| c.key == key);
        let form = chat
            .and_then(|chat| chat.turns.get_mut(turn)?.permissions.get_mut(card))
            .and_then(|asked| asked.form.as_mut());
        if let Some(form) = form {
            act(form);
            cx.notify();
        }
    });
}

/// An answered or cancelled question: what was asked and what was said.
pub(crate) fn closed(asked: &Asked, cx: &App) -> AnyElement {
    let p = palette(cx);
    let (icon, color, said) = match &asked.choice {
        Some((said, true)) => (Glyph::CircleCheck, p.success_foreground, said.clone()),
        Some((_, false)) => (Glyph::Ban, p.text_muted, t::skipped().to_owned()),
        None => (Glyph::Ban, p.text_muted, t::cancelled().to_owned()),
    };
    h_flex()
        .w_full()
        .items_start()
        .gap_2()
        .text_sm()
        .child(
            div()
                .flex_shrink_0()
                .pt_1()
                .child(Icon::new(icon).xsmall().text_color(color)),
        )
        .child(
            v_flex()
                .min_w_0()
                .flex_1()
                .gap_0p5()
                .child(
                    div()
                        .text_color(p.text_muted)
                        .child(asked.title.trim().to_owned()),
                )
                .children(
                    said.lines()
                        .map(|line| div().text_color(p.text).child(line.to_owned())),
                ),
        )
        .into_any_element()
}

pub(crate) fn card(
    requester: Option<String>,
    asked: &Asked,
    form: &Form,
    spot: Spot,
    view: WeakEntity<Workspace>,
    cx: &App,
) -> AnyElement {
    let p = palette(cx);
    let (key, turn, card) = spot;
    let id = (key * 1_000 + turn) * 1_000 + card;
    let question = &form.question;
    let fields = question.fields.iter().zip(&form.entries).enumerate();
    let fields = fields.map(|(at, (field, entry))| {
        let wrong = !entry.typed(cx).is_empty() && form.of(at, cx).is_none();
        v_flex()
            .w_full()
            .gap_1p5()
            .when(!field.title.trim().is_empty() && !is_toggle(field), |s| {
                s.child(
                    div()
                        .text_sm()
                        .font_weight(FontWeight::MEDIUM)
                        .text_color(p.text)
                        .child(field.title.clone()),
                )
            })
            .when_some(field.hint.clone(), |s, hint| {
                s.child(div().text_sm().text_color(p.text_muted).child(hint))
            })
            .children(choices(id, at, field, entry, spot, &view, cx))
            .when_some(entry.input.as_ref(), |s, input| {
                s.child(
                    div()
                        .w_full()
                        .rounded(px(8.))
                        .border_1()
                        .border_color(p.border)
                        .bg(p.code_background)
                        .child(Textarea::new(input).appearance(false)),
                )
            })
            .when(wrong, |s| {
                s.child(
                    div()
                        .text_xs()
                        .text_color(p.error_foreground)
                        .child(wrong_answer(field)),
                )
            })
    });
    let typing = question.fields.iter().any(has_input);
    let act = |skip: bool| {
        let view = view.clone();
        move |_: &ClickEvent, window: &mut Window, cx: &mut App| {
            let _ = view.update(cx, |this, cx| this.reply(spot, skip, window, cx));
        }
    };
    v_flex()
        .w_full()
        .gap_3()
        .rounded(px(12.))
        .border_1()
        .border_color(p.border)
        .bg(p.message_surface)
        .p_3()
        .child(
            v_flex()
                .w_full()
                .gap_1()
                .child(
                    h_flex()
                        .gap_2()
                        .text_xs()
                        .text_color(p.text_muted)
                        .child(Icon::new(Glyph::CircleAlert).xsmall())
                        .child(
                            requester
                                .map(t::subagent_question)
                                .unwrap_or_else(|| t::agent_question().into()),
                        ),
                )
                .child(
                    div()
                        .w_full()
                        .text_color(p.text)
                        .child(asked.title.trim().to_owned()),
                ),
        )
        .when(question.secret, |s| {
            s.child(
                div()
                    .text_sm()
                    .text_color(p.warning_foreground)
                    .child(t::question_secret()),
            )
        })
        .children(fields)
        .when(typing, |s| {
            s.child(
                div()
                    .text_xs()
                    .text_color(p.secondary_label)
                    .child(t::question_no_secrets()),
            )
        })
        .child(
            h_flex()
                .gap_2()
                .when(!question.secret, |s| {
                    s.child(
                        Button::new(("question-send", id))
                            .primary()
                            .px_3()
                            .label(t::send_answer())
                            .disabled(form.reply(cx).is_none())
                            .on_click(act(false)),
                    )
                })
                .child(
                    Button::new(("question-skip", id))
                        .ghost()
                        .px_3()
                        .label(t::skip_question())
                        .on_click(act(true)),
                ),
        )
        .into_any_element()
}

fn is_toggle(field: &Field) -> bool {
    matches!(field.kind, FieldKind::Toggle)
}

fn wrong_answer(field: &Field) -> String {
    match &field.kind {
        FieldKind::Number { whole, min, max } => {
            let kind = if *whole {
                t::whole_number()
            } else {
                t::number()
            };
            match (min, max) {
                (Some(min), Some(max)) => t::number_between(kind, min, max),
                (Some(min), None) => t::number_from(kind, min),
                (None, Some(max)) => t::number_to(kind, max),
                (None, None) => kind.to_owned(),
            }
        }
        FieldKind::Text { least, most } if *most == usize::MAX => t::text_from(least),
        FieldKind::Text { least, most } => t::text_between(least, most),
        _ => String::new(),
    }
}

/// The options of a choice, or the box of a yes-or-no field.
fn choices(
    id: usize,
    at: usize,
    field: &Field,
    entry: &Entry,
    spot: Spot,
    view: &WeakEntity<Workspace>,
    cx: &App,
) -> Vec<AnyElement> {
    let p = palette(cx);
    let (options, many) = match &field.kind {
        FieldKind::Choice { options, many, .. } => (options, *many),
        FieldKind::Toggle => {
            let view = view.clone();
            let toggle = Checkbox::new(ElementId::NamedInteger(
                "question-on".into(),
                (id * 100 + at) as u64,
            ))
            .label(if field.title.trim().is_empty() {
                field.id.clone()
            } else {
                field.title.clone()
            })
            .checked(entry.on)
            .on_click(move |on, _, cx| {
                let on = *on;
                edit(&view, spot, cx, |form| form.entries[at].on = on);
            });
            return vec![toggle.into_any_element()];
        }
        _ => return Vec::new(),
    };
    options
        .iter()
        .enumerate()
        .map(|(i, option)| {
            let name = SharedString::from(format!("question-{id}-{at}-{i}"));
            let picked = entry.picks.contains(&i);
            let hint = option
                .hint
                .clone()
                .map(|hint| div().text_xs().text_color(p.text_muted).child(hint));
            let view = view.clone();
            let pick = move |_: &bool, _: &mut Window, cx: &mut App| {
                edit(&view, spot, cx, |form| {
                    let picks = &mut form.entries[at].picks;
                    match picks.iter().position(|&p| p == i) {
                        Some(known) => drop(picks.remove(known)),
                        None if many => {
                            picks.push(i);
                            picks.sort_unstable();
                        }
                        None => *picks = vec![i],
                    }
                });
            };
            if many {
                Checkbox::new(name)
                    .label(option.label.clone())
                    .checked(picked)
                    .children(hint)
                    .on_click(pick)
                    .into_any_element()
            } else {
                Radio::new(name)
                    .label(option.label.clone())
                    .checked(picked)
                    .children(hint)
                    .on_click(pick)
                    .into_any_element()
            }
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::{Answer, Answers, Field, FieldKind, collect};

    fn field(kind: FieldKind) -> Field {
        Field {
            id: "a".into(),
            title: String::new(),
            hint: None,
            required: false,
            kind,
            default: None,
            own: None,
        }
    }

    #[test]
    fn typed_numbers_are_read_and_nothing_is_not_an_answer() {
        let number = |whole| {
            field(FieldKind::Number {
                whole,
                min: None,
                max: None,
            })
        };
        let one = |answer| Ok(Answers::from([("a".to_owned(), answer)]));
        assert_eq!(
            collect(&number(true), &[], false, "80".into()),
            one(Answer::Whole(80))
        );
        assert_eq!(
            collect(&number(false), &[], false, "0,5".into()),
            one(Answer::Number(0.5))
        );
        assert!(collect(&number(true), &[], false, "8o".into()).is_err());
        assert_eq!(
            collect(&number(true), &[], false, String::new()),
            Ok(Answers::new())
        );
        assert_eq!(
            collect(&field(FieldKind::Toggle), &[], false, String::new()),
            one(Answer::Flag(false))
        );
    }
}
