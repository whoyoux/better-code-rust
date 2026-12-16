//! `BC_UI_SEARCH` with the data of `bc-store --example long_history <turns>`,
//! at least 1000: finds a turn in the middle with ⌘K, opens it, steps through
//! its matches and searches the whole chat with ⌘F. Two pictures: the list,
//! and the opened turn with `-found` in its name.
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
        ws.input.update(cx, |s, cx| s.focus(window, cx));
    });
    let main = if cfg!(target_os = "macos") {
        "cmd-"
    } else {
        "ctrl-"
    };
    window
        .spawn(cx, async move |cx| {
            let pause = async |cx: &mut AsyncWindowContext| {
                cx.background_executor()
                    .timer(Duration::from_millis(5))
                    .await;
            };
            let step = |text: &str, cx: &mut AsyncWindowContext| {
                let _ = cx.update(|window, cx| key(text, window, cx));
            };
            let frame = |name: std::ffi::OsString, cx: &mut AsyncWindowContext| {
                let _ = cx.update(|window, _| {
                    let frame = window.render_to_image().unwrap_or_else(|e| fail(e));
                    frame.save(&name).unwrap_or_else(|e| fail(e));
                });
            };
            let settled = async |cx: &mut AsyncWindowContext| loop {
                pause(cx).await;
                let state = view.read_with(cx, |ws, _| ws.find_state());
                if let Some((count, at, spot, true)) = state {
                    return (count, at, spot);
                }
            };
            step(&format!("{main}k"), cx);
            let wanted = "Step 432";
            let _ = cx.update(|window, cx| write(wanted, window, cx));
            let started = Instant::now();
            // The index of a new database is filled in the background.
            loop {
                pause(cx).await;
                let found = view.read_with(cx, |ws, _| ws.jump_texts());
                let Some((rows, true)) = found else { continue };
                if rows.iter().any(|row| row.contains("Step 432")) {
                    break;
                }
                let _ = cx.update(|window, cx| {
                    write(" ", window, cx);
                });
            }
            eprintln!("visual-test: found after {:?}", started.elapsed());
            let _ = cx.update(|window, _| window.refresh());
            cx.background_executor()
                .timer(Duration::from_millis(200))
                .await;
            frame(output.clone(), cx);
            step("enter", cx);
            let started = Instant::now();
            let (count, at, _) = settled(cx).await;
            eprintln!(
                "visual-test: {count} turns, at {at}, opened after {:?}",
                started.elapsed()
            );
            cx.background_executor()
                .timer(Duration::from_millis(300))
                .await;
            let mut name = output;
            name.push("-found.png");
            frame(name, cx);
            let top = view.read_with(cx, |ws, cx| {
                let chat = &ws.chats[ws.active];
                chat.scroll.read(cx).logical_scroll_top().item_ix
            });
            eprintln!("visual-test: the window begins with turn {top}");
            step("escape", cx);
            assert!(view.read_with(cx, |ws, _| ws.find_state()).is_none());

            step(&format!("{main}f"), cx);
            let _ = cx.update(|window, cx| write("FINAL newline", window, cx));
            let started = Instant::now();
            let (count, at, spot) = settled(cx).await;
            eprintln!(
                "visual-test: {count} turns in the chat, at {at}, after {:?}",
                started.elapsed()
            );
            step("enter", cx);
            let after = settled(cx).await;
            assert_ne!((at, spot), (after.1, after.2));
            step("shift-enter", cx);
            let back = settled(cx).await;
            assert_eq!((at, spot), (back.1, back.2));
            let _ = cx.update(|_, cx| cx.quit());
        })
        .detach();
}
