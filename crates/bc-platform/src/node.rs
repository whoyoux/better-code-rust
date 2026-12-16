//! Finds the Node.js the user installed, for adapters that need it. Better
//! Code never installs one. Finder and Dock launches may omit user-installed
//! tools from PATH, and a running Windows program does not see the PATH an
//! installer has just changed, so the usual folders are searched, too.
use bc_engine::providers::{NODE_MAJOR, NodeCheck};
use std::{
    env::{join_paths, split_paths},
    ffi::{OsStr, OsString},
    path::{Path, PathBuf},
    process::Stdio,
};

const PROGRAM: &str = if cfg!(windows) { "node.exe" } else { "node" };

/// Node.js 22+ found on this machine.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Node {
    pub program: PathBuf,
    /// As `node --version` prints it, e.g. `v22.12.0`.
    pub version: String,
    /// PATH for child processes, when Node.js was found outside the inherited one.
    pub(crate) path: Option<OsString>,
}

impl Node {
    pub(crate) fn apply_path(&self, cmd: &mut tokio::process::Command) {
        if let Some(path) = &self.path {
            cmd.env("PATH", path);
        }
    }

    /// PATH for npm, whose start script runs the first `node` of PATH: this
    /// one, not an older one that was skipped.
    pub(crate) fn npm_path(&self) -> Option<OsString> {
        let path = self.path.clone().or_else(|| std::env::var_os("PATH"))?;
        let own = self.program.parent()?.to_path_buf();
        join_paths(std::iter::once(own).chain(split_paths(&path))).ok()
    }
}

/// Finds Node.js and checks its version (runs only `node --version`). An old
/// version does not hide a newer one in another folder.
pub fn find_node() -> Result<Node, NodeCheck> {
    let inherited = std::env::var_os("PATH").unwrap_or_default();
    let mut failure = NodeCheck::Missing;
    for dir in folders(&inherited, &usual_folders(), |file| {
        which::which(file).is_ok()
    }) {
        let program = dir.join(PROGRAM);
        let Some(version) = node_version(&program) else {
            continue;
        };
        if major(&version).is_some_and(|major| major >= NODE_MAJOR) {
            return Ok(Node {
                program,
                version,
                path: child_path(&inherited, &dir),
            });
        }
        if failure == NodeCheck::Missing {
            failure = NodeCheck::TooOld(version);
        }
    }
    Err(failure)
}

/// Folders with Node.js, the user's PATH first. Never the project directory,
/// and shell startup files are not read.
fn folders(
    inherited: &OsStr,
    usual: &[PathBuf],
    executable: impl Fn(&Path) -> bool,
) -> Vec<PathBuf> {
    let mut found: Vec<PathBuf> = Vec::new();
    for dir in split_paths(inherited).chain(usual.iter().cloned()) {
        if dir.is_absolute() && !found.contains(&dir) && executable(&dir.join(PROGRAM)) {
            found.push(dir);
        }
    }
    found
}

/// Some tools launched by the adapter use `#!/usr/bin/env node`. A folder
/// outside PATH goes last, so the user's own tools still win.
fn child_path(inherited: &OsStr, dir: &Path) -> Option<OsString> {
    let mut dirs: Vec<_> = split_paths(inherited).filter(|p| p.is_absolute()).collect();
    if dirs.iter().any(|known| known == dir) {
        // Only macOS, as before: a PATH without its relative entries.
        return cfg!(target_os = "macos")
            .then(|| join_paths(dirs).ok())
            .flatten();
    }
    dirs.push(dir.to_path_buf());
    join_paths(dirs).ok()
}

/// PATH with the usual folders at the end, for programs a Git hook may need.
pub(crate) fn wide_path() -> Option<OsString> {
    let inherited = std::env::var_os("PATH").unwrap_or_default();
    let mut dirs: Vec<_> = split_paths(&inherited).collect();
    for dir in usual_folders() {
        if !dirs.contains(&dir) && dir.is_dir() {
            dirs.push(dir);
        }
    }
    join_paths(dirs).ok()
}

#[cfg(target_os = "macos")]
fn usual_folders() -> Vec<PathBuf> {
    directories::BaseDirs::new().map_or_else(Vec::new, |base| mac_folders(base.home_dir()))
}

/// The official installer offers Program Files, or a folder of the user.
#[cfg(windows)]
fn usual_folders() -> Vec<PathBuf> {
    [
        ("ProgramFiles", "nodejs"),
        ("LOCALAPPDATA", r"Programs\nodejs"),
    ]
    .into_iter()
    .filter_map(|(root, folder)| Some(PathBuf::from(std::env::var_os(root)?).join(folder)))
    .collect()
}

#[cfg(not(any(windows, target_os = "macos")))]
fn usual_folders() -> Vec<PathBuf> {
    Vec::new()
}

#[cfg(any(target_os = "macos", test))]
fn mac_folders(home: &Path) -> Vec<PathBuf> {
    let mut folders = vec![
        home.join(".vite-plus/bin"),
        home.join(".volta/bin"),
        home.join(".nvm/current/bin"),
        PathBuf::from("/opt/homebrew/bin"),
        // The official installer from nodejs.org.
        PathBuf::from("/usr/local/bin"),
    ];
    // nvm does not create its "current" symlink by default.
    let mut nvm: Vec<_> = std::fs::read_dir(home.join(".nvm/versions/node"))
        .into_iter()
        .flatten()
        .flatten()
        .filter_map(|entry| {
            let version = version(entry.file_name().to_str()?)?;
            Some((version, entry.path().join("bin")))
        })
        .collect();
    nvm.sort_by_key(|(version, _)| std::cmp::Reverse(*version));
    folders.extend(nvm.into_iter().map(|(_, dir)| dir));
    folders
}

#[cfg(any(target_os = "macos", test))]
fn version(name: &str) -> Option<[u32; 3]> {
    let mut parts = name.strip_prefix('v')?.split('.');
    let mut numbers = [0; 3];
    for n in &mut numbers {
        *n = parts.next()?.parse().ok()?;
    }
    (parts.next().is_none() && numbers[0] >= NODE_MAJOR).then_some(numbers)
}

fn major(version: &str) -> Option<u32> {
    version
        .trim()
        .strip_prefix('v')?
        .split('.')
        .next()?
        .parse()
        .ok()
}

fn node_version(program: &Path) -> Option<String> {
    let mut command = std::process::Command::new(program);
    command
        .arg("--version")
        .stdin(Stdio::null())
        .stderr(Stdio::null());
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        command.creation_flags(crate::providers::CREATE_NO_WINDOW);
    }
    let output = command.output().ok()?;
    let version = String::from_utf8(output.stdout).ok()?.trim().to_owned();
    (output.status.success() && major(&version).is_some()).then_some(version)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn home() -> PathBuf {
        std::env::temp_dir().join("Better Code Test")
    }

    #[test]
    fn versions_compare_by_major() {
        assert_eq!(major("v22.12.0"), Some(22));
        assert_eq!(major("v8.1.0\n"), Some(8));
        assert_eq!(major("22.1.0"), None);
    }

    #[test]
    fn finder_finds_vite_plus_and_exposes_it_to_subprocesses() {
        let system = home().join("system/bin");
        let vite = home().join(".vite-plus/bin");
        let inherited = join_paths([&system]).unwrap();
        let found = folders(&inherited, &mac_folders(&home()), |p| {
            p == vite.join(PROGRAM)
        });
        assert_eq!(found, std::slice::from_ref(&vite));
        let path = child_path(&inherited, &vite).unwrap();
        assert_eq!(split_paths(&path).collect::<Vec<_>>(), [system, vite]);
    }

    #[test]
    fn the_path_comes_first_and_relative_entries_are_ignored() {
        let bin = home().join("custom/bin");
        let usual = home().join("usual");
        let inherited = join_paths([Path::new("."), Path::new("tools"), &bin, &bin]).unwrap();
        // The usual folder stays a candidate: the first one may be too old.
        assert_eq!(
            folders(&inherited, std::slice::from_ref(&usual), |_| true),
            [bin, usual]
        );
    }

    #[test]
    fn npm_runs_the_chosen_node_before_an_older_one() {
        let (old, new) = (home().join("old"), home().join("new"));
        let node = Node {
            program: new.join(PROGRAM),
            version: "v24.0.0".into(),
            path: child_path(&join_paths([&old]).unwrap(), &new),
        };
        let path = node.npm_path().unwrap();
        assert_eq!(split_paths(&path).next(), Some(new));
    }

    #[test]
    fn nvm_compares_supported_versions_numerically() {
        assert!(version("v22.10.0") > version("v22.9.9"));
        assert_eq!(version("v20.12.0"), None);
        assert_eq!(version("v22.10.1.tmp"), None);
    }
}
