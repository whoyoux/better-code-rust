//! `BC_UI_SUBAGENTS` shows the rows of subagents (THR-22a; their
//! conversations are in `visual/conversation.rs`), with
//! `scripts/tests/mock-acp.cjs` as the Claude adapter: `working` while one
//! works and one waits for permission, `folded` the same group folded with the
//! keyboard, `done` after the permission was given with the keyboard,
//! `stopped` after Stop, `failed` with one that failed and one that was
//! stopped, and `begin`, which dies during the work. `restored` (with
//! `BC_UI_HISTORY=1` and the data of a `done`, `failed` or `begin` run) is the
//! conversation after a restart, and `resumed` sends another message in it.
//! `tool` needs the fixture as Kilo Code, whose subagent stays a tool call.
//! `panel-<step>` shows the panel of all subagents (THR-22c), see
//! `visual/subagents/panel.rs`. Optional `BC_UI_LIGHT=1`.
use super::edit::key;
use super::*;
use bc_engine::SubagentState;

mod panel;

/// The names and states in each group of turn `ix`.
fn rows(ws: &Workspace, ix: usize) -> Vec<Vec<(String, SubagentState)>> {
    let chat = &ws.chats[ws.active];
    let turn = chat.turns.get(ix).expect("a turn");
    let mut groups = chat.subagents.group(turn, ix);
    groups.pieces(turn);
    groups.listed()
}

/// Presses a key and lets it go: buttons act only then.
pub(super) fn press(name: &'static str, cx: &mut AsyncWindowContext) {
    cx.update(|window, cx| {
        key(name, window, cx);
        let keystroke = Keystroke::parse(name).unwrap_or_else(|e| fail(e));
        let up = gpui_kit::KeyUpEvent { keystroke };
        window.dispatch_event(gpui_kit::PlatformInput::KeyUp(up), cx);
    })
    .unwrap_or_else(|e| fail(e));
}

/// Presses Tab until `there`, as a user without a mouse does.
pub(super) async fn tab_to(
    what: &str,
    view: &Entity<Workspace>,
    there: impl Fn(&Workspace, &Window, &App) -> bool,
    cx: &mut AsyncWindowContext,
) {
    for _ in 0..80 {
        let found = cx.update(|window, cx| {
            key("tab", window, cx);
            there(view.read(cx), window, cx)
        });
        if found.unwrap_or_else(|e| fail(e)) {
            return;
        }
    }
    fail(format!("Tab never reaches {what}"));
}

pub(super) fn drive(
    view: Entity<Workspace>,
    step: String,
    output: std::ffi::OsString,
    window: &mut Window,
    cx: &mut App,
) {
    if let Some(step) = step.strip_prefix("panel-") {
        return panel::drive(view, step.to_owned(), output, window, cx);
    }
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
            let until = async |done: &dyn Fn(&Workspace) -> bool, cx: &mut AsyncWindowContext| {
                while !view.read_with(cx, |ws, _| done(ws)) {
                    cx.background_executor()
                        .timer(Duration::from_millis(50))
                        .await;
                }
            };
            let pause = async |cx: &mut AsyncWindowContext| {
                cx.background_executor()
                    .timer(Duration::from_millis(600))
                    .await;
            };
            let send = |text: &str, cx: &mut AsyncWindowContext| {
                let sent = cx.update(|window, cx| {
                    view.update(cx, |ws, cx| {
                        ws.input.update(cx, |s, cx| s.set_value(text, window, cx));
                        ws.send(window, cx);
                    })
                });
                sent.unwrap_or_else(|e| fail(e));
            };
            let free = |ws: &Workspace| !ws.chats[ws.active].busy();
            let waiting = |ws: &Workspace| ws.chats[ws.active].waiting_for_user();
            use SubagentState::{Idle, Running};
            const DONE: SubagentState = Idle(Some(AgentOutcome::Completed));
            const STOPPED: SubagentState = Idle(Some(AgentOutcome::Cancelled));
            const FAILED: SubagentState = Idle(Some(AgentOutcome::Failed));
            let check = |ix: usize, states: [SubagentState; 3], cx: &mut AsyncWindowContext| {
                let found = view.read_with(cx, |ws, _| rows(ws, ix));
                let names = ["Find the cause", "Write the tests", "Check the docs"];
                let wanted: Vec<_> = names.map(String::from).into_iter().zip(states).collect();
                assert_eq!(found, [wanted], "turn {ix}");
                view.read_with(cx, |ws, _| {
                    let chat = &ws.chats[ws.active];
                    let turn = chat.turns.get(ix).expect("a turn");
                    // The call that started the first one is there, but not shown.
                    let pieces = chat.subagents.group(turn, ix).pieces(turn);
                    assert_eq!(turn.tools.len(), 1);
                    assert!(!pieces.iter().any(|piece| matches!(piece, Piece::Tool(_))));
                });
            };
            match &*step {
                "working" | "folded" | "done" | "stopped" => {
                    send("Delegate", cx);
                    until(&waiting, cx).await;
                    pause(cx).await;
                    check(0, [Running, Running, DONE], cx);
                }
                "failed" => {
                    send("Delegate and fail", cx);
                    until(&|ws: &Workspace| !free(ws), cx).await;
                    until(&free, cx).await;
                    check(0, [STOPPED, FAILED, DONE], cx);
                }
                "begin" => {
                    send("Delegate and wait", cx);
                    let three = |ws: &Workspace| {
                        rows(ws, 0)
                            .first()
                            .is_some_and(|group| group.len() == 3 && group[2].1 == DONE)
                    };
                    until(&three, cx).await;
                    // Long enough for the store to have it.
                    for _ in 0..3 {
                        pause(cx).await;
                    }
                    std::process::abort();
                }
                "tool" => {
                    view.update(cx, |ws, _| {
                        let kilo = ws.profiles.iter().find(|p| p.id == "kilo");
                        let chat = ws.active;
                        ws.chats[chat].profile = *kilo.expect("the Kilo Code profile");
                        ws.chats[chat].picks = Picks::default();
                    });
                    send("Delegate", cx);
                    until(&|ws: &Workspace| !free(ws), cx).await;
                    until(&free, cx).await;
                    view.read_with(cx, |ws, _| {
                        let turn = ws.chats[ws.active].turns.get(0).expect("a turn");
                        assert!(rows(ws, 0).is_empty());
                        assert!(turn.pieces().iter().any(|p| matches!(p, Piece::Tool(_))));
                    });
                }
                "restored" | "resumed" => {
                    let there = |ws: &Workspace| {
                        let chat = &ws.chats[ws.active];
                        matches!(chat.history, History::Ready) && !chat.turns.is_empty()
                    };
                    until(&there, cx).await;
                    let before = view.read_with(cx, |ws, _| rows(ws, 0));
                    assert_eq!(before.iter().map(Vec::len).collect::<Vec<_>>(), [3]);
                    for (name, state) in &before[0] {
                        assert!(!state.working(), "{name} still works after a restart");
                    }
                    if step == "resumed" {
                        send("Delegate", cx);
                        until(&waiting, cx).await;
                        pause(cx).await;
                        assert_eq!(view.read_with(cx, |ws, _| rows(ws, 0)), before);
                        check(1, [Running, Running, DONE], cx);
                    }
                }
                other => fail(format_args!("unknown step: {other}")),
            }
            let header = |ws: &Workspace, window: &Window, _: &App| {
                let chat = &ws.chats[ws.active];
                let turn = chat.turns.get(0).expect("a turn");
                chat.subagents.group(turn, 0).first_focused(window)
            };
            let folded = |cx: &mut AsyncWindowContext| {
                view.read_with(cx, |ws, _| {
                    let chat = &ws.chats[ws.active];
                    let turn = chat.turns.get(0).expect("a turn");
                    chat.subagents.group(turn, 0).first_folded()
                })
            };
            match &*step {
                "folded" => {
                    tab_to("the group", &view, header, cx).await;
                    press("enter", cx);
                    assert!(folded(cx), "Enter folds the group");
                    press("space", cx);
                    assert!(!folded(cx), "Space opens it again");
                    press("enter", cx);
                    assert!(folded(cx));
                }
                "done" => {
                    // The group, its subagents, then the first button of the card.
                    tab_to("the group", &view, header, cx).await;
                    for name in ["Find the cause", "Write the tests", "Check the docs"] {
                        press("tab", cx);
                        let there = cx.update(|window, cx| {
                            let ws = view.read(cx);
                            let subagents = &ws.chats[ws.active].subagents;
                            let id = subagents.named(name).expect("a subagent");
                            subagents.row_focused(&id, window)
                        });
                        assert!(there.unwrap_or_else(|e| fail(e)), "Tab skips {name}");
                    }
                    press("tab", cx);
                    press("enter", cx);
                    until(&free, cx).await;
                    check(0, [DONE, DONE, DONE], cx);
                }
                "stopped" => {
                    view.update(cx, |ws, cx| {
                        let active = ws.active;
                        ws.chats[active].stop(cx);
                        cx.notify();
                    });
                    until(&free, cx).await;
                    check(0, [STOPPED, STOPPED, DONE], cx);
                }
                _ => {}
            }
            pause(cx).await;
            let _ = cx.update(|window, cx| save_frame(output, window, cx));
        })
        .detach();
}
