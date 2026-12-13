use super::*;
use keyring_core::mock;

const FAKE: &str = "fake-api-key-123";

fn isolated_store() -> SystemSecretStore {
    SystemSecretStore {
        store: Mutex::new(mock::Store::new().unwrap()),
        modifiers: None,
    }
}

fn fail_next(store: &SystemSecretStore, error: Error) {
    store
        .with_entry("codex", |entry| {
            entry
                .as_any()
                .downcast_ref::<mock::Cred>()
                .unwrap()
                .set_error(error);
            Ok(())
        })
        .unwrap();
}

#[test]
fn create_replace_and_delete_are_scoped_to_the_provider() {
    let store = isolated_store();
    assert!(store.read("codex").unwrap().is_none());
    for (provider, value) in [("codex", FAKE), ("claude", "fake-b"), ("kilo", "fake-c")] {
        store
            .write(provider, &ApiKey::new(value.into()).unwrap())
            .unwrap();
    }
    let read = |id| store.read(id).unwrap().unwrap();
    assert_eq!(read("codex").expose(), FAKE);
    store
        .write("codex", &ApiKey::new("fake-d".into()).unwrap())
        .unwrap();
    assert_eq!(read("codex").expose(), "fake-d");
    store.delete("codex").unwrap();
    store.delete("codex").unwrap();
    assert!(store.read("codex").unwrap().is_none());
    assert_eq!(read("claude").expose(), "fake-b");
    assert_eq!(read("kilo").expose(), "fake-c");
}

#[test]
fn rejects_unknown_ids_and_display_names() {
    let store = isolated_store();
    let key = ApiKey::new(FAKE.into()).unwrap();
    for id in ["", "Codex", "Claude Code", "codex\0", "other"] {
        assert_eq!(store.read(id).unwrap_err(), SecretError::InvalidProvider);
        assert_eq!(store.write(id, &key), Err(SecretError::InvalidProvider));
        assert_eq!(store.delete(id), Err(SecretError::InvalidProvider));
    }
}

#[test]
fn unavailable_store_is_distinct_from_missing_key_and_never_falls_back() {
    let store = isolated_store();
    let key = ApiKey::new(FAKE.into()).unwrap();
    fail_next(&store, Error::NoDefaultStore);
    assert_eq!(store.write("codex", &key), Err(SecretError::Unavailable));
    assert!(store.read("codex").unwrap().is_none());
    store.write("codex", &key).unwrap();
    fail_next(&store, Error::NoStorageAccess("locked".into()));
    assert_eq!(store.read("codex").unwrap_err(), SecretError::Unavailable);
    fail_next(&store, Error::NoStorageAccess("locked".into()));
    assert_eq!(store.delete("codex"), Err(SecretError::Unavailable));
    assert_eq!(store.read("codex").unwrap().unwrap().expose(), FAKE);
}

#[test]
fn diagnostics_discard_raw_backend_errors_including_their_sources() {
    let store = isolated_store();
    let key = ApiKey::new(FAKE.into()).unwrap();
    fail_next(&store, Error::Invalid("password".into(), FAKE.into()));
    let write = store.write("codex", &key).unwrap_err();
    fail_next(&store, Error::BadEncoding(FAKE.as_bytes().to_vec()));
    let read = store.read("codex").unwrap_err();
    fail_next(&store, Error::PlatformFailure(FAKE.into()));
    let delete = store.delete("codex").unwrap_err();
    for err in [write, read, delete] {
        assert!(std::error::Error::source(&err).is_none());
        let log = format!("{key:?} {err} {err:#?}");
        assert!(!log.contains(FAKE));
        assert!(!log.contains(&format!("{:?}", FAKE.as_bytes())));
    }
}
