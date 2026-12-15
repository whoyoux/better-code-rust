//! vpk adds UpdateMac and sq.version before signing. Keep its NuGet metadata
//! and symlink encoding, but publish only the signed and stapled app contents.
//! The signing step never runs vpk or passes it access to the keychain.
use super::{APP, Mode, Runner, command, execute, verify_distribution};
use crate::velopack::{collect, index_name, package_name, run_pack};
use anyhow::{Context, Result, ensure};
use ring::digest::{self, SHA1_FOR_LEGACY_USE_ONLY, SHA256};
use std::fs::{self, File};
use std::io::{self, Read};
use std::path::{Path, PathBuf};
use zip::{ZipArchive, ZipWriter, write::SimpleFileOptions};

pub(super) const UPDATER: &str = "Contents/MacOS/UpdateMac";
const MAIN: &str = "Contents/MacOS/better-code";

fn staging(folder: &Path) -> PathBuf {
    folder.with_added_extension("velopack")
}

pub fn prepare_velopack(root: &Path, folder: &Path, version: &str, triple: &str) -> Result<()> {
    let out = staging(folder);
    fs::create_dir(&out)?;
    let app = folder.join(APP);
    // An update contains only the app, without the ZIP's adjacent files.
    for license in [
        "LICENSE-Inter.txt",
        "LICENSE-Syntaxes.txt",
        "LICENSE-Themes.txt",
    ] {
        fs::copy(
            folder.join(license),
            app.join("Contents/Resources").join(license),
        )?;
    }
    run_pack(root, &app, &out, version, triple)?;
    collect(&out, version, triple)?;
    execute(
        command("ditto")
            .args(["-x", "-k"])
            .arg(out.join(format!("better-code-{triple}-Portable.zip")))
            .arg(folder),
    )?;
    check_layout(&app)
}

pub(super) fn check_layout(app: &Path) -> Result<()> {
    ensure!(
        app.join(UPDATER).symlink_metadata()?.is_file()
            && app.join(MAIN).symlink_metadata()?.is_file()
            && app
                .join("Contents/Resources/sq.version")
                .symlink_metadata()?
                .is_file()
            && fs::read_link(app.join("Contents/MacOS/sq.version"))?
                == Path::new("../Resources/sq.version"),
        "Incomplete Velopack application"
    );
    Ok(())
}

pub(super) fn enabled(folder: &Path) -> Result<bool> {
    let app = folder.join(APP);
    if staging(folder).try_exists()? {
        check_layout(&app)?;
        Ok(true)
    } else {
        ensure!(
            !app.join(UPDATER).try_exists()?,
            "Missing Velopack staging directory"
        );
        Ok(false)
    }
}

fn repack(source: &Path, dest: &Path, app: &Path) -> Result<()> {
    let mut original = ZipArchive::new(File::open(source)?)?;
    let mut writer = ZipWriter::new(File::create_new(dest)?);
    let add = |writer: &mut ZipWriter<File>, path: &str, mode| -> Result<()> {
        writer.start_file(
            format!("lib/app/{path}"),
            SimpleFileOptions::default().unix_permissions(mode),
        )?;
        io::copy(&mut File::open(app.join(path))?, writer)?;
        Ok(())
    };
    for i in 0..original.len() {
        let entry = original.by_index(i)?;
        match entry.name().strip_prefix("lib/app/") {
            Some(MAIN | UPDATER) => (),
            _ => writer.raw_copy_file(entry)?,
        }
    }
    add(&mut writer, MAIN, 0o755)?;
    add(&mut writer, UPDATER, 0o755)?;
    add(&mut writer, "Contents/_CodeSignature/CodeResources", 0o644)?;
    // stapler stores the notarization ticket outside _CodeSignature.
    if app.join("Contents/CodeResources").try_exists()? {
        add(&mut writer, "Contents/CodeResources", 0o644)?;
    }
    writer.finish()?;
    Ok(())
}

fn refresh_index(source: &Path, dest: &Path, package: &Path) -> Result<()> {
    let mut feed: serde_json::Value = serde_json::from_slice(&fs::read(source)?)?;
    let asset = &mut feed["Assets"][0];
    let mut file = File::open(package)?;
    let mut sha1 = digest::Context::new(&SHA1_FOR_LEGACY_USE_ONLY);
    let mut sha256 = digest::Context::new(&SHA256);
    let mut buf = [0; 16384];
    loop {
        let n = file.read(&mut buf)?;
        if n == 0 {
            break;
        }
        sha1.update(&buf[..n]);
        sha256.update(&buf[..n]);
    }
    asset["SHA1"] = hex::encode_upper(sha1.finish()).into();
    asset["SHA256"] = hex::encode_upper(sha256.finish()).into();
    asset["Size"] = file.metadata()?.len().into();
    fs::write(dest, serde_json::to_vec(&feed)?)?;
    Ok(())
}

pub(super) fn publish(
    folder: &Path,
    scratch: &Path,
    dist: &Path,
    mode: Mode,
    run: &mut Runner<'_>,
) -> Result<()> {
    let stage = staging(folder);
    let triple = format!("{}-apple-darwin", std::env::consts::ARCH);
    let version = folder
        .file_name()
        .and_then(|s| s.to_str())
        .and_then(|s| s.strip_prefix("better-code-"))
        .and_then(|s| s.strip_suffix(&format!("-{triple}")))
        .context("Invalid macOS staging directory")?;
    collect(&stage, version, &triple)?;
    let name = package_name(version, &triple);
    let package = scratch.join(&name);
    repack(&stage.join(name), &package, &folder.join(APP))?;
    let index = index_name(&triple);
    refresh_index(&stage.join(&index), &scratch.join(index), &package)?;

    // Verify what UpdateMac will extract, including the .__symlink convention.
    let extracted = scratch.join("update");
    ZipArchive::new(File::open(&package)?)?.extract(&extracted)?;
    let app = extracted.join(APP);
    fs::rename(extracted.join("lib/app"), &app)?;
    let encoded = app.join("Contents/MacOS/sq.version.__symlink");
    let target = fs::read_to_string(&encoded)?;
    ensure!(
        target == "../Resources/sq.version",
        "Invalid sq.version link"
    );
    fs::remove_file(encoded)?;
    run(command("ln")
        .args(["-s", &target])
        .arg(app.join("Contents/MacOS/sq.version")))?;
    check_layout(&app)?;
    verify_distribution(&app, mode, run)?;
    for file in collect(scratch, version, &triple)? {
        crate::publish(&file, dist)?;
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::Write;

    #[test]
    fn update_contains_signed_binaries_ticket_and_fresh_index() -> Result<()> {
        let dir = tempfile::tempdir()?;
        let out = dir.path();
        let triple = "aarch64-apple-darwin";
        crate::velopack::fake_output(out, "1.4.0", triple, |_| {});
        let source = out.join("unsigned.nupkg");
        let mut zip = ZipWriter::new(File::create_new(&source)?);
        for (path, contents) in [
            ("lib/app/Contents/MacOS/UpdateMac", "unsigned"),
            ("lib/app/Contents/MacOS/better-code", "unsigned"),
            (
                "lib/app/Contents/MacOS/sq.version.__symlink",
                "../Resources/sq.version",
            ),
            ("better-code.nuspec", "metadata"),
        ] {
            zip.start_file(path, SimpleFileOptions::default())?;
            zip.write_all(contents.as_bytes())?;
        }
        zip.finish()?;
        let app = out.join(APP);
        let signed = [
            (MAIN, "signed main"),
            (UPDATER, "signed helper"),
            ("Contents/_CodeSignature/CodeResources", "signature"),
            ("Contents/CodeResources", "ticket"),
        ];
        for (path, contents) in signed {
            fs::create_dir_all(app.join(path).parent().unwrap())?;
            fs::write(app.join(path), contents)?;
        }
        let dest = tempfile::tempdir()?;
        let package = dest.path().join(package_name("1.4.0", triple));
        repack(&source, &package, &app)?;
        let mut zip = ZipArchive::new(File::open(&package)?)?;
        assert_eq!(zip.len(), 6);
        for (path, contents) in signed {
            let mut file = zip.by_name(&format!("lib/app/{path}"))?;
            assert_eq!(io::read_to_string(&mut file)?, contents);
        }
        assert_eq!(
            io::read_to_string(zip.by_name("lib/app/Contents/MacOS/sq.version.__symlink")?)?,
            "../Resources/sq.version"
        );
        let index = dest.path().join(index_name(triple));
        refresh_index(&out.join(index_name(triple)), &index, &package)?;
        collect(dest.path(), "1.4.0", triple)?;
        let feed: serde_json::Value = serde_json::from_slice(&fs::read(index)?)?;
        assert_eq!(
            feed["Assets"][0]["SHA1"],
            hex::encode_upper(digest::digest(
                &SHA1_FOR_LEGACY_USE_ONLY,
                &fs::read(package)?
            ))
        );
        Ok(())
    }
}
