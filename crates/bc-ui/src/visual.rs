//! Opt-in native render smoke test. Never launches an agent or sends a prompt.
use super::*;

pub(super) fn capture(view: &Entity<Workspace>, window: &mut Window) {
    let Some(output) = std::env::var_os("BC_UI_CAPTURE") else {
        return;
    };
    let view = view.clone();
    window.on_next_frame(move |window, cx| {
        if std::env::var_os("BC_UI_CHAT").is_some() {
            theme::apply(std::env::var_os("BC_UI_LIGHT").is_none(), cx);
            view.update(cx, |workspace, cx| {
                let draft = "Pokaż przykład z testem.";
                workspace.input.update(cx, |s, cx| s.set_value(draft, window, cx));
                let fresh = workspace.active;
                workspace.new_chat(window, cx);
                assert_eq!(workspace.active, fresh + 1);
                workspace.close(fresh + 1, window, cx);
                assert_eq!(workspace.active, fresh);
                assert_eq!(workspace.input.read(cx).value().as_ref(), draft);
                let chat = &mut workspace.chats[fresh];
                let answer = "W katalogu projektu uruchom **cargo test**.\n\n```sh\ncargo test --workspace --locked\n```";
                let mut turn = Turn::new("Jak sprawdzić wszystkie pakiety w workspace?".into(), cx);
                turn.answer = cx.new(|cx| TextViewState::markdown(answer, cx).selectable(true));
                turn.plain = answer.into();
                let options = || {
                    use bc_engine::{PermissionKind::*, PermissionOption};
                    [("allow", "Zezwól", AllowOnce), ("always", "Zawsze zezwalaj", AllowAlways), ("reject", "Odrzuć", RejectOnce)]
                        .map(|(id, label, kind)| PermissionOption { id: id.into(), label: label.into(), kind })
                        .to_vec()
                };
                turn.permissions.push(Asked { id: 1, title: "cargo fmt --check".into(), options: Vec::new(), live: None, choice: Some(("Zezwól".into(), true)), done: true });
                let (request, _) = PermissionRequest::new(2, "cargo test --workspace --locked".into(), options());
                turn.permissions.push(Asked { id: 2, title: request.title.clone(), options: request.options.clone(), live: Some(request), choice: None, done: false });
                chat.turns.push(turn);
                chat.mode = Some("default".into());
                chat.scroll.update(cx, |s,cx| s.reset(1,cx));
                let choice = |id: &str, name: &str, description: &str| bc_engine::ModeChoice {
                    id: id.into(),
                    name: name.into(),
                    description: Some(description.into()),
                };
                workspace.modes_seen.insert(
                    chat.profile.name,
                    Modes {
                        current: "auto".into(),
                        choices: vec![
                            choice("default", "Manual", "Always ask before making changes"),
                            choice("acceptEdits", "Accept edits", "Automatically accept all file edits"),
                            choice("auto", "Auto", "Claude handles permission decisions"),
                        ],
                    },
                );
                workspace.open_mode_menu = std::env::var_os("BC_UI_MODES").is_some();
                cx.notify();
            });
        }
        if let Some(folded) = std::env::var_os("BC_UI_COLLAPSE") {
            // Fold the sidebar group of the project folder with this name.
            view.update(cx, |workspace, _| {
                let project = workspace
                    .chats
                    .iter()
                    .filter_map(|c| c.project.clone())
                    .find(|p| p.file_name() == Some(folded.as_os_str()));
                workspace.collapsed.insert(project);
            });
        }
        if std::env::var_os("BC_UI_HISTORY").is_some() {
            // Open the most recent saved thread (listed right below the fresh chat).
            view.update(cx, |workspace, cx| {
                let saved = workspace.active.checked_sub(1).expect("a saved thread");
                workspace.show(saved, window, cx);
            });
        }
        save_when_loaded(view, output, 600, window);
        window.refresh();
        cx.refresh_windows();
    });
}

/// Saves a frame once the active chat's history is on screen, or after `frames`.
fn save_when_loaded(
    view: Entity<Workspace>,
    output: std::ffi::OsString,
    frames: u32,
    window: &mut Window,
) {
    window.on_next_frame(move |window, cx| {
        let workspace = view.read(cx);
        let ready = matches!(workspace.chats[workspace.active].history, History::Ready);
        if !ready && frames > 0 {
            save_when_loaded(view, output, frames - 1, window);
            window.refresh();
            return;
        }
        // One more frame so the loaded turns are laid out.
        window.on_next_frame(move |window, cx| {
            let frame = window.render_to_image().expect("GPUI frame");
            assert!(frame.width() > 0 && frame.height() > 0);
            frame.save(output).expect("save GPUI frame");
            cx.quit();
        });
        window.refresh();
    });
}
