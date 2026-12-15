//! Error classes for the log (DIA-01). A message can quote a path, a key or a
//! conversation, so only one of these fixed names is ever logged.
use crate::{UpdateError, secrets::SecretError};
use std::io::ErrorKind;

/// The class of the first known cause of `error`.
pub fn class(error: &anyhow::Error) -> &'static str {
    error.chain().find_map(known).unwrap_or("other")
}

pub(crate) fn outcome<T, E>(result: &Result<T, E>) -> &'static str {
    if result.is_ok() { "ok" } else { "failed" }
}

fn known(error: &(dyn std::error::Error + 'static)) -> Option<&'static str> {
    if let Some(error) = error.downcast_ref::<std::io::Error>() {
        return Some(io(error.kind()));
    }
    if let Some(error) = error.downcast_ref::<UpdateError>() {
        return Some(error.class());
    }
    if let Some(error) = error.downcast_ref::<tokio::task::JoinError>() {
        return Some(if error.is_panic() {
            "panic"
        } else {
            "cancelled"
        });
    }
    if error.is::<SecretError>() {
        return Some("key_store");
    }
    error
        .is::<tokio::time::error::Elapsed>()
        .then_some("timeout")
}

fn io(kind: ErrorKind) -> &'static str {
    match kind {
        ErrorKind::NotFound => "not_found",
        ErrorKind::PermissionDenied => "permission_denied",
        ErrorKind::AlreadyExists => "already_exists",
        ErrorKind::StorageFull => "storage_full",
        ErrorKind::ReadOnlyFilesystem => "read_only",
        ErrorKind::TimedOut => "timeout",
        ErrorKind::BrokenPipe | ErrorKind::UnexpectedEof => "closed",
        _ => "io",
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use anyhow::{Context, anyhow};

    #[test]
    fn a_class_names_the_cause_without_its_message() {
        let denied = std::io::Error::new(ErrorKind::PermissionDenied, "/secret/path");
        let error = Err::<(), _>(denied).context("outer").unwrap_err();
        assert_eq!(class(&error), "permission_denied");
        assert_eq!(class(&SecretError::Unavailable.into()), "key_store");
        let offline = UpdateError::Network("fake-host".into());
        assert_eq!(class(&offline.into()), "network");
        assert_eq!(class(&anyhow!("fake-key-123")), "other");
    }
}
