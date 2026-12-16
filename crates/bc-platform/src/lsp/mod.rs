//! Language servers (PNL-16): which ones there are, where they are installed
//! and how they start. `server.rs` talks to a running one. The choice of the
//! TypeScript server: `docs/LANGUAGE-SERVERY.md`.
//!
//! To add a language: an entry in [`SERVERS`] and its archive in `native.rs`.
//!
//! A server reads a project, it never runs it. Before another server is
//! added, check that it loads no plugins or build scripts from the project;
//! one that does needs the user's trust in that project first (plan §6.7).
mod server;

use crate::{native, providers};
use anyhow::{Context, Result, ensure};
use bc_engine::{
    CodeProject, InstallEvent, InstallPlan, Installable, LanguageStatus, Languages, Process,
};
use bc_i18n::platform as t;
use futures::future::BoxFuture;
use process_wrap::tokio::CommandWrap;
use serde_json::{Value, json};
use std::{
    path::{Path, PathBuf},
    process::Stdio,
    sync::Arc,
};
use tokio::sync::{mpsc, oneshot};

struct Server {
    /// Also its folder under [`languages_dir`] and its archive in `native.rs`.
    id: &'static str,
    name: &'static str,
    license: &'static str,
    license_page: &'static str,
    extensions: &'static [&'static str],
    args: &'static [&'static str],
    /// The protocol's name of the language of a file with this extension.
    language: fn(&str) -> &'static str,
    /// The answer to `workspace/configuration`, for every section it names.
    settings: fn() -> Value,
}

const SERVERS: [Server; 1] = [Server {
    id: "typescript",
    name: "TypeScript, JavaScript",
    license: "Apache License 2.0",
    license_page: "https://github.com/microsoft/TypeScript/blob/v7.0.2/LICENSE.txt",
    extensions: &["ts", "tsx", "mts", "cts", "js", "jsx", "mjs", "cjs"],
    args: &["--lsp", "--stdio"],
    language: |extension| match extension {
        "tsx" => "typescriptreact",
        "jsx" => "javascriptreact",
        "js" | "mjs" | "cjs" => "javascript",
        _ => "typescript",
    },
    // On its own the server would download type packages with npm. Nothing is
    // downloaded without the user's consent; see also `launch`.
    settings: || {
        json!({
            "disableAutomaticTypeAcquisition": true,
            "tsserver": { "automaticTypeAcquisition": { "enabled": false } },
        })
    },
}];

fn server(id: &str) -> Result<&'static Server> {
    SERVERS
        .iter()
        .find(|server| server.id == id)
        .with_context(|| t::server_unknown(id))
}

/// Next to the agents' folder, or inside a separate one chosen for a trial.
fn languages_dir() -> Result<PathBuf> {
    let agents = providers::agents_dir()?;
    Ok(if std::env::var_os("BETTER_CODE_AGENTS_DIR").is_some() {
        agents.join("languages")
    } else {
        agents.with_file_name("languages")
    })
}

fn program(id: &str, folder: &Path) -> Option<PathBuf> {
    let program = native::program(id)?
        .split('/')
        .fold(folder.to_owned(), |path, part| path.join(part));
    program.is_file().then_some(program)
}

pub struct LocalLanguages;

impl Languages for LocalLanguages {
    fn list(&self) -> Vec<LanguageStatus> {
        let Ok(languages) = languages_dir() else {
            return Vec::new();
        };
        SERVERS
            .iter()
            .filter(|server| native::release(server.id).is_some())
            .map(|server| {
                let folder = languages.join(server.id);
                LanguageStatus {
                    id: server.id,
                    name: server.name,
                    extensions: server.extensions,
                    license: server.license,
                    license_page: server.license_page,
                    installed: program(server.id, &folder)
                        .and_then(|_| native::installed_version(&folder)),
                    folder,
                }
            })
            .collect()
    }

    fn install_plan(&self, id: &str) -> Result<InstallPlan> {
        let server = server(id)?;
        let release = native::release(server.id).with_context(|| t::server_unknown(id))?;
        Ok(release.plan(
            Installable::Language(server.id),
            languages_dir()?.join(server.id),
        ))
    }

    fn install(
        &self,
        plan: InstallPlan,
        events: mpsc::Sender<InstallEvent>,
        cancel: oneshot::Receiver<()>,
    ) -> BoxFuture<'static, Result<()>> {
        let current = match plan.program {
            Installable::Language(id) => self.install_plan(id),
            Installable::Provider(_) => Err(anyhow::anyhow!(t::invalid_plan())),
        };
        Box::pin(async move { providers::install_current(current?, plan, events, cancel).await })
    }

    fn start(&self, id: &str, root: PathBuf) -> Result<CodeProject> {
        let server = server(id)?;
        let folder = languages_dir()?.join(server.id);
        let program =
            program(server.id, &folder).with_context(|| t::server_missing(server.name))?;
        Ok(server::start(
            Arc::new(move || launch(server, &program, &folder)),
            server,
            root,
            server::Limits::default(),
        ))
    }
}

/// What a server may know about this computer. It does not get the rest of
/// our environment, which can hold the user's keys.
const ENVIRONMENT: [&str; 16] = [
    "HOME",
    "USER",
    "LANG",
    "LC_ALL",
    "TMPDIR",
    "TEMP",
    "TMP",
    "USERPROFILE",
    "HOMEDRIVE",
    "HOMEPATH",
    "APPDATA",
    "LOCALAPPDATA",
    "PROGRAMDATA",
    "SystemRoot",
    "SystemDrive",
    "windir",
];

fn launch(server: &Server, program: &Path, folder: &Path) -> Result<Process> {
    let mut command = CommandWrap::with_new(program, |cmd| {
        cmd.args(server.args)
            .env_clear()
            .envs(
                ENVIRONMENT
                    .iter()
                    .filter_map(|name| Some((name, std::env::var_os(name)?))),
            )
            // Its own folder has no other program: it cannot start npm or
            // anything from the project, whatever the settings say.
            .env("PATH", folder)
            .current_dir(folder)
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::null());
    });
    providers::hidden(&mut command);
    let child = command
        .spawn()
        .with_context(|| t::server_not_started(server.name))?;
    let mut child = crate::ChildGuard(child);
    let input = child.0.stdin().take().context(t::no_stdin())?;
    let output = child.0.stdout().take().context(t::no_stdout())?;
    ensure!(child.0.id().is_some(), t::server_not_started(server.name));
    Ok(Process {
        directory: folder.to_owned(),
        input: Box::new(input),
        output: Box::new(output),
        exit: Box::pin(async move { child.0.wait().await }),
    })
}

#[cfg(test)]
mod tests;
