//! Fills an empty `BETTER_CODE_DATA_DIR` with one synthetic conversation, to
//! measure long histories (TML-01): `long_history <turns>`.
//!
//! The text is generated. Turns differ in length, and some have tools with
//! output or a diff, reasoning, an answered permission, an attachment and a
//! cost. The same number of turns always gives the same conversation.
use anyhow::{Context, Result, ensure};
use bc_core::{AgentOutcome, RunId, RunStatus, ThreadId};
use bc_engine::{
    Attachment, Change, Picks, Source, StateStore, ThreadInfo, ToolCall, ToolContent, ToolKind,
    ToolStatus,
    usage::{Cost, RunUsage},
};
use bc_store::SqliteStore;

const PARAGRAPH: &str = "The parser keeps the **offset** of every block, so an edit reads only the \
    part after it. The tests in `tests/blocks.rs` cover an empty file, a file without a final \
    newline and a block that ends at the limit.";
const CODE: &str = "```rust\nfn offsets(source: &str) -> Vec<usize> {\n    source\n        \
    .match_indices('\\n')\n        .map(|(at, _)| at + 1)\n        .collect()\n}\n```";
const LIST: &str = "- read the file once\n- keep the offsets\n- compare them with the saved ones\n\n\
    | Case | Result |\n|---|---|\n| empty | 0 |\n| one line | 1 |";

fn answer(turn: usize) -> String {
    let mut blocks = vec![format!("Step {turn}: checked the block offsets.")];
    // Some answers are long enough to be parsed in the background.
    let length = if turn.is_multiple_of(7) {
        60
    } else {
        1 + turn % 5
    };
    for part in 0..length {
        blocks.push(match (turn + part) % 4 {
            0 => CODE.into(),
            1 => LIST.into(),
            _ => PARAGRAPH.into(),
        });
    }
    blocks.join("\n\n")
}

fn tools(turn: usize) -> Vec<ToolCall> {
    let output = (0..20 + turn % 60)
        .map(|line| format!("test blocks::case_{line} ... ok"))
        .collect::<Vec<_>>()
        .join("\n");
    let call = |id: &str, kind, title: &str, content| ToolCall {
        id: id.into(),
        kind,
        status: ToolStatus::Done,
        title: title.into(),
        content: vec![content],
    };
    match turn % 3 {
        0 => Vec::new(),
        1 => vec![call(
            "run",
            ToolKind::Execute,
            "cargo test --workspace",
            ToolContent::Text(output),
        )],
        _ => vec![
            call(
                "run",
                ToolKind::Execute,
                "cargo test --workspace",
                ToolContent::Text(output),
            ),
            call(
                "edit",
                ToolKind::Edit,
                "Edit src/blocks.rs",
                ToolContent::Diff {
                    path: "src/blocks.rs".into(),
                    old: Some("let at = 0;\nlet end = 1;\n".repeat(6)),
                    new: "let at = 1;\nlet end = 1;\n".repeat(6),
                },
            ),
        ],
    }
}

fn main() -> Result<()> {
    let turns: usize = std::env::args()
        .nth(1)
        .context("usage: long_history <turns>")?
        .parse()?;
    let dir = std::env::var_os("BETTER_CODE_DATA_DIR").context("set BETTER_CODE_DATA_DIR")?;
    let dir = std::path::PathBuf::from(dir);
    ensure!(
        !dir.join("state.db").exists(),
        "{} already has a database",
        dir.display()
    );
    std::fs::create_dir_all(&dir)?;
    let store = SqliteStore::open(&dir)?;
    let thread = ThreadInfo {
        id: ThreadId(1),
        profile: "Claude Code".into(),
        title: "A long conversation".into(),
        name: None,
        pinned: None,
        updated_at: bc_engine::store::now(),
        project: None,
        agent_session: None,
        context: None,
        picks: Picks::default(),
    };
    let mut changes = Vec::new();
    for turn in 1..=turns {
        let run = RunId(turn as u128);
        let file = dir.join("notes.md");
        changes.push(Change::StartRun {
            thread: Box::new(thread.clone()),
            run,
            prompt: format!("Question {turn}: how are the block offsets kept after an edit?"),
            attachments: (turn.is_multiple_of(10))
                .then(|| Attachment {
                    name: "notes.md".into(),
                    size: 1_200,
                    source: Source::File(file),
                })
                .into_iter()
                .collect(),
        });
        if turn.is_multiple_of(4) {
            changes.push(Change::Thought {
                run,
                id: 0,
                text: format!("**Comparing offsets**\n\n{PARAGRAPH}"),
            });
        }
        let answer = answer(turn);
        let (first, rest) = answer.split_once("\n\n").unwrap_or((&answer, ""));
        changes.push(Change::AppendText {
            run,
            text: first.into(),
        });
        for call in tools(turn) {
            changes.push(Change::Tool { run, call });
        }
        if turn % 6 == 5 {
            changes.push(Change::PermissionAsked {
                run,
                id: 1,
                title: "Edit src/blocks.rs".into(),
            });
            changes.push(Change::PermissionAnswered {
                run,
                id: 1,
                choice: Some(("Allow".into(), true)),
            });
        }
        changes.push(Change::AppendText {
            run,
            text: format!("\n\n{rest}"),
        });
        changes.push(Change::Usage {
            run,
            usage: RunUsage {
                cost: Some(Cost {
                    micros: 1_000,
                    currency: "USD".into(),
                }),
                tokens: None,
            },
        });
        changes.push(Change::FinishRun {
            run,
            status: RunStatus::Finished(AgentOutcome::Completed),
            at: bc_engine::store::now(),
        });
        if turn.is_multiple_of(200) || turn == turns {
            futures::executor::block_on(store.commit(std::mem::take(&mut changes)))?;
        }
    }
    println!("{turns} turns in {}", dir.display());
    Ok(())
}
