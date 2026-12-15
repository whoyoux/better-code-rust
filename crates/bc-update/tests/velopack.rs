//! The Velopack index handed to the installer must list exactly the signed package.
use bc_update::{
    Release, Target, VELOPACK_INSTALLATION, VerifiedManifest, VerifyError, velopack_channel,
    verify_manifest, verify_velopack_index,
};
use ring::signature::{Ed25519KeyPair, KeyPair};
use semver::Version;
use serde_json::{Value, json};

const TRIPLE: &str = "x86_64-pc-windows-msvc";
const PACKAGE: &str = "better-code-0.3.0-x86_64-pc-windows-msvc-full.nupkg";
const INDEX: &str = "releases.x86_64-pc-windows-msvc.json";
const PACKAGE_BYTES: &[u8] = b"full package";

fn sha256(bytes: &[u8]) -> String {
    hex::encode(ring::digest::digest(&ring::digest::SHA256, bytes))
}

/// The index exactly as `vpk pack` writes it.
fn feed() -> Value {
    json!({"Assets": [{
        "PackageId": "better-code",
        "Version": "0.3.0",
        "Type": "Full",
        "FileName": PACKAGE,
        "SHA1": "0A70E3C376D73E348BF573F32CE2E42949515567",
        "SHA256": sha256(PACKAGE_BYTES).to_uppercase(),
        "Size": PACKAGE_BYTES.len(),
    }]})
}

fn verified(index: &[u8], index_name: &str) -> Result<VerifiedManifest, VerifyError> {
    let manifest = serde_json::to_vec(&json!({
        "schema": 1,
        "product": bc_update::PRODUCT,
        "version": "0.3.0",
        "channel": "stable",
        "tag": "v0.3.0",
        "platforms": [{
            "target": { "triple": TRIPLE, "installation": VELOPACK_INSTALLATION },
            "index": { "name": index_name, "size": index.len(), "sha256": sha256(index) },
            "package": { "name": PACKAGE, "size": PACKAGE_BYTES.len(), "sha256": sha256(PACKAGE_BYTES) },
        }],
    }))
    .unwrap();
    let key = Ed25519KeyPair::from_seed_unchecked(&[3; 32]).unwrap();
    let public: [u8; 32] = key.public_key().as_ref().try_into().unwrap();
    verify_manifest(
        &manifest,
        key.sign(&manifest).as_ref(),
        &[public],
        Release {
            tag: "v0.3.0",
            draft: false,
            prerelease: false,
        },
        &Version::new(0, 2, 1),
        &Target {
            triple: TRIPLE.into(),
            installation: VELOPACK_INSTALLATION.into(),
        },
    )
}

fn check(feed: &Value) -> Result<String, VerifyError> {
    let bytes = serde_json::to_vec(feed).unwrap();
    let update = verified(&bytes, INDEX)?;
    let index = update.index().unwrap();
    verify_velopack_index(index, &bytes, update.package(), update.version()).map(str::to_owned)
}

#[test]
fn the_index_written_by_vpk_names_the_channel() {
    assert_eq!(check(&feed()).unwrap(), TRIPLE);
    // Release notes are optional fields of the same entry.
    let mut notes = feed();
    notes["Assets"][0]["NotesMarkdown"] = "Poprawki".into();
    notes["Assets"][0]["NotesHtml"] = "<p>Poprawki</p>".into();
    assert_eq!(check(&notes).unwrap(), TRIPLE);
}

#[test]
fn another_version_file_kind_or_hash_in_the_index_blocks_installation() {
    let edits: [(&str, Value); 9] = [
        ("Version", "0.3.1".into()),
        ("Version", "0.3.0+other".into()),
        ("Type", "Delta".into()),
        (
            "FileName",
            "better-code-0.3.1-x86_64-pc-windows-msvc-full.nupkg".into(),
        ),
        ("SHA256", sha256(b"other").into()),
        ("Size", (PACKAGE_BYTES.len() + 1).into()),
        ("PackageId", "../other".into()),
        ("PackageId", "other".into()),
        ("sha256", sha256(b"other").into()),
    ];
    for (field, value) in edits {
        let mut changed = feed();
        changed["Assets"][0][field] = value;
        assert_eq!(check(&changed), Err(VerifyError::IndexMismatch), "{field}");
    }
    // A second entry could be chosen by Velopack instead of the signed one.
    let mut two = feed();
    let mut newer = two["Assets"][0].clone();
    newer["Version"] = "9.0.0".into();
    two["Assets"].as_array_mut().unwrap().push(newer);
    assert_eq!(check(&two), Err(VerifyError::IndexMismatch));
    let mut none = feed();
    none["Assets"] = json!([]);
    assert_eq!(check(&none), Err(VerifyError::IndexMismatch));
    for broken in [json!({"assets": feed()["Assets"]}), json!([feed()])] {
        assert_eq!(check(&broken), Err(VerifyError::IndexMismatch));
    }
}

#[test]
fn changed_index_bytes_or_names_are_rejected() {
    let bytes = serde_json::to_vec(&feed()).unwrap();
    let update = verified(&bytes, INDEX).unwrap();
    let index = update.index().unwrap();
    let mut changed = bytes.clone();
    changed[3] ^= 1;
    assert_eq!(
        verify_velopack_index(index, &changed, update.package(), update.version()),
        Err(VerifyError::FileMismatch)
    );
    // Duplicate keys must not let two parsers read different entries.
    let text = String::from_utf8(bytes).unwrap();
    let duplicated = text.replacen(
        "\"Type\":\"Full\"",
        "\"Type\":\"Full\",\"Type\":\"Delta\"",
        1,
    );
    let update = verified(duplicated.as_bytes(), INDEX).unwrap();
    assert_eq!(
        verify_velopack_index(
            update.index().unwrap(),
            duplicated.as_bytes(),
            update.package(),
            update.version()
        ),
        Err(VerifyError::IndexMismatch)
    );
    for name in [
        "releases.json",
        "RELEASES-win",
        "releases.a.b.json",
        "feed.json",
    ] {
        let update = verified(text.as_bytes(), name).unwrap();
        let index = update.index().unwrap();
        assert_eq!(velopack_channel(index), None, "{name}");
        assert_eq!(
            verify_velopack_index(index, text.as_bytes(), update.package(), update.version()),
            Err(VerifyError::IndexMismatch)
        );
    }
}
