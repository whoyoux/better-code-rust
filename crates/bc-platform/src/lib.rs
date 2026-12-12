//! Native launch policy, separate from ACP and the UI.
use anyhow::{Context, Result, ensure};
use bc_engine::{Launcher, Process, Profile};
use process_wrap::tokio::{ChildWrapper, CommandWrap, KillOnDrop};
use std::process::Stdio;

pub struct LocalLauncher;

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

struct ChildGuard(Box<dyn ChildWrapper>, tempfile::TempDir);

impl Drop for ChildGuard {
    fn drop(&mut self) {
        let _ = self.0.start_kill();
        // Windows keeps a process's working directory locked briefly after job termination.
        // Retry only sharing violations. TempDir handles nonempty directories at drop.
        #[cfg(windows)]
        for _ in 0..50 {
            match std::fs::remove_dir(self.1.path()) {
                Ok(()) => {
                    self.1.disable_cleanup(true);
                    break;
                }
                Err(e) if matches!(e.raw_os_error(), Some(5 | 32)) => {
                    std::thread::sleep(std::time::Duration::from_millis(5));
                }
                Err(_) => break,
            }
        }
    }
}

impl Launcher for LocalLauncher {
    fn launch_temporary(&self, profile: Profile) -> Result<Process> {
        let directory = tempfile::Builder::new().prefix("better-code-").tempdir()?;
        let base = directories::BaseDirs::new().context("Brak katalogu danych użytkownika.")?;
        let script = base
            .data_local_dir()
            .join("BetterCode/agents/v1/node_modules")
            .join(profile.entry);
        ensure!(
            script.is_file(),
            "Brak adaptera {}. Uruchom python scripts/install_agents.py.",
            profile.name
        );
        let node = which::which("node").context("Nie znaleziono Node.js w PATH.")?;
        let mut command = CommandWrap::with_new(node, |cmd| {
            cmd.arg(script)
                .args(profile.args)
                // Defaults only: a value the user exported wins.
                .envs(
                    profile
                        .env
                        .iter()
                        .copied()
                        .filter(|(key, _)| std::env::var_os(key).is_none()),
                )
                .current_dir(directory.path())
                .stdin(Stdio::piped())
                .stdout(Stdio::piped())
                .stderr(Stdio::piped());
        });
        command.wrap(KillOnDrop);
        #[cfg(windows)]
        {
            use process_wrap::tokio::{CreationFlags, JobObject};
            const CREATE_NO_WINDOW: u32 = 0x0800_0000;
            command
                .wrap(CreationFlags(CREATE_NO_WINDOW))
                .wrap(JobObject);
        }
        #[cfg(unix)]
        command.wrap(process_wrap::tokio::ProcessGroup::leader());

        let mut child = ChildGuard(
            command
                .spawn()
                .context("Nie udało się uruchomić adaptera ACP.")?,
            directory,
        );
        let input = child.0.stdin().take().context("Brak stdin")?;
        let output = child.0.stdout().take().context("Brak stdout")?;
        let mut errors = child.0.stderr().take().context("Brak stderr")?;
        // Never block a verbose child or persist credentials from its diagnostics.
        tokio::spawn(async move {
            let _ = tokio::io::copy(&mut errors, &mut tokio::io::sink()).await;
        });
        Ok(Process {
            directory: child.1.path().to_path_buf(),
            input: Box::new(input),
            output: Box::new(output),
            exit: Box::pin(async move { child.0.wait().await }),
        })
    }
}
