use bc_update::{Release, Target, VerifiedManifest, VerifyError, verify_manifest};
use ring::signature::{Ed25519KeyPair, KeyPair};
use semver::Version;
use serde_json::{Value, json};

const SAMPLE: &[u8] = include_bytes!("fixtures/update-v1.json");
const RELEASE: Release<'static> = Release {
    tag: "v0.10.0",
    draft: false,
    prerelease: false,
};
const INSTALLED: Version = Version::new(0, 9, 9);
const WINDOWS: &str = "x86_64-pc-windows-msvc";

fn target(triple: &str) -> Target {
    Target {
        triple: triple.into(),
        installation: "velopack".into(),
    }
}

fn test_key(seed: u8) -> Ed25519KeyPair {
    Ed25519KeyPair::from_seed_unchecked(&[seed; 32]).unwrap()
}

fn public_key(key: &Ed25519KeyPair) -> [u8; 32] {
    key.public_key().as_ref().try_into().unwrap()
}

// Re-sign every malformed fixture so validation is exercised beyond the signature.
fn signed(
    bytes: &[u8],
    release: Release<'_>,
    installed: &Version,
    target: &Target,
) -> Result<VerifiedManifest, VerifyError> {
    let key = test_key(1);
    verify_manifest(
        bytes,
        key.sign(bytes).as_ref(),
        &[public_key(&key)],
        release,
        installed,
        target,
    )
}

fn rejects_change(edit: impl FnOnce(&mut Value), expected: VerifyError) {
    let mut value = serde_json::from_slice(SAMPLE).unwrap();
    edit(&mut value);
    let bytes = serde_json::to_vec(&value).unwrap();
    assert_eq!(
        signed(&bytes, RELEASE, &INSTALLED, &target(WINDOWS)).unwrap_err(),
        expected
    );
}

#[test]
fn selects_each_signed_pair_and_orders_versions_numerically() {
    for (triple, suffix) in [
        ("x86_64-unknown-linux-gnu", "linux-x64"),
        (WINDOWS, "win-x64"),
        ("aarch64-apple-darwin", "osx-arm64"),
    ] {
        let update = signed(SAMPLE, RELEASE, &INSTALLED, &target(triple)).unwrap();
        assert_eq!(update.version(), &Version::new(0, 10, 0));
        let package = format!("sample full package {suffix}");
        let name = format!("BetterCode-{suffix}-0.10.0-full.nupkg");
        assert_eq!(update.package().size(), package.len() as u64);
        update.package().verify(&name, package.as_bytes()).unwrap();

        let size = package.len();
        let hash = hex::encode(ring::digest::digest(
            &ring::digest::SHA256,
            package.as_bytes(),
        ));
        let index = format!(
            r#"{{"Assets":[{{"Version":"0.10.0","Type":"Full","FileName":"{name}","Size":{size},"SHA256":"{hash}"}}]}}"#
        );
        update
            .index()
            .unwrap()
            .verify(&format!("releases.{suffix}.json"), index.as_bytes())
            .unwrap();
    }
}

#[test]
fn signature_authenticates_exact_bytes_and_requires_a_pinned_key() {
    let key = test_key(1);
    let trusted = public_key(&key);
    let other = public_key(&test_key(2));
    let signature = key.sign(SAMPLE);
    let check = |bytes: &[u8], sig: &[u8], keys: &[[u8; 32]]| {
        verify_manifest(bytes, sig, keys, RELEASE, &INSTALLED, &target(WINDOWS))
    };
    let sig = signature.as_ref();
    check(SAMPLE, sig, &[other, trusted]).unwrap();
    let mut changed = SAMPLE.to_vec();
    changed.push(b' ');
    for result in [
        check(&changed, sig, &[trusted]),
        check(SAMPLE, &sig[..63], &[trusted]),
        check(SAMPLE, sig, &[]),
        check(SAMPLE, sig, &[other]),
        check(b"not JSON", sig, &[trusted]),
    ] {
        assert_eq!(result.unwrap_err(), VerifyError::Signature);
    }
}

#[test]
fn rejects_wrong_os_cpu_abi_or_installation() {
    for client in [
        target("x86_64-apple-darwin"),
        target("aarch64-pc-windows-msvc"),
        target("x86_64-pc-windows-gnu"),
        Target {
            installation: "portable".into(),
            ..target(WINDOWS)
        },
    ] {
        assert_eq!(
            signed(SAMPLE, RELEASE, &INSTALLED, &client).unwrap_err(),
            VerifyError::NoPackage
        );
    }
}

#[test]
fn requires_same_product_tag_and_version_on_a_stable_release() {
    for (field, value) in [
        ("product", "other"),
        ("tag", "v0.10.1"),
        ("version", "0.10.1"),
    ] {
        rejects_change(|v| v[field] = json!(value), VerifyError::ReleaseMismatch);
    }
    let check = |release| signed(SAMPLE, release, &INSTALLED, &target(WINDOWS)).unwrap_err();
    assert_eq!(
        check(Release {
            tag: "v0.11.0",
            ..RELEASE
        }),
        VerifyError::ReleaseMismatch
    );
    assert_eq!(
        check(Release {
            draft: true,
            ..RELEASE
        }),
        VerifyError::Unstable
    );
    assert_eq!(
        check(Release {
            prerelease: true,
            ..RELEASE
        }),
        VerifyError::Unstable
    );
    rejects_change(|v| v["channel"] = json!("beta"), VerifyError::Unstable);
    rejects_change(
        |v| v["version"] = json!("0.10.0-rc.1"),
        VerifyError::Unstable,
    );
}

#[test]
fn refuses_replay_and_downgrade() {
    for version in [Version::new(0, 10, 0), Version::new(0, 11, 0)] {
        assert_eq!(
            signed(SAMPLE, RELEASE, &version, &target(WINDOWS)).unwrap_err(),
            VerifyError::NotNewer
        );
    }
}

#[test]
fn rejects_malformed_and_ambiguous_signed_data() {
    let duplicated = String::from_utf8_lossy(SAMPLE).replacen('{', r#"{"schema":1,"#, 1);
    for bytes in [b"{".as_slice(), duplicated.as_bytes()] {
        assert_eq!(
            signed(bytes, RELEASE, &INSTALLED, &target(WINDOWS)).unwrap_err(),
            VerifyError::Format
        );
    }
    for (path, value) in [
        ("/schema", json!(2)),
        ("/version", json!("0.10")),
        ("/version", json!("0.10.0+build")),
        ("/platforms", json!([])),
        ("/platforms/1/target", json!([WINDOWS, "velopack"])),
        ("/platforms/2/target/triple", json!(" ")),
        ("/platforms/0/index", Value::Null),
        ("/platforms/0/index/sha256", json!("aa")),
        ("/platforms/0/package/sha256", json!("x".repeat(64))),
        ("/platforms/1/package/size", json!(0)),
        ("/platforms/2/index/name", json!("Releases.Win-X64.json")),
        ("/platforms/2/target/triple", json!(WINDOWS)),
    ] {
        rejects_change(
            |v| *v.pointer_mut(path).unwrap() = value,
            VerifyError::Format,
        );
    }
}

#[test]
fn rejects_paths_and_device_names_even_when_signed() {
    for name in [
        "",
        "..",
        "../file",
        "/file",
        r"..\file",
        r"C:\file",
        "a:stream",
        "NUL.pkg",
        "com1.json",
        "file.",
    ] {
        rejects_change(
            |v| v["platforms"][1]["package"]["name"] = json!(name),
            VerifyError::Format,
        );
    }
}

#[test]
fn rejects_renamed_truncated_or_corrupted_files() {
    let update = signed(SAMPLE, RELEASE, &INSTALLED, &target(WINDOWS)).unwrap();
    let package = b"sample full package win-x64";
    let mut changed = *package;
    changed[0] ^= 1;
    let name = update.package().name();
    for result in [
        update.package().verify("other.nupkg", package),
        update.package().verify(name, &package[..package.len() - 1]),
        update.package().verify(name, &changed),
        update
            .index()
            .unwrap()
            .verify("releases.win-x64.json", &[0; 183]),
    ] {
        assert_eq!(result, Err(VerifyError::FileMismatch));
    }
}

fn archive_manifest(index: Option<Value>) -> Vec<u8> {
    let package = b"archive bytes";
    let mut platform = json!({
        "target": { "triple": WINDOWS, "installation": "archive" },
        "package": {
            "name": "better-code-0.10.0-x86_64-pc-windows-msvc.zip",
            "size": package.len(),
            "sha256": hex::encode(ring::digest::digest(&ring::digest::SHA256, package)),
        }
    });
    if let Some(index) = index {
        platform["index"] = index;
    }
    serde_json::to_vec(&json!({
        "schema": 1,
        "product": bc_update::PRODUCT,
        "version": "0.10.0",
        "channel": "stable",
        "tag": "v0.10.0",
        "platforms": [platform],
    }))
    .unwrap()
}

#[test]
fn archive_installations_have_no_index_and_stream_verification() {
    let client = Target {
        triple: WINDOWS.into(),
        installation: bc_update::ARCHIVE_INSTALLATION.into(),
    };
    let update = signed(&archive_manifest(None), RELEASE, &INSTALLED, &client).unwrap();
    assert!(update.index().is_none());
    let package = update.package();
    let name = package.name().to_owned();
    package
        .verify_reader(&name, b"archive bytes".as_slice())
        .unwrap();
    for (file, bytes) in [
        (name.as_str(), b"archive byte".as_slice()),
        (name.as_str(), b"archive bytes!".as_slice()),
        (name.as_str(), b"Archive bytes".as_slice()),
        ("other.zip", b"archive bytes".as_slice()),
    ] {
        assert_eq!(
            package.verify_reader(file, bytes),
            Err(VerifyError::FileMismatch)
        );
    }

    let index = json!({ "name": "index.json", "size": 1, "sha256": "00".repeat(32) });
    assert_eq!(
        signed(&archive_manifest(Some(index)), RELEASE, &INSTALLED, &client).unwrap_err(),
        VerifyError::Format
    );
}

#[test]
fn packages_cannot_reuse_the_manifest_names() {
    for name in ["update-v1.json", "UPDATE-V1.JSON.sig"] {
        rejects_change(
            |v| v["platforms"][1]["package"]["name"] = json!(name),
            VerifyError::Format,
        );
    }
}
