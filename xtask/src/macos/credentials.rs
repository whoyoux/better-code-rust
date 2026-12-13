//! Credentials live only inside the isolated signing step on a disposable runner.
use super::{Mode, Runner, command};
use anyhow::{Context, Result, anyhow, ensure};
use base64::{Engine as _, engine::general_purpose::STANDARD};
use std::ffi::OsString;
use std::fs;
use uuid::Uuid;

pub(super) const SECRET_NAMES: [&str; 5] = [
    "CSC_LINK",
    "CSC_KEY_PASSWORD",
    "APPLE_API_KEY_P8",
    "APPLE_API_KEY_ID",
    "APPLE_API_ISSUER",
];

fn decode(text: &str, name: &str) -> Result<Vec<u8>> {
    let compact: String = text.split_whitespace().collect();
    STANDARD
        .decode(compact)
        .map_err(|_| anyhow!("{name} contains invalid base64"))
}

// Version and algorithm identifier in an App Store Connect EC P-256 PKCS#8 key.
const P256_ALGORITHM: &[u8] =
    b"\x02\x01\x00\x30\x13\x06\x07\x2a\x86\x48\xce\x3d\x02\x01\x06\x08\x2a\x86\x48\xce\x3d\x03\x01\x07";

pub(super) fn api_key_pem(text: &str) -> Result<String> {
    // Secrets pasted into a form may use spaces in place of newlines.
    let mut body = text.trim();
    if let Some(inner) = body.strip_prefix("-----BEGIN PRIVATE KEY-----") {
        body = inner
            .strip_suffix("-----END PRIVATE KEY-----")
            .context("Incomplete APPLE_API_KEY_P8 PEM")?;
    }
    let der = decode(body, "APPLE_API_KEY_P8")?;
    ensure!(
        der.starts_with(&[0x30, 0x81])
            && der.len() > 3
            && der.len() == 3 + usize::from(der[2])
            && der[3..].starts_with(P256_ALGORITHM),
        "APPLE_API_KEY_P8 is not a complete App Store Connect P-256 key"
    );
    let mut pem = String::from("-----BEGIN PRIVATE KEY-----\n");
    for chunk in der.chunks(48) {
        STANDARD.encode_string(chunk, &mut pem);
        pem.push('\n');
    }
    pem.push_str("-----END PRIVATE KEY-----\n");
    Ok(pem)
}

struct ApiKey {
    pem: String,
    id: String,
    issuer: String,
}

pub(super) struct Secrets {
    certificate: Vec<u8>,
    password: String,
    api: Option<ApiKey>,
}

impl Secrets {
    pub(super) fn load(mode: Mode, get: impl Fn(&str) -> Option<String>) -> Result<Self> {
        let required = |key: &str| {
            get(key)
                .filter(|s| !s.trim().is_empty())
                .with_context(|| format!("Missing Actions secret: {key}"))
        };
        let api = if mode == Mode::Notarized {
            Some(ApiKey {
                pem: api_key_pem(&required("APPLE_API_KEY_P8")?)?,
                id: required("APPLE_API_KEY_ID")?,
                issuer: required("APPLE_API_ISSUER")?,
            })
        } else {
            None
        };
        Ok(Self {
            certificate: decode(&required("CSC_LINK")?, "CSC_LINK")?,
            password: required("CSC_KEY_PASSWORD")?,
            api,
        })
    }

    pub(super) fn with_keychain(
        self,
        run: &mut Runner<'_>,
        sign: impl FnOnce(&[OsString], &mut Runner<'_>) -> Result<()>,
    ) -> Result<()> {
        let mut builder = tempfile::Builder::new();
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            builder.permissions(fs::Permissions::from_mode(0o700));
        }
        let temp = builder.prefix("better-code-signing-").tempdir()?;
        let cert = temp.path().join("developer.p12");
        fs::write(&cert, self.certificate)?;
        let mut args = Vec::new();
        if let Some(key) = self.api {
            let path = temp.path().join("notary.p8");
            fs::write(&path, key.pem)?;
            args = vec![
                "--key".into(),
                path.into_os_string(),
                "--key-id".into(),
                key.id.into(),
                "--issuer".into(),
                key.issuer.into(),
            ];
        }

        let keychain = temp.path().join("release.keychain-db");
        let password = Uuid::new_v4().simple().to_string();
        let list = ["list-keychains", "-d", "user"];
        let output = run(command("security").args(list))?;
        let old = shlex::split(std::str::from_utf8(&output)?).context("Invalid keychain list")?;
        run(command("security")
            .args(["create-keychain", "-p", &password])
            .arg(&keychain))?;
        let signed = (|| {
            run(command("security")
                .args(["unlock-keychain", "-p", &password])
                .arg(&keychain))?;
            run(command("security")
                .arg("import")
                .arg(&cert)
                .args([
                    "-P",
                    &self.password,
                    "-f",
                    "pkcs12",
                    "-T",
                    "/usr/bin/codesign",
                    "-k",
                ])
                .arg(&keychain))?;
            run(command("security")
                .args([
                    "set-key-partition-list",
                    "-S",
                    "apple-tool:,apple:,codesign:",
                    "-s",
                    "-k",
                    &password,
                ])
                .arg(&keychain))?;
            run(command("security")
                .args(list)
                .arg("-s")
                .arg(&keychain)
                .args(&old))?;
            sign(&args, run)
        })();

        // Attempt both operations, including when import, signing or restoration fails.
        let restored = run(command("security").args(list).arg("-s").args(&old));
        let deleted = run(command("security").arg("delete-keychain").arg(&keychain));
        restored.context("Cannot restore keychain search list")?;
        deleted.context("Cannot delete temporary signing keychain")?;
        signed
    }
}
