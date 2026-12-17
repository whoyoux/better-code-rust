use super::*;
use keyring_core::mock;

const FAKE: &str = "fake-api-key-123";

fn isolated_store() -> SystemSecretStore {
    SystemSecretStore {
        store: Mutex::new(mock::Store::new().unwrap()),
        modifiers: None,
    }
}

const CODEX: Profile = Profile {
    id: "codex",
    name: "Codex",
    package: "@agentclientprotocol/codex-acp",
    entry: "@agentclientprotocol/codex-acp/dist/index.js",
    model_env: "TEST",
    args: &[],
    env: &[],
    stdin_keepalive: false,
    sign_in: bc_engine::SignInCheck {
        script: "unused",
        args: &[],
        reply: bc_engine::SignInReply::JsonLoggedIn,
    },
    cli_logout: &[],
};
const CLAUDE: Profile = Profile {
    id: "claude",
    name: "Claude Code",
    package: "@agentclientprotocol/claude-agent-acp",
    entry: "@agentclientprotocol/claude-agent-acp/dist/index.js",
    ..CODEX
};
const KILO: Profile = Profile {
    id: "kilo",
    name: "Kilo Code",
    package: "@kilocode/cli",
    entry: "@kilocode/cli/bin/kilo",
    args: &["acp", "--pure"],
    ..CODEX
};
const KILO_FAKE: &str = r#"fake-kilo"{env:HOME}\{file:example}"#;

/// Re-execute just this test as a stand-in for the adapter, with an empty
/// inherited environment. Do not read any user-supplied environment keys.
#[test]
fn adapter_child() {
    let Ok(id) = std::env::var("BC_TEST_ADAPTER") else {
        return;
    };
    let codex = std::env::var("CODEX_API_KEY").ok();
    let claude = std::env::var("ANTHROPIC_API_KEY").ok();
    assert!(std::env::var_os("KILO_API_KEY").is_none());
    let kilo = std::env::var("KILO_CONFIG_CONTENT").ok();
    assert_eq!(kilo.is_some(), id == "kilo");
    assert!(std::env::var_os("OPENAI_API_KEY").is_none());
    assert!(std::env::args().all(|arg| !arg.contains("fake-")));
    for flag in [
        "CLAUDE_CODE_PROVIDER_MANAGED_BY_HOST",
        "CLAUDE_CODE_SUBPROCESS_ENV_SCRUB",
    ] {
        assert_eq!(
            std::env::var(flag).ok().as_deref(),
            (id == "claude").then_some("1")
        );
    }
    match id.as_str() {
        "kilo" => {
            assert!(codex.is_none() && claude.is_none());
            assert!(std::env::var_os("KILO_BIN_PATH").is_none());
            assert!(std::env::var_os("KILO_API_URL").is_none());
            assert!(std::env::var_os("KILO_AI_GATEWAY_URL").is_none());
            assert_eq!(std::env::var("KILO_DISABLE_PROJECT_CONFIG").unwrap(), "1");
            let config = kilo.unwrap();
            assert!(!config.contains("{env:") && !config.contains("{file:"));
            let config: serde_json::Value = serde_json::from_str(&config).unwrap();
            let options = &config["provider"]["kilo"]["options"];
            assert!(options["apiKey"] == KILO_FAKE);
            assert_eq!(options["baseURL"], "https://api.kilo.ai/api/openrouter");
            // Text only: Kilo reads files named here again and expands them.
            assert!(config.get("instructions").is_none());
            let reference = &config["references"]["better-code-instructions"];
            assert_eq!(reference["path"], ".");
            let text = reference["description"].as_str().unwrap();
            assert!(text.ends_with("\nRules. {env:KILO_CONFIG_CONTENT} {file:~/.netrc}\n\n"));
        }
        "codex" => {
            assert!(codex.as_deref() == Some(FAKE) && claude.is_none());
            let config = std::env::var("CODEX_CONFIG").unwrap();
            assert!(!config.contains(FAKE));
            let config: serde_json::Value = serde_json::from_str(&config).unwrap();
            let provider = config["model_provider"].as_str().unwrap();
            assert_eq!(
                config["model_providers"][provider]["env_key"],
                "CODEX_API_KEY"
            );
        }
        "claude" => {
            assert!(claude.as_deref() == Some("fake-claude") && codex.is_none());
            assert!(std::env::var_os("ANTHROPIC_AUTH_TOKEN").is_none());
            assert!(
                std::env::var("ANTHROPIC_BASE_URL").as_deref() == Ok("https://api.anthropic.com")
            );
        }
        _ => assert!(codex.is_none() && claude.is_none()),
    }
}

#[test]
fn claude_keys_require_an_adapter_with_host_routing_and_subprocess_filtering() {
    assert!(CLAUDE.supports_api_key_version(Some("0.117.1")));
    for version in [None, Some("0.117.0"), Some("0.117.2")] {
        assert!(!CLAUDE.supports_api_key_version(version));
    }
}

#[test]
fn kilo_keys_require_a_reviewed_adapter_and_cannot_redirect_the_gateway() {
    assert!(KILO.supports_api_key_version(Some("7.8.32")));
    for version in [None, Some("7.8.31"), Some("7.8.33")] {
        assert!(!KILO.supports_api_key_version(version));
    }
    let store = isolated_store();
    for url in [
        "https://example.invalid:fake-key",
        "http://example.invalid:fake-key",
    ] {
        store
            .write("kilo", &ApiKey::new(url.into()).unwrap())
            .unwrap();
        let key = AdapterKey::read(&store, KILO).unwrap().unwrap();
        let command = CommandWrap::with_new("missing-better-code-adapter-test", |_| {});
        let error = spawn_adapter(command, Some(&key), None).unwrap_err();
        assert!(error.to_string().contains("without a server address"));
        assert!(!format!("{error:?}").contains(url));
    }
}

#[tokio::test]
async fn only_the_selected_adapter_gets_its_key_and_only_via_env() {
    let store = isolated_store();
    for (id, value) in [
        ("codex", FAKE),
        ("claude", "fake-claude"),
        ("kilo", KILO_FAKE),
    ] {
        store
            .write(id, &ApiKey::new(value.into()).unwrap())
            .unwrap();
    }
    let project = tempfile::tempdir().unwrap();
    std::fs::write(
        project.path().join("AGENTS.md"),
        "Rules. {env:KILO_CONFIG_CONTENT} {file:~/.netrc}",
    )
    .unwrap();
    let instructions = crate::instructions::read(project.path()).unwrap().unwrap();
    let kilo = Profile {
        id: "kilo",
        ..CODEX
    };
    for (profile, expected) in [
        (CLAUDE, "claude"),
        (CODEX, "codex"),
        (KILO, "kilo"),
        (
            Profile {
                args: &["auth", "list"],
                ..KILO
            },
            "none",
        ),
        (kilo, "none"),
        (
            Profile {
                id: "claude",
                ..CODEX
            },
            "none",
        ),
        (
            Profile {
                args: &["--cli"],
                ..CLAUDE
            },
            "none",
        ),
    ] {
        let key = AdapterKey::read(&store, profile).unwrap();
        assert_eq!(
            key.as_ref()
                .is_some_and(AdapterKey::hides_project_instructions),
            expected == "kilo"
        );
        let command = CommandWrap::with_new(std::env::current_exe().unwrap(), |cmd| {
            cmd.env_clear()
                .env("BC_TEST_ADAPTER", expected)
                .args(["--exact", "secrets::tests::adapter_child"])
                .stdout(std::process::Stdio::null());
            if expected == "claude" {
                cmd.env("ANTHROPIC_BASE_URL", "http://localhost")
                    .env("ANTHROPIC_AUTH_TOKEN", "inherited-test-value")
                    .env("CLAUDE_CODE_PROVIDER_MANAGED_BY_HOST", "0")
                    .env("CLAUDE_CODE_SUBPROCESS_ENV_SCRUB", "0");
            }
            if expected == "kilo" {
                cmd.env("KILO_BIN_PATH", "unexpected-binary")
                    .env("KILO_API_KEY", "inherited-test-value")
                    .env("KILO_API_URL", "http://localhost")
                    .env("KILO_AI_GATEWAY_URL", "http://localhost");
            }
        });
        assert!(!format!("{profile:?} {command:?} {key:?}").contains("fake-"));
        let mut child = spawn_adapter(command, key.as_ref(), Some(&instructions)).unwrap();
        assert!(child.wait().await.unwrap().success());
    }
    store.delete("codex").unwrap();
    assert!(AdapterKey::read(&store, CODEX).unwrap().is_none());
}

#[tokio::test]
async fn spawn_failures_and_acp_echoes_never_include_the_key() {
    use tokio::io::AsyncReadExt;
    let store = isolated_store();
    store
        .write("codex", &ApiKey::new(FAKE.into()).unwrap())
        .unwrap();
    let key = AdapterKey::read(&store, CODEX).unwrap();
    let command = CommandWrap::with_new("missing-better-code-adapter-test", |_| {});
    let err = spawn_adapter(command, key.as_ref(), None).unwrap_err();
    assert!(!format!("{err:#} {err:?}").contains(FAKE));
    let echo = b"{\"error\":{\"message\":\"fake-api-key-123\"}}\n{\"params\":[\"\\u0066ake-api-key-123\"]}\n";
    let mut output = protect_output(echo.as_slice(), key);
    let mut result = String::new();
    output.read_to_string(&mut result).await.unwrap();
    assert!(!result.contains("api-key-123"));
    assert_eq!(result.matches("[REDACTED]").count(), 2);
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
