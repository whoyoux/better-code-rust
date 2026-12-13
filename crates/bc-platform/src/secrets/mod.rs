//! Better Code's user-supplied API keys. No global keyring defaults, CLI
//! credential lookup, environment import or file fallback.
use bc_engine::secrets::{ApiKey, SecretError, SecretStore};
use keyring_core::{CredentialStore, Entry, Error};
use std::{
    collections::HashMap,
    sync::{Arc, Mutex},
};

const SERVICE: &str = "io.github.whoyoux.better-code.api-key";

/// Share one instance across providers. The native stores can prompt for
/// access, so both opening the store and using it belong on a blocking worker.
pub struct SystemSecretStore {
    store: Mutex<Arc<CredentialStore>>,
    modifiers: Option<HashMap<&'static str, &'static str>>,
}

impl SystemSecretStore {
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

#[cfg(test)]
mod tests;
