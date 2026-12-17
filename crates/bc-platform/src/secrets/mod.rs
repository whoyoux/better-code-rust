//! Better Code's user-supplied API keys. No global keyring defaults, CLI
//! credential lookup, environment import or file fallback.
use bc_engine::{
    Profile,
    secrets::{ApiKey, SecretError, SecretStore},
};
use bc_i18n::platform as t;
use keyring_core::{CredentialStore, Entry, Error};
use process_wrap::tokio::{ChildWrapper, CommandWrap};
use std::{
    collections::HashMap,
    sync::{Arc, Mutex},
};
use tokio::io::{AsyncBufReadExt, AsyncRead, AsyncWriteExt, BufReader};

const SERVICE: &str = "io.github.whoyoux.better-code.api-key";

/// Share one instance across providers. The native stores can prompt for
/// access, so both opening the store and using it belong on a blocking worker.
pub struct SystemSecretStore {
    store: Mutex<Arc<CredentialStore>>,
    modifiers: Option<HashMap<&'static str, &'static str>>,
}

impl SystemSecretStore {
    /// Called only on blocking workers. Retry opening after an unavailable store.
    pub fn shared() -> Result<Arc<Self>, SecretError> {
        static STORE: Mutex<Option<Arc<SystemSecretStore>>> = Mutex::new(None);
        let mut slot = STORE.lock().map_err(|_| SecretError::Unavailable)?;
        if let Some(store) = slot.as_ref() {
            return Ok(store.clone());
        }
        // Disposable desktop tests must not open the user's system keyring.
        #[cfg(debug_assertions)]
        if std::env::var_os("BETTER_CODE_DATA_DIR").is_some()
            && std::env::var_os("BETTER_CODE_AGENTS_DIR").is_some()
            && std::env::var_os("BC_UI_CAPTURE").is_some()
        {
            let store = Arc::new(Self {
                store: Mutex::new(
                    keyring_core::mock::Store::new().map_err(|_| SecretError::Unavailable)?,
                ),
                modifiers: None,
            });
            *slot = Some(store.clone());
            return Ok(store);
        }
        let store = Arc::new(Self::new()?);
        *slot = Some(store.clone());
        Ok(store)
    }

    #[cfg(any(windows, target_os = "macos", target_os = "linux"))]
    pub fn new() -> Result<Self, SecretError> {
        #[cfg(target_os = "macos")]
        use apple_native_keyring_store::keychain::Store;
        #[cfg(windows)]
        use windows_native_keyring_store::Store;
        #[cfg(target_os = "linux")]
        use zbus_secret_service_keyring_store::Store;

        let store = Store::new().map_err(|_| SecretError::Unavailable)?;
        Ok(Self {
            store: Mutex::new(store),
            // Credential Manager defaults to roaming with the enterprise account.
            #[cfg(windows)]
            modifiers: Some(HashMap::from([("persistence", "Local")])),
            #[cfg(not(windows))]
            modifiers: None,
        })
    }

    #[cfg(not(any(windows, target_os = "macos", target_os = "linux")))]
    pub fn new() -> Result<Self, SecretError> {
        Err(SecretError::Unavailable)
    }

    fn with_entry<T>(
        &self,
        provider_id: &str,
        operation: impl FnOnce(Entry) -> Result<T, SecretError>,
    ) -> Result<T, SecretError> {
        if !matches!(provider_id, "claude" | "codex" | "kilo") {
            return Err(SecretError::InvalidProvider);
        }
        // Keep the lock through the operation. In particular Credential
        // Manager does not reliably order concurrent changes to one entry.
        let store = self.store.lock().map_err(|_| SecretError::Unavailable)?;
        let entry = store
            .build(SERVICE, provider_id, self.modifiers.as_ref())
            .map_err(|_| SecretError::Unavailable)?;
        operation(entry)
    }
}

impl SecretStore for SystemSecretStore {
    fn read(&self, provider_id: &str) -> Result<Option<ApiKey>, SecretError> {
        self.with_entry(provider_id, |entry| match entry.get_password() {
            Ok(value) => ApiKey::new(value).map(Some),
            Err(Error::NoEntry) => Ok(None),
            Err(_) => Err(SecretError::Unavailable),
        })
    }

    fn write(&self, provider_id: &str, key: &ApiKey) -> Result<(), SecretError> {
        self.with_entry(provider_id, |entry| {
            entry.set_password(key.expose()).map_err(|err| match err {
                Error::TooLong(..) | Error::Invalid(..) => SecretError::InvalidKey,
                _ => SecretError::Unavailable,
            })
        })
    }

    fn delete(&self, provider_id: &str) -> Result<(), SecretError> {
        self.with_entry(provider_id, |entry| match entry.delete_credential() {
            Ok(()) | Err(Error::NoEntry) => Ok(()),
            Err(_) => Err(SecretError::Unavailable),
        })
    }
}

/// codex-acp 2.14.1: authenticateWithApiKey calls account/login/start,
/// which persists credentials in the CLI. Use providerStartupConfig and
/// configuredProviderAuthState instead. Only the variable NAME is config.
const CODEX_CONFIG: &str = r#"{
    "model_provider":"better_code_openai",
    "model_providers":{"better_code_openai":{
        "name":"OpenAI","base_url":"https://api.openai.com/v1",
        "env_key":"CODEX_API_KEY","wire_api":"responses"
    }}
}"#;

/// Kilo introduces references as additional directories.
const INSTRUCTIONS_INTRO: &str = "This is not an additional directory. These are the instructions \
    of the current project, from the files named below. Follow them.\n\n";

#[derive(Debug)]
pub(crate) struct AdapterKey {
    variable: &'static str,
    key: ApiKey,
}

impl AdapterKey {
    fn read(store: &dyn SecretStore, profile: Profile) -> Result<Option<Self>, SecretError> {
        let Some(variable) = profile.api_key_env() else {
            return Ok(None);
        };
        Ok(store.read(profile.id)?.map(|key| Self { variable, key }))
    }

    /// The protection of this key also keeps `AGENTS.md` from the agent.
    pub(crate) fn hides_project_instructions(&self) -> bool {
        self.variable == "KILO_CONFIG_CONTENT"
    }

    fn apply(&self, command: &mut tokio::process::Command, instructions: Option<&str>) {
        if self.variable == "KILO_CONFIG_CONTENT" {
            // Kilo 7.8.32 strips inline config from shells and local MCP
            // servers, but passes KILO_API_KEY through to both. Pin the
            // endpoint and exclude project-defined providers and plugins.
            // Kilo expands {env:...} and {file:...} in the raw JSON, so both
            // values hide their braces from it.
            let key = crate::instructions::json(self.key.expose());
            // KILO_DISABLE_PROJECT_CONFIG also hides AGENTS.md. `instructions`
            // takes only files and addresses, which Kilo reads again on every
            // step. The description of a reference is the only text of this
            // configuration that joins the prompt of every agent without
            // replacing Kilo's own. The path is the project itself, which the
            // agent may read anyway.
            let references = instructions.map_or_else(String::new, |text| {
                let text = crate::instructions::json(&format!("{INSTRUCTIONS_INTRO}{text}"));
                format!(
                    r#","references":{{"better-code-instructions":{{"path":".","hidden":true,"description":{text}}}}}"#
                )
            });
            let config = format!(
                r#"{{"provider":{{"kilo":{{"options":{{"apiKey":{key},"baseURL":"https://api.kilo.ai/api/openrouter"}}}}}}{references}}}"#
            );
            command
                .env_remove("KILO_BIN_PATH")
                .env_remove("KILO_API_KEY")
                .env_remove("KILO_API_URL")
                .env_remove("KILO_AI_GATEWAY_URL")
                .env("KILO_DISABLE_PROJECT_CONFIG", "1")
                .env(self.variable, config);
            return;
        }
        if self.variable == "ANTHROPIC_API_KEY" {
            // Let Claude load project instructions, but keep routing under
            // host control and credentials out of MCP and tool subprocesses.
            command
                .env("CLAUDE_CODE_PROVIDER_MANAGED_BY_HOST", "1")
                .env("CLAUDE_CODE_SUBPROCESS_ENV_SCRUB", "1")
                .env("ANTHROPIC_BASE_URL", "https://api.anthropic.com")
                .env_remove("ANTHROPIC_AUTH_TOKEN");
        }
        if self.variable == "CODEX_API_KEY" {
            command
                .env("CODEX_CONFIG", CODEX_CONFIG)
                .env_remove("MODEL_PROVIDER")
                .env_remove("DEFAULT_AUTH_REQUEST");
        }
        command.env(self.variable, self.key.expose());
    }
}

pub(crate) async fn adapter_key(profile: Profile) -> Result<Option<AdapterKey>, SecretError> {
    if profile.api_key_env().is_none() {
        return Ok(None);
    }
    tokio::task::spawn_blocking(move || AdapterKey::read(&*SystemSecretStore::shared()?, profile))
        .await
        .unwrap_or(Err(SecretError::Unavailable))
}

/// Take ownership so a command containing a secret cannot be returned,
/// reused or formatted. Install the key only inside the native spawn call.
pub(crate) fn spawn_adapter(
    mut command: CommandWrap,
    key: Option<&AdapterKey>,
    instructions: Option<&str>,
) -> anyhow::Result<Box<dyn ChildWrapper>> {
    // getKiloUrlFromToken accepts URL-prefixed credentials that override
    // baseURL. Only ordinary keys for the official gateway are supported.
    if let Some(key) = key
        && key.variable == "KILO_CONFIG_CONTENT"
        && (key.key.expose().starts_with("http://") || key.key.expose().starts_with("https://"))
    {
        anyhow::bail!(t::kilo_key_only());
    }
    command
        .spawn_with(|cmd| {
            if let Some(key) = key {
                key.apply(cmd, instructions);
            }
            cmd.spawn()
        })
        .map_err(|_| anyhow::anyhow!(t::adapter_not_started()))
}

/// Scrub exact echoes (including JSON escapes) before the ACP library sees
/// errors, notifications, or terminal method metadata. The redaction key
/// lives only as long as the stream and is zeroized when it closes.
pub(crate) fn protect_output(
    output: impl AsyncRead + Unpin + Send + 'static,
    key: Option<AdapterKey>,
) -> Box<dyn AsyncRead + Unpin + Send> {
    let Some(key) = key else {
        return Box::new(output);
    };
    let (reader, mut writer) = tokio::io::duplex(64 * 1024);
    tokio::spawn(async move {
        let mut lines = BufReader::new(output).lines();
        while let Ok(Some(mut line)) = lines.next_line().await {
            let secret = key.key.expose();
            if line.contains("\\u") || line.contains("\\/") || secret.contains(['\\', '"']) {
                // Not JSON: an adapter's stray output line. Scrub it as text.
                match serde_json::from_str(&line) {
                    Ok(mut message) => {
                        redact_values(&mut message, secret);
                        line = message.to_string();
                    }
                    Err(_) => line = line.replace(secret, "[REDACTED]"),
                }
            } else if line.contains(secret) {
                line = line.replace(secret, "[REDACTED]");
            }
            line.push('\n');
            if writer.write_all(line.as_bytes()).await.is_err() {
                break;
            }
        }
    });
    Box::new(reader)
}

fn redact_values(value: &mut serde_json::Value, secret: &str) {
    use serde_json::Value;
    match value {
        Value::String(s) if s.contains(secret) => *s = s.replace(secret, "[REDACTED]"),
        Value::Array(items) => items.iter_mut().for_each(|v| redact_values(v, secret)),
        Value::Object(map) => map.values_mut().for_each(|v| redact_values(v, secret)),
        _ => {}
    }
}

#[cfg(test)]
mod tests;
