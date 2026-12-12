//! [`Providers`] on this machine: `bc-platform` finds and installs adapters,
//! `bc-agent` speaks ACP to them. See `bc_engine::providers` for the API.
use anyhow::{Result, bail};
use bc_agent::auth;
use bc_engine::{
    AuthKind, AuthMethod, InstallPlan, Launcher, LoginOutcome, Logout, LogoutOutcome, Profile,
    ProviderState, ProviderStatus, Providers,
    providers::{NodeCheck, Observed},
    store::now,
};
use bc_platform::providers as platform;
use futures::future::BoxFuture;
use std::sync::Arc;
use tokio::sync::{mpsc, oneshot};

pub struct LocalProviders(pub Arc<dyn Launcher>);

/// An empty folder for the adapter's working directory, removed afterwards.
fn scratch() -> Result<tempfile::TempDir> {
    Ok(tempfile::Builder::new().prefix("better-code-").tempdir()?)
}

impl Providers for LocalProviders {
    fn status(&self, profile: Profile, deep: bool) -> BoxFuture<'static, ProviderStatus> {
        let launcher = self.0.clone();
        Box::pin(async move {
            let mut status = ProviderStatus::new(profile.name, ProviderState::NotInstalled);
            status.deep = deep;
            let node = tokio::task::spawn_blocking(platform::find_node)
                .await
                .unwrap_or(Err(NodeCheck::Missing));
            let adapter = match platform::find_adapter(profile) {
                Ok(adapter) => adapter,
                Err(error) => {
                    status.state = ProviderState::NeedsAttention(format!("{error:#}"));
                    return status;
                }
            };
            status.node_version = match &node {
                Ok(node) => Some(node.version.clone()),
                Err(NodeCheck::TooOld(version)) => Some(version.clone()),
                Err(_) => None,
            };
            if let Some(adapter) = &adapter {
                status.adapter_version = adapter.version(profile);
                status.install_dir = Some(adapter.root.clone());
                status.legacy_install = adapter.legacy;
            }
            let mut observed = Observed {
                node: match &node {
                    Ok(node) => NodeCheck::Found(node.version.clone()),
                    Err(check) => check.clone(),
                },
                installed: adapter.is_some(),
                initialize: None,
                sign_in: None,
                session: None,
            };
            if let (Ok(node), Some(adapter)) = (&node, &adapter) {
                let base = platform::adapter_command(node, adapter, profile);
                // One after the other: a first Kilo run in a fresh profile
                // fails when two of its processes initialise it at once.
                let sign_in = platform::sign_in(node, adapter, profile).await;
                let inspected = async {
                    let folder = scratch()?;
                    auth::inspect(&*launcher, profile, &base, folder.path(), deep).await
                }
                .await;
                observed.sign_in = Some(sign_in);
                match inspected {
                    Ok(inspection) => {
                        observed.initialize = Some(Ok(()));
                        observed.session = inspection.session;
                        status.auth_methods = inspection.methods;
                        status.logout = if inspection.logout {
                            Logout::Acp
                        } else if profile.cli_logout.is_empty() {
                            Logout::Unsupported
                        } else {
                            let mut command = base;
                            command
                                .args
                                .extend(profile.cli_logout.iter().map(|a| a.to_string()));
                            Logout::Terminal(command)
                        };
                    }
                    Err(error) => observed.initialize = Some(Err(format!("{error:#}"))),
                }
            }
            status.state = observed.state();
            status.checked_at = now();
            status
        })
    }

    fn install_plan(&self, profile: Profile) -> Result<InstallPlan> {
        platform::install_plan(profile)
    }

    fn install(
        &self,
        plan: InstallPlan,
        output: mpsc::Sender<String>,
        cancel: oneshot::Receiver<()>,
    ) -> BoxFuture<'static, Result<()>> {
        Box::pin(platform::install(plan, output, cancel))
    }

    fn login(
        &self,
        profile: Profile,
        method: AuthMethod,
    ) -> BoxFuture<'static, Result<LoginOutcome>> {
        let launcher = self.0.clone();
        Box::pin(async move {
            match method.kind {
                AuthKind::Terminal(command) => Ok(if platform::open_terminal(&command)? {
                    LoginOutcome::TerminalOpened(command)
                } else {
                    LoginOutcome::RunYourself(command)
                }),
                AuthKind::Agent => {
                    let folder = scratch()?;
                    auth::authenticate(&*launcher, profile, folder.path(), &method.id).await?;
                    Ok(LoginOutcome::Authenticated)
                }
                AuthKind::ApiKey | AuthKind::EnvVar(_) => {
                    bail!("Logowanie kluczem API będzie dostępne w kolejnej wersji.")
                }
            }
        })
    }

    fn logout(&self, profile: Profile) -> BoxFuture<'static, Result<LogoutOutcome>> {
        let launcher = self.0.clone();
        Box::pin(async move {
            let folder = scratch()?;
            if auth::logout(&*launcher, profile, folder.path()).await? {
                return Ok(LogoutOutcome::Done);
            }
            if profile.cli_logout.is_empty() {
                bail!(
                    "Ten dostawca nie udostępnia wylogowania. Wyloguj się jego własnym narzędziem."
                );
            }
            let node = platform::find_node().map_err(platform::node_error)?;
            let Some(adapter) = platform::find_adapter(profile)? else {
                bail!("Adapter nie jest zainstalowany.");
            };
            let mut command = platform::adapter_command(&node, &adapter, profile);
            command
                .args
                .extend(profile.cli_logout.iter().map(|a| a.to_string()));
            Ok(if platform::open_terminal(&command)? {
                LogoutOutcome::TerminalOpened(command)
            } else {
                LogoutOutcome::RunYourself(command)
            })
        })
    }
}

#[cfg(test)]
mod tests {
    #[test]
    fn every_profile_pins_its_own_adapter() {
        for profile in bc_agent::PROFILES {
            let package: serde_json::Value =
                serde_json::from_str(super::platform::pinned_package(profile).unwrap()).unwrap();
            let deps = package["dependencies"].as_object().unwrap();
            assert_eq!(deps.len(), 1, "{}", profile.name);
            let version = deps[profile.package].as_str().unwrap();
            assert!(
                version.chars().all(|c| c.is_ascii_digit() || c == '.'),
                "{version}"
            );
            assert!(profile.entry.starts_with(&format!("{}/", profile.package)));
        }
    }
}
