//! Two trial starts on a disposable DB, then a verified offline rollback.
//! All transitions run under state.lock. Velopack and download::prepare may
//! remove their own caches, so neither owns these files.
use super::{
    installer::{self, Checked, Expected},
    *,
};
use anyhow::{Context, Result, ensure};
use bc_engine::ReadyUpdate;
use serde_json::json;
use sha2::{Digest, Sha256};
use std::{
    fs::{self, File},
    io::{Read, Write},
    path::Path,
};

pub enum StartupAction {
    Restarting,
    Continue {
        confirmation: Option<Confirmation>,
        warning: Option<String>,
    },
}

fn normal(warning: Option<String>) -> StartupAction {
    StartupAction::Continue {
        confirmation: None,
        warning,
    }
}

fn digest(path: &Path) -> Result<String> {
    ensure!(
        fs::symlink_metadata(path)?.is_file(),
        "Nieprawidłowy plik bazy."
    );
    let mut file = File::open(path)?;
    let mut hash = Sha256::new();
    let mut buffer = [0; 65536];
    loop {
        let n = file.read(&mut buffer)?;
        if n == 0 {
            break;
        }
        hash.update(&buffer[..n]);
    }
    Ok(hash
        .finalize()
        .iter()
        .fold(String::with_capacity(64), |mut output, byte| {
            use std::fmt::Write;
            write!(output, "{byte:02x}").unwrap();
            output
        }))
}

fn unchanged(data: &Path, hash: &str) -> Result<()> {
    for suffix in ["-wal", "-shm", "-journal"] {
        ensure!(
            !data.join(format!("state.db{suffix}")).try_exists()?,
            "Baza zawiera dziennik. Zachowano obie wersje do naprawy."
        );
    }
    ensure!(
        digest(&data.join("state.db"))? == hash,
        "Baza zmieniła się po rozpoczęciu aktualizacji. Zachowano obie wersje do naprawy."
    );
    Ok(())
}

pub struct Confirmation {
    data: PathBuf,
    attempt: Value,
}

impl Confirmation {
    fn save(&self) -> Result<()> {
        let root = self.data.join("recovery");
        let temp = root.join("attempt.tmp");
        if temp.try_exists()? {
            fs::remove_file(&temp)?;
        }
        let mut file = File::create_new(&temp)?;
        file.write_all(&serde_json::to_vec(&self.attempt)?)?;
        file.sync_all()?;
        drop(file);
        fs::rename(temp, root.join("attempt.json"))?;
        Ok(())
    }

    fn finish(&self) -> Result<()> {
        let root = self.data.join("recovery");
        fs::remove_file(root.join("attempt.json"))?;
        let _ = fs::remove_file(root.join("snapshot.db"));
        Ok(())
    }

    /// The callback closes the trial database and atomically renames it
    /// onto state.db. A crash after the rename must never trigger rollback.
    pub fn confirm(mut self, promote: impl FnOnce() -> Result<()>) -> Result<()> {
        unchanged(
            &self.data,
            self.attempt["sha256"].as_str().context("Brak sumy bazy.")?,
        )?;
        ensure!(
            self.data.join("update-trial.db").is_file(),
            "Brak próbnej bazy."
        );
        self.attempt["promoting"] = true.into();
        self.save()?;
        promote()?;
        self.finish()
    }
}

/// Fetch the signed *installed* release before offering an automatic install.
/// The first installation may come from Setup.exe, with no local manifest.
/// The rollback can then proceed offline, even if Velopack prunes packages.
pub(super) async fn cache_previous(config: &UpdateConfig) -> Result<(), UpdateError> {
    let root = config.directory.with_file_name("recovery");
    let storage = |e: std::io::Error| UpdateError::Storage(e.kind().to_string());
    fs::create_dir_all(&root).map_err(storage)?;
    if !fs::symlink_metadata(&root).map_err(storage)?.is_dir()
        || root.join("attempt.json").try_exists().map_err(storage)?
    {
        return Err(UpdateError::Storage(
            "Nie można przygotować katalogu odzyskiwania.".into(),
        ));
    }
    let previous = GitHubSource::new(UpdateConfig {
        installed: Version::new(0, 0, 0),
        trusted_keys: config.trusted_keys.clone(),
        target: config.target.clone(),
        directory: root.join("packages"),
        releases_url: format!(
            "{}/tags/v{}",
            config.releases_url.trim_end_matches("/latest"),
            config.installed
        ),
        allow_loopback_http: config.allow_loopback_http,
    });
    let offer = previous
        .check_release()
        .await?
        .filter(|o| o.verified.version() == &config.installed)
        .ok_or_else(|| {
            UpdateError::Verification(
                "Brak podpisanej kopii bieżącej wersji do odzyskiwania.".into(),
            )
        })?;
    download::package(
        previous.http()?,
        &previous.config.directory,
        &offer,
        &|_| {},
    )
    .await?;
    let path = root.join("package-name");
    if path.try_exists().map_err(storage)? {
        fs::remove_file(&path).map_err(storage)?;
    }
    let mut name = File::create_new(path).map_err(storage)?;
    name.write_all(offer.verified.package().name().as_bytes())
        .map_err(storage)?;
    name.sync_all().map_err(storage)
}

fn recovery_package(expected: &Expected, from: &Version, name: &str) -> Result<Checked> {
    // A strict equality check replaces the normal newer-than-installed policy
    // only for the recorded previous version. All signature, platform, channel,
    // hash and index checks remain mandatory.
    let mut previous = expected.clone();
    previous.directory = expected
        .directory
        .with_file_name("recovery")
        .join("packages");
    previous.installed = Version::new(0, 0, 0);
    let tag = format!("v{from}");
    let package = previous.directory.join(&tag).join(name);
    let ready = ReadyUpdate {
        summary: UpdateSummary {
            tag,
            version: from.to_string(),
            size: 0,
            notes: String::new(),
        },
        package,
    };
    Ok(installer::check(&ready, &previous)?)
}

pub(super) fn stage(expected: &Expected, target: &Version) -> Result<()> {
    let data = expected
        .directory
        .parent()
        .context("Brak katalogu danych.")?;
    let root = data.join("recovery");
    ensure!(
        fs::symlink_metadata(&root)?.is_dir(),
        "Brak kopii poprzedniej wersji."
    );
    ensure!(
        !root.join("attempt.json").try_exists()?,
        "Trwa poprzednia aktualizacja."
    );
    ensure!(
        !blocked(&expected.directory, target)?,
        "Zablokowano wadliwe wydanie."
    );
    let name = String::from_utf8(installer::read_file(&root.join("package-name"), 1024)?)?;
    recovery_package(expected, &expected.installed, &name)?;
    let db = data.join("state.db");
    let hash = digest(&db)?;
    unchanged(data, &hash)?;
    let snapshot = root.join("snapshot.db");
    if snapshot.try_exists()? {
        fs::remove_file(&snapshot)?;
    }
    let mut output = File::create_new(&snapshot)?;
    std::io::copy(&mut File::open(db)?, &mut output)?;
    output.sync_all()?;
    drop(output);
    ensure!(
        digest(&snapshot)? == hash,
        "Nie udało się potwierdzić kopii bazy."
    );
    let id = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)?
        .as_nanos()
        .to_string();
    Confirmation {
        data: data.to_owned(),
        attempt: json!({
            "id":id, "from":expected.installed.to_string(), "to":target.to_string(),
            "starts":0, "package":name, "sha256":hash, "promoting":false
        }),
    }
    .save()
}

pub(super) fn blocked(directory: &Path, version: &Version) -> std::io::Result<bool> {
    directory
        .with_file_name("recovery")
        .join(format!("blocked-v{version}"))
        .try_exists()
}

/// `starts` counts the failure just recorded. From two, the next
/// start restores the previous version.
pub(super) fn failure_message(version: &str, starts: u64) -> String {
    if starts >= 2 {
        format!(
            "Wersja {version} znowu się nie uruchomiła. Następne uruchomienie Better Code przywróci poprzednią wersję."
        )
    } else {
        format!("Wersja {version} nie uruchomiła się. Uruchom Better Code ponownie.")
    }
}

/// What to tell the user when this process ends with an error: `Some` only
/// while `version` is on trial and its start has been counted.
pub fn failed_start(data: &Path, version: &str) -> Option<String> {
    let bytes = installer::read_file(&data.join("recovery/attempt.json"), 4096).ok()?;
    let attempt: Value = serde_json::from_slice(&bytes).ok()?;
    let starts = attempt["starts"].as_u64().filter(|starts| *starts > 0)?;
    if attempt["to"].as_str()? != version {
        return None;
    }
    // The new database is already in place: the next start keeps it.
    let promoted = attempt["promoting"] == true && !data.join("update-trial.db").exists();
    Some(failure_message(version, if promoted { 1 } else { starts }))
}

/// Called before SQLite is opened, with the exclusive store lock held.
pub fn begin_startup(data: &Path, version: &str) -> Result<StartupAction> {
    if !data.join("recovery/attempt.json").try_exists()? {
        return Ok(normal(None));
    }
    #[cfg(any(windows, target_os = "macos", target_os = "linux"))]
    if let Ok(config) = production_config(version)
        && config.target.installation == VELOPACK_INSTALLATION
    {
        let expected = config.expected();
        return begin(data, &expected, |checked| {
            installer::VelopackInstaller {
                expected: expected.clone(),
            }
            .hand_over(checked, true, true)?;
            Ok(())
        });
    }
    #[cfg(not(any(windows, target_os = "macos", target_os = "linux")))]
    let _ = version;
    anyhow::bail!("Dokończ aktualizację w zainstalowanej wersji Better Code.")
}

pub(super) fn begin(
    data: &Path,
    expected: &Expected,
    rollback: impl FnOnce(&Checked) -> Result<()>,
) -> Result<StartupAction> {
    let root = data.join("recovery");
    ensure!(
        fs::symlink_metadata(&root)?.is_dir(),
        "Katalog odzyskiwania jest nieprawidłowy."
    );
    let bytes = installer::read_file(&root.join("attempt.json"), 4096)?;
    let mut state = Confirmation {
        data: data.to_owned(),
        attempt: serde_json::from_slice(&bytes)?,
    };
    let field = |key: &str| {
        state.attempt[key]
            .as_str()
            .context("Nieprawidłowy znacznik aktualizacji.")
    };
    let from = Version::parse(field("from")?)?;
    let to = Version::parse(field("to")?)?;
    ensure!(
        from < to && !field("id")?.is_empty(),
        "Nieprawidłowy kierunek aktualizacji."
    );
    if state.attempt["promoting"]
        .as_bool()
        .context("Brak fazy próby.")?
        && !data.join("update-trial.db").try_exists()?
    {
        ensure!(
            expected.installed == to && data.join("state.db").is_file(),
            "Podmiana bazy wymaga naprawy."
        );
        state.finish()?;
        return Ok(normal(None));
    }
    let hash = field("sha256")?;
    unchanged(data, hash)?;
    if expected.installed == from {
        let warning = if blocked(&expected.directory, &to)? {
            format!(
                "Wersja {to} nie uruchomiła się. Przywrócono {from} i zablokowano wadliwą aktualizację."
            )
        } else {
            format!("Nie udało się zainstalować wersji {to}.")
        };
        state.finish()?;
        return Ok(normal(Some(warning)));
    }
    ensure!(
        expected.installed == to,
        "Próba aktualizacji dotyczy innej wersji."
    );
    let starts = state.attempt["starts"]
        .as_u64()
        .context("Brak licznika prób.")?;
    if starts >= 2 {
        ensure!(
            digest(&root.join("snapshot.db"))? == hash,
            "Uszkodzona kopia bazy."
        );
        let checked = recovery_package(expected, &from, field("package")?)?;
        let marker = root.join(format!("blocked-v{to}"));
        if !marker.try_exists()? {
            File::create_new(marker)?.sync_all()?;
        }
        // The live DB is still the untouched, checkpointed original.
        rollback(&checked)?;
        return Ok(StartupAction::Restarting);
    }
    state.attempt["starts"] = (starts + 1).into();
    state.attempt["promoting"] = false.into();
    state.save()?;
    Ok(StartupAction::Continue {
        confirmation: Some(state),
        warning: None,
    })
}
