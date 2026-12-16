//! `BC_UI_TERMINAL` opens the terminal with its key, types commands, answers
//! one, copies and pastes, hides and shows it, and ends the shell. The picture
//! has colors, wide characters and a frame. Give it a `SHELL` and a `ZDOTDIR`
//! of its own.
use super::edit::{key, write};
use super::*;

pub(super) fn drive(
    view: Entity<Workspace>,
    output: std::ffi::OsString,
    window: &mut Window,
    cx: &mut App,
) {
    theme::apply(true, cx);
    view.update(cx, |ws, _| ws.color_mode = ColorMode::Dark);
    window
        .spawn(cx, async move |cx| {
            let pause = async |cx: &mut AsyncWindowContext| {
                cx.background_executor()
                    .timer(Duration::from_millis(20))
                    .await;
            };
            let step = |text: &str, cx: &mut AsyncWindowContext| {
                let _ = cx.update(|window, cx| key(text, window, cx));
            };
            let typed = |text: &str, cx: &mut AsyncWindowContext| {
                let _ = cx.update(|window, cx| write(text, window, cx));
            };
            let shown = |cx: &mut AsyncWindowContext| {
                view.update(cx, |ws, cx| {
                    let panel = ws.terminal_panel(cx);
                    panel.map(|panel| panel.read(cx).text()).unwrap_or_default()
                })
            };
            let wait = async |what: &str, cx: &mut AsyncWindowContext| {
                for _ in 0..500 {
                    pause(cx).await;
                    if shown(cx).contains(what) {
                        return;
                    }
                }
                fail(format!("no {what:?} in\n{}", shown(cx)));
            };
            step("main-j", cx);
            wait("%", cx).await;
            typed("read name; print \"[$name]\"", cx);
            step("enter", cx);
            typed("Grüße 漢字", cx);
            step("enter", cx);
            wait("[Grüße 漢字]", cx).await;
            // Copies the whole screen; the last line of it runs as a comment.
            let kept = cx.update(|_, cx| cx.read_from_clipboard()).ok().flatten();
            step("main-a", cx);
            step("main-c", cx);
            let copied = cx
                .update(|_, cx| cx.read_from_clipboard().and_then(|item| item.text()))
                .ok()
                .flatten()
                .unwrap_or_default();
            assert!(copied.contains("[Grüße 漢字]"), "{copied}");
            let _ = cx.update(|_, cx| {
                cx.write_to_clipboard(ClipboardItem::new_string("print pasted-$((6*7))".into()));
            });
            step("main-v", cx);
            if let Some(kept) = kept {
                let _ = cx.update(|_, cx| cx.write_to_clipboard(kept));
            }
            step("enter", cx);
            wait("pasted-42", cx).await;
            typed(
                "for i in {0..15}; print -nP \"%K{$i}  %k%F{$i}ab%f \"; print",
                cx,
            );
            step("enter", cx);
            typed(
                "print '┌──────┬────┐\\n│ 漢字 │ ok │\\n└──────┴────┘'; sleep 60",
                cx,
            );
            step("enter", cx);
            wait("└──────┴────┘", cx).await;
            step("ctrl-c", cx);
            typed("stty size", cx);
            step("enter", cx);
            pause(cx).await;
            // Hidden and shown, it is the same shell.
            step("main-j", cx);
            step("main-j", cx);
            typed("print $name again", cx);
            step("enter", cx);
            wait("Grüße 漢字 again", cx).await;
            pause(cx).await;
            let _ = cx.update(|window, _| {
                let frame = window.render_to_image().unwrap_or_else(|e| fail(e));
                frame.save(&output).unwrap_or_else(|e| fail(e));
            });
            typed("exit 0", cx);
            step("enter", cx);
            for _ in 0..500 {
                pause(cx).await;
                if !view.read_with(cx, |ws, _| ws.terminal_open()) {
                    eprintln!("visual-test: the shell ended and the panel closed");
                    let _ = cx.update(|_, cx| cx.quit());
                    return;
                }
            }
            fail("the panel is still open");
        })
        .detach();
}
