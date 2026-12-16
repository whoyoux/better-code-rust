//! `BC_UI_CUT` ends the program in the middle of a turn (GIT-05b), with
//! `scripts/tests/mock-acp.cjs` as the Claude adapter. `begin` needs an empty
//! disposable folder in `BC_UI_FILES` and dies once the agent has changed
//! files. `after`, with the same data and without `BC_UI_FILES`, opens the
//! chat: its changes are listed, and an interrupted undo is announced.
use super::*;
use std::{path::Path, process::Command};

fn git(folder: &Path, args: &[&str]) {
    let who = ["-c", "user.name=Test", "-c", "user.email=test@example.com"];
    let mut git = Command::new("git");
    git.current_dir(folder).args(who).args(args);
    assert!(git.status().is_ok_and(|status| status.success()));
}

pub(super) fn drive(
    view: Entity<Workspace>,
    step: String,
    output: std::ffi::OsString,
    window: &mut Window,
    cx: &mut App,
) {
    theme::apply(true, cx);
    view.update(cx, |ws, _| {
        ws.color_mode = ColorMode::Dark;
        ws.settings.setup_done = true;
    });
    window
        .spawn(cx, async move |cx| {
            let pause = async |cx: &mut AsyncWindowContext| {
                cx.background_executor()
                    .timer(Duration::from_millis(50))
                    .await;
            };
            if step == "begin" {
                let folder = std::env::var_os("BC_UI_FILES")
                    .map(PathBuf::from)
                    .unwrap_or_else(|| fail("BC_UI_CUT=begin needs BC_UI_FILES"));
                std::fs::create_dir_all(folder.join("src")).unwrap_or_else(|e| fail(e));
                let order = "// The price in grosze.\n";
                std::fs::write(folder.join("src/order.rs"), order).unwrap_or_else(|e| fail(e));
                git(&folder, &["init", "--quiet"]);
                git(&folder, &["add", "."]);
                git(&folder, &["commit", "--quiet", "-m", "Start"]);
                let _ = cx.update(|window, cx| {
                    view.update(cx, |ws, cx| {
                        ws.input
                            .update(cx, |s, cx| s.set_value("Change and wait", window, cx));
                        ws.send(window, cx);
                    })
                });
                while !folder.join("README.md").exists() {
                    pause(cx).await;
                }
                for _ in 0..10 {
                    pause(cx).await;
                }
                std::process::abort();
            }
            let _ = cx.update(|window, cx| {
                view.update(cx, |ws, cx| {
                    let chat = ws.chats.iter().position(|c| c.project.is_some());
                    ws.show(chat.unwrap_or_else(|| fail("no chat")), window, cx);
                })
            });
            let turn = loop {
                pause(cx).await;
                let found = view.read_with(cx, |ws, _| {
                    let chat = &ws.chats[ws.active];
                    let turn = chat.turns.last()?.checkpoint.clone()?;
                    Some((turn, chat.key, chat.project.clone()?))
                });
                if let Some(found) = found {
                    break found;
                }
            };
            let (checkpoint, key, folder) = turn;
            assert!(checkpoint.late && checkpoint.files == 3);
            let _ = cx.update(|window, cx| {
                view.update(cx, |ws, cx| ws.open_turn(key, 0, window, cx));
            });
            let state = loop {
                pause(cx).await;
                let state = view.read_with(cx, |ws, cx| {
                    ws.files.as_ref().and_then(|p| p.read(cx).undo_state())
                });
                if let Some(state) = state.filter(|state| state.2) {
                    break state;
                }
            };
            // Nothing is chosen and nothing was undone by itself.
            assert!(state.0.is_empty() && !state.1);
            assert!(folder.join("src/vat.rs").exists());
            eprintln!("visual-test: the turn was recorded late");
            let journal = folder.join(".git/better-code/undo");
            let plan = format!(
                "{{\"run\":\"{:032x}\",\"redo\":false,\"steps\":[{{\"path\":\"src/vat.rs\"}}]}}",
                checkpoint.run.0
            );
            std::fs::create_dir_all(&journal).unwrap_or_else(|e| fail(e));
            std::fs::write(journal.join("plan.json"), plan).unwrap_or_else(|e| fail(e));
            view.update(cx, |ws, cx| ws.find_cuts(cx));
            while view.read_with(cx, |ws, _| ws.cuts.is_empty()) {
                pause(cx).await;
            }
            for _ in 0..10 {
                pause(cx).await;
            }
            let _ = cx.update(|window, _| {
                let frame = window.render_to_image().unwrap_or_else(|e| fail(e));
                frame.save(&output).unwrap_or_else(|e| fail(e));
            });
            let panel = view.read_with(cx, |ws, _| ws.files.clone());
            let panel = panel.unwrap_or_else(|| fail("no panel"));
            while panel.read_with(cx, |panel, _| !panel.undo_cut()) {
                pause(cx).await;
            }
            panel.update(cx, |panel, cx| panel.settle_cut(false, cx));
            while view.read_with(cx, |ws, _| !ws.cuts.is_empty()) {
                pause(cx).await;
            }
            eprintln!("visual-test: the undo was put back and the banner is gone");
            let _ = cx.update(|_, cx| cx.quit());
        })
        .detach();
}
