//! `BC_UI_LONG=measure` times a long saved conversation (TML-01): run it in
//! release mode on a directory filled by `bc-store`'s example `long_history`.
//!
//! `live` sends messages in such a conversation to `scripts/tests/mock-acp.cjs`
//! installed as the Claude adapter, while the user reads an older part, and
//! checks that nothing moves or gets lost. `restored`, on the directory of a
//! `live` run, checks what came back. `failed` shows a page that could not be
//! read. Optional `BC_UI_LIGHT=1`.
use super::*;
use gpui_kit::{Modifiers, PlatformInput, ScrollDelta, ScrollEvent, TouchPhase, point};
use std::time::Instant;

pub(super) fn memory() -> f64 {
    let pid = std::process::id().to_string();
    if cfg!(windows) {
        // "better-code.exe","1234","Console","1","123,456 K", in the local format.
        let output = quiet("tasklist")
            .args(["/FO", "CSV", "/NH", "/FI", &format!("PID eq {pid}")])
            .output()
            .unwrap_or_else(|e| fail(e));
        let line = String::from_utf8_lossy(&output.stdout);
        let size = line.trim().rsplit("\",\"").next().unwrap_or_default();
        let digits: String = size.chars().filter(char::is_ascii_digit).collect();
        return digits.parse::<f64>().unwrap_or_else(|e| fail(e)) / 1024.;
    }
    let output = quiet("ps")
        .args(["-o", "rss=", "-p", &pid])
        .output()
        .unwrap_or_else(|e| fail(e));
    let kib: f64 = String::from_utf8_lossy(&output.stdout)
        .trim()
        .parse()
        .unwrap_or_else(|e| fail(e));
    kib / 1024.
}

pub(super) fn millis(from: Instant) -> f64 {
    from.elapsed().as_secs_f64() * 1_000.
}

pub(super) fn report(name: &str, mut frames: Vec<f64>) {
    frames.sort_by(f64::total_cmp);
    let at = |share: f64| frames[((frames.len() - 1) as f64 * share) as usize];
    let late = frames.iter().filter(|ms| **ms > 16.7).count();
    eprintln!(
        "long: {name}: {} frames, p50 {:.1} ms, p95 {:.1} ms, max {:.1} ms, {late} over 16.7 ms, {:.0} MiB",
        frames.len(),
        at(0.5),
        at(0.95),
        at(1.),
        memory()
    );
}

pub(super) fn draw(window: &mut Window, cx: &mut App) -> f64 {
    let start = Instant::now();
    window.refresh();
    window.draw(cx).clear(cx);
    millis(start)
}

/// One wheel event over the conversation and the frame that shows it.
pub(super) fn wheel(distance: f32, window: &mut Window, cx: &mut App) -> f64 {
    let size = window.viewport_size();
    let start = Instant::now();
    window.dispatch_event(
        PlatformInput::Scroll(ScrollEvent {
            position: point(size.width * 0.6, size.height * 0.4),
            delta: ScrollDelta::Pixels(point(px(0.), px(distance))),
            modifiers: Modifiers::default(),
            touch_phase: TouchPhase::Moved,
            source: Default::default(),
        }),
        cx,
    );
    millis(start) + draw(window, cx)
}

pub(super) fn top(view: &Entity<Workspace>, cx: &App) -> (usize, Pixels) {
    let ws = view.read(cx);
    let at = ws.chats[ws.active].scroll.read(cx).logical_scroll_top();
    (at.item_ix, at.offset_in_item)
}

/// Whether the turns from the top of the window down are in memory.
pub(super) fn shown(view: &Entity<Workspace>, cx: &App) -> bool {
    let turns = &view.read(cx).chats[view.read(cx).active].turns;
    let first = top(view, cx).0;
    (first..(first + 4).min(turns.len())).all(|number| turns.get(number).is_some())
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
            let step = std::env::var("BC_UI_LONG").unwrap_or_default();
            let light = std::env::var_os("BC_UI_LIGHT").is_some();
            act!(|_, cx| theme::apply(!light, cx));
            pause!(1_000);
            act!(draw);
            eprintln!("long: new chat: {:.0} MiB", memory());
            let start = Instant::now();
            let mut tick = Instant::now();
            // The longest time the window could not answer.
            let mut stall = 0f64;
            act!(|window, cx| view.update(cx, |ws, cx| {
                let Some(saved) = ws.active.checked_sub(1) else {
                    fail("BC_UI_LONG requires a saved thread");
                };
                ws.show(saved, window, cx);
            }));
            while !view.read_with(cx, |ws, _| {
                matches!(ws.chats[ws.active].history, History::Ready)
            }) {
                stall = stall.max(millis(tick));
                tick = Instant::now();
                pause!(1);
            }
            stall = stall.max(millis(tick));
            let first = act!(draw);
            eprintln!(
                "long: open: {:.0} ms, longest stall {stall:.0} ms, first frame {first:.1} ms",
                millis(start)
            );
            pause!(1_000);
            match step.as_str() {
                "measure" => {
            report("at rest", (0..60).map(|_| act!(draw)).collect());
            for (name, distance, count) in [
                ("scroll up", 120., 600),
                ("scroll down", -120., 300),
                ("fling up", 2_500., 600),
            ] {
                let mut frames = Vec::new();
                let (mut blank, mut moved) = (0, 0);
                for _ in 0..count {
                    let mut frame = act!(|window, cx| wheel(distance, window, cx));
                    let before = act!(|_, cx| top(&view, cx));
                    blank += usize::from(!act!(|_, cx| shown(&view, cx)));
                    // What else ran on the main thread in the meantime counts too.
                    let rest = Instant::now();
                    pause!(4);
                    frame += (millis(rest) - 6.).max(0.);
                    frames.push(frame);
                    // Turns that arrived meanwhile must not move the others.
                    act!(draw);
                    moved += usize::from(act!(|_, cx| top(&view, cx)) != before);
                }
                report(name, frames);
                eprintln!(
                    "long: {name}: {blank} frames with unread turns, {moved} jumps, now at turn {}",
                    act!(|_, cx| top(&view, cx)).0
                );
            }
            let mut jumps = Vec::new();
            let (mut drifted, mut checked) = (0, 0);
            for share in [0.5, 0.1, 0.9, 0.3, 0.7] {
                let start = Instant::now();
                act!(|window, cx| {
                    view.update(cx, |ws, cx| {
                        let chat = &ws.chats[ws.active];
                        let turn = (chat.turns.len() as f64 * share) as usize;
                        chat.scroll.update(cx, |s, cx| s.scroll_to_item(turn, cx));
                    });
                    draw(window, cx)
                });
                while !act!(|_, cx| shown(&view, cx)) {
                    pause!(1);
                }
                act!(draw);
                jumps.push(millis(start));
                // A turn above the window that was measured wrong moves the
                // text when it comes into view: going back ends elsewhere.
                for _ in 0..60 {
                    checked += 1;
                    let before = act!(|_, cx| top(&view, cx));
                    act!(|window, cx| wheel(120., window, cx));
                    act!(|window, cx| wheel(-120., window, cx));
                    let after = act!(|_, cx| top(&view, cx));
                    drifted +=
                        usize::from(before.0 != after.0 || (before.1 - after.1).abs() > px(1.));
                    act!(|window, cx| wheel(120., window, cx));
                    pause!(4);
                }
            }
            eprintln!("long: {drifted} of {checked} steps back missed the place");
            report("jump to a distant turn", jumps);
            let held = act!(|_, cx| view.read(cx).chats[view.read(cx).active]
                .turns
                .iter()
                .count());
            eprintln!("long: {held} turns in memory");
                }
                "live" => {
                    macro_rules! wait {
                        ($what:expr, $f:expr) => {
                            let start = Instant::now();
                            while !view.read_with(cx, |ws, cx| $f(&ws.chats[ws.active], cx)) {
                                if start.elapsed() > Duration::from_secs(20) {
                                    fail(format_args!("timed out: {}", $what));
                                }
                                act!(draw);
                                pause!(8);
                            }
                        };
                    }
                    macro_rules! go {
                        ($turn:expr) => {
                            act!(|window, cx| {
                                view.update(cx, |ws, cx| {
                                    let chat = &ws.chats[ws.active];
                                    chat.scroll.update(cx, |s, cx| s.scroll_to_item($turn, cx));
                                });
                                draw(window, cx)
                            });
                            while !act!(|_, cx| shown(&view, cx)) {
                                pause!(1);
                            }
                            act!(draw);
                        };
                    }
                    let count = view.read_with(cx, |ws, _| ws.chats[ws.active].turns.len());
                    let spent = view.read_with(cx, |ws, _| {
                        ws.chats[ws.active].turns.spent().get("USD").copied()
                    });
                    assert_eq!(spent, Some(count as i64 * 1_000));
                    // The agent answers at the end, a second message waits.
                    for text in ["Stream a long answer", "Think about the failing test"] {
                        act!(|window, cx| view.update(cx, |ws, cx| {
                            ws.input.update(cx, |s, cx| s.set_value(text, window, cx));
                            ws.send(window, cx);
                        }));
                        wait!("an answer", |chat: &Chat, _: &App| chat
                            .turns
                            .last()
                            .is_some_and(|t| t.plain.len() > 200));
                        assert!(act!(|_, cx| !view.read(cx).chats[view.read(cx).active]
                            .scroll
                            .read(cx)
                            .is_scrolled_up()));
                    }
                    // Near the streamed turn, then far away from it.
                    act!(|window, cx| wheel(2_500., window, cx));
                    for far in [false, true] {
                        if far {
                            go!(count / 2);
                        }
                        let place = act!(|_, cx| top(&view, cx));
                        assert!(place.0 < count);
                        let length = |ws: &Workspace| {
                            ws.chats[ws.active].turns.last().map(|t| t.plain.len())
                        };
                        let before = view.read_with(cx, |ws, _| length(ws));
                        for _ in 0..40 {
                            pause!(8);
                            act!(draw);
                            assert_eq!(act!(|_, cx| top(&view, cx)), place, "moved");
                        }
                        assert!(view.read_with(cx, |ws, _| length(ws)) > before, "no stream");
                    }
                    // The question comes, is answered, and the queue goes on
                    // while the user still reads the middle.
                    let place = act!(|_, cx| top(&view, cx));
                    wait!("a question", |chat: &Chat, _: &App| chat.waiting_for_user());
                    view.update(cx, |ws, cx| {
                        assert_eq!(ws.update_activity().pending_approvals, 1);
                        let chat = ws.active;
                        ws.chats[chat].answer(count, 0, 0, cx);
                    });
                    wait!("the queue", |chat: &Chat, _: &App| !chat.busy()
                        && chat.queue.known.messages.is_empty()
                        && chat.turns.len() == count + 2);
                    act!(draw);
                    assert_eq!(act!(|_, cx| top(&view, cx)), place, "moved");
                    // A turn the user opened stays as it is, others are let go.
                    let opened = (place.0..).find(|n| n % 3 == 0).expect("a turn with a tool");
                    view.update(cx, |ws, cx| {
                        let chat = ws.active;
                        let turn = ws.chats[chat].turns.get_mut(opened).expect("a turn");
                        turn.touched = true;
                        turn.tools[0].open = true;
                        ws.chats[chat].scroll.update(cx, |s, cx| {
                            s.remeasure_items(opened..opened + 1, cx);
                        });
                    });
                    go!(50);
                    pause!(100);
                    act!(draw);
                    view.read_with(cx, |ws, _| {
                        let turns = &ws.chats[ws.active].turns;
                        assert!(turns.get(opened).is_some_and(|t| t.tools[0].open));
                        assert!(turns.get(opened + 1).is_none());
                        assert!(turns.last().is_some());
                    });
                    // A new width: the list still knows how long everything is.
                    act!(|window, cx| {
                        let size = window.viewport_size();
                        window.resize(gpui_kit::size(size.width - px(150.), size.height));
                        draw(window, cx)
                    });
                    go!(count / 2);
                    for _ in 0..5 {
                        pause!(40);
                        act!(draw);
                    }
                    let from = act!(|_, cx| top(&view, cx)).0;
                    for _ in 0..4 {
                        act!(|window, cx| wheel(2_500., window, cx));
                    }
                    let moved = from - act!(|_, cx| top(&view, cx)).0;
                    eprintln!("long: 10000 px after a resize is {moved} turns");
                    assert!((5..100).contains(&moved), "{moved} turns");
                    act!(|_, cx| view.update(cx, |ws, cx| {
                        let chat = &ws.chats[ws.active];
                        chat.scroll.update(cx, |s, cx| s.scroll_to_end(cx));
                    }));
                    act!(draw);
                    wait!("the end", |chat: &Chat, _: &App| (count - 5..count + 2)
                        .all(|n| chat.turns.get(n).is_some()));
                    pause!(400);
                }
                "restored" => {
                    view.read_with(cx, |ws, _| {
                        let turns = &ws.chats[ws.active].turns;
                        let turn = |back: usize| turns.get(turns.len() - back).expect("a turn");
                        let kinds = |back| {
                            let pieces = turn(back).pieces().into_iter();
                            pieces
                                .map(|piece| match piece {
                                    Piece::Text(_) => 'a',
                                    Piece::Tool(_) => 't',
                                    Piece::Thought(_) => 'r',
                                    Piece::Asked(_) => 'q',
                                    Piece::Subagents(_) => 's',
                                })
                                .collect::<String>()
                        };
                        assert_eq!(turn(2).question, "Stream a long answer");
                        assert!(turn(2).plain.contains("Paragraph 200 "));
                        assert!(turn(2).plain.ends_with("The end."));
                        eprintln!("long: restored {} and {}", kinds(2), kinds(1));
                        assert!(kinds(2).starts_with("rta") && kinds(2).contains('q'));
                        assert_eq!(kinds(1), "ratra");
                    });
                }
                "failed" => {
                    act!(|window, cx| {
                        view.update(cx, |ws, cx| {
                            let chat = ws.active;
                            ws.chats[chat].turns.fail_first_page();
                            let scroll = &ws.chats[chat].scroll;
                            scroll.update(cx, |s, cx| s.scroll_to_item(3, cx));
                        });
                        draw(window, cx)
                    });
                    pause!(300);
                }
                _ => fail(format_args!("unknown BC_UI_LONG: {step}")),
            }
            act!(|window, cx| save_frame(output, window, cx));
        })
        .detach();
}
