use bc_theme::{
    Appearance, BUILTIN_DARK, BUILTIN_LIGHT, Color, Diagnostic, ErrorKind, Overrides, Palette,
    Source, ThemeStore, Token, schema,
};

const PLUM: &str = include_str!("../themes/sliwka.json");

fn theme(id: &str, extends: &str, tokens: &str) -> Source {
    Source::new(
        format!("{id}.json"),
        format!(
            r#"{{"version":1,"id":"{id}","name":"{id}","extends":"{extends}","tokens":{{{tokens}}}}}"#
        ),
    )
}

fn color(palette: &Palette, token: Token) -> String {
    palette.color(token).to_string()
}

fn kinds(problems: &[Diagnostic]) -> Vec<ErrorKind> {
    problems.iter().map(|p| p.kind).collect()
}

/// A store with `good` selected and published.
fn with_good() -> ThemeStore {
    let mut store = ThemeStore::new();
    let good = theme("good", BUILTIN_DARK, r##""background":"#102030""##);
    assert_eq!(store.reload([good]), []);
    store.select(Appearance::Dark, "good").unwrap();
    store
}

#[test]
fn builtins_match_the_colors_of_bc_ui() {
    use Token::*;
    // Literals of `bc-ui/src/theme.rs`, in the order of its `Palette` fields,
    // followed by values its `apply` sets only on GPUI Kit.
    let fields = [
        Background,
        SidebarBackground,
        PopoverBackground,
        ChatUserBackground,
        CodeBackground,
        Foreground,
        MutedForeground,
        TextSecondary,
        Border,
        InputBorder,
        MutedBackground,
        SecondaryHoverBackground,
        ListHoverBackground,
        ListActiveBackground,
        PrimaryBackground,
        PrimaryForeground,
        PrimaryHoverBackground,
        DangerBackground,
        StatusErrorForeground,
        WarningBackground,
        StatusWarningForeground,
        StatusWarningBackground,
        SuccessBackground,
        StatusSuccessForeground,
        SelectionBackground,
        ScrollbarThumb,
        ScrollbarThumbHover,
    ];
    let dark = "000000 000000 111111 1e1e1e 0f0f0f f1f3f7 a3a3a3 8f8f8f ffffff14 ffffff1c \
                ffffff0a ffffff14 ffffff14 ffffff11 346bf1 ffffff 2f60d9 fb4149 ff6467 fe9a00 \
                ffb900 fe9a0029 00bc7d 00d492 346bf159 ffffff23 ffffff3d";
    let light = "fcfcfc fafafa ffffff ebebed f7f7f8 18181b 71717b 71717b e4e4e7 d4d4d8 \
                 f4f4f5 e4e4e7 0000000a ffffff 1b4ed8 ffffff 1945c2 fb2c36 c10007 fe9a00 \
                 bb4d00 fe9a0014 00bc7d 007a55 1b4ed859 00000023 0000003d";
    for (appearance, expected) in [(Appearance::Dark, dark), (Appearance::Light, light)] {
        let palette = Palette::builtin(appearance);
        assert_eq!(expected.split_whitespace().count(), fields.len());
        for (token, hex) in fields.iter().zip(expected.split_whitespace()) {
            assert_eq!(
                color(&palette, *token),
                format!("#{hex}"),
                "{}",
                token.name()
            );
        }
    }
}

#[test]
fn token_names_are_unique_and_listed_in_the_schema() {
    let schema = schema();
    let listed = schema["properties"]["tokens"]["properties"]
        .as_object()
        .unwrap();
    assert_eq!(listed.len(), Token::ALL.len());
    for (index, &token) in Token::ALL.iter().enumerate() {
        assert_eq!(token as usize, index);
        assert_eq!(Token::from_name(token.name()), Some(token));
        assert!(listed.contains_key(token.name()));
    }
}

#[test]
fn colors_are_parsed_strictly() {
    assert_eq!(Color::parse("#aBc").unwrap().rgba(), 0xaabbccff);
    assert_eq!(Color::parse("#abcd").unwrap().rgba(), 0xaabbccdd);
    assert_eq!(Color::parse("#01020304").unwrap().to_string(), "#01020304");
    for bad in [
        "", "#", "#12", "#12345", "#1234567", "#gggggg", "123456", "#+12345", "red", "#ąę",
    ] {
        assert_eq!(Color::parse(bad), None, "{bad}");
    }
}

#[test]
fn example_theme_inherits_missing_colors() {
    let mut store = ThemeStore::new();
    assert_eq!(store.reload([Source::new("sliwka.json", PLUM)]), []);
    store.select(Appearance::Dark, "sliwka").unwrap();
    let plum = store.palette(Appearance::Dark);
    let builtin = Palette::builtin(Appearance::Dark);

    assert_eq!(color(plum, Token::Background), "#18151f");
    assert_eq!(color(plum, Token::PopoverBackground), "#111111");
    assert_eq!(
        plum.color(Token::GitModified),
        builtin.color(Token::GitModified)
    );
    // Roles that follow a changed one.
    assert_eq!(color(plum, Token::SidebarBackground), "#18151f");
    assert_eq!(color(plum, Token::ButtonPrimaryBackground), "#825ed6");
    assert_eq!(color(plum, Token::ButtonPrimaryHoverBackground), "#7554c0");
    assert_eq!(color(plum, Token::DiffAddedBackground), "#71d4a126");
    // An explicit value beats the derived one.
    assert_eq!(color(plum, Token::DiffRemovedBackground), "#462735");

    let typography = plum.typography();
    assert_eq!(
        (typography.font_size, typography.mono_font_size),
        (15., 14.)
    );
    assert_eq!(typography.font_family, None);
}

#[test]
fn inheritance_chain_applies_child_over_parent() {
    let mut store = ThemeStore::new();
    let problems = store.reload([
        theme("child", "parent", r##""foreground":"#222222""##),
        theme(
            "parent",
            BUILTIN_LIGHT,
            r##""foreground":"#111111","background":"#eeeeee""##,
        ),
    ]);
    assert_eq!(problems, []);
    let child = store.preview("child").unwrap();
    assert_eq!(child.appearance(), Appearance::Light);
    assert_eq!(color(&child, Token::Foreground), "#222222");
    assert_eq!(color(&child, Token::Background), "#eeeeee");
    assert_eq!(color(&child, Token::Border), "#e4e4e7");
    // Preview publishes nothing.
    assert_eq!(store.revision(), 0);
    assert_eq!(store.selected(Appearance::Light), BUILTIN_LIGHT);
}

#[test]
fn cycles_and_missing_bases_are_reported() {
    let mut store = ThemeStore::new();
    let problems = store.reload([
        theme("a", "b", ""),
        theme("b", "a", ""),
        theme("self", "self", ""),
        theme("orphan", "nowhere", ""),
        theme("bad", BUILTIN_DARK, r#""background":"blue""#),
        theme("heir", "bad", ""),
    ]);
    let kind_of = |source: &str| problems.iter().find(|p| p.source == source).unwrap().kind;
    assert_eq!(kind_of("a.json"), ErrorKind::Cycle);
    assert_eq!(kind_of("b.json"), ErrorKind::Cycle);
    assert_eq!(kind_of("self.json"), ErrorKind::Cycle);
    assert_eq!(kind_of("orphan.json"), ErrorKind::MissingBase);
    assert_eq!(kind_of("bad.json"), ErrorKind::InvalidColor);
    assert_eq!(kind_of("heir.json"), ErrorKind::InvalidBase);
    assert!(problems.iter().any(|p| p.message.contains("a → b → a")));
    assert!(
        store.themes().all(|info| info.source.is_none()),
        "only the built-ins are usable"
    );
}

#[test]
fn every_invalid_field_is_located() {
    let mut store = ThemeStore::new();
    let problems = store.reload([Source::new(
        "x.json",
        r##"{"version":1,"id":"builtin.x","name":" ","colour":1,
            "tokens":{"app.git.added":"#zz","app.nope":"#000"},
            "typography":{"font.size":200,"mono_font.family":5,"radius":1}}"##,
    )]);
    let mut found: Vec<_> = problems.iter().map(|p| (p.path.as_str(), p.kind)).collect();
    found.sort_by_key(|(path, _)| *path);
    assert_eq!(
        found,
        [
            ("colour", ErrorKind::UnknownField),
            ("extends", ErrorKind::MissingField),
            ("id", ErrorKind::InvalidId),
            ("name", ErrorKind::OutOfRange),
            ("tokens.app.git.added", ErrorKind::InvalidColor),
            ("tokens.app.nope", ErrorKind::UnknownToken),
            ("typography.font.size", ErrorKind::OutOfRange),
            ("typography.mono_font.family", ErrorKind::WrongType),
            ("typography.radius", ErrorKind::UnknownField),
        ]
    );
    assert!(problems[0].to_string().starts_with("x.json: "));
}

#[test]
fn documents_are_strict() {
    let mut store = ThemeStore::new();
    let mut parse = |text: &str| kinds(&store.reload([Source::new("x.json", text)]));
    let repeated = r##"{"version":1,"id":"x","name":"x","extends":"builtin.dark",
        "tokens":{"background":"#000","background":"#fff"}}"##;
    assert_eq!(parse(repeated), [ErrorKind::Json]);
    assert_eq!(parse("{ // comment\n}"), [ErrorKind::Json]);
    assert_eq!(parse("{} {}"), [ErrorKind::Json]);
    assert_eq!(parse("[]"), [ErrorKind::WrongType]);
    assert_eq!(
        parse(r#"{"version":2,"future":true}"#),
        [ErrorKind::UnsupportedVersion]
    );
    // A byte order mark and `$schema` are fine.
    let marked = format!(
        "\u{feff}{}",
        PLUM.replacen('{', r#"{"$schema":"./theme.schema.json","#, 1)
    );
    assert_eq!(parse(&marked), []);
}

#[test]
fn duplicate_ids_reject_both_files() {
    let mut store = ThemeStore::new();
    let mut copy = theme("twin", BUILTIN_DARK, "");
    copy.name = "copy.json".into();
    let problems = store.reload([theme("twin", BUILTIN_DARK, ""), copy]);
    assert_eq!(kinds(&problems), [ErrorKind::DuplicateId; 2]);
    assert!(store.preview("twin").is_err());
}

#[test]
fn broken_data_keeps_the_previous_palette() {
    let broken = [
        Source::new("good.json", "{"),
        theme("good", BUILTIN_DARK, r##""background":"#12""##),
        theme("good", "nowhere", ""),
        theme("good", "good", ""),
        theme("good", BUILTIN_LIGHT, ""),
    ];
    let mut store = with_good();
    let (palette, revision) = (store.palette(Appearance::Dark).clone(), store.revision());
    for source in broken {
        let text = source.json.clone();
        assert!(!store.reload([source]).is_empty(), "{text}");
        assert_eq!(store.palette(Appearance::Dark), &palette, "{text}");
        assert_eq!(store.revision(), revision, "{text}");
    }
    // A deleted file behaves the same and suggests the built-in.
    let problems = store.reload([]);
    assert_eq!(kinds(&problems), [ErrorKind::Unavailable]);
    assert!(problems[0].message.contains(BUILTIN_DARK));
    assert_eq!(store.palette(Appearance::Dark), &palette);

    // The repaired file is applied again.
    let fixed = theme("good", BUILTIN_DARK, r##""background":"#405060""##);
    assert_eq!(store.reload([fixed]), []);
    assert_eq!(
        color(store.palette(Appearance::Dark), Token::Background),
        "#405060"
    );
    assert_eq!(store.revision(), revision + 1);
}

#[test]
fn a_broken_file_does_not_block_other_themes() {
    let mut store = with_good();
    let problems = store.reload([
        Source::new("junk.json", "nope"),
        theme("good", BUILTIN_DARK, r##""background":"#405060""##),
    ]);
    assert_eq!(kinds(&problems), [ErrorKind::Json]);
    assert_eq!(
        color(store.palette(Appearance::Dark), Token::Background),
        "#405060"
    );
}

#[test]
fn saved_selection_is_applied_once_its_file_loads() {
    let mut store = ThemeStore::new();
    assert_eq!(
        store.select(Appearance::Dark, "late").unwrap_err().kind,
        ErrorKind::Unavailable
    );
    assert_eq!(
        store.palette(Appearance::Dark),
        &Palette::builtin(Appearance::Dark)
    );
    let late = theme("late", BUILTIN_DARK, r##""background":"#010203""##);
    assert_eq!(store.reload([late]), []);
    assert_eq!(
        color(store.palette(Appearance::Dark), Token::Background),
        "#010203"
    );
}

#[test]
fn light_and_dark_selections_are_independent() {
    let mut store = with_good();
    let error = store.select(Appearance::Light, "good").unwrap_err();
    assert_eq!(error.kind, ErrorKind::WrongAppearance);
    assert_eq!(
        store.palette(Appearance::Light),
        &Palette::builtin(Appearance::Light)
    );
    assert_eq!(
        color(store.palette(Appearance::Dark), Token::Background),
        "#102030"
    );
}

#[test]
fn overrides_change_one_color_and_reject_bad_input() {
    let mut store = ThemeStore::new();
    let overrides = r##"{"primary.background":"#7051D5","app.git.modified":"#E8A64A",
        "font.size":16}"##;
    store.set_overrides(Overrides::parse(overrides).unwrap());
    let palette = store.palette(Appearance::Dark).clone();
    assert_eq!(color(&palette, Token::PrimaryBackground), "#7051d5");
    assert_eq!(color(&palette, Token::Ring), "#7051d5");
    assert_eq!(color(&palette, Token::SelectionBackground), "#7051d559");
    assert_eq!(color(&palette, Token::GitModified), "#e8a64a");
    assert_eq!(palette.typography().font_size, 16.);
    assert_eq!(
        color(store.palette(Appearance::Light), Token::GitModified),
        "#e8a64a"
    );

    // Invalid settings never reach the store, so the palette stays.
    let errors =
        Overrides::parse(r##"{"background":"#fff","app.nope":"#000","border":1}"##).unwrap_err();
    assert_eq!(errors.len(), 2);
    assert!(errors.iter().all(|e| e.source == "theme_overrides"));
    assert!(Overrides::parse(r##"{"border":"#000","border":"#111"}"##).is_err());
    assert_eq!(store.palette(Appearance::Dark), &palette);

    // Removing the overrides restores the theme.
    store.set_overrides(Overrides::default());
    assert_eq!(
        store.palette(Appearance::Dark),
        &Palette::builtin(Appearance::Dark)
    );
}

#[test]
fn overrides_apply_while_the_theme_file_is_broken() {
    let mut store = with_good();
    store.reload([Source::new("good.json", "{")]);
    store.set_overrides(Overrides::parse(r##"{"foreground":"#abcdef"}"##).unwrap());
    let palette = store.palette(Appearance::Dark);
    assert_eq!(color(palette, Token::Background), "#102030");
    assert_eq!(color(palette, Token::Foreground), "#abcdef");
}
