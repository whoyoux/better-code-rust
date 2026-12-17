//! `BC_UI_ASK` shows a question of the agent (AGT-10b), with
//! `scripts/tests/mock-acp.cjs` as the Claude adapter: `open` with nothing
//! entered yet, `filled` before it is sent, `sent`, `skipped` and `stopped`
//! after it, `secret` the one that can only be skipped, and `restored` (with
//! `BC_UI_HISTORY=1` and the data of a `sent` run) after a restart.
//! Optional `BC_UI_LIGHT=1`.
use super::*;

pub(super) fn drive(
    view: Entity<Workspace>,
    step: String,
    output: std::ffi::OsString,
    window: &mut Window,
    cx: &mut App,
) {
    let light = std::env::var_os("BC_UI_LIGHT").is_some();
    theme::apply(!light, cx);
    view.update(cx, |ws, _| {
        ws.color_mode = if light {
            ColorMode::Light
        } else {
            ColorMode::Dark
        };
        ws.settings.setup_done = true;
    });
    window
        .spawn(cx, async move |cx| {
            let until = async |done: &dyn Fn(&Workspace) -> bool, cx: &mut AsyncWindowContext| {
                while !view.read_with(cx, |ws, _| done(ws)) {
                    cx.background_executor()
                        .timer(Duration::from_millis(50))
                        .await;
                }
            };
            let pause = async |cx: &mut AsyncWindowContext| {
                cx.background_executor()
                    .timer(Duration::from_millis(600))
                    .await;
            };
            if step != "restored" {
                let text = if step == "secret" {
                    "Ask for a key"
                } else {
                    "Ask about the cache"
                };
                let _ = cx.update(|window, cx| {
                    view.update(cx, |ws, cx| {
                        ws.input.update(cx, |s, cx| s.set_value(text, window, cx));
                        ws.send(window, cx);
                    })
                });
                let waiting = |ws: &Workspace| ws.chats[ws.active].waiting_for_user();
                until(&waiting, cx).await;
                pause(cx).await;
                let acted = cx.update(|window, cx| {
                    view.update(cx, |ws, cx| {
                        let chat = &mut ws.chats[ws.active];
                        // Nothing is entered yet, so this sends nothing.
                        chat.reply(0, 0, false, cx);
                        assert!(chat.waiting_for_user());
                        match &*step {
                            "filled" | "sent" => {
                                let turn = chat.turns.get_mut(0).expect("a turn");
                                let form = turn.permissions[0].form.as_mut().expect("a form");
                                form.fill(0, &[0], "version 8", window, cx);
                                form.fill(1, &[0, 1], "", window, cx);
                            }
                            "skipped" => chat.reply(0, 0, true, cx),
                            "stopped" => chat.stop(cx),
                            _ => {}
                        }
                        cx.notify();
                    })
                });
                if let Err(error) = acted {
                    fail(error);
                }
                if step == "sent" {
                    pause(cx).await;
                    // The field has the focus.
                    let _ = cx.update(|window, cx| {
                        window.dispatch_keystroke(Keystroke::parse("enter").unwrap(), cx)
                    });
                }
                if matches!(&*step, "sent" | "skipped" | "stopped") {
                    until(&|ws: &Workspace| !ws.chats[ws.active].busy(), cx).await;
                }
                if step == "sent" {
                    let focused = cx.update(|window, cx| {
                        let input = view.read(cx).input.read(cx);
                        input.focus_handle(cx).is_focused(window)
                    });
                    assert!(matches!(focused, Ok(true)), "the composer has the focus");
                }
            }
            pause(cx).await;
            let _ = cx.update(|window, cx| save_frame(output, window, cx));
        })
        .detach();
}
