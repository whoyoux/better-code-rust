//! `BC_UI_KEYS` presses the keys that the terminal and the window share, with
//! `scripts/tests/mock-acp.cjs` as the Claude adapter. In the terminal Ctrl+K,
//! Ctrl+N, Ctrl+O, Ctrl+F and Ctrl+S reach the shell and leave the window as
//! it was; in the message field they work on the window. The last one, Ctrl+O,
//! opens the folder dialog of the system, which the caller has to close. Only
//! on Windows, as it talks to PowerShell.
use super::edit::{key, write};
use super::*;

/// Notes the codes of the five keys at the prompt, where the shell reads them
/// itself: while a command runs, the console takes Ctrl+S as a pause.
const READ: &str = "$k = @(); 'k','n','o','f','s' | % { Set-PSReadLineKeyHandler -Chord \"Ctrl+$_\" \
     -ScriptBlock { param($key) $global:k += [int]$key.KeyChar } }; 'rea' + 'dy'";

pub(super) fn drive(
    view: Entity<Workspace>,
    output: std::ffi::OsString,
    window: &mut Window,
    cx: &mut App,
) {
    if !cfg!(windows) {
        fail("BC_UI_KEYS is for Windows");
    }
    theme::apply(true, cx);
    view.update(cx, |ws, cx| {
        ws.color_mode = ColorMode::Dark;
        ws.settings.setup_done = true;
        ws.input
            .update(cx, |s, cx| s.set_value("Hello", window, cx));
        ws.send(window, cx);
    });
    window
        .spawn(cx, async move |cx| {
            let pause = async |cx: &mut AsyncWindowContext| {
                cx.background_executor()
                    .timer(Duration::from_millis(50))
                    .await;
            };
            let press = |name: &str, cx: &mut AsyncWindowContext| {
                let _ = cx.update(|window, cx| key(name, window, cx));
            };
            let wait = async |what: &str, cx: &mut AsyncWindowContext| {
                let mut text = String::new();
                for _ in 0..200 {
                    pause(cx).await;
                    text = view.update(cx, |ws, cx| {
                        let panel = ws.terminal_panel(cx);
                        panel.map(|panel| panel.read(cx).text()).unwrap_or_default()
                    });
                    if text.contains(what) {
                        return;
                    }
                }
                fail(format!("no {what:?} in\n{text}"));
            };
            let line = |text: &str, cx: &mut AsyncWindowContext| {
                let _ = cx.update(|window, cx| {
                    write(text, window, cx);
                    key("enter", window, cx);
                });
            };
            // The chat, and whether the search of chats and the one in the chat are open.
            let state = |cx: &mut AsyncWindowContext| {
                view.read_with(cx, |ws, _| {
                    let chat = ws.chats[ws.active].key;
                    (chat, ws.jump.is_some(), ws.find.is_some())
                })
            };
            while view.read_with(cx, |ws, _| ws.chats[ws.active].busy()) {
                pause(cx).await;
            }
            let before = state(cx);
            press("ctrl-j", cx);
            wait(">", cx).await;
            line("Set-PSReadLineOption -HistorySaveStyle SaveNothing", cx);
            line(READ, cx);
            wait("\nready", cx).await;
            // PowerShell drops what is typed before its prompt is back.
            cx.background_executor()
                .timer(Duration::from_millis(500))
                .await;
            for name in ["ctrl-k", "ctrl-n", "ctrl-o", "ctrl-f", "ctrl-s"] {
                press(name, cx);
                pause(cx).await;
                assert_eq!(state(cx), before, "{name} in the terminal");
            }
            line("\"keys: $k\"", cx);
            wait("keys: 11 14 15 6 19", cx).await;
            eprintln!("visual-test: the shell in the terminal got all five keys");
            let _ = cx.update(|window, _| {
                let frame = window.render_to_image().unwrap_or_else(|e| fail(e));
                frame.save(&output).unwrap_or_else(|e| fail(e));
            });

            let _ = cx.update(|window, cx| {
                view.update(cx, |ws, cx| {
                    ws.input.update(cx, |s, cx| s.focus(window, cx))
                });
            });
            let (chat, ..) = before;
            press("ctrl-k", cx);
            assert_eq!(state(cx), (chat, true, false), "Ctrl+K");
            press("ctrl-k", cx);
            assert_eq!(state(cx), before, "Ctrl+K again");
            press("ctrl-f", cx);
            assert_eq!(state(cx), (chat, false, true), "Ctrl+F");
            press("escape", cx);
            assert_eq!(state(cx), before, "Escape");
            press("ctrl-n", cx);
            assert_ne!(state(cx).0, chat, "Ctrl+N");
            eprintln!("visual-test: Ctrl+K, Ctrl+F and Ctrl+N work on the window");
            press("ctrl-o", cx);
            eprintln!("visual-test: Ctrl+O, close the folder dialog");
            cx.background_executor().timer(Duration::from_secs(6)).await;
            let _ = cx.update(|_, cx| cx.quit());
        })
        .detach();
}
