//! `BC_UI_TERMINAL` opens the terminal with its key, types commands, answers
//! one, copies and pastes, hides and shows it, and ends the shell. The picture
//! has colors, wide characters and a frame. Give it a `SHELL` and a `ZDOTDIR`
//! of its own. On Windows it talks to PowerShell, and its first command keeps
//! the rest out of the history of the user.
use super::edit::{key, write};
use super::*;

/// What the try says to the shell of this system.
struct Script {
    prompt: &'static str,
    first: &'static str,
    ask: &'static str,
    /// PowerShell drops what is typed before the question is there.
    asked: &'static str,
    /// Put into the clipboard; its answer is `pasted-42`.
    paste: &'static str,
    colors: &'static str,
    /// Draws the frame, then works until Ctrl+C.
    frame: &'static str,
    size: &'static str,
    again: &'static str,
}

const SCRIPT: Script = if cfg!(windows) {
    Script {
        prompt: ">",
        first: "Set-PSReadLineOption -HistorySaveStyle SaveNothing",
        ask: "$name = Read-Host Who; \"[$name]\"",
        asked: "Who:",
        paste: "\"pasted-$(6*7)\"",
        colors: "$e = [char]27; 0..15 | % { Write-Host -NoNewline \"$e[48;5;${_}m  $e[0m$e[38;5;${_}mab$e[0m \" }; ''",
        frame: "\"┌──────┬────┐`n│ 漢字 │ ok │`n└──────┴────┘\"; ping -n 60 127.0.0.1 > $null",
        size: "\"$([Console]::WindowHeight) $([Console]::WindowWidth)\"",
        again: "\"$name again\"",
    }
} else {
    Script {
        prompt: "%",
        first: "",
        ask: "read name; print \"[$name]\"",
        asked: "",
        paste: "print pasted-$((6*7))",
        colors: "for i in {0..15}; print -nP \"%K{$i}  %k%F{$i}ab%f \"; print",
        frame: "print '┌──────┬────┐\\n│ 漢字 │ ok │\\n└──────┴────┘'; sleep 60",
        size: "stty size",
        again: "print $name again",
    }
};

/// Windows has no key that selects everything: drags over the whole panel.
fn sweep(window: &mut Window, cx: &mut App) {
    let size = window.viewport_size();
    let button = MouseButton::Left;
    let modifiers = Modifiers::default();
    let position = point(size.width - px(20.), size.height - px(12.));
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
    // The next frame follows the mouse.
    long::draw(window, cx);
    let position = point(px(view::SIDEBAR + 12.), size.height - px(225.));
    window.dispatch_event(
        PlatformInput::MouseMove(MouseMoveEvent {
            position,
            pressed_button: Some(button),
            modifiers,
        }),
        cx,
    );
    window.dispatch_event(
        PlatformInput::MouseUp(MouseUpEvent {
            button,
            position,
            modifiers,
            click_count: 1,
        }),
        cx,
    );
}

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
            wait(SCRIPT.prompt, cx).await;
            if !SCRIPT.first.is_empty() {
                typed(SCRIPT.first, cx);
                step("enter", cx);
            }
            typed(SCRIPT.ask, cx);
            step("enter", cx);
            wait(SCRIPT.asked, cx).await;
            typed("Grüße 漢字", cx);
            step("enter", cx);
            wait("[Grüße 漢字]", cx).await;
            // Copies the whole screen; the last line of it runs as a comment.
            let kept = cx.update(|_, cx| cx.read_from_clipboard()).ok().flatten();
            if cfg!(target_os = "macos") {
                step("main-a", cx);
                step("main-c", cx);
            } else {
                let _ = cx.update(sweep);
                step("ctrl-shift-c", cx);
            }
            let copied = cx
                .update(|_, cx| cx.read_from_clipboard().and_then(|item| item.text()))
                .ok()
                .flatten()
                .unwrap_or_default();
            assert!(copied.contains("[Grüße 漢字]"), "{copied}");
            let _ = cx.update(|_, cx| {
                cx.write_to_clipboard(ClipboardItem::new_string(SCRIPT.paste.into()));
            });
            step(
                if cfg!(target_os = "linux") {
                    "ctrl-shift-v"
                } else {
                    "main-v"
                },
                cx,
            );
            if let Some(kept) = kept {
                let _ = cx.update(|_, cx| cx.write_to_clipboard(kept));
            }
            step("enter", cx);
            wait("pasted-42", cx).await;
            typed(SCRIPT.colors, cx);
            step("enter", cx);
            typed(SCRIPT.frame, cx);
            step("enter", cx);
            // The frame itself, not the command that draws it.
            let drawn = |line: &str| line.trim_end() == "└──────┴────┘";
            while !shown(cx).lines().any(drawn) {
                pause(cx).await;
            }
            // Ctrl+C is for the program that waits, so it has to run by now.
            while view.read_with(cx, |ws, cx| ws.busy_terminals(cx)) == 0 {
                pause(cx).await;
            }
            cx.background_executor()
                .timer(Duration::from_millis(300))
                .await;
            step("ctrl-c", cx);
            while view.read_with(cx, |ws, cx| ws.busy_terminals(cx)) > 0 {
                pause(cx).await;
            }
            if cfg!(windows) {
                // PowerShell drops what is typed before its prompt is back.
                let back = |text: &str| {
                    let last = text.lines().rev().find(|line| !line.trim().is_empty());
                    last.is_some_and(|line| line.trim_end().ends_with('>'))
                };
                while !back(&shown(cx)) {
                    pause(cx).await;
                }
            }
            typed(SCRIPT.size, cx);
            step("enter", cx);
            pause(cx).await;
            // Hidden and shown, it is the same shell.
            step("main-j", cx);
            step("main-j", cx);
            // Tab is for the shell, not for the next button of the window.
            if cfg!(windows) {
                typed("Get-Chi", cx);
                step("tab", cx);
                wait("> Get-ChildItem", cx).await;
                step("escape", cx);
            } else {
                step("tab", cx);
            }
            typed(SCRIPT.again, cx);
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
