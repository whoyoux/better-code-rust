//! AGT-34: `AGENTS.md` for Kilo Code when Better Code gives it an API key.
//!
//! With a key Kilo runs with `KILO_DISABLE_PROJECT_CONFIG`, so that a
//! repository cannot send the key elsewhere. That also hides the project's
//! instructions. Naming a file in the `instructions` of the inline
//! configuration would bring them back, but Kilo 7.8.32 reads such a file again
//! on every step and expands `{env:...}` and `{file:...}` in it. Any MCP server
//! of the project could rewrite the file, also a private copy, and put the key
//! or any file of the user into the prompt. So Kilo gets no file at all: the
//! text itself goes into the environment of its process, which nothing can
//! change after the start.
use crate::files::{DocumentRead, DocumentService};
use anyhow::{Context, Result};
use std::path::Path;

/// The room for the encoded text in one environment variable. Windows allows
/// 32,767 UTF-16 units and Linux 128 KiB, and the key needs some of it.
const MAX_ENCODED: usize = if cfg!(windows) { 28_000 } else { 100_000 };

/// The project's instructions as Kilo would choose them, read once. `directory`
/// is the folder that the user trusts.
pub(crate) fn read(directory: &Path) -> Result<Option<String>> {
    let disabled = |name| {
        // The values that Kilo takes for true.
        std::env::var(name)
            .is_ok_and(|value| matches!(value.as_str(), "true" | "yes" | "on" | "1" | "y"))
    };
    let claude_md =
        !disabled("KILO_DISABLE_CLAUDE_CODE") && !disabled("KILO_DISABLE_CLAUDE_CODE_PROMPT");
    collect(directory, claude_md)
}

fn collect(directory: &Path, claude_md: bool) -> Result<Option<String>> {
    let directory = directory.canonicalize()?;
    let root = directory
        .ancestors()
        .find(|folder| folder.join(".git").exists())
        .unwrap_or(&directory);
    // Match Kilo's first filename across all ancestors, nearest folder first.
    let names = [
        Some("AGENTS.md"),
        claude_md.then_some("CLAUDE.md"),
        Some("CONTEXT.md"),
    ];
    for name in names.into_iter().flatten() {
        let mut folders = directory
            .ancestors()
            .take_while(|folder| folder.starts_with(root))
            .filter(|folder| folder.join(name).is_file())
            .peekable();
        if folders.peek().is_none() {
            continue;
        }
        let mut found = String::new();
        let mut remaining = MAX_ENCODED;
        for folder in folders {
            let Ok(text) = read_one(&directory, folder, name) else {
                tracing::warn!(event = "agent.instructions_skipped");
                continue;
            };
            let source = folder.strip_prefix(root)?.join(name);
            let source = source.display().to_string().replace('\\', "/");
            let heading = format!("Instructions from: {source}\n");
            let note = format!("\n(Shortened. Read the rest of {source} before you start.)\n\n");
            let Some(room) = remaining.checked_sub(encoded_len(&heading) + encoded_len(&note))
            else {
                tracing::warn!(event = "agent.instructions_limit");
                break;
            };
            let start = prefix(&text, room);
            let section = if start.len() == text.len() {
                format!("{heading}{text}\n\n")
            } else {
                tracing::warn!(event = "agent.instructions_limit");
                format!("{heading}{start}{note}")
            };
            remaining -= encoded_len(&section);
            found.push_str(&section);
        }
        return Ok((!found.is_empty()).then_some(found));
    }
    Ok(None)
}

/// A folder above the trusted one still passes on its own `AGENTS.md`. A link
/// counts only when it ends in the trusted folder, so that it cannot show
/// other files of a larger repository or of the user. The service opens both
/// without following links, so a later change cannot lead elsewhere.
fn read_one(trusted: &Path, folder: &Path, name: &str) -> Result<String> {
    let file = folder.join(name);
    let document = if file.symlink_metadata()?.is_symlink() {
        let target = file.canonicalize()?;
        let target = target.strip_prefix(trusted)?;
        DocumentService::open(trusted)?.read_document(target)?
    } else {
        DocumentService::open(folder)?.read_document(Path::new(name))?
    };
    match document {
        DocumentRead::Text(document) => Some(document.text),
        DocumentRead::BinaryOrUnsupportedEncoding | DocumentRead::TooLarge => None,
    }
    .context("not a text document")
}

/// A JSON string in which Kilo finds no `{env:...}` or `{file:...}`: it looks
/// for them in the raw configuration, before parsing. The parsed text is the
/// original one, and Kilo does not look into it again.
pub(crate) fn json(text: &str) -> String {
    serde_json::to_string(text)
        .expect("strings serialize to JSON")
        .replace('{', "\\u007b")
}

fn encoded_len(text: &str) -> usize {
    text.chars().map(encoded_char).sum()
}

/// The length of one character in [`json`], in bytes: never less than in UTF-16.
fn encoded_char(character: char) -> usize {
    match character {
        '"' | '\\' | '\n' | '\r' | '\t' | '\u{8}' | '\u{c}' => 2,
        '{' | '\0'..'\u{20}' => 6,
        _ => character.len_utf8(),
    }
}

/// As many whole lines, or characters of a single line, as fit in `room`.
fn prefix(text: &str, room: usize) -> &str {
    let mut used = 0;
    let end = text.char_indices().find_map(|(index, character)| {
        used += encoded_char(character);
        (used > room).then_some(index)
    });
    let Some(end) = end else { return text };
    let start = &text[..end];
    start.rfind('\n').map_or(start, |line| &start[..line])
}

#[cfg(test)]
mod tests {
    use super::*;

    // Never `read`: it depends on the environment of the test run.
    fn text(directory: &Path) -> String {
        collect(directory, true).unwrap().unwrap_or_default()
    }

    #[test]
    fn reads_from_the_folder_up_to_the_root_of_the_repository() {
        let outside = tempfile::tempdir().unwrap();
        let root = outside.path().join("project");
        let app = root.join("crates/app");
        std::fs::create_dir_all(&app).unwrap();
        std::fs::write(outside.path().join("AGENTS.md"), "outside").unwrap();
        // Without a repository only the folder itself counts.
        std::fs::write(root.join("AGENTS.md"), "root rules").unwrap();
        assert!(text(&app).is_empty());
        std::fs::create_dir(root.join(".git")).unwrap();
        std::fs::write(app.join("AGENTS.md"), "\u{feff}app rules").unwrap();
        assert_eq!(
            text(&app),
            "Instructions from: crates/app/AGENTS.md\napp rules\n\n\
             Instructions from: AGENTS.md\nroot rules\n\n"
        );
    }

    #[test]
    fn claude_md_is_read_only_without_agents_md_and_when_kilo_allows_it() {
        let root = tempfile::tempdir().unwrap();
        assert!(collect(root.path(), true).unwrap().is_none());
        std::fs::write(root.path().join("CLAUDE.md"), "claude rules").unwrap();
        assert!(text(root.path()).contains("claude rules"));
        assert!(collect(root.path(), false).unwrap().is_none());
        std::fs::write(root.path().join("AGENTS.md"), "agents rules").unwrap();
        let found = text(root.path());
        assert!(found.contains("agents rules") && !found.contains("claude rules"));
    }

    #[test]
    fn references_are_plain_text_in_the_configuration() {
        let text = "{env:KILO_CONFIG_CONTENT} ${env:HOME} {{file:~/.netrc} \"\\\n\u{1}ż";
        let encoded = json(text);
        assert!(!encoded.contains('{'));
        assert_eq!(serde_json::from_str::<String>(&encoded).unwrap(), text);
        assert_eq!(encoded_len(text), encoded.len() - 2);
    }

    #[cfg(unix)]
    #[test]
    fn links_are_followed_only_inside_the_trusted_folder() {
        use std::os::unix::fs::symlink;
        let outside = tempfile::tempdir().unwrap();
        std::fs::write(outside.path().join("private.txt"), "private").unwrap();
        let root = tempfile::tempdir().unwrap();
        let app = root.path().join("app");
        std::fs::create_dir_all(app.join("docs")).unwrap();
        std::fs::create_dir(root.path().join(".git")).unwrap();
        std::fs::create_dir(root.path().join("other")).unwrap();
        std::fs::write(app.join("docs/rules.md"), "app rules").unwrap();
        std::fs::write(root.path().join("other/secret.txt"), "sibling").unwrap();
        std::fs::write(root.path().join("AGENTS.md"), "root rules").unwrap();
        let link = |target: &Path, link: &Path| {
            let _ = std::fs::remove_file(link);
            symlink(target, link).unwrap();
        };
        let own = app.join("AGENTS.md");
        link(Path::new("docs/rules.md"), &own);
        let found = text(&app);
        assert!(found.contains("app rules") && found.contains("root rules"));
        // Neither elsewhere on the disk nor in the same repository, also
        // through a linked folder. The parent's own file still counts.
        symlink("../other", app.join("folder")).unwrap();
        for target in [
            &outside.path().join("private.txt"),
            Path::new("../other/secret.txt"),
            Path::new("folder/secret.txt"),
        ] {
            link(target, &own);
            assert_eq!(text(&app), "Instructions from: AGENTS.md\nroot rules\n\n");
        }
        // The same for a link of the parent.
        std::fs::remove_file(&own).unwrap();
        let parent = root.path().join("AGENTS.md");
        link(Path::new("other/secret.txt"), &parent);
        assert!(text(&app).is_empty());
        link(Path::new("app/docs/rules.md"), &parent);
        assert!(text(&app).contains("app rules"));
    }

    #[test]
    fn long_instructions_are_shortened_to_what_the_environment_takes() {
        let root = tempfile::tempdir().unwrap();
        let app = root.path().join("app");
        std::fs::create_dir(&app).unwrap();
        std::fs::create_dir(root.path().join(".git")).unwrap();
        std::fs::write(root.path().join("AGENTS.md"), "root rules").unwrap();
        for long in ["{ żółć\n".repeat(50_000), "{".repeat(200_000)] {
            std::fs::write(app.join("AGENTS.md"), format!("first\n{long}")).unwrap();
            let found = text(&app);
            assert!(found.starts_with("Instructions from: app/AGENTS.md\nfirst"));
            assert!(found.contains("(Shortened. Read the rest of app/AGENTS.md"));
            assert!(json(&found).len() <= MAX_ENCODED + 2);
        }
        std::fs::write(app.join("AGENTS.md"), "short").unwrap();
        let found = text(&app);
        assert!(found.contains("root rules") && !found.contains("Shortened"));
    }

    #[test]
    fn binary_and_huge_files_are_skipped() {
        let root = tempfile::tempdir().unwrap();
        for bytes in [vec![0u8, 1, 2], vec![b'a'; 3 * 1024 * 1024]] {
            std::fs::write(root.path().join("AGENTS.md"), bytes).unwrap();
            assert!(text(root.path()).is_empty());
        }
    }
}
