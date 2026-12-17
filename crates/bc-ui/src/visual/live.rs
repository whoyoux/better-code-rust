//! `BC_UI_LIVE` names the settings folder of the disposable data directory.
//! The probe changes `settings.json` and a theme as an editor would (SET-03):
//! replaced, cut in half, broken and correct again, without any button.
use super::*;
use bc_theme::Appearance;
use std::fs;

const PLUM: &str = include_str!("../../../bc-theme/themes/sliwka.json");

pub(super) fn drive(
    view: Entity<Workspace>,
    config: PathBuf,
    output: std::ffi::OsString,
    window: &mut Window,
    cx: &mut App,
) {
    view.update(cx, |ws, _| ws.color_mode = ColorMode::Dark);
    theme::apply(true, cx);
    window
        .spawn(cx, async move |cx| {
            let settings = config.join("settings.json");
            let put = |text: &str| {
                let new = config.join("settings.json.new");
                fs::write(&new, text)
                    .and_then(|()| fs::rename(&new, &settings))
                    .unwrap_or_else(|e| fail(e));
            };
            let wait = async |what: &str,
                              ready: &dyn Fn(&Workspace, &App) -> bool,
                              cx: &mut AsyncWindowContext| {
                let start = std::time::Instant::now();
                while !view.read_with(cx, |ws, cx| ready(ws, cx)) {
                    if start.elapsed() > Duration::from_secs(10) {
                        fail(format!("waited for: {what}"));
                    }
                    cx.background_executor()
                        .timer(Duration::from_millis(20))
                        .await;
                }
                eprintln!("visual-test: {what} after {:?}", start.elapsed());
            };
            let background = |cx: &App| {
                theme::store(cx)
                    .palette(Appearance::Dark)
                    .color(bc_theme::Token::Background)
            };
            let plum = r#"{"language":"pl","theme":{"dark":"sliwka"}}"#;
            fs::create_dir_all(config.join("themes")).unwrap_or_else(|e| fail(e));
            fs::write(config.join("themes/plum.json"), PLUM).unwrap_or_else(|e| fail(e));
            put(plum);
            wait(
                "the theme and the language",
                &|_, cx| {
                    background(cx).rgba() == 0x18151fff && bc_i18n::lang() == bc_i18n::Lang::Polish
                },
                cx,
            )
            .await;
            // An editor that writes in two steps, or stops halfway.
            fs::write(&settings, &plum[..30]).unwrap_or_else(|e| fail(e));
            wait(
                "the half file is reported",
                &|ws, _| ws.warning.is_some(),
                cx,
            )
            .await;
            view.read_with(cx, |_, cx| assert_eq!(background(cx).rgba(), 0x18151fff));
            let wrong = PLUM.replace("#18151F", "#1").replace("#18151f", "#1");
            assert_ne!(wrong, PLUM);
            fs::write(config.join("themes/plum.json"), wrong).unwrap_or_else(|e| fail(e));
            put(plum);
            wait(
                "the broken theme is reported",
                &|ws, _| ws.warning.as_ref().is_some_and(|w| w.contains("plum.json")),
                cx,
            )
            .await;
            view.read_with(cx, |_, cx| assert_eq!(background(cx).rgba(), 0x18151fff));
            let _ = cx.update(|window, _| {
                let frame = window.render_to_image().unwrap_or_else(|e| fail(e));
                frame.save(&output).unwrap_or_else(|e| fail(e));
            });
            let green = PLUM
                .replace("#18151F", "#152018")
                .replace("#18151f", "#152018");
            fs::write(config.join("themes/plum.json"), green).unwrap_or_else(|e| fail(e));
            wait(
                "the corrected theme",
                &|ws, cx| background(cx).rgba() == 0x152018ff && ws.warning.is_none(),
                cx,
            )
            .await;
            put(r#"{"updates":{"mode":"manual"}}"#);
            wait(
                "the default theme and language, and manual updates",
                &|ws, cx| {
                    theme::store(cx).selected(Appearance::Dark) == bc_theme::BUILTIN_DARK
                        && bc_i18n::lang() == bc_i18n::Lang::English
                        && ws.manual_updates()
                },
                cx,
            )
            .await;
            let _ = cx.update(|_, cx| cx.quit());
        })
        .detach();
}
