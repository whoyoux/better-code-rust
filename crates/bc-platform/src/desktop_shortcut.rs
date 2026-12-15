//! The shortcut on the Windows desktop (DSK-03o). Velopack puts one in the
//! Start menu only, so ours is a copy of it: the same target, icon and taskbar
//! identity. From then on Velopack 1.2.161 takes care of it like of its own.
//! It refreshes every shortcut on the desktop that leads to the installation
//! after an update and deletes it with the application (`shortcuts.rs` in its
//! repository). Recheck when upgrading vpk.
use anyhow::{Context as _, Result, ensure};
use bc_i18n::platform as t;
use std::{
    fs,
    io::{ErrorKind, Read as _, Write as _},
    path::{Path, PathBuf},
};

/// `--packTitle` of xtask with the extension of a shortcut.
const NAME: &str = "Better Code.lnk";
/// `--mainExe` of xtask.
const TARGET: &str = "better-code.exe";
/// A shortcut has about 2 KB.
const LIMIT: u64 = 64 * 1024;
/// The size of the header and the class of a shell link ([MS-SHLLINK] 2.1).
const HEADER: [u8; 20] = [
    0x4c, 0, 0, 0, 0x01, 0x14, 0x02, 0, 0, 0, 0, 0, 0xc0, 0, 0, 0, 0, 0, 0, 0x46,
];

pub struct DesktopShortcut {
    start_menu: PathBuf,
    desktop: PathBuf,
}

impl DesktopShortcut {
    /// `None` unless this is the copy the installer made on Windows.
    pub fn of_installation() -> Option<Self> {
        if !cfg!(windows) || crate::updates::installation() != bc_update::VELOPACK_INSTALLATION {
            return None;
        }
        Self::of_user()
    }

    /// Asks Windows for the folders: OneDrive often moves the desktop.
    pub fn of_user() -> Option<Self> {
        let programs = directories::BaseDirs::new()?
            .data_dir()
            .join("Microsoft/Windows/Start Menu/Programs");
        let user = directories::UserDirs::new()?;
        Some(Self::new(&programs, user.desktop_dir()?))
    }

    pub fn new(programs: &Path, desktop: &Path) -> Self {
        Self {
            start_menu: programs.join(NAME),
            desktop: desktop.join(NAME),
        }
    }

    /// Whether our shortcut is on the desktop now. The user may delete it there.
    pub fn exists(&self) -> bool {
        matches!(read(&self.desktop), Ok(Some(link)) if leads_to_us(&link))
    }

    pub fn add(&self) -> Result<()> {
        if self.exists() {
            return Ok(());
        }
        let link = read(&self.start_menu)?
            .filter(|link| leads_to_us(link))
            .context(t::no_start_menu_shortcut())?;
        let mut file = match fs::OpenOptions::new()
            .write(true)
            .create_new(true)
            .open(&self.desktop)
        {
            Err(error) if error.kind() == ErrorKind::AlreadyExists => {
                anyhow::bail!(t::desktop_name_taken(NAME))
            }
            file => file?,
        };
        let written = file.write_all(&link).and_then(|()| file.sync_all());
        drop(file);
        written.inspect_err(|_| {
            let _ = fs::remove_file(&self.desktop);
        })?;
        Ok(())
    }

    /// Leaves alone a file of the same name that is not ours.
    pub fn remove(&self) -> Result<()> {
        if self.exists() {
            fs::remove_file(&self.desktop)?;
        }
        Ok(())
    }
}

/// `None` when there is no such file.
fn read(path: &Path) -> Result<Option<Vec<u8>>> {
    match fs::symlink_metadata(path) {
        Err(error) if error.kind() == ErrorKind::NotFound => return Ok(None),
        meta => ensure!(meta?.is_file(), t::regular_file_expected()),
    }
    let mut bytes = Vec::new();
    fs::File::open(path)?
        .take(LIMIT + 1)
        .read_to_end(&mut bytes)?;
    ensure!(bytes.len() as u64 <= LIMIT, t::not_our_shortcut());
    Ok(Some(bytes))
}

/// The target of a link is in it as UTF-16, as in its icon, and often in the
/// code page of the system.
fn leads_to_us(link: &[u8]) -> bool {
    let wide: Vec<u8> = TARGET.encode_utf16().flat_map(u16::to_le_bytes).collect();
    let holds = |name: &[u8]| {
        link.windows(name.len())
            .any(|part| part.eq_ignore_ascii_case(name))
    };
    link.starts_with(&HEADER) && (holds(&wide) || holds(TARGET.as_bytes()))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn link(target: &str) -> Vec<u8> {
        let path = format!(r"C:\Users\Zażółć\AppData\Local\BetterCode\current\{target}");
        let mut bytes = HEADER.to_vec();
        bytes.extend([0; 56]);
        bytes.extend(path.encode_utf16().flat_map(u16::to_le_bytes));
        bytes
    }

    #[test]
    fn copies_the_start_menu_shortcut_and_removes_only_its_own() -> Result<()> {
        let dir = tempfile::tempdir()?;
        let (programs, desktop) = (dir.path().join("Programs"), dir.path().join("Pulpit"));
        fs::create_dir(&programs)?;
        fs::create_dir(&desktop)?;
        let shortcut = DesktopShortcut::new(&programs, &desktop);
        let on_desktop = desktop.join(NAME);

        // Without the original nothing appears on the desktop.
        assert!(shortcut.add().is_err());
        assert!(!on_desktop.exists() && !shortcut.exists());
        shortcut.remove()?;

        fs::write(programs.join(NAME), link("better-code.exe"))?;
        shortcut.add()?;
        assert!(shortcut.exists());
        assert_eq!(fs::read(&on_desktop)?, link("better-code.exe"));
        // Again: Velopack may have changed the copy meanwhile.
        fs::write(&on_desktop, link("Better-Code.exe"))?;
        shortcut.add()?;
        assert_eq!(fs::read(&on_desktop)?, link("Better-Code.exe"));
        shortcut.remove()?;
        assert!(!on_desktop.exists());

        for foreign in [link("other.exe"), b"better-code.exe".to_vec()] {
            fs::write(&on_desktop, &foreign)?;
            assert!(!shortcut.exists());
            assert!(shortcut.add().is_err());
            shortcut.remove()?;
            assert_eq!(fs::read(&on_desktop)?, foreign);
        }
        Ok(())
    }

    #[test]
    fn only_an_installation_on_windows_has_the_option() {
        // Tests never run from a Velopack installation.
        assert!(DesktopShortcut::of_installation().is_none());
    }
}
