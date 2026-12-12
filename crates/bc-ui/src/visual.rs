//! Opt-in render test. Only BC_UI_AGENT opens a real ACP session, without a prompt.
use super::*;

pub(super) fn capture(view: &Entity<Workspace>, window: &mut Window) {
    let Some(output) = std::env::var_os("BC_UI_CAPTURE") else {
        return;
    };
    let view = view.clone();
    window.on_next_frame(move |window, cx| {
        if let Ok(agent) = std::env::var("BC_UI_AGENT") {
            view.update(cx, |workspace, cx| {
                let profile = *workspace.profiles.iter().find(|p| p.name == agent).expect("agent name");
                workspace.input.update(cx, |s, cx| s.set_value("Szkic", window, cx));
                let active = &mut workspace.chats[workspace.active];
                let original = active.thread;
                let picks = active.picks.clone();
                if std::env::var_os("BC_UI_EXISTING").is_some() {
                    assert_ne!(profile.name, active.profile.name);
                    active.turns.push(Turn::new("Poprzednia wiadomość".into(), cx));
                    active.scroll.update(cx, |s,cx| s.reset(1,cx));
                    workspace.open_models(profile, window, cx);
                } else {
                    workspace.toggle_menu(Setting::Model, true, window, cx);
                    if workspace.model_chat().profile.name != agent {
                        workspace.open_models(profile, window, cx);
                    }
                }
                if let Ok(query) = std::env::var("BC_UI_FILTER") {
                    workspace.model_search.update(cx, |s,cx| s.set_value(query,window,cx));
                }
                assert_eq!(workspace.chats[workspace.active].thread, original);
                assert_eq!(workspace.chats[workspace.active].picks, picks);
            });
        }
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
                chat.picks = bc_engine::Picks {
                    mode: Some("default".into()),
                    model: Some("default".into()),
                    effort: Some("high".into()),
                };
                chat.scroll.update(cx, |s,cx| s.reset(1,cx));
                let choice = |id: &str, name: &str, description: Option<&str>, group: Option<&str>| bc_engine::Choice {
                    id: id.into(),
                    name: name.into(),
                    description: description.map(Into::into),
                    group: group.map(Into::into),
                };
                let models = [
                    ("default", "Default (recommended)", None),
                    ("opus", "Opus", Some("Opus 5.5 · Most capable for complex work")),
                    ("sonnet", "Sonnet", Some("Sonnet 5.5 · Best for everyday tasks")),
                    ("haiku", "Haiku", Some("Haiku 5.5 · Fastest for quick answers")),
                ];
                workspace.options_seen.insert(
                    chat.profile.name,
                    bc_engine::SessionOptions {
                        mode: Some(Choices {
                            current: "auto".into(),
                            choices: vec![
                                choice("default", "Manual", Some("Always ask before making changes"), None),
                                choice("acceptEdits", "Accept edits", Some("Automatically accept all file edits"), None),
                                choice("auto", "Auto", Some("Claude handles permission decisions"), None),
                            ],
                        }),
                        model: Some(Choices {
                            current: "default".into(),
                            choices: if std::env::var_os("BC_UI_MANY").is_some() {
                                // A gateway list like Kilo's, with the search box.
                                ["anthropic/claude-sonnet-4.5", "deepseek/deepseek-v3.2", "google/gemini-3-pro", "mistralai/devstral-2", "moonshotai/kimi-k2", "openai/gpt-6-sol", "qwen/qwen3-coder", "x-ai/grok-code-fast", "z-ai/glm-4.6", "kilo-auto/free"]
                                    .map(|id| choice(&format!("kilo/{id}"), &format!("Kilo Gateway/{id}"), None, None))
                                    .to_vec()
                            } else {
                                models.iter().map(|(id, name, d)| choice(id, name, *d, None)).collect()
                            },
                        }),
                        effort: Some(Choices {
                            current: "default".into(),
                            choices: ["default", "low", "medium", "high", "max"]
                                .map(|id| choice(id, &id[..1].to_uppercase().chars().chain(id[1..].chars()).collect::<String>(), None, None))
                                .to_vec(),
                        }),
                    },
                );
                // BC_UI_MENU=mode|model|effort shows that menu open (BC_UI_MODES: mode).
                workspace.open_menu = match std::env::var("BC_UI_MENU").ok().as_deref() {
                    Some("model") => Some(Setting::Model),
                    Some("effort") => Some(Setting::Effort),
                    Some(_) => Some(Setting::Mode),
                    None => std::env::var_os("BC_UI_MODES").map(|_| Setting::Mode),
                };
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
        let deadline = std::time::Instant::now() + std::time::Duration::from_secs(90);
        save_when_loaded(view, output, deadline, window);
        window.refresh();
        cx.refresh_windows();
    });
}

/// Wait for the history or the real agent's catalog independently of frame rate.
fn save_when_loaded(
    view: Entity<Workspace>,
    output: std::ffi::OsString,
    deadline: std::time::Instant,
    window: &mut Window,
) {
    window.on_next_frame(move |window, cx| {
        let workspace = view.read(cx);
        let chat = workspace.model_chat();
        let ready = matches!(chat.history, History::Ready) && chat.settings_editable();
        if !ready {
            assert!(std::time::Instant::now() < deadline, "render timed out");
            save_when_loaded(view, output, deadline, window);
            window.refresh();
            return;
        }
        if let Ok(agent) = std::env::var("BC_UI_AGENT") {
            assert_eq!(chat.profile.name, agent);
            assert!(!chat.started());
            assert_eq!(workspace.input.read(cx).value().as_ref(), "Szkic");
            let models = chat
                .options
                .model
                .as_ref()
                .unwrap_or_else(|| panic!("ACP model catalog: {:?}", chat.error));
            assert!(!models.choices.is_empty());
            if let Ok(filter) = std::env::var("BC_UI_FILTER") {
                let matches: Vec<_> = models
                    .choices
                    .iter()
                    .filter(|c| c.id.to_lowercase().contains(&filter))
                    .map(|c| &c.id)
                    .take(4)
                    .collect();
                println!("Matching IDs: {matches:?}");
            }
            if let Ok(target) = std::env::var("BC_UI_PICK") {
                if workspace.open_menu == Some(Setting::Model) {
                    assert!(models.get(&target).is_some());
                    view.update(cx, |workspace, cx| {
                        workspace.choose(Setting::Model, target, cx)
                    });
                    save_when_loaded(view, output, deadline, window);
                    window.refresh();
                    return;
                }
                assert!(workspace.preview.is_none());
                assert_eq!(workspace.default_model.as_ref().unwrap().id, target);
                assert_eq!(chat.model(), Some(target.as_str()));
                assert_eq!(workspace.preferred[chat.profile.name].model, Some(target));
                if std::env::var_os("BC_UI_EXISTING").is_some() {
                    let old = &workspace.chats[workspace.active - 1];
                    assert_ne!(old.profile.name, agent);
                    assert_eq!(old.turns.len(), 1);
                    assert_eq!(chat.project, old.project);
                }
            } else {
                assert_eq!(workspace.open_menu, Some(Setting::Model));
            }
            println!(
                "{}: {} models before the first prompt",
                chat.profile.name,
                models.choices.len()
            );
            if std::env::var_os("BC_UI_DISMISS").is_some() {
                let active = &workspace.chats[workspace.active];
                let original = (
                    active.thread,
                    active.picks.clone(),
                    workspace.default_model.clone(),
                );
                view.update(cx, |ws, cx| {
                    ws.toggle_menu(Setting::Model, false, window, cx);
                    assert!(ws.preview.is_none() && ws.open_menu.is_none());
                    let active = &ws.chats[ws.active];
                    assert_eq!(
                        (
                            active.thread,
                            active.picks.clone(),
                            ws.default_model.clone()
                        ),
                        original
                    );
                    assert_eq!(ws.input.read(cx).value().as_ref(), "Szkic");
                });
            }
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
