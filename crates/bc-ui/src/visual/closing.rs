//! `BC_UI_CLOSING` closes the window while the agent works and a program runs
//! in the terminal (DSK-10b), with `scripts/tests/mock-acp.cjs` as the Claude
//! adapter: the first question is cancelled, the second one agreed to. With
//! `idle` nothing runs but the shell, and the window closes at once.
use super::edit::{key, write};
use super::*;
use gpui_kit::component::WindowExt as _;

pub(super) fn drive(
    view: Entity<Workspace>,
    step: String,
    output: std::ffi::OsString,
    window: &mut Window,
    cx: &mut App,
) {
    theme::apply(true, cx);
    view.update(cx, |ws, _| {
        ws.color_mode = ColorMode::Dark;
        ws.settings.setup_done = true;
    });
    window
        .spawn(cx, async move |cx| {
            let pause = async |cx: &mut AsyncWindowContext| {
                cx.background_executor()
                    .timer(Duration::from_millis(300))
                    .await;
            };
            let press = |name: &str, cx: &mut AsyncWindowContext| {
                let _ = cx.update(|window, cx| key(name, window, cx));
            };
            let asked = |cx: &mut AsyncWindowContext| {
                cx.update(|window, cx| window.has_active_dialog(cx))
                    .unwrap_or_else(|e| fail(e))
            };
            press("main-j", cx);
            loop {
                pause(cx).await;
                let text = view.update(cx, |ws, cx| {
                    ws.terminal_panel(cx).map(|panel| panel.read(cx).text())
                });
                if text.is_some_and(|text| text.contains('%')) {
                    break;
                }
            }
            let working = |cx: &mut AsyncWindowContext| {
                view.read_with(cx, |ws, cx| {
                    (ws.chats[ws.active].busy(), ws.busy_terminals(cx))
                })
            };
            assert_eq!(working(cx), (false, 0));
            if step != "idle" {
                let _ = cx.update(|window, cx| {
                    write("sleep 984", window, cx);
                    key("enter", window, cx);
                    view.update(cx, |ws, cx| {
                        let message = "Hold one";
                        ws.input
                            .update(cx, |s, cx| s.set_value(message, window, cx));
                        ws.send(window, cx);
                    });
                });
                while working(cx) != (true, 1) {
                    pause(cx).await;
                }
                press("main-w", cx);
                pause(cx).await;
                assert!(asked(cx));
                let _ = cx.update(|window, _| {
                    let frame = window.render_to_image().unwrap_or_else(|e| fail(e));
                    frame.save(&output).unwrap_or_else(|e| fail(e));
                });
                press("enter", cx);
                pause(cx).await;
                assert!(!asked(cx));
                assert_eq!(working(cx), (true, 1));
                eprintln!("visual-test: cancelled, and the work goes on");
                press("main-q", cx);
                pause(cx).await;
                assert!(asked(cx));
                press("tab", cx);
                press("enter", cx);
            } else {
                press("main-w", cx);
            }
            eprintln!("visual-test: closing");
            pause(cx).await;
            fail("the window is still open");
        })
        .detach();
}
