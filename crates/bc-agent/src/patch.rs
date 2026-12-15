//! Kilo reports a written file without an ACP diff. The change is only in
//! `rawOutput.metadata.diff`, as a unified diff.
use agent_client_protocol::v1::schema::{Diff, ToolCallContent, ToolCallUpdateFields};
use serde_json::Value;

/// Stands for the unchanged lines between two hunks of a file.
const GAP: &str = "⋯\n";

/// Adds the patch as ACP diffs unless the update already has one.
pub(crate) fn add_diffs(fields: &mut ToolCallUpdateFields) {
    let content = fields.content.as_deref().unwrap_or_default();
    if content
        .iter()
        .any(|block| matches!(block, ToolCallContent::Diff(_)))
    {
        return;
    }
    let output = fields.raw_output.as_ref();
    let Some(diffs) = output
        .and_then(|output| output.get("metadata"))
        .and_then(diffs)
    else {
        return;
    };
    let mut blocks: Vec<_> = diffs.into_iter().map(ToolCallContent::Diff).collect();
    blocks.extend(fields.content.take().unwrap_or_default());
    fields.content = Some(blocks);
}

/// `None` unless the diffs say everything.
fn diffs(details: &Value) -> Option<Vec<Diff>> {
    let moved = |file: &Value| file.get("movePath").is_some_and(|path| !path.is_null());
    let files = details.get("files").and_then(Value::as_array);
    if files.is_some_and(|files| files.iter().any(moved)) {
        return None;
    }
    parse(details.get("diff")?.as_str()?)
}

fn parse(patch: &str) -> Option<Vec<Diff>> {
    let mut diffs = Vec::new();
    let mut lines = patch.lines().peekable();
    while let Some(line) = lines.next() {
        if line.is_empty() || line.starts_with("Index: ") || line.starts_with("=====") {
            continue;
        }
        let before = path(line.strip_prefix("--- ")?);
        let after = path(lines.next()?.strip_prefix("+++ ")?);
        let path = match (before, after) {
            ("/dev/null", path) | (path, "/dev/null") => path,
            (before, after) if before == after => after,
            _ => return None,
        };
        let (mut old, mut new) = (String::new(), String::new());
        let mut created = before == "/dev/null";
        let mut hunks = 0;
        while let Some(header) = lines.next_if(|line| line.starts_with("@@ ")) {
            let mut ranges = header.split(' ').skip(1);
            let (start, mut removed) = range(ranges.next()?.strip_prefix('-')?)?;
            let (_, mut added) = range(ranges.next()?.strip_prefix('+')?)?;
            created |= (start, removed) == (0, 0);
            if hunks > 0 {
                old.push_str(GAP);
                new.push_str(GAP);
            }
            hunks += 1;
            while removed > 0 || added > 0 {
                let line = lines.next()?;
                if line.starts_with('\\') {
                    continue;
                }
                // Some tools drop the space of an empty unchanged line.
                let (mark, text) = line.split_at_checked(1).unwrap_or((" ", ""));
                if matches!(mark, " " | "-") {
                    removed = removed.checked_sub(1)?;
                    old.extend([text, "\n"]);
                }
                if matches!(mark, " " | "+") {
                    added = added.checked_sub(1)?;
                    new.extend([text, "\n"]);
                }
                if !matches!(mark, " " | "-" | "+") {
                    return None;
                }
            }
            while lines.next_if(|line| line.starts_with('\\')).is_some() {}
        }
        if hunks == 0 {
            return None;
        }
        diffs.push(Diff::new(path, new).old_text((!created).then_some(old)));
    }
    // The transcript keeps no more blocks than this.
    (1..=crate::transcript::BLOCKS / 2)
        .contains(&diffs.len())
        .then_some(diffs)
}

/// A header may carry a time after a tab.
fn path(header: &str) -> &str {
    header.split('\t').next().unwrap_or(header).trim_end()
}

fn range(text: &str) -> Option<(usize, usize)> {
    let (start, count) = text.split_once(',').unwrap_or((text, "1"));
    Some((start.parse().ok()?, count.parse().ok()?))
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn parsed(patch: &str) -> Option<Vec<(String, Option<String>, String)>> {
        Some(
            parse(patch)?
                .into_iter()
                .map(|d| (d.path.display().to_string(), d.old_text, d.new_text))
                .collect(),
        )
    }

    #[test]
    fn a_patch_becomes_one_diff_per_file() {
        let new = "Index: /w/a.txt\n===================================================================\n--- /w/a.txt\n+++ /w/a.txt\n@@ -0,0 +1,2 @@\n+alfa\n+beta\n\\ No newline at end of file\n";
        let edit = "--- /w/b.txt\t2026\n+++ /w/b.txt\t2026\n@@ -1,3 +1,3 @@\n a\n--- b\n+++ c\n\n@@ -9 +9 @@\n-x\n+y\n";
        let gone = "--- /w/c.txt\n+++ /dev/null\n@@ -1 +0,0 @@\n-x\n";
        let file = |path: &str, old: Option<&str>, new: &str| {
            (path.to_owned(), old.map(str::to_owned), new.to_owned())
        };
        assert_eq!(
            parsed(&format!("{new}\n{edit}{gone}")).unwrap(),
            [
                file("/w/a.txt", None, "alfa\nbeta\n"),
                file("/w/b.txt", Some("a\n-- b\n\n⋯\nx\n"), "a\n++ c\n\n⋯\ny\n"),
                file("/w/c.txt", Some("x\n"), ""),
            ]
        );
    }

    #[test]
    fn a_patch_that_is_not_fully_understood_is_left_alone() {
        for patch in [
            "",
            "some text",
            "--- /w/a\n+++ /w/a\n",
            "--- /w/a\n+++ /w/b\n@@ -1 +1 @@\n-x\n+y\n",
            "--- /w/a\n+++ /w/a\n@@ -1,2 +1,2 @@\n-x\n+y\n",
            "--- /w/a\n+++ /w/a\n@@ -1 +1 @@\n-x\n+y\n+z\n",
            "--- /w/a\n+++ /w/a\n@@ -1 +1 @@\n-x\n… (truncated)\n",
        ] {
            assert_eq!(parsed(patch), None, "{patch}");
        }
        let patch = "--- /w/a\n+++ /w/a\n@@ -1 +1 @@\n-x\n+y\n";
        assert!(diffs(&json!({"diff": patch, "files": [{"type": "update"}]})).is_some());
        assert!(diffs(&json!({"diff": patch, "files": [{"movePath": "/w/b"}]})).is_none());
    }
}
