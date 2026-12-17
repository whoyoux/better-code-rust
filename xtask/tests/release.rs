//! Exercise the real xtask binary against tiny offline Cargo projects, not the
//! containing workspace. This keeps release tests independent of the GUI build.
use anyhow::{Context, Result, ensure};
use sha2::{Digest, Sha256};
use std::fs;
use std::path::{Path, PathBuf};
use std::process::{Command, Output};

const TAG: &str = "v1.2.3-beta.1";

fn project(name: &str, file: &str, source: &str) -> Result<tempfile::TempDir> {
    let dir = tempfile::Builder::new().prefix("test release ").tempdir()?;
    let root = dir.path();
    fs::create_dir(root.join("src"))?;
    fs::write(root.join("src").join(file), source)?;
    // Windows packages must link the C runtime the way this repository does.
    fs::create_dir(root.join(".cargo"))?;
    fs::write(
        root.join(".cargo/config.toml"),
        include_str!("../../.cargo/config.toml"),
    )?;
    fs::write(
        root.join("Cargo.toml"),
        format!("[package]\nname = \"{name}\"\nversion = \"1.2.3-beta.1\"\nedition = \"2024\"\n"),
    )?;
    ensure!(
        Command::new(env!("CARGO"))
            .args(["generate-lockfile", "--offline"])
            .current_dir(root)
            .status()?
            .success(),
        "generating fixture lockfile"
    );
    Ok(dir)
}

fn release(root: &Path, args: &[&str]) -> Result<Output> {
    Ok(Command::new(env!("CARGO_BIN_EXE_xtask"))
        .current_dir(root.join("src"))
        .env("CARGO_TARGET_DIR", root.join("custom target"))
        .env("CARGO_NET_OFFLINE", "true")
        .arg("release")
        .args(args)
        .output()?)
}

fn unpack(root: &Path, prefix: &str, output: Output) -> Result<PathBuf> {
    ensure!(
        output.status.success(),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
    let dist = root.join("dist");
    let files = fs::read_dir(&dist)?.collect::<std::io::Result<Vec<_>>>()?;
    assert_eq!(files.len(), 2);
    let check = files
        .iter()
        .map(|f| f.path())
        .find(|f| f.extension().is_some_and(|s| s == "sha256"))
        .context("missing checksum")?;
    let archive = check.with_extension("");
    let name = archive.file_name().unwrap().to_str().unwrap();
    assert!(name.starts_with(&format!("{prefix}-1.2.3-beta.1-")));
    let hash = Sha256::digest(fs::read(&archive)?);
    assert_eq!(fs::read_to_string(check)?, format!("{hash:x}  {name}\n"));
    let dest = root.join("unpacked");
    if name.ends_with(".zip") && cfg!(target_os = "macos") {
        assert!(
            Command::new("ditto")
                .args(["-x", "-k"])
                .arg(&archive)
                .arg(&dest)
                .status()?
                .success()
        );
    } else if name.ends_with(".zip") {
        zip::ZipArchive::new(fs::File::open(&archive)?)?.extract(&dest)?;
    } else {
        tar::Archive::new(flate2::read::GzDecoder::new(fs::File::open(&archive)?)).unpack(&dest)?;
    }
    Ok(dest.join(name.trim_end_matches(".zip").trim_end_matches(".tar.gz")))
}

#[test]
fn rejects_core_only_tags_but_packages_a_development_library() -> Result<()> {
    let dir = project("bc-core", "lib.rs", "pub const VALUE:u8=5;")?;
    let root = dir.path();
    let result = release(root, &["--tag", TAG])?;
    assert!(!result.status.success());
    assert!(String::from_utf8_lossy(&result.stderr).contains("without bc-app"));
    assert!(!root.join("dist").exists());
    let folder = unpack(root, "bc-core", release(root, &[])?)?;
    assert!(folder.join("libbc_core.rlib").is_file());
    assert!(fs::read_to_string(folder.join("rustc.txt"))?.contains("host:"));
    Ok(())
}

#[test]
fn versioned_package_includes_runnable_application_and_instructions() -> Result<()> {
    let dir = project("bc-app", "main.rs", r#"fn main(){println!("ok");}"#)?;
    let root = dir.path();
    let assets = root.join("crates/bc-app/assets");
    fs::create_dir_all(&assets)?;
    fs::write(assets.join("better-code.icns"), b"icon fixture")?;
    let native = root.join("crates/bc-devices/native");
    fs::create_dir_all(&native)?;
    for file in ["LICENSE", "NOTICE"] {
        fs::write(native.join(file), file)?;
    }
    let fonts = root.join("crates/bc-ui/fonts");
    fs::create_dir_all(&fonts)?;
    fs::write(fonts.join("OFL.txt"), b"SIL Open Font License fixture")?;
    let syntaxes = root.join("crates/bc-ui/syntaxes");
    fs::create_dir_all(&syntaxes)?;
    fs::write(syntaxes.join("LICENSES.txt"), b"Syntax licenses fixture")?;
    let themes = root.join("crates/bc-theme/themes/vscode");
    fs::create_dir_all(&themes)?;
    fs::write(themes.join("LICENSES.txt"), b"Theme licenses fixture")?;
    let refused = release(root, &["--tag", "v1.2.3"])?;
    assert!(!refused.status.success());
    assert!(String::from_utf8_lossy(&refused.stderr).contains("does not match"));
    assert!(!root.join("dist").exists());
    let result = if cfg!(target_os = "macos") {
        let blocked = release(root, &["--tag", TAG])?;
        assert!(!blocked.status.success());
        assert!(String::from_utf8_lossy(&blocked.stderr).contains("--notary-profile"));
        release(root, &[])?
    } else {
        release(root, &["--tag", TAG])?
    };
    let folder = unpack(root, "better-code", result)?;
    let exe = if cfg!(target_os = "macos") {
        let app = folder.join("Better Code.app");
        for file in ["LICENSE", "NOTICE"] {
            let path = app.join("Contents/Resources/serve-sim").join(file);
            assert_eq!(fs::read_to_string(path)?, file);
        }
        assert!(
            Command::new("codesign")
                .args(["--verify", "--strict"])
                .arg(&app)
                .status()?
                .success()
        );
        assert!(fs::read_to_string(folder.join("MACOS.txt"))?.contains("ad hoc"));
        app.join("Contents/MacOS/better-code")
    } else {
        folder.join(format!("better-code{}", std::env::consts::EXE_SUFFIX))
    };
    let output = Command::new(exe).output()?;
    assert!(output.status.success());
    assert_eq!(String::from_utf8(output.stdout)?.trim(), "ok");
    let readme = fs::read_to_string(folder.join("README.txt"))?;
    assert!(readme.contains("1.2.3-beta.1") && readme.contains("Dostawcy"));
    assert!(readme.contains("LICENSE-Inter.txt"));
    assert_eq!(
        fs::read_to_string(folder.join("LICENSE-Inter.txt"))?,
        "SIL Open Font License fixture"
    );
    assert!(readme.contains("LICENSE-Syntaxes.txt"));
    assert_eq!(
        fs::read_to_string(folder.join("LICENSE-Syntaxes.txt"))?,
        "Syntax licenses fixture"
    );
    assert!(readme.contains("LICENSE-Themes.txt"));
    assert_eq!(
        fs::read_to_string(folder.join("LICENSE-Themes.txt"))?,
        "Theme licenses fixture"
    );
    assert!(!folder.join("install_agents.py").exists());
    Ok(())
}

#[test]
fn failing_tests_block_packaging() -> Result<()> {
    let dir = project(
        "bc-app",
        "main.rs",
        r#"fn main() {} #[test] fn fail(){panic!("broken");}"#,
    )?;
    let result = release(dir.path(), &[])?;
    assert!(!result.status.success());
    assert!(String::from_utf8_lossy(&result.stdout).contains("FAILED"));
    assert!(!dir.path().join("dist").exists());
    Ok(())
}
