//! Opt-in render test. Only BC_UI_AGENT and BC_UI_CACHED open an ACP session,
//! without a prompt.
//!
//! `BC_UI_HISTORY=1 BC_UI_USAGE=1` checks the stored answer and composer
//! measurements after an offline `acp_probe --usage` run. Optional `BC_UI_LIGHT=1`.
//!
//! `BC_UI_CHAT=1 BC_UI_ARGS=1` shows the card of a tool that has only arguments.
//!
//! `BC_UI_QUEUE` drives the message queue (CMP-07) through the real window and
//! a test adapter (`scripts/tests/mock-acp.cjs` as Kilo Code in a disposable
//! `BETTER_CODE_AGENTS_DIR`), never a real one: `busy` shows three messages
//! waiting during a turn, `edit` one of them open, `paused` the queue after
//! Stop, `done` after it was resumed and emptied, `hidden` the sidebar after
//! the turn failed in a chat that is not open (the same directory without
//! `BC_UI_QUEUE` shows the sidebar after a restart, `BC_UI_COLLAPSE=` folded). With `BC_UI_HISTORY=1` and
//! the data directory of a `busy` run, `restored` shows what came back and
//! `resumed` sends it. Optional `BC_UI_LIGHT=1`.
//!
//! `BC_UI_ATTACH` drives attachments (CMP-04) the same way, with the files of
//! `BC_UI_PASTE` (a path list) pasted into the composer: `draft` before
//! sending, `sent` in the history, `queue` in a waiting message, `edit` with
//! that message open, `refused` an agent without images (`BC_MOCK_NO_IMAGES=1`)
//! and `missing` after the first file was DELETED. `long` shows a message over
//! the limit (CMP-01b) and `long-sent` sends it as a file; both without files. `restored` and `resumed`
//! need `BC_UI_HISTORY=1` and the data directory of a `queue` run.
//!
//! `BC_UI_THOUGHTS` shows reasoning (TML-06) from the same fixture:
//! `thinking` while it is told, `folded` and `open` in a finished turn, and
//! `restored` (with `BC_UI_HISTORY=1` and the data of a `folded` run) opened
//! after a restart.
//!
//! `BC_UI_SETTINGS=1 BC_UI_PAGE=general` shows the language and the logs
//! (DIA-01); `BC_UI_OPEN_LOGS=1` also opens the folder as its button does.
//!
//! `BC_UI_DESKTOP=ask|on|fail` offers a desktop shortcut that only pretends
//! (DSK-03o): the question, or the option for `BC_UI_PAGE=general`. `keys`
//! answers the question with Enter, Tab and Escape first.
//!
//! `BC_UI_THEME=<file>` loads a VS Code theme (SET-09) before any of the other
//! modes, and `builtin.<name>` chooses a bundled one; a light one needs `BC_UI_LIGHT=1`. It stays in the data directory, so
//! a second run without it shows the window after a restart.
//! `BC_UI_SETTINGS=1 BC_UI_PAGE=appearance` shows the picker with a broken
//! theme file, with `BC_UI_STEP=plain` without it and with `BC_UI_IMPORT=<file>`
//! while loading that file as the button does.
//!
//! `BC_UI_FILES=<folder>` opens the file panel (PNL-05) and `BC_UI_FILE=<path in
//! it>` a file. Optional `BC_UI_FILES_WIDTH=<px>`, `BC_UI_WINDOW=<w>x<h>` (any mode) and
//! `BC_UI_LIGHT=1`. `BC_UI_EDGE` drags its edge, see `visual/edge.rs`.
//!
//! `BC_UI_EDIT` edits files, see `visual/edit.rs`.
//!
//! `BC_UI_DRAFTS` kills the program over unsaved text, see `visual/drafts.rs`.
//!
//! `BC_UI_CUT` ends the program in the middle of a turn, see `visual/cut.rs`.
//!
//! `BC_UI_NAMES` names and pins a chat, see `visual/names.rs`.
//!
//! `BC_UI_SEARCH` searches all chats and one, see `visual/search.rs`.
//!
//! `BC_UI_CLOSING` closes the window during work, see `visual/closing.rs`.
//!
//! `BC_UI_TRUST` asks about a new folder, see `visual/trust.rs`. Every other
//! try trusts the folder in `BC_UI_FILES`.
//!
//! `BC_UI_NOTIFY` posts system notifications, see `visual/notify.rs`.
//!
//! `BC_UI_KEYS` presses the keys shared with the terminal, see `visual/keys.rs`.
//!
//! `BC_UI_LIVE` edits the settings and themes, see `visual/live.rs`.
//!
//! `BC_UI_PDF` reads PDF files, see `visual/pdf.rs`.
//! `BC_UI_TERMINAL` runs commands in the terminal, see `visual/terminal.rs`.
//!
//! `BC_UI_CONVERSATION` opens conversations of subagents, see
//! `visual/conversation.rs`.
//! `BC_UI_DEVICE` shows simulators in the right panel, see `visual/device.rs`.
//!
//! `BC_UI_SUGGEST` names a file in a message, see `visual/suggest.rs`.
//!
//! `BC_UI_HINTS` checks types, errors and definitions, see `visual/hints.rs`.
//!
//! `BC_UI_CHANGES` goes through changes in Git, see `visual/changes.rs`.
//!
//! `BC_UI_CODE` shows and measures the colors of code, see `visual/code.rs`.
//!
//! The saved model catalog is checked in two runs on one disposable
//! `BETTER_CODE_DATA_DIR` (and an empty `BETTER_CODE_AGENTS_DIR`, so no agent
//! can start): `BC_UI_SEED_CATALOG=1` saves sample lists, then
//! `BC_UI_CACHED="Codex,Claude Code,Codex"` clicks those providers in the model
//! menu and requires each list at once. `BC_UI_PICK` then chooses a model.
//! With `BC_UI_SETTLE` the run also waits for the last provider's session (an
//! adapter must be installed) and requires the choice and the session's own
//! list to be in effect.
//! `scripts/tests/mock-acp.cjs` installed as the Claude adapter offers a
//! `default` row and effort levels: `BC_UI_AGENT="Claude Code"` with
//! `BC_UI_PICK=default` shows an open session, and a second run with only
//! `BC_UI_CAPTURE` a new chat after a restart (UI-03).
//! With `BC_UI_AGENT`, `BC_UI_LIVE_MODEL` waits for a model that the test
//! adapter adds after opening the session.
use super::*;
use std::time::Duration;

mod ask;
mod changes;
mod closing;
mod code;
mod conversation;
mod cut;
mod desktop;
mod device;
mod drafts;
mod edge;
mod edit;
mod hints;
mod keys;
mod live;
mod long;
mod names;
mod notify;
mod pdf;
mod project;
mod search;
mod subagents;
mod suggest;
mod terminal;
mod trust;

/// A stalled GUI cannot advance its own timeout. Bound the entire opt-in probe,
/// including window creation, drawing and shutdown, independently of GPUI.
pub(super) fn start_watchdog() {
    // A failed check is not a crash: without this macOS shows its crash report
    // to whoever sits at the computer.
    let hook = std::panic::take_hook();
    std::panic::set_hook(Box::new(move |info| {
        hook(info);
        std::process::exit(1);
    }));
    if std::env::var_os("BC_UI_CAPTURE").is_none() {
        return;
    }
    let seconds = std::env::var("BC_UI_TIMEOUT_SECS")
        .ok()
        .and_then(|v| v.parse::<u64>().ok())
        .filter(|s| *s > 0)
        .unwrap_or(90);
    eprintln!("visual-test: opening window (timeout {seconds}s)");
    std::thread::spawn(move || {
        std::thread::sleep(Duration::from_secs(seconds));
        eprintln!("visual-test: timed out after {seconds}s");
        std::process::exit(124);
    });
}

/// A command of a try. On Windows it must not flash a console window, as the
/// tries look for the windows of the application itself.
fn quiet(program: &str) -> std::process::Command {
    #[allow(unused_mut)]
    let mut command = std::process::Command::new(program);
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt as _;
        const CREATE_NO_WINDOW: u32 = 0x0800_0000;
        command.creation_flags(CREATE_NO_WINDOW);
    }
    command
}

fn fail(reason: impl std::fmt::Display) -> ! {
    eprintln!("visual-test: {reason}");
    std::process::exit(1)
}

pub(super) fn capture(view: &Entity<Workspace>, window: &mut Window, cx: &mut App) {
    let Some(output) = std::env::var_os("BC_UI_CAPTURE") else {
        return;
    };
    let view = view.clone();
    window.defer(cx, move |window, cx| {
        eprintln!("visual-test: window ready");
        // The first notification registers its sender in the user's registry,
        // so a try must not use the name of the installed application.
        if cfg!(windows) {
            cx.set_app_identity("better-code.visual-test", "Better Code (test)");
        }
        // BC_UI_LANG=pl|en switches the open window as Settings → General does.
        if let Ok(code) = std::env::var("BC_UI_LANG") {
            let Some(lang) = bc_i18n::Lang::from_code(&code) else {
                fail(format_args!("unknown language: {code}"));
            };
            view.update(cx, |workspace, cx| workspace.set_language(lang, window, cx));
        }
        if let Ok(mode) = std::env::var("BC_UI_DESKTOP") {
            if mode == "keys" {
                desktop::keys(view, output, window, cx);
                return;
            }
            desktop::offer(&mode, &view, window, cx);
        }
        if let Some(id) = std::env::var("BC_UI_THEME")
            .ok()
            .filter(|id| id.starts_with("builtin."))
        {
            view.update(cx, |workspace, cx| {
                let Some(info) = theme::store(cx).themes().find(|info| info.id == id) else {
                    fail(format_args!("unknown theme: {id}"));
                };
                workspace.select_theme(info.appearance, id, cx);
            });
        } else if let Some(file) = std::env::var_os("BC_UI_THEME") {
            view.update(cx, |workspace, cx| {
                let Some(files) = &workspace.settings.themes else {
                    fail("no configuration folder");
                };
                match files.import(theme::store(cx).clone(), file.as_ref()) {
                    Ok(imported) => theme::replace(imported.themes, cx),
                    Err(error) => fail(error),
                }
            });
        }
        if let Ok(agent) = std::env::var("BC_UI_AGENT") {
            eprintln!("visual-test: opening ACP catalog for {agent}");
            view.update(cx, |workspace, cx| {
                let Some(&profile) = workspace.profiles.iter().find(|p| p.name == agent) else {
                    fail(format_args!("unknown agent: {agent}"));
                };
                workspace.input.update(cx, |s, cx| s.set_value("Draft", window, cx));
                let active = &mut workspace.chats[workspace.active];
                let original = active.thread;
                let picks = active.picks.clone();
                if std::env::var_os("BC_UI_EXISTING").is_some() {
                    if profile.name == active.profile.name {
                        fail("BC_UI_EXISTING requires a different provider or a fresh data directory");
                    }
                    active.turns.push(Turn::new("Earlier message".into(), cx));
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
            let light = std::env::var_os("BC_UI_LIGHT").is_some();
            theme::apply(!light, cx);
            view.update(cx, |workspace, cx| {
                workspace.color_mode = if light { ColorMode::Light } else { ColorMode::Dark };
                let draft = "Show an example with a test.";
                workspace.input.update(cx, |s, cx| s.set_value(draft, window, cx));
                let fresh = workspace.active;
                workspace.new_chat(window, cx);
                assert_eq!(workspace.active, fresh + 1);
                workspace.close(fresh + 1, window, cx);
                assert_eq!(workspace.active, fresh);
                assert_eq!(workspace.input.read(cx).value().as_ref(), draft);
                let chat = &mut workspace.chats[fresh];
                let answer = "Run **cargo test** in the project folder.\n\n```sh\ncargo test --workspace --locked\n```";
                let mut turn = Turn::new("How do I check every package in the workspace?".into(), cx);
                turn.push_text("I will check the tests first, then add the missing one.", cx);
                let diff = |old: Option<&str>, new: &str| bc_engine::ToolContent::Diff {
                    path: "src/lib.rs".into(),
                    old: old.map(Into::into),
                    new: new.into(),
                };
                let tool = |id: &str, kind, status, title: &str, content| bc_engine::ToolCall {
                    id: id.into(),
                    kind,
                    status,
                    title: title.into(),
                    content,
                };
                turn.use_tool(tool("1", bc_engine::ToolKind::Execute, bc_engine::ToolStatus::Done, "cargo test --workspace --locked", vec![bc_engine::ToolContent::Text("running 2 tests\ntest adds ... ok\ntest result: ok. 2 passed".into())]));
                turn.use_tool(tool("2", bc_engine::ToolKind::Edit, bc_engine::ToolStatus::Done, "Edit src/lib.rs", vec![diff(Some("pub fn add(a: u32, b: u32) -> u32 {\n    a - b\n}\n"), "pub fn add(a: u32, b: u32) -> u32 {\n    a + b\n}\n")]));
                turn.tools[1].open = true;
                turn.push_text(&format!("\n\n{answer}"), cx);
                let options = || {
                    use bc_engine::{PermissionKind::*, PermissionOption};
                    [("allow", "Allow", AllowOnce), ("always", "Always allow", AllowAlways), ("reject", "Reject", RejectOnce)]
                        .map(|(id, label, kind)| PermissionOption { id: id.into(), label: label.into(), kind })
                        .to_vec()
                };
                turn.permissions.push(Asked { subagent: None, id: 1, title: "cargo fmt --check".into(), place: turn.here(), blocks: Vec::new(), options: Vec::new(), live: None, choice: Some(("Allow".into(), true)), done: true, question: false, form: None });
                let new_test = "#[test]\nfn adds() {\n    assert_eq!(add(2, 3), 5);\n}\n";
                let proposed = bc_engine::ToolContent::Diff { path: "tests/add.rs".into(), old: None, new: new_test.into() };
                turn.use_tool(tool("3", bc_engine::ToolKind::Edit, bc_engine::ToolStatus::Pending, "Write tests/add.rs", vec![proposed.clone()]));
                let (request, _) = PermissionRequest::new(2, "Write tests/add.rs".into(), options());
                let request = request.with_content(vec![proposed]);
                if std::env::var_os("BC_UI_ARGS").is_some() {
                    // As the adapter formats the input of an MCP tool.
                    let arguments = format!(
                        "{{\n  \"body\": \"{}… (shortened)\n  \"labels\": [\n    \"bug\"\n  ],\n  \"repository\": \"example/project\",\n  \"title\": \"Adding returns the difference\"\n}}",
                        "Calling add(2, 3) returns -1. ".repeat(8)
                    );
                    let (request, _) = PermissionRequest::new(2, "mcp__tracker__create_issue".into(), options());
                    turn.ask(request.with_arguments(Some(arguments)));
                } else {
                    turn.ask(request);
                }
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
                    ("default", "Default (recommended)", Some("Opus 5.5")),
                    ("opus", "Opus 5.5", Some("For complex work and everyday tasks")),
                    ("sonnet", "Sonnet 5.5", Some("Most efficient for simpler tasks")),
                    ("haiku", "Haiku 5.5", Some("Fastest for quick answers")),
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
        if std::env::var_os("BC_UI_SEED_CATALOG").is_some() {
            view.update(cx, seed_catalogs);
        }
        if let Ok(names) = std::env::var("BC_UI_DISABLED") {
            // Comma-separated profile names shown as switched off (not saved).
            view.update(cx, |workspace, _| {
                workspace.disabled.extend(names.split(',').map(str::to_owned));
                workspace.release_disabled();
            });
        }
        if let Ok(wide) = std::env::var("BC_UI_WINDOW") {
            let (w, h) = wide.split_once('x').unwrap_or_else(|| fail("BC_UI_WINDOW=WxH"));
            let side = |text: &str| px(text.parse().unwrap_or_else(|e| fail(e)));
            window.resize(gpui_kit::size(side(w), side(h)));
        }
        if std::env::var_os("BC_UI_WELCOME").is_some() {
            let light = std::env::var_os("BC_UI_LIGHT").is_some();
            theme::apply(!light, cx);
            view.update(cx, |ws,_| ws.color_mode = if light {ColorMode::Light} else {ColorMode::Dark});
        }
        if let Ok(mode) = std::env::var("BC_UI_SETTINGS") {
            let light = std::env::var_os("BC_UI_LIGHT").is_some();
            theme::apply(!light, cx);
            view.update(cx, |workspace, cx| {
                workspace.color_mode = if light { ColorMode::Light } else { ColorMode::Dark };
                if mode == "live" {
                    // Real passive checks; the capture waits for all of them.
                    workspace.open_settings(None, cx);
                } else {
                    fake_providers(workspace, cx);
                }
                if let Ok(name) = std::env::var("BC_UI_PROVIDER") {
                    let Some(index) = workspace.profiles.iter().position(|p| p.name == name) else {
                        fail(format_args!("unknown provider: {name}"));
                    };
                    workspace.settings.selected = index;
                }
                if std::env::var("BC_UI_PAGE").is_ok_and(|page| page == "setup") {
                    workspace.settings.setup = Some(workspace.settings.selected);
                }
                if std::env::var("BC_UI_PAGE").is_ok_and(|page| page == "general") {
                    workspace.settings.page = settings::Page::General;
                    if std::env::var_os("BC_UI_OPEN_LOGS").is_some() {
                        workspace.open_logs(cx);
                    }
                }
                // BC_UI_PAGE=appearance opens the theme picker with the example
                // theme and one broken theme file, to show the diagnostics.
                if std::env::var("BC_UI_PAGE").is_ok_and(|page| page == "appearance") {
                    workspace.settings.page = settings::Page::Appearance;
                    // BC_UI_IMPORT=<file> loads it as the button does.
                    if let Some(file) = std::env::var_os("BC_UI_IMPORT") {
                        workspace.import_theme(file.into(), window, cx);
                        return;
                    }
                    if std::env::var("BC_UI_STEP").as_deref() == Ok("plain") {
                        return;
                    }
                    let mut themes = theme::store(cx).clone();
                    let problems = themes.reload([
                        bc_theme::Source::new(
                            "sliwka.json",
                            include_str!("../../bc-theme/themes/sliwka.json"),
                        ),
                        bc_theme::Source::new("broken.json", "{\"id\": "),
                    ]);
                    let _ = themes.select(bc_theme::Appearance::Dark, "sliwka");
                    workspace.settings.theme_problems =
                        problems.iter().map(ToString::to_string).collect();
                    theme::replace(themes, cx);
                }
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
                if std::env::var_os("BC_UI_USAGE").is_some() {
                    let light = std::env::var_os("BC_UI_LIGHT").is_some();
                    workspace.color_mode = if light {ColorMode::Light} else {ColorMode::Dark};
                    theme::apply(!light, cx);
                }
                let Some(saved) = workspace.active.checked_sub(1) else {
                    fail("BC_UI_HISTORY requires a saved thread");
                };
                workspace.show(saved, window, cx);
            });
        }
        if let Some(folder) = std::env::var_os("BC_UI_FILES") {
            view.update(cx, |workspace, cx| {
                let folder = PathBuf::from(folder);
                if std::env::var_os("BC_UI_TRUST").is_none() {
                    drop(workspace.engine.trust(folder.clone()));
                }
                workspace.chats[workspace.active].project = Some(folder);
                workspace.files_open = true;
                if let Ok(width) = std::env::var("BC_UI_FILES_WIDTH") {
                    workspace.files_width = width.parse().unwrap_or_else(|e| fail(e));
                }
                cx.notify();
            });
            if std::env::var_os("BC_UI_CHAT").is_none() {
                let light = std::env::var_os("BC_UI_LIGHT").is_some();
                theme::apply(!light, cx);
                view.update(cx, |workspace, _| {
                    workspace.color_mode = if light { ColorMode::Light } else { ColorMode::Dark };
                });
            }
        }
        if let Ok(step) = std::env::var("BC_UI_QUEUE") {
            drive_queue(view, step, output, window, cx);
            return;
        }
        if let Ok(step) = std::env::var("BC_UI_ATTACH") {
            drive_attachments(view, step, output, window, cx);
            return;
        }
        if let Ok(step) = std::env::var("BC_UI_THOUGHTS") {
            drive_thoughts(view, step, output, window, cx);
            return;
        }
        if let Ok(step) = std::env::var("BC_UI_DRAFTS") {
            drafts::drive(view, step, output, window, cx);
            return;
        }
        if let Ok(step) = std::env::var("BC_UI_CUT") {
            cut::drive(view, step, output, window, cx);
            return;
        }
        if let Ok(step) = std::env::var("BC_UI_DEFAULTS") {
            project::drive(view, step, output, window, cx);
            return;
        }
        if let Ok(step) = std::env::var("BC_UI_SUBAGENTS") {
            subagents::drive(view, step, output, window, cx);
            return;
        }
        if let Ok(step) = std::env::var("BC_UI_CONVERSATION") {
            conversation::drive(view, step, output, window, cx);
            return;
        }
        if let Ok(step) = std::env::var("BC_UI_ASK") {
            ask::drive(view, step, output, window, cx);
            return;
        }
        if let Ok(step) = std::env::var("BC_UI_NOTIFY") {
            notify::drive(view, step, output, window, cx);
            return;
        }
        if let Ok(step) = std::env::var("BC_UI_TRUST") {
            trust::drive(view, step, output, window, cx);
            return;
        }
        if let Some(config) = std::env::var_os("BC_UI_LIVE") {
            live::drive(view, config.into(), output, window, cx);
            return;
        }
        if let Ok(step) = std::env::var("BC_UI_CLOSING") {
            closing::drive(view, step, output, window, cx);
            return;
        }
        if let Ok(step) = std::env::var("BC_UI_NAMES") {
            names::drive(view, step, output, window, cx);
            return;
        }
        if std::env::var_os("BC_UI_SEARCH").is_some() {
            search::drive(view, output, window, cx);
            return;
        }
        if std::env::var_os("BC_UI_PDF").is_some() {
            pdf::drive(view, output, window, cx);
            return;
        }
        if std::env::var_os("BC_UI_KEYS").is_some() {
            keys::drive(view, output, window, cx);
            return;
        }
        if std::env::var_os("BC_UI_DEVICE").is_some() {
            device::drive(view, output, window, cx);
            return;
        }
        if std::env::var_os("BC_UI_TERMINAL").is_some() {
            terminal::drive(view, output, window, cx);
            return;
        }
        if std::env::var_os("BC_UI_SUGGEST").is_some() {
            suggest::drive(view, output, window, cx);
            return;
        }
        if std::env::var_os("BC_UI_EDGE").is_some() {
            edge::drive(view, output, window, cx);
            return;
        }
        if std::env::var_os("BC_UI_EDIT").is_some() {
            edit::drive(view, output, window, cx);
            return;
        }
        if std::env::var_os("BC_UI_HINTS").is_some() {
            hints::drive(view, output, window, cx);
            return;
        }
        if std::env::var_os("BC_UI_CHANGES").is_some() {
            changes::drive(view, output, window, cx);
            return;
        }
        if std::env::var_os("BC_UI_CODE").is_some() {
            code::drive(view, output, window, cx);
            return;
        }
        if std::env::var_os("BC_UI_LONG").is_some() {
            long::drive(view, output, window, cx);
            return;
        }
        save_when_loaded(view, output, window, cx);
        window.refresh();
        cx.refresh_windows();
    });
}

fn drive_queue(
    view: Entity<Workspace>,
    step: String,
    output: std::ffi::OsString,
    window: &mut Window,
    cx: &mut App,
) {
    const WAITING: [&str; 3] = [
        "Add a test for an empty list.",
        "Run cargo fmt and clippy, then fix every warning that comes up anywhere in the whole project, one after another.",
        "Prepare a description of the changes.",
    ];
    let light = std::env::var_os("BC_UI_LIGHT").is_some();
    window
        .spawn(cx, async move |cx| {
            macro_rules! act {
                ($f:expr) => {
                    if let Err(error) = view.update_in(cx, $f) {
                        fail(error);
                    }
                };
            }
            macro_rules! wait {
                ($f:expr) => {
                    while !view.read_with(cx, $f) {
                        cx.background_executor()
                            .timer(Duration::from_millis(20))
                            .await;
                    }
                };
            }
            fn active(workspace: &Workspace) -> &Chat {
                &workspace.chats[workspace.active]
            }
            act!(|ws, _, cx| {
                ws.color_mode = if light {
                    ColorMode::Light
                } else {
                    ColorMode::Dark
                };
                theme::apply(!light, cx);
            });
            if matches!(step.as_str(),"setup" | "review") {
                let index = view.read_with(cx, |ws, _| {
                    ws.profiles.iter().position(|p| p.id == "kilo").unwrap()
                });
                act!(|ws, _, cx| {
                    assert!(ws.offer_setup());
                    ws.begin_setup(index, cx);
                });
                wait!(|ws, _| ws.settings.providers[index].checking.is_none());
                if step == "review" {
                    act!(|ws,_,_| {
                        assert!(matches!(&ws.settings.providers[index].step,settings::Step::ConfirmInstall(plan) if matches!(plan.program, bc_engine::Installable::Provider(p) if p.id=="kilo") && !plan.files.is_empty()));
                    });
                    if let Err(error) = cx.update(|window,cx|save_frame(output,window,cx)) {fail(error);}
                    return;
                }
                act!(|ws, window, cx| {
                    let status = ws.settings.providers[index].status.as_ref().unwrap();
                    assert_eq!(status.state, bc_engine::ProviderState::Ready);
                    ws.finish_setup(index, window, cx);
                    assert!(!ws.settings_open && !ws.offer_setup());
                    assert_eq!(active(ws).profile.id, "kilo");
                    ws.input.update(cx, |s, cx| {
                        s.set_value("Remember the code word AMBER", window, cx)
                    });
                    ws.send(window, cx);
                });
                wait!(|ws, _| !active(ws).busy() && !active(ws).turns.is_empty());
                act!(|ws, _, _| {
                    assert!(active(ws).error.is_none());
                    assert!(active(ws).turns.iter().next().unwrap().notice.is_none());
                });
            } else if matches!(step.as_str(), "restored" | "resumed") {
                wait!(|ws, _| matches!(active(ws).history, History::Ready));
                act!(|ws, _, _| {
                    let queue = &active(ws).queue.known;
                    assert_eq!(queue.paused, Some(bc_engine::PauseReason::Restarted));
                    assert!(queue.messages.iter().map(|m| &*m.text).eq(WAITING));
                    assert!(active(ws).session.is_none());
                });
            } else {
                act!(|ws, window, cx| {
                    let Some(&kilo) = ws.profiles.iter().find(|p| p.name == "Kilo Code") else {
                        fail("BC_UI_QUEUE needs the Kilo Code profile");
                    };
                    let chat = ws.active;
                    ws.chats[chat].profile = kilo;
                    ws.chats[chat].picks = Picks::default();
                    ws.input.update(cx, |s, cx| {
                        s.set_value("Remember the code word AMBER", window, cx)
                    });
                    ws.send(window, cx);
                });
                wait!(|ws, _| !active(ws).busy());
                // The test adapter answers this one only after Stop.
                let open = if step == "hidden" {
                    "Fail after a moment"
                } else {
                    "Count from 1 to 100"
                };
                for text in [open].into_iter().chain(WAITING) {
                    act!(|ws, window, cx| {
                        ws.input.update(cx, |s, cx| s.set_value(text, window, cx));
                        ws.send(window, cx);
                        assert!(ws.input.read(cx).value().is_empty());
                    });
                    cx.background_executor()
                        .timer(Duration::from_millis(60))
                        .await;
                }
                wait!(|ws, _| active(ws).queue.known.messages.len() == WAITING.len());
                act!(|ws, window, cx| {
                    assert!(active(ws).busy());
                    assert_eq!(active(ws).turns.len(), 2);
                    ws.input
                        .update(cx, |s, cx| s.set_value("Draft", window, cx));
                });
            }
            match step.as_str() {
                "busy" | "restored" | "setup" => {}
                "hidden" => {
                    act!(|ws, window, cx| ws.new_chat(window, cx));
                    wait!(|ws, _| ws.chats[ws.active - 1].held().is_some());
                    act!(|ws, _, _| {
                        assert!(!active(ws).started() && active(ws).held().is_none());
                        assert_eq!(
                            ws.chats[ws.active - 1].held(),
                            Some((WAITING.len(), bc_engine::PauseReason::Disconnected))
                        );
                    });
                }
                "edit" => act!(|ws, window, cx| {
                    let message = active(ws).queue.known.messages[1].clone();
                    ws.edit_queued(&message, window, cx);
                }),
                "paused" | "done" | "resumed" => {
                    if step != "resumed" {
                        act!(|ws, _, cx| {
                            let chat = ws.active;
                            ws.chats[chat].stop(cx);
                        });
                        wait!(|ws, _| !active(ws).busy());
                        wait!(|ws, _| active(ws).queue.known.paused.is_some());
                    }
                    if step != "paused" {
                        act!(|ws, _, cx| ws.resume_queue(cx));
                        wait!(|ws, _| {
                            !active(ws).busy() && active(ws).queue.known.messages.is_empty()
                        });
                        act!(|ws, _, _| {
                            let turns = &active(ws).turns;
                            let sent = turns.iter().skip(2).map(|t| &*t.question);
                            assert!(sent.eq(WAITING));
                            assert!(turns.iter().skip(2).all(|t| t.notice.is_none()));
                        });
                    }
                }
                _ => fail(format_args!("unknown BC_UI_QUEUE: {step}")),
            }
            cx.background_executor()
                .timer(Duration::from_millis(300))
                .await;
            if let Err(error) = cx.update(|window, cx| save_frame(output, window, cx)) {
                fail(error);
            }
        })
        .detach();
}

fn drive_attachments(
    view: Entity<Workspace>,
    step: String,
    output: std::ffi::OsString,
    window: &mut Window,
    cx: &mut App,
) {
    let files: Vec<PathBuf> = std::env::var_os("BC_UI_PASTE")
        .map(|list| std::env::split_paths(&list).collect())
        .unwrap_or_default();
    let light = std::env::var_os("BC_UI_LIGHT").is_some();
    window
        .spawn(cx, async move |cx| {
            macro_rules! act {
                ($f:expr) => {
                    if let Err(error) = view.update_in(cx, $f) {
                        fail(error);
                    }
                };
            }
            macro_rules! wait {
                ($f:expr) => {
                    while !view.read_with(cx, $f) {
                        cx.background_executor()
                            .timer(Duration::from_millis(20))
                            .await;
                    }
                };
            }
            fn active(workspace: &Workspace) -> &Chat {
                &workspace.chats[workspace.active]
            }
            act!(|ws, _, cx| {
                ws.color_mode = if light {
                    ColorMode::Light
                } else {
                    ColorMode::Dark
                };
                theme::apply(!light, cx);
            });
            let count = files.len();
            if step.starts_with("long") {
                let text = "Größe 漢字 ✓.\n".repeat(11_000);
                let long = text.clone();
                act!(|ws, window, cx| {
                    let kilo = ws.profiles.iter().find(|p| p.name == "Kilo Code");
                    let chat = ws.active;
                    ws.chats[chat].profile = *kilo.expect("the Kilo Code profile");
                    ws.chats[chat].picks = Picks::default();
                    ws.input.update(cx, |s, cx| s.set_value(long, window, cx));
                    ws.send(window, cx);
                    assert!(!active(ws).started() && active(ws).session.is_none());
                    assert!(ws.input.read(cx).value().len() > 120_000);
                });
                if step != "long" {
                    act!(|ws, window, cx| ws.attach_draft(window, cx));
                    wait!(|ws, _| active(ws).tray.adding == 0);
                    act!(|ws, window, cx| {
                        assert!(ws.input.read(cx).value().is_empty());
                        let bc_engine::Source::File(path) = &active(ws).tray.list[0].source else {
                            fail("expected a file");
                        };
                        assert_eq!(std::fs::read_to_string(path).ok(), Some(text));
                        ws.input
                            .update(cx, |s, cx| s.set_value("Translate it.", window, cx));
                        ws.send(window, cx);
                    });
                    wait!(|ws, _| active(ws).started() && !active(ws).busy());
                }
            } else if matches!(step.as_str(), "restored" | "resumed") {
                wait!(|ws, _| matches!(active(ws).history, History::Ready));
                act!(|ws, _, _| {
                    let waiting = &active(ws).queue.known.messages;
                    assert_eq!(waiting.len(), 1);
                    assert_eq!(waiting[0].attachments.len(), count);
                });
                if step == "resumed" {
                    act!(|ws, _, cx| ws.resume_queue(cx));
                    wait!(|ws, _| !active(ws).busy() && active(ws).queue.known.messages.is_empty());
                    act!(|ws, _, _| {
                        let turn = active(ws).turns.last().expect("the queued turn");
                        assert_eq!(turn.attachments.len(), count);
                        assert!(turn.notice.is_none());
                    });
                }
            } else {
                let queue = matches!(step.as_str(), "queue" | "edit");
                act!(|ws, window, cx| {
                    let Some(&kilo) = ws.profiles.iter().find(|p| p.name == "Kilo Code") else {
                        fail("BC_UI_ATTACH needs the Kilo Code profile");
                    };
                    let chat = ws.active;
                    ws.chats[chat].profile = kilo;
                    ws.chats[chat].picks = Picks::default();
                    if queue {
                        ws.input
                            .update(cx, |s, cx| s.set_value("Count from 1 to 100", window, cx));
                        ws.send(window, cx);
                    }
                });
                let paths = files.clone();
                act!(|ws, window, cx| {
                    ws.input.update(cx, |s, cx| {
                        s.set_value("What is wrong in these files?", window, cx);
                        s.focus(window, cx);
                    });
                    // Never touch the user's own clipboard.
                    let text = ClipboardItem::new_string("pasted text".into());
                    assert!(!ws.paste(&text, cx), "text is left to the field");
                    let item = ClipboardItem {
                        entries: vec![
                            ClipboardEntry::ExternalPaths(ExternalPaths(
                                paths.into_iter().collect(),
                            )),
                            ClipboardEntry::String(ClipboardString::new("names".into())),
                        ],
                    };
                    assert!(ws.paste(&item, cx));
                });
                wait!(|ws, _| active(ws).tray.adding == 0);
                act!(|ws, _, _| assert_eq!(active(ws).tray.list.len(), count));
                if step == "missing"
                    && let Err(error) = std::fs::remove_file(&files[0])
                {
                    fail(error);
                }
                if step != "draft" {
                    act!(|ws, window, cx| ws.send(window, cx));
                }
                match step.as_str() {
                    "draft" => {}
                    "sent" => {
                        wait!(|ws, _| !active(ws).busy());
                        act!(|ws, _, _| {
                            assert!(active(ws).tray.empty());
                            assert_eq!(
                                active(ws).turns.get(0).expect("a turn").attachments.len(),
                                count
                            );
                        });
                    }
                    "queue" | "edit" => {
                        wait!(|ws, _| !active(ws).queue.known.messages.is_empty());
                        if step == "edit" {
                            act!(|ws, window, cx| {
                                let message = active(ws).queue.known.messages[0].clone();
                                ws.edit_queued(&message, window, cx);
                            });
                        }
                    }
                    "refused" | "missing" => {
                        wait!(|ws, cx| active(ws).tray.note.is_some()
                            && !ws.input.read(cx).value().is_empty());
                        act!(|ws, _, _| {
                            assert_eq!(active(ws).tray.list.len(), count);
                            assert!(!active(ws).started() && !active(ws).busy());
                        });
                    }
                    _ => fail(format_args!("unknown BC_UI_ATTACH: {step}")),
                }
            }
            // Thumbnails load in the background.
            cx.background_executor()
                .timer(Duration::from_millis(600))
                .await;
            if let Err(error) = cx.update(|window, cx| save_frame(output, window, cx)) {
                fail(error);
            }
        })
        .detach();
}

fn drive_thoughts(
    view: Entity<Workspace>,
    step: String,
    output: std::ffi::OsString,
    window: &mut Window,
    cx: &mut App,
) {
    let light = std::env::var_os("BC_UI_LIGHT").is_some();
    view.update(cx, |ws, cx| {
        ws.color_mode = if light {
            ColorMode::Light
        } else {
            ColorMode::Dark
        };
        theme::apply(!light, cx);
    });
    window
        .spawn(cx, async move |cx| {
            if step != "restored" {
                let sent = view.update_in(cx, |ws, window, cx| {
                    let Some(&kilo) = ws.profiles.iter().find(|p| p.name == "Kilo Code") else {
                        fail("BC_UI_THOUGHTS needs the Kilo Code profile");
                    };
                    let chat = ws.active;
                    ws.chats[chat].profile = kilo;
                    ws.chats[chat].picks = Picks::default();
                    let text = if step == "thinking" {
                        "Think on"
                    } else {
                        "Think about the failing test"
                    };
                    ws.input.update(cx, |s, cx| s.set_value(text, window, cx));
                    ws.send(window, cx);
                });
                if let Err(error) = sent {
                    fail(error);
                }
            }
            let expected = if step == "thinking" { 1 } else { 2 };
            while !view.read_with(cx, |ws, _| {
                let chat = &ws.chats[ws.active];
                matches!(chat.history, History::Ready)
                    && chat.busy() == (step == "thinking")
                    && chat
                        .turns
                        .last()
                        .is_some_and(|turn| turn.thoughts.len() == expected)
            }) {
                cx.background_executor()
                    .timer(Duration::from_millis(20))
                    .await;
            }
            view.update(cx, |ws, cx| {
                let chat = ws.active;
                let turn = ws.chats[chat].turns.get_mut(0).expect("a turn");
                if step != "thinking" {
                    let order = [
                        Piece::Thought(0),
                        Piece::Text(0),
                        Piece::Tool(0),
                        Piece::Thought(1),
                        Piece::Text(1),
                    ];
                    assert_eq!(turn.pieces(), order);
                    assert!(!turn.plain.contains("expects"), "not part of the answer");
                }
                if step != "folded" {
                    turn.thoughts[0].toggle(cx);
                }
                ws.chats[chat]
                    .scroll
                    .update(cx, |s, cx| s.remeasure_items(0..1, cx));
                cx.notify();
            });
            cx.background_executor()
                .timer(Duration::from_millis(600))
                .await;
            if let Err(error) = cx.update(|window, cx| save_frame(output, window, cx)) {
                fail(error);
            }
        })
        .detach();
}

/// A background or occluded macOS window can receive no display callbacks.
/// Drive the probe with a timer and explicitly draw the scene we capture.
fn tick(window: &Window, cx: &App, run: impl FnOnce(&mut Window, &mut App) + 'static) {
    window
        .spawn(cx, async move |cx| {
            cx.background_executor()
                .timer(Duration::from_millis(40))
                .await;
            if let Err(error) = cx.update(run) {
                fail(error);
            }
        })
        .detach();
}

fn save_when_loaded(
    view: Entity<Workspace>,
    output: std::ffi::OsString,
    window: &mut Window,
    cx: &mut App,
) {
    tick(window, cx, move |window, cx| {
        let workspace = view.read(cx);
        let chat = workspace.model_chat();
        if let History::Failed(error) = &chat.history {
            fail(error);
        }
        // The saved catalog is shown without waiting for any session.
        let cached = std::env::var("BC_UI_CACHED").ok();
        if cached.is_some() && workspace.catalogs.is_empty() {
            save_when_loaded(view, output, window, cx);
            return;
        }
        let ready = matches!(chat.history, History::Ready)
            && (cached.is_some() || chat.settings_editable())
            && workspace
                .settings
                .providers
                .iter()
                .all(|p| p.checking.is_none());
        let files = workspace.files.clone().filter(|_| workspace.files_open);
        let files_ready = match &files {
            Some(panel) => panel.read(cx).settled(cx),
            None => !workspace.files_open,
        };
        if !ready || !files_ready {
            save_when_loaded(view, output, window, cx);
            return;
        }
        if std::env::var_os("BC_UI_USAGE").is_some() {
            if chat.context.is_none()
                || !chat
                    .turns
                    .iter()
                    .any(|turn| turn.usage.tokens.is_some() && turn.usage.cost.is_some())
            {
                fail("expected saved context, tokens and cost");
            }
            if !workspace
                .quotas
                .get(chat.profile.name)
                .is_some_and(|windows| !windows.is_empty())
            {
                save_when_loaded(view, output, window, cx);
                return;
            }
        }
        if let (Some(panel), Ok(file)) = (&files, std::env::var("BC_UI_FILE")) {
            // Once: the next round waits for the preview and saves.
            static REVEALED: std::sync::atomic::AtomicBool =
                std::sync::atomic::AtomicBool::new(false);
            if !REVEALED.swap(true, std::sync::atomic::Ordering::Relaxed) {
                panel.update(cx, |panel, cx| {
                    if std::env::var("BC_UI_PREVIEW").as_deref() == Ok("image") {
                        panel.reveal("capture", cx);
                    }
                    panel.reveal(&file, cx);
                });
                save_when_loaded(view, output, window, cx);
                return;
            }
        }
        if let (Some(panel), Ok(mode)) = (&files, std::env::var("BC_UI_PREVIEW")) {
            use std::sync::atomic::{AtomicUsize, Ordering};
            static STAGE: AtomicUsize = AtomicUsize::new(0);
            let stage = STAGE.fetch_add(1, Ordering::Relaxed);
            if stage == 0 {
                long::draw(window, cx);
                let doc = panel.read(cx).document.as_ref().unwrap();
                let Some(crate::editor::Preview::Image(picture)) = doc.preview.clone() else {
                    fail("expected an image");
                };
                match mode.as_str() {
                    "source" => {
                        assert!(doc.open().is_some());
                        panel.update(cx, |p, cx| {
                            p.document.as_mut().unwrap().source = true;
                            cx.notify();
                        });
                    }
                    "zoom" => files::preview::probe_zoom(&picture, window, cx),
                    "memory" => {
                        #[cfg(target_os = "macos")]
                        eprintln!("preview open: {:.1} MiB", long::memory());
                        let weak = picture.downgrade();
                        panel.update(cx, |p, cx| p.close(cx));
                        tick(window, cx, move |window, cx| {
                            long::draw(window, cx);
                            assert!(weak.upgrade().is_none());
                            #[cfg(target_os = "macos")]
                            eprintln!("preview closed: {:.1} MiB", long::memory());
                            save_frame(output, window, cx);
                        });
                        return;
                    }
                    "refresh" => {
                        eprintln!("preview loaded");
                    }
                    "image" => assert!(
                        doc.open().is_some(),
                        "the SVG must win over the earlier PNG"
                    ),
                    "animation" => {}
                    _ => fail("unknown BC_UI_PREVIEW"),
                }
                save_when_loaded(view, output, window, cx);
                return;
            }
            if mode == "animation"
                && let Some(crate::editor::Preview::Image(picture)) =
                    &panel.read(cx).document.as_ref().unwrap().preview
                && !picture.read(cx).advanced
            {
                save_when_loaded(view, output, window, cx);
                return;
            }
            if mode == "refresh" && panel.read(cx).reads < 2 {
                save_when_loaded(view, output, window, cx);
                return;
            }
            assert!(panel.read(cx).document.as_ref().unwrap().preview.is_some());
        }
        if let (Some(panel), Ok(mode)) = (&files, std::env::var("BC_UI_TREE")) {
            static OPENED: std::sync::atomic::AtomicBool =
                std::sync::atomic::AtomicBool::new(false);
            if !OPENED.swap(true, std::sync::atomic::Ordering::Relaxed) {
                files::FilePanel::tree_probe(panel, &mode, window, cx);
                save_when_loaded(view, output, window, cx);
                return;
            }

            if mode == "commit" {
                let doc = panel.read(cx).document.as_ref().unwrap();
                assert_eq!(doc.path, "changed.rs");
                assert!(doc.unsaved());
                assert_eq!(
                    doc.open().unwrap().editor.read(cx).value().as_ref(),
                    "unsaved"
                );
            }
        }
        if let Some(providers) = cached {
            // Once: with BC_UI_SETTLE later rounds wait for the session.
            static CLICKED: std::sync::atomic::AtomicBool =
                std::sync::atomic::AtomicBool::new(false);
            let settle = std::env::var_os("BC_UI_SETTLE").is_some();
            if !CLICKED.swap(true, std::sync::atomic::Ordering::Relaxed) {
                view.update(cx, |workspace, cx| {
                    show_cached(workspace, &providers, window, cx)
                });
                if settle {
                    save_when_loaded(view, output, window, cx);
                    return;
                }
                // Drawn and saved in the same turn of the event loop, so
                // nothing an agent reports can be in the picture.
                window.refresh();
                window.draw(cx).clear(cx);
                save_frame(output, window, cx);
                return;
            }
            if chat.connecting() || chat.pending_model.is_some() {
                save_when_loaded(view, output, window, cx);
                return;
            }
            if let Some(error) = chat.error.as_ref().or(chat.setting_error.as_ref()) {
                fail(error);
            }
            let target = std::env::var("BC_UI_PICK").ok();
            assert_eq!(chat.model(), target.as_deref());
            let offered = chat.options.model.as_ref().map(|m| &m.choices);
            let saved = workspace.catalogs.get(chat.profile.name);
            assert_eq!(saved.map(|m| &m.choices), offered);
            println!(
                "{}: the session runs {:?} and offers {} models",
                chat.profile.name,
                chat.model(),
                offered.map_or(0, Vec::len)
            );
            view.update(cx, |workspace, cx| {
                workspace.open_menu = Some(Setting::Model);
                cx.notify();
            });
            tick(window, cx, move |window, cx| save_frame(output, window, cx));
            return;
        }
        let workspace = view.read(cx);
        let chat = workspace.model_chat();
        if let Ok(agent) = std::env::var("BC_UI_AGENT") {
            assert_eq!(chat.profile.name, agent);
            assert!(!chat.started());
            assert_eq!(workspace.input.read(cx).value().as_ref(), "Draft");
            if let Some(error) = &chat.error {
                fail(format_args!("{agent}: {error}"));
            }
            let Some(models) = chat
                .options
                .model
                .as_ref()
                .filter(|m| !m.choices.is_empty())
            else {
                fail(format_args!("{agent}: empty ACP model catalog"));
            };
            if let Ok(model) = std::env::var("BC_UI_LIVE_MODEL")
                && workspace
                    .model_list()
                    .and_then(|list| list.get(&model))
                    .is_none()
            {
                save_when_loaded(view, output, window, cx);
                return;
            }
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
                    if models.get(&target).is_none() {
                        fail(format_args!("{agent}: model {target} unavailable"));
                    }
                    eprintln!("visual-test: selecting {target} in {agent}");
                    view.update(cx, |workspace, cx| {
                        workspace.choose(Setting::Model, target, cx)
                    });
                    save_when_loaded(view, output, window, cx);
                    return;
                }
                if let Some(error) = &chat.setting_error {
                    fail(format_args!("{agent}: {error}"));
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
                    assert_eq!(ws.input.read(cx).value().as_ref(), "Draft");
                });
            }
        }
        let workspace = view.read(cx);
        if workspace.settings_open {
            for (profile, provider) in workspace.profiles.iter().zip(&workspace.settings.providers)
            {
                let state = provider.status.as_ref().map(|s| &s.state);
                println!("{}: {state:?}", profile.name);
            }
        }
        // Let asynchronous assets and layout settle before reading the scene.
        eprintln!("visual-test: drawing");
        window.refresh();
        window.draw(cx).clear(cx);
        tick(window, cx, move |window, cx| save_frame(output, window, cx));
    });
}

/// Draws the window as it is now, writes the picture and quits.
fn save_frame(output: std::ffi::OsString, window: &mut Window, cx: &mut App) {
    window.refresh();
    window.draw(cx).clear(cx);
    // GPUI's Linux backends can present a window but lack render_to_image.
    // In CI verify the actual compositor and a laid-out window instead.
    #[cfg(target_os = "linux")]
    if let Ok(expected) = std::env::var("BC_UI_COMPOSITOR") {
        assert_eq!(cx.compositor_name(), expected);
        let size = window.viewport_size();
        assert!(size.width > px(0.) && size.height > px(0.));
        std::fs::write(output, &expected).unwrap_or_else(|e| fail(e));
        eprintln!("visual-test: {expected} {size:?}");
        cx.quit();
        return;
    }
    let frame = window.render_to_image().unwrap_or_else(|e| fail(e));
    if frame.width() == 0 || frame.height() == 0 {
        fail("empty GPUI frame");
    }
    frame.save(output).unwrap_or_else(|e| fail(e));
    eprintln!("visual-test: saved");
    cx.quit();
}

/// Clicks the providers in the model menu one after another. Each must list
/// its saved models before its session is ready.
fn show_cached(
    workspace: &mut Workspace,
    providers: &str,
    window: &mut Window,
    cx: &mut Context<Workspace>,
) {
    for name in providers.split(',') {
        let Some(&profile) = workspace.profiles.iter().find(|p| p.name == name) else {
            fail(format_args!("unknown provider: {name}"));
        };
        workspace.open_models(profile, window, cx);
        assert_eq!(workspace.model_chat().profile.name, name);
        match workspace.model_list() {
            Some(list) if !list.choices.is_empty() => {
                println!("{name}: {} saved models at once", list.choices.len())
            }
            _ => fail(format_args!("{name}: no saved models in the menu")),
        }
    }
    if let Ok(target) = std::env::var("BC_UI_PICK") {
        workspace.choose(Setting::Model, target.clone(), cx);
        let chat = &workspace.chats[workspace.active];
        assert_eq!(chat.model(), Some(target.as_str()));
        assert_eq!(chat.queued_model.as_ref().map(|m| &m.id), Some(&target));
        assert_eq!(workspace.default_model.as_ref().unwrap().id, target);
        println!("{}: {target} chosen before connecting", chat.profile.name);
    }
}

/// Sample catalogs saved the way a session's lists are, for the next run.
fn seed_catalogs(workspace: &mut Workspace, cx: &mut Context<Workspace>) {
    for &profile in workspace.profiles {
        let names: &[&str] = match profile.name {
            "Claude Code" => &["Default (recommended)", "Opus", "Sonnet", "Haiku"],
            "Codex" => &["GPT-6 Astra", "GPT-6 Sol", "GPT-6 Terra"],
            _ => &[
                "Auto Free",
                "Claude Sonnet",
                "DeepSeek V3",
                "Gemini Pro",
                "Devstral",
                "Kimi K2",
                "GPT Sol",
                "Qwen Coder",
                "Grok Code",
                "GLM",
            ],
        };
        let models = names
            .iter()
            .map(|name| bc_engine::Choice {
                id: name.to_lowercase().replace(' ', "-"),
                name: (*name).to_owned(),
                description: None,
                group: None,
            })
            .collect::<Vec<_>>();
        let options = bc_engine::SessionOptions {
            model: Some(Choices {
                current: models[0].id.clone(),
                choices: models,
            }),
            ..Default::default()
        };
        workspace.remember_offered(profile, &options, cx);
    }
}

/// Deterministic statuses for the providers page, independent of this machine:
/// Claude ready on the old shared install, Codex signed out, Kilo not
/// installed with the install confirmation open. `BC_UI_STEP` shows another
/// step on the selected provider: `download`, `log`, `login` or `logout`, or
/// with `BC_UI_PROVIDER=Codex` the npm packages (`plan`) and `node` missing.
fn fake_providers(workspace: &mut Workspace, cx: &mut Context<Workspace>) {
    use bc_engine::{
        AuthKind, AuthMethod, CommandLine, InstallFile, InstallPlan, InstallStage, Logout,
        ProviderState, ProviderStatus,
    };
    use settings::{Note, Step};
    let root = PathBuf::from(r"C:\Users\Ty\AppData\Local\BetterCode\agents");
    let node = PathBuf::from(r"C:\Program Files\nodejs\node.exe");
    let five_minutes_ago = bc_engine::store::now() - 5 * 60_000;
    let status = |profile: &'static str, state, version: Option<&str>, dir: Option<PathBuf>| {
        let mut status = ProviderStatus::new(profile, state);
        status.adapter_version = version.map(Into::into);
        status.node_version = Some("v22.12.0".into());
        status.legacy_install = dir.as_ref().is_some_and(|d| d.ends_with("v1"));
        status.install_dir = dir;
        status.checked_at = five_minutes_ago;
        status
    };
    let terminal = |id: &str, name: &str, args: &[&str]| AuthMethod {
        id: id.into(),
        name: name.into(),
        description: None,
        kind: AuthKind::Terminal(CommandLine {
            program: node.clone(),
            args: args.iter().map(|a| a.to_string()).collect(),
            env: Vec::new(),
            cwd: None,
        }),
    };
    let claude_entry = root
        .join(r"v1\node_modules\@agentclientprotocol\claude-agent-acp\dist\index.js")
        .display()
        .to_string();
    let mut claude = status(
        "Claude Code",
        ProviderState::Ready,
        Some("0.117.1"),
        Some(root.join("v1")),
    );
    claude.auth_methods = vec![
        terminal(
            "claude-ai-login",
            "Claude Subscription",
            &[&claude_entry, "--cli", "auth", "login", "--claudeai"],
        ),
        terminal(
            "console-login",
            "Anthropic Console",
            &[&claude_entry, "--cli", "auth", "login", "--console"],
        ),
    ];
    claude.logout = Logout::Acp;
    let mut codex = status(
        "Codex",
        ProviderState::NotSignedIn,
        Some("2.14.1"),
        Some(root.join(r"v2\codex")),
    );
    codex.auth_methods = vec![
        AuthMethod {
            id: "chat-gpt".into(),
            name: "ChatGPT".into(),
            description: Some("Sign in with a ChatGPT account in the browser".into()),
            kind: AuthKind::Agent,
        },
        AuthMethod {
            id: "api-key".into(),
            name: "API Key".into(),
            description: None,
            kind: AuthKind::ApiKey,
        },
    ];
    codex.logout = Logout::Acp;
    let mut kilo = status("Kilo Code", ProviderState::NotInstalled, None, None);
    kilo.node_version = None;
    let target = root.join(r"v2\kilo");
    let profiles = workspace.profiles;
    let kilo_profile = *profiles
        .iter()
        .find(|p| p.name == "Kilo Code")
        .expect("Kilo profile");
    // What bc-platform makes for Windows; the sums are shortened on purpose.
    let plan = InstallPlan {
        program: bc_engine::Installable::Provider(kilo_profile),
        version: "7.8.32".into(),
        publisher: "Kilo Code",
        page: "https://github.com/Kilo-Org/kilocode/releases/tag/v7.8.32".into(),
        files: vec![InstallFile {
            url: "https://github.com/Kilo-Org/kilocode/releases/download/v7.8.32/kilo-windows-x64.zip".into(),
            checksum: format!("sha256-{}", "5efa1066".repeat(8)),
        }],
        size: 89_462_922,
        command: None,
        target,
    };
    let npm_plan = InstallPlan {
        program: bc_engine::Installable::Provider(
            *profiles
                .iter()
                .find(|p| p.name == "Codex")
                .expect("Codex profile"),
        ),
        version: "2.14.1".into(),
        publisher: "Agent Client Protocol, OpenAI",
        page: "https://www.npmjs.com/package/@agentclientprotocol/codex-acp/v/2.14.1".into(),
        files: [
            "@agentclientprotocol/codex-acp/-/codex-acp-2.14.1",
            "@openai/codex/-/codex-0.177.3",
            "@openai/codex/-/codex-0.177.3-win32-x64",
            "zod/-/zod-4.6.7",
        ]
        .map(|name| InstallFile {
            url: format!("https://registry.npmjs.org/{name}.tgz"),
            checksum: format!("sha512-{}==", "EMERhUTj".repeat(10)),
        })
        .to_vec(),
        size: 168_483_564,
        command: Some(CommandLine {
            program: PathBuf::from(r"C:\Program Files\nodejs\npm.cmd"),
            args: ["ci", "--ignore-scripts", "--no-audit", "--no-fund"]
                .map(String::from)
                .to_vec(),
            env: Vec::new(),
            cwd: None,
        }),
        target: root.join(r"v2\codex"),
    };
    workspace.settings_open = true;
    for (index, profile) in profiles.iter().enumerate() {
        let provider = &mut workspace.settings.providers[index];
        provider.checking = None;
        provider.status = Some(if workspace.disabled.contains(profile.name) {
            ProviderStatus::new(profile.name, ProviderState::Disabled)
        } else {
            match profile.name {
                "Claude Code" => claude.clone(),
                "Codex" => codex.clone(),
                _ => kilo.clone(),
            }
        });
        if profile.name == "Kilo Code" {
            provider.step = Step::ConfirmInstall(plan.clone().into());
            workspace.settings.selected = index;
        }
    }
    let index = std::env::var("BC_UI_PROVIDER")
        .ok()
        .and_then(|name| profiles.iter().position(|p| p.name == name))
        .unwrap_or(workspace.settings.selected);
    let provider = &mut workspace.settings.providers[index];
    match std::env::var("BC_UI_STEP").ok().as_deref() {
        Some("plan") => provider.step = Step::ConfirmInstall(npm_plan.into()),
        Some("node") => {
            provider.step = Step::Idle;
            provider.status = Some(ProviderStatus::new(
                profiles[index].name,
                ProviderState::NodeMissing { found: None },
            ));
        }
        Some("download") => {
            provider.step = Step::Installing(Task::ready(()));
            provider.stage = Some(InstallStage::Downloading {
                received: 41_000_000,
                total: 89_462_922,
            });
        }
        Some("log") => {
            provider.step = Step::Installing(Task::ready(()));
            provider.stage = Some(InstallStage::Packages);
            provider.log = [
                "npm warn deprecated inflight@1.0.6: This module is not supported",
                "added 214 packages in 9s",
                "Moving to the target folder…",
            ]
            .map(String::from)
            .to_vec();
        }
        Some("login") => {
            let method = provider
                .status
                .as_ref()
                .and_then(|s| s.auth_methods.first().cloned());
            if let Some(method) = method {
                provider.step = Step::ConfirmLogin(method);
            }
        }
        Some("logout") => provider.step = Step::ConfirmLogout,
        Some("note") => {
            provider.step = Step::Idle;
            provider.note = Some(Note {
                text: bc_i18n::ui::no_terminal_sign_in().into(),
                command: Some(format!("\"{}\" kilo auth login", node.display())),
                error: false,
            });
        }
        Some(_) => provider.step = Step::Idle,
        None => {}
    }
    cx.notify();
}
