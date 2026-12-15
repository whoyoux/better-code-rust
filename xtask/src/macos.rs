//! Sign the completed bundle, then validate the exact ZIP delivered to users.
mod credentials;
mod velopack;
pub use velopack::prepare_velopack;

use anyhow::{Context, Result, ensure};
use std::env;
use std::ffi::{OsStr, OsString};
use std::fs;
use std::path::Path;
use std::process::{Command, Stdio};

const APP: &str = "Better Code.app";
const DEVELOPER_ID: &str = "Developer ID Application";
// The leading '=' tells codesign this is an inline requirement, not a filename.
const REQUIREMENT: &str = concat!(
    "=anchor apple generic and certificate 1[field.1.2.840.113635.100.6.2.6] exists ",
    "and certificate leaf[field.1.2.840.113635.100.6.1.13] exists"
);

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Mode {
    Adhoc,
    DeveloperId,
    Notarized,
}

impl Mode {
    fn status(self) -> &'static str {
        match self {
            Self::Adhoc => {
                "Ad hoc signature for local tests. Apple has not verified the publisher.\n\
                 Podpis ad hoc do testów lokalnych. Brak weryfikacji wydawcy przez Apple.\n"
            }
            Self::DeveloperId => {
                "Developer ID Application signature. The package is not notarized by Apple.\n\
                 Podpis Developer ID Application. Paczka bez notaryzacji Apple.\n"
            }
            Self::Notarized => {
                "Developer ID Application signature, notarized by Apple.\n\
                 Podpis Developer ID Application i potwierdzona notaryzacja Apple.\n"
            }
        }
    }
}

type Runner<'a> = dyn FnMut(&mut Command) -> Result<Vec<u8>> + 'a;

pub(crate) fn command(program: impl AsRef<OsStr>) -> Command {
    let mut cmd = Command::new(program);
    for key in credentials::SECRET_NAMES {
        cmd.env_remove(key);
    }
    cmd
}

fn execute(cmd: &mut Command) -> Result<Vec<u8>> {
    // Never format the command or include its arguments in errors. The keychain
    // utility requires passwords on its command line.
    let tool = cmd.get_program().to_string_lossy().into_owned();
    let action = cmd
        .get_args()
        .next()
        .unwrap_or_default()
        .to_string_lossy()
        .into_owned();
    if tool != "security" && action != "notarytool" {
        cmd.stderr(Stdio::inherit());
    }
    let output = cmd
        .output()
        .with_context(|| format!("Cannot run {tool} {action}"))?;
    ensure!(
        output.status.success(),
        "{tool} {action} failed ({})",
        output.status
    );
    Ok(output.stdout)
}

fn verify(app: &Path, mode: Mode, run: &mut Runner<'_>) -> Result<()> {
    let mut cmd = command("codesign");
    cmd.args(["--verify", "--strict", "--verbose=2"]);
    if mode != Mode::Adhoc {
        cmd.args(["-R", REQUIREMENT]);
    }
    run(cmd.arg(app))?;
    Ok(())
}

fn zip(folder: &Path, archive: &Path, run: &mut Runner<'_>) -> Result<()> {
    run(command("ditto")
        .args(["-c", "-k", "--sequesterRsrc", "--keepParent"])
        .arg(folder)
        .arg(archive))?;
    Ok(())
}

fn notarize(app: &Path, credentials: &[OsString], temp: &Path, run: &mut Runner<'_>) -> Result<()> {
    let upload = temp.join("submit.zip");
    zip(app, &upload, run)?;
    let output = run(command("xcrun")
        .args(["notarytool", "submit"])
        .arg(upload)
        .args(credentials)
        .args(["--wait", "--timeout", "25m", "--output-format", "json"]))?;
    let response: serde_json::Value =
        serde_json::from_slice(&output).context("Invalid notarytool response")?;
    ensure!(
        response["status"] == "Accepted",
        "Apple did not accept submission {} ({})",
        response["id"],
        response["status"]
    );
    run(command("xcrun").args(["stapler", "staple"]).arg(app))?;
    Ok(())
}

fn sign_and_package(
    folder: &Path,
    dist: &Path,
    mode: Mode,
    identity: &OsStr,
    credentials: &[OsString],
    run: &mut Runner<'_>,
) -> Result<()> {
    ensure!(
        mode != Mode::Notarized || !credentials.is_empty(),
        "Missing Apple notarization credentials"
    );
    let app = folder.join(APP);
    let with_updates = velopack::enabled(folder)?;
    let mut sign = |path: &Path| -> Result<()> {
        let mut cmd = command("codesign");
        cmd.arg("--force");
        if mode == Mode::Adhoc {
            cmd.args(["--sign", "-"]);
        } else {
            cmd.args(["--options", "runtime", "--timestamp", "--sign"])
                .arg(identity);
        }
        run(cmd.arg(path))?;
        verify(path, mode, run)
    };
    if with_updates {
        sign(&app.join(velopack::UPDATER))?;
    }
    sign(&app)?;

    fs::create_dir_all(dist)?;
    let scratch = tempfile::tempdir_in(dist)?;
    if mode == Mode::Notarized {
        notarize(&app, credentials, scratch.path(), run)?;
    }
    fs::write(folder.join("MACOS.txt"), mode.status())?;
    let name = folder.file_name().context("Missing macOS package name")?;
    let mut file_name = name.to_owned();
    file_name.push(".zip");
    let archive = scratch.path().join(file_name);
    zip(folder, &archive, run)?;

    let extracted = scratch.path().join("verify");
    run(command("ditto")
        .args(["-x", "-k"])
        .arg(&archive)
        .arg(&extracted))?;
    let unpacked = extracted.join(name).join(APP);
    if with_updates {
        velopack::check_layout(&unpacked)?;
    }
    verify_distribution(&unpacked, mode, run)?;
    if with_updates {
        velopack::publish(folder, scratch.path(), dist, mode, run)?;
    }
    crate::publish(&archive, dist)
}

fn verify_distribution(unpacked: &Path, mode: Mode, run: &mut Runner<'_>) -> Result<()> {
    verify(unpacked, mode, run)?;
    if unpacked.join(velopack::UPDATER).is_file() {
        verify(&unpacked.join(velopack::UPDATER), mode, run)?;
    }
    if mode == Mode::Notarized {
        run(command("xcrun").args(["stapler", "validate"]).arg(unpacked))?;
        run(command("spctl")
            .args(["--assess", "--type", "execute", "--verbose=4"])
            .arg(unpacked))?;
    }
    Ok(())
}

/// Local builds use the user's existing identity and optional keychain profile.
pub fn package(folder: &Path, dist: &Path, mode: Mode, profile: Option<&str>) -> Result<()> {
    ensure!(cfg!(target_os = "macos"), "macOS packaging requires a Mac");
    let identity = env::var_os("MACOS_SIGN_IDENTITY").unwrap_or_else(|| DEVELOPER_ID.into());
    let args = match profile.filter(|name| !name.trim().is_empty()) {
        Some(name) => vec!["--keychain-profile".into(), name.into()],
        None => Vec::new(),
    };
    sign_and_package(folder, dist, mode, &identity, &args, &mut execute)
}

/// Sign an already staged app. The CI signing step must never rebuild the project.
pub fn sign_ci(stage: &Path, dist: &Path, mode: Mode) -> Result<()> {
    ensure!(
        cfg!(target_os = "macos") && env::var("GITHUB_ACTIONS").as_deref() == Ok("true"),
        "Use cargo xtask release on a local Mac"
    );
    ensure!(mode != Mode::Adhoc, "CI signing requires Developer ID");
    if env::var("GITHUB_REF_TYPE").as_deref() == Ok("tag") {
        ensure!(mode == Mode::Notarized, "Tag releases require notarization");
    } else {
        ensure!(
            env::var("GITHUB_EVENT_NAME").as_deref() == Ok("workflow_dispatch")
                && env::var("GITHUB_REF").as_deref() == Ok("refs/heads/main"),
            "Only tags or manual runs on main can use signing credentials"
        );
    }
    let mut folder = None;
    for entry in fs::read_dir(stage)? {
        let entry = entry?;
        let name = entry.file_name();
        let name = name.to_string_lossy();
        if name.starts_with("better-code-")
            && name.ends_with("-apple-darwin")
            && entry.file_type()?.is_dir()
        {
            ensure!(folder.is_none(), "Multiple macOS packages in staging");
            folder = Some(entry.path());
        }
    }
    let folder = folder.context("Missing macOS package in staging")?;
    ensure!(
        folder.join(APP).symlink_metadata()?.is_dir(),
        "Invalid app bundle"
    );
    let secrets = credentials::Secrets::load(mode, |key| env::var(key).ok())?;
    secrets.with_keychain(&mut execute, |args, run| {
        sign_and_package(&folder, dist, mode, DEVELOPER_ID.as_ref(), args, run)
    })
}

#[cfg(test)]
mod tests;
