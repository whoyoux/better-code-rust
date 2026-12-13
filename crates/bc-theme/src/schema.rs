use serde_json::{Map, Value, json};

use crate::Token;
use crate::theme::{FONT_SIZES, FORMAT_VERSION, MAX_NAME_CHARS};

/// JSON Schema of a theme file for editor completion, generated from the same
/// token list the validator uses. Inheritance can only be checked by
/// [`ThemeStore::reload`](crate::ThemeStore::reload).
pub fn schema() -> Value {
    let tokens: Map<String, Value> = Token::ALL
        .iter()
        .map(|t| (t.name().into(), json!({ "$ref": "#/$defs/color" })))
        .collect();
    let name = json!({ "type": "string", "minLength": 1, "maxLength": MAX_NAME_CHARS });
    let size = json!({
        "type": "number",
        "minimum": FONT_SIZES.start(),
        "maximum": FONT_SIZES.end()
    });
    json!({
        "$schema": "https://json-schema.org/draft/2020-12/schema",
        "title": "Better Code theme",
        "type": "object",
        "additionalProperties": false,
        "required": ["version", "id", "name", "extends"],
        "properties": {
            "$schema": { "type": "string" },
            "version": { "const": FORMAT_VERSION },
            "id": {
                "type": "string",
                "pattern": "^(?!builtin\\.)[a-z0-9][a-z0-9._-]{0,63}$"
            },
            "name": name,
            "extends": { "type": "string" },
            "tokens": {
                "type": "object",
                "additionalProperties": false,
                "properties": tokens
            },
            "typography": {
                "type": "object",
                "additionalProperties": false,
                "properties": {
                    "font.family": name,
                    "font.size": size,
                    "mono_font.family": name,
                    "mono_font.size": size
                }
            }
        },
        "$defs": {
            "color": {
                "type": "string",
                "pattern": "^#([0-9a-fA-F]{3,4}|[0-9a-fA-F]{6}|[0-9a-fA-F]{8})$"
            }
        }
    })
}
