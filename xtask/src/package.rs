//! Native release layouts. The macOS application ZIP is assembled after signing.
use anyhow::{Context, Result, ensure};
use flate2::{Compression, write::GzEncoder};
use std::{
    fs::{self, File},
    io,
    path::{Path, PathBuf},
    process::Command,
};

pub fn stage(
    root: &Path,
    folder: &Path,
    artifact: &Path,
    version: &str,
    is_app: bool,
) -> Result<()> {
    if !is_app {
        let rustc = Command::new("rustc")
            .arg("-vV")
            .current_dir(root)
            .output()?;
        ensure!(rustc.status.success(), "rustc -vV failed");
        fs::copy(
            artifact,
            folder.join(artifact.file_name().context("missing library name")?),
        )?;
        fs::write(folder.join("rustc.txt"), rustc.stdout)?;
        return Ok(());
    }

    let (app, shortcut, signing) = if cfg!(target_os = "macos") {
        mac_bundle(root, folder, artifact, version)?;
        (
            "Better Code.app",
            "⌘+,",
            [
                "MACOS.txt has the state of the signature and notarization.",
                "Status podpisu i notaryzacji znajdziesz w MACOS.txt.",
            ],
        )
    } else {
        let (executable, command) = if cfg!(windows) {
            ("better-code.exe", "better-code.exe")
        } else {
            ("better-code", "./better-code")
        };
        fs::copy(artifact, folder.join(executable))?;
        (
            command,
            "Ctrl+,",
            [
                "This version has no publisher signature.",
                "Ta wersja nie ma podpisu wydawcy.",
            ],
        )
    };

    let [signing_en, signing_pl] = signing;
    let [node_en, node_pl] = if cfg!(target_os = "linux") {
        [
            "They need Node.js 22 or newer with npm, from nodejs.org.",
            "Wymagają Node.js 22 lub nowszego z npm, ze strony nodejs.org.",
        ]
    } else {
        [
            "Only Codex needs Node.js 22 or newer, from nodejs.org.",
            "Tylko Codex wymaga Node.js 22 lub nowszego, ze strony nodejs.org.",
        ]
    };
    // English first, as in the application, then the same in Polish.
    let readme = format!(
        "Better Code {version}

1. Start {app} and open Settings → Providers ({shortcut}).
2. Install the agents you want. You see every file before it is downloaded.
   {node_en}
3. Sign in with the provider's tool.

Better Code is not affiliated with Anthropic, OpenAI or Kilo Code. Prompts go
directly to the provider you choose, under its terms.

{signing_en}

Inter font: SIL Open Font License 1.1, text in LICENSE-Inter.txt.
Syntax definitions: MIT, Apache 2.0 and BSD, texts in LICENSE-Syntaxes.txt.
Colors of the bundled themes: MIT, texts in LICENSE-Themes.txt.

---

Polski: język aplikacji zmienisz w Settings → General → Language.

1. Uruchom {app} i otwórz Ustawienia → Dostawcy ({shortcut}).
2. Zainstaluj wybranych agentów. Przed pobraniem zobaczysz każdy plik.
   {node_pl}
3. Zaloguj się narzędziem dostawcy.

Better Code nie jest powiązany z Anthropic, OpenAI ani Kilo Code. Prompty trafiają
bezpośrednio do wybranego dostawcy na jego warunkach.

{signing_pl}

Czcionka Inter: SIL Open Font License 1.1, tekst w LICENSE-Inter.txt.
Definicje składni: MIT, Apache 2.0 i BSD, teksty w LICENSE-Syntaxes.txt.
Kolory wbudowanych motywów: MIT, teksty w LICENSE-Themes.txt.
"
    );
    fs::write(
        folder.join("README.txt"),
        readme + "\n" + include_str!("file-licenses.txt"),
    )?;
    // The UI embeds Inter. The OFL requires its text in every distributed copy.
    fs::copy(
        root.join("crates/bc-ui/fonts/OFL.txt"),
        folder.join("LICENSE-Inter.txt"),
    )?;
    // So do the syntax definitions the colors of code come from.
    fs::copy(
        root.join("crates/bc-ui/syntaxes/LICENSES.txt"),
        folder.join("LICENSE-Syntaxes.txt"),
    )?;
    fs::copy(
        root.join("crates/bc-theme/themes/vscode/LICENSES.txt"),
        folder.join("LICENSE-Themes.txt"),
    )?;
    Ok(())
}

fn mac_bundle(root: &Path, folder: &Path, artifact: &Path, version: &str) -> Result<()> {
    // The full Cargo version stays in the archive name and README. Both plist
    // values must contain only the numeric version, including for prereleases.
    let numeric = version.split(['-', '+']).next().unwrap_or_default();
    let mut parts = numeric.split('.');
    ensure!(
        parts.clone().count() == 3
            && parts.all(|n| !n.is_empty() && n.bytes().all(|b| b.is_ascii_digit())),
        "invalid bundle version"
    );
    let contents = folder.join("Better Code.app/Contents");
    fs::create_dir_all(contents.join("MacOS"))?;
    let attribution = contents.join("Resources/serve-sim");
    fs::create_dir_all(&attribution)?;
    for file in ["LICENSE", "NOTICE"] {
        fs::copy(
            root.join("crates/bc-devices/native").join(file),
            attribution.join(file),
        )?;
    }
    fs::copy(artifact, contents.join("MacOS/better-code"))?;
    fs::copy(
        root.join("crates/bc-app/assets/better-code.icns"),
        contents.join("Resources/better-code.icns"),
    )?;
    let plist = format!(
        r#"<?xml version="1.0" encoding="UTF-8"?>
<!DOCTYPE plist PUBLIC "-//Apple//DTD PLIST 1.0//EN" "http://www.apple.com/DTDs/PropertyList-1.0.dtd">
<plist version="1.0">
<dict>
    <key>CFBundlePackageType</key><string>APPL</string>
    <key>CFBundleName</key><string>Better Code</string>
    <key>CFBundleExecutable</key><string>better-code</string>
    <key>CFBundleIconFile</key><string>better-code.icns</string>
    <key>CFBundleIdentifier</key><string>io.github.whoyoux.better-code</string>
    <key>CFBundleVersion</key><string>{numeric}</string>
    <key>CFBundleShortVersionString</key><string>{numeric}</string>
</dict>
</plist>
"#
    );
    fs::write(contents.join("Info.plist"), plist)?;
    Ok(())
}

pub fn archive(folder: &Path) -> Result<PathBuf> {
    let name = folder
        .file_name()
        .and_then(|n| n.to_str())
        .context("invalid package name")?;
    // All layouts except the separately signed macOS app contain only files.
    // Avoid with_extension here: the stem itself contains version dots.
    if cfg!(windows) {
        zip(folder, name)
    } else {
        tar_gz(folder, name)
    }
}

fn zip(folder: &Path, name: &str) -> Result<PathBuf> {
    let path = folder.with_file_name(format!("{name}.zip"));
    let mut writer = zip::ZipWriter::new(File::create(&path)?);
    let options = zip::write::SimpleFileOptions::default()
        .compression_method(zip::CompressionMethod::Deflated);
    for entry in fs::read_dir(folder)? {
        let entry = entry?;
        ensure!(
            entry.file_type()?.is_file(),
            "expected a file in Windows package"
        );
        let file_name = entry.file_name();
        let file_name = file_name.to_str().context("invalid file name")?;
        writer.start_file(format!("{name}/{file_name}"), options)?;
        io::copy(&mut File::open(entry.path())?, &mut writer)?;
    }
    writer.finish()?;
    Ok(path)
}

fn tar_gz(folder: &Path, name: &str) -> Result<PathBuf> {
    let path = folder.with_file_name(format!("{name}.tar.gz"));
    let encoder = GzEncoder::new(File::create(&path)?, Compression::default());
    let mut writer = tar::Builder::new(encoder);
    for entry in fs::read_dir(folder)? {
        let entry = entry?;
        ensure!(
            entry.file_type()?.is_file(),
            "expected a file in Unix package"
        );
        let mut file = File::open(entry.path())?;
        let mut header = tar::Header::new_gnu();
        header.set_size(file.metadata()?.len());
        header.set_mode(if entry.file_name() == "better-code" {
            0o755
        } else {
            0o644
        });
        writer.append_data(
            &mut header,
            Path::new(name).join(entry.file_name()),
            &mut file,
        )?;
    }
    writer.into_inner()?.finish()?;
    Ok(path)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::Read;

    #[test]
    fn mac_bundle_uses_numeric_version_and_includes_icon() -> Result<()> {
        let temp = tempfile::tempdir()?;
        let root = temp.path();
        let assets = root.join("crates/bc-app/assets");
        fs::create_dir_all(&assets)?;
        fs::write(assets.join("better-code.icns"), b"icon")?;
        let native = root.join("crates/bc-devices/native");
        fs::create_dir_all(&native)?;
        for file in ["LICENSE", "NOTICE"] {
            fs::write(native.join(file), file)?;
        }
        let bin = root.join("test-bin");
        fs::write(&bin, b"exe")?;
        assert!(mac_bundle(root, root, &bin, "1.2.3<&>").is_err());
        mac_bundle(root, root, &bin, "1.2.3-beta.1+abc")?;
        let contents = root.join("Better Code.app/Contents");
        let plist = fs::read_to_string(contents.join("Info.plist"))?;
        assert_eq!(plist.matches("<string>1.2.3</string>").count(), 2);
        assert_eq!(
            fs::read(contents.join("Resources/better-code.icns"))?,
            b"icon"
        );
        assert_eq!(fs::read(contents.join("MacOS/better-code"))?, b"exe");
        Ok(())
    }

    #[test]
    fn zip_keeps_version_and_relative_names() -> Result<()> {
        let temp = tempfile::tempdir()?;
        let name = "better-code-1.2.3-beta.1-x86_64-pc-windows-msvc";
        let folder = temp.path().join(name);
        fs::create_dir(&folder)?;
        fs::write(folder.join("better-code.exe"), b"exe")?;
        let path = zip(&folder, name)?;
        assert_eq!(path, temp.path().join(format!("{name}.zip")));
        let mut reader = zip::ZipArchive::new(File::open(path)?)?;
        let mut bytes = Vec::new();
        reader
            .by_name(&format!("{name}/better-code.exe"))?
            .read_to_end(&mut bytes)?;
        assert_eq!(bytes, b"exe");
        Ok(())
    }

    #[test]
    fn tar_marks_only_the_program_executable() -> Result<()> {
        let temp = tempfile::tempdir()?;
        let name = "better-code-1.2.3-x86_64-unknown-linux-gnu";
        let folder = temp.path().join(name);
        fs::create_dir(&folder)?;
        fs::write(folder.join("better-code"), b"exe")?;
        fs::write(folder.join("README.txt"), b"text")?;
        let path = tar_gz(&folder, name)?;
        assert_eq!(path, temp.path().join(format!("{name}.tar.gz")));
        let mut reader = tar::Archive::new(flate2::read::GzDecoder::new(File::open(path)?));
        let mut modes = std::collections::BTreeMap::new();
        for entry in reader.entries()? {
            let entry = entry?;
            modes.insert(entry.path()?.into_owned(), entry.header().mode()?);
        }
        let root = Path::new(name);
        assert_eq!(modes[&root.join("better-code")], 0o755);
        assert_eq!(modes[&root.join("README.txt")], 0o644);
        Ok(())
    }
}
