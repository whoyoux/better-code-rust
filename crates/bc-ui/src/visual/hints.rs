//! `BC_UI_HINTS` checks the hints of the editor (PNL-16) with mouse and
//! keyboard events and the real TypeScript server. `BC_UI_FILES` must be an
//! empty disposable folder, and `BETTER_CODE_AGENTS_DIR` a disposable one.
//!
//! `steps` installs the server from the editor's bar when it is missing, then
//! goes through a type, errors, definitions and the way back. `missing`,
//! `plan`, `installed`, `hover`, `error`, `library` and `failed` stop at that
//! picture. `large` measures typing in a big file with the server running.
use super::edit::{key, panel, path, text, with, write};
use super::long::{draw, millis, report};
use super::*;
use crate::{editor::Open, hints::Languages, settings::Step};
use gpui_kit::{Modifiers, MouseMoveEvent, PlatformInput, point};
use std::time::Instant;

const SHAPES: &str = "/** A circle, in *centimetres*. */\nexport interface Circle {\n  radius: number;\n}\n\nexport function area(circle: Circle): number {\n  return Math.PI * circle.radius ** 2;\n}\n";
// Letters of two and four bytes before the names asked about.
const MAIN: &str = "import { area } from \"./shapes\";\n\nconst \u{17c}\u{f3}\u{142}w = \"🦀\"; const wynik = area({ radius: 2 });\nconst label: string = wynik;\nexport const all = [wynik].map((one) => one.toFixed(\u{17c}\u{f3}\u{142}w.length));\n";

fn hover(at: usize, secondary: bool, view: &Entity<Workspace>, window: &mut Window, cx: &mut App) {
    let position = middle(at, view, cx);
    let modifiers = if secondary {
        Modifiers::secondary_key(cx)
    } else {
        Modifiers::default()
    };
    window.dispatch_event(
        PlatformInput::MouseMove(MouseMoveEvent {
            position,
            modifiers,
            ..Default::default()
        }),
        cx,
    );
    draw(window, cx);
}

fn middle(at: usize, view: &Entity<Workspace>, cx: &App) -> Point<Pixels> {
    let bounds = with(view, cx, |open| {
        open.editor.read(cx).range_to_bounds(&(at..at + 1))
    });
    let bounds = bounds.unwrap_or_else(|| fail("the text is not on screen"));
    point(
        bounds.left() + px(2.),
        bounds.top() + bounds.size.height / 2.,
    )
}

/// The text of the popover, with or without the mouse on it.
fn popover(view: &Entity<Workspace>, cx: &App) -> Option<String> {
    with(view, cx, |open| {
        let state = open.editor.read(cx);
        state
            .hover_popover()
            .map(|found| format!("{:?}", found.hover))
    })
}

fn selected(view: &Entity<Workspace>, cx: &App) -> String {
    with(view, cx, |open| {
        open.editor.read(cx).selected_value().to_string()
    })
}

pub(super) fn drive(
    view: Entity<Workspace>,
    output: std::ffi::OsString,
    window: &mut Window,
    cx: &mut App,
) {
    let step = std::env::var("BC_UI_HINTS").unwrap_or_default();
    let folder = PathBuf::from(
        std::env::var_os("BC_UI_FILES").unwrap_or_else(|| fail("BC_UI_HINTS needs BC_UI_FILES")),
    );
    if std::fs::read_dir(&folder).is_ok_and(|mut files| files.next().is_some()) {
        fail("BC_UI_FILES must be an empty folder");
    }
    let put = move |name: &str, text: &str| {
        std::fs::write(folder.join(name), text).unwrap_or_else(|e| fail(e));
    };
    put(
        "tsconfig.json",
        "{\"compilerOptions\": {\"strict\": true, \"noUnusedLocals\": true}}\n",
    );
    put("shapes.ts", SHAPES);
    put("main.ts", MAIN);
    window
        .spawn(cx, async move |cx| {
            macro_rules! act {
                ($f:expr) => {
                    cx.update($f).unwrap_or_else(|e| fail(e))
                };
            }
            macro_rules! wait {
                ($what:expr, $f:expr) => {{
                    let start = Instant::now();
                    while !act!($f) {
                        if start.elapsed() > Duration::from_secs(60) {
                            act!(|window, cx| save_frame(output.clone(), window, cx));
                            fail(format_args!("waited too long: {}", $what));
                        }
                        cx.background_executor()
                            .timer(Duration::from_millis(10))
                            .await;
                        act!(draw);
                    }
                }};
            }
            macro_rules! settled {
                () => {
                    wait!("the file", |_, cx| panel(&view, cx).read(cx).settled())
                };
            }
            macro_rules! errors {
                ($count:expr) => {
                    wait!(format_args!("{} errors", $count), |_, cx| with(
                        &view,
                        cx,
                        |open| open.hints.settled_errors() == Some($count)
                    ))
                };
            }
            let finish = |window: &mut Window, cx: &mut App| save_frame(output.clone(), window, cx);
            let at = |word: &str| MAIN.find(word).unwrap_or_else(|| fail(word));
            act!(draw);
            wait!("the languages", |_, cx| !cx
                .global::<Languages>()
                .known
                .is_empty());
            if step == "large" {
                let line = "export const value0: number = Math.max(12, 5); // a note\n";
                let mut code = String::new();
                for i in 0..20_000 {
                    code.push_str(&line.replace("value0", &format!("value{i}")));
                }
                put("large.ts", &code);
                act!(|_, cx| panel(&view, cx).update(cx, |p, cx| p.reveal("large.ts", cx)));
                wait!("the large file", |_, cx| panel(&view, cx)
                    .read(cx)
                    .document
                    .as_ref()
                    .is_some_and(|d| d.open().is_some()));
                settled!();
                errors!(0);
                for (name, at) in [
                    ("typing at the top", 0),
                    ("typing in the middle", code.len() / 2),
                ] {
                    let at = code[..at].rfind('\n').map_or(0, |at| at + 1);
                    act!(|window, cx| {
                        with(&view, cx, |open| open.editor.clone())
                            .update(cx, |s, cx| s.set_selected_range(at..at, cx));
                        draw(window, cx);
                    });
                    let mut frames = Vec::new();
                    for c in "let x: string = 1; ".repeat(6).chars() {
                        frames.push(act!(|window, cx| {
                            let start = Instant::now();
                            write(&c.to_string(), window, cx);
                            millis(start)
                        }));
                        // Also the frames in which problems arrive.
                        for _ in 0..3 {
                            cx.background_executor()
                                .timer(Duration::from_millis(16))
                                .await;
                            frames.push(act!(draw));
                        }
                    }
                    report(name, frames);
                }
                wait!("the problems", |_, cx| with(&view, cx, |open| open
                    .hints
                    .settled_errors()
                    .is_some_and(|errors| errors > 0)));
                act!(finish);
                return;
            }

            act!(|_, cx| panel(&view, cx).update(cx, |p, cx| p.reveal("main.ts", cx)));
            wait!("the file", |_, cx| path(&view, cx).is_some());
            settled!();
            let missing = act!(|_, cx| cx.global::<Languages>().known[0].installed.is_none());
            if step == "missing" {
                assert!(missing, "the server is installed");
                act!(finish);
                return;
            }
            if missing || step == "plan" || step == "installed" {
                act!(|_, cx| view.update(cx, |this, cx| this.show_languages(cx)));
                act!(draw);
                if step == "plan" {
                    assert!(missing);
                    act!(finish);
                    return;
                }
                if missing {
                    assert!(act!(|_, cx| matches!(
                        view.read(cx).settings.code.step,
                        Step::ConfirmInstall(_)
                    )));
                    act!(
                        |_, cx| view.update(cx, |this, cx| this.install_language("typescript", cx))
                    );
                    wait!("the installation", |_, cx| {
                        let languages = cx.global::<Languages>();
                        languages.installing.is_none() && languages.known[0].installed.is_some()
                    });
                    eprintln!("hints: installed from its publisher");
                }
                if step == "installed" {
                    act!(finish);
                    return;
                }
                act!(|window, cx| {
                    view.update(cx, |this, cx| this.close_settings(window, cx));
                    draw(window, cx);
                });
            }
            errors!(1);
            if step == "failed" {
                act!(|_, cx| panel(&view, cx).update(cx, |p, cx| p.fail_hints(cx)));
                act!(draw);
                act!(finish);
                return;
            }

            // The type of an unsaved change, past letters of two units.
            act!(|window, cx| {
                hover(at("wynik = "), false, &view, window, cx);
            });
            wait!("the type", |_, cx| popover(&view, cx)
                .is_some_and(|text| text.contains("const wynik: number")));
            if step == "hover" {
                act!(finish);
                return;
            }
            act!(|window, cx| hover(at("label"), false, &view, window, cx));
            wait!("the error", |_, cx| popover(&view, cx).is_some_and(
                |text| {
                    (text.contains("not assignable") || text.contains("ts2322"))
                        && text.contains("const label: string")
                }
            ));
            if step == "error" {
                act!(finish);
                return;
            }
            eprintln!("hints: a type and an error");
            // Repairing it in the editor takes the mark away without saving.
            act!(|window, cx| {
                let at = at("string = wynik");
                // Settings gave the keyboard to the message.
                with(&view, cx, |open| open.editor.clone()).update(cx, |s, cx| {
                    s.focus(window, cx);
                    s.set_selected_range(at..at + 6, cx);
                });
                write("number", window, cx);
            });
            errors!(0);
            act!(|window, cx| key("main-z", window, cx));
            errors!(1);
            while act!(|_, cx| view.read(cx).unsaved(cx)) {
                act!(|window, cx| key("main-z", window, cx));
            }
            assert_eq!(act!(|_, cx| text(&view, cx)), MAIN);
            eprintln!("hints: errors follow unsaved text");

            // Cmd-click in another file of the project, then back.
            let word = at("area({");
            act!(|window, cx| hover(word, true, &view, window, cx));
            // The link appears when the server has answered.
            wait!("the link", |window, cx| {
                let there = path(&view, cx).as_deref() == Some("shapes.ts");
                if !there {
                    let position = middle(word, &view, cx);
                    super::edit::press(position, Modifiers::secondary_key(cx), window, cx);
                }
                there
            });
            wait!("the definition", |_, cx| panel(&view, cx)
                .read(cx)
                .settled()
                && selected(&view, cx) == "area");
            act!(|window, cx| key(
                if cfg!(target_os = "macos") {
                    "ctrl--"
                } else {
                    "alt-left"
                },
                window,
                cx
            ));
            wait!("the way back", |_, cx| path(&view, cx).as_deref()
                == Some("main.ts")
                && panel(&view, cx).read(cx).settled());
            eprintln!("hints: a definition in another file and back");

            // F12 into the library: read only, far down the file, with types.
            act!(|window, cx| {
                let at = at("toFixed");
                with(&view, cx, |open| open.editor.clone())
                    .update(cx, |s, cx| s.set_selected_range(at..at, cx));
                draw(window, cx);
                key("f12", window, cx);
            });
            wait!("the library", |_, cx| path(&view, cx)
                .is_some_and(|path| path.ends_with("lib.es5.d.ts"))
                && panel(&view, cx).read(cx).settled()
                && selected(&view, cx) == "toFixed");
            act!(draw);
            let place = act!(|window, cx| {
                let start = with(&view, cx, |open| {
                    open.editor.read(cx).selected_range().start
                });
                let place = middle(start, &view, cx);
                assert!(
                    place.y > px(80.) && place.y < window.viewport_size().height - px(20.),
                    "the definition is not on screen: {place:?}"
                );
                write("x", window, cx);
                start
            });
            assert!(
                !act!(|_, cx| view.read(cx).unsaved(cx)),
                "a library was changed"
            );
            act!(|window, cx| hover(place, false, &view, window, cx));
            wait!("a type in the library", |_, cx| popover(&view, cx)
                .is_some_and(|text| text.contains("toFixed")));
            eprintln!("hints: the library is shown to read");
            if step == "library" {
                act!(finish);
                return;
            }
            assert_eq!(step, "steps", "unknown BC_UI_HINTS");

            // A hidden panel has no server; shown again, it works again.
            act!(|_, cx| view.update(cx, |this, cx| this.toggle_files(cx)));
            assert!(!act!(|_, cx| panel(&view, cx).read(cx).hints_run()));
            act!(|_, cx| view.update(cx, |this, cx| this.toggle_files(cx)));
            act!(|window, cx| {
                draw(window, cx);
                panel(&view, cx).update(cx, |p, cx| p.go_back(window, cx));
            });
            wait!("the file again", |_, cx| path(&view, cx).as_deref()
                == Some("main.ts")
                && panel(&view, cx).read(cx).settled());
            errors!(1);
            // Switched off, nothing is left of it.
            act!(|_, cx| {
                let engine = view.read(cx).engine.clone();
                Languages::switch("typescript", false, &engine, cx);
            });
            wait!("the end", |_, cx| !panel(&view, cx).read(cx).hints_run()
                && with(&view, cx, |open: &Open| !open.hints.attached()));
            eprintln!("hints: hidden, shown and switched off");
            act!(finish);
        })
        .detach();
}
