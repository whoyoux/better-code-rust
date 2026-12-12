//! Opt-in native render smoke test. Never launches an agent or sends a prompt.
use super::*;

pub(super) fn capture(view: &Entity<Workspace>, window: &mut Window) {
    let Some(output) = std::env::var_os("BC_UI_CAPTURE") else {
        return;
    };
    let view = view.clone();
    window.on_next_frame(move |window, cx| {
        if std::env::var_os("BC_UI_CHAT").is_some() {
            theme::apply(false, cx);
            view.update(cx, |workspace, cx| {
                let draft = "Pokaż przykład z testem.";
                workspace.input.update(cx, |s, cx| s.set_value(draft, window, cx));
                workspace.new_chat(window, cx);
                assert_eq!(workspace.active, 1);
                workspace.close(1, window, cx);
                assert_eq!(workspace.input.read(cx).value().as_ref(), draft);
                let chat = &mut workspace.chats[0];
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
                for (id, title, choice, done) in [(1, "cargo fmt --check", Some(0), true), (2, "cargo test --workspace --locked", None, false)] {
                    let (request, _) = PermissionRequest::new(id, title.into(), options());
                    turn.permissions.push(Asked { request, choice, done });
                }
                chat.turns.push(turn);
                chat.scroll.update(cx, |s,cx| s.reset(1,cx));
                cx.notify();
            });
        }
        window.on_next_frame(move |window, cx| {
            let frame = window.render_to_image().expect("GPUI frame");
            assert!(frame.width() > 0 && frame.height() > 0);
            frame.save(output).expect("save GPUI frame");
            cx.quit();
        });
        window.refresh();
        cx.refresh_windows();
    });
}
