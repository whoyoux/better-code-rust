//! `BC_UI_SUGGEST=files` names a file of `BC_UI_FILES` in a message with the
//! keyboard: `@` and the letters of `BC_UI_TYPE`, down and up, Escape, then
//! Tab. The picture shows the open list. It needs at least two matching files.
//!
//! `BC_UI_SUGGEST=commands` needs `scripts/tests/mock-acp.cjs` as the Claude
//! adapter: the commands of a session, a changed and an empty list, and the
//! earlier messages brought back with the arrows.
use super::edit::{key, write};
use super::*;
use std::time::Instant;

pub(super) fn drive(
    view: Entity<Workspace>,
    output: std::ffi::OsString,
    window: &mut Window,
    cx: &mut App,
) {
    theme::apply(true, cx);
    view.update(cx, |ws, cx| {
        ws.color_mode = ColorMode::Dark;
        ws.files_open = false;
        ws.input.update(cx, |s, cx| s.focus(window, cx));
    });
    if std::env::var("BC_UI_SUGGEST").is_ok_and(|step| step == "commands") {
        view.update(cx, |ws, _| ws.settings.setup_done = true);
        return commands(view, output, window, cx);
    }
    let typed = std::env::var("BC_UI_TYPE").unwrap_or_default();
    window
        .spawn(cx, async move |cx| {
            let _ = cx.update(|window, cx| write("See @", window, cx));
            let started = Instant::now();
            let shown = async |cx: &mut AsyncWindowContext| {
                while view.read_with(cx, |ws, _| ws.suggest.labels().is_empty()) {
                    cx.background_executor()
                        .timer(Duration::from_millis(5))
                        .await;
                }
            };
            shown(cx).await;
            eprintln!("visual-test: first list after {:?}", started.elapsed());
            let _ = cx.update(|window, cx| {
                let started = Instant::now();
                write(&typed, window, cx);
                eprintln!("visual-test: typed in {:?}", started.elapsed());
            });
            let started = Instant::now();
            while view.read_with(cx, |ws, _| ws.suggest.settled().as_deref() != Some(&*typed)) {
                cx.background_executor()
                    .timer(Duration::from_millis(5))
                    .await;
            }
            eprintln!("visual-test: list after {:?}", started.elapsed());
            let _ = cx.update(|window, cx| {
                let text = |cx: &App| view.read(cx).input.read(cx).value().to_string();
                let labels = view.read(cx).suggest.labels();
                key("down", window, cx);
                assert_eq!(view.read(cx).suggest.chosen(), Some(1));
                key("up", window, cx);
                assert_eq!(view.read(cx).suggest.chosen(), Some(0));
                let frame = window.render_to_image().unwrap_or_else(|e| fail(e));
                frame.save(&output).unwrap_or_else(|e| fail(e));
                key("escape", window, cx);
                assert_eq!(view.read(cx).suggest.chosen(), None);
                // Closed for this word, open for the next one.
                write("x", window, cx);
                assert_eq!(text(cx), format!("See @{typed}x"));
                key("backspace", window, cx);
                view.update(cx, |ws, cx| {
                    ws.suggest = Default::default();
                    ws.suggest(cx);
                });
                eprintln!("visual-test: first of {} is {}", labels.len(), labels[0]);
            });
            shown(cx).await;
            while view.read_with(cx, |ws, _| ws.suggest.settled().as_deref() != Some(&*typed)) {
                cx.background_executor()
                    .timer(Duration::from_millis(5))
                    .await;
            }
            let _ = cx.update(|window, cx| {
                let label = view.read(cx).suggest.labels().remove(0);
                key("tab", window, cx);
                let text = view.read(cx).input.read(cx).value().to_string();
                assert!(text.starts_with("See @") && text.contains(&label), "{text}");
                eprintln!("visual-test: the message is {text:?}");
                cx.quit();
            });
        })
        .detach();
}

fn commands(
    view: Entity<Workspace>,
    output: std::ffi::OsString,
    window: &mut Window,
    cx: &mut App,
) {
    window
        .spawn(cx, async move |cx| {
            let pause = async |cx: &mut AsyncWindowContext| {
                cx.background_executor()
                    .timer(Duration::from_millis(20))
                    .await;
            };
            // Writes a message and waits until the agent has answered it.
            let send = async |cx: &mut AsyncWindowContext, text: &str| {
                let before = view.read_with(cx, |ws, _| ws.chats[ws.active].turns.len());
                let _ = cx.update(|window, cx| {
                    write(text, window, cx);
                    key("enter", window, cx);
                });
                while view.read_with(cx, |ws, _| {
                    let chat = &ws.chats[ws.active];
                    chat.turns.len() == before || chat.busy()
                }) {
                    pause(cx).await;
                }
            };
            let labels =
                |cx: &mut AsyncWindowContext| view.read_with(cx, |ws, _| ws.suggest.labels());
            let _ = cx.update(|window, cx| write("/", window, cx));
            while labels(cx).is_empty() {
                pause(cx).await;
            }
            assert_eq!(labels(cx), ["/review", "/compact"]);
            let _ = cx.update(|window, cx| {
                let frame = window.render_to_image().unwrap_or_else(|e| fail(e));
                frame.save(&output).unwrap_or_else(|e| fail(e));
                key("enter", window, cx);
                let text = view.read(cx).input.read(cx).value().to_string();
                assert_eq!(text, "/review ");
            });
            send(cx, "main").await;
            send(cx, "Commands").await;
            let _ = cx.update(|window, cx| write("/", window, cx));
            assert_eq!(labels(cx), ["/deploy"]);
            let _ = cx.update(|window, cx| key("backspace", window, cx));
            send(cx, "No commands").await;
            let _ = cx.update(|window, cx| write("/", window, cx));
            assert!(labels(cx).is_empty());
            let _ = cx.update(|window, cx| {
                key("backspace", window, cx);
                key("up", window, cx);
            });
            let text = |cx: &mut AsyncWindowContext| {
                view.read_with(cx, |ws, cx| ws.input.read(cx).value().to_string())
            };
            while text(cx).is_empty() {
                pause(cx).await;
            }
            assert_eq!(text(cx), "No commands");
            let mut press = async |name: &str, expected: &str| {
                let _ = cx.update(|window, cx| key(name, window, cx));
                pause(cx).await;
                assert_eq!(text(cx), expected, "after {name}");
            };
            press("up", "Commands").await;
            press("up", "/review main").await;
            press("up", "/review main").await;
            press("down", "Commands").await;
            press("down", "No commands").await;
            press("down", "").await;
            // In a text of several lines the arrows only move the cursor.
            let _ = cx.update(|window, cx| {
                write("one", window, cx);
                key("shift-enter", window, cx);
                write("two", window, cx);
                key("up", window, cx);
                key("up", window, cx);
                let input = view.read(cx).input.read(cx);
                assert_eq!(input.value().as_ref(), "one\ntwo");
                assert!(input.cursor() <= 3);
                eprintln!("visual-test: commands and history");
                cx.quit();
            });
        })
        .detach();
}
