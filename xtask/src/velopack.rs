//! The Velopack package next to the archive (DSK-03d, §6.14).
//!
//! `vpk pack` turns the staged folder into a full package
//! (`better-code-VERSION-TRIPLE-full.nupkg`), its index
//! (`releases.TRIPLE.json`) and a per-user `Setup.exe`. The channel is the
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

fn vpk() -> OsString {
    std::env::var_os("VPK").unwrap_or_else(|| "vpk".into())
}

/// The arguments of `vpk pack` for one staged folder.
pub fn pack_args(
    root: &Path,
    folder: &Path,
    out: &Path,
    version: &str,
    triple: &str,
) -> Vec<OsString> {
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
        "better-code.exe",
        "--channel",
        triple,
        // M1 ships full packages only (§6.14).
        "--delta",
        "None",
        "--noPortable",
        "--shortcuts",
        "StartMenuRoot",
    ]
    .map(OsString::from)
    .into();
    for (flag, path) in [
        ("--packDir", folder.to_owned()),
        ("--outputDir", out.to_owned()),
        ("--icon", root.join("crates/bc-app/assets/better-code.ico")),
    ] {
        args.push(flag.into());
        args.push(path.into());
    }
    args
}

/// Run `vpk pack` and publish its three files with checksums into `dist`.
pub fn pack(root: &Path, folder: &Path, dist: &Path, version: &str, triple: &str) -> Result<()> {
    ensure!(
        cfg!(windows),
        "Velopack packages are built only on Windows until M0d is tried on macOS and Linux"
    );
    // Update.exe comes from vpk and must match the velopack crate.
    let help = Command::new(vpk())
        .args(["--skip-updates", "-h"])
        .output()
        .context("Cannot run vpk. Install it or set VPK to its path")?;
    ensure!(
        String::from_utf8_lossy(&help.stdout).contains(&format!("Velopack CLI {VPK_VERSION},")),
        "vpk {VPK_VERSION} is required: dotnet tool install vpk --version {VPK_VERSION} --tool-path DIR"
    );
    let out = tempfile::tempdir_in(dist)?;
    let status = Command::new(vpk())
        .args(pack_args(root, folder, out.path(), version, triple))
        .status()
        .context("Cannot run vpk. Install it or set VPK to its path")?;
    ensure!(status.success(), "vpk pack failed ({status})");
    for file in collect(out.path(), version, triple)? {
        crate::publish(&file, dist)?;
    }
    Ok(())
}

fn sha256(path: &Path) -> Result<(u64, String)> {
    let mut digest = Sha256::new();
    let size = io::copy(&mut File::open(path)?, &mut digest)?;
    Ok((size, format!("{:x}", digest.finalize())))
}

/// The files of `vpk pack` that are published, after checking that the
/// index lists exactly the package it built.
pub fn collect(out: &Path, version: &str, triple: &str) -> Result<Vec<PathBuf>> {
    let index = out.join(index_name(triple));
    let package = out.join(package_name(version, triple));
    let setup = out.join(setup_name(triple));
    for path in [&index, &package, &setup] {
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
    let (size, hash) = sha256(&package)?;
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
    Ok(vec![package, index, setup])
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
        fs::write(&package, format!("nupkg {triple}")).unwrap();
        fs::write(out.join(setup_name(triple)), b"setup").unwrap();
        fs::write(out.join(format!("RELEASES-{triple}")), b"legacy").unwrap();
        let (size, hash) = sha256(&package).unwrap();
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
