//! Finder and Dock launches may omit user-installed tools from PATH.
use anyhow::{Context, Result};
use std::{
    env::{join_paths, split_paths},
    ffi::{OsStr, OsString},
    path::{Path, PathBuf},
};

/// Keep the user's PATH preference. Never search the project directory or
/// source shell startup files. Only the adapter process inherits the new PATH.
pub(super) fn resolve(
    home: &Path,
    inherited: &OsStr,
    executable: impl Fn(&Path) -> bool,
) -> Result<(PathBuf, OsString)> {
    let mut dirs: Vec<_> = split_paths(inherited).filter(|p| p.is_absolute()).collect();
    let has_node = |dir: &PathBuf| dir.is_absolute() && executable(&dir.join("node"));
    if let Some(dir) = dirs.iter().find(|dir| has_node(dir)) {
        return Ok((dir.join("node"), join_paths(dirs)?));
    }

    let fallback = [
        home.join(".vite-plus/bin"),
        home.join(".volta/bin"),
        home.join(".nvm/current/bin"),
        PathBuf::from("/opt/homebrew/bin"),
        PathBuf::from("/usr/local/bin"),
    ]
    .into_iter()
    .find(has_node)
    .or_else(|| {
        // nvm does not create its "current" symlink by default.
        std::fs::read_dir(home.join(".nvm/versions/node"))
            .ok()?
            .flatten()
            .filter_map(|entry| {
                let version = version(entry.file_name().to_str()?)?;
                let bin = entry.path().join("bin");
                has_node(&bin).then_some((version, bin))
            })
            .max_by_key(|(version, _)| *version)
            .map(|(_, dir)| dir)
    })
    .context("Nie znaleziono Node.js. Zainstaluj Node.js 22+ lub uruchom Better Code z terminala z dostępnym poleceniem node.")?;
    let node = fallback.join("node");
    // Some tools launched by the adapter use #!/usr/bin/env node.
    dirs.push(fallback);
    Ok((node, join_paths(dirs)?))
}

fn version(name: &str) -> Option<[u32; 3]> {
    let mut parts = name.strip_prefix('v')?.split('.');
    let mut numbers = [0; 3];
    for n in &mut numbers {
        *n = parts.next()?.parse().ok()?;
    }
    (parts.next().is_none() && numbers[0] >= 22).then_some(numbers)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn finder_finds_vite_plus_and_exposes_it_to_subprocesses() {
        let home = std::env::temp_dir().join("Better Code Test");
        let system = home.join("system/bin");
        let vite = home.join(".vite-plus/bin");
        let inherited = join_paths([&system]).unwrap();
        let (node, path) = resolve(&home, &inherited, |p| p == vite.join("node")).unwrap();
        assert_eq!(node, vite.join("node"));
        assert_eq!(split_paths(&path).collect::<Vec<_>>(), [system, vite]);
    }

    #[test]
    fn explicit_path_wins_and_relative_entries_are_ignored() {
        let home = std::env::temp_dir().join("Better Code Test");
        let bin = home.join("custom/bin");
        let inherited = join_paths([Path::new("."), Path::new("tools"), &bin]).unwrap();
        let (node, path) = resolve(&home, &inherited, |_| true).unwrap();
        assert_eq!(node, bin.join("node"));
        assert_eq!(split_paths(&path).collect::<Vec<_>>(), [bin]);
    }

    #[test]
    fn nvm_compares_supported_versions_numerically() {
        assert!(version("v22.10.0") > version("v22.9.9"));
        assert_eq!(version("v20.12.0"), None);
        assert_eq!(version("v22.10.1.tmp"), None);
    }
}
