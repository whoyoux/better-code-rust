//! `BC_UI_DEFAULTS=<step>` starts a chat in the folder `BC_UI_PROJECT`, whose
//! `.better-code.json` names the model `opus` for Claude (SET-01), with
//! `scripts/tests/mock-acp.cjs` as its adapter: `file` shows Settings → Project
//! with it, `kept` after the chat's own effort was kept for the project,
//! `reset` once that is removed again, and `chat` the conversation in which the
//! agent was told the model. Optional `BC_UI_LIGHT=1`.
use super::*;
use crate::settings::Page;
use bc_engine::defaults::Layer;

pub(super) fn drive(
    view: Entity<Workspace>,
    step: String,
    output: std::ffi::OsString,
    window: &mut Window,
    cx: &mut App,
) {
    let light = std::env::var_os("BC_UI_LIGHT").is_some();
    theme::apply(!light, cx);
    let Some(folder) = std::env::var_os("BC_UI_PROJECT").map(PathBuf::from) else {
        fail("BC_UI_DEFAULTS needs BC_UI_PROJECT");
    };
    view.update(cx, |ws, cx| {
        ws.color_mode = if light {
            ColorMode::Light
        } else {
            ColorMode::Dark
        };
        ws.settings.setup_done = true;
        drop(ws.engine.trust(folder.clone()));
        ws.start_in(folder.clone(), window, cx);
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
            let model = |ws: &Workspace| ws.chats[ws.active].picks.model.clone();
            until(&|ws| model(ws).as_deref() == Some("opus"), cx).await;
            if step == "chat" {
                let _ = cx.update(|window, cx| {
                    view.update(cx, |ws, cx| {
                        ws.input
                            .update(cx, |s, cx| s.set_value("Hello", window, cx));
                        ws.send(window, cx);
                    })
                });
                let told = |ws: &Workspace| {
                    let chat = &ws.chats[ws.active];
                    !chat.busy() && chat.started() && chat.options.model() == Some("opus")
                };
                until(&told, cx).await;
            } else {
                let source = |ws: &Workspace| ws.effort_source();
                if step != "file" {
                    view.update(cx, |ws, cx| {
                        let chat = ws.active;
                        ws.chats[chat].picks.effort = Some("medium".into());
                        ws.keep_for_project(cx);
                    });
                    // The folder may have had a value of the user's before.
                    let kept =
                        |ws: &Workspace| !ws.defaults.saving && source(ws) == Layer::UserForProject;
                    until(&kept, cx).await;
                }
                if step == "reset" {
                    view.update(cx, |ws, cx| ws.forget_all(cx));
                    until(&|ws| source(ws) != Layer::UserForProject, cx).await;
                }
                view.update(cx, |ws, cx| {
                    ws.settings.page = Page::Project;
                    ws.open_settings(None, cx);
                    ws.settings.page = Page::Project;
                    cx.notify();
                });
            }
            cx.background_executor()
                .timer(Duration::from_millis(700))
                .await;
            let _ = cx.update(|window, cx| save_frame(output, window, cx));
        })
        .detach();
}
