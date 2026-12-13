//! Non-interactive installer for developers and CI. The desktop app uses Settings.
use anyhow::{Context, Result, ensure};
use bc_engine::Profile;
use bc_platform::providers;
use std::{fs, path::Path};
use tokio::sync::{mpsc, oneshot};

fn select(names: &[String]) -> Result<Vec<Profile>> {
    let profiles = bc_agent::PROFILES;
    for name in names {
        ensure!(
            profiles.iter().any(|profile| profile.id == name),
            "Unknown provider {name}. Choose from: {}",
            profiles.map(|profile| profile.id).join(", ")
        );
    }
    Ok(profiles
        .into_iter()
        .filter(|profile| names.is_empty() || names.iter().any(|name| name == profile.id))
        .collect())
}

/// Only the UI offers a repair/replacement with an explicit confirmation.
fn already_installed(target: &Path, profile: Profile) -> Result<bool> {
    if !target.try_exists()? && !target.is_symlink() {
        return Ok(false);
    }
    let (_, lock) = providers::manifest(profile).context("Missing adapter manifest")?;
    let installed = fs::read(target.join("package-lock.json"));
    ensure!(
        installed.is_ok_and(|bytes| bytes == lock.as_bytes()),
        "Different installation at {}. Move it aside to continue.",
        target.display()
    );
    Ok(true)
}

#[tokio::main(flavor = "current_thread")]
async fn main() -> Result<()> {
    let names = std::env::args().skip(1).collect::<Vec<_>>();
    for profile in select(&names)? {
        let plan = providers::install_plan(profile)?;
        if already_installed(&plan.target, profile)? {
            println!("Already installed in {}", plan.target.display());
            continue;
        }
        println!("Installing {} in {}", profile.id, plan.target.display());
        // Avoid forwarding raw npm diagnostics to CI logs.
        let (output, _) = mpsc::channel(1);
        let (_cancel, cancelled) = oneshot::channel();
        providers::install(plan, output, cancelled).await?;
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn validates_all_names_before_installing() {
        assert_eq!(select(&[]).unwrap().len(), bc_agent::PROFILES.len());
        let selected = select(&["kilo".into(), "kilo".into()]).unwrap();
        assert_eq!(selected.len(), 1);
        assert_eq!(selected[0].id, "kilo");
        assert!(select(&["kilo".into(), "missing".into()]).is_err());
    }

    #[test]
    fn only_a_matching_lock_is_skipped() -> Result<()> {
        let dir = tempfile::tempdir()?;
        let target = dir.path().join("adapter");
        let profile = bc_agent::PROFILES[0];
        assert!(!already_installed(&target, profile)?);
        fs::create_dir(&target)?;
        assert!(already_installed(&target, profile).is_err());
        let lock = target.join("package-lock.json");
        fs::write(&lock, "different")?;
        assert!(already_installed(&target, profile).is_err());
        assert_eq!(fs::read_to_string(&lock)?, "different");
        fs::write(&lock, providers::manifest(profile).unwrap().1)?;
        assert!(already_installed(&target, profile)?);
        Ok(())
    }
}
