//! `BC_UI_DRAFTS=write` types into a message and into `notes.md` of the
//! disposable folder `BC_UI_FILES`, then kills its own process. With the same
//! data directory and without `BC_UI_FILES`, `restored` requires both texts
//! back, and `conflict` the same after the file was changed on disk.
use super::edit::{panel, text, with, write};
use super::*;

const MESSAGE: &str = "Grüße, 你好";
const TYPED: &str = "Not saved ";

pub(super) fn drive(
    view: Entity<Workspace>,
    step: String,
    output: std::ffi::OsString,
    window: &mut Window,
    cx: &mut App,
) {
    theme::apply(true, cx);
    view.update(cx, |ws, _| ws.color_mode = ColorMode::Dark);
    window
        .spawn(cx, async move |cx| {
            let pause = async |cx: &mut AsyncWindowContext, ms| {
                cx.background_executor()
                    .timer(Duration::from_millis(ms))
                    .await;
            };
            let open = |cx: &mut AsyncWindowContext| {
                view.read_with(cx, |ws, cx| {
                    let document = ws.files.as_ref()?.read(cx).document.as_ref()?;
                    document.open().map(|_| ())
                })
                .is_some()
            };
            if step == "write" {
                pause(cx, 300).await;
                let _ = cx.update(|_, cx| {
                    panel(&view, cx).update(cx, |panel, cx| panel.reveal("notes.md", cx));
                });
            }
            while !open(cx) {
                pause(cx, 20).await;
            }
            pause(cx, 300).await;
            let _ = cx.update(|window, cx| {
                if step == "write" {
                    write(TYPED, window, cx);
                    let input = view.read(cx).input.clone();
                    input.update(cx, |s, cx| s.focus(window, cx));
                    write(MESSAGE, window, cx);
                    return;
                }
                let message = view.read(cx).input.read(cx).value().to_string();
                assert_eq!(message, MESSAGE);
                assert!(text(&view, cx).starts_with(TYPED));
                assert!(panel(&view, cx).read(cx).unsaved());
                let conflict = with(&view, cx, |open| open.in_conflict());
                assert_eq!(conflict, step == "conflict");
                save_frame(output, window, cx);
            });
            if step == "write" {
                pause(cx, 1_500).await;
                let pid = std::process::id().to_string();
                let _ = if cfg!(windows) {
                    quiet("taskkill").args(["/F", "/PID", &pid]).status()
                } else {
                    quiet("kill").args(["-9", &pid]).status()
                };
            }
        })
        .detach();
}
