//! Reading color themes of VS Code (SET-09).
use bc_theme::vscode::{Imported, Part, import};
use bc_theme::{Appearance, ErrorKind, Palette, Source, ThemeStore, Token};

fn read(files: &[&str]) -> Imported {
    let parts: Vec<_> = files
        .iter()
        .map(|text| Part::parse("t.json", text).expect("a theme"))
        .collect();
    import(&parts, "file-name").expect("a theme")
}

/// The palette our own format gives for it.
fn palette(theme: &Imported) -> Palette {
    let mut store = ThemeStore::new();
    let problems = store.reload([Source::new("t.json", &theme.json)]);
    assert!(problems.is_empty(), "{problems:?}");
    store.select(theme.appearance, &theme.id).unwrap();
    store.palette(theme.appearance).clone()
}

fn color(palette: &Palette, token: Token) -> String {
    palette.color(token).to_string()
}

#[test]
fn colors_and_code_reach_every_part_of_the_window() {
    let theme = read(&[r##"{
        // Comments, "quotes" in them, and trailing commas.
        "name": "Sea /* not a comment */", "type": "dark",
        "colors": {
            "editor.background": "#102030", /* , } */
            "editor.foreground": "#e0e0e0",
            "sideBar.background": "#0c1824",
            "focusBorder": "#3090ff",
            "editor.lineHighlightBackground": "#ffffff10",
            "editorLineNumber.foreground": "#506070",
            "diffEditor.insertedTextBackground": "#00ff0030",
            "terminal.ansiRed": "#ff5050",
        },
        "tokenColors": [
            {"settings": {"foreground": "#d0d0d0"}},
            {"scope": "comment, string", "settings": {"foreground": "#708090"}},
            {"scope": ["string.quoted"], "settings": {"foreground": "#a0c0a0"}},
            {"scope": "keyword", "settings": {"foreground": "#c080c0"}},
            {"scope": "keyword.control", "settings": {"foreground": "#d090d0"}},
            {"scope": "source.js keyword.control", "settings": {"foreground": "#ffffff"}},
            {"scope": "variable", "settings": {"fontStyle": "italic"}},
        ],
    }"##]);
    assert_eq!(theme.name, "Sea /* not a comment */");
    assert_eq!(theme.id, "vscode.sea-not-a-comment");
    assert_eq!(theme.appearance, Appearance::Dark);
    let palette = palette(&theme);
    for (token, expected) in [
        (Token::Background, "#102030"),
        (Token::Foreground, "#e0e0e0"),
        (Token::SidebarBackground, "#0c1824"),
        (Token::PrimaryBackground, "#3090ff"),
        (Token::EditorBackground, "#102030"),
        (Token::EditorActiveLineBackground, "#ffffff10"),
        (Token::EditorLineNumber, "#506070"),
        (Token::DiffAddedBackground, "#00ff0030"),
        (Token::DangerBackground, "#ff5050"),
        (Token::AnsiRed, "#ff5050"),
        (Token::SyntaxComment, "#708090"),
        (Token::SyntaxString, "#a0c0a0"),
        (Token::SyntaxKeyword, "#d090d0"),
        // The rule for every keyword; a color no rule gives is the plain text.
        (Token::SyntaxDeclaration, "#c080c0"),
        (Token::SyntaxVariable, "#e0e0e0"),
    ] {
        assert_eq!(color(&palette, token), expected, "{}", token.name());
    }
}

#[test]
fn an_included_theme_lies_below_and_light_is_seen_by_its_background() {
    let base = r##"{"name":"Base","colors":{"editor.background":"#fafafa","editor.foreground":"#202020",
        "sideBar.background":"#eeeeee","terminal.ansiBlue":"#0000aa"},
        "tokenColors":[{"scope":"comment","settings":{"foreground":"#008000"}},
                       {"scope":"string","settings":{"foreground":"#aa0000"}}]}"##;
    let top = r##"{"include":"./base.json","type":"dark","colors":{"sideBar.background":"#f0f0ff","terminal.ansiBlue":null},
        "tokenColors":[{"scope":"comment","settings":{"foreground":"#707070"}}]}"##;
    assert_eq!(
        Part::parse("t", top).unwrap().include(),
        Some("./base.json")
    );
    let theme = read(&[top, base]);
    assert_eq!(theme.name, "file-name");
    assert_eq!(theme.appearance, Appearance::Light);
    let palette = palette(&theme);
    assert_eq!(color(&palette, Token::Background), "#fafafa");
    assert_eq!(color(&palette, Token::SidebarBackground), "#f0f0ff");
    assert_eq!(color(&palette, Token::SyntaxComment), "#707070");
    assert_eq!(color(&palette, Token::SyntaxString), "#aa0000");
    let builtin = Palette::builtin(Appearance::Light);
    assert_eq!(
        palette.color(Token::AnsiBlue),
        builtin.color(Token::AnsiBlue)
    );
}

#[test]
fn transparent_and_unreadable_colors_do_not_hide_text() {
    let theme = read(&[r##"{"colors":{
        "editor.background":"#202020","editor.foreground":"#dddddd",
        "sideBar.background":"#ffffff08","list.inactiveSelectionBackground":"#d8d8d8",
        "errorForeground":"#303030","descriptionForeground":"#2a2a2a",
        "editor.selectionBackground":"#dddddd","button.background":"#ffff00","button.foreground":"#ffffff"}}"##]);
    let palette = palette(&theme);
    // Solid, so that nothing shows through the window.
    assert_eq!(color(&palette, Token::SidebarBackground), "#272727");
    for token in [
        Token::ListActiveBackground,
        Token::StatusErrorForeground,
        Token::MutedForeground,
        Token::SelectionBackground,
        Token::ButtonPrimaryForeground,
    ] {
        let given = ["#d8d8d8", "#303030", "#2a2a2a", "#dddddd", "#ffffff"];
        let color = color(&palette, token);
        assert!(
            !given.contains(&color.as_str()),
            "{}: {color}",
            token.name()
        );
    }
    // Code without any rule keeps the colors of the base.
    let builtin = Palette::builtin(Appearance::Dark);
    assert_eq!(
        palette.color(Token::SyntaxKeyword),
        builtin.color(Token::SyntaxKeyword)
    );
}

#[test]
fn other_files_are_refused_with_a_reason() {
    let kind = |text: &str| match Part::parse("t.json", text) {
        Ok(part) => import(&[part], "t").unwrap_err().kind,
        Err(problem) => problem.kind,
    };
    assert_eq!(kind("{\"colors\": {"), ErrorKind::Json);
    assert_eq!(kind("{} /* open"), ErrorKind::MissingField);
    assert_eq!(kind("[]"), ErrorKind::WrongType);
    assert_eq!(kind(r#"{"name":"a package"}"#), ErrorKind::MissingField);
    assert_eq!(kind(r#"{"colors":[]}"#), ErrorKind::WrongType);
    assert_eq!(kind(r#"{"include":1}"#), ErrorKind::WrongType);
    assert_eq!(
        kind(r#"{"tokenColors":"./a.tmTheme"}"#),
        ErrorKind::WrongType
    );
    // The place of an error is the one in the file.
    let problem = Part::parse("t.json", "{ // ż\n /* a\n b */ \"a\": x }").unwrap_err();
    assert!(problem.message.contains("line 3"), "{}", problem.message);
}

#[test]
fn every_name_gives_an_identifier_of_our_format() {
    let id = |name: &str| {
        let text = format!(r##"{{"name":{name:?},"colors":{{"editor.background":"#111"}}}}"##);
        let theme = read(&[&text]);
        palette(&theme);
        theme.id
    };
    assert_eq!(id("One Dark Pro"), "vscode.one-dark-pro");
    assert_eq!(id("%name%"), "vscode.file-name");
    assert_ne!(id("日本"), id("中国"));
    assert_ne!(id(&"a".repeat(60)), id(&"a".repeat(70)));
    id(&"ż".repeat(500));
    id("  ");
}
