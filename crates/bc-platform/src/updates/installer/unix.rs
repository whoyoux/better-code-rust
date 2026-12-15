//! A plain archive can also contain a .app. Require vpk's layout, binary,
//! platform channel and version before enabling installation or recovery.
use super::{private_folder, rejected};
use bc_engine::UpdateError;
use bc_i18n::platform as t;
use std::{
    fs,
    os::unix::fs::{DirBuilderExt, PermissionsExt},
    path::{Path, PathBuf},
};
use velopack::locator::VelopackLocatorConfig;

fn invalid() -> UpdateError {
    rejected(t::no_velopack())
}

fn executable(path: &Path) -> bool {
    fs::symlink_metadata(path).is_ok_and(|m| m.is_file() && m.permissions().mode() & 0o111 != 0)
}

pub(super) fn installation() -> Result<VelopackLocatorConfig, UpdateError> {
    let exe = std::env::current_exe().map_err(|_| invalid())?;
    #[cfg(target_os = "macos")]
    let layout = Layout::Bundle;
    #[cfg(target_os = "linux")]
    let layout = Layout::AppImage {
        file: std::env::var_os("APPIMAGE").ok_or_else(invalid)?.into(),
        mount: std::env::var_os("APPDIR").ok_or_else(invalid)?.into(),
    };
    let data = crate::data_dir().map_err(|_| invalid())?;
    locate(
        &exe,
        layout,
        &data,
        crate::updates::current_triple().ok_or_else(invalid)?,
        env!("CARGO_PKG_VERSION"),
    )
}

enum Layout {
    #[cfg(any(target_os = "macos", test))]
    Bundle,
    #[cfg(any(target_os = "linux", test))]
    AppImage { file: PathBuf, mount: PathBuf },
}

fn locate(
    exe: &Path,
    layout: Layout,
    data: &Path,
    channel: &str,
    version: &str,
) -> Result<VelopackLocatorConfig, UpdateError> {
    let bin = exe.parent().ok_or_else(invalid)?;
    if !exe.is_absolute() || exe != bin.join("better-code") {
        return Err(invalid());
    }
    let (root, updater, manifest, main) = match layout {
        #[cfg(any(target_os = "macos", test))]
        Layout::Bundle => {
            let root = bin.parent().and_then(Path::parent).ok_or_else(invalid)?;
            if root.extension().is_none_or(|e| e != "app") || bin != root.join("Contents/MacOS") {
                return Err(invalid());
            }
            // UpdateMac resolves the first .app/ component and prefers the
            // MacOS link. It must see the same bundle and metadata as us.
            if root
                .ancestors()
                .skip(1)
                .any(|p| p.extension().is_some_and(|e| e == "app"))
                || fs::read_link(bin.join("sq.version")).map_err(|_| invalid())?
                    != Path::new("../Resources/sq.version")
            {
                return Err(invalid());
            }
            let manifest = root.join("Contents/Resources/sq.version");
            (
                root.to_owned(),
                bin.join("UpdateMac"),
                manifest,
                "Contents/MacOS/better-code",
            )
        }
        #[cfg(any(target_os = "linux", test))]
        Layout::AppImage { file, mount } => {
            // APPIMAGE is the *file to replace*, never the mounted filesystem.
            // Inherited environment variables alone cannot identify this app.
            if !file.is_absolute() || !executable(&file) || bin != mount.join("usr/bin") {
                return Err(invalid());
            }
            use std::io::Read;
            let mut magic = [0; 11];
            fs::File::open(&file)
                .and_then(|mut f| f.read_exact(&mut magic))
                .map_err(|_| invalid())?;
            if !magic.starts_with(b"\x7fELF") || &magic[8..] != b"AI\x02" {
                return Err(invalid());
            }
            (
                file,
                bin.join("UpdateNix"),
                bin.join("sq.version"),
                "better-code",
            )
        }
    };
    if root.to_str().is_none()
        || !executable(&updater)
        || !fs::symlink_metadata(&manifest).is_ok_and(|m| m.is_file())
    {
        return Err(invalid());
    }
    let config = VelopackLocatorConfig {
        RootAppDir: root,
        UpdateExePath: updater,
        CurrentBinaryDir: bin.to_owned(),
        ManifestPath: manifest,
        // Never use Velopack's shared /var/tmp/velopack/<id>/packages on
        // Linux. Keep this scratch directory separate from signed recovery.
        PackagesDir: std::path::absolute(data)
            .map_err(|_| invalid())?
            .join("velopack"),
        IsPortable: true,
    };
    let app = config.load_manifest().map_err(|_| invalid())?;
    if app.id != bc_update::VELOPACK_PACK_ID
        || app.main_exe != main
        || app.channel != channel
        || app.version.to_string() != version
    {
        return Err(invalid());
    }
    Ok(config)
}

pub(super) fn prepare_cache(config: &VelopackLocatorConfig) -> Result<PathBuf, UpdateError> {
    let cache = &config.PackagesDir;
    fs::DirBuilder::new()
        .mode(0o700)
        .recursive(true)
        .create(cache)
        .map_err(|error| UpdateError::Storage(error.kind().to_string()))?;
    private_folder(cache)?;
    Ok(cache.clone())
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::os::unix::fs::symlink;

    fn stub(bin: &Path, updater: &str, manifest: &Path) -> PathBuf {
        fs::create_dir_all(bin).unwrap();
        fs::create_dir_all(manifest.parent().unwrap()).unwrap();
        let exe = bin.join("better-code");
        fs::write(&exe, "").unwrap();
        fs::write(bin.join(updater), "").unwrap();
        fs::set_permissions(bin.join(updater), fs::Permissions::from_mode(0o755)).unwrap();
        let main = if updater == "UpdateMac" {
            symlink("../Resources/sq.version", bin.join("sq.version")).unwrap();
            "Contents/MacOS/better-code"
        } else {
            "better-code"
        };
        fs::write(
            manifest,
            format!("<package><metadata><id>better-code</id><version>1.2.3</version><channel>test</channel><mainExe>{main}</mainExe></metadata></package>"),
        )
        .unwrap();
        exe
    }

    #[test]
    fn mac_bundle_requires_the_updater_and_matching_metadata() {
        let temp = tempfile::tempdir().unwrap();
        let data = temp.path().join("data");
        let root = temp.path().join("Better Code.app");
        let bin = root.join("Contents/MacOS");
        let manifest = root.join("Contents/Resources/sq.version");
        let exe = stub(&bin, "UpdateMac", &manifest);
        let config = locate(&exe, Layout::Bundle, &data, "test", "1.2.3").unwrap();
        assert_eq!(config.RootAppDir, root);
        assert!(locate(&exe, Layout::Bundle, &data, "other", "1.2.3").is_err());
        assert!(locate(&exe, Layout::Bundle, &data, "test", "1.2.4").is_err());
        let cache = prepare_cache(&config).unwrap();
        assert_eq!(cache, data.join("velopack"));
        fs::set_permissions(&cache, fs::Permissions::from_mode(0o755)).unwrap();
        assert!(prepare_cache(&config).is_err());
        fs::remove_dir(&cache).unwrap();
        symlink(temp.path(), &cache).unwrap();
        assert!(prepare_cache(&config).is_err());
        fs::remove_file(bin.join("sq.version")).unwrap();
        symlink(&manifest, bin.join("sq.version")).unwrap();
        assert!(locate(&exe, Layout::Bundle, &data, "test", "1.2.3").is_err());
        fs::remove_file(bin.join("sq.version")).unwrap();
        symlink("../Resources/sq.version", bin.join("sq.version")).unwrap();
        fs::remove_file(bin.join("UpdateMac")).unwrap();
        assert!(locate(&exe, Layout::Bundle, &data, "test", "1.2.3").is_err());
    }

    #[test]
    fn appimage_requires_its_own_mount_and_a_regular_type_two_image() {
        let temp = tempfile::tempdir().unwrap();
        let mount = temp.path().join(".mount");
        let bin = mount.join("usr/bin");
        let exe = stub(&bin, "UpdateNix", &bin.join("sq.version"));
        let file = temp.path().join("Better Code.AppImage");
        let check = |mount: &Path| {
            locate(
                &exe,
                Layout::AppImage {
                    file: file.clone(),
                    mount: mount.to_owned(),
                },
                temp.path(),
                "test",
                "1.2.3",
            )
        };
        fs::write(&file, b"\x7fELF\x02\x01\x01\0abc").unwrap();
        fs::set_permissions(&file, fs::Permissions::from_mode(0o755)).unwrap();
        assert!(check(&mount).is_err());
        fs::write(&file, b"\x7fELF\x02\x01\x01\0AI\x02").unwrap();
        assert_eq!(check(&mount).unwrap().RootAppDir, file);
        assert!(check(temp.path()).is_err());
        let other = temp.path().join("other");
        fs::rename(&file, &other).unwrap();
        symlink(other, &file).unwrap();
        assert!(check(&mount).is_err());
    }
}
