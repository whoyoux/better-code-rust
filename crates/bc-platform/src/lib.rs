//! Native launch policy, separate from ACP and the UI.
use anyhow::{Context, Result, ensure};
use bc_engine::{Launcher, Process, Profile, Workdir};
use process_wrap::tokio::{ChildWrapper, CommandWrap, KillOnDrop};
use std::process::Stdio;

#[cfg(any(target_os = "macos", test))]
mod macos_node;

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
            let path = data_dir()?
                .join("scratch")
                .join(format!("{:032x}", thread.0));
            std::fs::create_dir_all(&path)
                .with_context(|| format!("Nie można utworzyć katalogu {}.", path.display()))?;
            Ok(path)
        }
    }
}

impl Launcher for LocalLauncher {
    fn launch(&self, profile: Profile, workdir: &Workdir) -> Result<Process> {
        let directory = working_directory(workdir)?;
        let base = directories::BaseDirs::new().context("Brak katalogu danych użytkownika.")?;
        let script = base
            .data_local_dir()
            .join("BetterCode/agents/v1/node_modules")
            .join(profile.entry);
        ensure!(
            script.is_file(),
            "Brak adaptera {}. Uruchom install_agents.py z paczki wydania (w repozytorium: scripts/install_agents.py).",
            profile.name
        );
        #[cfg(target_os = "macos")]
        let (node, path) = macos_node::resolve(
            base.home_dir(),
            &std::env::var_os("PATH").unwrap_or_default(),
            |candidate| which::which(candidate).is_ok(),
        )?;
        #[cfg(not(target_os = "macos"))]
        let node = which::which("node").context("Nie znaleziono Node.js w PATH.")?;
        let mut command = CommandWrap::with_new(node, |cmd| {
            #[cfg(target_os = "macos")]
            cmd.env("PATH", path);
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
                .current_dir(&directory)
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
        );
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
            output: Box::new(output),
            exit: Box::pin(async move { child.0.wait().await }),
        })
    }
}
