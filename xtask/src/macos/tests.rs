use super::credentials::{SECRET_NAMES, Secrets, api_key_pem};
use super::*;
use anyhow::bail;
use base64::{Engine as _, engine::general_purpose::STANDARD};

fn fixture_key() -> String {
    // An empty placeholder with the ASN.1 header of an Apple key.
    let mut der = vec![0x30, 0x81, 147];
    der.extend(b"\x02\x01\x00\x30\x13\x06\x07\x2a\x86\x48\xce\x3d\x02\x01\x06\x08\x2a\x86\x48\xce\x3d\x03\x01\x07");
    der.resize(150, 0);
    STANDARD.encode(der)
}

#[test]
fn normalizes_pem_and_rejects_bad_keys_without_disclosing_them() {
    let body = fixture_key();
    let pem = api_key_pem(&format!(
        "-----BEGIN PRIVATE KEY----- {body} -----END PRIVATE KEY-----"
    ))
    .unwrap();
    assert_eq!(pem, api_key_pem(&body).unwrap());
    assert_eq!(pem, api_key_pem(&pem).unwrap());
    assert!(pem.lines().all(|line| line.len() <= 64));
    let lines: Vec<_> = pem.lines().collect();
    assert_eq!(lines[1..lines.len() - 1].join(""), body);
    for broken in [
        &body[..body.len() - 8],
        &STANDARD.encode([0; 150]),
        "not base64!",
    ] {
        let err = api_key_pem(broken).unwrap_err().to_string();
        assert!(!err.contains(&broken[..broken.len().min(32)]));
    }
}

fn args(cmd: &Command) -> Vec<String> {
    cmd.get_args()
        .map(|arg| arg.to_string_lossy().into_owned())
        .collect()
}

#[test]
fn signing_requires_credentials_and_hardened_runtime_before_submission() -> Result<()> {
    let dir = tempfile::tempdir()?;
    let package = |credentials: &[OsString], run: &mut Runner<'_>| {
        sign_and_package(
            dir.path(),
            dir.path(),
            Mode::Notarized,
            DEVELOPER_ID.as_ref(),
            credentials,
            run,
        )
    };
    let err = package(&[], &mut |_| panic!("unexpected command")).unwrap_err();
    assert!(err.to_string().contains("credentials"));
    let err = package(
        &["--keychain-profile".into(), "fixture".into()],
        &mut |cmd| {
            assert_eq!(cmd.get_program(), "codesign");
            let flags = args(cmd);
            assert!(flags.iter().any(|a| a == "--timestamp"));
            assert!(flags.windows(2).any(|a| a == ["--options", "runtime"]));
            bail!("signing failed")
        },
    )
    .unwrap_err();
    assert_eq!(err.to_string(), "signing failed");
    Ok(())
}

#[test]
fn rejection_blocks_stapling_and_publication() -> Result<()> {
    let dir = tempfile::tempdir()?;
    let dist = dir.path().join("dist");
    let mut submitted = false;
    let err = sign_and_package(
        dir.path(),
        &dist,
        Mode::Notarized,
        DEVELOPER_ID.as_ref(),
        &["--keychain-profile".into(), "fixture".into()],
        &mut |cmd| {
            assert!(!submitted, "should stop after rejection");
            if cmd.get_program() == "xcrun" {
                assert_eq!(&args(cmd)[..2], ["notarytool", "submit"]);
                submitted = true;
                return Ok(br#"{"status":"Invalid","id":"example"}"#.to_vec());
            }
            Ok(Vec::new())
        },
    )
    .unwrap_err();
    assert!(submitted);
    assert!(err.to_string().contains("Invalid"));
    assert_eq!(fs::read_dir(dist)?.count(), 0);
    Ok(())
}

#[test]
fn published_zip_must_pass_gatekeeper_after_extraction() -> Result<()> {
    let dir = tempfile::tempdir()?;
    let dist = dir.path().join("dist");
    let mut verified = Vec::new();
    let mut stapler = Vec::new();
    let err = sign_and_package(
        dir.path(),
        &dist,
        Mode::Notarized,
        DEVELOPER_ID.as_ref(),
        &["--keychain-profile".into(), "fixture".into()],
        &mut |cmd| {
            let flags = args(cmd);
            match cmd.get_program().to_str().unwrap() {
                "codesign" if flags[0] == "--verify" => {
                    assert!(flags.windows(2).any(|a| a == ["-R", REQUIREMENT]));
                    verified.push(flags.last().unwrap().clone());
                }
                "xcrun" if flags[0] == "notarytool" => {
                    return Ok(br#"{"status":"Accepted"}"#.to_vec());
                }
                "xcrun" => stapler.push(flags[1].clone()),
                "spctl" => {
                    assert_eq!(flags.last(), verified.last());
                    bail!("assessment rejected")
                }
                _ => {}
            }
            Ok(Vec::new())
        },
    )
    .unwrap_err();
    assert_eq!(err.to_string(), "assessment rejected");
    assert_eq!(stapler, ["staple", "validate"]);
    assert_eq!(verified.len(), 2);
    assert_ne!(verified[0], verified[1]);
    assert_eq!(fs::read_dir(dist)?.count(), 0);
    Ok(())
}

#[test]
fn ci_requires_apple_api_before_import() {
    let result = Secrets::load(Mode::Notarized, |name| match name {
        "CSC_LINK" | "CSC_KEY_PASSWORD" => Some("fake".into()),
        _ => None,
    });
    assert!(
        result
            .err()
            .unwrap()
            .to_string()
            .contains("APPLE_API_KEY_P8")
    );
}

#[test]
fn restores_keychain_and_deletes_credentials_even_when_signing_fails() -> Result<()> {
    let secrets = Secrets::load(Mode::DeveloperId, |_| Some("YQ==".into()))?;
    let mut commands = Vec::new();
    let err = secrets
        .with_keychain(
            &mut |cmd| {
                for name in SECRET_NAMES {
                    assert!(
                        cmd.get_envs()
                            .any(|(key, value)| key == name && value.is_none())
                    );
                }
                commands.push(args(cmd));
                Ok(br#""/user/login keychain""#.to_vec())
            },
            |_, _| bail!("signing failed"),
        )
        .unwrap_err();
    assert_eq!(err.to_string(), "signing failed");
    let deletion = commands.pop().unwrap();
    assert_eq!(deletion[0], "delete-keychain");
    assert!(
        !Path::new(deletion.last().unwrap())
            .parent()
            .unwrap()
            .exists()
    );
    assert_eq!(
        commands.pop().unwrap(),
        ["list-keychains", "-d", "user", "-s", "/user/login keychain"]
    );
    Ok(())
}
