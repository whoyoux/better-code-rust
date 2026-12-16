//! `BC_UI_CODE=show` fills a new conversation with code blocks in five
//! languages (TML-04) and `diffs` with changes of such files. Both draw them in
//! the dark theme first, then with `BC_UI_LIGHT=1` in the light one: the picture
//! shows the colors after the change. Without the file panel `show` also clicks
//! the button that copies a block (TML-04c). Run it in release mode: in a debug
//! build the colors come after the picture.
//! `BC_UI_CODE=large` measures frames while the colors of a 2 MB file are read,
//! while an agent writes a long code block and when the theme changes. All
//! can have `BC_UI_FILES=<folder>` and `BC_UI_FILE=<file>`; `large` needs them.
use super::long::{draw, millis, report};
use super::*;
use gpui_kit::point;
use std::time::Instant;

const SAMPLES: [(&str, &str, &str, &str); 5] = [
    (
        "rust",
        "src/lib.rs",
        "/// Adds two numbers.\npub fn add(a: u32, b: u32) -> Option<u32> {\n    let sum = a.checked_add(b)?;\n    println!(\"sum: {sum}\");\n    Some(sum)\n}\n",
        "    let sum = a.checked_add(b)?;",
    ),
    (
        "ts",
        "src/user.ts",
        "// A user of the list.\nexport interface User { id: number; name: string }\n\nexport async function load(id: number): Promise<User> {\n  const answer = await fetch(`/users/${id}`);\n  return answer.json() as User;\n}\n",
        "  return answer.json() as User;",
    ),
    (
        "json",
        "package.json",
        "{\n  \"name\": \"example\",\n  \"private\": true,\n  \"retries\": 3,\n  \"scripts\": { \"test\": \"vitest run\" }\n}\n",
        "  \"retries\": 3,",
    ),
    (
        "python",
        "tools/count.py",
        "# Counts words.\nclass Counter:\n    def run(self, text: str) -> int:\n        words = [w for w in text.split() if w is not None]\n        return len(words) + 0\n",
        "        return len(words) + 0",
    ),
    (
        "md",
        "README.md",
        "# Example\n\nRun `npm test` and read **the docs** at [the page](https://example.com).\n\n- one\n- two\n",
        "- two",
    ),
];

/// `BC_UI_PLAIN=1` measures the same code without colors, to compare.
fn fence(name: &str) -> &str {
    if std::env::var_os("BC_UI_PLAIN").is_some() {
        "text"
    } else {
        name
    }
}

/// Clicks the conversation from the bottom up where the buttons of code blocks
/// are, until one of them copies. The clipboard of the user comes back.
fn copies(window: &mut Window, cx: &mut App) {
    const EMPTY: &str = "nothing copied yet";
    let before = cx.read_from_clipboard();
    cx.write_to_clipboard(ClipboardItem::new_string(EMPTY.into()));
    let copied = |cx: &App| {
        let item = cx.read_from_clipboard();
        item.and_then(|item| item.text())
            .filter(|text| text != EMPTY)
    };
    let size = window.viewport_size();
    let middle = (size.width + px(view::SIDEBAR)) / 2.;
    let right = middle + ((size.width - px(view::SIDEBAR)) / 2.).min(px(view::COLUMN) / 2.);
    // Above the composer, and no higher than the last blocks.
    let found = (0..90).find_map(|step| {
        let position = point(right - px(62.), size.height - px(190. + 5. * step as f32));
        super::edit::click(position, window, cx);
        copied(cx)
    });
    if let Some(before) = before {
        cx.write_to_clipboard(before);
    }
    let Some(found) = found else {
        fail("no button copied a block of code");
    };
    assert!(
        SAMPLES
            .iter()
            .any(|(_, _, code, _)| code.trim_end() == found.trim_end()),
        "copied more than the code: {found:?}"
    );
    eprintln!("code: the button copied {found:?}");
}

pub(super) fn drive(
    view: Entity<Workspace>,
    output: std::ffi::OsString,
    window: &mut Window,
    cx: &mut App,
) {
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
            let set = |light: bool, window: &mut Window, cx: &mut App| {
                let start = Instant::now();
                theme::apply(!light, cx);
                view.update(cx, |ws, _| {
                    ws.color_mode = if light {
                        ColorMode::Light
                    } else {
                        ColorMode::Dark
                    };
                });
                millis(start) + draw(window, cx)
            };
            let settled = |cx: &App| {
                view.read(cx)
                    .files
                    .as_ref()
                    .is_none_or(|panel| panel.read(cx).settled(cx))
            };
            let step = std::env::var("BC_UI_CODE").unwrap_or_default();
            act!(|window, cx| set(false, window, cx));
            let start = Instant::now();
            if let Ok(file) = std::env::var("BC_UI_FILE") {
                act!(|window, cx| {
                    // The first frame creates the panel.
                    draw(window, cx);
                    let Some(panel) = view.read(cx).files.clone() else {
                        fail("BC_UI_FILE requires BC_UI_FILES");
                    };
                    panel.update(cx, |panel, cx| panel.reveal(&file, cx));
                });
            }
            if step == "large" {
                let mut frames = Vec::new();
                while !act!(|_, cx| settled(cx)) || frames.len() < 20 {
                    frames.push(act!(draw));
                    pause!(2);
                }
                report("reading the colors of the file", frames);
                eprintln!("code: the file was ready after {:.0} ms", millis(start));
            }
            act!(|window, cx| view.update(cx, |ws, cx| {
                let active = ws.active;
                let chat = &mut ws.chats[active];
                let mut turn = Turn::new("Show an example in every language.".into(), cx);
                for (number, (_, path, code, line)) in SAMPLES.iter().enumerate() {
                    turn.use_tool(bc_engine::ToolCall {
                        id: number.to_string(),
                        kind: bc_engine::ToolKind::Edit,
                        status: bc_engine::ToolStatus::Done,
                        title: format!("Edit {path}"),
                        content: vec![bc_engine::ToolContent::Diff {
                            path: (*path).into(),
                            old: Some(code.replace(line, "")),
                            new: (*code).into(),
                        }],
                    });
                    turn.tools[number].open = step != "show";
                }
                if step == "show" {
                    for (fence, _, code, _) in &SAMPLES {
                        turn.push_text(&format!("\n\n```{fence}\n{code}```"), cx);
                    }
                }
                chat.turns.push(turn);
                chat.scroll.update(cx, |s, cx| s.reset(1, cx));
                window.refresh();
            }));
            if step == "large" {
                // Under the limit of a colored block.
                let line = "    let value: u32 = call(\"text\", 12)?; // a note\n";
                act!(|_, cx| view.update(cx, |ws, cx| {
                    let active = ws.active;
                    ws.chats[active]
                        .turns
                        .get_mut(0)
                        .expect("the turn")
                        .push_text(&format!("\n\n```{}\n", fence("rust")), cx);
                }));
                let mut frames = Vec::new();
                for _ in 0..240 {
                    frames.push(act!(|window, cx| {
                        view.update(cx, |ws, cx| {
                            let active = ws.active;
                            let turn = ws.chats[active].turns.get_mut(0).expect("the turn");
                            turn.push_text(&line.repeat(4), cx);
                        });
                        draw(window, cx)
                    }));
                    pause!(8);
                }
                report("an agent writing 47 KB of code", frames);
                let frames = (0..10)
                    .map(|n| act!(|window, cx| set(n % 2 == 0, window, cx)))
                    .collect();
                report("changing the theme over it", frames);
                // Long blocks that come at once, as from a saved conversation.
                let line = "const value: number = run(`a ${b}`, { key: 'text' }); // note\n";
                act!(|_, cx| view.update(cx, |ws, cx| {
                    let active = ws.active;
                    let mut turn = Turn::new("Show long blocks.".into(), cx);
                    for number in 0..4 {
                        let code = line.repeat(700);
                        turn.push_text(
                            &format!("\n\n```{}\n// {number}\n{code}```", fence("ts")),
                            cx,
                        );
                    }
                    ws.chats[active].turns.push(turn);
                    let count = ws.chats[active].turns.len();
                    ws.chats[active]
                        .scroll
                        .update(cx, |s, cx| s.reset(count, cx));
                }));
                let mut frames = Vec::new();
                for _ in 0..400 {
                    frames.push(act!(draw));
                    pause!(8);
                }
                report("four blocks of 44 KB at once", frames);
            } else {
                assert!(
                    matches!(step.as_str(), "show" | "diffs"),
                    "unknown BC_UI_CODE"
                );
            }
            // First in the dark theme, so that the light picture is of a change.
            for _ in 0..40 {
                act!(draw);
                pause!(20);
            }
            while !act!(|_, cx| settled(cx)) {
                pause!(20);
            }
            if step == "show" && !view.read_with(cx, |ws, _| ws.files_open) {
                act!(copies);
            }
            act!(|window, cx| {
                set(std::env::var_os("BC_UI_LIGHT").is_some(), window, cx);
                draw(window, cx);
                save_frame(output, window, cx)
            });
        })
        .detach();
}
