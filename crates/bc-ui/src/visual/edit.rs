//! `BC_UI_EDIT` edits files (GIT-11) with mouse and keyboard events in the real
//! window. `BC_UI_FILES` must be an empty disposable folder: the test writes
//! its own files there.
//!
//! `steps` goes through typing, undo, search, saving, a file that changes on
//! disk, an agent's turn (with `scripts/tests/mock-acp.cjs` as the Claude
//! adapter) and every question about unsaved text. `typing`, `conflict`,
//! `differences` and `question` stop at that picture. `large` measures typing
//! in a file of 2 MB.
use super::long::{draw, millis, report};
use super::*;
use crate::editor::Open;
use gpui_kit::component::{TITLE_BAR_HEIGHT, WindowExt as _};
use gpui_kit::{
    Keystroke, Modifiers, MouseButton, MouseDownEvent, MouseUpEvent, PlatformInput, Point, point,
};
use std::time::Instant;

const RUST: &str = "\u{feff}/// Adds two numbers.\r\npub fn add(a: u32, b: u32) -> u32 {\r\n    let sum = a + b;\r\n    sum\r\n}\r\n\r\n#[test]\r\nfn adds() {\r\n    assert_eq!(add(2, 3), 5);\r\n}\r\n";

pub(super) fn key(name: &str, window: &mut Window, cx: &mut App) {
    let name = if cfg!(target_os = "macos") {
        name.replace("main-", "cmd-")
    } else {
        name.replace("main-", "ctrl-")
    };
    let key = Keystroke::parse(name.leak()).unwrap_or_else(|e| fail(e));
    window.dispatch_keystroke(key, cx);
    draw(window, cx);
}

pub(super) fn write(text: &str, window: &mut Window, cx: &mut App) {
    for c in text.chars() {
        let mut key = Keystroke::parse("a").unwrap_or_else(|e| fail(e));
        key.key = c.to_string();
        key.key_char = Some(c.to_string());
        window.dispatch_keystroke(key, cx);
    }
    draw(window, cx);
}

pub(super) fn click(position: Point<Pixels>, window: &mut Window, cx: &mut App) {
    press(position, Modifiers::default(), window, cx);
}

pub(super) fn press(
    position: Point<Pixels>,
    modifiers: Modifiers,
    window: &mut Window,
    cx: &mut App,
) {
    let button = MouseButton::Left;
    window.dispatch_event(
        PlatformInput::MouseDown(MouseDownEvent {
            button,
            position,
            modifiers,
            click_count: 1,
            first_mouse: false,
        }),
        cx,
    );
    draw(window, cx);
    window.dispatch_event(
        PlatformInput::MouseUp(MouseUpEvent {
            button,
            position,
            modifiers,
            click_count: 1,
        }),
        cx,
    );
    draw(window, cx);
}

pub(super) fn panel(view: &Entity<Workspace>, cx: &App) -> Entity<files::FilePanel> {
    let panel = view.read(cx).files.clone();
    panel.unwrap_or_else(|| fail("BC_UI_EDIT requires BC_UI_FILES"))
}

pub(super) fn with<R>(view: &Entity<Workspace>, cx: &App, f: impl FnOnce(&Open) -> R) -> R {
    let panel = panel(view, cx);
    let open = panel.read(cx).document.as_ref().and_then(|d| d.open());
    f(open.unwrap_or_else(|| fail("no file is open")))
}

pub(super) fn path(view: &Entity<Workspace>, cx: &App) -> Option<String> {
    let panel = panel(view, cx);
    panel.read(cx).document.as_ref().map(|d| d.path.clone())
}

pub(super) fn text(view: &Entity<Workspace>, cx: &App) -> String {
    with(view, cx, |open| open.editor.read(cx).text().to_string())
}

/// A row of the tree, when it is beside the file.
fn click_row(row: usize, view: &Entity<Workspace>, window: &mut Window, cx: &mut App) {
    let left = window.viewport_size().width - px(panel(view, cx).read(cx).width);
    let top = TITLE_BAR_HEIGHT + px(48. + 6. + 26. * row as f32 + 13.);
    click(point(left + px(90.), top), window, cx);
}

/// Before the character `at`.
fn click_text(at: usize, view: &Entity<Workspace>, window: &mut Window, cx: &mut App) {
    let bounds = with(view, cx, |open| {
        open.editor.read(cx).range_to_bounds(&(at..at + 1))
    });
    let bounds = bounds.unwrap_or_else(|| fail("the text is not on screen"));
    let at = point(
        bounds.left() + px(1.),
        bounds.top() + bounds.size.height / 2.,
    );
    click(at, window, cx);
}

pub(super) fn drive(
    view: Entity<Workspace>,
    output: std::ffi::OsString,
    window: &mut Window,
    cx: &mut App,
) {
    let step = std::env::var("BC_UI_EDIT").unwrap_or_default();
    let folder = PathBuf::from(
        std::env::var_os("BC_UI_FILES").unwrap_or_else(|| fail("BC_UI_EDIT needs BC_UI_FILES")),
    );
    if std::fs::read_dir(&folder).is_ok_and(|mut files| files.next().is_some()) {
        fail("BC_UI_FILES must be an empty folder");
    }
    let file = folder.join("add.rs");
    let put = |path: &Path, text: &str| std::fs::write(path, text).unwrap_or_else(|e| fail(e));
    put(&file, RUST);
    put(&folder.join("notes.txt"), "First line\n");
    let plain = RUST.trim_start_matches('\u{feff}').replace("\r\n", "\n");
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
                        if start.elapsed() > Duration::from_secs(20) {
                            // The picture shows where it stopped.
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
            macro_rules! unsaved {
                () => {
                    act!(|_, cx| view.read(cx).unsaved(cx))
                };
            }
            macro_rules! refresh {
                () => {
                    act!(|_, cx| panel(&view, cx).update(cx, |panel, cx| panel.refresh(cx)));
                    settled!();
                };
            }
            macro_rules! asked {
                ($asked:expr, $why:expr) => {
                    wait!($why, |window, cx| window.has_active_dialog(cx) == $asked);
                    // It comes and goes with a short animation.
                    for _ in 0..20 {
                        cx.background_executor()
                            .timer(Duration::from_millis(20))
                            .await;
                        act!(draw);
                    }
                };
            }
            let disk = || std::fs::read_to_string(&file).unwrap_or_else(|e| fail(e));
            let finish = |window: &mut Window, cx: &mut App| save_frame(output.clone(), window, cx);
            act!(draw);
            settled!();
            if step == "large" {
                let line = "    let value: u32 = call(\"text\", 12)?; // a note\n";
                let code = format!("fn main() {{\n{}}}\n", line.repeat(2_000_000 / line.len()));
                put(&folder.join("large.rs"), &code);
                let start = Instant::now();
                act!(|_, cx| panel(&view, cx).update(cx, |panel, cx| panel.reveal("large.rs", cx)));
                let mut frames = Vec::new();
                // Also counts what the window does between two frames.
                let (mut before, mut pause) = (Instant::now(), 0f64);
                while !act!(|_, cx| panel(&view, cx).read(cx).settled(cx)) || frames.len() < 20 {
                    frames.push(act!(draw));
                    cx.background_executor()
                        .timer(Duration::from_millis(2))
                        .await;
                    pause = pause.max(millis(before));
                    before = Instant::now();
                }
                report("opening 2 MB and reading its colors", frames);
                eprintln!(
                    "edit: ready after {:.0} ms, the longest pause {pause:.1} ms",
                    millis(start)
                );
                for (name, at, keys) in [
                    ("typing at the top", 12, "let x = 1; "),
                    ("typing in the middle", code.len() / 2, "let x = 1; "),
                    ("opening and closing a comment at the top", 0, "/* x */ "),
                ] {
                    act!(|window, cx| {
                        with(&view, cx, |open| open.editor.clone()).update(cx, |s, cx| {
                            s.set_selected_range(at..at, cx);
                        });
                        draw(window, cx);
                    });
                    let mut frames = Vec::new();
                    for c in keys.repeat(12).chars() {
                        frames.push(act!(|window, cx| {
                            let start = Instant::now();
                            write(&c.to_string(), window, cx);
                            millis(start)
                        }));
                        cx.background_executor()
                            .timer(Duration::from_millis(30))
                            .await;
                    }
                    report(name, frames);
                    let start = Instant::now();
                    settled!();
                    eprintln!("edit: colors ready {:.0} ms after typing", millis(start));
                }
                let mut frames = Vec::new();
                for _ in 0..40 {
                    frames.push(act!(|window, cx| {
                        let start = Instant::now();
                        key("main-z", window, cx);
                        millis(start)
                    }));
                }
                report("undo", frames);
                // Another program adds a line above while there is unsaved text.
                act!(|window, cx| write("y", window, cx));
                assert!(unsaved!());
                put(&folder.join("large.rs"), &format!("// new\n{code}"));
                let (mut before, mut pause) = (Instant::now(), 0f64);
                act!(|_, cx| panel(&view, cx).update(cx, |panel, cx| panel.refresh(cx)));
                while !act!(|_, cx| with(&view, cx, Open::in_conflict)) {
                    act!(draw);
                    cx.background_executor()
                        .timer(Duration::from_millis(2))
                        .await;
                    pause = pause.max(millis(before));
                    before = Instant::now();
                }
                let differences = act!(|window, cx| {
                    let start = Instant::now();
                    panel(&view, cx).update(cx, |p, cx| p.toggle_differences(cx));
                    draw(window, cx);
                    millis(start)
                });
                eprintln!(
                    "edit: a conflict paused for {pause:.1} ms, its differences {differences:.1} ms"
                );
                act!(|window, cx| {
                    panel(&view, cx).update(cx, |p, cx| p.toggle_differences(cx));
                    panel(&view, cx).update(cx, |p, cx| p.load_disk(window, cx));
                    draw(window, cx);
                });
                act!(|window, cx| write("x", window, cx));
                let start = Instant::now();
                let first = act!(|window, cx| {
                    let start = Instant::now();
                    key("main-s", window, cx);
                    millis(start)
                });
                wait!("saving", |_, cx| !view.read(cx).unsaved(cx));
                eprintln!(
                    "edit: saving held the window {first:.1} ms and took {:.0} ms",
                    millis(start)
                );
                act!(finish);
                return;
            }

            // Both files can be clicked in the tree; the first has the keyboard.
            act!(|window, cx| click_row(0, &view, window, cx));
            wait!("the file", |_, cx| path(&view, cx).is_some());
            settled!();
            assert_eq!(act!(|_, cx| text(&view, cx)), plain);
            assert!(!unsaved!());
            let at = plain.find("a + b").unwrap_or_default();
            act!(|window, cx| {
                click_text(at, &view, window, cx);
                write("1 + ", window, cx);
            });
            assert!(unsaved!());
            let typed = plain.replace("a + b", "1 + a + b");
            assert_eq!(act!(|_, cx| text(&view, cx)), typed);
            assert_eq!(disk(), RUST, "typing wrote to disk");
            if step == "typing" {
                settled!();
                act!(finish);
                return;
            }
            if step == "conflict" || step == "differences" {
                put(&file, &RUST.replace("sum\r\n}", "sum // checked\r\n}"));
                refresh!();
                if step == "differences" {
                    act!(|_, cx| panel(&view, cx).update(cx, |p, cx| p.toggle_differences(cx)));
                }
                act!(finish);
                return;
            }
            if step == "question" {
                act!(|window, cx| click_row(1, &view, window, cx));
                asked!(true, "question 1");
                act!(finish);
                return;
            }
            assert_eq!(step, "steps", "unknown BC_UI_EDIT");

            // Undo takes the sign away, redo brings it back.
            let redo: &[&str] = if cfg!(target_os = "macos") {
                &["cmd-shift-z"]
            } else {
                &["ctrl-y", "ctrl-shift-z"]
            };
            for redo in redo {
                act!(|window, cx| key("main-z", window, cx));
                assert_eq!(act!(|_, cx| text(&view, cx)), plain);
                assert!(!unsaved!());
                act!(|window, cx| key(redo, window, cx));
                assert_eq!(act!(|_, cx| text(&view, cx)), typed, "{redo}");
                assert!(unsaved!());
            }
            eprintln!("edit: typing, undo and redo");

            // Search finds both uses and gives the keyboard back.
            act!(|window, cx| key("main-f", window, cx));
            act!(|window, cx| {
                draw(window, cx);
                write("add(", window, cx);
            });
            wait!("the matches", |_, cx| with(&view, cx, |open| {
                open.editor.read(cx).search_session().matcher.len() == 2
            }));
            act!(|window, cx| key("escape", window, cx));
            assert_eq!(act!(|_, cx| text(&view, cx)), typed);
            eprintln!("edit: search");

            // Saving keeps the BOM and the line breaks.
            act!(|window, cx| key("main-s", window, cx));
            wait!("saving", |_, cx| !view.read(cx).unsaved(cx));
            let written = RUST.replace("a + b", "1 + a + b");
            assert_eq!(disk(), written);
            settled!();
            eprintln!("edit: saved with its BOM and line breaks");

            // Without unsaved text the editor follows the disk, cursor and all.
            let cursor = act!(|_, cx| with(&view, cx, |open| open.editor.read(cx).cursor()));
            put(
                &file,
                &written.replace("/// Adds two", "/// Really adds two"),
            );
            refresh!();
            let followed = typed.replace("/// Adds two", "/// Really adds two");
            assert_eq!(act!(|_, cx| text(&view, cx)), followed);
            assert!(!unsaved!());
            let after = act!(|_, cx| with(&view, cx, |open| open.editor.read(cx).cursor()));
            assert_eq!(after, cursor + "Really ".len());
            eprintln!("edit: follows a change on disk");

            // An agent's turn ends while there is unsaved text.
            act!(|window, cx| write("2 + ", window, cx));
            let mine = act!(|_, cx| text(&view, cx));
            let theirs = written.replace("sum\r\n}", "sum // checked\r\n}");
            act!(|window, cx| view.update(cx, |ws, cx| {
                ws.input
                    .update(cx, |s, cx| s.set_value("Think about it", window, cx));
                ws.send(window, cx);
            }));
            put(&file, &theirs);
            wait!("the turn", |_, cx| {
                let ws = view.read(cx);
                let chat = &ws.chats[ws.active];
                chat.started() && !chat.busy()
            });
            settled!();
            let conflict = |cx: &App| with(&view, cx, Open::in_conflict);
            assert!(act!(|_, cx| conflict(cx)), "no conflict after the turn");
            assert_eq!(act!(|_, cx| text(&view, cx)), mine);
            // Saving needs a decision first.
            act!(|window, cx| {
                click_text(0, &view, window, cx);
                key("main-s", window, cx);
            });
            cx.background_executor()
                .timer(Duration::from_millis(300))
                .await;
            assert_eq!(disk(), theirs, "a conflict was overwritten");
            act!(|window, cx| {
                panel(&view, cx).update(cx, |p, cx| p.load_disk(window, cx));
                draw(window, cx);
            });
            assert!(!unsaved!() && !act!(|_, cx| conflict(cx)));
            assert!(act!(|_, cx| text(&view, cx)).contains("// checked"));
            act!(|window, cx| key("main-z", window, cx));
            assert_eq!(act!(|_, cx| text(&view, cx)), mine, "undo after loading");
            put(&file, RUST);
            refresh!();
            assert!(act!(|_, cx| conflict(cx)));
            act!(|window, cx| {
                panel(&view, cx).update(cx, |p, cx| p.keep_mine(window, cx));
            });
            wait!("saving", |_, cx| !view.read(cx).unsaved(cx));
            let kept = || disk().replace("\r\n", "\n").replace('\u{feff}', "");
            assert_eq!(kept(), mine);
            settled!();
            std::fs::remove_file(&file).unwrap_or_else(|e| fail(e));
            act!(|window, cx| write("3", window, cx));
            refresh!();
            assert!(act!(|_, cx| conflict(cx)), "no conflict after deleting");
            act!(|window, cx| {
                panel(&view, cx).update(cx, |p, cx| p.keep_mine(window, cx));
            });
            wait!("saving", |_, cx| !view.read(cx).unsaved(cx));
            assert!(kept().contains('3'));
            settled!();
            // The tree lists the file again.
            cx.background_executor()
                .timer(Duration::from_millis(500))
                .await;
            act!(draw);
            eprintln!("edit: conflicts with an agent, another program and a deleted file");

            // Another file: cancel, save, discard.
            act!(|window, cx| {
                click_text(0, &view, window, cx);
                write("4", window, cx);
            });
            assert!(unsaved!());
            act!(|window, cx| {
                click_row(1, &view, window, cx);
            });
            asked!(true, "question 2");
            act!(|window, cx| key("escape", window, cx));
            asked!(false, "cancelling");
            assert!(unsaved!());
            assert_eq!(act!(|_, cx| path(&view, cx)).as_deref(), Some("add.rs"));
            act!(|window, cx| click_row(1, &view, window, cx));
            asked!(true, "question 2b");
            act!(|window, cx| {
                key("tab", window, cx);
                key("tab", window, cx);
                key("enter", window, cx);
            });
            asked!(false, "Enter on Cancel");
            assert!(unsaved!());
            act!(|window, cx| click_row(1, &view, window, cx));
            asked!(true, "question 3");
            act!(|window, cx| key("enter", window, cx));
            wait!("the other file", |_, cx| path(&view, cx).as_deref()
                == Some("notes.txt"));
            assert!(kept().starts_with('4'), "Enter did not save");
            asked!(false, "saving");
            settled!();
            act!(|window, cx| {
                write("5", window, cx);
            });
            act!(|window, cx| {
                click_row(0, &view, window, cx);
            });
            asked!(true, "question 4");
            act!(|window, cx| {
                key("tab", window, cx);
                key("enter", window, cx);
            });
            asked!(false, "discarding");
            wait!("the first file", |_, cx| path(&view, cx).as_deref()
                == Some("add.rs"));
            settled!();
            let notes = std::fs::read_to_string(folder.join("notes.txt"));
            assert_eq!(notes.unwrap_or_else(|e| fail(e)), "First line\n");
            eprintln!("edit: cancel, save and discard before another file");

            // Other ways out: a new chat, the window, the application.
            act!(|window, cx| write("6", window, cx));
            let chats = act!(|_, cx| view.read(cx).chats.len());
            for way in ["main-n", "main-w", "main-q"] {
                // Only the menu bar of macOS has the last two.
                if way != "main-n" && !cfg!(target_os = "macos") {
                    continue;
                }
                act!(|window, cx| key(way, window, cx));
                asked!(true, way);
                act!(|window, cx| key("escape", window, cx));
                asked!(false, way);
                assert!(unsaved!(), "{way}");
                assert_eq!(act!(|_, cx| view.read(cx).chats.len()), chats, "{way}");
            }
            // A file that cannot be saved stays open.
            act!(|_, cx| view.update(cx, |ws, cx| ws.toggle_files(cx)));
            put(&file, RUST);
            act!(|window, cx| key("main-n", window, cx));
            asked!(true, "a hidden panel");
            act!(|window, cx| key("enter", window, cx));
            asked!(false, "saving");
            wait!("the conflict", |_, cx| conflict(cx));
            assert!(
                act!(|_, cx| view.read(cx).files_open),
                "the panel is hidden"
            );
            assert_eq!(act!(|_, cx| view.read(cx).chats.len()), chats);
            assert_eq!(disk(), RUST);
            act!(|window, cx| key("main-n", window, cx));
            asked!(true, "question 5");
            act!(|window, cx| {
                key("tab", window, cx);
                key("enter", window, cx);
            });
            wait!("the new chat", |_, cx| view.read(cx).chats.len()
                == chats + 1);
            assert_eq!(disk(), RUST);
            eprintln!("edit: a new chat, closing the window and quitting");
            act!(finish);
        })
        .detach();
}
