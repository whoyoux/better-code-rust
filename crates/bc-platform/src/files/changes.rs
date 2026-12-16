use super::*;
use anyhow::{Result, ensure};
use bc_engine::FileAction;

fn valid(name: &str) -> bool {
    let stem = name
        .split('.')
        .next()
        .unwrap_or_default()
        .trim_end()
        .to_ascii_uppercase();
    !name.is_empty()
        && !name.ends_with([' ', '.'])
        && !name.eq_ignore_ascii_case(".git")
        && !name
            .chars()
            .any(|c| c.is_control() || r#"<>:"/\|?*"#.contains(c))
        && !matches!(
            stem.as_str(),
            "CON" | "PRN" | "AUX" | "NUL" | "CONIN$" | "CONOUT$"
        )
        && !["COM", "LPT"].iter().any(|p| {
            stem.strip_prefix(p)
                .is_some_and(|s| s.chars().count() == 1 && "123456789¹²³".contains(s))
        })
}

impl DocumentService {
    pub(super) fn change(&self, root: &Path, path: &Path, action: FileAction) -> Result<()> {
        use FileAction::*;
        let path = workspace_relative(path)?;
        ensure!(
            !path.iter().any(|s| s.eq_ignore_ascii_case(".git")),
            "{}",
            t::invalid_entry()
        );
        if let CreateFile(name) | CreateFolder(name) = &action {
            ensure!(valid(name), "{}", t::invalid_entry());
            let dir = self.open_directory(&path)?;
            if matches!(action, CreateFolder(_)) {
                dir.create_dir(name)?;
            } else {
                dir.open_with(name, OpenOptions::new().write(true).create_new(true))?;
            }
            return Ok(());
        }
        let name = path.file_name().ok_or_else(|| not_regular_file(true))?;
        let dir = self.open_directory(path.parent().unwrap())?;
        let metadata = dir.symlink_metadata(name)?;
        ensure!(
            metadata.is_file() || metadata.is_dir(),
            "{}",
            t::unsafe_entry()
        );
        #[cfg(windows)]
        if metadata.is_dir() {
            self.open_directory(&path)?;
        } else {
            self.open_file(&path)?;
        }
        let absolute = root.join(&path);
        match action {
            Trash => {
                #[cfg(target_os = "macos")]
                {
                    use trash::macos::{DeleteMethod, TrashContextExtMacos};
                    let mut context = trash::TrashContext::new();
                    context.set_delete_method(DeleteMethod::NsFileManager);
                    context.delete(&absolute)?;
                }
                #[cfg(not(target_os = "macos"))]
                trash::delete(&absolute)?;
            }
            Rename(new) => {
                ensure!(valid(&new), "{}", t::invalid_entry());
                if name == new.as_str() {
                    return Ok(());
                }
                #[cfg(unix)]
                {
                    use rustix::fs::{RenameFlags, renameat_with};
                    renameat_with(&dir, name, &dir, new.as_str(), RenameFlags::NOREPLACE)
                        .map_err(io::Error::from)?;
                }
                #[cfg(windows)]
                winsafe::MoveFile(
                    absolute.to_str().ok_or_else(|| not_regular_file(false))?,
                    absolute
                        .with_file_name(new)
                        .to_str()
                        .ok_or_else(|| not_regular_file(false))?,
                )
                .map_err(|e| io::Error::other(e.to_string()))?;
            }
            Inspect => {}
            _ => unreachable!(),
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use FileAction::*;
    #[test]
    fn no_overwrite_and_case_rename() -> Result<()> {
        let temp = tempfile::tempdir()?;
        let root = temp.path();
        let service = DocumentService::open(root)?;
        let run = |p: &str, a| service.change(root, Path::new(p), a);
        run("", CreateFolder("docs".into()))?;
        run("docs", CreateFile("Łódź.rs".into()))?;
        std::fs::write(root.join("docs/other"), "safe")?;
        assert!(run("docs", CreateFile("other".into())).is_err());
        assert!(run("docs/Łódź.rs", Rename("other".into())).is_err());
        assert_eq!(std::fs::read(root.join("docs/other"))?, b"safe");
        run("docs/Łódź.rs", Rename("ŁÓDŹ.RS".into()))?;
        assert!(
            service
                .list_children(Path::new("docs"))?
                .iter()
                .any(|e| e.name == "ŁÓDŹ.RS")
        );
        for name in [
            "", "..", "../x", "a/b", "a\\b", "NUL.txt", "com¹.b", "lpt9", "a.", "x:stream", "a ",
            ".Git", "*",
        ] {
            assert!(run("", CreateFile(name.into())).is_err(), "{name}");
        }
        assert!(run("../", CreateFolder("x".into())).is_err());
        assert!(service.change(root, root, Inspect).is_err());
        Ok(())
    }
    #[cfg(unix)]
    #[test]
    fn links_and_read_only_folders() -> Result<()> {
        use std::os::unix::fs::{PermissionsExt, symlink};
        let temp = tempfile::tempdir()?;
        let root = temp.path();
        let other = tempfile::tempdir()?;
        symlink(other.path(), root.join("link"))?;
        let service = DocumentService::open(root)?;
        for action in [
            Inspect,
            Rename("new".into()),
            CreateFile("outside".into()),
            Trash,
        ] {
            assert!(service.change(root, Path::new("link"), action).is_err());
        }
        assert!(!other.path().join("outside").exists());
        std::fs::set_permissions(root, std::fs::Permissions::from_mode(0o555))?;
        let result = service.change(root, Path::new(""), CreateFile("blocked".into()));
        std::fs::set_permissions(root, std::fs::Permissions::from_mode(0o755))?;
        if !rustix::process::geteuid().is_root() {
            assert!(result.is_err());
        }
        Ok(())
    }
    #[cfg(windows)]
    #[test]
    fn locked_file_stays_in_place() -> Result<()> {
        use std::os::windows::fs::OpenOptionsExt;
        let temp = tempfile::tempdir()?;
        let root = temp.path();
        let _locked = std::fs::OpenOptions::new()
            .create_new(true)
            .write(true)
            .share_mode(0)
            .open(root.join("busy"))?;
        assert!(
            DocumentService::open(root)?
                .change(root, Path::new("busy"), Rename("new".into()))
                .is_err()
        );
        assert!(root.join("busy").exists());
        Ok(())
    }
}
