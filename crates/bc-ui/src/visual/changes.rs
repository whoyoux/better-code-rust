//! `BC_UI_CHANGES` checks the changes of a project (GIT-07) in a repository it
//! makes in `BC_UI_FILES`, which must be an empty disposable folder.
//!
//! `steps` goes through every kind of change, the branch, news from the disk,
//! the keyboard and unsaved text. `list`, `conflict`, `unsaved` and `branch`
//! stop at that picture. `large` measures frames while a repository of 20 000
//! files is read, with 3 000 of them changed.
//!
//! `publish` commits chosen files and pushes them to a repository inside
//! `.git` (GIT-12). `picked`, `refused`, `ask` and `pushed` stop at that
//! picture.
//!
//! `branches` goes through the list of branches (GIT-14) with an agent at work
//! (`scripts/tests/mock-acp.cjs` as the Claude adapter). `found`, `stopped`,
//! `kept` and `working` stop at that picture.
//!
//! `turns` takes the changes of a turn back and brings them back again
//! (GIT-05), with the same adapter. `chat`, `turn`, `undone`, `later` and
//! `cut` stop at that picture.
use super::edit::{key, panel, path, text, with, write};
use super::long::{draw, millis};
use super::*;
use std::{path::Path, time::Instant};

const BEFORE: &str = "//! Orders of the shop.\nuse std::collections::HashMap;\n\npub struct Order {\n\tpub id: u64,\n\tpub items: Vec<Item>,\n}\n\nimpl Order {\n\t/// The sum of all items, in grosze.\n\tpub fn total(&self) -> u64 {\n\t\tself.items.iter().map(|item| item.price).sum()\n\t}\n}\n";

fn git(folder: &Path, args: &[&str]) -> bool {
    let mut git = quiet("git");
    git.current_dir(folder).args([
        "-c",
        "user.name=Test",
        "-c",
        "user.email=test@example.com",
        "-c",
        "commit.gpgSign=false",
        "-c",
        "init.defaultBranch=main",
    ]);
    let output = git.args(args).output().unwrap_or_else(|e| fail(e));
    output.status.success()
}

fn ok(folder: &Path, args: &[&str]) {
    assert!(git(folder, args), "git {args:?}");
}

fn put(folder: &Path, name: &str, text: &str) {
    let path = folder.join(name);
    std::fs::create_dir_all(path.parent().unwrap()).unwrap_or_else(|e| fail(e));
    std::fs::write(path, text).unwrap_or_else(|e| fail(e));
}

fn prepare(folder: &Path, publish: bool) {
    ok(folder, &["init", "--quiet"]);
    put(folder, "src/order.rs", BEFORE);
    put(folder, "src/old.rs", "pub const OLD: bool = true;\n");
    put(folder, "src/price.rs", "pub const VAT: u32 = 22;\n");
    put(folder, "README.md", "# Shop\n\nRun `cargo run`.\n");
    put(folder, "notes/a long name of a file.md", "1\n2\n3\n4\n5\n");
    put(folder, "logo.bin", "a\0b");
    ok(folder, &["add", "."]);
    ok(folder, &["commit", "--quiet", "-m", "First"]);
    ok(folder, &["switch", "--quiet", "-c", "discounts"]);
    put(folder, "src/price.rs", "pub const VAT: u32 = 23;\n");
    put(folder, "src/discount.rs", "pub const TEN: u32 = 10;\n");
    ok(folder, &["add", "."]);
    ok(folder, &["commit", "--quiet", "-m", "Discounts"]);
    ok(folder, &["switch", "--quiet", "main"]);
    put(folder, "src/price.rs", "pub const VAT: u32 = 8;\n");
    ok(folder, &["commit", "--quiet", "-am", "Main goes on"]);
    ok(folder, &["switch", "--quiet", "discounts"]);
    assert!(!git(folder, &["merge", "--quiet", "main"]));
    let after = BEFORE
        .replace("pub items: Vec<Item>,\n", "pub items: Vec<Item>,\n\t/// Per cent.\n\tpub discount: u64,\n")
        .replace(
            "\t\tself.items.iter().map(|item| item.price).sum()\n",
            "\t\tlet sum: u64 = self.items.iter().map(|item| item.price).sum();\n\t\tsum * (100 - self.discount) / 100\n",
        );
    put(folder, "src/order.rs", &after);
    put(
        folder,
        "src/coupon.rs",
        "/// A code from a leaflet.\npub struct Coupon(pub String);\n",
    );
    if publish {
        // No conflict here, and a place to push to.
        ok(folder, &["merge", "--abort"]);
        put(folder, "src/order.rs", &after);
        for (key, value) in [("user.name", "Test"), ("user.email", "test@example.com")] {
            ok(folder, &["config", key, value]);
        }
        let server = folder.join(".git/server.git");
        std::fs::create_dir(&server).unwrap_or_else(|e| fail(e));
        ok(&server, &["init", "--quiet", "--bare"]);
        ok(folder, &["remote", "add", "origin", ".git/server.git"]);
        ok(folder, &["push", "--quiet", "origin", "main"]);
        return;
    }
    std::fs::remove_file(folder.join("src/old.rs")).unwrap_or_else(|e| fail(e));
    ok(
        folder,
        &["mv", "notes/a long name of a file.md", "notes/plan.md"],
    );
    put(folder, "logo.bin", "a\0c");
    put(folder, "data/large.csv", &"1;2;3\n".repeat(400_000));
    put(
        folder,
        "src/coupon.rs",
        "/// A code from a leaflet.\npub struct Coupon(pub String);\n",
    );
}

fn shown(view: &Entity<Workspace>, cx: &App) -> (Vec<String>, Vec<String>) {
    panel(view, cx).read(cx).changes_text()
}

pub(super) fn drive(
    view: Entity<Workspace>,
    output: std::ffi::OsString,
    window: &mut Window,
    cx: &mut App,
) {
    let step = std::env::var("BC_UI_CHANGES").unwrap_or_default();
    let folder = PathBuf::from(
        std::env::var_os("BC_UI_FILES").unwrap_or_else(|| fail("BC_UI_CHANGES needs BC_UI_FILES")),
    );
    if std::fs::read_dir(&folder).is_ok_and(|mut files| files.next().is_some()) {
        fail("BC_UI_FILES must be an empty folder");
    }
    let large = step == "large";
    let branches = ["branches", "found", "stopped", "kept", "working"].contains(&step.as_str());
    let turns = ["turns", "chat", "turn", "undone", "later", "cut"].contains(&step.as_str());
    let publish = branches
        || turns
        || ["publish", "picked", "refused", "ask", "pushed"].contains(&step.as_str());
    if large {
        ok(&folder, &["init", "--quiet"]);
        for at in 0..20_000 {
            put(&folder, &format!("part{}/file{at}.ts", at % 200), BEFORE);
        }
        ok(&folder, &["add", "."]);
        ok(&folder, &["commit", "--quiet", "-m", "Large"]);
        for at in 0..3_000 {
            put(&folder, &format!("part{}/file{at}.ts", at % 200), "new\n");
        }
    } else {
        prepare(&folder, publish);
    }
    window
        .spawn(cx, async move |cx| {
            macro_rules! act {
                ($f:expr) => {
                    cx.update($f).unwrap_or_else(|e| fail(e))
                };
            }
            macro_rules! wait {
                ($what:expr, $f:expr) => {{
                    let start = Instant::now();
                    while !act!($f) {
                        if start.elapsed() > Duration::from_secs(30) {
                            eprintln!("{:?}", act!(|_, cx| shown(&view, cx)));
                            act!(|window, cx| save_frame(output.clone(), window, cx));
                            fail(format_args!("waited too long: {}", $what));
                        }
                        cx.background_executor()
                            .timer(Duration::from_millis(10))
                            .await;
                        act!(draw);
                    }
                }};
            }
            macro_rules! choose {
                ($file:expr) => {{
                    act!(|_, cx| panel(&view, cx).update(cx, |panel, cx| {
                        panel.pick_change($file, cx);
                    }));
                    wait!($file, |_, cx| panel(&view, cx).read(cx).settled(cx));
                    act!(|_, cx| shown(&view, cx).1)
                }};
            }
            macro_rules! stop {
                ($name:expr) => {
                    if step == $name {
                        // The colors are read in the background.
                        cx.background_executor()
                            .timer(Duration::from_millis(400))
                            .await;
                        act!(|window, cx| save_frame(output.clone(), window, cx));
                        return;
                    }
                };
            }
            wait!("the panel", |_, cx| view.read(cx).files.is_some()
                && panel(&view, cx).read(cx).repository);
            if branches {
                macro_rules! list {
                    ($typed:expr) => {{
                        act!(|window, cx| panel(&view, cx)
                            .update(cx, |panel, cx| panel.open_branches($typed, window, cx)));
                        // The list takes the keyboard when it is drawn.
                        act!(draw);
                        wait!("the branches", |_, cx| panel(&view, cx)
                            .read(cx)
                            .branches_state()
                            .1);
                    }};
                }
                let branch = |cx: &App| panel(&view, cx).read(cx).branch.clone();
                let disk = |name: &str| {
                    std::fs::read_to_string(folder.join(name)).unwrap_or_else(|e| fail(e))
                };
                let order = disk("src/order.rs");
                list!("");
                stop!("found");
                // A new branch, with the keyboard.
                list!("praca/nowa");
                act!(|window, cx| key("enter", window, cx));
                wait!("the new branch", |_, cx| branch(cx).as_deref() == Some("praca/nowa")
                    && !panel(&view, cx).read(cx).branches_state().0);
                eprintln!("branches: created");

                // Unsaved text in a file that the other branch has different.
                act!(|_, cx| panel(&view, cx)
                    .update(cx, |panel, cx| panel.reveal("src/price.rs", cx)));
                wait!("the file", |_, cx| panel(&view, cx).read(cx).settled(cx));
                act!(draw);
                act!(|window, cx| write("// unsaved ", window, cx));
                list!("main");
                act!(|window, cx| key("enter", window, cx));
                wait!("the main branch", |_, cx| branch(cx).as_deref() == Some("main")
                    && panel(&view, cx).read(cx).settled(cx)
                    && with(&view, cx, |open| open.in_conflict()));
                assert!(disk("src/price.rs").contains("= 8"));
                assert!(act!(|_, cx| text(&view, cx))
                    .starts_with("// unsaved pub const VAT: u32 = 23;"));
                // The change of another file came along.
                assert_eq!(disk("src/order.rs"), order);
                eprintln!("branches: switched, the unsaved text stayed");
                stop!("kept");

                // Git refuses, and nothing changes.
                put(&folder, "src/price.rs", "pub const VAT: u32 = 5;\n");
                list!("discounts");
                act!(|window, cx| key("enter", window, cx));
                wait!("the refusal", |_, cx| matches!(
                    panel(&view, cx).read(cx).branches_state(),
                    (true, true, Some(text)) if text.contains("src/price.rs")
                ));
                assert_eq!(act!(|_, cx| branch(cx)).as_deref(), Some("main"));
                assert!(disk("src/price.rs").contains("= 5"));
                eprintln!("branches: refused by Git");
                stop!("stopped");

                // An agent at work.
                act!(|window, cx| key("escape", window, cx));
                assert!(!act!(|_, cx| panel(&view, cx).read(cx).branches_state().0));
                act!(|window, cx| view.update(cx, |ws, cx| {
                    ws.input.update(cx, |s, cx| {
                        s.set_value("Count from 1 to 100", window, cx)
                    });
                    ws.send(window, cx);
                }));
                wait!("the agent", |_, cx| view.read(cx).chats[view.read(cx).active].busy());
                list!("praca/inna");
                act!(|window, cx| key("enter", window, cx));
                cx.background_executor()
                    .timer(Duration::from_millis(500))
                    .await;
                assert_eq!(act!(|_, cx| branch(cx)).as_deref(), Some("main"));
                assert!(act!(|_, cx| panel(&view, cx).read(cx).branches_state().0));
                eprintln!("branches: an agent at work blocks them");
                assert!(["working", "branches"].contains(&step.as_str()));
                act!(|window, cx| save_frame(output, window, cx));
                return;
            }
            if turns {
                // Git for Windows brings files back with its own ends of lines.
                let disk = |name: &str| {
                    let text = std::fs::read_to_string(folder.join(name)).ok();
                    text.map(|text| text.replace("\r\n", "\n"))
                };
                let order = disk("src/order.rs");
                let undo = |cx: &App| panel(&view, cx).read(cx).undo_state();
                let last = |cx: &App| {
                    let chat = &view.read(cx).chats[view.read(cx).active];
                    let turn = chat.turns.last()?;
                    Some((turn.checkpoint.clone()?, chat.turns.len() - 1, chat.key))
                };
                act!(|window, cx| view.update(cx, |ws, cx| {
                    ws.input
                        .update(cx, |s, cx| s.set_value("Change the prices", window, cx));
                    ws.send(window, cx);
                }));
                wait!("the turn", |_, cx| last(cx).is_some());
                assert_eq!(act!(|_, cx| last(cx)).map(|(c, ..)| c.files), Some(3));
                act!(draw);
                stop!("chat");
                act!(|window, cx| {
                    let (_, at, key) = last(cx).unwrap_or_else(|| fail("no turn"));
                    view.update(cx, |ws, cx| ws.open_turn(key, at, window, cx));
                });
                wait!("the plan", |_, cx| undo(cx).is_some_and(|state| state.2)
                    && panel(&view, cx).read(cx).changes_settled());
                assert_eq!(
                    act!(|_, cx| shown(&view, cx).0),
                    ["M README.md", "M src/order.rs", "A src/vat.rs"]
                );
                // What the agent did not name waits for the user.
                let (picked, undone, ..) = act!(|_, cx| undo(cx)).unwrap_or_default();
                assert_eq!((picked, undone), (
                    vec!["src/order.rs".to_owned(), "src/vat.rs".to_owned()],
                    false,
                ));
                eprintln!("turns: the changes of the turn are listed");
                stop!("turn");
                act!(|_, cx| panel(&view, cx).update(cx, |panel, cx| panel.undo(cx)));
                wait!("the undo", |_, cx| undo(cx)
                    .is_some_and(|(_, undone, ready, said)| undone && ready && said.is_some()));
                assert_eq!(disk("src/order.rs"), order);
                assert_eq!(disk("src/vat.rs"), None);
                assert!(disk("README.md").is_some_and(|text| text.contains("VAT")));
                assert!(act!(|_, cx| last(cx)).is_some_and(|(turn, ..)| turn.undone));
                eprintln!("turns: undone, and the file the agent did not name stayed");
                stop!("undone");
                act!(|_, cx| panel(&view, cx).update(cx, |panel, cx| panel.undo(cx)));
                wait!("the redo", |_, cx| undo(cx)
                    .is_some_and(|(_, undone, ready, said)| !undone && ready && said.is_some()));
                assert!(disk("src/order.rs").is_some_and(|text| text.contains("with VAT")));
                assert!(disk("src/vat.rs").is_some());
                eprintln!("turns: brought back");
                // Work after the turn stays.
                put(&folder, "src/order.rs", "// the user was here\n");
                wait!("the news", |_, cx| undo(cx)
                    .is_some_and(|(picked, ..)| picked == ["src/vat.rs"]));
                act!(|_, cx| panel(&view, cx)
                    .update(cx, |panel, cx| panel.pick_change("src/order.rs", cx)));
                wait!("the difference", |_, cx| panel(&view, cx).read(cx).changes_settled());
                stop!("later");
                act!(|_, cx| panel(&view, cx).update(cx, |panel, cx| panel.undo(cx)));
                wait!("the second undo", |_, cx| undo(cx)
                    .is_some_and(|(_, undone, ready, _)| undone && ready));
                assert_eq!(disk("src/order.rs").as_deref(), Some("// the user was here\n"));
                assert_eq!(disk("src/vat.rs"), None);
                eprintln!("turns: later work stayed");
                // As if the power had failed before the first file moved.
                let cut = folder.join(".git/better-code/undo");
                let run = act!(|_, cx| last(cx)).map(|(turn, ..)| turn.run.0);
                let plan = format!(
                    "{{\"run\":\"{:032x}\",\"redo\":true,\"steps\":[{{\"path\":\"src/vat.rs\"}}]}}",
                    run.unwrap_or_default()
                );
                std::fs::create_dir_all(&cut).unwrap_or_else(|e| fail(e));
                std::fs::write(cut.join("plan.json"), plan).unwrap_or_else(|e| fail(e));
                wait!("the interrupted undo", |_, cx| panel(&view, cx).read(cx).undo_cut());
                assert!(!act!(|_, cx| panel(&view, cx).read(cx).can_undo()));
                if step == "cut" && act!(|_, cx| !panel(&view, cx).read(cx).split()) {
                    act!(|window, cx| key("escape", window, cx));
                }
                stop!("cut");
                act!(|_, cx| panel(&view, cx).update(cx, |panel, cx| panel.settle_cut(false, cx)));
                wait!("the end of it", |_, cx| !panel(&view, cx).read(cx).undo_cut());
                assert!(!cut.exists());
                assert_eq!(step, "turns");
                eprintln!("turns: all steps passed");
                act!(|window, cx| save_frame(output, window, cx));
                return;
            }
            act!(|window, cx| panel(&view, cx)
                .update(cx, |panel, cx| panel.toggle_changes(window, cx)));
            if large {
                let start = Instant::now();
                let (mut frames, mut slowest, mut list) = (0, 0f64, None);
                while start.elapsed() < Duration::from_secs(8) {
                    let frame = act!(draw);
                    frames += 1;
                    slowest = slowest.max(frame);
                    if list.is_none() && act!(|_, cx| shown(&view, cx).0.len()) == 3_000 {
                        list = Some(millis(start));
                    }
                    cx.background_executor()
                        .timer(Duration::from_millis(8))
                        .await;
                }
                let list = list.unwrap_or_else(|| fail("no list"));
                eprintln!("changes: 3000 of 20000 files listed in {list:.0} ms; {frames} frames, the slowest {slowest:.1} ms");
                act!(|window, cx| save_frame(output, window, cx));
                return;
            }
            wait!("the list", |_, cx| !shown(&view, cx).0.is_empty());
            let (files, _) = act!(|_, cx| shown(&view, cx));
            if publish {
                assert_eq!(files, ["U src/coupon.rs", "M src/order.rs"]);
                let says = |args: &[&str]| {
                    let output = quiet("git").current_dir(&folder).args(args).output();
                    let output = output.unwrap_or_else(|e| fail(e));
                    String::from_utf8_lossy(&output.stdout).trim().to_owned()
                };
                let head = says(&["rev-parse", "HEAD"]);
                // Nothing is picked at the start, and Enter with ⌘ does nothing.
                act!(|window, cx| panel(&view, cx)
                    .update(cx, |panel, cx| panel.fill_draft(&[], "Text", window, cx)));
                act!(|window, cx| key("main-enter", window, cx));
                // Unsaved text of a file that is in the commit.
                act!(|_, cx| panel(&view, cx)
                    .update(cx, |panel, cx| panel.pick_change("src/order.rs", cx)));
                act!(|window, cx| panel(&view, cx)
                    .update(cx, |panel, cx| panel.open_change(window, cx)));
                wait!("the editor", |_, cx| panel(&view, cx)
                    .read(cx)
                    .document
                    .as_ref()
                    .is_some_and(|d| d.open().is_some()));
                act!(|window, cx| write("// unsaved ", window, cx));
                act!(|window, cx| panel(&view, cx)
                    .update(cx, |panel, cx| panel.toggle_changes(window, cx)));
                let message = "Count discounts in the sum of an order";
                // In a narrow panel the list is behind the difference.
                if act!(|_, cx| !panel(&view, cx).read(cx).split()) {
                    act!(|window, cx| key("escape", window, cx));
                }
                act!(|window, cx| panel(&view, cx).update(cx, |panel, cx| {
                    panel.fill_draft(&["src/order.rs"], message, window, cx);
                }));
                wait!("the difference", |_, cx| panel(&view, cx).read(cx).settled(cx));
                stop!("picked");
                // A hook refuses, and the message stays.
                let hook = folder.join(".git/hooks/pre-commit");
                std::fs::create_dir_all(hook.parent().unwrap()).unwrap_or_else(|e| fail(e));
                std::fs::write(&hook, "#!/bin/sh\necho 'error: 2 tests failed'\nexit 1\n")
                    .unwrap_or_else(|e| fail(e));
                #[cfg(unix)]
                {
                    use std::os::unix::fs::PermissionsExt as _;
                    std::fs::set_permissions(&hook, std::fs::Permissions::from_mode(0o755))
                        .unwrap_or_else(|e| fail(e));
                }
                act!(|window, cx| key("main-enter", window, cx));
                wait!("the refusal", |_, cx| matches!(
                    panel(&view, cx).read(cx).published(),
                    Some(Err(text)) if text.contains("2 tests failed")
                ));
                assert_eq!(says(&["rev-parse", "HEAD"]), head);
                stop!("refused");
                std::fs::remove_file(&hook).unwrap_or_else(|e| fail(e));
                act!(|window, cx| key("main-enter", window, cx));
                wait!("the commit", |_, cx| matches!(
                    panel(&view, cx).read(cx).published(),
                    Some(Ok(_))
                ) && shown(&view, cx).0
                    == ["U src/coupon.rs"]);
                assert_eq!(says(&["log", "-1", "--format=%s"]), message);
                assert_eq!(
                    says(&["show", "--format=", "--name-only"]),
                    "src/order.rs"
                );
                assert!(!says(&["show", "HEAD:src/order.rs"]).contains("unsaved"));
                assert!(act!(|_, cx| text(&view, cx)).starts_with("// unsaved "));
                // The first click only asks.
                act!(|_, cx| panel(&view, cx).update(cx, |panel, cx| panel.ask_push(cx)));
                wait!("the question", |_, cx| panel(&view, cx).read(cx).asked()
                    == Some(vec![message.to_owned(), "Discounts".to_owned()]));
                let there = ["ls-remote", "origin", "discounts"];
                assert_eq!(says(&there), "");
                stop!("ask");
                act!(|_, cx| panel(&view, cx).update(cx, |panel, cx| panel.push(cx)));
                wait!("the push", |_, cx| matches!(
                    panel(&view, cx).read(cx).published(),
                    Some(Ok(_))
                ));
                assert!(says(&there).starts_with(&says(&["rev-parse", "HEAD"])));
                stop!("pushed");
                eprintln!("changes: commit and push passed");
                act!(|window, cx| save_frame(output, window, cx));
                return;
            }
            assert_eq!(
                files,
                [
                    "! src/price.rs",
                    "U data/large.csv",
                    "M logo.bin",
                    "R notes/a long name of a file.md → notes/plan.md",
                    "U src/coupon.rs",
                    "D src/old.rs",
                    "M src/order.rs",
                ]
            );
            let lines = choose!("src/price.rs");
            assert!(lines.iter().any(|l| l.starts_with("Added <<<<<<<")), "{lines:?}");
            stop!("conflict");
            for file in ["logo.bin", "data/large.csv", "notes/plan.md"] {
                let lines = choose!(file);
                assert_eq!(lines.len(), 1, "{lines:?}");
                eprintln!("changes: {file}: {}", lines[0]);
            }
            assert_eq!(choose!("src/old.rs"), ["Removed pub const OLD: bool = true;"]);
            assert!(choose!("src/coupon.rs").iter().all(|l| l.starts_with("Added")));
            let lines = choose!("src/order.rs");
            assert!(lines.contains(&"Added \t\tsum * (100 - self.discount) / 100".into()));
            assert!(lines.contains(&"Same \tpub id: u64,".into()), "{lines:?}");
            stop!("list");

            // News from the disk, without a click.
            put(&folder, "src/order.rs", &BEFORE.replace("grosze", "cents"));
            put(&folder, "brand new.txt", "1\n");
            std::fs::remove_file(folder.join("src/coupon.rs")).unwrap_or_else(|e| fail(e));
            wait!("news from the disk", |_, cx| {
                let (files, lines) = shown(&view, cx);
                files.contains(&"U brand new.txt".into())
                    && !files.contains(&"U src/coupon.rs".into())
                    && lines.iter().any(|l| l.contains("cents"))
            });
            eprintln!("changes: news from the disk arrived");

            // The keyboard: up, and the file in the editor.
            // In a narrow panel the list is behind the difference.
            let narrow = act!(|_, cx| !panel(&view, cx).read(cx).split());
            if narrow {
                act!(|window, cx| key("escape", window, cx));
            }
            act!(|window, cx| key("up", window, cx));
            wait!("the file above", |_, cx| shown(&view, cx).1
                == ["Removed pub const OLD: bool = true;"]);
            act!(|window, cx| key("down", window, cx));
            if narrow {
                act!(|window, cx| key("enter", window, cx));
            }
            act!(|window, cx| key("enter", window, cx));
            wait!("the editor", |_, cx| path(&view, cx).as_deref() == Some("src/order.rs")
                && panel(&view, cx).read(cx).document.as_ref().is_some_and(|d| d.open().is_some()));
            // Unsaved text stays in the editor and is not in the difference.
            act!(|window, cx| write("// unsaved ", window, cx));
            act!(|window, cx| panel(&view, cx)
                .update(cx, |panel, cx| panel.toggle_changes(window, cx)));
            let lines = choose!("src/order.rs");
            assert!(!lines.iter().any(|l| l.contains("unsaved")));
            stop!("unsaved");
            act!(|window, cx| panel(&view, cx)
                .update(cx, |panel, cx| panel.toggle_changes(window, cx)));
            assert!(act!(|_, cx| text(&view, cx)).starts_with("// unsaved "));
            act!(|window, cx| panel(&view, cx)
                .update(cx, |panel, cx| panel.toggle_changes(window, cx)));

            act!(|_, cx| panel(&view, cx).update(cx, |panel, cx| {
                panel.change_source(bc_engine::ChangeSource::Branch, cx);
            }));
            wait!("the branch", |_, cx| shown(&view, cx).0
                == ["A src/discount.rs", "M src/price.rs"]);
            assert_eq!(
                choose!("src/price.rs"),
                ["Removed pub const VAT: u32 = 22;", "Added pub const VAT: u32 = 23;"]
            );
            stop!("branch");
            assert_eq!(step, "steps", "unknown BC_UI_CHANGES");
            eprintln!("changes: all steps passed");
            act!(|window, cx| save_frame(output, window, cx));
        })
        .detach();
}
