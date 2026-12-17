//! `BC_UI_CLOSING` closes the window while the agent works and a program runs
//! in the terminal (DSK-10b), with `scripts/tests/mock-acp.cjs` as the Claude
//! adapter: the first question is cancelled, the second one agreed to. With
//! `idle` nothing runs but the shell, and the window closes at once. Windows
//! has no keys for this, so there the system asks the window to close.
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
            let close = async |name: &str, cx: &mut AsyncWindowContext| {
                if cfg!(windows) {
                    // Without /F it sends WM_CLOSE, as the button of the window does.
                    let pid = std::process::id().to_string();
                    let _ = quiet("taskkill").args(["/PID", &pid]).spawn();
                    cx.background_executor().timer(Duration::from_secs(2)).await;
                } else {
                    press(name, cx);
                }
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
                if text.is_some_and(|text| text.contains(if cfg!(windows) { '>' } else { '%' })) {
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
                    // `sleep` belongs to PowerShell itself.
                    let long = if cfg!(windows) {
                        "ping -n 984 127.0.0.1"
                    } else {
                        "sleep 984"
                    };
                    write(long, window, cx);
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
                close("main-w", cx).await;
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
                close("main-q", cx).await;
                pause(cx).await;
                assert!(asked(cx));
                press("tab", cx);
                press("enter", cx);
            } else {
                close("main-w", cx).await;
            }
            eprintln!("visual-test: closing");
            pause(cx).await;
            fail("the window is still open");
        })
        .detach();
}
