//! `BC_UI_EDGE=drag` drags the edge of the file panel (PNL-05c) with mouse
//! events in the real window, beside a saved conversation from `bc-store`'s
//! example `long_history`, with `scripts/tests/mock-acp.cjs` installed as the
//! Claude adapter: the conversation keeps its least width and its place, also
//! while the agent answers. `restored`, on the directory of a `drag` run,
//! checks the saved width. Both need `BC_UI_FILES=<folder>`.
use super::long::{draw, millis, report, top};
use super::*;
use gpui_kit::{
    CursorStyle, Modifiers, MouseButton, MouseDownEvent, MouseMoveEvent, MouseUpEvent,
    PlatformInput, point,
};
use std::time::Instant;

/// The width the `drag` run leaves behind.
const KEPT: f32 = 500.;

fn send(event: PlatformInput, window: &mut Window, cx: &mut App) -> f64 {
    let start = Instant::now();
    window.dispatch_event(event, cx);
    millis(start) + draw(window, cx)
}

fn press(x: f32, clicks: usize, window: &mut Window, cx: &mut App) {
    let event = MouseDownEvent {
        button: MouseButton::Left,
        position: point(px(x), px(300.)),
        modifiers: Modifiers::default(),
        click_count: clicks,
        first_mouse: false,
    };
    send(PlatformInput::MouseDown(event), window, cx);
}

fn drag(x: f32, held: bool, window: &mut Window, cx: &mut App) -> f64 {
    let event = MouseMoveEvent {
        position: point(px(x), px(300.)),
        pressed_button: held.then_some(MouseButton::Left),
        modifiers: Modifiers::default(),
    };
    send(PlatformInput::MouseMove(event), window, cx)
}

fn release(x: f32, clicks: usize, window: &mut Window, cx: &mut App) {
    let event = MouseUpEvent {
        button: MouseButton::Left,
        position: point(px(x), px(300.)),
        modifiers: Modifiers::default(),
        click_count: clicks,
    };
    send(PlatformInput::MouseUp(event), window, cx);
}

fn width(view: &Entity<Workspace>, cx: &App) -> f32 {
    let panel = view.read(cx).files.as_ref().map(|p| p.read(cx).width);
    panel.unwrap_or_else(|| fail("BC_UI_EDGE requires BC_UI_FILES"))
}

pub(super) fn drive(
    view: Entity<Workspace>,
    output: std::ffi::OsString,
    window: &mut Window,
    cx: &mut App,
) {
    window
        .spawn(cx, async move |cx| {
            macro_rules! act {
                ($f:expr) => {
                    cx.update($f).unwrap_or_else(|e| fail(e))
                };
            }
            macro_rules! pause {
                ($ms:expr) => {
                    cx.background_executor()
                        .timer(Duration::from_millis($ms))
                        .await
                };
            }
            macro_rules! width {
                () => {
                    act!(|_, cx| width(&view, cx))
                };
            }
            macro_rules! place {
                () => {
                    act!(|_, cx| top(&view, cx))
                };
            }
            let step = std::env::var("BC_UI_EDGE").unwrap_or_default();
            pause!(1_000);
            act!(draw);
            if step == "restored" {
                assert_eq!(width!(), KEPT);
                act!(|window, cx| save_frame(output, window, cx));
                return;
            }
            assert_eq!(step, "drag", "unknown BC_UI_EDGE");
            let folder = view.read_with(cx, |ws, _| ws.chats[ws.active].project.clone());
            act!(|window, cx| view.update(cx, |ws, cx| {
                let Some(saved) = ws.active.checked_sub(1) else {
                    fail("BC_UI_EDGE requires a saved thread");
                };
                ws.show(saved, window, cx);
                ws.chats[saved].project = folder;
                ws.files_width = files::WIDTH;
            }));
            while !view.read_with(cx, |ws, _| {
                matches!(ws.chats[ws.active].history, History::Ready)
            }) {
                pause!(1);
            }
            act!(draw);
            let right: f32 = act!(|window, _| window.viewport_size().width.into());
            let least = right - view::SIDEBAR - files::CHAT_MIN;
            let saved = |view: &Entity<Workspace>, cx: &App| view.read(cx).engine.files_width();

            // The whole band takes the edge, and taking it moves nothing.
            for grab in [-3., 0., 9.] {
                let edge = right - width!();
                act!(|window, cx| {
                    drag(edge + grab, false, window, cx);
                    press(edge + grab, 1, window, cx);
                    // The first move only starts the drag.
                    drag(edge + grab - 5., true, window, cx);
                    drag(edge + grab - 5., true, window, cx);
                });
                assert_eq!(width!(), files::WIDTH + 5., "taken at {grab}");
                let cursor = act!(|_, cx| cx.active_drag_cursor_style());
                assert_eq!(cursor, Some(CursorStyle::ResizeColumn));
                act!(|window, cx| {
                    drag(edge + grab, true, window, cx);
                    release(edge + grab, 1, window, cx);
                });
                assert_eq!(width!(), files::WIDTH);
                assert!(act!(|_, cx| !view.read(cx).files_edge.dragged));
            }
            for outside in [-8., 14.] {
                let x = right - width!() + outside;
                act!(|window, cx| {
                    drag(x, false, window, cx);
                    press(x, 1, window, cx);
                    drag(x - 40., true, window, cx);
                    release(x - 40., 1, window, cx);
                });
                assert_eq!(width!(), files::WIDTH, "taken at {outside}");
            }

            // Inside a long answer, all the way there and back.
            let long = act!(|window, cx| {
                let count = view.read(cx).chats[view.read(cx).active].turns.len();
                let long = (count - 12..count - 2)
                    .max_by_key(|&n| {
                        let ws = view.read(cx);
                        ws.chats[ws.active]
                            .turns
                            .get(n)
                            .map_or(0, |t| t.plain.len())
                    })
                    .unwrap_or_else(|| fail("a conversation of at least 12 turns"));
                view.update(cx, |ws, cx| {
                    ws.chats[ws.active].scroll.update(cx, |s, cx| {
                        s.scroll_to_offset(
                            gpui_kit::ListOffset {
                                item_ix: long,
                                offset_in_item: px(400.),
                            },
                            cx,
                        )
                    })
                });
                draw(window, cx);
                long
            });
            pause!(300);
            act!(draw);
            for answering in [false, true] {
                if answering {
                    act!(|window, cx| view.update(cx, |ws, cx| {
                        ws.input
                            .update(cx, |s, cx| s.set_value("Stream a long answer", window, cx));
                        ws.send(window, cx);
                    }));
                    while !view.read_with(cx, |ws, _| {
                        let turns = &ws.chats[ws.active].turns;
                        turns.last().is_some_and(|t| t.plain.len() > 200)
                    }) {
                        act!(draw);
                        pause!(4);
                    }
                    act!(|window, cx| {
                        view.update(cx, |ws, cx| {
                            ws.chats[ws.active].scroll.update(cx, |s, cx| {
                                s.scroll_to_offset(
                                    gpui_kit::ListOffset {
                                        item_ix: long,
                                        offset_in_item: px(400.),
                                    },
                                    cx,
                                )
                            })
                        });
                        draw(window, cx);
                        draw(window, cx)
                    });
                }
                let length =
                    |ws: &Workspace| ws.chats[ws.active].turns.last().map(|t| t.plain.len());
                let written = view.read_with(cx, |ws, _| length(ws));
                let before = place!();
                assert_eq!(before.0, long);
                let edge = right - width!();
                let mut frames = Vec::new();
                act!(|window, cx| {
                    drag(edge, false, window, cx);
                    press(edge, 1, window, cx);
                });
                // Far past both limits.
                let there = (0..=60).map(|n| edge - n as f32 * 12.);
                let back = (0..=70).map(|n| edge - 720. + n as f32 * 12.);
                let (mut widest, mut narrowest) = (0f32, f32::MAX);
                for x in there.chain(back).chain([edge]) {
                    frames.push(act!(|window, cx| drag(x, true, window, cx)));
                    pause!(4);
                    frames.push(act!(draw));
                    (widest, narrowest) = (widest.max(width!()), narrowest.min(width!()));
                    assert_eq!(place!().0, long, "another turn at the top");
                }
                assert_eq!((widest, narrowest), (least, 200.));
                assert_eq!(width!(), files::WIDTH);
                let after = place!();
                eprintln!("edge: answering {answering}: {before:?} -> {after:?}");
                assert!((before.1 - after.1).abs() < px(1.), "the text moved");
                act!(|window, cx| release(edge, 1, window, cx));
                report("drag", frames);
                if answering {
                    assert!(
                        view.read_with(cx, |ws, _| length(ws)) > written,
                        "no stream"
                    );
                }
            }

            // Released outside the window, then a double click.
            let edge = right - width!();
            act!(|window, cx| {
                press(edge, 1, window, cx);
                drag(edge - 100., true, window, cx);
                drag(edge - 300., true, window, cx);
                release(-50., 1, window, cx);
            });
            pause!(200);
            let wide = files::WIDTH + 300.;
            assert_eq!(width!(), wide.min(least));
            let kept = act!(|_, cx| saved(&view, cx)).await;
            assert_eq!(
                kept.unwrap_or_else(|e| fail(e)),
                Some(wide.min(least) as u32)
            );
            let edge = right - width!();
            act!(|window, cx| {
                for clicks in [1, 2] {
                    press(edge + 3., clicks, window, cx);
                    release(edge + 3., clicks, window, cx);
                }
            });
            pause!(200);
            assert_eq!(width!(), files::WIDTH, "double click");
            let kept = act!(|_, cx| saved(&view, cx)).await;
            assert_eq!(kept.unwrap_or_else(|e| fail(e)), Some(files::WIDTH as u32));

            // A window too small for the chosen width gives it back later.
            let edge = right - width!();
            act!(|window, cx| {
                press(edge, 1, window, cx);
                drag(edge - 10., true, window, cx);
                drag(edge + files::WIDTH - KEPT, true, window, cx);
                release(edge + files::WIDTH - KEPT, 1, window, cx);
            });
            assert_eq!(width!(), KEPT.min(least));
            let size = act!(|window, _| window.viewport_size());
            for (to, expected) in [
                (780., 780. - view::SIDEBAR - files::CHAT_MIN),
                (right, KEPT),
            ] {
                act!(|window, _| window.resize(gpui_kit::size(px(to), size.height)));
                pause!(500);
                act!(draw);
                assert_eq!(width!(), expected, "in a window of {to}");
            }
            pause!(200);
            act!(|window, cx| save_frame(output, window, cx));
        })
        .detach();
}
