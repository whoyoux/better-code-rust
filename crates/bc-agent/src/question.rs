//! ACP form elicitations as questions for the user, and the replies to them.
use super::acp::{
    self,
    v1::schema::{
        CreateElicitationRequest, CreateElicitationResponse, ElicitationAcceptAction,
        ElicitationAction, ElicitationContentValue, ElicitationMode, ElicitationPropertySchema,
        ElicitationSchema, ElicitationScope, EnumOption, Meta, MultiSelectItems, SessionId,
    },
};
use bc_engine::question::{Answer, AnswerOption, Field, FieldKind, Reply};

/// Agents write questions for a person; more than this is not one.
const MOST_TEXT: usize = 8_000;
/// The option of the Codex adapter that says the answer is in the note.
const NONE_OF_THESE: &str = "None of the above";

/// The session that asks, if the question belongs to one.
pub(super) fn session(request: &CreateElicitationRequest) -> Option<&SessionId> {
    match &request.mode {
        ElicitationMode::Form(form) => match &form.scope {
            ElicitationScope::Session(scope) => Some(&scope.session_id),
            _ => None,
        },
        _ => None,
    }
}

pub(super) struct Asked {
    pub message: String,
    pub fields: Vec<Field>,
    pub secret: bool,
}

/// `Err` when a required field is of a kind this client cannot show.
pub(super) fn read(request: CreateElicitationRequest) -> Result<Asked, acp::Error> {
    let ElicitationMode::Form(form) = request.mode else {
        return Err(acp::Error::invalid_params());
    };
    let schema = form.requested_schema;
    let secret = schema
        .properties
        .iter()
        .any(|(id, property)| asks_secret(id, property));
    let fields = if secret { Vec::new() } else { fields(schema)? };
    Ok(Asked {
        message: short(request.message),
        fields,
        secret,
    })
}

fn fields(schema: ElicitationSchema) -> Result<Vec<Field>, acp::Error> {
    let required = schema.required.unwrap_or_default();
    let mut fields = Vec::new();
    for (id, property) in schema.properties {
        let required = required.contains(&id);
        match field(id, property, required) {
            Some(field) => fields.push(field),
            None if required => return Err(acp::Error::invalid_params()),
            None => {}
        }
    }
    // The schema keeps no order; the list of required fields does.
    fields.sort_by_key(|f: &Field| {
        let at = required.iter().position(|id| *id == f.id);
        at.unwrap_or(usize::MAX)
    });
    Ok(with_own_answers(fields))
}

/// Claude Code and Codex add a text field to a choice: `question_0_custom`,
/// `database_note`. It belongs to that choice.
fn with_own_answers(fields: Vec<Field>) -> Vec<Field> {
    let free = |f: &Field| matches!(f.kind, FieldKind::Text { .. }) && !f.required;
    let mut own: Vec<(String, String)> = Vec::new();
    for choice in &fields {
        if !matches!(choice.kind, FieldKind::Choice { .. }) {
            continue;
        }
        let companion = ["_custom", "_note"]
            .map(|suffix| format!("{}{suffix}", choice.id))
            .into_iter()
            .find(|id| fields.iter().any(|f| f.id == *id && free(f)));
        own.extend(companion.map(|id| (choice.id.clone(), id)));
    }
    fields
        .into_iter()
        .filter(|f| !own.iter().any(|(_, id)| *id == f.id))
        .map(|mut f| {
            f.own = own
                .iter()
                .find(|(choice, _)| *choice == f.id)
                .map(|(_, id)| id.clone());
            f
        })
        .collect()
}

fn field(id: String, property: ElicitationPropertySchema, required: bool) -> Option<Field> {
    use ElicitationPropertySchema as Property;
    let (title, hint, kind, default) = match property {
        Property::String(p) => {
            let options = p.one_of.map(options).or_else(|| p.enum_values.map(plain));
            let kind = match options {
                Some(options) => FieldKind::Choice {
                    options,
                    many: false,
                    least: 1,
                    most: 1,
                },
                None => FieldKind::Text {
                    least: p.min_length.unwrap_or(0) as usize,
                    most: p.max_length.map_or(usize::MAX, |n| n as usize),
                },
            };
            (p.title, p.description, kind, p.default.map(Answer::Text))
        }
        Property::Number(p) => {
            let kind = FieldKind::Number {
                whole: false,
                min: p.minimum,
                max: p.maximum,
            };
            (p.title, p.description, kind, p.default.map(Answer::Number))
        }
        Property::Integer(p) => {
            let kind = FieldKind::Number {
                whole: true,
                min: p.minimum.map(|n| n as f64),
                max: p.maximum.map(|n| n as f64),
            };
            (p.title, p.description, kind, p.default.map(Answer::Whole))
        }
        Property::Boolean(p) => {
            let default = p.default.map(Answer::Flag);
            (p.title, p.description, FieldKind::Toggle, default)
        }
        Property::Array(p) => {
            let options = match p.items {
                MultiSelectItems::String(items) => plain(items.values),
                MultiSelectItems::Titled(items) => options(items.options),
                _ => return None,
            };
            let kind = FieldKind::Choice {
                least: p.min_items.unwrap_or(0) as usize,
                most: p.max_items.map_or(options.len(), |n| n as usize),
                options,
                many: true,
            };
            (p.title, p.description, kind, p.default.map(Answer::Many))
        }
        _ => return None,
    };
    Some(Field {
        id,
        title: short(title.unwrap_or_default()),
        hint: hint.map(short).filter(|hint| !hint.trim().is_empty()),
        required,
        kind,
        default,
        own: None,
    })
}

fn plain(values: Vec<String>) -> Vec<AnswerOption> {
    let option = |value: String| AnswerOption {
        label: short(value.clone()),
        value,
        hint: None,
    };
    values.into_iter().map(option).collect()
}

fn options(options: Vec<EnumOption>) -> Vec<AnswerOption> {
    let option = |option: EnumOption| AnswerOption {
        value: option.value,
        label: short(option.title),
        hint: option.description.map(short),
    };
    options.into_iter().map(option).collect()
}

fn short(mut text: String) -> String {
    if let Some((end, _)) = text.char_indices().nth(MOST_TEXT) {
        text.truncate(end);
        text.push('…');
    }
    text
}

/// Codex marks such a field; a form of an MCP server only names it.
fn asks_secret(id: &str, property: &ElicitationPropertySchema) -> bool {
    let ElicitationPropertySchema::String(text) = property else {
        return false;
    };
    let marked = |meta: &Meta| {
        let codex = meta.get("codex");
        codex.and_then(|codex| codex.get("isSecret")) == Some(&serde_json::Value::Bool(true))
    };
    if text.meta.as_ref().is_some_and(marked) {
        return true;
    }
    if text.one_of.is_some() || text.enum_values.is_some() {
        return false;
    }
    const NAMES: [&str; 8] = [
        "password",
        "passwd",
        "passphrase",
        "secret",
        "token",
        "apikey",
        "accesskey",
        "privatekey",
    ];
    let name: String = id.chars().filter(|c| c.is_alphanumeric()).collect();
    let name = name.to_lowercase();
    NAMES.iter().any(|secret| name.ends_with(secret))
}

/// The answer for the agent; `None` when the question is over without one.
pub(super) fn response(fields: &[Field], reply: Option<&Reply>) -> CreateElicitationResponse {
    let answers = match reply {
        None => return CreateElicitationResponse::new(ElicitationAction::Cancel),
        Some(Reply::Skipped) => return CreateElicitationResponse::new(ElicitationAction::Decline),
        Some(Reply::Answers(answers)) => answers,
    };
    let mut content: std::collections::BTreeMap<String, ElicitationContentValue> = answers
        .iter()
        .map(|(id, answer)| {
            let value = match answer.clone() {
                Answer::Text(text) => text.into(),
                Answer::Whole(n) => n.into(),
                Answer::Number(n) => n.into(),
                Answer::Flag(on) => on.into(),
                Answer::Many(picked) => picked.into(),
            };
            (id.clone(), value)
        })
        .collect();
    for field in fields.iter().filter(|f| f.required) {
        let FieldKind::Choice { options, .. } = &field.kind else {
            continue;
        };
        if !content.contains_key(&field.id) && options.iter().any(|o| o.value == NONE_OF_THESE) {
            content.insert(field.id.clone(), NONE_OF_THESE.into());
        }
    }
    CreateElicitationResponse::new(ElicitationAcceptAction::new().content(content))
}
