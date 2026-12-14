//! [`Providers`] on this machine: `bc-platform` finds and installs adapters,
//! `bc-agent` speaks ACP to them. See `bc_engine::providers` for the API.
use anyhow::{Result, bail};
use bc_agent::auth;
use bc_engine::{
    AuthKind, AuthMethod, InstallPlan, Launcher, LoginOutcome, Logout, LogoutOutcome, Profile,
    ProviderState, ProviderStatus, Providers,
    providers::{NodeCheck, Observed, SignIn},
    secrets::{SecretError, SecretStore},
    store::now,
};
use bc_platform::providers as platform;
use bc_platform::secrets::SystemSecretStore;
use futures::future::BoxFuture;
use std::sync::Arc;
use tokio::sync::{mpsc, oneshot};

pub struct LocalProviders(pub Arc<dyn Launcher>);

/// A separate CLI process cannot observe the scoped key. A failed
/// session/new still overrides this signal in Observed::state.
fn key_sign_in(profile: Profile, saved: Result<bool, SecretError>) -> Option<SignIn> {
    profile.api_key_env()?;
    match saved {
        Ok(true) => Some(SignIn::In),
        Ok(false) => None,
        // No store (e.g. Linux without Secret Service): the CLI decides.
        Err(_) => None,
    }
}

/// An empty folder for the adapter's working directory, removed afterwards.
fn scratch() -> Result<tempfile::TempDir> {
    Ok(tempfile::Builder::new().prefix("better-code-").tempdir()?)
}

impl Providers for LocalProviders {
    fn secret_store(&self) -> Result<Arc<dyn SecretStore>, SecretError> {
        Ok(SystemSecretStore::shared()?)
    }

    fn status(&self, profile: Profile, deep: bool) -> BoxFuture<'static, ProviderStatus> {
        let launcher = self.0.clone();
        Box::pin(async move {
            let mut status = ProviderStatus::new(profile.name, ProviderState::NotInstalled);
            status.deep = deep;
            status.api_key = tokio::task::spawn_blocking(move || {
                SystemSecretStore::shared()?
                    .read(profile.id)
                    .map(|key| key.is_some())
            })
            .await
            .unwrap_or(Err(SecretError::Unavailable));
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
                if status.api_key == Ok(true)
                    && !profile.supports_api_key_version(status.adapter_version.as_deref())
                {
                    status.state = ProviderState::NeedsAttention(
                        "Zainstaluj ponownie adapter, aby użyć zapisanego klucza API.".into(),
                    );
                    return status;
                }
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
                let sign_in = match key_sign_in(profile, status.api_key) {
                    Some(state) => state,
                    None => platform::sign_in(node, adapter, profile).await,
                };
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
        // Codex's ACP authenticate("api-key") would import the env key
        // into the CLI's own login store. Check a scoped session instead.
        if method.kind == AuthKind::ApiKey
            && method.id == "api-key"
            && profile.api_key_env() == Some("CODEX_API_KEY")
        {
            let check = self.status(profile, true);
            return Box::pin(async move {
                let status = check.await;
                if !status.api_key? {
                    bail!("Najpierw zapisz klucz API w ustawieniach dostawcy.");
                }
                if status.state != ProviderState::Ready {
                    bail!("Nie udało się otworzyć sesji z kluczem API.");
                }
                Ok(LoginOutcome::Authenticated)
            });
        }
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
                    bail!("Użyj pola „Klucz API” w ustawieniach dostawcy.")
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
    use super::*;

    #[test]
    fn only_a_supported_adapter_can_sign_in_from_its_own_key() {
        for profile in bc_agent::PROFILES {
            let variable = match profile.id {
                "claude" => Some("ANTHROPIC_API_KEY"),
                "codex" => Some("CODEX_API_KEY"),
                "kilo" => Some("KILO_CONFIG_CONTENT"),
                _ => panic!("unreviewed adapter"),
            };
            assert_eq!(profile.api_key_env(), variable);
            assert_eq!(key_sign_in(profile, Ok(false)), None);
            assert_eq!(key_sign_in(profile, Ok(true)), variable.map(|_| SignIn::In));
            assert_eq!(key_sign_in(profile, Err(SecretError::Unavailable)), None);
        }
    }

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
