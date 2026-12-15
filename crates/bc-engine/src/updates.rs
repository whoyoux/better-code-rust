//! DSK-03b/d: one update coordinator per process (§6.14).
//!
//! States: `Idle → Checking → (Available) → Downloading → Verifying → Ready
//! → Applying`, or `Failed` with a scheduled retry. The coordinator never
//! blocks start-up: it runs on the runtime and only talks to the network
//! through an [`UpdateSource`]. Installing goes through an
//! [`UpdateInstaller`], only from `Ready` and only when nothing in
//! [`Activity`] defers it.
use crate::error::outcome;
use bc_i18n::engine as t;
use futures::future::BoxFuture;
use std::{
    fmt,
    path::PathBuf,
    sync::{
        Arc,
        atomic::{AtomicBool, Ordering},
    },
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
            Self::DevelopmentBuild => t::development_build(),
            Self::NoTrustedKey => t::no_trusted_key(),
            Self::UnsupportedPlatform => t::no_packages(),
            Self::NoDataDirectory => t::no_data_folder(),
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
            Self::Network(detail) => f.write_str(&t::check_failed(detail)),
            Self::RateLimited { .. } => f.write_str(t::rate_limited()),
            Self::Verification(detail) => f.write_str(&t::update_rejected(detail)),
            Self::Storage(detail) => f.write_str(&t::update_not_stored(detail)),
        }
    }
}

impl std::error::Error for UpdateError {}

impl UpdateError {
    /// For the log, which never gets the detail.
    pub fn class(&self) -> &'static str {
        match self {
            Self::Network(_) => "network",
            Self::RateLimited { .. } => "rate_limited",
            Self::Verification(_) => "verification",
            Self::Storage(_) => "storage",
        }
    }
}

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

/// The port implemented by `bc_platform::updates` for installations that can
/// replace themselves (Velopack).
pub trait UpdateInstaller: Send + Sync + 'static {
    /// Check the files of `ready` again against the signed manifest and hand
    /// exactly those files to the system installer, which waits for this
    /// process to exit. Never downloads anything. `restart` starts the new
    /// version afterwards. On `Ok` the caller must quit soon: the installer
    /// gives up if the process is still running about a minute later.
    fn apply(&self, ready: &ReadyUpdate, restart: bool) -> Result<(), UpdateError>;
}

/// What is running in the application when an update would be installed.
/// Collected by the UI from every window.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Activity {
    /// Turns an agent is still working on.
    pub active_turns: usize,
    /// Permission requests waiting for the user.
    pub pending_approvals: usize,
    /// Conversations whose queue is about to send its next message. A paused
    /// queue waits in the database and defers nothing.
    pub live_queues: usize,
}

/// Why installing waits. Shown to the user; the turn is never ended for them.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum DeferReason {
    ActiveTurns(usize),
    PendingApprovals(usize),
    LiveQueues(usize),
}

impl Activity {
    /// Empty when the update may be installed now.
    pub fn defer_reasons(&self) -> Vec<DeferReason> {
        let mut reasons = Vec::new();
        if self.active_turns > 0 {
            reasons.push(DeferReason::ActiveTurns(self.active_turns));
        }
        if self.pending_approvals > 0 {
            reasons.push(DeferReason::PendingApprovals(self.pending_approvals));
        }
        if self.live_queues > 0 {
            reasons.push(DeferReason::LiveQueues(self.live_queues));
        }
        reasons
    }
}

impl fmt::Display for DeferReason {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&match *self {
            Self::ActiveTurns(1) => t::agent_answering().to_owned(),
            Self::ActiveTurns(n) => t::agents_answering(n as u64),
            Self::PendingApprovals(1) => t::agent_asks().to_owned(),
            Self::PendingApprovals(n) => t::agents_ask(n as u64),
            Self::LiveQueues(1) => t::queue_waiting().to_owned(),
            Self::LiveQueues(n) => t::queues_waiting(n as u64),
        })
    }
}

/// The result of [`Updates::request_apply`].
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum ApplyOutcome {
    /// No verified update is waiting.
    NothingReady,
    /// This installation cannot replace itself (e.g. a ZIP archive). The
    /// update stays `Ready` for a manual installation.
    NoInstaller,
    /// Remain ready. The reasons are also kept in [`UpdateState::deferred`].
    Deferred(Vec<DeferReason>),
    /// Quit now. Only the application owner can finish the hand-over.
    Queued,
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
    /// Reserved for installation during shutdown. The first restart choice wins.
    Applying {
        update: ReadyUpdate,
        restart: bool,
    },
    /// `retry_in` is `None` in manual mode and after a failed installation.
    Failed {
        error: UpdateError,
        retry_in: Option<Duration>,
    },
}

impl UpdatePhase {
    fn name(&self) -> &'static str {
        match self {
            Self::Disabled(_) => "disabled",
            Self::Idle => "idle",
            Self::Checking => "checking",
            Self::Available(_) => "available",
            Self::Downloading { .. } => "downloading",
            Self::Verifying(_) => "verifying",
            Self::Ready(_) => "ready",
            Self::Applying { .. } => "applying",
            Self::Failed { .. } => "failed",
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct UpdateState {
    pub phase: UpdatePhase,
    pub mode: UpdateMode,
    /// The last check that reached GitHub and returned an answer.
    pub last_checked: Option<SystemTime>,
    /// Why the last attempt to install waited. Cleared once it starts.
    pub deferred: Vec<DeferReason>,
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
    /// Shared with the coordinator. Installing runs on the caller's thread,
    /// usually while the application quits.
    publish: watch::Sender<UpdateState>,
    installer: Option<Arc<dyn UpdateInstaller>>,
    handed_over: Arc<AtomicBool>,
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
            deferred: Vec::new(),
        });
        let coordinator = Coordinator {
            source,
            schedule,
            mode,
            state: state.clone(),
            offer: None,
            failures: 0,
            next_check: None,
        };
        runtime.spawn(coordinator.run(receiver));
        Self {
            commands: Some(commands),
            state: watcher,
            publish: state,
            installer: None,
            handed_over: Arc::default(),
        }
    }

    /// A build that never checks, with the reason shown in Settings.
    pub fn disabled(reason: DisabledReason) -> Self {
        Self::fixed(UpdateState {
            phase: UpdatePhase::Disabled(reason),
            mode: UpdateMode::Manual,
            last_checked: None,
            deferred: Vec::new(),
        })
    }

    /// A handle that shows `state` and never checks or downloads, e.g. for
    /// UI previews. [`Updates::request_apply`] still works from `Ready`.
    pub fn fixed(state: UpdateState) -> Self {
        let (publish, state) = watch::channel(state);
        Self {
            commands: None,
            state,
            publish,
            installer: None,
            handed_over: Arc::default(),
        }
    }

    /// Installations that can replace themselves. Without an installer a
    /// `Ready` update has to be installed by hand.
    pub fn with_installer(mut self, installer: Arc<dyn UpdateInstaller>) -> Self {
        self.installer = Some(installer);
        self
    }

    pub fn can_install(&self) -> bool {
        self.installer.is_some()
    }

    /// Reserve a ready update. GPUI may call this on restart, on quit and
    /// on release. Recheck activity even if a restart was already requested.
    pub fn request_apply(&self, activity: Activity, restart: bool) -> ApplyOutcome {
        let mut outcome = ApplyOutcome::NothingReady;
        self.publish.send_if_modified(|state| {
            let ready = match &state.phase {
                UpdatePhase::Ready(ready) | UpdatePhase::Applying { update: ready, .. } => ready,
                _ => return false,
            };
            if !self.can_install() {
                outcome = ApplyOutcome::NoInstaller;
                return false;
            }
            let reasons = activity.defer_reasons();
            if !reasons.is_empty() {
                state.phase = UpdatePhase::Ready(ready.clone());
                state.deferred = reasons.clone();
                outcome = ApplyOutcome::Deferred(reasons);
                return true;
            }
            outcome = ApplyOutcome::Queued;
            if matches!(state.phase, UpdatePhase::Applying { .. }) {
                return false;
            }
            self.handed_over.store(false, Ordering::Relaxed);
            state.phase = UpdatePhase::Applying {
                update: ready.clone(),
                restart,
            };
            state.deferred.clear();
            true
        });
        outcome
    }

    /// After the UI and session runtime have stopped, drain and close storage
    /// before touching the installer. Keep the instance lock through the spawn.
    /// Each reservation can be handed over once across all handles.
    pub fn install_on_exit<G>(
        &self,
        close_store: impl FnOnce() -> Result<G, UpdateError>,
    ) -> Result<(), UpdateError> {
        let UpdatePhase::Applying { update, restart } = self.state().phase else {
            return Ok(());
        };
        let Some(installer) = &self.installer else {
            return Ok(());
        };
        if self.handed_over.swap(true, Ordering::Relaxed) {
            return Ok(());
        }
        let result = close_store().and_then(|_lock| installer.apply(&update, restart));
        tracing::info!(event = "update.handed_over", outcome = outcome(&result));
        if let Err(error) = &result {
            tracing::error!(event = "update.failed", kind = error.class());
            self.publish.send_modify(|state| {
                state.phase = UpdatePhase::Failed {
                    error: error.clone(),
                    retry_in: None,
                };
            });
        }
        result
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
                    if let Some(offer) = self.offer.take().filter(|_| !self.holding()) {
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
        tracing::info!(event = "update.phase", state = phase.name());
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
            && !self.holding()
            && let Some(offer) = self.offer.take()
        {
            self.download(offer).await;
        }
    }

    /// A verified update waits for installation, or is being installed.
    fn holding(&self) -> bool {
        matches!(
            self.state.borrow().phase,
            UpdatePhase::Ready(_) | UpdatePhase::Applying { .. }
        )
    }

    async fn check(&mut self) {
        if self.holding() {
            // Ready stays until it is installed; never replace it mid-exit.
            self.next_check = None;
            return;
        }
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
                // Installed after exit or on restart. Until then stop checking.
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
        tracing::warn!(event = "update.failed", kind = error.class());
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
        phases.iter().map(UpdatePhase::name).collect()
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

    /// Records each hand-over; `fail` makes the files "no longer verify".
    #[derive(Default)]
    struct Installer {
        calls: Mutex<Vec<(PathBuf, bool)>>,
        fail: bool,
    }

    impl UpdateInstaller for Installer {
        fn apply(&self, ready: &ReadyUpdate, restart: bool) -> Result<(), UpdateError> {
            self.calls
                .lock()
                .unwrap()
                .push((ready.package.clone(), restart));
            if self.fail {
                return Err(UpdateError::Verification("SHA-256".into()));
            }
            Ok(())
        }
    }

    async fn ready_with(installer: &Arc<Installer>) -> (Fake, Updates) {
        let fake = Fake::with([found("0.3.0")]);
        let updates = start(&fake, UpdateMode::Automatic).with_installer(installer.clone());
        sleep(Duration::from_secs(25)).await;
        assert!(matches!(updates.state().phase, UpdatePhase::Ready(_)));
        (fake, updates)
    }

    const IDLE: Activity = Activity {
        active_turns: 0,
        pending_approvals: 0,
        live_queues: 0,
    };

    #[tokio::test(start_paused = true)]
    async fn applying_hands_the_ready_package_over_once() {
        let installer = Arc::new(Installer::default());
        let (fake, updates) = ready_with(&installer).await;
        let seen = record(&updates);
        assert!(updates.can_install());
        assert_eq!(updates.request_apply(IDLE, true), ApplyOutcome::Queued);
        let UpdatePhase::Applying { update, restart } = updates.state().phase else {
            panic!("{:?}", updates.state());
        };
        assert!(restart);
        assert_eq!(update.package, PathBuf::from("0.3.0.zip"));
        // Quitting after "Restart now" asks again: no second installer.
        assert_eq!(
            updates.clone().request_apply(IDLE, false),
            ApplyOutcome::Queued
        );
        assert!(installer.calls.lock().unwrap().is_empty());
        updates.install_on_exit(|| Ok(())).unwrap();
        updates
            .clone()
            .install_on_exit(|| -> Result<(), _> { panic!("second close") })
            .unwrap();
        assert_eq!(
            *installer.calls.lock().unwrap(),
            [(PathBuf::from("0.3.0.zip"), true)]
        );
        // Neither the schedule nor a request replaces Applying.
        updates.check_now();
        updates.download();
        updates.set_mode(UpdateMode::NotifyOnly);
        sleep(Duration::from_secs(3 * 60 * 60)).await;
        assert!(matches!(
            updates.state().phase,
            UpdatePhase::Applying { .. }
        ));
        assert_eq!(fake.counts(), (1, 1));
        tokio::task::yield_now().await;
        assert_eq!(names(&seen.lock().unwrap()), ["ready", "applying"]);
    }

    #[tokio::test(start_paused = true)]
    async fn active_turns_and_approvals_defer_installation_as_data() {
        let installer = Arc::new(Installer::default());
        let (_fake, updates) = ready_with(&installer).await;
        let busy = Activity {
            active_turns: 2,
            pending_approvals: 1,
            live_queues: 1,
        };
        let reasons = vec![
            DeferReason::ActiveTurns(2),
            DeferReason::PendingApprovals(1),
            DeferReason::LiveQueues(1),
        ];
        assert_eq!(busy.defer_reasons(), reasons);
        assert_eq!(
            updates.request_apply(busy, false),
            ApplyOutcome::Deferred(reasons.clone())
        );
        let state = updates.state();
        assert!(matches!(state.phase, UpdatePhase::Ready(_)));
        assert_eq!(state.deferred, reasons);
        assert!(installer.calls.lock().unwrap().is_empty());
        for reason in &reasons {
            assert!(!reason.to_string().is_empty());
        }
        let polish =
            |reason: DeferReason| bc_i18n::with_lang(bc_i18n::Lang::Polish, || reason.to_string());
        for (n, english, text) in [
            (
                2,
                "2 requests wait for your permission.",
                "2 prośby o zgodę czekają na decyzję.",
            ),
            (
                5,
                "5 requests wait for your permission.",
                "5 próśb o zgodę czeka na decyzję.",
            ),
        ] {
            assert_eq!(DeferReason::PendingApprovals(n).to_string(), english);
            assert_eq!(polish(DeferReason::PendingApprovals(n)), text);
        }
        let waiting = Activity {
            pending_approvals: 1,
            ..IDLE
        };
        assert_eq!(
            updates.request_apply(waiting, true),
            ApplyOutcome::Deferred(vec![DeferReason::PendingApprovals(1)])
        );
        // Once the work is done the same update installs, reasons cleared.
        assert_eq!(updates.request_apply(IDLE, false), ApplyOutcome::Queued);
        assert!(updates.state().deferred.is_empty());
        updates.install_on_exit(|| Ok(())).unwrap();
        assert_eq!(installer.calls.lock().unwrap().len(), 1);
    }

    #[tokio::test(start_paused = true)]
    async fn work_started_during_quit_cancels_the_reservation() {
        let installer = Arc::new(Installer::default());
        let (_, updates) = ready_with(&installer).await;
        assert_eq!(updates.request_apply(IDLE, true), ApplyOutcome::Queued);
        let busy = Activity {
            active_turns: 1,
            ..IDLE
        };
        assert_eq!(
            updates.request_apply(busy, false),
            ApplyOutcome::Deferred(busy.defer_reasons())
        );
        updates
            .install_on_exit(|| -> Result<(), _> { panic!("no reservation") })
            .unwrap();
        assert!(installer.calls.lock().unwrap().is_empty());
    }

    #[tokio::test(start_paused = true)]
    async fn failed_shutdown_never_reaches_the_installer() {
        let installer = Arc::new(Installer::default());
        let (_, updates) = ready_with(&installer).await;
        assert_eq!(updates.request_apply(IDLE, false), ApplyOutcome::Queued);
        let error = UpdateError::Storage("checkpoint".into());
        assert_eq!(
            updates.install_on_exit(|| Err::<(), _>(error.clone())),
            Err(error.clone())
        );
        assert_eq!(
            updates.state().phase,
            UpdatePhase::Failed {
                error,
                retry_in: None
            }
        );
        assert!(installer.calls.lock().unwrap().is_empty());
    }

    #[tokio::test(start_paused = true)]
    async fn a_failed_hand_over_reports_the_error_and_allows_a_new_check() {
        let installer = Arc::new(Installer {
            fail: true,
            ..Installer::default()
        });
        let (fake, updates) = ready_with(&installer).await;
        assert_eq!(updates.request_apply(IDLE, false), ApplyOutcome::Queued);
        assert!(matches!(
            updates.install_on_exit(|| Ok(())),
            Err(UpdateError::Verification(_))
        ));
        assert!(matches!(
            updates.state().phase,
            UpdatePhase::Failed {
                error: UpdateError::Verification(_),
                retry_in: None
            }
        ));
        assert_eq!(
            updates.request_apply(IDLE, false),
            ApplyOutcome::NothingReady
        );
        // "Check now" downloads and verifies the release again.
        fake.0.lock().unwrap().checks.push_back(found("0.3.0"));
        updates.check_now();
        sleep(Duration::from_secs(10)).await;
        assert_eq!(fake.counts(), (2, 2));
        assert!(matches!(updates.state().phase, UpdatePhase::Ready(_)));
        assert_eq!(updates.request_apply(IDLE, false), ApplyOutcome::Queued);
        assert!(updates.install_on_exit(|| Ok(())).is_err());
        assert_eq!(installer.calls.lock().unwrap().len(), 2);
    }

    #[tokio::test(start_paused = true)]
    async fn without_an_installer_or_a_ready_update_nothing_is_applied() {
        let fake = Fake::with([found("0.3.0")]);
        let updates = start(&fake, UpdateMode::NotifyOnly);
        assert_eq!(
            updates.request_apply(IDLE, false),
            ApplyOutcome::NothingReady
        );
        sleep(Duration::from_secs(20)).await;
        // Available is not verified on disk yet.
        assert_eq!(
            updates.request_apply(IDLE, false),
            ApplyOutcome::NothingReady
        );
        updates.download();
        sleep(Duration::from_secs(10)).await;
        assert!(!updates.can_install());
        assert_eq!(updates.request_apply(IDLE, true), ApplyOutcome::NoInstaller);
        assert!(matches!(updates.state().phase, UpdatePhase::Ready(_)));

        let disabled = Updates::disabled(DisabledReason::DevelopmentBuild)
            .with_installer(Arc::new(Installer::default()));
        assert_eq!(
            disabled.request_apply(IDLE, true),
            ApplyOutcome::NothingReady
        );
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
