//! `BC_UI_PDF` reads `report.pdf` in the folder of `BC_UI_FILES`: 400 pages,
//! each with a sentence about its number. It goes to the last page, zooms,
//! copies with the mouse and searches. Then it opens `locked.pdf` with the
//! password `open-me`. `BC_UI_PDF=locked` takes the picture there.
use super::edit::{key, panel, write};
use super::long::draw;
use super::*;
use crate::{editor::Preview, files::pdf::PdfPreview};
use std::time::Instant;

pub(super) fn drive(
    view: Entity<Workspace>,
    output: std::ffi::OsString,
    window: &mut Window,
    cx: &mut App,
) {
    let locked = std::env::var("BC_UI_PDF").as_deref() == Ok("locked");
    window
        .spawn(cx, async move |cx| {
            macro_rules! act {
                ($f:expr) => {
                    cx.update($f).unwrap_or_else(|e| fail(e))
                };
            }
            macro_rules! wait {
                ($what:expr, $f:expr) => {{
                    let start = Instant::now();
                    loop {
                        cx.background_executor()
                            .timer(Duration::from_millis(10))
                            .await;
                        act!(draw);
                        let pdf = act!(|_, cx| open(&view, cx));
                        if let Some(pdf) = pdf
                            && act!(|_, cx| $f(pdf.read(cx)))
                        {
                            break;
                        }
                        if start.elapsed() > Duration::from_secs(20) {
                            act!(|window, cx| save_frame(output.clone(), window, cx));
                            fail(format_args!("waited too long: {}", $what));
                        }
                    }
                    eprintln!("{}: {:?}", $what, start.elapsed());
                }};
            }
            let pdf = |cx: &App| open(&view, cx).unwrap_or_else(|| fail("no PDF is open"));
            // The first frame makes the panel.
            act!(draw);
            act!(|_, cx| panel(&view, cx).update(cx, |p, cx| p.reveal("report.pdf", cx)));
            wait!("opened", |p: &PdfPreview| p.settled()
                && p.state().count == 400);
            act!(|window, cx| pdf(cx).read(cx).focus_handle().focus(window, cx));
            act!(|window, cx| key("end", window, cx));
            wait!("the last page", |p: &PdfPreview| p.settled()
                && p.state().page == 399);
            assert!(act!(|_, cx| pdf(cx).read(cx).state().kept) <= 5);
            act!(|window, cx| key("home", window, cx));
            wait!("the first page", |p: &PdfPreview| p.settled()
                && p.state().page == 0);

            // The sentence of the page, from its first letter to the last one.
            let words = "A marked sentence about the harbour on page 1.";
            let ends = act!(|_, cx| pdf(cx).read(cx).ends(0, words));
            act!(|window, cx| drag(ends, window, cx));
            let kept = act!(|_, cx| cx.read_from_clipboard());
            act!(|window, cx| key("main-c", window, cx));
            wait!("copied", |_: &PdfPreview| true);
            let copied = act!(|_, cx| cx.read_from_clipboard().and_then(|item| item.text()));
            if let Some(kept) = kept {
                act!(|_, cx| cx.write_to_clipboard(kept));
            }
            assert_eq!(copied.as_deref(), Some(words));

            act!(|window, cx| key("main-f", window, cx));
            act!(|window, cx| write("HARBOUR on page 250", window, cx));
            wait!("found", |p: &PdfPreview| p.settled()
                && p.state().page == 249
                && p.state().hits == 1);
            act!(|_, cx| pdf(cx).update(cx, |p, cx| p.grow(cx)));
            wait!("closer", |p: &PdfPreview| p.settled()
                && p.state().page == 249);
            if !locked {
                act!(|window, cx| save_frame(output.clone(), window, cx));
                return;
            }
            act!(|_, cx| panel(&view, cx).update(cx, |p, cx| p.reveal("locked.pdf", cx)));
            wait!("locked", |p: &PdfPreview| p.settled() && p.state().locked);
            for word in ["wrong", "open-me"] {
                act!(|window, cx| write(word, window, cx));
                act!(|window, cx| key("enter", window, cx));
                let wrong = word == "wrong";
                wait!("answered", |p: &PdfPreview| p.settled()
                    && p.state().locked == wrong);
                if wrong {
                    act!(|window, _| {
                        let frame = window.render_to_image().unwrap_or_else(|e| fail(e));
                        frame.save(&output).unwrap_or_else(|e| fail(e));
                    });
                }
            }
            act!(|_, cx| cx.quit());
        })
        .detach();
}

fn open(view: &Entity<Workspace>, cx: &App) -> Option<Entity<PdfPreview>> {
    match &panel(view, cx).read(cx).document.as_ref()?.preview {
        Some(Preview::Pdf(pdf)) => Some(pdf.clone()),
        _ => None,
    }
}

fn drag((from, to): (Point<Pixels>, Point<Pixels>), window: &mut Window, cx: &mut App) {
    let button = MouseButton::Left;
    let modifiers = Modifiers::default();
    let down = MouseDownEvent {
        button,
        position: from,
        modifiers,
        click_count: 1,
        first_mouse: false,
    };
    window.dispatch_event(PlatformInput::MouseDown(down), cx);
    draw(window, cx);
    let moved = MouseMoveEvent {
        position: to,
        pressed_button: Some(button),
        modifiers,
    };
    window.dispatch_event(PlatformInput::MouseMove(moved), cx);
    draw(window, cx);
    let up = MouseUpEvent {
        button,
        position: to,
        modifiers,
        click_count: 1,
    };
    window.dispatch_event(PlatformInput::MouseUp(up), cx);
    draw(window, cx);
}
