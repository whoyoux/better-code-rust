//! `BC_UI_NOTIFY` posts system notifications (THR-23) from a minimized window,
//! with `scripts/tests/mock-acp.cjs` as the Claude adapter: a question in a chat
//! that is not open, then the end of its turn. `post` comes back to the window
//! by itself. `click` waits for a click on each of the two notifications; on
//! macOS it must run from an application bundle. `titles` is `post` with the
//! title of the chat.
use super::*;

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
        ws.notices.settings.chat_titles = step == "titles";
    });
    window
        .spawn(cx, async move |cx| {
            let until = async |what: &str,
                               done: &dyn Fn(&Workspace) -> bool,
                               cx: &mut AsyncWindowContext| {
                while !view.read_with(cx, |ws, _| done(ws)) {
                    cx.background_executor()
                        .timer(Duration::from_millis(100))
                        .await;
                }
                eprintln!("visual-test: {what}");
            };
            let _ = cx.update(|window, _| window.activate_window());
            let asking = cx
                .update(|window, cx| {
                    view.update(cx, |ws, cx| {
                        ws.input
                            .update(cx, |s, cx| s.set_value("Stream", window, cx));
                        ws.send(window, cx);
                        let asking = ws.chats[ws.active].key;
                        ws.new_chat(window, cx);
                        assert_ne!(ws.chats[ws.active].key, asking);
                        asking
                    })
                })
                .unwrap_or_else(|e| fail(e));
            let open = |ws: &Workspace| ws.chats[ws.active].key == asking;
            until("the window is active", &|ws| !ws.notices.away, cx).await;
            for round in ["question", "end"] {
                // The system ignores it while the window is still opening.
                while !view.read_with(cx, |ws, _| ws.notices.away) {
                    let _ = cx.update(|window, _| window.minimize_window());
                    let time = Duration::from_millis(700);
                    cx.background_executor().timer(time).await;
                }
                until("the window is not active", &|ws| ws.notices.away, cx).await;
                if round == "end" {
                    let _ = cx.update(|window, cx| {
                        view.update(cx, |ws, cx| {
                            let chat = &mut ws.chats[ws.active];
                            let last = chat.turns.len() - 1;
                            chat.answer(last, 0, 0, cx);
                            ws.new_chat(window, cx);
                        });
                    });
                }
                until(round, &|ws| ws.notices.shown.len() == 1, cx).await;
                if step != "click" {
                    let _ = cx.update(|window, cx| {
                        window.activate_window();
                        view.update(cx, |ws, cx| {
                            let tag = ws.notices.shown.iter().next().cloned();
                            ws.open_notice(&tag.unwrap_or_default(), window, cx);
                        });
                    });
                }
                until("the chat is open", &open, cx).await;
                until(
                    "the window is active, and the notification is gone",
                    &|ws| !ws.notices.away && ws.notices.shown.is_empty(),
                    cx,
                )
                .await;
            }
            view.read_with(cx, |ws, _| assert!(!ws.chats[ws.active].busy()));
            let _ = cx.update(|window, cx| save_frame(output, window, cx));
        })
        .detach();
}
