//! The Velopack package next to the archive (DSK-03d/g, §6.14).
//!
//! `vpk pack` turns the staged folder into a full package
//! (`better-code-VERSION-TRIPLE-full.nupkg`), its index
//! (`releases.TRIPLE.json`) and a Windows installer or Linux AppImage. The channel is the
//! Rust target triple, so every platform has its own file names. `vpk` comes
//! from `VPK` or `PATH`, e.g. `dotnet tool install vpk --version 1.2.161
//! --tool-path DIR`, which needs no administrator rights.
use anyhow::{Context, Result, ensure};
use bc_update::VELOPACK_PACK_ID;
use serde_json::Value;
use sha2::{Digest, Sha256};
use std::{
    ffi::OsString,
    fs::{self, File},
    io,
    path::{Path, PathBuf},
    process::Command,
};

/// The `vpk` release the `velopack` crate in bc-platform is tested with.
pub const VPK_VERSION: &str = "1.2.161";

pub fn index_name(triple: &str) -> String {
    format!("releases.{triple}.json")
}

pub fn package_name(version: &str, triple: &str) -> String {
    format!("{VELOPACK_PACK_ID}-{version}-{triple}-full.nupkg")
}

pub fn setup_name(triple: &str) -> String {
    format!("{VELOPACK_PACK_ID}-{triple}-Setup.exe")
}

fn vpk() -> Command {
    let path = std::env::var_os("VPK").unwrap_or_else(|| "vpk".into());
    let mut cmd = crate::macos::command(&path);
    cmd.env_remove(crate::update::KEY_ENV);
    cmd
}

fn installer_name(triple: &str) -> Option<String> {
    if triple.ends_with("-apple-darwin") {
        None
    } else if triple.contains("-linux-") {
        Some(format!("{VELOPACK_PACK_ID}-{triple}.AppImage"))
    } else {
        Some(setup_name(triple))
    }
}

/// The arguments of `vpk pack` for one staged folder.
pub fn pack_args(
    root: &Path,
    folder: &Path,
    out: &Path,
    version: &str,
    triple: &str,
) -> Vec<OsString> {
    let mac = triple.ends_with("-apple-darwin");
    let linux = triple.contains("-linux-");
    let mut args: Vec<OsString> = [
        "--skip-updates",
        "pack",
        "--packId",
        VELOPACK_PACK_ID,
        "--packVersion",
        version,
        "--packTitle",
        "Better Code",
        "--packAuthors",
        "Better Code",
        "--mainExe",
        if mac || linux {
            "better-code"
        } else {
            "better-code.exe"
        },
        "--channel",
        triple,
        // M1 ships full packages only (§6.14).
        "--delta",
        "None",
    ]
    .map(OsString::from)
    .into();
    if mac {
        // Keep the existing notarized ZIP as the installation medium.
        args.push("--noInst".into());
    } else if linux {
        args.push("--icon".into());
        args.push(root.join("crates/bc-ui/src/brand-icon.png").into());
    } else {
        args.extend(["--noPortable", "--shortcuts", "StartMenuRoot", "--icon"].map(OsString::from));
        args.push(root.join("crates/bc-app/assets/better-code.ico").into());
    }
    for (flag, path) in [("--packDir", folder), ("--outputDir", out)] {
        args.push(flag.into());
        args.push(path.into());
    }
    args
}

/// Run `vpk pack` and publish its three files with checksums into `dist`.
pub fn pack(root: &Path, folder: &Path, dist: &Path, version: &str, triple: &str) -> Result<()> {
    let out = tempfile::tempdir_in(dist)?;
    run_pack(root, folder, out.path(), version, triple)?;
    for file in collect(out.path(), version, triple)? {
        crate::publish(&file, dist)?;
    }
    Ok(())
}

pub fn run_pack(root: &Path, folder: &Path, out: &Path, version: &str, triple: &str) -> Result<()> {
    // The updater comes from vpk and must match the velopack crate.
    let help = vpk()
        .args(["--skip-updates", "-h"])
        .output()
        .context("Cannot run vpk. Install it or set VPK to its path")?;
    ensure!(
        String::from_utf8_lossy(&help.stdout).contains(&format!("Velopack CLI {VPK_VERSION},")),
        "vpk {VPK_VERSION} is required: dotnet tool install vpk --version {VPK_VERSION} --tool-path DIR\n{}",
        String::from_utf8_lossy(&help.stderr).trim()
    );
    let status = vpk()
        .args(pack_args(root, folder, out, version, triple))
        .status()
        .context("Cannot run vpk. Install it or set VPK to its path")?;
    ensure!(status.success(), "vpk pack failed ({status})");
    Ok(())
}

fn sha256(mut input: impl io::Read) -> Result<(u64, String)> {
    let mut digest = Sha256::new();
    let size = io::copy(&mut input, &mut digest)?;
    Ok((size, format!("{:x}", digest.finalize())))
}

/// The files of `vpk pack` that are published, after checking that the
/// index lists exactly the package it built.
pub fn collect(out: &Path, version: &str, triple: &str) -> Result<Vec<PathBuf>> {
    let index = out.join(index_name(triple));
    let package = out.join(package_name(version, triple));
    let installer = installer_name(triple).map(|name| out.join(name));
    for path in [&package, &index].into_iter().chain(&installer) {
        ensure!(path.is_file(), "vpk did not create {}", path.display());
    }
    let feed: Value = serde_json::from_slice(&fs::read(&index)?)
        .with_context(|| format!("{} is not JSON", index.display()))?;
    let assets = feed["Assets"].as_array().context("Missing Assets")?;
    ensure!(
        assets.len() == 1,
        "{} must list one package, found {}",
        index.display(),
        assets.len()
    );
    let asset = &assets[0];
    let (size, hash) = sha256(File::open(&package)?)?;
    ensure!(
        asset["Type"] == "Full"
            && asset["Version"] == version
            && asset["PackageId"] == VELOPACK_PACK_ID
            && asset["FileName"].as_str() == package.file_name().and_then(|n| n.to_str())
            && asset["Size"] == size
            && asset["SHA256"]
                .as_str()
                .is_some_and(|h| h.eq_ignore_ascii_case(&hash)),
        "{} does not describe {}",
        index.display(),
        package.display()
    );
    if let Some(image) = installer
        .as_ref()
        .filter(|p| p.extension().is_some_and(|ext| ext == "AppImage"))
    {
        // The stand-alone image and the image delivered via updates must
        // contain the exact same application.
        let mut zip = zip::ZipArchive::new(File::open(&package)?)?;
        let embedded = zip.by_name(&format!("lib/app/{VELOPACK_PACK_ID}.AppImage"))?;
        ensure!(
            sha256(File::open(image)?)? == sha256(embedded)?,
            "AppImage does not match the Velopack package"
        );
    }
    let mut files = vec![package, index];
    files.extend(installer);
    Ok(files)
}

#[cfg(test)]
pub use tests::fake_output;

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    /// What `vpk pack` writes, with `index` produced by `edit`.
    pub fn fake_output(out: &Path, version: &str, triple: &str, edit: impl FnOnce(&mut Value)) {
        let package = out.join(package_name(version, triple));
        if triple.contains("-linux-") {
            use std::io::Write;
            let mut writer = zip::ZipWriter::new(File::create(&package).unwrap());
            writer
                .start_file(
                    "lib/app/better-code.AppImage",
                    zip::write::SimpleFileOptions::default(),
                )
                .unwrap();
            writer.write_all(b"setup").unwrap();
            writer.finish().unwrap();
        } else {
            fs::write(&package, format!("nupkg {triple}")).unwrap();
        }
        if let Some(name) = installer_name(triple) {
            fs::write(out.join(name), b"setup").unwrap();
        }
        fs::write(out.join(format!("RELEASES-{triple}")), b"legacy").unwrap();
        let (size, hash) = sha256(File::open(&package).unwrap()).unwrap();
        let mut feed = json!({"Assets": [{
            "PackageId": VELOPACK_PACK_ID,
            "Version": version,
            "Type": "Full",
            "FileName": package.file_name().unwrap().to_str().unwrap(),
            "SHA1": "",
            "SHA256": hash.to_uppercase(),
            "Size": size,
        }]});
        edit(&mut feed);
        fs::write(out.join(index_name(triple)), feed.to_string()).unwrap();
    }

    const TRIPLE: &str = "x86_64-pc-windows-msvc";

    #[test]
    fn collects_the_package_index_and_setup_only() -> Result<()> {
        let out = tempfile::tempdir()?;
        fake_output(out.path(), "1.4.0", TRIPLE, |_| {});
        let files = collect(out.path(), "1.4.0", TRIPLE)?;
        let names: Vec<_> = files
            .iter()
            .map(|f| f.file_name().unwrap().to_string_lossy().into_owned())
            .collect();
        assert_eq!(
            names,
            [
                "better-code-1.4.0-x86_64-pc-windows-msvc-full.nupkg",
                "releases.x86_64-pc-windows-msvc.json",
                "better-code-x86_64-pc-windows-msvc-Setup.exe",
            ]
        );
        Ok(())
    }

    #[test]
    fn macos_uses_the_signed_zip_and_linux_requires_an_appimage() -> Result<()> {
        for (triple, mac) in [
            ("aarch64-apple-darwin", true),
            ("x86_64-unknown-linux-gnu", false),
        ] {
            let out = tempfile::tempdir()?;
            let dir = out.path();
            let args = pack_args(dir, dir, dir, "1.4.0", triple);
            assert!(args.windows(2).any(|a| a == ["--mainExe", "better-code"]));
            assert!(args.windows(2).any(|a| a == ["--channel", triple]));
            assert_eq!(args.iter().any(|a| a == "--noInst"), mac);
            assert!(
                !args
                    .iter()
                    .any(|a| a == "--noPortable" || a == "--shortcuts")
            );
            fake_output(dir, "1.4.0", triple, |_| {});
            let files = collect(dir, "1.4.0", triple)?;
            if mac {
                assert_eq!(files.len(), 2);
            } else {
                assert!(files[2].ends_with("better-code-x86_64-unknown-linux-gnu.AppImage"));
                fs::write(&files[2], b"different")?;
                assert!(collect(dir, "1.4.0", triple).is_err());
                fs::remove_file(&files[2])?;
                assert!(collect(dir, "1.4.0", triple).is_err());
            }
        }
        Ok(())
    }

    #[test]
    fn refuses_an_index_that_lists_anything_else() {
        let edits: [fn(&mut Value); 5] = [
            |f| f["Assets"][0]["Version"] = "1.4.1".into(),
            |f| f["Assets"][0]["Type"] = "Delta".into(),
            |f| f["Assets"][0]["SHA256"] = "00".into(),
            |f| f["Assets"][0]["PackageId"] = "BetterCode".into(),
            |f| {
                let copy = f["Assets"][0].clone();
                f["Assets"].as_array_mut().unwrap().push(copy);
            },
        ];
        for edit in edits {
            let out = tempfile::tempdir().unwrap();
            fake_output(out.path(), "1.4.0", TRIPLE, edit);
            assert!(collect(out.path(), "1.4.0", TRIPLE).is_err());
        }
        let out = tempfile::tempdir().unwrap();
        fake_output(out.path(), "1.4.0", TRIPLE, |_| {});
        fs::remove_file(out.path().join(setup_name(TRIPLE))).unwrap();
        assert!(collect(out.path(), "1.4.0", TRIPLE).is_err());
    }

    #[test]
    fn pack_arguments_use_the_triple_as_channel_and_full_packages_only() {
        let args = pack_args(
            Path::new("repo"),
            Path::new("stage"),
            Path::new("out"),
            "1.4.0",
            TRIPLE,
        );
        let args: Vec<_> = args.iter().map(|a| a.to_string_lossy()).collect();
        let value = |flag: &str| {
            let at = args.iter().position(|a| a == flag).unwrap();
            args[at + 1].to_string()
        };
        assert_eq!(value("--packId"), "better-code");
        assert_eq!(value("--channel"), TRIPLE);
        assert_eq!(value("--delta"), "None");
        assert_eq!(value("--mainExe"), "better-code.exe");
        assert!(args.iter().any(|a| a == "--noPortable"));
        assert!(args.iter().any(|a| a == "--skip-updates"));
    }
}
