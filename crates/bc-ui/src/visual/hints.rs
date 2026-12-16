//! `BC_UI_HINTS` checks the hints of the editor (PNL-16) with mouse and
//! keyboard events and the real TypeScript server. `BC_UI_FILES` must be an
//! empty disposable folder, and `BETTER_CODE_AGENTS_DIR` a disposable one.
//!
//! `steps` installs the server from the editor's bar when it is missing, then
//! goes through a type, errors, definitions and the way back. `missing`,
//! `plan`, `installed`, `hover`, `error`, `library` and `failed` stop at that
//! picture. `large` measures typing in a big file with the server running.
//!
//! `write` goes through proposals with an import, arguments, usages, repairs
//! and a new name in many files, with the server installed. `menu`,
//! `arguments`, `usages`, `fixes`, `rename`, `preview` and `renamed` stop at
//! that picture.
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

const WRITING: [&str; 8] = [
    "write",
    "menu",
    "arguments",
    "usages",
    "fixes",
    "rename",
    "preview",
    "renamed",
];
/// A letter of four bytes before the name, and Windows line ends.
const OTHER: &str = "import { area } from \"./shapes\";\r\n\r\nexport const s = \"🦀\"; export const o = { area, all: area({ radius: 1 }) };\r\n";
const EMPTY: &str = "export {};\n\nconst big = 5;\n";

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
    let disk_folder = folder.clone();
    let put = move |name: &str, text: &str| {
        std::fs::write(folder.join(name), text).unwrap_or_else(|e| fail(e));
    };
    put(
        "tsconfig.json",
        "{\"compilerOptions\": {\"strict\": true, \"noUnusedLocals\": true}}\n",
    );
    put("shapes.ts", SHAPES);
    let writing = WRITING.contains(&step.as_str());
    put("main.ts", if writing { EMPTY } else { MAIN });
    put("other.ts", OTHER);
    let disk = move |name: &str| {
        std::fs::read_to_string(disk_folder.join(name)).unwrap_or_else(|e| fail(e))
    };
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
                    wait!("the file", |_, cx| panel(&view, cx).read(cx).settled(cx))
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
            if writing {
                errors!(0);
                macro_rules! stop {
                    ($name:literal) => {
                        if step == $name {
                            act!(finish);
                            return;
                        }
                    };
                }
                let state = |cx: &App| with(&view, cx, |open| open.editor.clone());
                let offers = |cx: &App| {
                    with(&view, cx, |open| open.hints.proposals(open.editor.read(cx)))
                };
                act!(|window, cx| {
                    state(cx).update(cx, |s, cx| {
                        s.focus(window, cx);
                        let end = s.text().len();
                        s.set_selected_range(end..end, cx);
                    });
                    draw(window, cx);
                    write("const \u{17c} = \"🦀\"; export const x = are", window, cx);
                });
                wait!("the proposals", |_, cx| offers(cx)
                    .is_some_and(|all| all[0] == "area"));
                stop!("menu");
                // A typed letter takes the old proposals away at once.
                assert!(act!(|window, cx| {
                    write("a", window, cx);
                    offers(cx).is_none()
                }));
                wait!("new proposals", |_, cx| offers(cx)
                    .is_some_and(|all| all[0] == "area"));
                act!(|window, cx| key("tab", window, cx));
                wait!("the import", |_, cx| text(&view, cx)
                    .starts_with("import { area } from \"./shapes\";")
                    && text(&view, cx).ends_with("x = area"));
                eprintln!("hints: a proposal with its import");

                let argument = |cx: &App| {
                    with(&view, cx, |open| open.hints.argument().map(str::to_owned))
                };
                act!(|window, cx| write("(", window, cx));
                wait!("the arguments", |_, cx| argument(cx)
                    .is_some_and(|text| text == "circle: Circle"));
                act!(|window, cx| {
                    write("{ ", window, cx);
                    key("ctrl-space", window, cx);
                });
                wait!("a proposal in the argument", |_, cx| offers(cx)
                    .is_some_and(|all| all[0] == "radius"));
                stop!("arguments");
                act!(|window, cx| key("enter", window, cx));
                wait!("the chosen one", |_, cx| text(&view, cx)
                    .ends_with("area({ radius})"));
                act!(|window, cx| {
                    key("main-z", window, cx);
                    key("ctrl-space", window, cx);
                });
                wait!("the proposals again", |_, cx| offers(cx).is_some()
                    && argument(cx).is_some());
                // Escape closes the menu first, then the arguments.
                act!(|window, cx| key("escape", window, cx));
                assert!(act!(|_, cx| offers(cx).is_none() && argument(cx).is_some()));
                act!(|window, cx| key("escape", window, cx));
                assert!(act!(|_, cx| argument(cx).is_none()));
                act!(|window, cx| write("radius: big", window, cx));
                act!(|window, cx| {
                    key("escape", window, cx);
                    let end = text(&view, cx).len();
                    state(cx).update(cx, |s, cx| s.set_selected_range(end..end, cx));
                    write(";\n", window, cx);
                });
                errors!(0);
                eprintln!("hints: arguments");

                // Usages in three files, one of them not saved.
                let go = |word: &str, window: &mut Window, cx: &mut App| {
                    let at = text(&view, cx).find(word).unwrap_or_else(|| fail(word));
                    state(cx).update(cx, |s, cx| {
                        s.focus(window, cx);
                        s.set_selected_range(at..at, cx);
                    });
                    draw(window, cx);
                };
                act!(|window, cx| {
                    go("area(", window, cx);
                    key("shift-f12", window, cx);
                });
                wait!("the usages", |_, cx| panel(&view, cx)
                    .read(cx)
                    .usage_counts()
                    .is_some());
                let counts = act!(|_, cx| panel(&view, cx).read(cx).usage_counts());
                assert_eq!(counts, Some((3, 6)));
                stop!("usages");
                act!(|window, cx| {
                    // The unsaved text is asked about before another file opens.
                    key("main-s", window, cx);
                });
                wait!("saving", |_, cx| !view.read(cx).unsaved(cx));
                act!(|window, cx| panel(&view, cx)
                    .update(cx, |p, cx| p.press_usage(4, window, cx)));
                wait!("a usage in another file", |_, cx| path(&view, cx).as_deref()
                    == Some("other.ts")
                    && panel(&view, cx).read(cx).settled(cx)
                    && selected(&view, cx) == "area");
                act!(|window, cx| panel(&view, cx).update(cx, |p, cx| {
                    p.close_usages(cx);
                    p.go_back(window, cx);
                }));
                wait!("the way back", |_, cx| path(&view, cx).as_deref()
                    == Some("main.ts")
                    && panel(&view, cx).read(cx).settled(cx));
                errors!(0);
                eprintln!("hints: usages");

                // A name without its import gets it.
                act!(|window, cx| {
                    let code = text(&view, cx);
                    let end = code.find('\n').unwrap_or_default();
                    state(cx).update(cx, |s, cx| s.set_selected_range(0..end, cx));
                    key("backspace", window, cx);
                });
                errors!(1);
                act!(|window, cx| {
                    go("area(", window, cx);
                    key("main-.", window, cx);
                });
                wait!("the repairs", |_, cx| state(cx)
                    .read(cx)
                    .code_action_menu_state()
                    .open);
                act!(draw);
                stop!("fixes");
                act!(|window, cx| key("enter", window, cx));
                errors!(0);
                assert!(act!(|_, cx| text(&view, cx).starts_with("import { area }")));
                assert!(act!(|_, cx| text(&view, cx).contains("x = area(")));
                eprintln!("hints: a repair");

                // A new name, asked for where the old one is used. The open
                // file has unsaved text, the others are on disk.
                let before = act!(|_, cx| text(&view, cx));
                let noted = |cx: &App| panel(&view, cx).read(cx).noted();
                macro_rules! preview {
                    ($name:literal) => {{
                        act!(|window, cx| {
                            go("area(", window, cx);
                            key("f2", window, cx);
                        });
                        wait!("the name", |_, cx| panel(&view, cx).read(cx).is_naming());
                        act!(draw);
                        stop!("rename");
                        act!(|window, cx| {
                            // The old one is selected.
                            write($name, window, cx);
                            key("enter", window, cx);
                        });
                        wait!("the changes", |_, cx| panel(&view, cx)
                            .read(cx)
                            .previewed()
                            .is_some());
                        act!(draw);
                    }};
                }
                preview!("pole");
                stop!("preview");
                let files = act!(|_, cx| panel(&view, cx).read(cx).previewed());
                assert_eq!(
                    files.unwrap_or_default(),
                    ["main.ts", "other.ts", "shapes.ts"]
                );
                // Nothing yet, and nothing after a refusal.
                assert_eq!(disk("other.ts"), OTHER);
                act!(|window, cx| key("escape", window, cx));
                assert_eq!(act!(|_, cx| text(&view, cx)), before);
                preview!("pole");
                let theirs = OTHER.replace("radius: 1", "radius: 7");
                put("other.ts", &theirs);
                act!(|window, cx| key("enter", window, cx));
                wait!("the refusal", |_, cx| noted(cx).is_some_and(|(_, bad)| bad));
                assert_eq!(disk("other.ts"), theirs);
                assert_eq!(disk("shapes.ts"), SHAPES);
                assert_eq!(act!(|_, cx| text(&view, cx)), before);
                put("other.ts", OTHER);
                eprintln!("hints: a change of a file that moved on is refused");

                // The server watches the disk: wait until it has seen it.
                cx.background_executor().timer(Duration::from_secs(1)).await;
                let saved = disk("main.ts");
                preview!("pole");
                act!(|window, cx| key("enter", window, cx));
                wait!("the new name", |_, cx| noted(cx).is_some_and(|(_, bad)| !bad));
                assert!(act!(|_, cx| view.read(cx).unsaved(cx)), "unsaved text");
                assert_eq!(disk("main.ts"), saved);
                let renamed = before.replace("area", "pole");
                assert_eq!(act!(|_, cx| text(&view, cx)), renamed);
                assert_eq!(disk("shapes.ts"), SHAPES.replace("area", "pole"));
                // The short property keeps its name.
                let other = OTHER
                    .replace("area(", "pole(")
                    .replace("{ area }", "{ pole }")
                    .replace("{ area,", "{ area: pole,");
                assert_eq!(disk("other.ts"), other);
                errors!(0);
                stop!("renamed");
                act!(|window, cx| panel(&view, cx)
                    .update(cx, |p, cx| p.press_undo(window, cx)));
                wait!("the old name", |_, cx| text(&view, cx) == before);
                wait!("the old files", |_, cx| panel(&view, cx).read(cx).settled(cx));
                assert_eq!(disk("shapes.ts"), SHAPES);
                assert_eq!(disk("other.ts"), OTHER);
                errors!(0);
                eprintln!("hints: a new name in three files and back");

                // With nothing unsaved the open file is saved, too.
                act!(|window, cx| key("main-s", window, cx));
                wait!("saving", |_, cx| !view.read(cx).unsaved(cx));
                preview!("pole");
                act!(|window, cx| key("enter", window, cx));
                wait!("the new name", |_, cx| noted(cx).is_some_and(|(_, bad)| !bad)
                    && !view.read(cx).unsaved(cx)
                    && text(&view, cx) == renamed);
                assert_eq!(disk("main.ts"), renamed);
                eprintln!("hints: a saved file stays saved");
                assert_eq!(step, "write", "unknown BC_UI_HINTS");
                act!(finish);
                return;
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
                .settled(cx)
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
                && panel(&view, cx).read(cx).settled(cx));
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
                && panel(&view, cx).read(cx).settled(cx)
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
                && panel(&view, cx).read(cx).settled(cx));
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
