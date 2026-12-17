//! `BC_UI_TRUST=ask` sends a message in the new folder `BC_UI_FILES` (THR-01b),
//! with `scripts/tests/mock-acp.cjs` as the Claude adapter: the first question
//! is declined, the one of the terminal too, the next one agreed to. `known`,
//! with the same data, must not ask again.
use super::edit::key;
use super::*;
use gpui_kit::component::WindowExt as _;

const MESSAGE: &str = "Remember the code word AMBER";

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
                    .timer(Duration::from_millis(400))
                    .await;
            };
            let press = |name: &str, cx: &mut AsyncWindowContext| {
                let _ = cx.update(|window, cx| key(name, window, cx));
            };
            let asked = |cx: &mut AsyncWindowContext| {
                cx.update(|window, cx| window.has_active_dialog(cx))
                    .unwrap_or_else(|e| fail(e))
            };
            let send = |cx: &mut AsyncWindowContext| {
                let _ = cx.update(|window, cx| {
                    view.update(cx, |ws, cx| {
                        ws.input
                            .update(cx, |s, cx| s.set_value(MESSAGE, window, cx));
                        ws.send(window, cx);
                    });
                });
            };
            pause(cx).await;
            if step == "ask" {
                let untouched = |cx: &mut AsyncWindowContext| {
                    view.read_with(cx, |ws, cx| {
                        let chat = &ws.chats[ws.active];
                        assert!(chat.session.is_none() && !chat.started());
                        assert_eq!(ws.input.read(cx).value().as_ref(), MESSAGE);
                        assert!(!ws.terminal_open() && ws.untrusted().is_some());
                    });
                };
                send(cx);
                pause(cx).await;
                assert!(asked(cx));
                let _ = cx.update(|window, _| {
                    let frame = window.render_to_image().unwrap_or_else(|e| fail(e));
                    frame.save(&output).unwrap_or_else(|e| fail(e));
                });
                press("tab", cx);
                press("enter", cx);
                pause(cx).await;
                assert!(!asked(cx));
                untouched(cx);
                press("main-j", cx);
                pause(cx).await;
                assert!(asked(cx));
                press("escape", cx);
                pause(cx).await;
                untouched(cx);
                eprintln!("visual-test: declined, and nothing started");
                send(cx);
                pause(cx).await;
                press("enter", cx);
            } else {
                send(cx);
            }
            loop {
                pause(cx).await;
                assert!(!asked(cx));
                let done = view.read_with(cx, |ws, _| {
                    let chat = &ws.chats[ws.active];
                    assert!(chat.error.is_none() && ws.untrusted().is_none());
                    chat.started() && !chat.busy()
                });
                if done {
                    break;
                }
            }
            eprintln!("visual-test: the agent answered");
            let _ = cx.update(|_, cx| cx.quit());
        })
        .detach();
}
