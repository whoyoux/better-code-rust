//! The signed `update-v1.json` of a release (§6.14, DSK-03b).
//!
//! The private key comes only from [`KEY_ENV`]. It is never printed, never
//! accepted as an argument and never passed to a child process.
use anyhow::{Context, Result, bail, ensure};
use base64::{Engine as _, engine::general_purpose::STANDARD};
use bc_update::{
    ARCHIVE_INSTALLATION, MANIFEST_NAME, PRODUCT, Release, SIGNATURE_SUFFIX, Target,
    verify_manifest,
};
use ring::{
    rand::SystemRandom,
    signature::{Ed25519KeyPair, KeyPair},
};
use semver::Version;
use serde_json::json;
use sha2::{Digest, Sha256};
use std::{
    collections::BTreeMap,
    fs::{self, File, OpenOptions},
    io::{self, Write},
    path::{Path, PathBuf},
};

/// The GitHub secret and environment variable with the base64 PKCS#8 key.
pub const KEY_ENV: &str = "BC_UPDATE_SIGNING_KEY";
const APP: &str = "better-code";

struct Archive {
    triple: String,
    name: String,
    size: u64,
    sha256: String,
}

/// Write `update-v1.json` and its detached signature next to the archives.
pub fn manifest(tag: &str, dist: &Path, key: Option<&str>, out: &mut impl Write) -> Result<()> {
    let version = tag
        .strip_prefix('v')
        .and_then(|v| Version::parse(v).ok())
        .with_context(|| format!("Tag {tag:?} is not vMAJOR.MINOR.PATCH"))?;
    ensure!(
        version.pre.is_empty() && version.build.is_empty(),
        "Update manifests are only for stable versions, not {tag}"
    );
    let key = key.with_context(|| format!("{KEY_ENV} is not set"))?;
    let pair = parse_key(key)?;

    let archives = archives(dist, &version)?;
    let platforms: Vec<_> = archives
        .iter()
        .map(|a| {
            json!({
                "target": { "triple": a.triple, "installation": ARCHIVE_INSTALLATION },
                "package": { "name": a.name, "size": a.size, "sha256": a.sha256 },
            })
        })
        .collect();
    let mut bytes = serde_json::to_vec_pretty(&json!({
        "schema": 1,
        "product": PRODUCT,
        "version": version.to_string(),
        "channel": "stable",
        "tag": tag,
        "platforms": platforms,
    }))?;
    bytes.push(b'\n');
    let signature = pair.sign(&bytes);

    // The client must accept exactly these bytes for every platform.
    let public: [u8; 32] = pair.public_key().as_ref().try_into()?;
    let release = Release {
        tag,
        draft: false,
        prerelease: false,
    };
    for archive in &archives {
        let target = Target {
            triple: archive.triple.clone(),
            installation: ARCHIVE_INSTALLATION.into(),
        };
        let verified = verify_manifest(
            &bytes,
            signature.as_ref(),
            &[public],
            release,
            &Version::new(0, 0, 0),
            &target,
        )
        .with_context(|| format!("Manifest does not verify for {}", archive.triple))?;
        verified
            .package()
            .verify_reader(&archive.name, File::open(dist.join(&archive.name))?)
            .with_context(|| format!("{} changed while signing", archive.name))?;
    }

    let manifest = dist.join(MANIFEST_NAME);
    let sig = dist.join(format!("{MANIFEST_NAME}{SIGNATURE_SUFFIX}"));
    write_new(&manifest, &bytes)?;
    write_new(&sig, signature.as_ref())?;
    writeln!(out, "{}", manifest.display())?;
    writeln!(out, "{}", sig.display())?;
    writeln!(out, "Signed by public key {}", hex::encode(public))?;
    Ok(())
}

fn parse_key(key: &str) -> Result<Ed25519KeyPair> {
    // Never include the value or a decoding error derived from it.
    let der = STANDARD
        .decode(key.trim())
        .ok()
        .context("The update signing key is not base64")?;
    Ed25519KeyPair::from_pkcs8_maybe_unchecked(&der)
        .ok()
        .context("The update signing key is not an Ed25519 PKCS#8 key")
}

fn write_new(path: &Path, bytes: &[u8]) -> Result<()> {
    let mut file = OpenOptions::new()
        .write(true)
        .create_new(true)
        .open(path)
        .with_context(|| format!("Cannot create {}", path.display()))?;
    file.write_all(bytes)?;
    Ok(())
}

/// Each `better-code-VERSION-TRIPLE.{zip,tar.gz}` with its matching `.sha256`.
fn archives(dist: &Path, version: &Version) -> Result<Vec<Archive>> {
    let prefix = format!("{APP}-{version}-");
    let mut found = BTreeMap::new();
    for entry in fs::read_dir(dist).with_context(|| format!("Cannot read {}", dist.display()))? {
        let entry = entry?;
        let Some(name) = entry.file_name().to_str().map(str::to_owned) else {
            continue;
        };
        let Some(rest) = name.strip_prefix(&prefix) else {
            continue;
        };
        let Some(triple) = [".zip", ".tar.gz"]
            .iter()
            .find_map(|ext| rest.strip_suffix(ext))
        else {
            continue;
        };
        ensure!(
            !triple.is_empty()
                && triple
                    .bytes()
                    .all(|c| c.is_ascii_alphanumeric() || b"_-".contains(&c)),
            "Unexpected archive name {name}"
        );
        ensure!(entry.file_type()?.is_file(), "{name} is not a file");
        let path = entry.path();
        let mut digest = Sha256::new();
        let size = io::copy(&mut File::open(&path)?, &mut digest)?;
        let sha256 = format!("{:x}", digest.finalize());
        let published = fs::read_to_string(dist.join(format!("{name}.sha256")))
            .with_context(|| format!("Missing {name}.sha256"))?;
        ensure!(
            published == format!("{sha256}  {name}\n"),
            "{name}.sha256 does not match the archive"
        );
        ensure!(size > 0, "{name} is empty");
        let archive = Archive {
            triple: triple.to_owned(),
            name: name.clone(),
            size,
            sha256,
        };
        if found.insert(triple.to_owned(), archive).is_some() {
            bail!("More than one archive for {triple}");
        }
    }
    ensure!(
        !found.is_empty(),
        "No {prefix}*.zip or .tar.gz in {}",
        dist.display()
    );
    Ok(found.into_values().collect())
}

/// Create a new key pair. Only the public key is printed.
pub fn keygen(path: &Path, repo: &Path, out: &mut impl Write) -> Result<()> {
    let parent = match path.parent() {
        Some(p) if !p.as_os_str().is_empty() => p,
        _ => Path::new("."),
    };
    let parent = parent
        .canonicalize()
        .with_context(|| format!("Missing directory {}", parent.display()))?;
    ensure!(
        !parent.starts_with(repo.canonicalize()?),
        "Write the private key outside the repository"
    );
    ensure!(path.file_name().is_some(), "Missing key file name");
    // Write and show the path as given. Canonical Windows paths start with \\?\.
    let path = path.to_owned();

    let document = Ed25519KeyPair::generate_pkcs8(&SystemRandom::new())
        .ok()
        .context("Cannot generate a key")?;
    let pair = Ed25519KeyPair::from_pkcs8(document.as_ref())
        .ok()
        .context("Cannot read the generated key")?;
    let file = private_file(&path)?;
    if let Err(error) = write_key(file, &STANDARD.encode(document.as_ref())) {
        let _ = fs::remove_file(&path);
        return Err(error);
    }

    let public = pair.public_key().as_ref();
    writeln!(out, "Public key: {}", hex::encode(public))?;
    let bytes: Vec<_> = public.iter().map(|b| format!("0x{b:02x}")).collect();
    writeln!(out, "Pin it in the client as [{}]", bytes.join(", "))?;
    writeln!(
        out,
        "Private key: {} (owner only). Store its contents as the GitHub secret {KEY_ENV}, e.g.\n  gh secret set {KEY_ENV} < \"{}\"",
        path.display(),
        path.display()
    )?;
    Ok(())
}

fn write_key(mut file: File, encoded: &str) -> Result<()> {
    file.write_all(encoded.as_bytes())?;
    file.write_all(b"\n")?;
    file.sync_all()?;
    Ok(())
}

/// An empty file readable only by its owner, restricted before the key is written.
fn private_file(path: &Path) -> Result<File> {
    let mut options = OpenOptions::new();
    options.write(true).create_new(true);
    #[cfg(unix)]
    std::os::unix::fs::OpenOptionsExt::mode(&mut options, 0o600);
    let file = options
        .open(path)
        .with_context(|| format!("Cannot create {} (it must not exist)", path.display()))?;
    #[cfg(windows)]
    if let Err(error) = restrict_windows(path) {
        drop(file);
        let _ = fs::remove_file(path);
        return Err(error);
    }
    Ok(file)
}

#[cfg(windows)]
fn restrict_windows(path: &Path) -> Result<()> {
    use std::process::{Command, Stdio};
    let user = Command::new("whoami").stderr(Stdio::inherit()).output()?;
    ensure!(user.status.success(), "whoami failed");
    let user = String::from_utf8(user.stdout)?.trim().to_owned();
    ensure!(!user.is_empty(), "whoami returned no user");
    let status = Command::new("icacls")
        .arg(path)
        .args(["/inheritance:r", "/grant:r"])
        .arg(format!("{user}:F"))
        .stdout(Stdio::null())
        .status()?;
    ensure!(status.success(), "icacls could not restrict the key file");
    Ok(())
}

pub fn parse_manifest_args(args: &[String]) -> Result<(String, PathBuf)> {
    let mut tag = None;
    let mut dist = None;
    let mut args = args.iter();
    while let Some(flag) = args.next() {
        let value = args
            .next()
            .filter(|v| !v.is_empty() && !v.starts_with("--"))
            .with_context(|| format!("Missing value for {flag}"))?;
        match flag.as_str() {
            "--tag" if tag.is_none() => tag = Some(value.clone()),
            "--dist" if dist.is_none() => dist = Some(PathBuf::from(value)),
            _ => bail!("Unknown or repeated argument {flag}"),
        }
    }
    Ok((
        tag.context("Missing --tag")?,
        dist.unwrap_or_else(|| "dist".into()),
    ))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn test_key() -> String {
        let doc = Ed25519KeyPair::generate_pkcs8(&SystemRandom::new()).unwrap();
        STANDARD.encode(doc.as_ref())
    }

    fn public_of(key: &str) -> [u8; 32] {
        parse_key(key)
            .unwrap()
            .public_key()
            .as_ref()
            .try_into()
            .unwrap()
    }

    /// Archives published exactly as `cargo xtask release` does.
    fn dist(version: &str, triples: &[(&str, &str)]) -> Result<tempfile::TempDir> {
        let dist = tempfile::tempdir()?;
        let scratch = tempfile::tempdir()?;
        for (triple, ext) in triples {
            let archive = scratch
                .path()
                .join(format!("{APP}-{version}-{triple}.{ext}"));
            fs::write(&archive, format!("archive for {triple}"))?;
            crate::publish(&archive, dist.path())?;
        }
        fs::write(dist.path().join("unrelated.txt"), b"x")?;
        Ok(dist)
    }

    const TRIPLES: [(&str, &str); 3] = [
        ("x86_64-pc-windows-msvc", "zip"),
        ("aarch64-apple-darwin", "zip"),
        ("x86_64-unknown-linux-gnu", "tar.gz"),
    ];

    #[test]
    fn manifest_from_archives_verifies_with_bc_update() -> Result<()> {
        let dist = dist("1.4.0", &TRIPLES)?;
        let key = test_key();
        let mut out = Vec::new();
        manifest("v1.4.0", dist.path(), Some(&key), &mut out)?;
        let out = String::from_utf8(out)?;
        assert!(!out.contains(key.trim()));
        assert!(!out.contains(&key[key.len() - 24..]));
        assert!(out.contains(&hex::encode(public_of(&key))));

        let bytes = fs::read(dist.path().join(MANIFEST_NAME))?;
        let sig = fs::read(dist.path().join("update-v1.json.sig"))?;
        assert_eq!(sig.len(), bc_update::SIGNATURE_LEN);
        let release = Release {
            tag: "v1.4.0",
            draft: false,
            prerelease: false,
        };
        for (triple, ext) in TRIPLES {
            let target = Target {
                triple: triple.into(),
                installation: ARCHIVE_INSTALLATION.into(),
            };
            let installed = Version::new(1, 3, 9);
            let update = verify_manifest(
                &bytes,
                &sig,
                &[public_of(&key)],
                release,
                &installed,
                &target,
            )?;
            let name = format!("{APP}-1.4.0-{triple}.{ext}");
            update
                .package()
                .verify(&name, format!("archive for {triple}").as_bytes())?;
            assert!(update.index().is_none());
            // Another key, a changed byte or the same version must not verify.
            let other = public_of(&test_key());
            assert!(verify_manifest(&bytes, &sig, &[other], release, &installed, &target).is_err());
            let mut changed = bytes.clone();
            changed[10] ^= 1;
            assert!(
                verify_manifest(
                    &changed,
                    &sig,
                    &[public_of(&key)],
                    release,
                    &installed,
                    &target
                )
                .is_err()
            );
        }
        // Never overwrite an existing manifest.
        assert!(manifest("v1.4.0", dist.path(), Some(&key), &mut Vec::new()).is_err());
        Ok(())
    }

    #[test]
    fn refuses_missing_or_mismatched_inputs_without_disclosing_the_key() -> Result<()> {
        let key = test_key();
        let dist = dist("1.4.0", &TRIPLES[..1])?;
        for (tag, key) in [
            ("v1.4.0", None),
            ("v1.4.0-rc.1", Some(key.as_str())),
            ("1.4.0", Some(key.as_str())),
            ("v1.5.0", Some(key.as_str())),
        ] {
            assert!(manifest(tag, dist.path(), key, &mut Vec::new()).is_err());
        }
        let bad = format!("{}AAAA", &key[..key.len() - 12]);
        for broken in [bad.as_str(), "not base64!", &STANDARD.encode([7; 48])] {
            let err = format!(
                "{:#}",
                manifest("v1.4.0", dist.path(), Some(broken), &mut Vec::new()).unwrap_err()
            );
            assert!(!err.contains(&broken[..broken.len().min(16)]), "{err}");
        }

        let name = "better-code-1.4.0-x86_64-pc-windows-msvc.zip";
        fs::write(dist.path().join(name), b"replaced after checksum")?;
        let err = manifest("v1.4.0", dist.path(), Some(&key), &mut Vec::new()).unwrap_err();
        assert!(err.to_string().contains(".sha256"));
        fs::remove_file(dist.path().join(format!("{name}.sha256")))?;
        assert!(manifest("v1.4.0", dist.path(), Some(&key), &mut Vec::new()).is_err());
        assert!(!dist.path().join(MANIFEST_NAME).exists());
        Ok(())
    }

    #[test]
    fn keygen_prints_only_the_public_key_and_restricts_the_file() -> Result<()> {
        let home = tempfile::tempdir()?;
        let repo = home.path().join("repo");
        fs::create_dir(&repo)?;
        assert!(keygen(&repo.join("key"), &repo, &mut Vec::new()).is_err());
        assert!(!repo.join("key").exists());

        let path = home.path().join("update-signing.key");
        let mut out = Vec::new();
        keygen(&path, &repo, &mut out)?;
        let out = String::from_utf8(out)?;
        let key = fs::read_to_string(&path)?;
        assert!(!out.contains(key.trim()));
        assert!(!out.contains(&key.trim()[..24]));
        assert!(out.contains(&hex::encode(public_of(&key))));
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            assert_eq!(fs::metadata(&path)?.permissions().mode() & 0o777, 0o600);
        }
        // The key signs a manifest, and keygen never replaces an existing key.
        let dist = dist("2.0.0", &TRIPLES[..1])?;
        manifest("v2.0.0", dist.path(), Some(&key), &mut Vec::new())?;
        assert!(keygen(&path, &repo, &mut Vec::new()).is_err());
        assert_eq!(fs::read_to_string(&path)?, key);
        Ok(())
    }

    #[test]
    fn parses_manifest_arguments() {
        let args =
            |v: &[&str]| parse_manifest_args(&v.iter().map(|s| s.to_string()).collect::<Vec<_>>());
        assert_eq!(args(&["--tag", "v1.0.0"]).unwrap().1, PathBuf::from("dist"));
        assert!(args(&[]).is_err());
        assert!(args(&["--tag"]).is_err());
        assert!(args(&["--key", "secret"]).is_err());
        assert!(args(&["--tag", "v1", "--tag", "v2"]).is_err());
    }
}
