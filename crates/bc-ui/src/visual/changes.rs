//! `BC_UI_CHANGES` checks the changes of a project (GIT-07) in a repository it
//! makes in `BC_UI_FILES`, which must be an empty disposable folder.
//!
//! `steps` goes through every kind of change, the branch, news from the disk,
//! the keyboard and unsaved text. `list`, `conflict`, `unsaved` and `branch`
//! stop at that picture. `large` measures frames while a repository of 20 000
//! files is read, with 3 000 of them changed.
use super::edit::{key, panel, path, text, write};
use super::long::{draw, millis};
use super::*;
use std::{path::Path, process::Command, time::Instant};

const BEFORE: &str = "//! Orders of the shop.\nuse std::collections::HashMap;\n\npub struct Order {\n\tpub id: u64,\n\tpub items: Vec<Item>,\n}\n\nimpl Order {\n\t/// The sum of all items, in grosze.\n\tpub fn total(&self) -> u64 {\n\t\tself.items.iter().map(|item| item.price).sum()\n\t}\n}\n";

fn git(folder: &Path, args: &[&str]) -> bool {
    let mut git = Command::new("git");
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

fn prepare(folder: &Path) {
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
        prepare(&folder);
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
                    wait!($file, |_, cx| panel(&view, cx).read(cx).settled());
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
