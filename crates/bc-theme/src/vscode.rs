//! Reads a color theme of VS Code (SET-09) and writes it in our own format.
//!
//! `colors` become the tokens of the window and the editor, `tokenColors` the
//! `app.syntax.*` ones. VS Code has hundreds of roles and our window other
//! parts than its own, so a color is used where its text stays readable; what
//! is missing is made from the theme's own background and text, then from the
//! defaults of VS Code. No disk access: the caller follows `include`.
use bc_i18n::theme as t;
use serde_json::{Map, Value, json};

use crate::theme::{BUILTIN_DARK, BUILTIN_LIGHT, FORMAT_VERSION, MAX_NAME_CHARS};
use crate::{Appearance, Color, Diagnostic, ErrorKind, Token};

/// Identifiers of imported themes start with it, so that an import never
/// replaces a theme the user wrote.
pub const ID_PREFIX: &str = "vscode.";

/// One file of a theme: the chosen one or one it includes.
#[derive(Clone, Debug)]
pub struct Part {
    source: String,
    root: Map<String, Value>,
}

impl Part {
    /// Accepts comments and trailing commas, as VS Code does.
    pub fn parse(source: &str, text: &str) -> Result<Self, Diagnostic> {
        let fail = |path: &str, kind, message: String| Diagnostic::new(source, path, kind, message);
        let text = plain_json(text.strip_prefix('\u{feff}').unwrap_or(text));
        // Themes repeat keys and VS Code takes the last one, so does serde_json.
        let value: Value = serde_json::from_str(&text).map_err(|e| {
            fail(
                "",
                ErrorKind::Json,
                t::invalid_json(e.line(), e.column(), &e),
            )
        })?;
        let Value::Object(root) = value else {
            return Err(fail("", ErrorKind::WrongType, t::object_expected().into()));
        };
        for (key, good) in [
            ("include", root.get("include").is_none_or(Value::is_string)),
            ("colors", root.get("colors").is_none_or(Value::is_object)),
        ] {
            if !good {
                let message = match key {
                    "include" => t::text_expected(),
                    _ => t::object_expected(),
                };
                return Err(fail(key, ErrorKind::WrongType, message.into()));
            }
        }
        match root.get("tokenColors") {
            None | Some(Value::Array(_)) => {}
            Some(_) => {
                return Err(fail(
                    "tokenColors",
                    ErrorKind::WrongType,
                    t::token_colors_in_a_file().into(),
                ));
            }
        }
        Ok(Self {
            source: source.into(),
            root,
        })
    }

    /// The file this one is based on, relative to its own folder.
    pub fn include(&self) -> Option<&str> {
        self.root.get("include")?.as_str()
    }
}

/// A theme in our format, ready to be saved.
#[derive(Clone, Debug)]
pub struct Imported {
    pub id: String,
    pub name: String,
    pub appearance: Appearance,
    pub json: String,
}

/// `parts` starts with the chosen file; each one is included by the previous.
/// `file` names the theme when it has no name of its own.
pub fn import(parts: &[Part], file: &str) -> Result<Imported, Diagnostic> {
    let source = parts.first().map_or(file, |part| &part.source);
    let theme = Theme::new(parts);
    if theme.colors.is_empty() && theme.rules.is_empty() {
        return Err(Diagnostic::new(
            source,
            "",
            ErrorKind::MissingField,
            t::not_a_vscode_theme(),
        ));
    }
    let named = parts
        .first()
        .and_then(|part| part.root.get("name")?.as_str())
        .map(clean)
        // `%name%` stands for a text in another file of the extension.
        .filter(|name| !name.is_empty() && !name.starts_with('%'));
    let name = named.unwrap_or_else(|| clean(file));
    let name = if name.is_empty() {
        "VS Code".into()
    } else {
        name
    };
    let declared = parts
        .iter()
        .find_map(|part| part.root.get("type")?.as_str());
    let appearance = theme.appearance(declared);
    let tokens: Map<String, Value> = theme
        .tokens(appearance)
        .into_iter()
        .map(|(token, color)| (token.name().into(), color.to_string().into()))
        .collect();
    let id = format!("{ID_PREFIX}{}", slug(&name));
    let json = json!({
        "version": FORMAT_VERSION,
        "id": id,
        "name": name,
        "extends": match appearance {
            Appearance::Dark => BUILTIN_DARK,
            Appearance::Light => BUILTIN_LIGHT,
        },
        "tokens": tokens,
    });
    Ok(Imported {
        id,
        name,
        appearance,
        json: format!("{json:#}\n"),
    })
}

fn clean(name: &str) -> String {
    let name: String = name.chars().filter(|c| !c.is_control()).collect();
    name.trim().chars().take(MAX_NAME_CHARS).collect()
}

/// Letters other than a–z cannot be in an identifier, so a hash of the name
/// keeps two such names apart.
fn slug(name: &str) -> String {
    let mut slug = String::new();
    for c in name.chars() {
        if c.is_ascii_alphanumeric() {
            slug.push(c.to_ascii_lowercase());
        } else if !slug.is_empty() && !slug.ends_with('-') {
            slug.push('-');
        }
    }
    let exact = name.is_ascii() && slug.len() <= 40;
    slug.truncate(40);
    let slug = slug.trim_end_matches('-');
    if exact && !slug.is_empty() {
        return slug.into();
    }
    let hash = name.bytes().fold(0x811c_9dc5_u32, |hash, byte| {
        (hash ^ u32::from(byte)).wrapping_mul(0x0100_0193)
    });
    format!("{slug}-{hash:08x}").trim_start_matches('-').into()
}

/// Replaces comments and trailing commas with spaces: the line and column of
/// an error stay true.
fn plain_json(text: &str) -> String {
    #[derive(PartialEq)]
    enum In {
        Code,
        Text,
        Line,
        Block,
    }
    let mut out: Vec<u8> = text.into();
    let mut state = In::Code;
    // The last comma with nothing but space after it.
    let mut comma = None;
    let mut at = 0;
    while at < out.len() {
        let (byte, next) = (out[at], out.get(at + 1).copied());
        match state {
            In::Text => match byte {
                b'\\' => at += 1,
                b'"' => state = In::Code,
                _ => {}
            },
            In::Line if byte == b'\n' => state = In::Code,
            In::Block if byte == b'*' && next == Some(b'/') => {
                out[at..at + 2].fill(b' ');
                at += 1;
                state = In::Code;
            }
            In::Line | In::Block => {
                if !byte.is_ascii_whitespace() {
                    out[at] = b' ';
                }
            }
            In::Code if byte == b'/' && matches!(next, Some(b'/' | b'*')) => {
                state = if next == Some(b'/') {
                    In::Line
                } else {
                    In::Block
                };
                out[at..at + 2].fill(b' ');
                at += 1;
            }
            In::Code => match byte {
                b',' => comma = Some(at),
                b'}' | b']' => {
                    if let Some(comma) = comma.take() {
                        out[comma] = b' ';
                    }
                }
                _ if byte.is_ascii_whitespace() => {}
                _ => {
                    comma = None;
                    if byte == b'"' {
                        state = In::Text;
                    }
                }
            },
        }
        at += 1;
    }
    // Only whole comments became spaces, so the text is still UTF-8.
    String::from_utf8(out).unwrap_or_default()
}

/// The parts laid over one another.
struct Theme<'a> {
    colors: std::collections::HashMap<&'a str, Color>,
    /// Scope selectors with their color, later ones win.
    rules: Vec<(&'a str, Color)>,
    /// The color of code no rule names.
    plain: Option<Color>,
}

impl<'a> Theme<'a> {
    fn new(parts: &'a [Part]) -> Self {
        let mut theme = Self {
            colors: Default::default(),
            rules: Vec::new(),
            plain: None,
        };
        let color = |value: &Value| value.as_str().and_then(Color::parse);
        for part in parts.iter().rev() {
            for (key, value) in part
                .root
                .get("colors")
                .and_then(Value::as_object)
                .into_iter()
                .flatten()
            {
                match color(value) {
                    Some(color) => theme.colors.insert(key, color),
                    // `null` and "default" take back what was included.
                    None => theme.colors.remove(key.as_str()),
                };
            }
            let rules = part.root.get("tokenColors").and_then(Value::as_array);
            for rule in rules.into_iter().flatten() {
                let Some(color) = rule
                    .get("settings")
                    .and_then(|settings| settings.get("foreground"))
                    .and_then(color)
                else {
                    continue;
                };
                let mut add = |scopes: &'a str| {
                    theme
                        .rules
                        .extend(scopes.split(',').map(|scope| (scope.trim(), color)));
                };
                match rule.get("scope") {
                    None => theme.plain = Some(color),
                    Some(Value::String(scopes)) => add(scopes),
                    Some(Value::Array(list)) => list.iter().filter_map(Value::as_str).for_each(add),
                    Some(_) => {}
                }
            }
        }
        theme
    }

    /// The background decides: VS Code reads light or dark from the extension,
    /// and `type` in the file may be missing or wrong.
    fn appearance(&self, declared: Option<&str>) -> Appearance {
        let dark = match (self.colors.get("editor.background"), declared) {
            (Some(background), _) => background.luminance() < 0.18,
            (None, Some(declared)) => !declared.to_ascii_lowercase().contains("light"),
            (None, None) => self
                .colors
                .get("editor.foreground")
                .or(self.plain.as_ref())
                .is_none_or(|text| text.luminance() > 0.18),
        };
        if dark {
            Appearance::Dark
        } else {
            Appearance::Light
        }
    }

    /// The color of a scope: the most exact rule, the last of equal ones.
    /// Rules for one language (`source.js …`) are left out.
    fn scope(&self, scope: &str) -> Option<Color> {
        self.rules
            .iter()
            .filter(|(rule, _)| {
                !rule.is_empty()
                    && scope
                        .strip_prefix(rule)
                        .is_some_and(|rest| rest.is_empty() || rest.starts_with('.'))
            })
            .max_by_key(|(rule, _)| rule.len())
            .map(|(_, color)| *color)
    }

    fn tokens(&self, appearance: Appearance) -> Vec<(Token, Color)> {
        use Token::*;
        let dark = appearance == Appearance::Dark;
        let builtin = |token: Token| token.builtin(appearance);
        let either = |on_dark: u32, on_light: u32| {
            Color::from_rgba(if dark { on_dark } else { on_light } << 8 | 0xff)
        };
        let (white, black) = (Color::from_rgba(0xffffffff), Color::from_rgba(0x000000ff));
        let listed = |keys: &[&str]| -> Vec<Color> {
            keys.iter()
                .filter_map(|key| self.colors.get(key).copied())
                .collect()
        };

        let canvas = listed(&["editor.background"])
            .first()
            .map_or(either(0x1e1e1e, 0xffffff), |color| {
                color.over(if dark { black } else { white })
            });
        let text = listed(&["editor.foreground", "foreground"])
            .into_iter()
            .chain(self.plain)
            .map(|color| color.over(canvas))
            .find(|color| color.contrast(canvas) >= 3.)
            .unwrap_or_else(|| {
                let usual = either(0xcccccc, 0x333333);
                if usual.contrast(canvas) >= 4.5 {
                    usual
                } else {
                    best(&[white, black], canvas)
                }
            });
        // A quiet theme stays quiet, but no text of ours falls far below it.
        let readable = 4.5_f32.min(text.contrast(canvas) * 0.8);
        // The text color as a thin layer, for what VS Code has no color for.
        let layer = |alpha: u8| text.with_alpha(alpha);
        // Where text is shown: solid, readable, and not further than `most`
        // from the canvas.
        let surface = |keys: &[&str], least: f32, most: f32, otherwise: Color| {
            listed(keys)
                .into_iter()
                .map(|color| color.over(canvas))
                .find(|color| {
                    text.contrast(*color) >= readable
                        && (least..=most).contains(&color.contrast(canvas))
                })
                .unwrap_or_else(|| otherwise.over(canvas))
        };
        let sidebar = surface(&["sideBar.background"], 1., 21., canvas);
        let card = surface(
            &[
                "editorWidget.background",
                "menu.background",
                "dropdown.background",
                "input.background",
            ],
            1.,
            2.,
            layer(0x0c),
        );
        let legible = |color: Color| {
            [canvas, sidebar, card]
                .into_iter()
                .fold(color.over(canvas), |color, back| {
                    color.towards(text, back, readable)
                })
        };
        // A layer over the sidebar and menus that leaves the text readable.
        let row = |keys: &[&str], least: f32, otherwise: Color| {
            listed(keys)
                .into_iter()
                .find(|color| {
                    [sidebar, card]
                        .iter()
                        .all(|back| text.contrast(color.over(*back)) >= readable)
                        && color.over(sidebar).contrast(sidebar) >= least
                })
                .unwrap_or(otherwise)
        };
        let line = |keys: &[&str], otherwise: Color| {
            listed(keys)
                .into_iter()
                .find(|color| {
                    let seen = color.over(canvas);
                    (1.06..=1.75).contains(&seen.contrast(canvas))
                        && color.over(card).contrast(card) >= 1.03
                })
                .unwrap_or(otherwise)
        };
        let colored = |keys: &[&str], usual: Color, fits: fn(Color) -> bool| {
            listed(keys)
                .into_iter()
                .map(|color| color.over(canvas))
                .find(|color| fits(*color) && color.contrast(canvas) >= 2.)
                .unwrap_or(usual)
        };
        // What stands on a filled button.
        let on = |fill: Color, keys: &[&str]| {
            listed(keys)
                .into_iter()
                .chain([white, canvas, black])
                .map(|color| color.over(fill))
                .find(|color| color.contrast(fill) >= 3.9)
                .unwrap_or_else(|| best(&[white, black], fill))
        };

        let accents = listed(&[
            "focusBorder",
            "button.background",
            "activityBarBadge.background",
            "textLink.foreground",
            "badge.background",
        ]);
        let accent = accents
            .into_iter()
            .map(|color| color.over(canvas))
            .find(|color| color.contrast(canvas) >= 2.9 && color.chroma() >= 24)
            .unwrap_or(builtin(PrimaryBackground));
        let button = listed(&["button.background"])
            .into_iter()
            .map(|color| color.over(canvas))
            .find(|color| color.contrast(canvas) >= 1.25)
            .unwrap_or(accent);
        let on_button = on(button, &["button.foreground"]);
        let button_hover = listed(&["button.hoverBackground"])
            .into_iter()
            .map(|color| color.over(canvas))
            .find(|color| on_button.contrast(*color) >= 3.)
            .unwrap_or(button.shade());
        // Many themes repeat the text color here.
        let muted = listed(&["descriptionForeground"])
            .into_iter()
            .map(|color| color.over(canvas))
            .find(|color| color.contrast(canvas) <= text.contrast(canvas) * 0.85)
            .unwrap_or(layer(0xb0).over(canvas));
        let border = line(
            &[
                "panel.border",
                "sideBar.border",
                "editorGroup.border",
                "widget.border",
            ],
            layer(0x24),
        );

        let danger = colored(
            &[
                "errorForeground",
                "editorError.foreground",
                "terminal.ansiRed",
            ],
            builtin(DangerBackground),
            |c| c.is_mostly(0),
        );
        let warning = colored(
            &[
                "editorWarning.foreground",
                "list.warningForeground",
                "terminal.ansiYellow",
            ],
            builtin(WarningBackground),
            |c| c.chroma() >= 40 && !c.is_mostly(2),
        );
        let success = colored(
            &[
                "terminal.ansiGreen",
                "testing.iconPassed",
                "gitDecoration.addedResourceForeground",
            ],
            builtin(SuccessBackground),
            |c| c.is_mostly(1),
        );
        let git = |key: &str, usual: Color| {
            let color = listed(&[key]).first().copied().unwrap_or(usual);
            color.over(sidebar).towards(text, sidebar, 3.)
        };
        let diff = |keys: &[&str], usual: u32| {
            listed(keys)
                .into_iter()
                .find(|color| {
                    let seen = color.over(canvas);
                    text.contrast(seen) >= readable.min(3.5) && seen.contrast(canvas) >= 1.05
                })
                .unwrap_or(Color::from_rgba(usual))
        };
        let selection = listed(&["editor.selectionBackground"])
            .into_iter()
            .chain([either(0x264f78, 0xadd6ff)])
            .find(|color| {
                let seen = color.over(canvas);
                text.contrast(seen) >= 3. && seen.contrast(canvas) >= 1.08
            })
            .unwrap_or(accent.with_alpha(0x59));
        let git_added = git(
            "gitDecoration.addedResourceForeground",
            either(0x81b88b, 0x587c0c),
        );
        let git_removed = git(
            "gitDecoration.deletedResourceForeground",
            either(0xc74e39, 0xad0707),
        );

        let mut tokens = vec![
            (Background, canvas),
            (Foreground, text),
            (Border, border),
            (
                InputBorder,
                line(&["input.border", "dropdown.border"], layer(0x33)),
            ),
            (Ring, accent),
            (Caret, colored(&["editorCursor.foreground"], text, |_| true)),
            (SelectionBackground, selection),
            (
                Link,
                legible(
                    listed(&["textLink.foreground"])
                        .first()
                        .copied()
                        .unwrap_or(accent),
                ),
            ),
            (
                TitleBarBackground,
                surface(&["titleBar.activeBackground"], 1., 21., canvas),
            ),
            (SidebarBackground, sidebar),
            (
                SidebarForeground,
                listed(&["sideBar.foreground"])
                    .first()
                    .map_or(text, |c| c.over(sidebar).towards(text, sidebar, readable)),
            ),
            (SidebarBorder, line(&["sideBar.border"], border)),
            (PopoverBackground, card),
            (MutedBackground, layer(0x0d)),
            (MutedForeground, legible(muted)),
            (SecondaryHoverBackground, layer(0x1a)),
            (
                ListHoverBackground,
                row(&["list.hoverBackground"], 1.06, layer(0x12)),
            ),
            (
                ListActiveBackground,
                row(
                    &[
                        "list.inactiveSelectionBackground",
                        "list.activeSelectionBackground",
                    ],
                    1.08,
                    layer(0x1c),
                ),
            ),
            (PrimaryBackground, accent),
            (
                PrimaryForeground,
                on(
                    accent,
                    &["button.foreground", "activityBarBadge.foreground"],
                ),
            ),
            (ButtonPrimaryBackground, button),
            (ButtonPrimaryForeground, on_button),
            (ButtonPrimaryHoverBackground, button_hover),
            (ButtonPrimaryActiveBackground, button_hover),
            (DangerBackground, danger),
            (DangerForeground, on(danger, &[])),
            (WarningBackground, warning),
            (SuccessBackground, success),
            (StatusErrorForeground, legible(danger)),
            (StatusWarningForeground, legible(warning)),
            (StatusSuccessForeground, legible(success)),
            (
                ScrollbarThumb,
                line(&["scrollbarSlider.background"], layer(0x28)),
            ),
            (
                ScrollbarThumbHover,
                line(&["scrollbarSlider.hoverBackground"], layer(0x46)),
            ),
            (
                ChatUserBackground,
                surface(
                    &["chat.requestBubbleBackground", "chat.requestBackground"],
                    1.08,
                    1.6,
                    layer(0x16),
                ),
            ),
            (
                CodeBackground,
                surface(&["textCodeBlock.background"], 1.03, 1.35, layer(0x0a)),
            ),
            (GitAdded, git_added),
            (
                GitModified,
                git(
                    "gitDecoration.modifiedResourceForeground",
                    either(0xe2c08d, 0x895503),
                ),
            ),
            (GitRemoved, git_removed),
            (
                GitConflict,
                git(
                    "gitDecoration.conflictingResourceForeground",
                    either(0xe4676b, 0xad0707),
                ),
            ),
            (
                GitUntracked,
                git(
                    "gitDecoration.untrackedResourceForeground",
                    either(0x73c991, 0x007100),
                ),
            ),
            (
                DiffAddedBackground,
                diff(
                    &[
                        "diffEditor.insertedLineBackground",
                        "diffEditor.insertedTextBackground",
                    ],
                    0x9ccc2c33,
                ),
            ),
            (
                DiffRemovedBackground,
                diff(
                    &[
                        "diffEditor.removedLineBackground",
                        "diffEditor.removedTextBackground",
                    ],
                    0xff000033,
                ),
            ),
            (EditorBackground, canvas),
            (
                EditorActiveLineBackground,
                listed(&["editor.lineHighlightBackground"])
                    .into_iter()
                    .find(|color| {
                        let seen = color.over(canvas);
                        seen != canvas && text.contrast(seen) >= 3.
                    })
                    .unwrap_or(layer(0x0a)),
            ),
            (
                EditorLineNumber,
                listed(&["editorLineNumber.foreground"])
                    .first()
                    .map_or(layer(0x80), |c| *c)
                    .over(canvas),
            ),
            (
                EditorActiveLineNumber,
                listed(&["editorLineNumber.activeForeground"])
                    .first()
                    .map_or(text, |c| *c)
                    .over(canvas),
            ),
            (
                TerminalBackground,
                listed(&["terminal.background"])
                    .first()
                    .map_or(canvas, |c| c.over(canvas)),
            ),
        ];
        // Used exactly as the theme has them.
        for (token, key) in [
            (TerminalForeground, "terminal.foreground"),
            (TerminalCursor, "terminalCursor.foreground"),
            (TerminalSelectionBackground, "terminal.selectionBackground"),
            (AnsiBlack, "terminal.ansiBlack"),
            (AnsiRed, "terminal.ansiRed"),
            (AnsiGreen, "terminal.ansiGreen"),
            (AnsiYellow, "terminal.ansiYellow"),
            (AnsiBlue, "terminal.ansiBlue"),
            (AnsiMagenta, "terminal.ansiMagenta"),
            (AnsiCyan, "terminal.ansiCyan"),
            (AnsiWhite, "terminal.ansiWhite"),
            (AnsiBrightBlack, "terminal.ansiBrightBlack"),
            (AnsiBrightRed, "terminal.ansiBrightRed"),
            (AnsiBrightGreen, "terminal.ansiBrightGreen"),
            (AnsiBrightYellow, "terminal.ansiBrightYellow"),
            (AnsiBrightBlue, "terminal.ansiBrightBlue"),
            (AnsiBrightMagenta, "terminal.ansiBrightMagenta"),
            (AnsiBrightCyan, "terminal.ansiBrightCyan"),
            (AnsiBrightWhite, "terminal.ansiBrightWhite"),
        ] {
            tokens.extend(listed(&[key]).first().map(|color| (token, *color)));
        }
        // With no rule at all the code keeps the colors of the base.
        if !self.rules.is_empty() {
            let mut keyword = None;
            for (token, scopes) in SCOPES {
                let color = scopes
                    .iter()
                    .find_map(|scope| self.scope(scope))
                    .map(|color| color.over(canvas));
                if token == SyntaxKeyword {
                    keyword = color;
                }
                let color = color.or(match token {
                    SyntaxDeclaration | SyntaxTag => keyword,
                    _ => None,
                });
                tokens.push((token, color.unwrap_or(text)));
            }
        }
        tokens
    }
}

/// Scopes that stand for each color of code, the best first. They are the ones
/// `code::kind_of` in bc-ui turns into these tokens.
const SCOPES: [(Token, &[&str]); 12] = [
    (
        Token::SyntaxComment,
        &["comment.line", "punctuation.definition.comment"],
    ),
    (Token::SyntaxKeyword, &["keyword.control", "storage"]),
    (
        Token::SyntaxDeclaration,
        &["storage.type", "storage.modifier", "keyword.other"],
    ),
    (Token::SyntaxTag, &["entity.name.tag"]),
    (Token::SyntaxString, &["string.quoted.double"]),
    (Token::SyntaxNumber, &["constant.numeric"]),
    (
        Token::SyntaxConstant,
        &["constant.language", "constant.other", "variable.language"],
    ),
    (
        Token::SyntaxProperty,
        &[
            "support.type.property-name.json",
            "meta.object-literal.key",
            "variable.other.property",
            "entity.other.attribute-name",
            "variable.other",
        ],
    ),
    (
        Token::SyntaxFunction,
        &[
            "entity.name.function",
            "support.function",
            "meta.function-call",
        ],
    ),
    (
        Token::SyntaxType,
        &[
            "entity.name.type",
            "entity.name.class",
            "support.class",
            "support.type",
        ],
    ),
    (Token::SyntaxVariable, &["variable.other.readwrite"]),
    (Token::SyntaxOperator, &["keyword.operator"]),
];

fn best(colors: &[Color], back: Color) -> Color {
    let most = |a: &&Color, b: &&Color| a.contrast(back).total_cmp(&b.contrast(back));
    colors
        .iter()
        .copied()
        .max_by(|a, b| most(&a, &b))
        .unwrap_or(back)
}

impl Color {
    /// What is seen when this color lies on a solid one.
    fn over(self, back: Self) -> Self {
        let [r, g, b, a] = self.rgba().to_be_bytes();
        let [back_r, back_g, back_b, _] = back.rgba().to_be_bytes();
        let mix = |top: u8, under: u8| {
            let (top, under, a) = (u32::from(top), u32::from(under), u32::from(a));
            ((top * a + under * (255 - a) + 127) / 255) as u8
        };
        Self::from_rgba(u32::from_be_bytes([
            mix(r, back_r),
            mix(g, back_g),
            mix(b, back_b),
            0xff,
        ]))
    }

    /// Moved to `text` as far as `least` contrast on `back` needs.
    fn towards(self, text: Self, back: Self, least: f32) -> Self {
        (0..=10)
            .map(|step| text.with_alpha((step * 51 / 2) as u8).over(self))
            .find(|color| color.contrast(back) >= least)
            .unwrap_or(text)
    }

    /// Relative luminance (WCAG).
    fn luminance(self) -> f32 {
        let [r, g, b, _] = self.rgba().to_be_bytes().map(|channel| {
            let c = f32::from(channel) / 255.;
            if c <= 0.04045 {
                c / 12.92
            } else {
                ((c + 0.055) / 1.055).powf(2.4)
            }
        });
        0.2126 * r + 0.7152 * g + 0.0722 * b
    }

    /// From 1 to 21 (WCAG), between solid colors.
    fn contrast(self, other: Self) -> f32 {
        let (a, b) = (self.luminance(), other.luminance());
        (a.max(b) + 0.05) / (a.min(b) + 0.05)
    }

    /// Zero for gray.
    fn chroma(self) -> u8 {
        let [r, g, b, _] = self.rgba().to_be_bytes();
        r.max(g).max(b) - r.min(g).min(b)
    }

    /// Red, green or blue (0 to 2) is the strongest part of a colorful color.
    fn is_mostly(self, channel: usize) -> bool {
        let channels = self.rgba().to_be_bytes();
        self.chroma() >= 40 && channels[..3].iter().all(|c| *c <= channels[channel])
    }
}
