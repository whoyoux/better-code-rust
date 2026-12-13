//! PRV-07. Only API keys supplied by the user belong here. The agent's
//! own sign-in credentials and subscription tokens stay with its CLI.
use std::fmt;
use zeroize::Zeroizing;

/// Keep the key out of diagnostics and wipe this buffer on drop.
pub struct ApiKey(Zeroizing<String>);

impl ApiKey {
    pub fn new(value: String) -> Result<Self, SecretError> {
        let value = Zeroizing::new(value);
        if value.is_empty() || value.chars().any(|c| c.is_whitespace() || c.is_control()) {
            return Err(SecretError::InvalidKey);
        }
        Ok(Self(value))
    }

    /// Only for the OS store and the selected adapter's private environment.
    pub fn expose(&self) -> &str {
        &self.0
    }
}

impl fmt::Debug for ApiKey {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("ApiKey([REDACTED])")
    }
}

/// Raw OS errors can contain credential data. Never retain their payloads.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SecretError {
    Unavailable,
    InvalidProvider,
    InvalidKey,
}

impl fmt::Display for SecretError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(match self {
            Self::Unavailable => "Nie można uzyskać dostępu do systemowego magazynu kluczy.",
            Self::InvalidProvider => "Nieznany dostawca klucza API.",
            Self::InvalidKey => "Nieprawidłowy klucz API.",
        })
    }
}

impl std::error::Error for SecretError {}

/// Blocking operations keyed by [`crate::Profile::id`]. Run off the UI and
/// async executor threads. Never forward a retrieved key to the UI.
pub trait SecretStore: Send + Sync {
    /// Only a missing entry returns `Ok(None)`. A locked store is an error.
    fn read(&self, provider_id: &str) -> Result<Option<ApiKey>, SecretError>;
    /// Replace the key for this provider only.
    fn write(&self, provider_id: &str, key: &ApiKey) -> Result<(), SecretError>;
    /// Deleting a missing entry succeeds.
    fn delete(&self, provider_id: &str) -> Result<(), SecretError>;
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn debug_output_hides_the_entire_key() {
        let key = ApiKey::new("fake-key-123".into()).unwrap();
        assert_eq!(format!("{key:?}"), "ApiKey([REDACTED])");
        assert!(!format!("{:#?}", Some(key)).contains("fake-key-123"));
    }

    #[test]
    fn rejects_blank_or_multiline_input_without_echoing_it() {
        for value in ["", " ", "fake key", "fake\0key", "fake\nkey"] {
            let err = ApiKey::new(value.to_owned()).unwrap_err();
            assert_eq!(err, SecretError::InvalidKey);
            assert!(!format!("{err:?} {err}").contains("fake"));
        }
    }
}
