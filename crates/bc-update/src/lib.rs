//! Offline verification of Better Code's stable `update-v1.json`.
//!
//! The detached signature is 64 raw Ed25519 bytes over the original UTF-8
//! document. Supply public keys pinned in the client, never from a release.
//! During key rotation a signature from either pinned key is sufficient.
//!
//! An `archive` installation (the ZIP or tar.gz published today) has no
//! index. Every other installation kind, such as `velopack`, signs one.
//! A Velopack index is checked with [`verify_velopack_index`] before it is
//! handed to the installer.

use std::collections::HashSet;
use std::io::Read;

use ring::{digest, signature};
use semver::Version;
use serde::de::{MapAccess, Visitor, value::MapAccessDeserializer};
use serde::{Deserialize, Deserializer};
use thiserror::Error;

/// The `product` value of every Better Code manifest.
pub const PRODUCT: &str = "io.github.whoyoux.better-code";
/// The released asset name of the manifest. Its signature adds [`SIGNATURE_SUFFIX`].
pub const MANIFEST_NAME: &str = "update-v1.json";
pub const SIGNATURE_SUFFIX: &str = ".sig";
/// Plain ZIP or tar.gz packages without an installer index.
pub const ARCHIVE_INSTALLATION: &str = "archive";
/// A Velopack full package (`*-full.nupkg`) with its `releases.{channel}.json`.
pub const VELOPACK_INSTALLATION: &str = "velopack";
/// The Velopack package id, also the install folder `%LocalAppData%\better-code`.
/// It must differ from the data folder `%LocalAppData%\BetterCode`: removing
/// the installation deletes its whole folder.
pub const VELOPACK_PACK_ID: &str = "better-code";
/// The length of a detached Ed25519 signature.
pub const SIGNATURE_LEN: usize = 64;

/// Metadata returned by GitHub for the release containing the manifest.
#[derive(Clone, Copy, Debug)]
pub struct Release<'a> {
    pub tag: &'a str,
    pub draft: bool,
    pub prerelease: bool,
}

/// The client supplies its Rust target triple (including ABI) and installer.
#[derive(Clone, Debug, Deserialize, Eq, Hash, PartialEq)]
#[serde(deny_unknown_fields)]
pub struct Target {
    pub triple: String,
    pub installation: String,
}

#[derive(Debug, Error, Eq, PartialEq)]
pub enum VerifyError {
    #[error("manifest signature did not match any trusted key")]
    Signature,
    #[error("invalid update-v1.json")]
    Format,
    #[error("manifest belongs to a different product or release")]
    ReleaseMismatch,
    #[error("release is not stable")]
    Unstable,
    #[error("release is not newer than the installed version")]
    NotNewer,
    #[error("no package for this platform and installation")]
    NoPackage,
    #[error("file name, size or SHA-256 differs from the signed manifest")]
    FileMismatch,
    #[error("the installer index does not list exactly the signed package")]
    IndexMismatch,
}

// Serde's default struct visitor also accepts positional arrays. Require
// named fields in every signed record and preserve duplicate-key detection.
struct Object<T>(T);

impl<'de, T: Deserialize<'de>> Deserialize<'de> for Object<T> {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        struct ObjectVisitor<T>(std::marker::PhantomData<T>);

        impl<'de, T: Deserialize<'de>> Visitor<'de> for ObjectVisitor<T> {
            type Value = Object<T>;

            fn expecting(&self, f: &mut std::fmt::Formatter) -> std::fmt::Result {
                f.write_str("a JSON object")
            }

            fn visit_map<M: MapAccess<'de>>(self, map: M) -> Result<Self::Value, M::Error> {
                T::deserialize(MapAccessDeserializer::new(map)).map(Object)
            }
        }

        deserializer.deserialize_map(ObjectVisitor(std::marker::PhantomData))
    }
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Manifest {
    schema: u32,
    product: String,
    version: Version,
    channel: String,
    tag: String,
    platforms: Vec<Object<Platform>>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Platform {
    target: Object<Target>,
    #[serde(default)]
    index: Option<Object<Asset>>,
    package: Object<Asset>,
}

/// Signed metadata for one file. Check the bytes separately with [Asset::verify].
#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Asset {
    name: String,
    size: u64,
    #[serde(with = "hex")]
    sha256: [u8; 32],
}

impl Asset {
    pub fn name(&self) -> &str {
        &self.name
    }

    pub fn size(&self) -> u64 {
        self.size
    }

    pub fn sha256(&self) -> &[u8; 32] {
        &self.sha256
    }

    /// Also use this after resuming a partial download or recovering from disk.
    pub fn verify(&self, name: &str, bytes: &[u8]) -> Result<(), VerifyError> {
        if name != self.name
            || bytes.len() as u64 != self.size
            || digest::digest(&digest::SHA256, bytes).as_ref() != self.sha256
        {
            return Err(VerifyError::FileMismatch);
        }
        Ok(())
    }

    /// Stream a file from disk. Reads at most one byte past the signed size.
    pub fn verify_reader(&self, name: &str, reader: impl Read) -> Result<(), VerifyError> {
        if name != self.name {
            return Err(VerifyError::FileMismatch);
        }
        let mut reader = reader.take(self.size.saturating_add(1));
        let mut context = digest::Context::new(&digest::SHA256);
        let mut buffer = vec![0; 64 * 1024];
        let mut total = 0u64;
        loop {
            let read = match reader.read(&mut buffer) {
                Ok(0) => break,
                Ok(read) => read,
                Err(error) if error.kind() == std::io::ErrorKind::Interrupted => continue,
                Err(_) => return Err(VerifyError::FileMismatch),
            };
            total += read as u64;
            context.update(&buffer[..read]);
        }
        if total != self.size || context.finish().as_ref() != self.sha256 {
            return Err(VerifyError::FileMismatch);
        }
        Ok(())
    }
}

/// The signed files for one target. Verify each before use. An `archive`
/// installation has no index.
#[derive(Debug)]
pub struct VerifiedManifest {
    version: Version,
    index: Option<Asset>,
    package: Asset,
}

impl VerifiedManifest {
    pub fn version(&self) -> &Version {
        &self.version
    }

    pub fn index(&self) -> Option<&Asset> {
        self.index.as_ref()
    }

    pub fn package(&self) -> &Asset {
        &self.package
    }
}

pub fn verify_manifest(
    bytes: &[u8],
    signature: &[u8],
    trusted_keys: &[[u8; 32]],
    release: Release<'_>,
    installed: &Version,
    target: &Target,
) -> Result<VerifiedManifest, VerifyError> {
    if !trusted_keys.iter().any(|key| {
        signature::UnparsedPublicKey::new(&signature::ED25519, key)
            .verify(bytes, signature)
            .is_ok()
    }) {
        return Err(VerifyError::Signature);
    }

    let Object(manifest): Object<Manifest> =
        serde_json::from_slice(bytes).map_err(|_| VerifyError::Format)?;
    if manifest.schema != 1 || manifest.platforms.is_empty() || !manifest.version.build.is_empty() {
        return Err(VerifyError::Format);
    }
    if release.draft
        || release.prerelease
        || manifest.channel != "stable"
        || !manifest.version.pre.is_empty()
    {
        return Err(VerifyError::Unstable);
    }
    if manifest.product != PRODUCT
        || manifest.tag != release.tag
        || manifest.tag != format!("v{}", manifest.version)
    {
        return Err(VerifyError::ReleaseMismatch);
    }
    if !manifest.version.cmp_precedence(installed).is_gt() {
        return Err(VerifyError::NotNewer);
    }

    // Validate the entire manifest. A second entry must never silently
    // override the selected target or reuse its filenames on another OS.
    let mut targets = HashSet::new();
    // The manifest and its signature share the release with the packages.
    let mut names: HashSet<String> = [
        MANIFEST_NAME.to_owned(),
        format!("{MANIFEST_NAME}{SIGNATURE_SUFFIX}"),
    ]
    .into();
    let mut selected = None;
    for Object(platform) in manifest.platforms {
        let Platform {
            target: Object(candidate),
            index,
            package: Object(package),
        } = platform;
        let index = index.map(|Object(index)| index);
        if !valid_identifier(&candidate.triple)
            || !valid_identifier(&candidate.installation)
            || index.is_some() == (candidate.installation == ARCHIVE_INSTALLATION)
        {
            return Err(VerifyError::Format);
        }
        for asset in index.iter().chain([&package]) {
            if asset.size == 0
                || !safe_filename(&asset.name)
                || !names.insert(asset.name.to_ascii_lowercase())
            {
                return Err(VerifyError::Format);
            }
        }
        if &candidate == target {
            selected = Some((index, package));
        }
        if !targets.insert(candidate) {
            return Err(VerifyError::Format);
        }
    }
    let (index, package) = selected.ok_or(VerifyError::NoPackage)?;
    Ok(VerifiedManifest {
        version: manifest.version,
        index,
        package,
    })
}

fn valid_identifier(value: &str) -> bool {
    !value.is_empty()
        && value
            .bytes()
            .all(|c| c.is_ascii_alphanumeric() || b"_-".contains(&c))
}

fn safe_filename(name: &str) -> bool {
    // One portable ASCII path component, also when validated on another OS.
    if name.is_empty()
        || name.len() > 255
        || name.starts_with('.')
        || name.ends_with('.')
        || !name
            .bytes()
            .all(|c| c.is_ascii_alphanumeric() || b"._-".contains(&c))
    {
        return false;
    }
    let stem = name
        .split('.')
        .next()
        .unwrap_or_default()
        .to_ascii_uppercase();
    !matches!(stem.as_str(), "CON" | "NUL" | "AUX" | "PRN")
        && !matches!(
            stem.as_bytes(),
            [b'C', b'O', b'M', b'0'..=b'9'] | [b'L', b'P', b'T', b'0'..=b'9']
        )
}

/// The channel of a Velopack index named `releases.{channel}.json`.
pub fn velopack_channel(index: &Asset) -> Option<&str> {
    let channel = index
        .name
        .strip_prefix("releases.")?
        .strip_suffix(".json")?;
    valid_identifier(channel).then_some(channel)
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct VelopackFeed {
    #[serde(rename = "Assets")]
    assets: Vec<Object<VelopackAsset>>,
}

// Velopack reads these names case-insensitively. Accept only the exact
// spelling `vpk` writes, so both parsers see the same single entry.
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct VelopackAsset {
    #[serde(rename = "PackageId")]
    package_id: String,
    #[serde(rename = "Version")]
    version: String,
    #[serde(rename = "Type")]
    kind: String,
    #[serde(rename = "FileName")]
    file_name: String,
    #[serde(rename = "SHA1")]
    _sha1: String,
    #[serde(rename = "SHA256")]
    sha256: String,
    #[serde(rename = "Size")]
    size: u64,
    #[serde(rename = "NotesMarkdown", default)]
    _notes_markdown: Option<String>,
    #[serde(rename = "NotesHtml", default)]
    _notes_html: Option<String>,
}

/// Check the bytes of a signed Velopack index and require that it lists
/// exactly one asset: the signed `package`, as the full release of `version`.
/// Velopack then cannot pick another version, a delta or another file.
/// Returns the channel to request from Velopack.
pub fn verify_velopack_index<'a>(
    index: &'a Asset,
    bytes: &[u8],
    package: &Asset,
    version: &Version,
) -> Result<&'a str, VerifyError> {
    index.verify(&index.name, bytes)?;
    let channel = velopack_channel(index).ok_or(VerifyError::IndexMismatch)?;
    let Object(feed): Object<VelopackFeed> =
        serde_json::from_slice(bytes).map_err(|_| VerifyError::IndexMismatch)?;
    let [Object(asset)] = feed.assets.as_slice() else {
        return Err(VerifyError::IndexMismatch);
    };
    let listed = Version::parse(&asset.version).map_err(|_| VerifyError::IndexMismatch)?;
    let sha256 = hex::decode(&asset.sha256).map_err(|_| VerifyError::IndexMismatch)?;
    if asset.kind != "Full"
        || !valid_identifier(&asset.package_id)
        || listed != *version
        || asset.version != version.to_string()
        || asset.file_name != package.name
        || asset.size != package.size
        || sha256 != package.sha256
    {
        return Err(VerifyError::IndexMismatch);
    }
    Ok(channel)
}
