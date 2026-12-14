//! Native launch policy, separate from ACP and the UI.
use anyhow::{Context, Result, ensure};
use bc_engine::{Launcher, Process, Profile, Workdir};
use process_wrap::tokio::{ChildWrapper, CommandWrap};
use std::process::Stdio;

pub mod files;
pub mod git;
#[cfg(any(target_os = "macos", test))]
mod macos_node;
pub mod providers;
pub mod secrets;
pub mod updates;

pub struct LocalLauncher;

/// Per-user configuration. Disposable profiles keep their own themes, too.
pub fn config_dir() -> Result<std::path::PathBuf> {
    if let Some(dir) = std::env::var_os("BETTER_CODE_DATA_DIR") {
        return Ok(std::path::PathBuf::from(dir).join("config"));
    }
    let base = directories::BaseDirs::new().context("Brak katalogu konfiguracji.")?;
    let config = base.config_dir();
    Ok(if cfg!(target_os = "macos") {
        config.join("BetterCode/config")
    } else if cfg!(windows) {
        config.join("BetterCode")
    } else {
        config.join("better-code")
    })
}

/// Where `state.db` lives (the plan's `data` directory). `BETTER_CODE_DATA_DIR`
/// overrides it, e.g. for a disposable profile.
pub fn data_dir() -> Result<std::path::PathBuf> {
    if let Some(dir) = std::env::var_os("BETTER_CODE_DATA_DIR") {
        return Ok(dir.into());
    }
    let base = directories::BaseDirs::new().context("Brak katalogu danych użytkownika.")?;
    let local = base.data_local_dir();
    Ok(if cfg!(any(windows, target_os = "macos")) {
        local.join("BetterCode/data")
    } else {
        local.join("better-code")
    })
}

/// The own folder of a chat without a project, under `data/scratch`.
pub fn scratch_dir(thread: bc_core::ThreadId) -> Result<std::path::PathBuf> {
    Ok(data_dir()?
        .join("scratch")
        .join(format!("{:032x}", thread.0)))
}

struct ChildGuard(Box<dyn ChildWrapper>);

impl Drop for ChildGuard {
    fn drop(&mut self) {
        let _ = self.0.start_kill();
    }
}

/// The agent's working directory: the chosen project folder, or the thread's
/// own directory under `data/scratch`, kept so the agent can load its session.
fn working_directory(workdir: &Workdir) -> Result<std::path::PathBuf> {
    match workdir {
        Workdir::Project(path) => {
            ensure!(
                path.is_absolute() && path.is_dir(),
                "Folder projektu {} nie istnieje.",
                path.display()
            );
            Ok(path.clone())
        }
        Workdir::Scratch(thread) => {
            let path = scratch_dir(*thread)?;
            std::fs::create_dir_all(&path)
                .with_context(|| format!("Nie można utworzyć katalogu {}.", path.display()))?;
            Ok(path)
        }
    }
}

impl Launcher for LocalLauncher {
    fn launch(&self, profile: Profile, workdir: &Workdir) -> Result<Process> {
        Self::launch_adapter(profile, workdir, None)
    }

    fn launch_session(
        &self,
        profile: Profile,
        workdir: &Workdir,
    ) -> futures::future::BoxFuture<'static, Result<Process>> {
        let workdir = workdir.clone();
        Box::pin(async move {
            // A missing or locked store must not block a subscription
            // sign-in: start without a key and let the adapter report it.
            let key = secrets::adapter_key(profile).await.unwrap_or(None);
            Self::launch_adapter(profile, &workdir, key)
        })
    }
}

impl LocalLauncher {
    fn launch_adapter(
        profile: Profile,
        workdir: &Workdir,
        key: Option<secrets::AdapterKey>,
    ) -> Result<Process> {
        let directory = working_directory(workdir)?;
        let node = providers::find_node().map_err(providers::node_error)?;
        let adapter = providers::find_adapter(profile)?.with_context(|| {
            format!(
                "Brak adaptera {}. Otwórz Ustawienia → Dostawcy i zainstaluj adapter.",
                profile.name
            )
        })?;
        if key.is_some() && !profile.supports_api_key_version(adapter.version(profile).as_deref()) {
            anyhow::bail!(
                "Aby użyć klucza API, zainstaluj obsługiwaną wersję adaptera w Ustawieniach → Dostawcy."
            );
        }
        let mut command = CommandWrap::with_new(&node.program, |cmd| {
            node.apply_path(cmd);
            cmd.arg(adapter.script(profile.entry))
                .args(profile.args)
                // Defaults only: a value the user exported wins.
                .envs(
                    profile
                        .env
                        .iter()
                        .copied()
                        .filter(|(key, _)| std::env::var_os(key).is_none()),
                )
                .current_dir(&directory)
                .stdin(Stdio::piped())
                .stdout(Stdio::piped())
                .stderr(Stdio::piped());
        });
        providers::hidden(&mut command);

        let mut child = ChildGuard(secrets::spawn_adapter(command, key.as_ref())?);
        let input = child.0.stdin().take().context("Brak stdin")?;
        let output = child.0.stdout().take().context("Brak stdout")?;
        let mut errors = child.0.stderr().take().context("Brak stderr")?;
        // Never block a verbose child or persist credentials from its diagnostics.
        tokio::spawn(async move {
            let _ = tokio::io::copy(&mut errors, &mut tokio::io::sink()).await;
        });
        Ok(Process {
            directory,
            input: Box::new(input),
            output: secrets::protect_output(output, key),
            exit: Box::pin(async move { child.0.wait().await }),
        })
    }
}
