//! `BC_UI_CONVERSATION` opens the conversations of subagents (THR-22b), with
//! `scripts/tests/mock-acp.cjs` as the Claude adapter. Besides `BC_UI_CAPTURE`
//! it saves `<that name>-<what>.png` on the way.
//!
//! `live` goes with the keyboard and the mouse through both views, to the
//! subagent of a subagent and back, during the work and after it. `restored`
//! (with `BC_UI_HISTORY=1` and the data of a `live` run) does it after a
//! restart, and `apart` (the same) when the agent tells the work differently.
//! `measure` times a long conversation: run it in release mode.
//! `BC_MOCK_STEPS` is its length. Optional `BC_UI_LIGHT=1`.
use super::long::{draw, memory, millis, report};
use super::subagents::{press, tab_to};
use super::*;
use bc_engine::SubagentId;
use gpui_kit::{
    Modifiers, MouseDownEvent, MouseUpEvent, PlatformInput, ScrollDelta, ScrollEvent, TouchPhase,
    point,
};
use std::time::Instant;

fn chat(ws: &Workspace) -> &Chat {
    &ws.chats[ws.active]
}

fn named(ws: &Workspace, name: &str) -> SubagentId {
    chat(ws).subagents.named(name).expect("a subagent")
}

fn click(at: Point<Pixels>, modifiers: Modifiers, window: &mut Window, cx: &mut App) {
    let button = MouseButton::Left;
    let down = MouseDownEvent {
        button,
        position: at,
        modifiers,
        click_count: 1,
        first_mouse: false,
    };
    window.dispatch_event(PlatformInput::MouseDown(down), cx);
    let up = MouseUpEvent {
        button,
        position: at,
        modifiers,
        click_count: 1,
    };
    window.dispatch_event(PlatformInput::MouseUp(up), cx);
    draw(window, cx);
}

/// A wheel event over the open conversation and the frame that shows it.
fn wheel(
    distance: f32,
    id: &SubagentId,
    view: &Entity<Workspace>,
    w: &mut Window,
    cx: &mut App,
) -> f64 {
    let position = chat(view.read(cx)).subagents.middle(id);
    let start = Instant::now();
    let event = ScrollEvent {
        position,
        delta: ScrollDelta::Pixels(point(px(0.), px(distance))),
        modifiers: Modifiers::default(),
        touch_phase: TouchPhase::Moved,
        source: Default::default(),
    };
    w.dispatch_event(PlatformInput::Scroll(event), cx);
    millis(start) + draw(w, cx)
}

/// `Commit 1 …`, `Commit 2 …` and so on: nothing is missing or doubled.
fn check_commits(said: &str) -> usize {
    let lines = said.lines().filter_map(|line| line.strip_prefix("Commit "));
    let numbers = lines.filter_map(|line| line.split(' ').next()?.parse::<usize>().ok());
    let numbers: Vec<_> = numbers.collect();
    assert!(numbers.iter().copied().eq(1..=numbers.len()), "{numbers:?}");
    numbers.len()
}

pub(super) fn drive(
    view: Entity<Workspace>,
    step: String,
    output: std::ffi::OsString,
    window: &mut Window,
    cx: &mut App,
) {
    let light = std::env::var_os("BC_UI_LIGHT").is_some();
    theme::apply(!light, cx);
    view.update(cx, |ws, _| {
        ws.color_mode = if light {
            ColorMode::Light
        } else {
            ColorMode::Dark
        };
        ws.settings.setup_done = true;
    });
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
            macro_rules! until {
                ($what:expr, $done:expr) => {
                    let start = Instant::now();
                    while !view.read_with(cx, |ws, _| $done(ws)) {
                        if start.elapsed() > Duration::from_secs(60) {
                            fail(format_args!("timed out: {}", $what));
                        }
                        act!(draw);
                        pause!(20);
                    }
                };
            }
            macro_rules! shot {
                ($name:expr) => {
                    pause!(500);
                    act!(|window, cx| {
                        draw(window, cx);
                        let path = std::path::Path::new(&output);
                        let stem = path.file_stem().unwrap_or_default().to_string_lossy();
                        let path = path.with_file_name(format!("{stem}-{}.png", $name));
                        let frame = window.render_to_image().unwrap_or_else(|e| fail(e));
                        frame.save(&path).unwrap_or_else(|e| fail(e));
                        eprintln!("visual-test: {}", path.display());
                    });
                };
            }
            macro_rules! send {
                ($text:expr) => {
                    act!(|window, cx| view.update(cx, |ws, cx| {
                        ws.input.update(cx, |s, cx| s.set_value($text, window, cx));
                        ws.send(window, cx);
                    }))
                };
            }
            // Where the conversations are: in the card and in place of the chat.
            macro_rules! places {
                ($card:expr, $main:expr) => {
                    view.read_with(cx, |ws, _| {
                        let wanted: [Option<&SubagentId>; 2] = [$card, $main];
                        assert_eq!(chat(ws).subagents.places(), wanted);
                    })
                };
            }
            macro_rules! kinds {
                ($id:expr, $kinds:expr) => {
                    until!(format_args!("the conversation {}", $kinds), |ws: &Workspace| {
                        chat(ws).subagents.kinds($id).as_deref() == Some($kinds)
                    });
                };
            }
            macro_rules! at_row {
                ($id:expr) => {
                    assert!(
                        act!(|window, cx| chat(view.read(cx)).subagents.row_focused($id, window)),
                        "the keyboard is not at the row"
                    )
                };
            }
            let on_row = |id: &SubagentId| {
                let id = id.clone();
                move |ws: &Workspace, window: &Window, _: &App| {
                    chat(ws).subagents.row_focused(&id, window)
                }
            };
            let free = |ws: &Workspace| !chat(ws).busy();
            match &*step {
                "live" => {
                    send!("Inspect");
                    until!("a request", |ws: &Workspace| chat(ws).waiting_for_user());
                    let (total, history) = view.read_with(cx, |ws, _| {
                        (named(ws, "Fix the total"), named(ws, "Read the history"))
                    });
                    // The card, with the keyboard.
                    tab_to("the subagent", &view, on_row(&total), cx).await;
                    shot!("row-focused");
                    press("enter", cx);
                    places!(Some(&total), None);
                    kinds!(&total, "mrtastaq");
                    assert!(act!(|window, cx| {
                        let subagents = &chat(view.read(cx)).subagents;
                        subagents.conversation_focused(&total, window)
                    }));
                    shot!("card-live");
                    view.update(cx, |ws, cx| {
                        let active = ws.active;
                        ws.chats[active].subagents.unfold(&total, cx);
                        cx.notify();
                    });
                    pause!(300);
                    press("home", cx);
                    shot!("card-live-unfolded");
                    // To its subagent in the same card, and back with the mouse.
                    tab_to("the subagent of the subagent", &view, on_row(&history), cx).await;
                    press("enter", cx);
                    places!(Some(&history), None);
                    kinds!(&history, "mrta");
                    let before =
                        view.read_with(cx, |ws, _| check_commits(&chat(ws).subagents.said(&history)));
                    shot!("card-nested-live");
                    pause!(1_000);
                    let after =
                        view.read_with(cx, |ws, _| check_commits(&chat(ws).subagents.said(&history)));
                    assert!(after >= before + 5, "{before} then {after}");
                    let size = act!(|window, _| window.viewport_size());
                    let mut up = 10.;
                    while view.read_with(cx, |ws, _| {
                        chat(ws).subagents.places()[0] == Some(&history)
                    }) {
                        assert!(up < 120., "no button to the parent");
                        let at = point(size.width - px(70.), size.height - px(up));
                        act!(|window, cx| click(at, Modifiers::default(), window, cx));
                        up += 8.;
                    }
                    places!(Some(&total), None);
                    pause!(100);
                    act!(draw);
                    at_row!(&history);
                    // In place of the chat, beside the card of the parent.
                    press(
                        if cfg!(target_os = "macos") {
                            "cmd-enter"
                        } else {
                            "ctrl-enter"
                        },
                        cx,
                    );
                    places!(Some(&total), Some(&history));
                    kinds!(&history, "mrta");
                    view.read_with(cx, |ws, _| check_commits(&chat(ws).subagents.said(&history)));
                    shot!("main-nested-live");
                    press("escape", cx);
                    places!(None, Some(&total));
                    pause!(100);
                    act!(draw);
                    at_row!(&history);
                    shot!("main-live");
                    press("escape", cx);
                    places!(None, None);
                    pause!(100);
                    act!(draw);
                    at_row!(&total);
                    // Both views with the mouse. Above the row is nothing else.
                    let secondary = act!(|_, cx| Modifiers::secondary_key(cx));
                    for modifiers in [Modifiers::default(), secondary] {
                        let mut y = 100.;
                        while view.read_with(cx, |ws, _| {
                            chat(ws).subagents.places() == [None, None]
                        }) {
                            assert!(y < 400., "no row to click");
                            let at = point(size.width * 0.6, px(y));
                            act!(|window, cx| click(at, modifiers, window, cx));
                            y += 10.;
                        }
                        if modifiers == Modifiers::default() {
                            places!(Some(&total), None);
                        } else {
                            places!(None, Some(&total));
                        }
                        press("escape", cx);
                        places!(None, None);
                    }
                    // The end of the work comes while the conversation is open.
                    act!(|window, cx| view.update(cx, |ws, cx| {
                        let key = chat(ws).key;
                        ws.open_subagent(key, total.clone(), false, window, cx);
                        let active = ws.active;
                        ws.chats[active].answer(0, 0, 0, cx);
                    }));
                    until!("the end", free);
                    kinds!(&total, "mrtastaqta");
                    shot!("card-done");
                    act!(|_, cx| view.update(cx, |ws, cx| ws.toggle_files(cx)));
                    shot!("card-behind-files");
                    act!(|_, cx| view.update(cx, |ws, cx| ws.toggle_files(cx)));
                    act!(|window, cx| view.update(cx, |ws, cx| {
                        let key = chat(ws).key;
                        ws.open_subagent(key, total.clone(), true, window, cx);
                    }));
                    kinds!(&total, "mrtastaqta");
                    shot!("main-done");
                    act!(|window, cx| view.update(cx, |ws, cx| {
                        let key = chat(ws).key;
                        ws.open_subagent(key, history.clone(), true, window, cx);
                    }));
                    kinds!(&history, "mrta");
                    view.read_with(cx, |ws, _| {
                        let said = chat(ws).subagents.said(&history);
                        check_commits(&said);
                        assert_eq!(said.matches("It was a mistake").count(), 1);
                    });
                }
                "restored" | "apart" => {
                    until!("the history", |ws: &Workspace| {
                        matches!(chat(ws).history, History::Ready) && !chat(ws).turns.is_empty()
                    });
                    let (total, history) = view.read_with(cx, |ws, _| {
                        (named(ws, "Fix the total"), named(ws, "Read the history"))
                    });
                    let open = |id: &SubagentId, main, cx: &mut AsyncWindowContext| {
                        let opened = cx.update(|window, cx| {
                            view.update(cx, |ws, cx| {
                                let key = chat(ws).key;
                                ws.open_subagent(key, id.clone(), main, window, cx);
                            })
                        });
                        opened.unwrap_or_else(|e| fail(e));
                    };
                    if step == "restored" {
                        open(&total, false, cx);
                        // Its subagent was linked to the call that started it.
                        kinds!(&total, "mrtastaqta");
                        shot!("card-restored");
                        tab_to("the subagent of the subagent", &view, on_row(&history), cx).await;
                        press("enter", cx);
                        places!(Some(&history), None);
                        kinds!(&history, "mrta");
                        let said = view.read_with(cx, |ws, _| chat(ws).subagents.said(&history));
                        check_commits(&said);
                        assert_eq!(said.matches("It was a mistake").count(), 1);
                        shot!("card-nested-restored");
                        open(&history, true, cx);
                        kinds!(&history, "mrta");
                        press("escape", cx);
                        places!(None, Some(&total));
                        kinds!(&total, "mrtastaqta");
                    } else {
                        // Open before the agent is back: it is read again then.
                        open(&total, false, cx);
                        kinds!(&total, "mrtastaqta");
                        send!("Hello");
                        until!("two versions", |ws: &Workspace| {
                            free(ws) && chat(ws).subagents.two_versions(&total)
                        });
                        kinds!(&total, "mrtastaqta");
                        shot!("saved-version");
                        view.update(cx, |ws, cx| {
                            let active = ws.active;
                            ws.chats[active].subagents.turn_over(&total);
                            cx.notify();
                        });
                        kinds!(&total, "a");
                    }
                }
                "measure" => {
                    send!("Inspect long");
                    let start = Instant::now();
                    while !view.read_with(cx, |ws, _| {
                        let subagents = &chat(ws).subagents;
                        let total = subagents.named("Fix the total");
                        total.is_some_and(|id| subagents.told(&id).starts_with("Live paragraph"))
                    }) {
                        pause!(5);
                    }
                    let total = view.read_with(cx, |ws, _| named(ws, "Fix the total"));
                    eprintln!(
                        "long: told in {:.0} ms, {:.0} MiB",
                        millis(start),
                        memory()
                    );
                    for main in [false, true] {
                        let name = if main { "main view" } else { "card" };
                        let start = Instant::now();
                        let mut stall = act!(|window, cx| {
                            let start = Instant::now();
                            view.update(cx, |ws, cx| {
                                let key = chat(ws).key;
                                // Read anew also the second time.
                                ws.close_card(window, cx);
                                ws.leave_subagent(window, cx);
                                ws.open_subagent(key, total.clone(), main, window, cx);
                            });
                            draw(window, cx);
                            millis(start)
                        });
                        let mut tick = Instant::now();
                        while view.read_with(cx, |ws, _| chat(ws).subagents.kinds(&total)).is_none()
                        {
                            stall = stall.max(millis(tick));
                            tick = Instant::now();
                            pause!(1);
                        }
                        stall = stall.max(millis(tick));
                        let first = act!(draw);
                        let rows = view.read_with(cx, |ws, _| chat(ws).subagents.kinds(&total));
                        eprintln!(
                            "long: {name}: {} rows open in {:.0} ms, longest stall {stall:.0} ms, first frame {first:.1} ms",
                            rows.map_or(0, |rows| rows.len()),
                            millis(start)
                        );
                        let mut frames = Vec::new();
                        for _ in 0..200 {
                            let rest = Instant::now();
                            pause!(8);
                            let late = (millis(rest) - 10.).max(0.);
                            frames.push(act!(draw) + late);
                        }
                        assert!(act!(|_, cx| !chat(view.read(cx))
                            .subagents
                            .scroller(&total)
                            .read(cx)
                            .is_scrolled_up()));
                        report(&format!("{name}: live at the end"), frames);
                        for (what, distance, count) in
                            [("scroll up", 120., 600), ("scroll down", -120., 300), ("fling up", 2_500., 300)]
                        {
                            let mut frames = Vec::new();
                            let mut moved = 0;
                            let top = |cx: &mut AsyncWindowContext| {
                                let top = cx.update(|_, cx| {
                                    let scroll = chat(view.read(cx)).subagents.scroller(&total);
                                    let top = scroll.read(cx).logical_scroll_top();
                                    (top.item_ix, top.offset_in_item)
                                });
                                top.unwrap_or_else(|e| fail(e))
                            };
                            for _ in 0..count {
                                let mut frame =
                                    act!(|window, cx| wheel(distance, &total, &view, window, cx));
                                let before = top(cx);
                                let rest = Instant::now();
                                pause!(4);
                                frame += (millis(rest) - 6.).max(0.);
                                frames.push(frame);
                                act!(draw);
                                // What is told at the end must not move the rest.
                                moved += usize::from(top(cx) != before);
                            }
                            report(&format!("{name}: {what}"), frames);
                            eprintln!("long: {name}: {what}: {moved} jumps, now at row {}", top(cx).0);
                        }
                    }
                    view.update(cx, |ws, cx| {
                        let active = ws.active;
                        ws.chats[active].stop(cx);
                    });
                    until!("the end", free);
                    act!(|_, cx| {
                        let scroll = chat(view.read(cx)).subagents.scroller(&total);
                        scroll.update(cx, |s, cx| s.scroll_to_end(cx));
                    });
                    pause!(500);
                    report("finished, at rest", (0..60).map(|_| act!(draw)).collect());
                    // All of it, in order.
                    let said = view.read_with(cx, |ws, _| chat(ws).subagents.said(&total));
                    let mut live = said.lines().filter_map(|line| line.strip_prefix("Live paragraph "));
                    let mut next = 1;
                    assert!(live.all(|line| {
                        next += 1;
                        line == format!("{}.", next - 1)
                    }));
                    eprintln!("long: {} live paragraphs, all in order", next - 1);
                }
                other => fail(format_args!("unknown step: {other}")),
            }
            pause!(500);
            let _ = cx.update(|window, cx| save_frame(output, window, cx));
        })
        .detach();
}
