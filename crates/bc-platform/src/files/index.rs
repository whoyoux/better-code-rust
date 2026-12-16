//! Every file of a project, to name one in a message (CMP-13).
use anyhow::Result;
use ignore::WalkBuilder;
use std::path::Path;

/// More than anybody searches by name; keeps a home folder opened by mistake
/// from filling the memory.
const LIMIT: usize = 200_000;

/// Paths relative to `root`, separated by `/`, without what Git ignores and
/// without links, which can lead out of the project.
pub(crate) fn files(root: &Path) -> Result<Vec<String>> {
    if !root.exists() {
        return Ok(Vec::new());
    }
    let walk = WalkBuilder::new(root)
        .hidden(false)
        .follow_links(false)
        // Also in a folder that is not a repository yet.
        .require_git(false)
        .filter_entry(|entry| entry.file_name() != ".git")
        .build();
    let files = walk
        // A folder that cannot be read hides only itself.
        .filter_map(Result::ok)
        .filter(|entry| entry.file_type().is_some_and(|kind| kind.is_file()))
        .filter_map(|entry| {
            let path = entry.path().strip_prefix(root).ok()?;
            let parts: Option<Vec<_>> = path.iter().map(|part| part.to_str()).collect();
            Some(parts?.join("/"))
        })
        .take(LIMIT);
    Ok(files.collect())
}

#[cfg(test)]
mod tests {
    use super::files;

    #[test]
    fn ignored_files_links_and_git_itself_are_left_out() {
        let dir = tempfile::tempdir().unwrap();
        let outside = tempfile::tempdir().unwrap();
        std::fs::write(outside.path().join("secret.txt"), "x").unwrap();
        let write = |path: &str, text: &str| {
            let path = dir.path().join(path);
            std::fs::create_dir_all(path.parent().unwrap()).unwrap();
            std::fs::write(path, text).unwrap();
        };
        write(".gitignore", "target/\n*.log\n");
        write(".git/HEAD", "x");
        write("target/a.rs", "x");
        write("build.log", "x");
        write("src/zażółć gęślą.rs", "x");
        write(".github/ci.yml", "x");
        #[cfg(unix)]
        std::os::unix::fs::symlink(outside.path(), dir.path().join("link")).unwrap();
        #[cfg(unix)]
        std::os::unix::fs::symlink(
            outside.path().join("secret.txt"),
            dir.path().join("secret.txt"),
        )
        .unwrap();
        let mut found = files(dir.path()).unwrap();
        found.sort();
        let expected = [".github/ci.yml", ".gitignore", "src/zażółć gęślą.rs"];
        assert_eq!(found, expected);
        assert!(files(&dir.path().join("none")).unwrap().is_empty());
    }
}
