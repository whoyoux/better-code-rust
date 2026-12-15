//! DSK-03d: hand a verified update to the system installer (§6.14).
//!
//! The folder `data/updates/<tag>/` holds what the source downloaded: the
//! signed manifest, its signature, the installer index and the package.
//! Before anything is handed over every file is read again from disk and
//! checked against the pinned keys, so a file changed after the download
//! blocks the installation. Nothing here uses the network.
use bc_engine::{ReadyUpdate, UpdateError};
use bc_i18n::platform as t;
use bc_update::{
    MANIFEST_NAME, Release, SIGNATURE_SUFFIX, Target, VerifiedManifest, verify_manifest,
    verify_velopack_index,
};
use semver::Version;
use std::{
    fs,
    io::{self, Read},
    path::{Path, PathBuf},
};

use super::{MANIFEST_LIMIT, SIGNATURE_LIMIT};

/// The largest `releases.{channel}.json` accepted. `vpk` writes about 300 bytes.
pub(super) const INDEX_LIMIT: usize = 1024 * 1024;

/// What the installer may use: checked from disk just now.
#[derive(Debug)]
pub(crate) struct Checked {
    pub folder: PathBuf,
    pub package: PathBuf,
    pub verified: VerifiedManifest,
    /// The Velopack channel from the index name.
    pub channel: String,
}

/// The pinned keys and this installation, as for the source.
#[derive(Clone)]
pub(crate) struct Expected {
    pub trusted_keys: Vec<[u8; 32]>,
    pub installed: Version,
    pub target: Target,
    /// `data/updates`. The ready folder must be `<directory>/<tag>`.
    pub directory: PathBuf,
}

fn rejected(detail: &str) -> UpdateError {
    UpdateError::Verification(detail.into())
}

/// A regular file (not a link) read with a size limit.
pub(super) fn read_file(path: &Path, limit: usize) -> Result<Vec<u8>, UpdateError> {
    let missing = || rejected(t::no_update_file());
    let meta = fs::symlink_metadata(path).map_err(|_| missing())?;
    if !meta.is_file() {
        return Err(missing());
    }
    let mut bytes = Vec::new();
    fs::File::open(path)
        .map_err(|_| missing())?
        .take(limit as u64 + 1)
        .read_to_end(&mut bytes)
        .map_err(|error| UpdateError::Storage(error.kind().to_string()))?;
    if bytes.len() > limit {
        return Err(rejected(t::update_file_too_large()));
    }
    Ok(bytes)
}

fn private_folder(folder: &Path) -> Result<(), UpdateError> {
    let meta = fs::symlink_metadata(folder).map_err(|_| rejected(t::no_update_folder()))?;
    if !meta.is_dir() {
        return Err(rejected(t::update_folder_not_regular()));
    }
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        if meta.permissions().mode() & 0o077 != 0 {
            return Err(rejected(t::update_folder_shared()));
        }
    }
    Ok(())
}

/// Verify the manifest, the signature, the index and the package of `ready`
/// again, exactly as the source did after downloading them.
pub(crate) fn check(ready: &ReadyUpdate, expected: &Expected) -> Result<Checked, UpdateError> {
    let tag = &ready.summary.tag;
    let folder = expected.directory.join(tag);
    if ready.package.parent() != Some(folder.as_path()) {
        return Err(rejected(t::package_outside()));
    }
    private_folder(&expected.directory)?;
    private_folder(&folder)?;
    let manifest = read_file(&folder.join(MANIFEST_NAME), MANIFEST_LIMIT)?;
    let signature = read_file(
        &folder.join(format!("{MANIFEST_NAME}{SIGNATURE_SUFFIX}")),
        SIGNATURE_LIMIT,
    )?;
    // GitHub's draft and pre-release flags were checked before the download.
    // The signed manifest binds the tag, the version and the stable channel.
    let verified = verify_manifest(
        &manifest,
        &signature,
        &expected.trusted_keys,
        Release {
            tag,
            draft: false,
            prerelease: false,
        },
        &expected.installed,
        &expected.target,
    )
    .map_err(|error| UpdateError::Verification(error.to_string()))?;
    if verified.version().to_string() != ready.summary.version {
        return Err(rejected(t::version_mismatch()));
    }
    let package = verified.package();
    if ready.package.file_name().and_then(|n| n.to_str()) != Some(package.name()) {
        return Err(rejected(t::package_mismatch()));
    }
    let index = verified
        .index()
        .ok_or_else(|| rejected(t::installation_without_index()))?;
    let index_bytes = read_file(&folder.join(index.name()), INDEX_LIMIT)?;
    let channel = verify_velopack_index(index, &index_bytes, package, verified.version())
        .map_err(|error| UpdateError::Verification(error.to_string()))?
        .to_owned();
    if channel != expected.target.triple {
        return Err(rejected(t::channel_mismatch()));
    }
    verify_package(&ready.package, &verified)?;
    Ok(Checked {
        folder,
        package: ready.package.clone(),
        verified,
        channel,
    })
}

/// Hash a package file on disk against the signed manifest.
pub(crate) fn verify_package(path: &Path, verified: &VerifiedManifest) -> Result<(), UpdateError> {
    let meta = fs::symlink_metadata(path).map_err(|_| rejected(t::no_package()))?;
    if !meta.is_file() {
        return Err(rejected(t::package_not_regular()));
    }
    let file = fs::File::open(path).map_err(|_| rejected(t::no_package()))?;
    let package = verified.package();
    package
        .verify_reader(package.name(), io::BufReader::new(file))
        .map_err(|error| UpdateError::Verification(error.to_string()))
}

/// Mirror Velopack 1.2.161's wait_exit_then_apply_updates, except for
/// --waitPid. Its SYNCHRONIZE-only handle cannot call GetExitCodeProcess.
/// --wait opens the direct parent with QUERY_LIMITED_INFORMATION as well
/// and checks creation times against PID reuse. Recheck when upgrading vpk.
#[cfg(any(windows, test))]
fn apply_command(
    updater: &Path,
    root: &Path,
    packages: &Path,
    package: &Path,
    restart: bool,
) -> std::process::Command {
    let mut command = std::process::Command::new(updater);
    command
        .current_dir(updater.parent().unwrap_or(root))
        .args(["apply", "--wait", "--package"])
        .arg(package)
        .arg("--root")
        .arg(root)
        .arg("--packageDir")
        .arg(packages);
    if !restart {
        command.args(["--silent", "--norestart"]);
    }
    command
}

#[cfg(any(target_os = "linux", target_os = "macos"))]
mod unix;

#[cfg(any(windows, target_os = "linux", target_os = "macos"))]
pub(crate) use velopack_installer::{VelopackInstaller, is_installed, run_hooks};

#[cfg(any(windows, target_os = "linux", target_os = "macos"))]
mod velopack_installer {
    use super::*;
    use bc_engine::updates::UpdateInstaller;
    #[cfg(windows)]
    use std::{os::windows::process::CommandExt, process::Stdio};
    #[cfg(windows)]
    use velopack::locator::{LocationContext, auto_locate_app_manifest};
    use velopack::{
        UpdateCheck, UpdateManager, UpdateOptions, locator::VelopackLocatorConfig,
        sources::FileSource,
    };

    fn installer_error(error: velopack::Error) -> UpdateError {
        match error {
            velopack::Error::ChecksumInvalid(..) | velopack::Error::SizeInvalid(..) => {
                rejected(t::installer_rejected())
            }
            other => UpdateError::Storage(t::installer_error(&other)),
        }
    }

    /// Velopack's start-up hooks (install, update, uninstall). They may exit
    /// the process, so this runs before GPUI. Updates are never applied here:
    /// only [`VelopackInstaller`] decides when, after checking the files.
    /// Says whether the installer started the application for the first time.
    pub(crate) fn run_hooks() -> bool {
        #[cfg(windows)]
        let app = velopack::VelopackApp::build();
        #[cfg(unix)]
        let app = {
            let Ok(config) = unix::installation() else {
                return false;
            };
            if unix::prepare_cache(&config).is_err() {
                return false;
            }
            velopack::VelopackApp::build().set_locator(config)
        };
        let mut first = false;
        app.set_auto_apply_on_startup(false)
            .on_first_run(|_| first = true)
            .run();
        first
    }

    /// Only a Velopack installation has the matching updater and metadata.
    pub(crate) fn is_installed() -> bool {
        #[cfg(windows)]
        {
            auto_locate_app_manifest(LocationContext::FromCurrentExe).is_ok()
        }
        #[cfg(unix)]
        {
            unix::installation().is_ok()
        }
    }

    pub(crate) struct VelopackInstaller {
        pub expected: Expected,
    }

    impl VelopackInstaller {
        pub(in crate::updates) fn hand_over(
            &self,
            checked: &Checked,
            restart: bool,
            rollback: bool,
        ) -> Result<(), UpdateError> {
            #[cfg(windows)]
            let config = None;
            #[cfg(unix)]
            let config = Some(unix::installation()?);
            self.apply_package(checked, restart, rollback, config)
        }

        pub(in crate::updates) fn apply_package(
            &self,
            checked: &Checked,
            restart: bool,
            rollback: bool,
            config: Option<VelopackLocatorConfig>,
        ) -> Result<(), UpdateError> {
            #[cfg(windows)]
            let locator = auto_locate_app_manifest(LocationContext::FromCurrentExe)
                .map_err(installer_error)?;
            #[cfg(windows)]
            let packages = locator.get_packages_dir();
            #[cfg(unix)]
            let packages = unix::prepare_cache(
                config
                    .as_ref()
                    .ok_or_else(|| rejected(t::no_installer_config()))?,
            )?;
            let options = UpdateOptions {
                AllowVersionDowngrade: rollback,
                ExplicitChannel: Some(checked.channel.clone()),
                MaximumDeltasBeforeFallback: -1,
            };
            // The verified folder is the only source. Velopack copies the
            // package into its own `packages` directory from there.
            let manager =
                UpdateManager::new(FileSource::new(&checked.folder), Some(options), config)
                    .map_err(installer_error)?;
            if manager.get_current_version() != self.expected.installed
                || manager.get_app_id() != bc_update::VELOPACK_PACK_ID
            {
                return Err(rejected(t::installation_changed()));
            }
            let info = match manager.check_for_updates().map_err(installer_error)? {
                UpdateCheck::UpdateAvailable(info) => info,
                _ => return Err(rejected(t::installer_blind())),
            };
            let package = checked.verified.package();
            let target = &info.TargetFullRelease;
            if target.PackageId != bc_update::VELOPACK_PACK_ID
                || target.FileName != package.name()
                || target.Version != checked.verified.version().to_string()
                || !info.DeltasToTarget.is_empty()
                || info.IsDowngrade != rollback
            {
                return Err(rejected(t::installer_other_package()));
            }
            // The updater applies the copy in `packages`. Check that copy too;
            // replace a stale or changed one once.
            let copy = packages.join(package.name());
            let mut attempts = 0;
            loop {
                manager
                    .download_updates(&info, None)
                    .map_err(installer_error)?;
                match verify_package(&copy, &checked.verified) {
                    Ok(()) => break,
                    Err(error) if attempts > 0 => return Err(error),
                    Err(_) => {
                        attempts += 1;
                        let _ = fs::remove_file(&copy);
                    }
                }
            }
            #[cfg(unix)]
            {
                manager
                    .wait_exit_then_apply_updates(target, !restart, restart, Vec::<String>::new())
                    .map_err(installer_error)
            }
            #[cfg(windows)]
            {
                const CREATE_NO_WINDOW: u32 = 0x0800_0000;
                apply_command(
                    &locator.get_update_path(),
                    &locator.get_root_dir(),
                    &locator.get_packages_dir(),
                    &copy,
                    restart,
                )
                .stdin(Stdio::null())
                .stdout(Stdio::null())
                .stderr(Stdio::null())
                .creation_flags(CREATE_NO_WINDOW)
                .spawn()
                .map(|_| ())
                .map_err(|error| installer_error(error.into()))
            }
        }
    }

    impl UpdateInstaller for VelopackInstaller {
        fn apply(&self, ready: &ReadyUpdate, restart: bool) -> Result<(), UpdateError> {
            let checked = check(ready, &self.expected)?;
            debug_assert_eq!(checked.package, ready.package);
            super::super::recovery::stage(&self.expected, checked.verified.version())
                .map_err(|e| UpdateError::Storage(e.to_string()))?;
            self.hand_over(&checked, restart, false)
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn updater_waits_for_its_parent_and_only_restarts_on_request() {
        let root = Path::new("Better Code");
        let updater = root.join("Update.exe");
        let packages = root.join("packages");
        let package = packages.join("verified.nupkg");
        for restart in [false, true] {
            let command = apply_command(&updater, root, &packages, &package, restart);
            assert_eq!(command.get_program(), updater.as_os_str());
            assert_eq!(command.get_current_dir(), Some(root));
            let mut expected = vec![
                "apply".as_ref(),
                "--wait".as_ref(),
                "--package".as_ref(),
                package.as_os_str(),
                "--root".as_ref(),
                root.as_os_str(),
                "--packageDir".as_ref(),
                packages.as_os_str(),
            ];
            if !restart {
                expected.extend(["--silent", "--norestart"].map(std::ffi::OsStr::new));
            }
            assert_eq!(command.get_args().collect::<Vec<_>>(), expected);
        }
    }
}
