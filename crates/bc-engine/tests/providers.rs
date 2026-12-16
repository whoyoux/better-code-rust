//! Enabled flags and provider calls through the engine, with fakes only.
use anyhow::Result;
use bc_engine::{
    AgentDriver, AuthKind, AuthMethod, Command, EngineHandle, Event, InstallEvent, InstallPlan,
    LoginOutcome, LogoutOutcome, MemoryStore, Picks, Profile, ProviderState, ProviderStatus,
    Providers, SessionPlan, SignInCheck, SignInReply, Workdir,
};
use futures::future::BoxFuture;
use std::{sync::Arc, time::Duration};
use tokio::{
    runtime::Handle,
    sync::{mpsc, oneshot},
    time::timeout,
};

const PROFILE: Profile = Profile {
    name: "Kilo Code",
    id: "kilo",
    package: "@kilocode/cli",
    model_env: "BC_TEST_UNSET_MODEL",
    entry: "@kilocode/cli/bin/kilo",
    args: &[],
    env: &[],
    stdin_keepalive: false,
    sign_in: SignInCheck {
        script: "@kilocode/cli/bin/kilo",
        args: &["auth", "list"],
        reply: SignInReply::CredentialCount,
    },
    cli_logout: &[],
};

/// Fails the test if a disabled provider reaches an agent.
struct NoDriver;
impl AgentDriver for NoDriver {
    fn run(
        &self,
        _: Profile,
        _: SessionPlan,
        _: mpsc::Receiver<Command>,
        _: mpsc::Sender<Event>,
    ) -> BoxFuture<'static, Result<()>> {
        panic!("a disabled provider was started")
    }
}

struct FakeProviders;
impl Providers for FakeProviders {
    fn status(&self, profile: Profile, deep: bool) -> BoxFuture<'static, ProviderStatus> {
        let mut status = ProviderStatus::new(profile.name, ProviderState::Ready);
        status.deep = deep;
        Box::pin(async move { status })
    }
    fn install_plan(&self, profile: Profile) -> Result<InstallPlan> {
        Ok(InstallPlan {
            program: bc_engine::Installable::Provider(profile),
            version: "1".into(),
            publisher: "Test",
            page: String::new(),
            files: Vec::new(),
            size: 0,
            command: None,
            target: "target".into(),
        })
    }
    fn install(
        &self,
        _: InstallPlan,
        events: mpsc::Sender<InstallEvent>,
        cancel: oneshot::Receiver<()>,
    ) -> BoxFuture<'static, Result<()>> {
        Box::pin(async move {
            events
                .send(InstallEvent::Output("added 14 packages".into()))
                .await?;
            let _ = cancel.await;
            anyhow::bail!("Installation cancelled.")
        })
    }
    /// Waits for the browser for ever; `SIGNING_IN` is held meanwhile.
    fn login(&self, _: Profile, _: AuthMethod) -> BoxFuture<'static, Result<LoginOutcome>> {
        Box::pin(async {
            let _adapter = SIGNING_IN.lock().await;
            std::future::pending().await
        })
    }
    fn logout(&self, _: Profile) -> BoxFuture<'static, Result<LogoutOutcome>> {
        Box::pin(async { Ok(LogoutOutcome::Done) })
    }
}

static SIGNING_IN: tokio::sync::Mutex<()> = tokio::sync::Mutex::const_new(());

fn engine() -> EngineHandle {
    EngineHandle::new(
        Handle::current(),
        Arc::new(NoDriver),
        Arc::new(MemoryStore::default()),
    )
    .with_providers(Arc::new(FakeProviders))
}

#[tokio::test]
async fn a_disabled_provider_is_not_probed_or_started() {
    let engine = engine();
    assert!(engine.disabled_providers().await.unwrap().is_empty());
    assert_eq!(
        engine.provider_status(PROFILE, true).await.unwrap().state,
        ProviderState::Ready
    );
    engine
        .set_provider_enabled(PROFILE.name, false)
        .await
        .unwrap();
    assert_eq!(engine.disabled_providers().await.unwrap(), [PROFILE.name]);
    let status = engine.provider_status(PROFILE, true).await.unwrap();
    assert_eq!(status.state, ProviderState::Disabled);
    assert!(!status.deep);

    let thread = EngineHandle::new_thread_id();
    let (mut session, mut events) = engine.connect(
        thread,
        PROFILE,
        SessionPlan {
            workdir: Workdir::Scratch(thread),
            resume: None,
            picks: Picks::default(),
        },
    );
    let event = timeout(Duration::from_secs(3), events.recv())
        .await
        .unwrap()
        .unwrap();
    assert!(session.apply(&event));
    assert!(matches!(event, Event::Disconnected(reason) if reason.contains("turned off")));
    assert!(session.closed());

    engine
        .set_provider_enabled(PROFILE.name, true)
        .await
        .unwrap();
    assert!(engine.disabled_providers().await.unwrap().is_empty());
}

#[tokio::test]
async fn installation_streams_output_and_stops_on_cancel() {
    let engine = engine();
    let mut install = engine.install(engine.install_plan(PROFILE).unwrap());
    let next = async |install: &mut bc_engine::Installation| {
        timeout(Duration::from_secs(3), install.events.recv())
            .await
            .unwrap()
            .unwrap()
    };
    assert_eq!(
        next(&mut install).await,
        InstallEvent::Output("added 14 packages".into())
    );
    install.cancel();
    assert_eq!(
        next(&mut install).await,
        InstallEvent::Finished(Err("Installation cancelled.".into()))
    );
}

/// Like the settings screen: the closure names only `events` and outlives the
/// function that started the installation.
#[tokio::test]
async fn installation_keeps_running_in_a_closure_that_reads_its_events() {
    fn start(engine: EngineHandle) -> impl AsyncFnMut() -> Option<InstallEvent> {
        let mut install = engine.install(engine.install_plan(PROFILE).unwrap());
        async move || install.events.recv().await
    }
    let mut next = start(engine());
    assert_eq!(
        next().await,
        Some(InstallEvent::Output("added 14 packages".into()))
    );
    let early = timeout(Duration::from_millis(200), next()).await;
    assert!(early.is_err(), "the installation ended early: {early:?}");
}

#[tokio::test]
async fn cancelling_a_sign_in_stops_the_adapter() {
    let method = AuthMethod {
        id: "browser".into(),
        name: "Browser".into(),
        description: None,
        kind: AuthKind::Agent,
    };
    let login = engine().login(PROFILE, method);
    while SIGNING_IN.try_lock().is_ok() {
        tokio::task::yield_now().await;
    }
    drop(login);
    let _ = timeout(Duration::from_secs(3), SIGNING_IN.lock())
        .await
        .expect("the adapter still waits for the browser");
}

#[tokio::test]
async fn without_providers_the_engine_explains_instead_of_failing_silently() {
    let engine = EngineHandle::new(
        Handle::current(),
        Arc::new(NoDriver),
        Arc::new(MemoryStore::default()),
    );
    assert!(engine.install_plan(PROFILE).is_err());
    assert!(engine.provider_status(PROFILE, false).await.is_err());
}
