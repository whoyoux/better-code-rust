mod macos;
mod package;
mod update;
mod velopack;
mod windows;

use anyhow::{Context, Result, bail, ensure};
use macos::Mode;
use serde_json::Value;
use sha2::{Digest, Sha256};
use std::{
    env, fs,
    io::{BufRead, BufReader},
    path::{Path, PathBuf},
    process::{Command, Stdio},
};

const HELP: &str = "\
cargo xtask release [--tag vVERSION] [--macos-sign | --notary-profile NAME | --stage-macos DIR]
                    [--velopack]   (also the Velopack package; vpk from VPK or PATH)
cargo xtask test-release
cargo xtask install-agents [claude] [codex] [kilo]
cargo xtask sign-macos DIR --mode developer-id|notarized   (GitHub Actions only)
cargo xtask update-manifest --tag vVERSION [--dist DIR]   (key in BC_UPDATE_SIGNING_KEY)
cargo xtask update-keygen --out FILE_OUTSIDE_THE_REPOSITORY";

fn cargo() -> Command {
    let mut command = Command::new(env::var_os("CARGO").unwrap_or_else(|| "cargo".into()));
    // `cargo run` exports xtask's package variables. Build scripts that track
    // them (ring) would rebuild and relink the running xtask.exe on Windows.
    for (key, _) in env::vars_os() {
        if key.to_str().is_some_and(|key| {
            key.starts_with("CARGO_PKG_")
                || matches!(
                    key,
                    "CARGO_MANIFEST_DIR"
                        | "CARGO_MANIFEST_PATH"
                        | "CARGO_MANIFEST_LINKS"
                        | "CARGO_CRATE_NAME"
                        | "CARGO_BIN_NAME"
                        | "CARGO_PRIMARY_PACKAGE"
                )
        }) {
            command.env_remove(key);
        }
    }
    command
}

fn check(command: &mut Command) -> Result<()> {
    let status = command.status()?;
    ensure!(
        status.success(),
        "{:?} failed ({status})",
        command.get_program()
    );
    Ok(())
}

fn output(command: &mut Command) -> Result<String> {
    let result = command.stderr(Stdio::inherit()).output()?;
    ensure!(
        result.status.success(),
        "{:?} failed ({})",
        command.get_program(),
        result.status
    );
    Ok(String::from_utf8(result.stdout)?)
}

fn main() -> Result<()> {
    let args: Vec<_> = env::args().skip(1).collect();
    let Some((task, rest)) = args.split_first() else {
        println!("{HELP}");
        return Ok(());
    };
    match task.as_str() {
        "release" => release(Options::parse(rest)?),
        "test-release" if rest.is_empty() => {
            check(cargo().args(["test", "--locked", "-p", "xtask"]))
        }
        "install-agents" => check(
            cargo()
                .args([
                    "run",
                    "--locked",
                    "-p",
                    "bc-app",
                    "--example",
                    "install_agents",
                    "--",
                ])
                .args(rest),
        ),
        "sign-macos" => {
            ensure!(cfg!(target_os = "macos"), "sign-macos requires macOS");
            let [stage, flag, mode] = rest else {
                bail!("{HELP}")
            };
            ensure!(flag == "--mode", "{HELP}");
            let mode = match mode.as_str() {
                "notarized" => Mode::Notarized,
                "developer-id" => Mode::DeveloperId,
                _ => bail!("{HELP}"),
            };
            macos::sign_ci(Path::new(stage), Path::new("dist"), mode)
        }
        "update-manifest" => {
            let (tag, dist) = update::parse_manifest_args(rest).context(HELP)?;
            let key = env::var(update::KEY_ENV)
                .ok()
                .filter(|k| !k.trim().is_empty());
            update::manifest(&tag, &dist, key.as_deref(), &mut std::io::stdout())
        }
        "update-keygen" => {
            let [flag, path] = rest else { bail!("{HELP}") };
            ensure!(flag == "--out" && !path.is_empty(), "{HELP}");
            let repo = Path::new(env!("CARGO_MANIFEST_DIR"))
                .parent()
                .context("Missing repository root")?;
            update::keygen(Path::new(path), repo, &mut std::io::stdout())
        }
        "--help" | "-h" => {
            println!("{HELP}");
            Ok(())
        }
        _ => bail!("{HELP}"),
    }
}

#[derive(Default)]
struct Options {
    tag: Option<String>,
    sign: bool,
    profile: Option<String>,
    stage: Option<PathBuf>,
    velopack: bool,
}

impl Options {
    fn parse(args: &[String]) -> Result<Self> {
        let mut opts = Self::default();
        let mut args = args.iter();
        while let Some(flag) = args.next() {
            let mut value = || {
                args.next()
                    .filter(|v| !v.is_empty() && !v.starts_with("--"))
                    .with_context(|| format!("Missing value for {flag}"))
            };
            match flag.as_str() {
                "--tag" if opts.tag.is_none() => opts.tag = Some(value()?.clone()),
                "--macos-sign" if !opts.sign => opts.sign = true,
                "--notary-profile" if opts.profile.is_none() => {
                    opts.profile = Some(value()?.clone())
                }
                "--stage-macos" if opts.stage.is_none() => opts.stage = Some(value()?.into()),
                "--velopack" if !opts.velopack => opts.velopack = true,
                _ => bail!("Unknown or repeated argument {flag}\n{HELP}"),
            }
        }
        ensure!(
            !opts.sign || opts.profile.is_none(),
            "Choose --macos-sign or --notary-profile"
        );
        ensure!(
            opts.stage.is_none() || (!opts.sign && opts.profile.is_none()),
            "Staging and signing are separate steps"
        );
        Ok(opts)
    }
}

struct Package {
    id: String,
    version: String,
    binary: Option<String>,
}

fn select(metadata: &Value, tag: Option<&str>) -> Result<Package> {
    let packages = metadata["packages"]
        .as_array()
        .context("Missing Cargo packages")?;
    let find = |name: &str| packages.iter().find(|p| p["name"] == name);
    let (pkg, binary) = if let Some(app) = find("bc-app") {
        let bins: Vec<_> = app["targets"]
            .as_array()
            .context("Missing targets")?
            .iter()
            .filter(|t| {
                t["kind"]
                    .as_array()
                    .is_some_and(|k| k.iter().any(|v| v == "bin"))
            })
            .filter_map(|t| t["name"].as_str())
            .collect();
        let bin = match (app["default_run"].as_str(), bins.as_slice()) {
            (Some(bin), _) if bins.contains(&bin) => bin,
            (None, [bin]) => *bin,
            _ => bail!("bc-app must define one binary or set package.default-run"),
        };
        (app, Some(bin.to_owned()))
    } else {
        ensure!(
            tag.is_none(),
            "Cannot release an application without bc-app"
        );
        (find("bc-core").context("Expected bc-app or bc-core")?, None)
    };
    let version = pkg["version"]
        .as_str()
        .context("Missing package version")?
        .to_owned();
    if let Some(tag) = tag {
        ensure!(
            tag == format!("v{version}"),
            "Tag {tag:?} does not match the bc-app version (v{version})"
        );
    }
    Ok(Package {
        id: pkg["id"].as_str().context("Missing package id")?.to_owned(),
        version,
        binary,
    })
}

fn build(package: &Package, host: &str) -> Result<PathBuf> {
    let flags = ["--workspace", "--locked", "--release", "--target", host];
    // Marks a packaged build: only these may download updates (bc-platform
    // reads it with option_env!). Test and build use the same value so the
    // release build is not compiled twice. The same binary goes into the
    // archive and the Velopack package; it detects its installation at run time.
    let distribution = ("BETTER_CODE_DISTRIBUTION", "release");
    check(
        cargo()
            .arg("test")
            .args(flags)
            .env(distribution.0, distribution.1),
    )?;
    let mut child = cargo()
        .arg("build")
        .args(flags)
        .env(distribution.0, distribution.1)
        .arg("--message-format=json-render-diagnostics")
        .stdout(Stdio::piped())
        .spawn()?;
    // Follow Cargo's reported artifacts, including custom CARGO_TARGET_DIR.
    let mut artifact = None;
    for line in BufReader::new(child.stdout.take().unwrap()).lines() {
        let line = line?;
        let Ok(event) = serde_json::from_str::<Value>(&line) else {
            continue;
        };
        if event["reason"] != "compiler-artifact" || event["package_id"] != package.id {
            continue;
        }
        let path = match &package.binary {
            Some(name) if event["target"]["name"] == *name => event["executable"].as_str(),
            None => event["filenames"]
                .as_array()
                .into_iter()
                .flatten()
                .filter_map(Value::as_str)
                .find(|p| p.ends_with(".rlib")),
            _ => None,
        };
        if let Some(path) = path {
            artifact = Some(PathBuf::from(path));
        }
    }
    ensure!(child.wait()?.success(), "Cargo build failed");
    artifact.context("Cargo did not produce the expected artifact")
}

fn release(opts: Options) -> Result<()> {
    let metadata: Value = serde_json::from_str(&output(cargo().args([
        "metadata",
        "--locked",
        "--no-deps",
        "--format-version=1",
    ]))?)?;
    let root = Path::new(
        metadata["workspace_root"]
            .as_str()
            .context("Missing workspace root")?,
    );
    let package = select(&metadata, opts.tag.as_deref())?;
    let is_app = package.binary.is_some();
    ensure!(!opts.velopack || is_app, "--velopack requires bc-app");
    let mac_app = cfg!(target_os = "macos") && is_app;
    ensure!(
        mac_app || (!opts.sign && opts.profile.is_none() && opts.stage.is_none()),
        "macOS packaging requires bc-app on a Mac"
    );
    ensure!(
        !mac_app || opts.tag.is_none() || opts.stage.is_some() || opts.profile.is_some(),
        "macOS tag builds require --notary-profile"
    );
    let rustc = output(Command::new("rustc").arg("-vV"))?;
    let host = rustc
        .lines()
        .find_map(|s| s.strip_prefix("host: "))
        .context("Missing rustc host")?;
    let artifact = build(&package, host)?;
    if cfg!(windows) && is_app {
        windows::check_imports(&artifact)?;
        if opts.velopack {
            windows::check_imports(&artifact.with_file_name("better-code-launcher.exe"))?;
        }
    }
    let name = if is_app { "better-code" } else { "bc-core" };
    let stem = format!("{name}-{}-{host}", package.version);
    let stage_app = |folder: &Path| -> Result<()> {
        fs::create_dir(folder)?;
        package::stage(root, folder, &artifact, &package.version, is_app)?;
        if mac_app && opts.velopack {
            macos::prepare_velopack(root, folder, &package.version, host)?;
        }
        Ok(())
    };
    if let Some(stage) = opts.stage {
        fs::create_dir_all(&stage)?;
        return stage_app(&stage.join(stem));
    }
    let dist = root.join("dist");
    fs::create_dir_all(&dist)?;
    let temp = tempfile::tempdir_in(&dist)?;
    let folder = temp.path().join(stem);
    stage_app(&folder)?;
    if mac_app {
        let mode = if opts.profile.is_some() {
            Mode::Notarized
        } else if opts.sign {
            Mode::DeveloperId
        } else {
            Mode::Adhoc
        };
        macos::package(&folder, &dist, mode, opts.profile.as_deref())
    } else {
        publish(&package::archive(&folder)?, &dist)?;
        if opts.velopack {
            if cfg!(windows) {
                // Keep the portable ZIP self-contained. Only installed builds
                // have a separate entry point that can recover from loader errors.
                let entry = folder.join("better-code.exe");
                fs::rename(&entry, folder.join("better-code-ui.exe"))?;
                fs::copy(artifact.with_file_name("better-code-launcher.exe"), entry)?;
            }
            velopack::pack(root, &folder, &dist, &package.version, host)?;
        }
        Ok(())
    }
}

fn publish(archive: &Path, dist: &Path) -> Result<()> {
    let name = archive
        .file_name()
        .and_then(|v| v.to_str())
        .context("Invalid archive name")?;
    let mut digest = Sha256::new();
    std::io::copy(&mut fs::File::open(archive)?, &mut digest)?;
    let checksum = archive.with_file_name(format!("{name}.sha256"));
    fs::write(&checksum, format!("{:x}  {name}\n", digest.finalize()))?;
    for file in [archive, &checksum] {
        let dest = dist.join(file.file_name().unwrap());
        fs::rename(file, &dest)?;
        println!("{}", dest.display());
    }
    Ok(())
}
