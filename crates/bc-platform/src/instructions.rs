//! AGT-34: `AGENTS.md` for Kilo Code when Better Code gives it an API key.
//!
//! With a key Kilo runs with `KILO_DISABLE_PROJECT_CONFIG`, so that a
//! repository cannot send the key elsewhere. That also hides the project's
//! instructions. They come back through `instructions` in the same inline
//! configuration as the key, and Kilo 7.8.32 trusts files named there: it
//! expands `{env:...}` and `{file:...}` in them, which would put the key or any
//! file of the user into the prompt. So Kilo never gets the path of a project
//! file, which could also change at any time. It gets a private copy in which
//! those references are plain text.
use crate::files::{DocumentRead, DocumentService, MAX_DOCUMENT_BYTES};
use anyhow::{Context, Result};
use std::{io::Write, path::Path};
use tempfile::TempPath;

/// Kilo reads the file again on every turn. The launcher owns the private
/// snapshot until the adapter exits. Only its path goes in the environment.
pub(crate) fn snapshot(directory: &Path) -> Result<Option<TempPath>> {
    let directory = directory.canonicalize()?;
    let root = directory
        .ancestors()
        .find(|folder| folder.join(".git").exists())
        .unwrap_or(&directory);
    let folders = directory
        .ancestors()
        .take_while(|folder| folder.starts_with(root));
    // Match Kilo's first filename across all ancestors, nearest folder first.
    let mut names = vec!["AGENTS.md"];
    if ![
        "KILO_DISABLE_CLAUDE_CODE",
        "KILO_DISABLE_CLAUDE_CODE_PROMPT",
    ]
    .iter()
    .any(|name| std::env::var_os(name).is_some())
    {
        names.push("CLAUDE.md");
    }
    names.push("CONTEXT.md");
    for name in names {
        let mut files = folders
            .clone()
            .map(|folder| folder.join(name))
            .filter(|file| file.is_file())
            .peekable();
        if files.peek().is_none() {
            continue;
        }
        let service = DocumentService::open(root)?;
        let mut copy = tempfile::Builder::new()
            .prefix("better-code-instructions-")
            .suffix(".md")
            .tempfile()?;
        // Bound the entire snapshot even in a deeply nested project.
        let mut remaining = MAX_DOCUMENT_BYTES as usize;
        for file in files {
            let Ok(text) = read(&service, root, &file) else {
                tracing::warn!(event = "agent.instructions_skipped");
                continue;
            };
            let source = file
                .strip_prefix(root)?
                .display()
                .to_string()
                .replace('\\', "/");
            let section = inert(&format!(
                "(Project instructions from `{source}`)\n\n{text}\n\n"
            ));
            if section.len() > remaining {
                tracing::warn!(event = "agent.instructions_limit");
                break;
            }
            copy.write_all(section.as_bytes())?;
            remaining -= section.len();
        }
        return Ok((remaining < MAX_DOCUMENT_BYTES as usize).then(|| copy.into_temp_path()));
    }
    Ok(None)
}

/// Kilo looks for exactly `{env:` and `{file:`.
fn inert(text: &str) -> String {
    text.replace("{env:", "{ env:").replace("{file:", "{ file:")
}

/// `AGENTS.md` is often a link to another file of the project. The service
/// opens the target without following links, so it cannot lead outside.
fn read(service: &DocumentService, root: &Path, file: &Path) -> Result<String> {
    let target = file.canonicalize()?;
    let target = target.strip_prefix(root)?;
    match service.read_document(target)? {
        DocumentRead::Text(document) => Some(document.text),
        DocumentRead::BinaryOrUnsupportedEncoding | DocumentRead::TooLarge => None,
    }
    .context("not a text document")
}

#[cfg(test)]
mod tests {
    use super::*;

    fn text(directory: &Path) -> String {
        snapshot(directory)
            .unwrap()
            .map(|path| std::fs::read_to_string(path).unwrap())
            .unwrap_or_default()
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
        let found = text(&app);
        assert!(found.contains("`crates/app/AGENTS.md`)\n\napp rules"));
        assert!(found.contains("`AGENTS.md`)\n\nroot rules"));
        assert!(found.find("app rules") < found.find("root rules"));
        assert!(!found.contains("outside"));
    }

    #[test]
    fn claude_md_is_read_only_without_agents_md() {
        let root = tempfile::tempdir().unwrap();
        assert!(snapshot(root.path()).unwrap().is_none());
        std::fs::write(root.path().join("CLAUDE.md"), "claude rules").unwrap();
        assert!(text(root.path()).contains("claude rules"));
        std::fs::write(root.path().join("AGENTS.md"), "agents rules").unwrap();
        let found = text(root.path());
        assert!(found.contains("agents rules") && !found.contains("claude rules"));
    }

    #[test]
    fn references_reach_kilo_as_plain_text_in_a_copy_removed_with_the_agent() {
        let root = tempfile::tempdir().unwrap();
        let file = root.path().join("AGENTS.md");
        std::fs::write(
            &file,
            "{env:KILO_CONFIG_CONTENT} ${env:HOME} {{file:~/.netrc}",
        )
        .unwrap();
        let copies = snapshot(root.path()).unwrap().unwrap();
        let path = copies.to_path_buf();
        assert!(!path.starts_with(root.path()));
        // Later changes of the project do not reach the running agent.
        std::fs::write(&file, "{env:LATER}").unwrap();
        let text = std::fs::read_to_string(&path).unwrap();
        assert!(text.contains("{ env:KILO_CONFIG_CONTENT} ${ env:HOME} {{ file:~/.netrc}"));
        drop(copies);
        assert!(!path.exists());
    }

    #[cfg(unix)]
    #[test]
    fn links_are_followed_only_inside_the_project() {
        use std::os::unix::fs::symlink;
        let outside = tempfile::tempdir().unwrap();
        std::fs::write(outside.path().join("private.txt"), "private").unwrap();
        let root = tempfile::tempdir().unwrap();
        std::fs::create_dir(root.path().join("docs")).unwrap();
        std::fs::write(root.path().join("docs/rules.md"), "shared rules").unwrap();
        let link = root.path().join("AGENTS.md");
        symlink("docs/rules.md", &link).unwrap();
        assert!(text(root.path()).contains("shared rules"));
        std::fs::remove_file(&link).unwrap();
        symlink(outside.path().join("private.txt"), &link).unwrap();
        assert!(text(root.path()).is_empty());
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
