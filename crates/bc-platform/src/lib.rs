//! Native launch policy, separate from ACP and the UI.
use anyhow::{Context, Result, ensure};
use bc_engine::{Launcher, Process, Profile, Workdir};
use bc_i18n::platform as t;
use process_wrap::tokio::{ChildWrapper, CommandWrap};
use std::process::Stdio;

pub mod attachments;
pub mod desktop_shortcut;
#[cfg(target_os = "macos")]
mod devices;
pub mod files;
pub mod git;
mod instructions;
pub mod lsp;
mod native;
mod node;
pub mod providers;
pub mod secrets;
pub mod terminal;
pub mod updates;

pub struct LocalLauncher;

/// The simulated devices of this computer, or `None` where there can be none.
/// `BETTER_CODE_AGENTS_DIR` and the data directory have no say in this: the
/// devices belong to Xcode.
pub fn devices() -> Option<std::sync::Arc<dyn bc_devices::Devices>> {
    #[cfg(target_os = "macos")]
    return Some(std::sync::Arc::new(devices::Simulators {
        program: std::env::current_exe().ok()?,
    }));
    #[cfg(not(target_os = "macos"))]
    None
}

/// Per-user configuration. Disposable profiles keep their own themes, too.
pub fn config_dir() -> Result<std::path::PathBuf> {
    if let Some(dir) = std::env::var_os("BETTER_CODE_DATA_DIR") {
        return Ok(std::path::PathBuf::from(dir).join("config"));
    }
    let base = directories::BaseDirs::new().context(t::no_config_folder())?;
    let config = base.config_dir();
    Ok(if cfg!(target_os = "macos") {
        config.join("BetterCode/config")
    } else if cfg!(windows) {
        config.join("BetterCode")
    } else {
        config.join("better-code")
    })
}

/// The language chosen in Settings → General, from `settings.json`. Read before
/// the database and by the Windows launcher, so it never fails: without a valid
/// choice it is English. The application reports a broken file separately.
pub fn saved_language() -> bc_i18n::Lang {
    config_dir().map_or_else(|_| Default::default(), |dir| language_in(&dir))
}

fn language_in(config: &std::path::Path) -> bc_i18n::Lang {
    use std::io::Read as _;
    let mut text = String::new();
    let path = config.join("settings.json");
    if !std::fs::symlink_metadata(&path).is_ok_and(|file| file.is_file()) {
        return Default::default();
    }
    std::fs::File::open(path)
        .and_then(|file| file.take(256 * 1024).read_to_string(&mut text))
        .ok()
        .and_then(|_| serde_json::from_str::<serde_json::Value>(&text).ok())
        .and_then(|settings| bc_i18n::Lang::from_code(settings.get("language")?.as_str()?))
        .unwrap_or_default()
}

/// Where `state.db` lives (the plan's `data` directory). `BETTER_CODE_DATA_DIR`
/// overrides it, e.g. for a disposable profile.
pub fn data_dir() -> Result<std::path::PathBuf> {
    if let Some(dir) = std::env::var_os("BETTER_CODE_DATA_DIR") {
        return Ok(dir.into());
    }
    let base = directories::BaseDirs::new().context(t::no_user_data_folder())?;
    let local = base.data_local_dir();
    Ok(if cfg!(any(windows, target_os = "macos")) {
        local.join("BetterCode/data")
    } else {
        local.join("better-code")
    })
}

/// Application logs, in the plan's `state` directory. Next to the database of
/// a disposable profile.
pub fn logs_dir() -> Result<std::path::PathBuf> {
    if let Some(dir) = std::env::var_os("BETTER_CODE_DATA_DIR") {
        return Ok(std::path::PathBuf::from(dir).join("logs"));
    }
    let base = directories::BaseDirs::new().context(t::no_user_data_folder())?;
    let local = base.data_local_dir();
    Ok(match base.state_dir() {
        Some(state) => state.join("better-code/logs"),
        None => local.join("BetterCode/state/logs"),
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
                t::project_missing(path.display())
            );
            Ok(path.clone())
        }
        Workdir::Scratch(thread) => {
            let path = scratch_dir(*thread)?;
            std::fs::create_dir_all(&path)
                .with_context(|| t::folder_not_created(path.display()))?;
            Ok(path)
        }
    }
}

impl Launcher for LocalLauncher {
    fn launch(&self, profile: Profile, workdir: &Workdir) -> Result<Process> {
        Self::launch_adapter(profile, workdir, None, None)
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
            let instructions = match &workdir {
                Workdir::Project(path)
                    if key
                        .as_ref()
                        .is_some_and(secrets::AdapterKey::hides_project_instructions) =>
                {
                    let path = path.clone();
                    match tokio::task::spawn_blocking(move || instructions::read(&path)).await {
                        Ok(Ok(text)) => text,
                        _ => {
                            tracing::warn!(event = "agent.instructions_failed");
                            None
                        }
                    }
                }
                _ => None,
            };
            Self::launch_adapter(profile, &workdir, key, instructions)
        })
    }
}

impl LocalLauncher {
    fn launch_adapter(
        profile: Profile,
        workdir: &Workdir,
        key: Option<secrets::AdapterKey>,
        instructions: Option<String>,
    ) -> Result<Process> {
        let directory = working_directory(workdir)?;
        let runtime = providers::runtime(profile)?;
        let node = runtime.node.map_err(providers::node_error)?;
        let adapter = runtime
            .adapter
            .with_context(|| t::adapter_missing(profile.name))?;
        if key.is_some() && !profile.supports_api_key_version(adapter.version(profile).as_deref()) {
            anyhow::bail!(t::adapter_for_key());
        }
        let start = adapter.command(node.as_ref(), profile.entry);
        let mut command = CommandWrap::with_new(&start.program, |cmd| {
            if let Some(node) = &node {
                node.apply_path(cmd);
            }
            cmd.args(&start.args)
                .args(profile.args)
                // Defaults only: a value the user exported wins.
                .envs(
                    profile
                        .env
                        .iter()
                        .copied()
                        .filter(|(key, _)| std::env::var_os(key).is_none()),
                )
                .envs(adapter.resources())
                .current_dir(&directory)
                .stdin(Stdio::piped())
                .stdout(Stdio::piped())
                .stderr(Stdio::piped());
        });
        providers::hidden(&mut command);

        let mut child = ChildGuard(secrets::spawn_adapter(
            command,
            key.as_ref(),
            instructions.as_deref(),
        )?);
        let input = child.0.stdin().take().context(t::no_stdin())?;
        let output = child.0.stdout().take().context(t::no_stdout())?;
        let mut errors = child.0.stderr().take().context(t::no_stderr())?;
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

#[cfg(test)]
mod language_tests {
    use super::language_in;
    use bc_i18n::Lang;

    #[test]
    fn only_a_valid_choice_changes_the_language() {
        let config = tempfile::tempdir().unwrap();
        assert_eq!(language_in(config.path()), Lang::English);
        for (text, lang) in [
            (r#"{"language":"pl"}"#, Lang::Polish),
            (r#"{"language":"en"}"#, Lang::English),
            (r#"{"language":"de"}"#, Lang::English),
            (r#"{"language":1}"#, Lang::English),
            ("{}", Lang::English),
            ("{broken", Lang::English),
        ] {
            std::fs::write(config.path().join("settings.json"), text).unwrap();
            assert_eq!(language_in(config.path()), lang, "{text}");
        }
    }
}
