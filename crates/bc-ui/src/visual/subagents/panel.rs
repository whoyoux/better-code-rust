//! `BC_UI_SUBAGENTS=panel-<step>` shows the panel of all subagents (THR-22c),
//! with `scripts/tests/mock-acp.cjs` as the Claude adapter. Besides
//! `BC_UI_CAPTURE` it saves `<that name>-<what>.png` on the way.
//!
//! `crowd` starts twenty subagents in three levels while the main agent is
//! free, goes through the tree with the keyboard, closes and opens a branch,
//! stops one and requires that nobody else stops, also when Stop is asked for
//! one that the agent does not allow. `wait` does the same during a turn, and
//! `ask` stops a subagent that waits for permission. `begin` (which kills the
//! program) and `restored` (with `BC_UI_HISTORY=1` and its data) show the panel
//! after a restart. `open` goes from the panel to a conversation and back.
//! `switch` checks the tabs with a simulated device and a mock ACP session.
//! Optional `BC_UI_LIGHT=1` and `BC_UI_LANG=pl`.
use super::super::*;
use super::press;
use crate::visual::long::draw;
use bc_engine::{SubagentId, SubagentState};
use bc_i18n::ui as t;
use std::time::Instant;

const MODULES: [&str; 5] = ["Module 1", "Module 2", "Module 3", "Module 4", "Module 5"];
/// Those that the agent does not let the user stop.
const FIXED: [&str; 3] = ["Module 5", "Module 2 docs", "Module 3 fixtures"];
const STOPPED: SubagentState = SubagentState::Idle(Some(AgentOutcome::Cancelled));
const FAILED: SubagentState = SubagentState::Idle(Some(AgentOutcome::Failed));
const DONE: SubagentState = SubagentState::Idle(Some(AgentOutcome::Completed));

fn chat(ws: &Workspace) -> &Chat {
    &ws.chats[ws.active]
}

fn named(ws: &Workspace, name: &str) -> SubagentId {
    chat(ws).subagents.named(name).expect("a subagent")
}

/// What the agent was asked to stop, from the log of the adapter.
fn cancelled() -> Vec<String> {
    let dir = std::env::var_os("BETTER_CODE_DATA_DIR").unwrap_or_else(|| fail("no data directory"));
    let log = std::fs::read_to_string(std::path::Path::new(&dir).join("cancel.log"));
    log.unwrap_or_default().lines().map(str::to_owned).collect()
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
            macro_rules! open_list {
                () => {
                    act!(|window, cx| view.update(cx, |ws, cx| ws.toggle_subagent_list(window, cx)));
                    assert!(view.read_with(cx, |ws, _| ws.listing()), "the panel is not shown");
                    act!(draw);
                };
            }
            macro_rules! at_line {
                ($name:expr) => {
                    assert!(
                        act!(|window, cx| chat(view.read(cx)).subagents.line_focused($name, window)),
                        "the keyboard is not at {}",
                        $name
                    )
                };
            }
            let summary = |ws: &Workspace| chat(ws).subagents.summary(chat(ws));
            let stops = |ws: &Workspace| {
                let mut names = chat(ws).subagents.stops(chat(ws));
                names.sort();
                names
            };
            let state = |name: &'static str| {
                move |ws: &Workspace| chat(ws).subagents.state_named(name)
            };
            let twenty = |ws: &Workspace| {
                let rows = &chat(ws).subagents;
                rows.levels().iter().sum::<usize>() == 20
                    && rows.state_named("Module 4 docs") == Some(FAILED)
            };
            // Twenty in three levels, in the order of the tree.
            let check_tree = |ws: &Workspace| {
                let rows = &chat(ws).subagents;
                assert_eq!(rows.levels(), [5, 10, 5]);
                let outline = rows.outline();
                let top: Vec<_> = outline.iter().filter(|(_, at)| *at == 0).collect();
                assert_eq!(top.len(), 5);
                let first: Vec<_> = outline.iter().take(4).cloned().collect();
                let wanted = [
                    ("Module 1", 0),
                    ("Module 1 tests", 1),
                    ("Module 1 fixtures", 2),
                    ("Module 1 docs", 1),
                ];
                let wanted: Vec<_> = wanted.map(|(n, at)| (n.to_owned(), at)).into();
                assert_eq!(first, wanted);
            };
            match &*step {
                "crowd" | "wait" => {
                    let waits = step == "wait";
                    send!(if waits { "Crowd and wait" } else { "Crowd" });
                    until!("twenty subagents", twenty);
                    if waits {
                        assert!(view.read_with(cx, |ws, _| chat(ws).busy()));
                    } else {
                        until!("a free main agent", |ws: &Workspace| !chat(ws).busy());
                    }
                    // Between the turns the agent's work goes on.
                    assert!(view.read_with(cx, |ws, _| {
                        chat(ws).session.as_ref().is_some_and(|s| s.subagents_working())
                    }));
                    open_list!();
                    pause!(300);
                    view.read_with(cx, |ws, _| {
                        check_tree(ws);
                        let working = [t::subagents_working(18), t::subagents_done(1), t::subagents_failed(1)].join(" · ");
                        assert_eq!(summary(ws), working);
                        let mut wanted: Vec<_> = MODULES
                            .iter()
                            .flat_map(|m| [m.to_string(), format!("{m} tests"), format!("{m} docs"), format!("{m} fixtures")])
                            .filter(|name| name != "Module 1 tests" && name != "Module 4 docs")
                            .filter(|name| !FIXED.contains(&name.as_str()))
                            .collect();
                        wanted.sort();
                        assert_eq!(stops(ws), wanted, "Stop only where the agent allows it");
                        assert_eq!(wanted.len(), 15);
                    });
                    shot!("before");
                    // The keyboard: the first line, a branch closed and opened.
                    at_line!("Module 1");
                    press("left", cx);
                    assert!(view.read_with(cx, |ws, _| chat(ws).subagents.closed("Module 1")));
                    assert_eq!(view.read_with(cx, |ws, _| chat(ws).subagents.outline().len()), 17);
                    shot!("closed");
                    press("right", cx);
                    assert!(!view.read_with(cx, |ws, _| chat(ws).subagents.closed("Module 1")));
                    assert_eq!(view.read_with(cx, |ws, _| chat(ws).subagents.outline().len()), 20);
                    press("down", cx);
                    at_line!("Module 1 tests");
                    press("up", cx);
                    at_line!("Module 1");
                    press("end", cx);
                    at_line!("Module 5 docs");
                    shot!("end");
                    press("left", cx);
                    at_line!("Module 5");
                    press("home", cx);
                    for name in ["Module 1 tests", "Module 1 fixtures", "Module 1 docs", "Module 2", "Module 2 tests"] {
                        press("down", cx);
                        at_line!(name);
                    }
                    // Tab goes from the line to its Stop button.
                    press("tab", cx);
                    press("enter", cx);
                    until!("Module 2 tests stopped", |ws: &Workspace| state("Module 2 tests")(ws) == Some(STOPPED));
                    pause!(500);
                    at_line!("Module 2 tests");
                    view.read_with(cx, |ws, _| {
                        for (name, _) in chat(ws).subagents.outline() {
                            if !matches!(&*name, "Module 1 tests" | "Module 2 tests" | "Module 4 docs") {
                                assert_eq!(chat(ws).subagents.state_named(&name), Some(SubagentState::Running), "{name} went on");
                            }
                        }
                        assert_eq!(state("Module 1 tests")(ws), Some(DONE));
                        assert_eq!(state("Module 4 docs")(ws), Some(FAILED));
                        assert_eq!(stops(ws).len(), 14);
                        assert!(!stops(ws).contains(&"Module 2 tests".to_owned()));
                        let after = [t::subagents_working(17), t::subagents_done(1), t::subagents_stopped(1), t::subagents_failed(1)].join(" · ");
                        assert_eq!(summary(ws), after);
                        assert_eq!(chat(ws).busy(), waits, "the main agent is not affected");
                    });
                    assert_eq!(cancelled(), ["child-6"]);
                    // Stop of those that the agent does not allow does nothing.
                    for name in FIXED {
                        let id = view.read_with(cx, |ws, _| named(ws, name));
                        let key = view.read_with(cx, |ws, _| chat(ws).key);
                        view.update(cx, |ws, cx| ws.stop_subagent(key, &id, cx));
                    }
                    // A stale event from another agent session has the same
                    // child name but cannot address the current child.
                    let other = view.read_with(cx, |ws, _| named(ws, "Module 1"));
                    let stale = SubagentId::new("other-session", other.session);
                    view.update(cx, |ws, cx| ws.stop_subagent(chat(ws).key, &stale, cx));
                    // Nor does one that has ended.
                    let ended = view.read_with(cx, |ws, _| named(ws, "Module 2 tests"));
                    let key = view.read_with(cx, |ws, _| chat(ws).key);
                    view.update(cx, |ws, cx| ws.stop_subagent(key, &ended, cx));
                    pause!(800);
                    assert_eq!(cancelled(), ["child-6"]);
                    for name in FIXED {
                        assert_eq!(view.read_with(cx, |ws, _| state(name)(ws)), Some(SubagentState::Running));
                    }
                    shot!("after");
                }
                "ask" => {
                    send!("Delegate");
                    until!("a request", |ws: &Workspace| chat(ws).waiting_for_user());
                    pause!(500);
                    open_list!();
                    pause!(300);
                    view.read_with(cx, |ws, _| {
                        let text = [t::subagents_working(1), t::subagents_waiting(1), t::subagents_done(2)].join(" · ");
                        assert_eq!(summary(ws), text);
                        // It asks for permission and can be stopped.
                        assert!(stops(ws).contains(&"Write the tests".to_owned()));
                    });
                    shot!("asking");
                    let key = view.read_with(cx, |ws, _| chat(ws).key);
                    let tests = view.read_with(cx, |ws, _| named(ws, "Write the tests"));
                    view.update(cx, |ws, cx| ws.stop_subagent(key, &tests, cx));
                    until!("it stopped", |ws: &Workspace| state("Write the tests")(ws) == Some(STOPPED));
                    // Nobody is waited for any more, and the others went on.
                    until!("no request", |ws: &Workspace| !chat(ws).waiting_for_user());
                    view.read_with(cx, |ws, _| {
                        assert_eq!(state("Find the cause")(ws), Some(SubagentState::Running));
                        assert_eq!(state("Check the docs")(ws), Some(DONE));
                    });
                    shot!("stopped");
                }
                "open" => {
                    send!("Crowd");
                    until!("twenty subagents", twenty);
                    until!("a free main agent", |ws: &Workspace| !chat(ws).busy());
                    open_list!();
                    press("down", cx);
                    at_line!("Module 1 tests");
                    // Enter opens the conversation beside the chat, in front of the panel.
                    press("enter", cx);
                    pause!(300);
                    let tests = view.read_with(cx, |ws, _| named(ws, "Module 1 tests"));
                    assert!(!view.read_with(cx, |ws, _| ws.listing()));
                    view.read_with(cx, |ws, _| {
                        assert_eq!(chat(ws).subagents.places(), [Some(&tests), None]);
                    });
                    shot!("card");
                    // The panel is still a tab: back to it with the card behind.
                    open_list!();
                    at_line!("Module 1 tests");
                    pause!(300);
                    assert!(view.read_with(cx, |ws, _| ws.listing() && ws.card().is_none()));
                    view.read_with(cx, |ws, _| {
                        assert_eq!(chat(ws).subagents.places(), [Some(&tests), None]);
                    });
                    shot!("tabs");
                    // Escape in the panel closes it and leaves the card.
                    press("escape", cx);
                    assert!(!view.read_with(cx, |ws, _| ws.listing()));
                    assert!(view.read_with(cx, |ws, _| ws.card() == Some(&tests)));
                    open_list!();
                    press(if cfg!(target_os = "macos") { "cmd-enter" } else { "ctrl-enter" }, cx);
                    assert!(view.read_with(cx, |ws, _| ws.inside() == Some(&tests) && ws.listing()));
                    shot!("main");
                }
                "switch" => {
                    send!("Crowd");
                    until!("twenty subagents", twenty);
                    open_list!();
                    press("enter", cx);
                    act!(draw);
                    assert!(view.read_with(cx, |ws, _| ws.card().is_some() && !ws.listing()));
                    view.update(cx, |ws, cx| ws.toggle_files(cx));
                    assert!(view.read_with(cx, |ws, _| ws.files_open && !ws.listing() && ws.card().is_none()));
                    shot!("files");
                    open_list!();
                    shot!("tabs");
                    let visible = view.update(cx, crate::visual::device::screen);
                    until!("Show", |_: &Workspace| visible());
                    assert!(view.read_with(cx, |ws, _| ws.device.is_open() && !ws.files_open && !ws.listing() && ws.card().is_none()));
                    shot!("device");
                    open_list!();
                    assert!(!visible(), "the tree must hide the device");
                    assert!(view.read_with(cx, |ws, _| !ws.device.is_open() && ws.card().is_none()));
                    shot!("tree");
                    view.update(cx, |ws, cx| ws.toggle_device(cx));
                    until!("Show again", |_: &Workspace| visible());
                    act!(|window, cx| view.update(cx, |ws, cx| {
                        ws.open_subagent(chat(ws).key, named(ws, "Module 2"), false, window, cx);
                    }));
                    act!(draw);
                    assert!(!visible(), "the conversation must hide the device");
                    assert!(view.read_with(cx, |ws, _| ws.card().is_some() && !ws.device.is_open() && !ws.listing()));
                }
                "begin" => {
                    send!("Crowd and wait");
                    until!("twenty subagents", twenty);
                    for _ in 0..3 {
                        pause!(600);
                    }
                    std::process::abort();
                }
                "restored" => {
                    until!("the saved conversation", |ws: &Workspace| {
                        matches!(chat(ws).history, History::Ready) && !chat(ws).turns.is_empty()
                    });
                    until!("twenty subagents", |ws: &Workspace| chat(ws).subagents.levels().iter().sum::<usize>() == 20);
                    open_list!();
                    pause!(300);
                    view.read_with(cx, |ws, _| {
                        check_tree(ws);
                        // Nothing works after a restart, so nothing can be stopped.
                        assert!(stops(ws).is_empty());
                        let text = [t::subagents_done(1), t::subagents_failed(1), t::subagents_interrupted(18)].join(" · ");
                        assert_eq!(summary(ws), text);
                    });
                    shot!("restored");
                    // Session/load replays the old names without capabilities.
                    // Only the two live delegates of the new turn allow Stop.
                    let original = view.read_with(cx, |ws, _| named(ws, "Module 1"));
                    send!("Delegate");
                    until!("a new request", |ws: &Workspace| chat(ws).waiting_for_user());
                    view.read_with(cx, |ws, _| {
                        assert_eq!(named(ws, "Module 1"), original);
                        assert_eq!(chat(ws).subagents.outline().len(), 24);
                        assert_eq!(stops(ws), ["Find the cause", "Write the tests"]);
                    });
                    view.update(cx, |ws, cx| ws.stop_subagent(chat(ws).key, &original, cx));
                    shot!("resumed");
                    assert!(cancelled().is_empty());
                }
                other => fail(format_args!("unknown step: panel-{other}")),
            }
            pause!(300);
            let _ = cx.update(|window, cx| save_frame(output, window, cx));
        })
        .detach();
}
