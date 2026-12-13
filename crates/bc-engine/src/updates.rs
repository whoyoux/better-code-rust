//! DSK-03b, stage 1: one update coordinator per process (§6.14).
//!
//! States: `Idle → Checking → (Available) → Downloading → Verifying → Ready`,
//! or `Failed` with a scheduled retry. Installing (`Applying`) is stage 2.
//! The coordinator never blocks start-up: it runs on the runtime and only
//! talks to the network through an [`UpdateSource`].
use futures::future::BoxFuture;
use std::{
    fmt,
    path::PathBuf,
    time::{Duration, SystemTime},
};
use tokio::{
    runtime::Handle,
    sync::{mpsc, watch},
    time::{Instant, sleep_until},
};

/// The modes of Settings → Updates.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum UpdateMode {
    /// Check on schedule and download in the background.
    #[default]
    Automatic,
    /// Check on schedule and wait in `Available` for [`Updates::download`].
    NotifyOnly,
    /// Check only on [`Updates::check_now`].
    Manual,
}

/// What the UI shows about a release. `notes` is plain text from the
/// release body; render it as text, never as markup or code.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct UpdateSummary {
    pub version: String,
    pub tag: String,
    pub size: u64,
    pub notes: String,
}

/// A downloaded package whose size and SHA-256 matched the signed manifest.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ReadyUpdate {
    pub summary: UpdateSummary,
    pub package: PathBuf,
}

/// Why this build never checks for updates.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum DisabledReason {
    /// Built by Cargo, not by `cargo xtask release`.
    DevelopmentBuild,
    /// No production public key is pinned in the application yet.
    NoTrustedKey,
    /// No package is published for this system, architecture or ABI.
    UnsupportedPlatform,
    /// The private download directory is unavailable.
    NoDataDirectory,
}

impl fmt::Display for DisabledReason {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(match self {
            Self::DevelopmentBuild => "Wersja deweloperska nie pobiera aktualizacji.",
            Self::NoTrustedKey => "Aktualizacje są wyłączone: brak przypiętego klucza podpisu.",
            Self::UnsupportedPlatform => "Brak paczek aktualizacji dla tego systemu.",
            Self::NoDataDirectory => "Brak katalogu danych na pobrane aktualizacje.",
        })
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum UpdateError {
    /// Connection, HTTP status or an incomplete download.
    Network(String),
    /// GitHub rate limit (403/429). Wait at least `retry_after`.
    RateLimited { retry_after: Option<Duration> },
    /// The manifest, signature or package did not verify. Never retried as-is.
    Verification(String),
    /// The private download directory could not be written.
    Storage(String),
}

impl fmt::Display for UpdateError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Network(detail) => write!(f, "Nie udało się sprawdzić aktualizacji: {detail}"),
            Self::RateLimited { .. } => {
                f.write_str("GitHub tymczasowo ogranicza zapytania. Spróbujemy później.")
            }
            Self::Verification(detail) => write!(f, "Aktualizacja odrzucona: {detail}"),
            Self::Storage(detail) => write!(f, "Nie można zapisać aktualizacji: {detail}"),
        }
    }
}

impl std::error::Error for UpdateError {}

/// Reported by [`UpdateSource::download`].
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum DownloadEvent {
    Progress { received: u64 },
    Verifying,
}

/// The port implemented by `bc_platform::updates`.
pub trait UpdateSource: Send + Sync + 'static {
    /// A verified release. Opaque to the coordinator.
    type Offer: Send + Sync + 'static;

    /// `Ok(None)` when there is no newer stable release with a package for
    /// this installation. Errors only for failures worth retrying or showing.
    fn check(&self) -> BoxFuture<'_, Result<Option<Self::Offer>, UpdateError>>;

    fn summary(&self, offer: &Self::Offer) -> UpdateSummary;

    /// Download (or resume) and verify the package. The path returned must
    /// be the complete, verified file. A partial file is never returned.
    fn download<'a>(
        &'a self,
        offer: &'a Self::Offer,
        events: &'a (dyn Fn(DownloadEvent) + Send + Sync),
    ) -> BoxFuture<'a, Result<PathBuf, UpdateError>>;
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum UpdatePhase {
    Disabled(DisabledReason),
    Idle,
    Checking,
    Available(UpdateSummary),
    Downloading {
        update: UpdateSummary,
        received: u64,
    },
    Verifying(UpdateSummary),
    Ready(ReadyUpdate),
    /// `retry_in` is `None` in manual mode.
    Failed {
        error: UpdateError,
        retry_in: Option<Duration>,
    },
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct UpdateState {
    pub phase: UpdatePhase,
    pub mode: UpdateMode,
    /// The last check that reached GitHub and returned an answer.
    pub last_checked: Option<SystemTime>,
}

/// Timing of automatic checks. The default follows §6.14.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Schedule {
    /// After start, so a slow network never delays the first window.
    pub first_check: Duration,
    pub interval: Duration,
    /// The first retry after an error. Doubles up to `max_backoff`.
    pub min_backoff: Duration,
    pub max_backoff: Duration,
}

impl Default for Schedule {
    fn default() -> Self {
        Self {
            first_check: Duration::from_secs(15),
            interval: Duration::from_secs(60 * 60),
            min_backoff: Duration::from_secs(60),
            max_backoff: Duration::from_secs(6 * 60 * 60),
        }
    }
}

impl Schedule {
    fn backoff(&self, failures: u32, retry_after: Option<Duration>) -> Duration {
        let doubled = self
            .min_backoff
            .saturating_mul(1u32 << failures.saturating_sub(1).min(16));
        doubled
            .min(self.max_backoff)
            .max(retry_after.unwrap_or_default())
    }
}

enum Command {
    CheckNow,
    Download,
    SetMode(UpdateMode),
}

/// A cheap handle to the process-wide coordinator. Requests from every
/// window go to the same task, so concurrent checks are merged.
#[derive(Clone)]
pub struct Updates {
    commands: Option<mpsc::UnboundedSender<Command>>,
    state: watch::Receiver<UpdateState>,
}

impl Updates {
    /// Spawn the coordinator. It stops when the last handle is dropped.
    pub fn start<S: UpdateSource>(
        source: S,
        mode: UpdateMode,
        schedule: Schedule,
        runtime: &Handle,
    ) -> Self {
        let (commands, receiver) = mpsc::unbounded_channel();
        let (state, watcher) = watch::channel(UpdateState {
            phase: UpdatePhase::Idle,
            mode,
            last_checked: None,
        });
        let coordinator = Coordinator {
            source,
            schedule,
            mode,
            state,
            offer: None,
            failures: 0,
            next_check: None,
        };
        runtime.spawn(coordinator.run(receiver));
        Self {
            commands: Some(commands),
            state: watcher,
        }
    }

    /// A build that never checks, with the reason shown in Settings.
    pub fn disabled(reason: DisabledReason) -> Self {
        let (_, state) = watch::channel(UpdateState {
            phase: UpdatePhase::Disabled(reason),
            mode: UpdateMode::Manual,
            last_checked: None,
        });
        Self {
            commands: None,
            state,
        }
    }

    pub fn state(&self) -> UpdateState {
        self.state.borrow().clone()
    }

    /// Wake on every state change, e.g. to refresh the UI.
    pub fn subscribe(&self) -> watch::Receiver<UpdateState> {
        self.state.clone()
    }

    /// Ignored while a check or download is already running.
    pub fn check_now(&self) {
        self.send(Command::CheckNow);
    }

    /// Start the download of an `Available` update.
    pub fn download(&self) {
        self.send(Command::Download);
    }

    pub fn set_mode(&self, mode: UpdateMode) {
        self.send(Command::SetMode(mode));
    }

    fn send(&self, command: Command) {
        if let Some(commands) = &self.commands {
            let _ = commands.send(command);
        }
    }
}

struct Coordinator<S: UpdateSource> {
    source: S,
    schedule: Schedule,
    mode: UpdateMode,
    state: watch::Sender<UpdateState>,
    /// The verified release waiting in `Available`.
    offer: Option<S::Offer>,
    failures: u32,
    next_check: Option<Instant>,
}

impl<S: UpdateSource> Coordinator<S> {
    async fn run(mut self, mut commands: mpsc::UnboundedReceiver<Command>) {
        if self.mode != UpdateMode::Manual {
            self.next_check = Some(Instant::now() + self.schedule.first_check);
        }
        loop {
            let command = match self.next_check {
                Some(at) => tokio::select! {
                    command = commands.recv() => match command {
                        Some(command) => Some(command),
                        None => return,
                    },
                    () = sleep_until(at) => None,
                },
                None => match commands.recv().await {
                    Some(command) => Some(command),
                    None => return,
                },
            };
            match command {
                None | Some(Command::CheckNow) => self.check().await,
                Some(Command::Download) => {
                    if let Some(offer) = self.offer.take() {
                        self.download(offer).await;
                    }
                }
                Some(Command::SetMode(mode)) => self.set_mode(mode).await,
            }
            // Merge requests that arrived while busy: the result is current.
            while let Ok(command) = commands.try_recv() {
                if let Command::SetMode(mode) = command {
                    self.set_mode(mode).await;
                }
            }
        }
    }

    fn set_phase(&self, phase: UpdatePhase) {
        self.state.send_modify(|state| {
            state.phase = phase;
            state.mode = self.mode;
        });
    }

    fn scheduled(&self, delay: Duration) -> Option<Instant> {
        (self.mode != UpdateMode::Manual).then(|| Instant::now() + delay)
    }

    async fn set_mode(&mut self, mode: UpdateMode) {
        if mode == self.mode {
            return;
        }
        let was_manual = self.mode == UpdateMode::Manual;
        self.mode = mode;
        self.state.send_modify(|state| state.mode = mode);
        if mode == UpdateMode::Manual {
            self.next_check = None;
        } else if was_manual && !matches!(self.state.borrow().phase, UpdatePhase::Ready(_)) {
            self.next_check = self.scheduled(self.schedule.first_check);
        }
        if mode == UpdateMode::Automatic
            && let Some(offer) = self.offer.take()
        {
            self.download(offer).await;
        }
    }

    async fn check(&mut self) {
        self.set_phase(UpdatePhase::Checking);
        let result = self.source.check().await;
        match result {
            Ok(found) => {
                self.failures = 0;
                self.state
                    .send_modify(|state| state.last_checked = Some(SystemTime::now()));
                self.next_check = self.scheduled(self.schedule.interval);
                match found {
                    None => {
                        self.offer = None;
                        self.set_phase(UpdatePhase::Idle);
                    }
                    Some(offer) if self.mode == UpdateMode::Automatic => {
                        self.offer = None;
                        self.download(offer).await;
                    }
                    Some(offer) => {
                        self.set_phase(UpdatePhase::Available(self.source.summary(&offer)));
                        self.offer = Some(offer);
                    }
                }
            }
            Err(error) => self.fail(error),
        }
    }

    async fn download(&mut self, offer: S::Offer) {
        let update = self.source.summary(&offer);
        self.set_phase(UpdatePhase::Downloading {
            update: update.clone(),
            received: 0,
        });
        let events = |event: DownloadEvent| {
            let phase = match event {
                DownloadEvent::Progress { received } => UpdatePhase::Downloading {
                    update: update.clone(),
                    received,
                },
                DownloadEvent::Verifying => UpdatePhase::Verifying(update.clone()),
            };
            self.state.send_modify(|state| state.phase = phase);
        };
        let result = self.source.download(&offer, &events).await;
        match result {
            Ok(package) => {
                self.failures = 0;
                // Stage 2 installs this package. Until then stop checking.
                self.next_check = None;
                self.set_phase(UpdatePhase::Ready(ReadyUpdate {
                    summary: update,
                    package,
                }));
            }
            Err(error) => self.fail(error),
        }
    }

    fn fail(&mut self, error: UpdateError) {
        self.failures = self.failures.saturating_add(1);
        let retry_after = match &error {
            UpdateError::RateLimited { retry_after } => *retry_after,
            _ => None,
        };
        let delay = self.schedule.backoff(self.failures, retry_after);
        self.next_check = self.scheduled(delay);
        let retry_in = self.next_check.map(|_| delay);
        self.set_phase(UpdatePhase::Failed { error, retry_in });
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::{
        collections::VecDeque,
        sync::{Arc, Mutex},
    };
    use tokio::time::sleep;

    type Check = Result<Option<&'static str>, UpdateError>;

    #[derive(Default)]
    struct Script {
        checks: VecDeque<Check>,
        downloads: VecDeque<Result<(), UpdateError>>,
        checked: usize,
        downloaded: usize,
    }

    #[derive(Clone, Default)]
    struct Fake(Arc<Mutex<Script>>);

    impl Fake {
        fn with(checks: impl IntoIterator<Item = Check>) -> Self {
            let fake = Self::default();
            fake.0.lock().unwrap().checks.extend(checks);
            fake
        }

        fn counts(&self) -> (usize, usize) {
            let script = self.0.lock().unwrap();
            (script.checked, script.downloaded)
        }
    }

    impl UpdateSource for Fake {
        type Offer = &'static str;

        fn check(&self) -> BoxFuture<'_, Result<Option<Self::Offer>, UpdateError>> {
            Box::pin(async move {
                sleep(Duration::from_secs(1)).await;
                let mut script = self.0.lock().unwrap();
                script.checked += 1;
                script.checks.pop_front().unwrap_or(Ok(None))
            })
        }

        fn summary(&self, offer: &Self::Offer) -> UpdateSummary {
            UpdateSummary {
                version: offer.to_string(),
                tag: format!("v{offer}"),
                size: 10,
                notes: String::new(),
            }
        }

        fn download<'a>(
            &'a self,
            offer: &'a Self::Offer,
            events: &'a (dyn Fn(DownloadEvent) + Send + Sync),
        ) -> BoxFuture<'a, Result<PathBuf, UpdateError>> {
            Box::pin(async move {
                self.0.lock().unwrap().downloaded += 1;
                for received in [4, 10] {
                    sleep(Duration::from_secs(1)).await;
                    events(DownloadEvent::Progress { received });
                }
                sleep(Duration::from_secs(1)).await;
                events(DownloadEvent::Verifying);
                sleep(Duration::from_secs(1)).await;
                let result = self.0.lock().unwrap().downloads.pop_front();
                result
                    .unwrap_or(Ok(()))
                    .map(|()| PathBuf::from(format!("{offer}.zip")))
            })
        }
    }

    fn found(version: &'static str) -> Check {
        Ok(Some(version))
    }

    fn network() -> UpdateError {
        UpdateError::Network("offline".into())
    }

    fn start(fake: &Fake, mode: UpdateMode) -> Updates {
        Updates::start(fake.clone(), mode, Schedule::default(), &Handle::current())
    }

    /// Every distinct phase, recorded while the test sleeps.
    fn record(updates: &Updates) -> Arc<Mutex<Vec<UpdatePhase>>> {
        let seen = Arc::new(Mutex::new(vec![updates.state().phase]));
        let mut watcher = updates.subscribe();
        let log = seen.clone();
        tokio::spawn(async move {
            while watcher.changed().await.is_ok() {
                let phase = watcher.borrow_and_update().phase.clone();
                let mut log = log.lock().unwrap();
                if log.last() != Some(&phase) {
                    log.push(phase);
                }
            }
        });
        seen
    }

    fn names(phases: &[UpdatePhase]) -> Vec<&'static str> {
        phases
            .iter()
            .map(|phase| match phase {
                UpdatePhase::Disabled(_) => "disabled",
                UpdatePhase::Idle => "idle",
                UpdatePhase::Checking => "checking",
                UpdatePhase::Available(_) => "available",
                UpdatePhase::Downloading { .. } => "downloading",
                UpdatePhase::Verifying(_) => "verifying",
                UpdatePhase::Ready(_) => "ready",
                UpdatePhase::Failed { .. } => "failed",
            })
            .collect()
    }

    #[tokio::test(start_paused = true)]
    async fn automatic_mode_checks_after_15s_then_hourly_and_reaches_ready() {
        let fake = Fake::with([Ok(None), found("0.3.0")]);
        let updates = start(&fake, UpdateMode::Automatic);
        let seen = record(&updates);
        sleep(Duration::from_secs(14)).await;
        assert_eq!(fake.counts(), (0, 0));
        sleep(Duration::from_secs(3)).await;
        assert_eq!(fake.counts(), (1, 0));
        assert_eq!(updates.state().phase, UpdatePhase::Idle);
        assert!(updates.state().last_checked.is_some());

        sleep(Duration::from_secs(59 * 60)).await;
        assert_eq!(fake.counts(), (1, 0));
        sleep(Duration::from_secs(70)).await;
        assert_eq!(fake.counts(), (2, 1));
        let UpdatePhase::Ready(ready) = updates.state().phase else {
            panic!("{:?}", updates.state());
        };
        assert_eq!(ready.package, PathBuf::from("0.3.0.zip"));
        assert_eq!(ready.summary.version, "0.3.0");
        let mut order = names(&seen.lock().unwrap());
        order.dedup();
        assert_eq!(
            order,
            [
                "idle",
                "checking",
                "idle",
                "checking",
                "downloading",
                "verifying",
                "ready"
            ]
        );
        assert!(seen.lock().unwrap().contains(&UpdatePhase::Downloading {
            update: ready.summary.clone(),
            received: 4
        }));

        // Ready stops the schedule until the update is installed.
        sleep(Duration::from_secs(5 * 60 * 60)).await;
        assert_eq!(fake.counts(), (2, 1));
    }

    #[tokio::test(start_paused = true)]
    async fn notify_only_waits_in_available_until_download() {
        let fake = Fake::with([found("0.3.0")]);
        let updates = start(&fake, UpdateMode::NotifyOnly);
        sleep(Duration::from_secs(20)).await;
        assert!(
            matches!(updates.state().phase, UpdatePhase::Available(ref s) if s.version == "0.3.0")
        );
        sleep(Duration::from_secs(30 * 60)).await;
        assert_eq!(fake.counts(), (1, 0));
        updates.download();
        sleep(Duration::from_secs(10)).await;
        assert_eq!(fake.counts(), (1, 1));
        assert!(matches!(updates.state().phase, UpdatePhase::Ready(_)));
    }

    #[tokio::test(start_paused = true)]
    async fn manual_mode_checks_only_on_request_and_merges_requests() {
        let fake = Fake::with([found("0.3.0")]);
        let updates = start(&fake, UpdateMode::Manual);
        sleep(Duration::from_secs(3 * 60 * 60)).await;
        assert_eq!(fake.counts(), (0, 0));
        for _ in 0..5 {
            updates.check_now();
            updates.clone().check_now();
        }
        sleep(Duration::from_secs(10)).await;
        assert_eq!(fake.counts(), (1, 0));
        assert!(matches!(updates.state().phase, UpdatePhase::Available(_)));
        // Switching to automatic downloads the waiting update.
        updates.set_mode(UpdateMode::Automatic);
        sleep(Duration::from_secs(10)).await;
        assert_eq!(fake.counts(), (1, 1));
        assert!(matches!(updates.state().phase, UpdatePhase::Ready(_)));
        assert_eq!(updates.state().mode, UpdateMode::Automatic);
    }

    #[tokio::test(start_paused = true)]
    async fn errors_back_off_and_honour_rate_limits() {
        let limited = UpdateError::RateLimited {
            retry_after: Some(Duration::from_secs(30 * 60)),
        };
        let fake = Fake::with([Err(network()), Err(network()), Err(limited), Ok(None)]);
        let updates = start(&fake, UpdateMode::Automatic);
        let retry = |updates: &Updates| match updates.state().phase {
            UpdatePhase::Failed { retry_in, .. } => retry_in,
            phase => panic!("{phase:?}"),
        };
        sleep(Duration::from_secs(17)).await;
        assert_eq!(retry(&updates), Some(Duration::from_secs(60)));
        sleep(Duration::from_secs(61)).await;
        assert_eq!(fake.counts().0, 2);
        assert_eq!(retry(&updates), Some(Duration::from_secs(120)));
        sleep(Duration::from_secs(121)).await;
        assert_eq!(fake.counts().0, 3);
        assert_eq!(retry(&updates), Some(Duration::from_secs(30 * 60)));
        sleep(Duration::from_secs(29 * 60)).await;
        assert_eq!(fake.counts().0, 3);
        sleep(Duration::from_secs(2 * 60)).await;
        assert_eq!(fake.counts().0, 4);
        assert_eq!(updates.state().phase, UpdatePhase::Idle);
    }

    #[tokio::test(start_paused = true)]
    async fn a_failed_download_is_retried_with_a_fresh_check() {
        let fake = Fake::with([found("0.3.0"), found("0.3.0")]);
        fake.0
            .lock()
            .unwrap()
            .downloads
            .push_back(Err(UpdateError::Verification("SHA-256".into())));
        let updates = start(&fake, UpdateMode::Automatic);
        sleep(Duration::from_secs(25)).await;
        assert!(matches!(
            updates.state().phase,
            UpdatePhase::Failed {
                error: UpdateError::Verification(_),
                retry_in: Some(_)
            }
        ));
        sleep(Duration::from_secs(70)).await;
        assert_eq!(fake.counts(), (2, 2));
        assert!(matches!(updates.state().phase, UpdatePhase::Ready(_)));
    }

    #[test]
    fn disabled_builds_never_check() {
        let updates = Updates::disabled(DisabledReason::NoTrustedKey);
        updates.check_now();
        updates.download();
        assert_eq!(
            updates.state().phase,
            UpdatePhase::Disabled(DisabledReason::NoTrustedKey)
        );
        assert!(!DisabledReason::NoTrustedKey.to_string().is_empty());
    }

    #[test]
    fn backoff_doubles_up_to_the_limit() {
        let schedule = Schedule::default();
        assert_eq!(schedule.backoff(1, None), Duration::from_secs(60));
        assert_eq!(schedule.backoff(4, None), Duration::from_secs(480));
        assert_eq!(schedule.backoff(40, None), schedule.max_backoff);
        assert_eq!(
            schedule.backoff(1, Some(Duration::from_secs(600))),
            Duration::from_secs(600)
        );
    }
}
