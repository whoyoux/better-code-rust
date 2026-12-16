//! `BC_UI_NAMES=write` sends two messages to `scripts/tests/mock-acp.cjs`,
//! then names and pins the first chat with the keyboard. `restored` starts
//! again with the same data and takes the picture.
use super::edit::{key, write};
use super::*;

const NAME: &str = "Grüße, 你好";

pub(super) fn drive(
    view: Entity<Workspace>,
    step: String,
    output: std::ffi::OsString,
    window: &mut Window,
    cx: &mut App,
) {
    theme::apply(true, cx);
    view.update(cx, |ws, cx| {
        ws.color_mode = ColorMode::Dark;
        ws.settings.setup_done = true;
        ws.input.update(cx, |s, cx| s.focus(window, cx));
    });
    let shift = if cfg!(target_os = "macos") {
        "cmd-shift-"
    } else {
        "ctrl-shift-"
    };
    window
        .spawn(cx, async move |cx| {
            let pause = async |cx: &mut AsyncWindowContext, wait| {
                cx.background_executor()
                    .timer(Duration::from_millis(wait))
                    .await;
            };
            if step == "restored" {
                pause(cx, 500).await;
                let _ = cx.update(|window, cx| {
                    let ws = view.read(cx);
                    let pinned: Vec<_> = ws.chats.iter().filter(|c| c.pinned.is_some()).collect();
                    assert_eq!(pinned.len(), 1);
                    assert_eq!(pinned[0].title(), NAME);
                    let frame = window.render_to_image().unwrap_or_else(|e| fail(e));
                    frame.save(&output).unwrap_or_else(|e| fail(e));
                    cx.quit();
                });
                return;
            }
            let send = async |cx: &mut AsyncWindowContext, text: &str| {
                let _ = cx.update(|window, cx| {
                    write(text, window, cx);
                    key("enter", window, cx);
                });
                while view.read_with(cx, |ws, _| {
                    let chat = &ws.chats[ws.active];
                    !chat.started() || chat.busy()
                }) {
                    pause(cx, 20).await;
                }
            };
            send(cx, "Fix the login page").await;
            // Escape gives up; Enter keeps the name.
            let _ = cx.update(|window, cx| key(&format!("{shift}r"), window, cx));
            let _ = cx.update(|window, cx| {
                assert!(view.read(cx).naming());
                write("Nothing", window, cx);
                key("escape", window, cx);
                assert!(!view.read(cx).naming());
                key(&format!("{shift}r"), window, cx);
            });
            let _ = cx.update(|window, cx| {
                write(NAME, window, cx);
                key("enter", window, cx);
                key(&format!("{shift}p"), window, cx);
            });
            let _ = cx.update(|_, cx| {
                let ws = view.read(cx);
                assert_eq!(ws.chats[ws.active].title(), NAME);
                assert!(ws.chats[ws.active].pinned.is_some());
            });
            // The name outlives the next message.
            send(cx, "And the tests").await;
            let _ = cx.update(|window, cx| {
                view.update(cx, |ws, cx| ws.new_chat(window, cx));
            });
            send(cx, "Another chat").await;
            pause(cx, 300).await;
            let _ = cx.update(|_, cx| cx.quit());
        })
        .detach();
}
